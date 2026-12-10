use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::panic::{self, AssertUnwindSafe};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::task::{Context as TaskContext, Poll};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use crate::job::{self, LocalBody, SendBody, SendJob, TaskBody};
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
    slots: Vec<Slot>,
    /// Admitted callbacks and tasks that have not finished, panicked, or been dropped.
    units: HashMap<u64, usize>,
    /// Contexts whose new submissions are rejected. Dropping a handle does not insert here.
    closed: HashSet<u64>,
    stop: bool,
    grace: bool,
    startup_reports: usize,
    startup_failed: bool,
    alive: usize,
    started: usize,
    thread_ids: Vec<Option<ThreadId>>,
    joins: Vec<std::thread::JoinHandle<()>>,
    #[cfg(test)]
    last_restore: Option<Option<u64>>,
    panics: Vec<PanicReport>,
    #[cfg(test)]
    events: Vec<SchedEvent>,
}

impl State {
    fn admit(&mut self, context: u64) {
        *self.units.entry(context).or_default() += 1;
    }
}

enum Install {
    Send(SendJob),
    Local(crate::job::LocalJob),
}

struct Unit {
    task_id: u64,
    context_id: u64,
    body: TaskBody,
    permit: bool,
    tracked: bool,
    shared: Arc<Shared>,
    reactor: usize,
}

impl Unit {
    fn release(&mut self) {
        if self.permit {
            self.permit = false;
            self.shared.release_permit(self.reactor);
        }
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        self.release();
        if self.tracked {
            self.tracked = false;
            self.shared.note_unit_ended(self.context_id, self.reactor);
        }
    }
}

impl Future for Unit {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<()> {
        let unit = self.get_mut();
        unit.shared.record_poll(unit.task_id);
        let previous = tls::replace_current(Some(unit.context_id));
        let _epoch = tls::bump_epoch();
        let polled = panic::catch_unwind(AssertUnwindSafe(|| match &mut unit.body {
            TaskBody::Callback(slot) => {
                if let Some(callback) = slot.take() {
                    callback();
                }
                Poll::Ready(())
            }
            TaskBody::Future(future) => future.as_mut().poll(context),
        }));
        tls::replace_current(previous);
        #[cfg(test)]
        unit.shared.record_restore(previous);
        match polled {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(())) => {
                unit.release();
                Poll::Ready(())
            }
            Err(payload) => {
                unit.shared
                    .report_panic(unit.context_id, panic_message(&payload));
                unit.release();
                Poll::Ready(())
            }
        }
    }
}

pub(crate) struct Shared {
    reactor_count: usize,
    capacity: usize,
    fail_at: Option<usize>,
    next_context: AtomicU64,
    next_rr: AtomicUsize,
    next_task: AtomicU64,
    next_seq: AtomicU64,
    mu: Mutex<State>,
    cv: Condvar,
    notify: Vec<Arc<Notify>>,
}

impl Shared {
    pub(crate) fn new(reactor_count: usize, capacity: usize, fail_at: Option<usize>) -> Arc<Self> {
        let slots = (0..reactor_count).map(|_| Slot::new()).collect();
        let notify = (0..reactor_count)
            .map(|_| Arc::new(Notify::new()))
            .collect();
        Arc::new(Self {
            reactor_count,
            capacity,
            fail_at,
            next_context: AtomicU64::new(1),
            next_rr: AtomicUsize::new(0),
            next_task: AtomicU64::new(1),
            next_seq: AtomicU64::new(1),
            notify,
            cv: Condvar::new(),
            mu: Mutex::new(State {
                slots,
                units: HashMap::new(),
                closed: HashSet::new(),
                stop: false,
                grace: false,
                startup_reports: 0,
                startup_failed: false,
                alive: 0,
                started: 0,
                thread_ids: vec![None; reactor_count],
                joins: Vec::new(),
                #[cfg(test)]
                last_restore: None,
                panics: Vec::new(),
                #[cfg(test)]
                events: Vec::new(),
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.mu.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub(crate) fn store_joins(&self, joins: Vec<std::thread::JoinHandle<()>>) {
        self.lock().joins = joins;
    }

    pub(crate) fn fail_at(&self) -> Option<usize> {
        self.fail_at
    }

    pub(crate) fn request_immediate_stop(&self) {
        {
            let mut state = self.lock();
            state.stop = true;
            state.grace = true;
        }
        self.notify_all();
    }

    pub(crate) fn stop_requested(&self) -> bool {
        self.lock().stop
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
            state.stop = true;
            state.grace = true;
            drop(state);
            self.notify_all();
            self.wait_until_idle();
            self.join_handles();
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

    pub(crate) fn assign_reactor(&self, on_reactor: Option<usize>) -> (u64, usize) {
        let reactor = on_reactor.unwrap_or_else(|| {
            let ticket = self.next_rr.fetch_add(1, Ordering::Relaxed);
            ticket % self.reactor_count
        });
        let id = self.next_context.fetch_add(1, Ordering::Relaxed);
        (id, reactor)
    }

    pub(crate) fn enqueue_send(
        &self,
        reactor: usize,
        context: u64,
        body: SendBody,
    ) -> Result<(), RuntimeError> {
        {
            let mut state = self.lock();
            if state.stop {
                return Err(RuntimeError::Rejected);
            }
            if state.closed.contains(&context) {
                return Err(RuntimeError::Closed);
            }
            if state.slots[reactor].permits >= self.capacity {
                return Err(RuntimeError::AdmissionFull);
            }
            state.slots[reactor].permits += 1;
            state.admit(context);
            let task_id = self.next_task.fetch_add(1, Ordering::Relaxed);
            let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
            state.slots[reactor].admission.push_back(SendJob {
                task_id,
                context_id: context,
                seq,
                body,
            });
        }
        self.notify[reactor].notify_one();
        Ok(())
    }

    pub(crate) fn enqueue_local(
        self: &Arc<Self>,
        reactor: usize,
        context: u64,
        body: LocalBody,
    ) -> Result<(), RuntimeError> {
        if tls::reactor() != Some(reactor) {
            return Err(RuntimeError::NotOnReactor);
        }
        let (task_id, seq) = {
            let mut state = self.lock();
            if state.stop {
                return Err(RuntimeError::Rejected);
            }
            if state.closed.contains(&context) {
                return Err(RuntimeError::Closed);
            }
            if state.slots[reactor].permits >= self.capacity {
                return Err(RuntimeError::AdmissionFull);
            }
            state.slots[reactor].permits += 1;
            state.admit(context);
            let task_id = self.next_task.fetch_add(1, Ordering::Relaxed);
            let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
            (task_id, seq)
        };
        tls::push_local(crate::job::LocalJob {
            task_id,
            context_id: context,
            seq,
            body,
        });
        self.drain(reactor);
        self.notify[reactor].notify_one();
        Ok(())
    }

    pub(crate) fn permits(&self) -> usize {
        self.lock().slots.iter().map(|slot| slot.permits).sum()
    }

    pub(crate) fn reactor_thread(&self, reactor: usize) -> Option<ThreadId> {
        self.lock().thread_ids.get(reactor).copied().flatten()
    }

    pub(crate) fn on_reactor_thread(&self) -> bool {
        let id = std::thread::current().id();
        self.lock().thread_ids.contains(&Some(id))
    }

    pub(crate) fn panic_reports(&self) -> Vec<PanicReport> {
        self.lock().panics.clone()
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
            let mut state = self.lock();
            if state.alive == 0 {
                drop(state);
                self.join_handles();
                return Ok(ShutdownOutcome::Stopped);
            }
            if !state.stop {
                state.stop = true;
            }
        }
        self.notify_all();
        loop {
            let mut state = self.lock();
            if state.alive == 0 {
                drop(state);
                self.join_handles();
                return Ok(ShutdownOutcome::Stopped);
            }
            let now = Instant::now();
            if now >= deadline_at {
                state.grace = true;
                drop(state);
                // The owner has stopped waiting. The reactor continues the stop.
                self.notify_all();
                return Ok(ShutdownOutcome::TimedOut);
            }
            let (mut state, timed_out) = self.wait_timeout(state, deadline_at - now);
            if state.alive == 0 {
                drop(state);
                self.join_handles();
                return Ok(ShutdownOutcome::Stopped);
            }
            if timed_out {
                state.grace = true;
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
        self.join_handles();
        Ok(ShutdownOutcome::Stopped)
    }

    pub(crate) fn drop_owner(&self) {
        if self.on_reactor_thread() {
            return;
        }
        {
            let mut state = self.lock();
            if state.alive == 0 {
                drop(state);
                self.join_handles();
                return;
            }
            if !state.stop {
                state.stop = true;
                state.grace = true;
            }
        }
        self.notify_all();
        self.wait_until_idle();
        self.join_handles();
    }

    pub(crate) async fn run_loop(self: &Arc<Self>, reactor: usize) {
        loop {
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
        self.lock().grace
    }

    fn idle(&self, reactor: usize) -> bool {
        let state = self.lock();
        let slot = &state.slots[reactor];
        slot.admission.is_empty() && tls::local_len() == 0 && slot.permits == 0
    }

    fn drain(self: &Arc<Self>, reactor: usize) -> usize {
        let mut spawned = 0;
        while let Some(install) = self.take_next(reactor) {
            self.spawn_one(reactor, install);
            spawned += 1;
        }
        spawned
    }

    fn take_next(self: &Arc<Self>, reactor: usize) -> Option<Install> {
        let local_seq = tls::local_front_seq();
        let mut state = self.lock();
        let shared_seq = state.slots[reactor].admission.front().map(|job| job.seq);
        match (local_seq, shared_seq) {
            (None, None) => None,
            (Some(local), Some(shared)) if shared < local => state.slots[reactor]
                .admission
                .pop_front()
                .map(Install::Send),
            (Some(_), _) => {
                drop(state);
                tls::pop_local().map(Install::Local)
            }
            (None, Some(_)) => state.slots[reactor]
                .admission
                .pop_front()
                .map(Install::Send),
        }
    }

    fn spawn_one(self: &Arc<Self>, reactor: usize, install: Install) {
        let (task_id, context_id, body) = match install {
            Install::Send(job) => (job.task_id, job.context_id, send_body(job.body)),
            Install::Local(job) => (job.task_id, job.context_id, local_body(job.body)),
        };
        self.record_spawn(task_id);
        tokio::task::spawn_local(Unit {
            task_id,
            context_id,
            body,
            permit: true,
            tracked: true,
            shared: Arc::clone(self),
            reactor,
        });
    }

    fn release_permit(&self, reactor: usize) {
        {
            let mut state = self.lock();
            let slot = &mut state.slots[reactor];
            slot.permits = slot.permits.saturating_sub(1);
        }
        self.notify[reactor].notify_one();
    }

    fn drop_unspawned(&self, reactor: usize) {
        let local_jobs = tls::drain_local();
        let send_jobs: Vec<SendJob> = {
            let mut state = self.lock();
            state.slots[reactor].admission.drain(..).collect()
        };
        let dropped = local_jobs.len() + send_jobs.len();
        let contexts: Vec<u64> = local_jobs
            .iter()
            .map(|job| job.context_id)
            .chain(send_jobs.iter().map(|job| job.context_id))
            .collect();
        drop(local_jobs);
        drop(send_jobs);
        for context in contexts {
            self.note_unit_ended(context, reactor);
        }
        tls::clear_locals();
        if dropped > 0 {
            let mut state = self.lock();
            let slot = &mut state.slots[reactor];
            slot.permits = slot.permits.saturating_sub(dropped);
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

    fn report_panic(&self, context_id: u64, message: String) {
        self.lock().panics.push(PanicReport {
            context_id,
            message,
        });
    }

    pub(crate) fn is_closed(&self, context: u64) -> bool {
        self.lock().closed.contains(&context)
    }

    /// Marks `context` closed. Locals are dropped on its reactor once no unit of that id remains.
    pub(crate) fn close_context(&self, reactor: usize, context: u64) -> Result<(), RuntimeError> {
        let clear = {
            let mut state = self.lock();
            if state.closed.contains(&context) {
                return Ok(());
            }
            if state.stop {
                return Err(RuntimeError::Rejected);
            }
            state.closed.insert(context);
            state.units.get(&context).copied().unwrap_or(0) == 0
        };
        if clear {
            self.clear_or_queue(reactor, context);
        }
        Ok(())
    }

    fn note_unit_ended(&self, context: u64, reactor: usize) {
        let clear = {
            let mut state = self.lock();
            let left = state
                .units
                .get_mut(&context)
                .map(|count| {
                    *count = count.saturating_sub(1);
                    *count
                })
                .unwrap_or(0);
            if left == 0 {
                state.units.remove(&context);
            }
            left == 0 && state.closed.contains(&context)
        };
        if clear {
            self.clear_or_queue(reactor, context);
        }
    }

    fn clear_or_queue(&self, reactor: usize, context: u64) {
        if tls::reactor() == Some(reactor)
            && let Ok(map) = tls::try_remove_locals(context)
        {
            drop(map);
            return;
        }
        self.lock().slots[reactor].clears.push(context);
        self.notify[reactor].notify_one();
    }

    fn apply_clears(&self, reactor: usize) {
        let ids = {
            let mut state = self.lock();
            std::mem::take(&mut state.slots[reactor].clears)
        };
        let mut retry = Vec::new();
        for id in ids {
            match tls::try_remove_locals(id) {
                Ok(map) => drop(map),
                Err(()) => retry.push(id),
            }
        }
        if !retry.is_empty() {
            self.lock().slots[reactor].clears.extend(retry);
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

    pub(crate) fn join_handles(&self) {
        let joins = std::mem::take(&mut self.lock().joins);
        for handle in joins {
            let _ = handle.join();
        }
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
