use std::collections::{HashSet, VecDeque};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::task::{Context as TaskContext, Poll, Wake, Waker};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use crate::job::{self, LocalBody, SendBody, SendJob, Task, TaskBody};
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
    ready: VecDeque<u64>,
    queued: HashSet<u64>,
    live: HashSet<u64>,
    permits: usize,
}

impl Slot {
    fn new() -> Self {
        Self {
            admission: VecDeque::new(),
            ready: VecDeque::new(),
            queued: HashSet::new(),
            live: HashSet::new(),
            permits: 0,
        }
    }
}

struct State {
    slots: Vec<Slot>,
    stop: bool,
    grace: bool,
    startup_reports: usize,
    startup_failed: bool,
    alive: usize,
    started: usize,
    credits: Vec<usize>,
    #[cfg(test)]
    turn_done: Vec<u64>,
    current_turn: Vec<u64>,
    thread_ids: Vec<Option<ThreadId>>,
    joins: Vec<std::thread::JoinHandle<()>>,
    last_restore: Option<Option<u64>>,
    panics: Vec<PanicReport>,
    #[cfg(test)]
    events: Vec<SchedEvent>,
}

enum Action {
    Wait,
    Turn,
    Exit,
}

enum Install {
    Send(SendJob),
    Local(crate::job::LocalJob),
}

struct TaskWaker {
    shared: Arc<Shared>,
    reactor: usize,
    task: u64,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.shared.wake_task(self.reactor, self.task);
    }
}

pub(crate) struct Shared {
    reactor_count: usize,
    capacity: usize,
    manual: bool,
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
    pub(crate) fn new(
        reactor_count: usize,
        capacity: usize,
        manual: bool,
        fail_at: Option<usize>,
    ) -> Arc<Self> {
        let slots = (0..reactor_count).map(|_| Slot::new()).collect();
        let notify = (0..reactor_count)
            .map(|_| Arc::new(Notify::new()))
            .collect();
        Arc::new(Self {
            reactor_count,
            capacity,
            manual,
            fail_at,
            next_context: AtomicU64::new(1),
            next_rr: AtomicUsize::new(0),
            next_task: AtomicU64::new(1),
            next_seq: AtomicU64::new(1),
            notify,
            cv: Condvar::new(),
            mu: Mutex::new(State {
                slots,
                stop: false,
                grace: false,
                startup_reports: 0,
                startup_failed: false,
                alive: 0,
                started: 0,
                credits: vec![0; reactor_count],
                #[cfg(test)]
                turn_done: vec![0; reactor_count],
                current_turn: vec![0; reactor_count],
                thread_ids: vec![None; reactor_count],
                joins: Vec::new(),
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
            let slot = &mut state.slots[reactor];
            if slot.permits >= self.capacity {
                return Err(RuntimeError::AdmissionFull);
            }
            slot.permits += 1;
            let task_id = self.next_task.fetch_add(1, Ordering::Relaxed);
            let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
            slot.admission.push_back(SendJob {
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
        &self,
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
            let slot = &mut state.slots[reactor];
            if slot.permits >= self.capacity {
                return Err(RuntimeError::AdmissionFull);
            }
            slot.permits += 1;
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

    pub(crate) fn last_restore(&self) -> Option<Option<u64>> {
        self.lock().last_restore
    }

    #[cfg(test)]
    pub(crate) fn events(&self) -> Vec<SchedEvent> {
        self.lock().events.clone()
    }

    #[cfg(test)]
    pub(crate) fn drive_turn(&self) {
        let start = {
            let mut state = self.lock();
            let start = state.turn_done.clone();
            for credit in &mut state.credits {
                *credit += 1;
            }
            start
        };
        self.notify_all();
        let mut state = self.lock();
        while state
            .turn_done
            .iter()
            .zip(start.iter())
            .any(|(done, was)| done == was)
        {
            state = self.wait(state);
        }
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
                // Leave the reactor parked. Join and Drop notify it. A notify here
                // would let the thread exit before the caller can observe TimedOut.
                state.grace = true;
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
                return Ok(ShutdownOutcome::TimedOut);
            }
        }
    }

    pub(crate) fn join(&self) -> Result<ShutdownOutcome, RuntimeError> {
        if self.on_reactor_thread() {
            return Err(RuntimeError::OnReactor);
        }
        // A timed-out shutdown sets grace without waking a parked reactor.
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
            match self.plan(reactor) {
                Action::Exit => {
                    drop(notified);
                    self.drop_remaining(reactor);
                    break;
                }
                Action::Wait => notified.await,
                Action::Turn => {
                    drop(notified);
                    self.run_turn(reactor);
                    self.complete_turn(reactor);
                }
            }
        }
    }

    fn plan(&self, reactor: usize) -> Action {
        let local_pending = tls::local_len() > 0;
        let mut state = self.lock();
        if state.grace {
            return Action::Exit;
        }
        let slot = &state.slots[reactor];
        let idle = slot.live.is_empty() && slot.admission.is_empty() && !local_pending;
        if state.stop && idle {
            return Action::Exit;
        }
        if self.manual {
            if state.credits[reactor] == 0 {
                return Action::Wait;
            }
            state.credits[reactor] -= 1;
            return Action::Turn;
        }
        let has_work = !slot.ready.is_empty() || !slot.admission.is_empty() || local_pending;
        if has_work { Action::Turn } else { Action::Wait }
    }

    fn run_turn(self: &Arc<Self>, reactor: usize) {
        let turn = {
            let mut state = self.lock();
            state.current_turn[reactor] += 1;
            state.current_turn[reactor]
        };
        let snapshot = {
            let mut state = self.lock();
            let slot = &mut state.slots[reactor];
            let batch: Vec<u64> = slot.ready.drain(..).collect();
            for id in &batch {
                slot.queued.remove(id);
            }
            batch
        };
        for task_id in snapshot {
            self.poll_one(reactor, task_id, turn);
        }
        if let Some(install) = self.take_admission(reactor) {
            self.install(reactor, install, turn);
        }
    }

    fn poll_one(self: &Arc<Self>, reactor: usize, task_id: u64, turn: u64) {
        let Some(mut task) = tls::remove_task(task_id) else {
            return;
        };
        self.record_poll(turn, task_id);
        let previous = tls::replace_current(Some(task.context_id));
        let _epoch = tls::bump_epoch();
        let waker = Waker::from(Arc::new(TaskWaker {
            shared: Arc::clone(self),
            reactor,
            task: task_id,
        }));
        let mut context = TaskContext::from_waker(&waker);
        let polled = panic::catch_unwind(AssertUnwindSafe(|| match &mut task.body {
            TaskBody::Callback(slot) => {
                if let Some(callback) = slot.take() {
                    callback();
                }
                Poll::Ready(())
            }
            TaskBody::Future(future) => future.as_mut().poll(&mut context),
        }));
        tls::replace_current(previous);
        self.record_restore(previous);
        match polled {
            Ok(Poll::Pending) => tls::insert_task(task),
            Ok(Poll::Ready(())) => {
                self.retire(reactor, task_id);
                drop(task);
            }
            Err(payload) => {
                self.report_panic(task.context_id, panic_message(&payload));
                self.retire(reactor, task_id);
                drop(task);
            }
        }
    }

    fn take_admission(&self, reactor: usize) -> Option<Install> {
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

    fn install(&self, reactor: usize, install: Install, turn: u64) {
        let (task_id, context_id, body) = match install {
            Install::Send(job) => (job.task_id, job.context_id, send_body(job.body)),
            Install::Local(job) => (job.task_id, job.context_id, local_body(job.body)),
        };
        tls::insert_task(Task {
            id: task_id,
            context_id,
            body,
        });
        let mut state = self.lock();
        let slot = &mut state.slots[reactor];
        slot.live.insert(task_id);
        if slot.queued.insert(task_id) {
            slot.ready.push_back(task_id);
        }
        #[cfg(test)]
        state.events.push(SchedEvent {
            turn,
            kind: SchedKind::Spawn { task: task_id },
        });
        #[cfg(not(test))]
        let _ = turn;
    }

    fn wake_task(&self, reactor: usize, task: u64) {
        {
            let mut state = self.lock();
            if state.grace {
                return;
            }
            let slot = &mut state.slots[reactor];
            if slot.live.contains(&task) && slot.queued.insert(task) {
                slot.ready.push_back(task);
            }
        }
        self.notify[reactor].notify_one();
    }

    fn retire(&self, reactor: usize, task_id: u64) {
        let mut state = self.lock();
        let slot = &mut state.slots[reactor];
        slot.ready.retain(|id| *id != task_id);
        slot.queued.remove(&task_id);
        if slot.live.remove(&task_id) {
            slot.permits = slot.permits.saturating_sub(1);
        }
    }

    fn drop_remaining(&self, reactor: usize) {
        let local_jobs = tls::drain_local();
        let tasks: Vec<Task> = tls::task_ids()
            .into_iter()
            .filter_map(tls::remove_task)
            .collect();
        let send_jobs: Vec<SendJob> = {
            let mut state = self.lock();
            state.slots[reactor].admission.drain(..).collect()
        };
        drop(local_jobs);
        drop(tasks);
        drop(send_jobs);
        tls::clear_locals();
        let mut state = self.lock();
        let slot = &mut state.slots[reactor];
        slot.ready.clear();
        slot.queued.clear();
        slot.live.clear();
        slot.permits = 0;
    }

    fn complete_turn(&self, reactor: usize) {
        #[cfg(test)]
        {
            self.lock().turn_done[reactor] += 1;
        }
        #[cfg(not(test))]
        let _ = reactor;
        self.cv.notify_all();
    }

    fn record_poll(&self, turn: u64, task: u64) {
        #[cfg(test)]
        self.lock().events.push(SchedEvent {
            turn,
            kind: SchedKind::Poll { task },
        });
        #[cfg(not(test))]
        {
            let _ = (turn, task);
        }
    }

    fn record_restore(&self, restored: Option<u64>) {
        self.lock().last_restore = Some(restored);
    }

    fn report_panic(&self, context_id: u64, message: String) {
        self.lock().panics.push(PanicReport {
            context_id,
            message,
        });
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
