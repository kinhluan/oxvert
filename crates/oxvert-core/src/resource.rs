use std::any::Any;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::task::{Context as TaskContext, Poll};
use std::time::{Duration, Instant};

use tokio::sync::{Notify, oneshot};
use tokio::time::{Sleep, sleep_until};

use crate::context::ContextSend;
use crate::job::SendFuture;
use crate::runtime::RuntimeError;
use crate::schedule::Shared;
use crate::tls;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloseOutcome {
    Closed,
    ClosedWithFailures(Vec<CloseFailure>),
    /// This caller's wait ended first. Cleanup can still be running.
    TimedOut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseFailure {
    pub scope_id: u64,
    pub kind: CloseFailureKind,
    pub index: Option<usize>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseFailureKind {
    HookError,
    HookPanic,
    HookCancelledAtDeadline,
    HookSkippedAtDeadline,
    HookSkippedContextClosed,
    TaskDestructorPanic,
}

pub type ScopeCloseFuture =
    Pin<Box<dyn Future<Output = Result<CloseOutcome, RuntimeError>> + Send + 'static>>;

type HookFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'static>>;
type HookFactory = Box<dyn FnOnce() -> HookFuture + Send + 'static>;
type TaskFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

struct HookEntry {
    index: usize,
    factory: Option<HookFactory>,
}

struct TaskEntry {
    cancel: Option<oneshot::Sender<()>>,
    done: oneshot::Receiver<()>,
}

#[derive(Default)]
struct Entries {
    tasks: std::collections::HashMap<usize, TaskEntry>,
    children: Vec<Arc<ScopeState>>,
    hooks: Vec<HookEntry>,
    failures: Vec<CloseFailure>,
    next_index: usize,
}

#[derive(Clone, Copy)]
enum CleanupDeadline {
    Unset,
    Unlimited,
    At(Instant),
}

pub(crate) struct ScopeState {
    pub(crate) id: u64,
    context: ContextSend,
    shared: Arc<Shared>,
    capacity: usize,
    lifecycle: super::scope_lifecycle::ScopeLifecycle,
    entries: Mutex<Entries>,
    parent: Mutex<Option<Weak<ScopeState>>>,
    deadline: Mutex<CleanupDeadline>,
    implicit: AtomicBool,
    cleanup_started: AtomicBool,
    forced: AtomicBool,
    force_notify: Arc<Notify>,
    completion_notify: Arc<Notify>,
    final_outcome: Mutex<Option<Arc<CloseOutcome>>>,
    start_error: Mutex<Option<RuntimeError>>,
    wait_cv: Condvar,
    user_handles: AtomicUsize,
    /// Serializes context-close sweeps and the decision to finish after one.
    /// A registration still publishing when the context closes repeats the
    /// sweep once it ends, so its entry is reported instead of lost.
    sweep: Mutex<()>,
}

impl ScopeState {
    fn new(context: ContextSend, capacity: usize, parent: Option<Weak<ScopeState>>) -> Arc<Self> {
        let shared = Arc::clone(&context.shared);
        let state = Arc::new(Self {
            id: shared.next_scope_id(),
            context,
            shared: Arc::clone(&shared),
            capacity,
            lifecycle: super::scope_lifecycle::ScopeLifecycle::new(),
            entries: Mutex::new(Entries::default()),
            parent: Mutex::new(parent),
            deadline: Mutex::new(CleanupDeadline::Unset),
            implicit: AtomicBool::new(false),
            cleanup_started: AtomicBool::new(false),
            forced: AtomicBool::new(false),
            force_notify: Arc::new(Notify::new()),
            completion_notify: Arc::new(Notify::new()),
            final_outcome: Mutex::new(None),
            start_error: Mutex::new(None),
            wait_cv: Condvar::new(),
            user_handles: AtomicUsize::new(0),
            sweep: Mutex::new(()),
        });
        shared.register_scope(&state);
        state
    }

    pub(crate) fn context_id(&self) -> u64 {
        self.context.id()
    }

    pub(crate) fn reactor_id(&self) -> usize {
        self.context.reactor_id()
    }

    pub(crate) fn is_root(&self) -> bool {
        self.parent
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .as_ref()
            .and_then(Weak::upgrade)
            .is_none()
    }

    fn add_user_handle(&self) {
        self.user_handles.fetch_add(1, Ordering::Relaxed);
    }

    fn drop_user_handle(self: &Arc<Self>) {
        if self.user_handles.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.request_close(CleanupDeadline::Unlimited, true);
        }
    }

    fn begin_registration(&self) -> Result<(), RuntimeError> {
        match self.lifecycle.begin_registration(self.capacity) {
            Ok(()) => Ok(()),
            Err(super::scope_lifecycle::RegistrationError::Closed) => Err(RuntimeError::Closed),
            Err(super::scope_lifecycle::RegistrationError::Full) => {
                Err(RuntimeError::AdmissionFull)
            }
        }
    }

    fn finish_registration(self: &Arc<Self>) {
        if self.lifecycle.finish_registration() {
            self.start_cleanup();
        }
    }

    fn request_close(self: &Arc<Self>, deadline: CleanupDeadline, implicit: bool) {
        {
            let mut current = self.deadline.lock().unwrap_or_else(|err| err.into_inner());
            if matches!(*current, CleanupDeadline::Unset) {
                *current = deadline;
                self.implicit.store(implicit, Ordering::Release);
            }
        }
        match self.lifecycle.close() {
            super::scope_lifecycle::CloseAction::Start => self.start_cleanup(),
            super::scope_lifecycle::CloseAction::Wait
            | super::scope_lifecycle::CloseAction::AlreadyClosing => {}
        }
    }

    fn start_cleanup(self: &Arc<Self>) {
        if self
            .cleanup_started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let state = Arc::clone(self);
        let future: SendFuture = Box::pin(async move {
            state.run_cleanup().await;
        });
        match self
            .shared
            .enqueue_control(Arc::clone(&self.context.state), future)
        {
            Ok(()) => {}
            // The reactor cannot run cleanup, and context teardown has run or
            // will run without it. Skip and report the hooks here instead.
            Err(RuntimeError::Closed | RuntimeError::Rejected) => self.sweep_after_context_close(),
            Err(error) => self.set_start_error(error),
        }
    }

    fn set_start_error(&self, error: RuntimeError) {
        *self
            .start_error
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(error);
        self.completion_notify.notify_waiters();
        self.notify_blocking_waiters();
    }

    /// `close_blocking` checks its conditions while holding `final_outcome`.
    /// Taking that lock before notifying prevents a wakeup from landing between
    /// the waiter's check and its wait.
    fn notify_blocking_waiters(&self) {
        let _guard = self
            .final_outcome
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        self.wait_cv.notify_all();
    }

    fn start_error(&self) -> Option<RuntimeError> {
        *self
            .start_error
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn final_outcome(&self) -> Option<Arc<CloseOutcome>> {
        self.final_outcome
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn record_failure(&self, failure: CloseFailure) {
        self.entries
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .failures
            .push(failure);
    }

    fn allocate_index(&self) -> usize {
        let mut entries = self.entries.lock().unwrap_or_else(|err| err.into_inner());
        let index = entries.next_index;
        entries.next_index = entries.next_index.saturating_add(1);
        index
    }

    fn finish_task(&self, index: usize) {
        self.entries
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .tasks
            .remove(&index);
        self.lifecycle.release_entry();
    }

    fn record_task_drop_panic(&self, index: usize, payload: Box<dyn Any + Send>) {
        let message = panic_text(&payload);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(payload)));
        self.record_failure(CloseFailure {
            scope_id: self.id,
            kind: CloseFailureKind::TaskDestructorPanic,
            index: Some(index),
            message: message.clone(),
        });
        self.shared.push_detached(self.context.id(), message);
    }

    fn detach_child(&self, child_id: u64) {
        let removed = {
            let mut entries = self.entries.lock().unwrap_or_else(|err| err.into_inner());
            if let Some(position) = entries
                .children
                .iter()
                .position(|child| child.id == child_id)
            {
                entries.children.remove(position);
                true
            } else {
                false
            }
        };
        if removed {
            self.lifecycle.release_entry();
        }
    }

    fn finish(&self) {
        let failures = std::mem::take(
            &mut self
                .entries
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .failures,
        );
        let outcome = if failures.is_empty() {
            CloseOutcome::Closed
        } else {
            CloseOutcome::ClosedWithFailures(failures)
        };
        let outcome = Arc::new(outcome);
        let mut final_outcome = self
            .final_outcome
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        if final_outcome.is_some() {
            return;
        }
        *final_outcome = Some(Arc::clone(&outcome));
        drop(final_outcome);
        self.completion_notify.notify_waiters();
        self.wait_cv.notify_all();
        if let Some(parent) = self
            .parent
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .take()
            .and_then(|parent| parent.upgrade())
        {
            parent.detach_child(self.id);
        }
        self.shared.unregister_scope(self.id);
        if self.implicit.load(Ordering::Acquire)
            || matches!(
                outcome.as_ref(),
                CloseOutcome::ClosedWithFailures(failures)
                    if failures.iter().any(|failure| failure.kind == CloseFailureKind::HookSkippedContextClosed)
            )
        {
            self.shared.push_scope_report(
                self.id,
                (*outcome).clone(),
                self.implicit.load(Ordering::Acquire),
            );
        }
    }

    pub(crate) fn notify_reactor_failed(&self) {
        if self.final_outcome().is_none() {
            self.set_start_error(RuntimeError::Failed);
        }
        self.completion_notify.notify_waiters();
        self.notify_blocking_waiters();
    }

    fn force(self: &Arc<Self>) {
        if self.forced.swap(true, Ordering::AcqRel) {
            return;
        }
        self.force_notify.notify_waiters();
        let children = self
            .entries
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .children
            .clone();
        for child in children {
            child.force();
        }
    }

    async fn run_cleanup(self: Arc<Self>) {
        let deadline = *self.deadline.lock().unwrap_or_else(|err| err.into_inner());
        let children = self
            .entries
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .children
            .clone();

        for child in children.into_iter().rev() {
            child.request_close(deadline, false);
            match ChildCloseWait::new(Arc::clone(&self), child).await {
                Ok(CloseOutcome::Closed) => {}
                Ok(CloseOutcome::ClosedWithFailures(failures)) => {
                    self.entries
                        .lock()
                        .unwrap_or_else(|err| err.into_inner())
                        .failures
                        .extend(failures);
                }
                Ok(CloseOutcome::TimedOut) => unreachable!("internal child wait has no timeout"),
                Err(error) => {
                    self.set_start_error(error);
                    return;
                }
            }
        }

        let tasks = {
            let mut entries = self.entries.lock().unwrap_or_else(|err| err.into_inner());
            std::mem::take(&mut entries.tasks)
        };
        let mut completions = Vec::with_capacity(tasks.len());
        for (_, mut task) in tasks {
            if let Some(cancel) = task.cancel.take() {
                let _ = cancel.send(());
            }
            completions.push(task.done);
        }
        for completion in completions {
            let _ = completion.await;
        }

        let hooks = {
            let mut entries = self.entries.lock().unwrap_or_else(|err| err.into_inner());
            std::mem::take(&mut entries.hooks)
        };
        let mut hooks = hooks.into_iter().rev().peekable();
        while let Some(mut hook) = hooks.next() {
            if self.is_forced_or_expired(deadline) {
                self.force();
                self.record_skipped_hook(hook.index, CloseFailureKind::HookSkippedAtDeadline);
                for skipped in hooks {
                    self.record_skipped_hook(
                        skipped.index,
                        CloseFailureKind::HookSkippedAtDeadline,
                    );
                }
                break;
            }
            let Some(factory) = hook.factory.take() else {
                continue;
            };
            let previous = tls::replace_scope_hook(Some(self.id));
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(factory));
            tls::replace_scope_hook(previous);
            let future = match made {
                Ok(future) => future,
                Err(payload) => {
                    let message = panic_text(&payload);
                    let _ =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(payload)));
                    self.record_hook_panic(hook.index, message);
                    self.lifecycle.release_entry();
                    continue;
                }
            };
            match HookWait::new(
                self.id,
                hook.index,
                future,
                deadline,
                Arc::clone(&self.force_notify),
                Arc::clone(&self),
            )
            .await
            {
                HookWaitResult::Complete(Ok(())) => self.lifecycle.release_entry(),
                HookWaitResult::Complete(Err(message)) => {
                    self.record_failure(CloseFailure {
                        scope_id: self.id,
                        kind: CloseFailureKind::HookError,
                        index: Some(hook.index),
                        message,
                    });
                    self.lifecycle.release_entry();
                }
                HookWaitResult::Panicked(message) => {
                    self.record_hook_panic(hook.index, message);
                    self.lifecycle.release_entry();
                }
                HookWaitResult::Forced => {
                    self.record_skipped_hook(hook.index, CloseFailureKind::HookCancelledAtDeadline);
                    self.lifecycle.release_entry();
                    for skipped in hooks {
                        self.record_skipped_hook(
                            skipped.index,
                            CloseFailureKind::HookSkippedAtDeadline,
                        );
                        self.lifecycle.release_entry();
                    }
                    break;
                }
            }
        }
        self.finish();
    }

    fn is_forced_or_expired(&self, deadline: CleanupDeadline) -> bool {
        self.forced.load(Ordering::Acquire)
            || matches!(deadline, CleanupDeadline::At(deadline) if Instant::now() >= deadline)
    }

    fn record_hook_panic(&self, index: usize, message: String) {
        self.record_failure(CloseFailure {
            scope_id: self.id,
            kind: CloseFailureKind::HookPanic,
            index: Some(index),
            message: message.clone(),
        });
        self.shared.push_detached(self.context.id(), message);
    }

    fn record_skipped_hook(&self, index: usize, kind: CloseFailureKind) {
        self.record_failure(CloseFailure {
            scope_id: self.id,
            kind,
            index: Some(index),
            message: String::new(),
        });
    }

    pub(crate) fn context_closed(self: &Arc<Self>) {
        if self.final_outcome().is_some() {
            return;
        }
        // Any result is fine: the sweep below handles the entries published so
        // far, and a registration still publishing sweeps again when it ends.
        let _ = self.lifecycle.close();
        self.sweep_after_context_close();
    }

    /// Skips hooks, cancels tasks and closes children of a scope whose context
    /// can no longer run its cleanup. Finishes only when no accepted
    /// registration was still publishing before the entries were taken.
    fn sweep_after_context_close(self: &Arc<Self>) {
        let _sweep = self.sweep.lock().unwrap_or_else(|err| err.into_inner());
        if self.final_outcome().is_some() {
            return;
        }
        self.force();
        // Read before taking entries. A publisher pushes its entry before it
        // ends publication, so a zero read here means every accepted entry is
        // already in the table that is taken next. A non-zero read leaves the
        // finish to the last publisher, which calls this sweep again.
        let publishing = self.lifecycle.has_pending();
        let (hooks, tasks, children) = {
            let mut entries = self.entries.lock().unwrap_or_else(|err| err.into_inner());
            (
                std::mem::take(&mut entries.hooks),
                std::mem::take(&mut entries.tasks),
                std::mem::take(&mut entries.children),
            )
        };
        for hook in hooks {
            self.record_skipped_hook(hook.index, CloseFailureKind::HookSkippedContextClosed);
            self.lifecycle.release_entry();
        }
        for (_, mut task) in tasks {
            if let Some(cancel) = task.cancel.take() {
                let _ = cancel.send(());
            }
        }
        for child in children {
            child.context_closed();
            if let Some(outcome) = child.final_outcome()
                && let CloseOutcome::ClosedWithFailures(failures) = outcome.as_ref()
            {
                self.entries
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .failures
                    .extend(failures.iter().cloned());
            }
            self.lifecycle.release_entry();
        }
        if !publishing {
            self.finish();
        }
    }

    fn close_future(self: &Arc<Self>, timeout: Duration) -> ScopeCloseFuture {
        if tls::current_scope_hook() == Some(self.id) {
            return Box::pin(async { Err(RuntimeError::ReentrantClose) });
        }
        let wait_deadline = Instant::now().checked_add(timeout);
        let waiter = CloseWait::new(Arc::clone(self), wait_deadline);
        self.request_close(
            wait_deadline.map_or(CleanupDeadline::Unlimited, CleanupDeadline::At),
            false,
        );
        Box::pin(waiter)
    }

    fn close_blocking(self: &Arc<Self>, timeout: Duration) -> Result<CloseOutcome, RuntimeError> {
        if tls::current_scope_hook() == Some(self.id) {
            return Err(RuntimeError::ReentrantClose);
        }
        if self.shared.on_reactor_thread() {
            return Err(RuntimeError::OnReactor);
        }
        let wait_deadline = Instant::now().checked_add(timeout);
        self.request_close(
            wait_deadline.map_or(CleanupDeadline::Unlimited, CleanupDeadline::At),
            false,
        );
        let mut final_outcome = self
            .final_outcome
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        loop {
            if let Some(error) = self.start_error() {
                return Err(error);
            }
            if let Some(outcome) = final_outcome.as_ref() {
                return Ok((**outcome).clone());
            }
            if self.shared.reactor_failed(self.reactor_id()) {
                return Err(RuntimeError::Failed);
            }
            let Some(deadline) = wait_deadline else {
                final_outcome = self
                    .wait_cv
                    .wait(final_outcome)
                    .unwrap_or_else(|poison| poison.into_inner());
                continue;
            };
            let now = Instant::now();
            if now >= deadline {
                return Ok(CloseOutcome::TimedOut);
            }
            let (guard, timeout) = self
                .wait_cv
                .wait_timeout(final_outcome, deadline.saturating_duration_since(now))
                .unwrap_or_else(|poison| poison.into_inner());
            final_outcome = guard;
            if timeout.timed_out() && final_outcome.is_none() {
                return Ok(CloseOutcome::TimedOut);
            }
        }
    }

    fn add_child_state(self: &Arc<Self>) -> Result<Arc<ScopeState>, RuntimeError> {
        self.begin_registration()?;
        let child = Self::new(
            self.context.clone(),
            self.capacity,
            Some(Arc::downgrade(self)),
        );
        self.entries
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .children
            .push(Arc::clone(&child));
        self.finish_registration();
        Ok(child)
    }

    fn add_task(self: &Arc<Self>, future: TaskFuture) -> Result<(), RuntimeError> {
        self.begin_registration()?;
        let index = self.allocate_index();
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let (done_tx, done_rx) = oneshot::channel();
        self.entries
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .tasks
            .insert(
                index,
                TaskEntry {
                    cancel: Some(cancel_tx),
                    done: done_rx,
                },
            );
        let scoped = ScopeTask {
            scope: Arc::clone(self),
            index,
            future: Some(future),
            cancel: cancel_rx,
            done: Some(done_tx),
            finished: false,
        };
        let result = self.context.spawn(scoped);
        if let Err(error) = result {
            self.finish_registration();
            return Err(error);
        }
        self.finish_registration();
        Ok(())
    }

    fn add_hook<F, Fut, E>(self: &Arc<Self>, make: F) -> Result<(), RuntimeError>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), E>> + Send + 'static,
        E: fmt::Display + Send + 'static,
    {
        self.begin_registration()?;
        let index = self.allocate_index();
        let factory: HookFactory = Box::new(move || {
            Box::pin(async move { make().await.map_err(|error| error.to_string()) })
        });
        self.entries
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .hooks
            .push(HookEntry {
                index,
                factory: Some(factory),
            });
        self.finish_registration();
        Ok(())
    }
}

impl Drop for ScopeState {
    fn drop(&mut self) {
        self.shared.unregister_scope(self.id);
    }
}

struct ScopeTask {
    scope: Arc<ScopeState>,
    index: usize,
    future: Option<TaskFuture>,
    cancel: oneshot::Receiver<()>,
    done: Option<oneshot::Sender<()>>,
    finished: bool,
}

impl ScopeTask {
    fn drop_user_future(&mut self) {
        if let Some(future) = self.future.take()
            && let Err(payload) =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(future)))
        {
            self.scope.record_task_drop_panic(self.index, payload);
        }
    }

    fn finish(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.scope.finish_task(self.index);
        if let Some(done) = self.done.take() {
            let _ = done.send(());
        }
    }
}

impl Future for ScopeTask {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        if Pin::new(&mut self.cancel).poll(cx).is_ready() {
            self.drop_user_future();
            self.finish();
            return Poll::Ready(());
        }
        let poll = self
            .future
            .as_mut()
            .expect("unfinished scoped task has a future")
            .as_mut()
            .poll(cx);
        match poll {
            Poll::Ready(()) => {
                self.drop_user_future();
                self.finish();
                Poll::Ready(())
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Drop for ScopeTask {
    fn drop(&mut self) {
        self.drop_user_future();
        self.finish();
    }
}

enum HookWaitResult {
    Complete(Result<(), String>),
    Panicked(String),
    Forced,
}

struct HookWait {
    scope_id: u64,
    index: usize,
    scope: Arc<ScopeState>,
    future: Option<HookFuture>,
    deadline: CleanupDeadline,
    sleep: Option<Pin<Box<Sleep>>>,
    forced: Pin<Box<tokio::sync::futures::OwnedNotified>>,
}

impl HookWait {
    fn new(
        scope_id: u64,
        index: usize,
        future: HookFuture,
        deadline: CleanupDeadline,
        force_notify: Arc<Notify>,
        scope: Arc<ScopeState>,
    ) -> Self {
        let sleep = match deadline {
            CleanupDeadline::At(deadline) => Some(Box::pin(sleep_until(deadline.into()))),
            CleanupDeadline::Unset | CleanupDeadline::Unlimited => None,
        };
        Self {
            scope_id,
            index,
            scope,
            future: Some(future),
            deadline,
            sleep,
            forced: Box::pin(force_notify.notified_owned()),
        }
    }
}

impl Future for HookWait {
    type Output = HookWaitResult;

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        if self.scope.forced.load(Ordering::Acquire) {
            return Poll::Ready(HookWaitResult::Forced);
        }
        if self.scope.is_forced_or_expired(self.deadline) {
            self.scope.force();
            return Poll::Ready(HookWaitResult::Forced);
        }
        self.forced.as_mut().enable();
        if self.scope.forced.load(Ordering::Acquire) {
            return Poll::Ready(HookWaitResult::Forced);
        }

        let previous_hook = tls::replace_scope_hook(Some(self.scope_id));
        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.future
                .as_mut()
                .expect("hook future remains until HookWait is dropped")
                .as_mut()
                .poll(cx)
        }));
        tls::replace_scope_hook(previous_hook);
        match polled {
            Ok(Poll::Ready(result)) => return Poll::Ready(HookWaitResult::Complete(result)),
            Err(payload) => {
                let message = panic_text(&payload);
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(payload)));
                return Poll::Ready(HookWaitResult::Panicked(message));
            }
            Ok(Poll::Pending) => {}
        }

        if let Some(sleep) = self.sleep.as_mut()
            && sleep.as_mut().poll(cx).is_ready()
        {
            self.scope.force();
            return Poll::Ready(HookWaitResult::Forced);
        }
        if self.forced.as_mut().poll(cx).is_ready() {
            return Poll::Ready(HookWaitResult::Forced);
        }
        Poll::Pending
    }
}

impl Drop for HookWait {
    fn drop(&mut self) {
        if let Some(future) = self.future.take()
            && let Err(payload) =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(future)))
        {
            self.scope
                .record_hook_panic(self.index, panic_text(&payload));
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(payload)));
        }
    }
}

struct CloseWait {
    scope: Arc<ScopeState>,
    deadline: Option<Instant>,
    sleep: Option<Pin<Box<Sleep>>>,
    completion: Pin<Box<tokio::sync::futures::OwnedNotified>>,
    reactor_failure: Pin<Box<tokio::sync::futures::OwnedNotified>>,
}

impl CloseWait {
    fn new(scope: Arc<ScopeState>, deadline: Option<Instant>) -> Self {
        let completion = Box::pin(scope.completion_notify.clone().notified_owned());
        let reactor_failure = Box::pin(
            scope
                .shared
                .reactor_failure_notify(scope.reactor_id())
                .notified_owned(),
        );
        Self {
            scope,
            deadline,
            sleep: None,
            completion,
            reactor_failure,
        }
    }
}

impl Future for CloseWait {
    type Output = Result<CloseOutcome, RuntimeError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        self.completion.as_mut().enable();
        self.reactor_failure.as_mut().enable();
        if self.sleep.is_none()
            && let Some(deadline) = self.deadline
        {
            self.sleep = Some(Box::pin(sleep_until(deadline.into())));
        }
        if let Some(error) = self.scope.start_error() {
            return Poll::Ready(Err(error));
        }
        if let Some(outcome) = self.scope.final_outcome() {
            return Poll::Ready(Ok((*outcome).clone()));
        }
        if self.scope.shared.reactor_failed(self.scope.reactor_id()) {
            return Poll::Ready(Err(RuntimeError::Failed));
        }
        if let Some(sleep) = self.sleep.as_mut()
            && sleep.as_mut().poll(cx).is_ready()
        {
            return Poll::Ready(Ok(CloseOutcome::TimedOut));
        }
        if self.reactor_failure.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(RuntimeError::Failed));
        }
        if self.completion.as_mut().poll(cx).is_ready() {
            if let Some(error) = self.scope.start_error() {
                return Poll::Ready(Err(error));
            }
            if let Some(outcome) = self.scope.final_outcome() {
                return Poll::Ready(Ok((*outcome).clone()));
            }
        }
        Poll::Pending
    }
}

struct ChildCloseWait {
    parent: Arc<ScopeState>,
    child_wait: CloseWait,
    parent_force: Pin<Box<tokio::sync::futures::OwnedNotified>>,
    parent_sleep: Option<Pin<Box<Sleep>>>,
    forced: bool,
}

impl ChildCloseWait {
    fn new(parent: Arc<ScopeState>, child: Arc<ScopeState>) -> Self {
        let deadline = *parent
            .deadline
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let parent_sleep = match deadline {
            CleanupDeadline::At(deadline) => Some(Box::pin(sleep_until(deadline.into()))),
            CleanupDeadline::Unset | CleanupDeadline::Unlimited => None,
        };
        Self {
            parent_force: Box::pin(parent.force_notify.clone().notified_owned()),
            parent,
            child_wait: CloseWait::new(child, None),
            parent_sleep,
            forced: false,
        }
    }
}

impl Future for ChildCloseWait {
    type Output = Result<CloseOutcome, RuntimeError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        self.parent_force.as_mut().enable();
        if self.parent.forced.load(Ordering::Acquire) {
            self.forced = true;
        }
        if let Some(sleep) = self.parent_sleep.as_mut()
            && sleep.as_mut().poll(cx).is_ready()
        {
            self.forced = true;
        }
        if self.forced {
            self.child_wait.scope.force();
        }
        match Pin::new(&mut self.child_wait).poll(cx) {
            Poll::Ready(Ok(CloseOutcome::TimedOut)) => unreachable!("child wait has no timeout"),
            Poll::Ready(result) => return Poll::Ready(result),
            Poll::Pending => {}
        }
        if self.parent_force.as_mut().poll(cx).is_ready() {
            self.forced = true;
            self.child_wait.scope.force();
            if let Poll::Ready(result) = Pin::new(&mut self.child_wait).poll(cx) {
                return Poll::Ready(result);
            }
        }
        Poll::Pending
    }
}

fn panic_text(payload: &Box<dyn Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "panic".to_string()
    }
}

pub struct ResourceScope {
    state: Arc<ScopeState>,
    _not_send: PhantomData<*const ()>,
}

impl ResourceScope {
    pub(crate) fn new_root(context: ContextSend, capacity: usize) -> Result<Self, RuntimeError> {
        Ok(Self::from_state(ScopeState::new(context, capacity, None)))
    }

    fn from_state(state: Arc<ScopeState>) -> Self {
        state.add_user_handle();
        Self {
            state,
            _not_send: PhantomData,
        }
    }

    pub fn id(&self) -> u64 {
        self.state.id
    }

    pub fn child(&self) -> Result<Self, RuntimeError> {
        self.state.add_child_state().map(ResourceScope::from_state)
    }

    pub fn send(&self) -> ResourceScopeSend {
        self.state.add_user_handle();
        ResourceScopeSend {
            state: Arc::clone(&self.state),
        }
    }

    pub fn spawn<F>(&self, future: F) -> Result<(), RuntimeError>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.state.add_task(Box::pin(future))
    }

    pub fn on_close<F, Fut, E>(&self, hook: F) -> Result<(), RuntimeError>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), E>> + Send + 'static,
        E: fmt::Display + Send + 'static,
    {
        self.state.add_hook(hook)
    }

    /// Starts close and returns a future for the outcome. Poll this future inside
    /// a Tokio runtime with time enabled; use `close_blocking` from synchronous code.
    pub fn close(&self, timeout: Duration) -> ScopeCloseFuture {
        self.state.close_future(timeout)
    }

    pub fn close_blocking(&self, timeout: Duration) -> Result<CloseOutcome, RuntimeError> {
        self.state.close_blocking(timeout)
    }
}

impl Drop for ResourceScope {
    fn drop(&mut self) {
        self.state.drop_user_handle();
    }
}

pub struct ResourceScopeSend {
    state: Arc<ScopeState>,
}

impl ResourceScopeSend {
    pub(crate) fn new_root(context: ContextSend, capacity: usize) -> Result<Self, RuntimeError> {
        Ok(Self::from_state(ScopeState::new(context, capacity, None)))
    }

    fn from_state(state: Arc<ScopeState>) -> Self {
        state.add_user_handle();
        Self { state }
    }

    pub fn id(&self) -> u64 {
        self.state.id
    }

    #[cfg(test)]
    pub(crate) fn has_final_outcome(&self) -> bool {
        self.state.final_outcome().is_some()
    }

    pub fn child(&self) -> Result<Self, RuntimeError> {
        self.state
            .add_child_state()
            .map(ResourceScopeSend::from_state)
    }

    pub fn send(&self) -> Self {
        self.state.add_user_handle();
        Self {
            state: Arc::clone(&self.state),
        }
    }

    pub fn spawn<F>(&self, future: F) -> Result<(), RuntimeError>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.state.add_task(Box::pin(future))
    }

    pub fn on_close<F, Fut, E>(&self, hook: F) -> Result<(), RuntimeError>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), E>> + Send + 'static,
        E: fmt::Display + Send + 'static,
    {
        self.state.add_hook(hook)
    }

    /// Starts close and returns a future for the outcome. Poll this future inside
    /// a Tokio runtime with time enabled; use `close_blocking` from synchronous code.
    pub fn close(&self, timeout: Duration) -> ScopeCloseFuture {
        self.state.close_future(timeout)
    }

    pub fn close_blocking(&self, timeout: Duration) -> Result<CloseOutcome, RuntimeError> {
        self.state.close_blocking(timeout)
    }
}

impl Clone for ResourceScopeSend {
    fn clone(&self) -> Self {
        self.state.add_user_handle();
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

impl Drop for ResourceScopeSend {
    fn drop(&mut self) {
        self.state.drop_user_handle();
    }
}

impl fmt::Debug for ResourceScope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResourceScope")
            .field("id", &self.id())
            .finish()
    }
}

impl fmt::Debug for ResourceScopeSend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResourceScopeSend")
            .field("id", &self.id())
            .finish()
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;
    use crate::runtime::Builder;

    /// A registration accepted before the context closed, but not yet in the
    /// entry table, must still be reported once it is published.
    #[test]
    fn hook_published_while_context_closes_is_reported() {
        let runtime = Builder::new().build().expect("runtime");
        let scope = runtime.create_scope().expect("scope");
        let state = Arc::clone(&scope.state);

        // Another thread has been admitted but has not pushed its hook yet.
        state.begin_registration().expect("registration admitted");
        let index = state.allocate_index();

        state.context.close().expect("close context");
        let deadline = Instant::now() + Duration::from_secs(2);
        while !state.forced.load(Ordering::Acquire) {
            assert!(
                Instant::now() < deadline,
                "context close did not sweep the scope"
            );
            std::thread::yield_now();
        }
        assert!(
            state.final_outcome().is_none(),
            "scope finished while a registration was still publishing"
        );

        state.entries.lock().unwrap().hooks.push(HookEntry {
            index,
            factory: Some(Box::new(|| Box::pin(async { Ok(()) }))),
        });
        state.finish_registration();

        let outcome = state
            .final_outcome()
            .expect("last publisher finishes the scope");
        assert!(
            matches!(
                outcome.as_ref(),
                CloseOutcome::ClosedWithFailures(failures)
                    if failures.iter().any(|failure| {
                        failure.kind == CloseFailureKind::HookSkippedContextClosed
                            && failure.index == Some(index)
                    })
            ),
            "late hook is missing from the outcome: {outcome:?}"
        );
        assert_eq!(
            scope.close_blocking(Duration::from_secs(2)),
            Ok((*outcome).clone()),
            "every caller observes the same final outcome"
        );
        drop(scope);
        runtime.shutdown(Duration::from_secs(2)).expect("shutdown");
    }
}
