use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::panic::{self, AssertUnwindSafe};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::task::{Context as TaskContext, Poll};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use crate::job::{self, LocalBody, SendBody, SendJob, TaskBody};
use crate::locals::LocalMap;
use crate::runtime::{PanicReport, RuntimeError, ShutdownOutcome};
use crate::tls;

thread_local! {
    static SESSION: std::cell::RefCell<Option<Arc<Shared>>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn set_session(shared: Option<Arc<Shared>>) {
    SESSION.with(|slot| *slot.borrow_mut() = shared);
}

pub(crate) fn session() -> Option<Arc<Shared>> {
    SESSION.with(|slot| slot.borrow().clone())
}

pub(crate) fn on_runtime(shared: &Arc<Shared>) -> bool {
    session().is_some_and(|session| Arc::ptr_eq(&session, shared))
}

#[cfg(test)]
pub(crate) fn with_session<R>(f: impl FnOnce(&Arc<Shared>) -> R) -> Option<R> {
    session().as_ref().map(f)
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SchedEvent {
    pub turn: u64,
    pub kind: SchedKind,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SchedKind {
    Spawn { task: u64 },
    Poll { task: u64 },
}

struct Slot {
    admission: VecDeque<SendJob>,
    permits: usize,
    /// Context ids whose local maps this reactor should drop. A clear does not take a permit.
    clears: Vec<u64>,
}

impl Slot {
    fn new() -> Self {
        Self {
            admission: VecDeque::new(),
            permits: 0,
            clears: Vec::new(),
        }
    }
}

struct State {
    startup_reports: usize,
    startup_failed: bool,
    alive: usize,
    started: usize,
    thread_ids: Vec<Option<ThreadId>>,
    joins: Vec<std::thread::JoinHandle<()>>,
    /// Runtime-owned bounded history, including fire-and-forget and thread panics.
    /// A thread failure uses context id 0.
    detached_panics: VecDeque<(u64, PanicReport)>,
    dropped_reports: u64,
    #[cfg(test)]
    last_restore: Option<Option<u64>>,
    /// Current context observed while dropping context maps at reactor exit.
    #[cfg(test)]
    clear_current: Option<Option<u64>>,
    #[cfg(test)]
    events: Vec<SchedEvent>,
}

/// One context's closed bit and in-flight unit count, updated atomically together.
///
/// Handles and admitted units share this state. It is dropped when the last
/// handle and the last in-flight unit are gone. Dropping a handle does not
/// close the context.
pub(crate) struct ContextState {
    pub(crate) id: u64,
    pub(crate) reactor: usize,
    lifecycle: AtomicUsize,
    shared: Weak<Shared>,
}

impl ContextState {
    fn new(id: u64, reactor: usize, shared: Weak<Shared>) -> Self {
        Self {
            id,
            reactor,
            lifecycle: AtomicUsize::new(0),
            shared,
        }
    }

    const CLOSED: usize = 1usize << (usize::BITS - 1);
    const COUNT: usize = Self::CLOSED - 1;

    pub(crate) fn is_closed(&self) -> bool {
        self.lifecycle.load(Ordering::Acquire) & Self::CLOSED != 0
    }

    fn begin_unit(&self) -> Result<(), bool> {
        self.lifecycle
            .try_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                if value & Self::CLOSED != 0 || value & Self::COUNT == Self::COUNT {
                    None
                } else {
                    Some(value + 1)
                }
            })
            .map(|_| ())
            .map_err(|_| false)
    }

    fn end_unit(&self) -> bool {
        let previous = self.lifecycle.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(previous & Self::COUNT > 0);
        previous & Self::CLOSED != 0 && previous & Self::COUNT == 1
    }

    fn report_panic(&self, message: String) {
        if let Some(shared) = self.shared.upgrade() {
            shared.push_detached(self.id, message);
        }
    }
}

impl Drop for ContextState {
    fn drop(&mut self) {
        if let Some(shared) = self.shared.upgrade() {
            shared.registry().remove(&self.id);
            shared.clear_or_queue(self.reactor, self.id);
        }
    }
}

enum Install {
    Send(SendJob),
    Local(crate::job::LocalJob),
}

struct Unit {
    task_id: u64,
    state: Arc<ContextState>,
    body: TaskBody,
    permit: bool,
    tracked: bool,
    shared: Arc<Shared>,
}

impl Unit {
    fn release(&mut self) {
        if self.permit {
            self.permit = false;
            self.shared.release_permit(self.state.reactor);
        }
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        // The body destructor is still inside this unit. Drop it before the
        // unit count can reach zero and remove the context locals. `finish`
        // runs on the way out, including when that destructor panics.
        let body = std::mem::replace(&mut self.body, TaskBody::Callback(None));
        let finish = FinishUnit {
            shared: Arc::clone(&self.shared),
            state: Arc::clone(&self.state),
            release_permit: self.permit,
            tracked: self.tracked,
        };
        self.permit = false;
        self.tracked = false;
        let _ = run_in_context(&self.shared, &self.state, || drop(body));
        drop(finish);
    }
}

impl Future for Unit {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<()> {
        let unit = self.get_mut();
        unit.shared.record_poll(unit.task_id);
        let shared = Arc::clone(&unit.shared);
        let polled = run_in_context(&shared, &unit.state, || {
            let _epoch = tls::bump_epoch();
            match &mut unit.body {
                TaskBody::Callback(slot) => {
                    if let Some(callback) = slot.take() {
                        callback();
                    }
                    Poll::Ready(())
                }
                TaskBody::Future(future) => future.as_mut().poll(context),
            }
        });
        match polled {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(())) | Err(()) => {
                unit.release();
                Poll::Ready(())
            }
        }
    }
}

/// Restores the previous current context when user code returns or panics.
struct RestoreCurrent(Option<u64>);

impl Drop for RestoreCurrent {
    fn drop(&mut self) {
        tls::replace_current(self.0);
    }
}

/// Returns the permit and ends the unit even when the body destructor panics.
struct FinishUnit {
    shared: Arc<Shared>,
    state: Arc<ContextState>,
    release_permit: bool,
    tracked: bool,
}

impl Drop for FinishUnit {
    fn drop(&mut self) {
        if self.release_permit {
            self.shared.release_permit(self.state.reactor);
        }
        if self.tracked {
            self.shared.finish_tracked(&self.state);
        }
    }
}

struct EndQueued<'a> {
    shared: &'a Shared,
    states: Vec<Arc<ContextState>>,
}

impl Drop for EndQueued<'_> {
    fn drop(&mut self) {
        for state in self.states.drain(..) {
            self.shared.finish_tracked(&state);
        }
    }
}

fn run_in_context<T>(
    shared: &Shared,
    state: &ContextState,
    body: impl FnOnce() -> T,
) -> Result<T, ()> {
    let previous = tls::replace_current(Some(state.id));
    let restore = RestoreCurrent(previous);
    let result = panic::catch_unwind(AssertUnwindSafe(body));
    let result = match result {
        Ok(value) => Ok(value),
        Err(payload) => {
            // Drop the payload here. A panic from that Drop stays on this path
            // instead of escaping to Tokio after the report.
            let message = panic_message(&payload);
            let dropped = panic::catch_unwind(AssertUnwindSafe(|| drop(payload)));
            state.report_panic(message);
            if let Err(again) = dropped {
                let again_message = panic_message(&again);
                let _ = panic::catch_unwind(AssertUnwindSafe(|| drop(again)));
                state.report_panic(again_message);
            }
            Err(())
        }
    };
    #[cfg(test)]
    shared.record_restore(restore.0);
    #[cfg(not(test))]
    let _ = shared;
    drop(restore);
    result
}

pub(crate) struct Shared {
    reactor_count: usize,
    capacity: usize,
    report_capacity: usize,
    fail_at: Option<usize>,
    next_context: AtomicU64,
    next_rr: AtomicUsize,
    next_task: AtomicU64,
    next_seq: AtomicU64,
    next_panic: AtomicU64,
    #[cfg(test)]
    ended_units: AtomicU64,
    /// Live contexts. Values are weak, so a closed context does not stay allocated.
    contexts: Mutex<HashMap<u64, Weak<ContextState>>>,
    /// Runtime-wide lifecycle. Lock order is `mu`, then one slot.
    /// Never acquire `mu` while holding a slot lock.
    /// Enqueue, unit completion, and `is_closed` do not take `mu`.
    mu: Mutex<State>,
    /// Each reactor's admission queue and permit count. `release_permit` and `idle` lock only that reactor.
    slots: Vec<Mutex<Slot>>,
    /// Stored with `Release` while `mu` is held. The reactor loop loads them with `Acquire`.
    stop: AtomicBool,
    grace: AtomicBool,
    /// One flag per reactor. Set when that thread panics, before it is joined.
    failed: Vec<AtomicBool>,
    /// The thread-panic message has already been stored in `detached_panics`.
    reported: Vec<AtomicBool>,
    #[cfg(test)]
    bomb: Vec<AtomicBool>,
    cv: Condvar,
    notify: Vec<Arc<Notify>>,
}

impl Shared {
    pub(crate) fn new(
        reactor_count: usize,
        capacity: usize,
        report_capacity: usize,
        fail_at: Option<usize>,
    ) -> Arc<Self> {
        let slots = (0..reactor_count)
            .map(|_| Mutex::new(Slot::new()))
            .collect();
        let notify = (0..reactor_count)
            .map(|_| Arc::new(Notify::new()))
            .collect();
        Arc::new(Self {
            reactor_count,
            capacity,
            report_capacity,
            fail_at,
            next_context: AtomicU64::new(1),
            next_rr: AtomicUsize::new(0),
            next_task: AtomicU64::new(1),
            next_seq: AtomicU64::new(1),
            next_panic: AtomicU64::new(1),
            #[cfg(test)]
            ended_units: AtomicU64::new(0),
            contexts: Mutex::new(HashMap::new()),
            slots,
            stop: AtomicBool::new(false),
            grace: AtomicBool::new(false),
            failed: (0..reactor_count).map(|_| AtomicBool::new(false)).collect(),
            reported: (0..reactor_count).map(|_| AtomicBool::new(false)).collect(),
            #[cfg(test)]
            bomb: (0..reactor_count).map(|_| AtomicBool::new(false)).collect(),
            notify,
            cv: Condvar::new(),
            mu: Mutex::new(State {
                startup_reports: 0,
                startup_failed: false,
                alive: 0,
                started: 0,
                thread_ids: vec![None; reactor_count],
                joins: Vec::new(),
                detached_panics: VecDeque::new(),
                dropped_reports: 0,
                #[cfg(test)]
                last_restore: None,
                #[cfg(test)]
                clear_current: None,
                #[cfg(test)]
                events: Vec::new(),
            }),
        })
    }

    fn registry(&self) -> MutexGuard<'_, HashMap<u64, Weak<ContextState>>> {
        self.contexts.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.mu.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn slot(&self, reactor: usize) -> MutexGuard<'_, Slot> {
        self.slots[reactor]
            .lock()
            .unwrap_or_else(|err| err.into_inner())
    }

    /// This thread's session is this runtime. Context ids are not unique across runtimes.
    fn on_this_runtime(&self) -> bool {
        session().is_some_and(|session| Arc::as_ptr(&session) == self)
    }

    pub(crate) fn store_joins(&self, joins: Vec<std::thread::JoinHandle<()>>) {
        self.lock().joins = joins;
    }

    pub(crate) fn fail_at(&self) -> Option<usize> {
        self.fail_at
    }

    pub(crate) fn request_immediate_stop(&self) {
        {
            let _state = self.lock();
            self.stop.store(true, Ordering::Release);
            self.grace.store(true, Ordering::Release);
        }
        self.notify_all();
    }

    pub(crate) fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub(crate) fn thread_entered(&self, reactor: usize, id: ThreadId) {
        let mut state = self.lock();
        state.alive += 1;
        state.started += 1;
        state.thread_ids[reactor] = Some(id);
    }

    pub(crate) fn thread_left(&self) {
        let mut state = self.lock();
        state.alive = state.alive.saturating_sub(1);
        self.cv.notify_all();
    }

    pub(crate) fn report_startup(&self, failed: bool) {
        let mut state = self.lock();
        state.startup_reports += 1;
        if failed {
            state.startup_failed = true;
        }
        self.cv.notify_all();
    }

    pub(crate) fn wait_startup(&self) -> Result<(), ()> {
        let mut state = self.lock();
        while state.startup_reports < self.reactor_count {
            state = self.wait(state);
        }
        if state.startup_failed {
            self.stop.store(true, Ordering::Release);
            self.grace.store(true, Ordering::Release);
            drop(state);
            self.notify_all();
            self.wait_until_idle();
            let _ = self.join_handles();
            Err(())
        } else {
            Ok(())
        }
    }

    pub(crate) fn started(&self) -> usize {
        self.lock().started
    }

    pub(crate) fn alive(&self) -> usize {
        self.lock().alive
    }

    pub(crate) fn open_context(self: &Arc<Self>, on_reactor: Option<usize>) -> Arc<ContextState> {
        let reactor = on_reactor.unwrap_or_else(|| {
            let ticket = self.next_rr.fetch_add(1, Ordering::Relaxed);
            ticket % self.reactor_count
        });
        let id = self.next_context.fetch_add(1, Ordering::Relaxed);
        let state = Arc::new(ContextState::new(id, reactor, Arc::downgrade(self)));
        self.registry().insert(id, Arc::downgrade(&state));
        state
    }

    pub(crate) fn enqueue_send(
        &self,
        state: Arc<ContextState>,
        body: SendBody,
    ) -> Result<(), RuntimeError> {
        let reactor = state.reactor;
        self.admit(&state, |task_id, seq, state, slot| {
            slot.admission.push_back(SendJob {
                task_id,
                seq,
                state,
                body,
            });
        })?;
        self.notify[reactor].notify_one();
        Ok(())
    }

    pub(crate) fn enqueue_local(
        self: &Arc<Self>,
        state: Arc<ContextState>,
        body: LocalBody,
    ) -> Result<(), RuntimeError> {
        let reactor = state.reactor;
        if tls::reactor() != Some(reactor) {
            return Err(RuntimeError::NotOnReactor);
        }
        self.admit(&state, |task_id, seq, state, _slot| {
            tls::push_local(crate::job::LocalJob {
                task_id,
                seq,
                state,
                body,
            });
        })?;
        self.drain(reactor);
        self.notify[reactor].notify_one();
        Ok(())
    }

    /// Takes one permit and one unit, then runs `push` while the slot lock is held.
    fn admit(
        &self,
        state: &Arc<ContextState>,
        push: impl FnOnce(u64, u64, Arc<ContextState>, &mut Slot),
    ) -> Result<(), RuntimeError> {
        if self.reactor_failed(state.reactor) {
            return Err(RuntimeError::Failed);
        }
        if self.stop.load(Ordering::Acquire) {
            return Err(RuntimeError::Rejected);
        }
        if let Err(clear) = state.begin_unit() {
            self.finish_rollback(state, clear);
            return Err(RuntimeError::Closed);
        }
        let task_id = self.next_task.fetch_add(1, Ordering::Relaxed);
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let mut slot = self.slot(state.reactor);
        let failed = self.reactor_failed(state.reactor);
        let rejected = self.stop.load(Ordering::Acquire);
        if failed || rejected || slot.permits >= self.capacity {
            drop(slot);
            self.finish_rollback(state, state.end_unit());
            return Err(if failed {
                RuntimeError::Failed
            } else if rejected {
                RuntimeError::Rejected
            } else {
                RuntimeError::AdmissionFull
            });
        }
        slot.permits += 1;
        push(task_id, seq, Arc::clone(state), &mut slot);
        Ok(())
    }

    fn finish_rollback(&self, state: &ContextState, clear: bool) {
        if clear {
            self.clear_or_queue(state.reactor, state.id);
        }
    }

    fn finish_tracked(&self, state: &ContextState) {
        #[cfg(test)]
        self.ended_units.fetch_add(1, Ordering::Release);
        if state.end_unit() {
            self.clear_or_queue(state.reactor, state.id);
        }
    }

    pub(crate) fn permits(&self) -> usize {
        self.slots
            .iter()
            .map(|slot| slot.lock().unwrap_or_else(|err| err.into_inner()).permits)
            .sum()
    }

    #[cfg(test)]
    pub(crate) fn reactor_thread(&self, reactor: usize) -> Option<ThreadId> {
        self.lock().thread_ids.get(reactor).copied().flatten()
    }

    pub(crate) fn on_reactor_thread(&self) -> bool {
        let id = std::thread::current().id();
        self.lock().thread_ids.contains(&Some(id))
    }

    pub(crate) fn panic_reports(&self) -> Vec<PanicReport> {
        self.lock()
            .detached_panics
            .iter()
            .map(|(_, report)| report.clone())
            .collect()
    }

    pub(crate) fn take_panic_reports(&self) -> Vec<PanicReport> {
        self.lock()
            .detached_panics
            .drain(..)
            .map(|(_, report)| report)
            .collect()
    }

    pub(crate) fn dropped_panic_reports(&self) -> u64 {
        self.lock().dropped_reports
    }

    #[cfg(test)]
    pub(crate) fn clear_current(&self) -> Option<Option<u64>> {
        self.lock().clear_current
    }

    #[cfg(test)]
    pub(crate) fn note_cleared_current(&self, current: Option<u64>) {
        self.lock().clear_current = Some(current);
    }

    #[cfg(test)]
    pub(crate) fn last_restore(&self) -> Option<Option<u64>> {
        self.lock().last_restore
    }

    #[cfg(test)]
    pub(crate) fn events(&self) -> Vec<SchedEvent> {
        self.lock().events.clone()
    }

    pub(crate) fn shutdown(&self, deadline: Duration) -> Result<ShutdownOutcome, RuntimeError> {
        if self.on_reactor_thread() {
            return Err(RuntimeError::OnReactor);
        }
        let deadline_at = Instant::now() + deadline;
        {
            let state = self.lock();
            if state.alive == 0 {
                drop(state);
                return self.stopped();
            }
            if !self.stop.load(Ordering::Acquire) {
                self.stop.store(true, Ordering::Release);
            }
        }
        self.notify_all();
        loop {
            let state = self.lock();
            if state.alive == 0 {
                drop(state);
                return self.stopped();
            }
            let now = Instant::now();
            if now >= deadline_at {
                self.grace.store(true, Ordering::Release);
                drop(state);
                // The owner has stopped waiting. The reactor continues the stop.
                self.notify_all();
                return Ok(ShutdownOutcome::TimedOut);
            }
            let (state, timed_out) = self.wait_timeout(state, deadline_at - now);
            if state.alive == 0 {
                drop(state);
                return self.stopped();
            }
            if timed_out {
                self.grace.store(true, Ordering::Release);
                drop(state);
                self.notify_all();
                return Ok(ShutdownOutcome::TimedOut);
            }
        }
    }

    pub(crate) fn join(&self) -> Result<ShutdownOutcome, RuntimeError> {
        if self.on_reactor_thread() {
            return Err(RuntimeError::OnReactor);
        }
        self.notify_all();
        self.wait_until_idle();
        self.stopped()
    }

    pub(crate) fn drop_owner(&self) {
        if self.on_reactor_thread() {
            return;
        }
        {
            let state = self.lock();
            if state.alive == 0 {
                drop(state);
                let _ = self.join_handles();
                return;
            }
            if !self.stop.load(Ordering::Acquire) {
                self.stop.store(true, Ordering::Release);
                self.grace.store(true, Ordering::Release);
            }
        }
        self.notify_all();
        self.wait_until_idle();
        let _ = self.join_handles();
    }

    pub(crate) async fn run_loop(self: &Arc<Self>, reactor: usize) {
        loop {
            #[cfg(test)]
            if self.bomb[reactor].load(Ordering::Acquire) {
                panic!("reactor-bomb");
            }
            let notified = self.notify[reactor].notified();
            if self.grace() {
                self.drop_unspawned(reactor);
                break;
            }
            self.apply_clears(reactor);
            let spawned = self.drain(reactor);
            if self.stop_requested() && self.idle(reactor) {
                break;
            }
            if spawned > 0 {
                drop(notified);
                tokio::task::yield_now().await;
                continue;
            }
            notified.await;
        }
    }

    fn grace(&self) -> bool {
        self.grace.load(Ordering::Acquire)
    }

    /// Queue, permit count, and this reactor's local submissions, read together.
    ///
    /// The local queue lives on this reactor thread and is not mutated while the
    /// loop is between polls. The queue and the permit count share the slot lock.
    fn idle(&self, reactor: usize) -> bool {
        let slot = self.slot(reactor);
        slot.admission.is_empty() && slot.permits == 0 && tls::local_len() == 0
    }

    fn drain(self: &Arc<Self>, reactor: usize) -> usize {
        let mut spawned = 0;
        while let Some(install) = self.take_next(reactor) {
            self.spawn_one(install);
            spawned += 1;
        }
        spawned
    }

    fn take_next(self: &Arc<Self>, reactor: usize) -> Option<Install> {
        let local_seq = tls::local_front_seq();
        let mut slot = self.slot(reactor);
        let shared_seq = slot.admission.front().map(|job| job.seq);
        match (local_seq, shared_seq) {
            (None, None) => None,
            (Some(local), Some(shared)) if shared < local => {
                slot.admission.pop_front().map(Install::Send)
            }
            (Some(_), _) => {
                drop(slot);
                tls::pop_local().map(Install::Local)
            }
            (None, Some(_)) => slot.admission.pop_front().map(Install::Send),
        }
    }

    fn spawn_one(self: &Arc<Self>, install: Install) {
        let (task_id, state, body) = match install {
            Install::Send(job) => (job.task_id, job.state, send_body(job.body)),
            Install::Local(job) => (job.task_id, job.state, local_body(job.body)),
        };
        self.record_spawn(task_id);
        tokio::task::spawn_local(Unit {
            task_id,
            state,
            body,
            permit: true,
            tracked: true,
            shared: Arc::clone(self),
        });
    }

    fn release_permit(&self, reactor: usize) {
        {
            let mut slot = self.slot(reactor);
            slot.permits = slot.permits.saturating_sub(1);
        }
        self.notify[reactor].notify_one();
    }

    fn drop_unspawned(&self, reactor: usize) {
        let local_jobs = tls::drain_local();
        let send_jobs: Vec<SendJob> = {
            let mut slot = self.slot(reactor);
            let jobs: Vec<SendJob> = slot.admission.drain(..).collect();
            let dropped = local_jobs.len() + jobs.len();
            slot.permits = slot.permits.saturating_sub(dropped);
            jobs
        };
        let mut ended = EndQueued {
            shared: self,
            states: Vec::new(),
        };
        for job in local_jobs {
            ended.states.push(Arc::clone(&job.state));
            let state = Arc::clone(&job.state);
            let _ = run_in_context(self, &state, || drop(job));
        }
        for job in send_jobs {
            ended.states.push(Arc::clone(&job.state));
            let state = Arc::clone(&job.state);
            let _ = run_in_context(self, &state, || drop(job));
        }
    }

    fn record_spawn(&self, task: u64) {
        #[cfg(test)]
        {
            let mut state = self.lock();
            let turn = state.events.len() as u64;
            state.events.push(SchedEvent {
                turn,
                kind: SchedKind::Spawn { task },
            });
        }
        #[cfg(not(test))]
        let _ = task;
    }

    fn record_poll(&self, task: u64) {
        #[cfg(test)]
        {
            let mut state = self.lock();
            let turn = state.events.len() as u64;
            state.events.push(SchedEvent {
                turn,
                kind: SchedKind::Poll { task },
            });
        }
        #[cfg(not(test))]
        let _ = task;
    }

    #[cfg(test)]
    fn record_restore(&self, restored: Option<u64>) {
        self.lock().last_restore = Some(restored);
    }

    /// Marks `state` closed. Locals are dropped on its reactor once no unit remains.
    pub(crate) fn close_context(&self, state: &ContextState) -> Result<(), RuntimeError> {
        if state.is_closed() {
            return Ok(());
        }
        if self.stop.load(Ordering::Acquire) {
            return Err(RuntimeError::Rejected);
        }
        let previous = state
            .lifecycle
            .fetch_or(ContextState::CLOSED, Ordering::AcqRel);
        if previous & ContextState::CLOSED != 0 {
            return Ok(());
        }
        if previous & ContextState::COUNT == 0 {
            self.clear_or_queue(state.reactor, state.id);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn ended_units(&self) -> u64 {
        self.ended_units.load(Ordering::Acquire)
    }

    fn clear_or_queue(&self, reactor: usize, context: u64) {
        if self.on_this_runtime()
            && tls::reactor() == Some(reactor)
            && let Ok(map) = tls::try_remove_locals(context)
        {
            if let Some(map) = map {
                self.drop_locals(context, map);
            }
            return;
        }
        self.slot(reactor).clears.push(context);
        self.notify[reactor].notify_one();
    }

    fn apply_clears(&self, reactor: usize) {
        let ids = {
            let mut slot = self.slot(reactor);
            std::mem::take(&mut slot.clears)
        };
        let mut retry = Vec::new();
        for id in ids {
            match tls::try_remove_locals(id) {
                Ok(Some(map)) => self.drop_locals(id, map),
                Ok(None) => {}
                Err(()) => retry.push(id),
            }
        }
        if !retry.is_empty() {
            self.slot(reactor).clears.extend(retry);
            self.notify[reactor].notify_one();
        }
    }

    fn notify_all(&self) {
        for notify in &self.notify {
            notify.notify_one();
        }
    }

    fn wait<'a>(&self, guard: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.cv
            .wait(guard)
            .unwrap_or_else(move |err| err.into_inner())
    }

    fn wait_timeout<'a>(
        &self,
        guard: MutexGuard<'a, State>,
        timeout: Duration,
    ) -> (MutexGuard<'a, State>, bool) {
        match self.cv.wait_timeout(guard, timeout) {
            Ok((guard, result)) => (guard, result.timed_out()),
            Err(poison) => {
                let (guard, result) = poison.into_inner();
                (guard, result.timed_out())
            }
        }
    }

    fn wait_until_idle(&self) {
        let mut state = self.lock();
        while state.alive > 0 {
            state = self.wait(state);
        }
    }

    fn stopped(&self) -> Result<ShutdownOutcome, RuntimeError> {
        let result = self.join_handles();
        Ok(if result.is_err() {
            ShutdownOutcome::StoppedWithFailures
        } else {
            ShutdownOutcome::Stopped
        })
    }

    pub(crate) fn join_handles(&self) -> Result<(), RuntimeError> {
        let joins = std::mem::take(&mut self.lock().joins);
        for (index, handle) in joins.into_iter().enumerate() {
            if let Err(payload) = handle.join() {
                self.record_thread_panic(index, &payload);
            }
        }
        if self.any_reactor_failed() {
            Err(RuntimeError::Failed)
        } else {
            Ok(())
        }
    }

    pub(crate) fn mark_reactor_failed(&self, reactor: usize) {
        self.failed[reactor].store(true, Ordering::Release);
    }

    /// Records one reactor-thread panic. A second report for the same reactor is skipped.
    pub(crate) fn record_thread_panic(
        &self,
        reactor: usize,
        payload: &Box<dyn std::any::Any + Send>,
    ) {
        self.mark_reactor_failed(reactor);
        if self.reported[reactor].swap(true, Ordering::AcqRel) {
            return;
        }
        let message = format!("reactor {reactor} panicked: {}", panic_message(payload));
        self.push_detached(0, message);
    }

    #[cfg(test)]
    pub(crate) fn arm_bomb(&self, reactor: usize) {
        self.bomb[reactor].store(true, Ordering::Release);
        self.notify[reactor].notify_one();
    }

    fn reactor_failed(&self, reactor: usize) -> bool {
        self.failed[reactor].load(Ordering::Acquire)
    }

    fn any_reactor_failed(&self) -> bool {
        self.failed.iter().any(|flag| flag.load(Ordering::Acquire))
    }

    /// Drops one context map. A panicking value is reported and the remaining values still drop.
    pub(crate) fn drop_locals(&self, id: u64, map: LocalMap) {
        let previous = tls::replace_current(Some(id));
        let _restore = RestoreCurrent(previous);
        let _cleanup = tls::begin_cleanup(id);
        let context_state = { self.registry().get(&id).and_then(Weak::upgrade) };
        if let Some(state) = context_state {
            state
                .lifecycle
                .fetch_or(ContextState::CLOSED, Ordering::AcqRel);
        }
        for value in map.into_values() {
            let dropped = panic::catch_unwind(AssertUnwindSafe(|| drop(value)));
            if let Err(payload) = dropped {
                let message = panic_message(&payload);
                let again = panic::catch_unwind(AssertUnwindSafe(|| drop(payload)));
                self.report_local_panic(id, message);
                if let Err(again) = again {
                    let message = panic_message(&again);
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| drop(again)));
                    self.report_local_panic(id, message);
                }
            }
        }
    }

    fn report_local_panic(&self, id: u64, message: String) {
        self.push_detached(id, message);
    }

    fn push_detached(&self, context_id: u64, message: String) {
        let mut state = self.lock();
        let seq = self.next_panic.fetch_add(1, Ordering::Relaxed);
        if self.report_capacity == 0 {
            state.dropped_reports += 1;
            return;
        }
        if state.detached_panics.len() == self.report_capacity {
            state.detached_panics.pop_front();
            state.dropped_reports += 1;
        }
        state.detached_panics.push_back((
            seq,
            PanicReport {
                context_id,
                message,
            },
        ));
    }
}

fn send_body(body: SendBody) -> TaskBody {
    match body {
        SendBody::Future(future) => TaskBody::Future(job::local_future(future)),
        SendBody::Callback(callback) => TaskBody::Callback(Some(job::local_callback(callback))),
    }
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    // Downcast on the box. A coerced `&(dyn Any + Send)` points at the box, not the payload.
    if let Some(message) = payload.downcast_ref::<&str>() {
        return (*message).to_string();
    }
    if let Some(message) = payload.downcast_ref::<String>() {
        return message.clone();
    }
    "panic".to_string()
}

fn local_body(body: LocalBody) -> TaskBody {
    match body {
        LocalBody::Future(future) => TaskBody::Future(future),
        LocalBody::Callback(callback) => TaskBody::Callback(Some(callback)),
    }
}

#[cfg(test)]
mod lifecycle_race_tests {
    use super::*;

    #[test]
    fn close_and_admit_have_one_linearization_order() {
        // Hold any admitted unit until close has taken its atomic snapshot.
        // A close that observes zero must exclude the concurrent admission;
        // otherwise cleanup must wait for end_unit.
        for _ in 0..128 {
            let shared = Shared::new(1, 1, 1, None);
            let state = shared.open_context(None);
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let admit_state = Arc::clone(&state);
            let admit_barrier = Arc::clone(&barrier);
            let admit = std::thread::spawn(move || {
                let accepted = admit_state.begin_unit().is_ok();
                admit_barrier.wait();
                if accepted {
                    assert!(admit_state.end_unit());
                }
                accepted
            });
            let close_state = Arc::clone(&state);
            let close = std::thread::spawn(move || {
                let snapshot = close_state
                    .lifecycle
                    .fetch_or(ContextState::CLOSED, Ordering::AcqRel);
                barrier.wait();
                snapshot & ContextState::COUNT
            });
            let accepted = admit.join().unwrap();
            let counted = close.join().unwrap();
            assert_eq!(counted, usize::from(accepted));
            assert!(state.begin_unit().is_err());
            assert_eq!(
                state.lifecycle.load(Ordering::Acquire),
                ContextState::CLOSED
            );
        }
    }
}
