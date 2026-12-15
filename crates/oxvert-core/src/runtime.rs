use std::fmt;
use std::marker::PhantomData;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tokio::runtime::Builder as TokioBuilder;
use tokio::task::LocalSet;

use crate::context::ContextSend;
use crate::resource::{CloseOutcome, ResourceScope, ResourceScopeSend};
#[cfg(test)]
use crate::schedule::SchedEvent;
use crate::schedule::{self, Shared};
use crate::tls;

/// Failure while starting reactor threads. Any thread that already started has exited.
#[derive(Debug)]
pub struct StartError {
    pub started: usize,
    pub live: usize,
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "reactor startup failed after {} thread(s) started; {} still live",
            self.started, self.live
        )
    }
}

impl std::error::Error for StartError {}

/// A panic caught at an outermost poll, callback, task destructor, or context-local destructor.
///
/// `context_id` is 0 when the panic belongs to a reactor thread rather than one context.
/// Context ids allocated for user contexts start at 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanicReport {
    pub context_id: u64,
    pub message: String,
}

/// A runtime-wide report. Panic reports and implicit scope-close outcomes share
/// one bounded queue and retain their recording order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeReport {
    Panic(PanicReport),
    ResourceScope {
        scope_id: u64,
        outcome: CloseOutcome,
        implicit: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    AdmissionFull,
    Rejected,
    OnReactor,
    WrongContext,
    NotOnReactor,
    /// `with_locals` was called while this reactor already lent a local map.
    LocalsBusy,
    /// The context was closed. Dropping a handle does not close it.
    Closed,
    /// A reactor thread panicked. Submissions for its contexts are rejected.
    Failed,
    /// A close hook tried to wait for the scope whose close sequence is running it.
    ReentrantClose,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::AdmissionFull => "admission is full",
            Self::Rejected => "submission rejected because stop was requested",
            Self::OnReactor => "shutdown or join was called on a reactor thread",
            Self::WrongContext => "context locals are not current",
            Self::NotOnReactor => "the call is not on this context's reactor thread",
            Self::LocalsBusy => "context locals are already borrowed",
            Self::Closed => "the context is closed",
            Self::Failed => "a reactor thread panicked",
            Self::ReentrantClose => "a close hook cannot close its own scope",
        };
        formatter.write_str(text)
    }
}

impl std::error::Error for RuntimeError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShutdownOutcome {
    Stopped,
    /// All threads exited, but at least one reactor failed.
    StoppedWithFailures,
    TimedOut,
}

/// Builds a runtime. Reactor count, capacity, and the shutdown deadline stay caller-supplied.
#[derive(Debug, Clone)]
pub struct Builder {
    reactors: usize,
    capacity: usize,
    report_capacity: usize,
    scope_capacity: usize,
    #[cfg(test)]
    fail_reactor: Option<usize>,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    pub fn new() -> Self {
        Self {
            reactors: 1,
            capacity: 32,
            report_capacity: 256,
            scope_capacity: 4096,
            #[cfg(test)]
            fail_reactor: None,
        }
    }

    pub fn reactors(mut self, reactors: usize) -> Self {
        self.reactors = reactors;
        self
    }

    /// Maximum admitted tasks per reactor, including Pending tasks.
    pub fn capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity;
        self
    }

    #[cfg(test)]
    pub fn fail_reactor(mut self, index: usize) -> Self {
        self.fail_reactor = Some(index);
        self
    }

    /// Maximum retained runtime reports of all kinds (default 256).
    /// Overflow evicts the oldest report and increments the relevant drop counters.
    pub fn panic_report_capacity(mut self, capacity: usize) -> Self {
        self.report_capacity = capacity;
        self
    }

    /// Maximum retained runtime reports of all kinds (default 256).
    pub fn report_capacity(mut self, capacity: usize) -> Self {
        self.report_capacity = capacity;
        self
    }

    /// Maximum live tasks, hooks, and child scopes tracked by one resource scope.
    pub fn scope_capacity(mut self, capacity: usize) -> Self {
        self.scope_capacity = capacity;
        self
    }

    pub fn build(self) -> Result<Runtime, StartError> {
        if self.reactors == 0 {
            return Err(StartError {
                started: 0,
                live: 0,
            });
        }
        #[cfg(test)]
        let fail_at = self.fail_reactor;
        #[cfg(not(test))]
        let fail_at = None;
        let shared = Shared::new(
            self.reactors,
            self.capacity,
            self.report_capacity,
            self.scope_capacity,
            fail_at,
        );
        let mut joins = Vec::with_capacity(self.reactors);
        for index in 0..self.reactors {
            let thread_shared = Arc::clone(&shared);
            match thread::Builder::new()
                .name(format!("oxvert-{index}"))
                .spawn(move || reactor_main(thread_shared, index))
            {
                Ok(handle) => joins.push(handle),
                Err(_) => {
                    fail_partial(&shared, joins);
                    return Err(startup_error(&shared));
                }
            }
        }
        shared.store_joins(joins);
        if shared.wait_startup().is_err() {
            return Err(startup_error(&shared));
        }
        Ok(Runtime {
            shared,
            _not_send: PhantomData,
        })
    }
}

fn fail_partial(shared: &Arc<Shared>, joins: Vec<JoinHandle<()>>) {
    shared.request_immediate_stop();
    shared.store_joins(joins);
    let _ = shared.join_handles();
}

fn startup_error(shared: &Shared) -> StartError {
    StartError {
        started: shared.started(),
        live: shared.alive(),
    }
}

fn reactor_main(shared: Arc<Shared>, index: usize) {
    let reporter = Arc::clone(&shared);
    let result = panic::catch_unwind(AssertUnwindSafe(|| reactor_body(shared, index)));
    if let Err(payload) = result {
        reporter.record_thread_panic(index, &payload);
        panic::resume_unwind(payload);
    }
}

fn reactor_body(shared: Arc<Shared>, index: usize) {
    struct Leave {
        shared: Arc<Shared>,
        index: usize,
    }
    impl Drop for Leave {
        fn drop(&mut self) {
            tls::set_reactor(None);
            schedule::set_session(None);
            if thread::panicking() {
                self.shared.mark_reactor_failed(self.index);
            }
            self.shared.thread_left();
        }
    }

    let _leave = Leave {
        shared: Arc::clone(&shared),
        index,
    };
    shared.thread_entered(index, thread::current().id());
    tls::set_reactor(Some(index));
    schedule::set_session(Some(Arc::clone(&shared)));
    if shared.fail_at() == Some(index) || shared.stop_requested() {
        shared.report_startup(true);
        return;
    }
    let tokio = match TokioBuilder::new_current_thread().enable_time().build() {
        Ok(runtime) => runtime,
        Err(_) => {
            shared.report_startup(true);
            return;
        }
    };
    shared.report_startup(false);
    // Declared before `local`, so it runs after the LocalSet drops its tasks.
    let _clear_locals = ClearLocals {
        shared: Arc::clone(&shared),
        reactor: index,
    };
    let local = LocalSet::new();
    let shared_loop = Arc::clone(&shared);
    tokio.block_on(local.run_until(async move {
        shared_loop.run_loop(index).await;
    }));
}

/// Drops every context map after the reactor's tasks have been dropped.
struct ClearLocals {
    shared: Arc<Shared>,
    reactor: usize,
}

impl Drop for ClearLocals {
    fn drop(&mut self) {
        #[cfg(test)]
        self.shared.note_cleared_current(tls::current());
        if thread::panicking() {
            self.shared.mark_reactor_failed(self.reactor);
        }
        let maps = tls::take_all_locals();
        for (id, map) in maps {
            self.shared.drop_locals(id, map);
        }
        self.shared.context_closed_scopes_for_reactor(self.reactor);
    }
}

/// Owner of the runtime. It is `!Send` and stays on the creating thread.
pub struct Runtime {
    shared: Arc<Shared>,
    _not_send: PhantomData<*const ()>,
}

impl Runtime {
    pub fn submit_handle(&self) -> SubmitHandle {
        SubmitHandle {
            shared: Arc::clone(&self.shared),
        }
    }

    pub fn create_context(&self) -> ContextSend {
        let state = self.shared.open_context(caller_reactor(&self.shared));
        ContextSend::from_state(state, Arc::clone(&self.shared))
    }

    /// Creates a context and its root resource scope.
    pub fn create_scope(&self) -> Result<ResourceScope, RuntimeError> {
        ResourceScope::new_root(self.create_context(), self.shared.scope_capacity())
    }

    /// Requests stop and waits up to `deadline` for every reactor thread to exit.
    ///
    /// `TimedOut` means only that this caller stopped waiting; the runtime still
    /// owns the reactor threads. A `deadline` too large to add to the current
    /// `Instant` is treated as no deadline. This call blocks the current thread.
    pub fn shutdown(&self, deadline: Duration) -> Result<ShutdownOutcome, RuntimeError> {
        self.shared.shutdown(deadline)
    }

    pub fn join(&self) -> Result<ShutdownOutcome, RuntimeError> {
        self.shared.join()
    }

    pub fn reactors_alive(&self) -> usize {
        self.shared.alive()
    }

    pub fn permits_in_use(&self) -> usize {
        self.shared.permits()
    }

    #[cfg(test)]
    pub(crate) fn reactor_thread_id(&self, reactor: usize) -> Option<thread::ThreadId> {
        self.shared.reactor_thread(reactor)
    }

    /// Snapshot retained reports, including reports from contexts whose handles are gone.
    pub fn panic_reports(&self) -> Vec<PanicReport> {
        self.shared.panic_reports()
    }

    /// Snapshot all retained runtime reports in recording order.
    pub fn reports(&self) -> Vec<RuntimeReport> {
        self.shared.reports()
    }

    /// Removes all currently retained runtime reports in recording order.
    pub fn take_reports(&self) -> Vec<RuntimeReport> {
        self.shared.take_reports()
    }

    /// Removes and returns all currently retained reports in recording order.
    pub fn take_panic_reports(&self) -> Vec<PanicReport> {
        self.shared.take_panic_reports()
    }

    /// Reports evicted by the capacity limit. Draining does not reset this counter.
    pub fn dropped_panic_reports(&self) -> u64 {
        self.shared.dropped_panic_reports()
    }

    /// Reports of any kind evicted by the shared runtime report capacity.
    pub fn dropped_reports(&self) -> u64 {
        self.shared.dropped_reports()
    }

    #[cfg(test)]
    pub fn last_restore(&self) -> Option<Option<u64>> {
        self.shared.last_restore()
    }

    #[cfg(test)]
    pub(crate) fn events(&self) -> Vec<SchedEvent> {
        self.shared.events()
    }

    #[cfg(test)]
    pub fn threads_started(&self) -> usize {
        self.shared.started()
    }

    #[cfg(test)]
    pub fn ended_units(&self) -> u64 {
        self.shared.ended_units()
    }

    #[cfg(test)]
    pub(crate) fn clear_current(&self) -> Option<Option<u64>> {
        self.shared.clear_current()
    }

    /// Panics this reactor on its next loop turn. The thread failure stays observable.
    #[cfg(test)]
    pub(crate) fn panic_reactor(&self, reactor: usize) {
        self.shared.arm_bomb(reactor);
    }
}

/// Dropping the owner requests stop, then joins every reactor thread from the
/// creating thread.
///
/// The join is synchronous and has no deadline: it blocks the current thread
/// until each reactor has dropped its remaining work and exited. `shutdown`
/// blocks the same way, up to its deadline. Because `Runtime` is `!Send`, it is
/// dropped on the thread that created it: create it on a thread that does not
/// drive another executor's tasks, not inside an async task of another runtime.
impl Drop for Runtime {
    fn drop(&mut self) {
        self.shared.drop_owner();
    }
}

/// `Send` handle that can submit work. Dropping it does not shut the runtime down.
#[derive(Clone)]
pub struct SubmitHandle {
    shared: Arc<Shared>,
}

impl SubmitHandle {
    pub fn create_context(&self) -> ContextSend {
        let state = self.shared.open_context(caller_reactor(&self.shared));
        ContextSend::from_state(state, Arc::clone(&self.shared))
    }

    /// Creates a context and its root resource scope.
    pub fn create_scope(&self) -> Result<ResourceScopeSend, RuntimeError> {
        ResourceScopeSend::new_root(self.create_context(), self.shared.scope_capacity())
    }

    pub fn reactors_alive(&self) -> usize {
        self.shared.alive()
    }
}

/// Reactor index of this runtime when the caller is already on one of its threads.
fn caller_reactor(shared: &Arc<Shared>) -> Option<usize> {
    if schedule::on_runtime(shared) {
        tls::reactor()
    } else {
        None
    }
}

impl fmt::Debug for SubmitHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SubmitHandle")
    }
}
