use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskContext, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use crate::context::{Context, current_context_id, unit_epoch};
use crate::runtime::{Builder, Runtime, RuntimeError, ShutdownOutcome};
use crate::schedule::{SchedEvent, SchedKind};
use crate::tls;
use crate::{join_from_current_thread, shutdown_from_current_thread};

fn auto(reactors: usize, capacity: usize) -> Runtime {
    Builder::new()
        .reactors(reactors)
        .capacity(capacity)
        .build()
        .unwrap()
}

fn drive_until(runtime: &Runtime, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > Duration::from_secs(2) {
            panic!("timed out waiting for reactor: {:?}", runtime.events());
        }
        thread::sleep(Duration::from_millis(1));
    }
}

fn wait_flag(flag: &AtomicBool) {
    let start = Instant::now();
    while !flag.load(Ordering::SeqCst) {
        if start.elapsed() > Duration::from_secs(2) {
            panic!("timed out waiting for reactor");
        }
        thread::sleep(Duration::from_millis(1));
    }
}

fn spawns(events: &[SchedEvent]) -> Vec<(u64, u64)> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            SchedKind::Spawn { task } => Some((event.turn, task)),
            SchedKind::Poll { .. } => None,
        })
        .collect()
}

fn polls(events: &[SchedEvent]) -> Vec<(u64, u64)> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            SchedKind::Poll { task } => Some((event.turn, task)),
            SchedKind::Spawn { .. } => None,
        })
        .collect()
}

struct Gate {
    go: Arc<AtomicBool>,
    waker: Arc<Mutex<Option<Waker>>>,
    polls: Arc<AtomicUsize>,
    started: Arc<AtomicBool>,
    dropped_on: Arc<Mutex<Option<thread::ThreadId>>>,
}

impl Gate {
    fn pending() -> Self {
        Self {
            go: Arc::new(AtomicBool::new(false)),
            waker: Arc::new(Mutex::new(None)),
            polls: Arc::new(AtomicUsize::new(0)),
            started: Arc::new(AtomicBool::new(false)),
            dropped_on: Arc::new(Mutex::new(None)),
        }
    }

    fn wake(&self) {
        self.go.store(true, Ordering::SeqCst);
        if let Some(waker) = self.waker.lock().unwrap().take() {
            waker.wake();
        }
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        *self.dropped_on.lock().unwrap() = Some(thread::current().id());
    }
}

impl Future for Gate {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<()> {
        let gate = self.get_mut();
        gate.polls.fetch_add(1, Ordering::SeqCst);
        gate.started.store(true, Ordering::SeqCst);
        if gate.go.load(Ordering::SeqCst) {
            return Poll::Ready(());
        }
        *gate.waker.lock().unwrap() = Some(context.waker().clone());
        Poll::Pending
    }
}

#[test]
fn package_name_matches_manifest() {
    assert_eq!(env!("CARGO_PKG_NAME"), "oxvert-core");
}

#[test]
fn scope_cancels_tasks_before_running_lifo_hooks() {
    use crate::resource::CloseOutcome;
    use std::future::pending;

    type Events = Arc<Mutex<Vec<(String, Option<u64>)>>>;
    struct ObserveDrop(Events);
    impl Drop for ObserveDrop {
        fn drop(&mut self) {
            self.0
                .lock()
                .unwrap()
                .push(("task-drop".to_string(), current_context_id()));
        }
    }

    let runtime = auto(1, 1);
    let scope = runtime.create_scope().unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let (started_tx, started_rx) = std::sync::mpsc::channel();

    scope
        .spawn({
            let events = Arc::clone(&events);
            async move {
                let _drop = ObserveDrop(events);
                let _ = started_tx.send(());
                pending::<()>().await;
            }
        })
        .unwrap();
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("scoped task should start before close");
    for label in ["first", "second"] {
        scope
            .on_close({
                let events = Arc::clone(&events);
                move || async move {
                    events
                        .lock()
                        .unwrap()
                        .push((label.to_string(), current_context_id()));
                    Ok::<(), &'static str>(())
                }
            })
            .unwrap();
    }

    let outcome = scope.close_blocking(Duration::from_secs(2)).unwrap();
    assert_eq!(outcome, CloseOutcome::Closed);
    let events = events.lock().unwrap().clone();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].0, "task-drop");
    assert_eq!(events[0].1, events[1].1);
    assert_eq!(events[1].0, "second");
    assert_eq!(events[2].0, "first");
    assert_eq!(events[1].1, events[2].1);
}

#[test]
fn implicit_scope_close_is_retained_in_runtime_reports() {
    use crate::resource::{CloseFailureKind, CloseOutcome};
    use crate::runtime::RuntimeReport;

    let runtime = auto(1, 4);
    let scope = runtime.create_scope().unwrap();
    let scope_id = scope.id();
    scope
        .on_close(|| async { Err::<(), _>("close failed") })
        .unwrap();
    drop(scope);

    drive_until(&runtime, || {
        runtime.reports().iter().any(|report| {
            matches!(report,
                RuntimeReport::ResourceScope { scope_id: id, implicit: true, .. } if *id == scope_id
            )
        })
    });
    assert!(matches!(
        runtime.reports().as_slice(),
        [RuntimeReport::ResourceScope {
            outcome: CloseOutcome::ClosedWithFailures(failures),
            implicit: true,
            ..
        }] if failures[0].kind == CloseFailureKind::HookError
    ));
}

#[test]
fn runtime_report_capacity_bounds_scope_and_panic_reports_together() {
    let runtime = Builder::new().report_capacity(1).build().unwrap();
    for _ in 0..2 {
        drop(runtime.create_scope().unwrap());
    }
    drive_until(&runtime, || runtime.dropped_reports() == 1);
    assert_eq!(runtime.reports().len(), 1);
    assert_eq!(runtime.dropped_reports(), 1);
}

#[test]
fn async_close_future_can_be_created_outside_a_tokio_runtime() {
    let runtime = auto(1, 4);
    let scope = runtime.create_scope().unwrap();
    let close = scope.close(Duration::from_secs(2));
    drop(close);
    assert_eq!(
        scope.close_blocking(Duration::from_secs(2)).unwrap(),
        crate::resource::CloseOutcome::Closed
    );
}

#[test]
fn async_close_future_completes_on_a_tokio_caller() {
    let runtime = auto(1, 4);
    let scope = runtime.create_scope().unwrap();
    let caller = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    assert_eq!(
        caller
            .block_on(scope.close(Duration::from_secs(2)))
            .unwrap(),
        crate::resource::CloseOutcome::Closed
    );
}

#[test]
fn runtime_shutdown_reports_hooks_skipped_for_open_scopes() {
    use crate::resource::{CloseFailureKind, CloseOutcome};
    use crate::runtime::RuntimeReport;

    let runtime = auto(1, 4);
    let scope = runtime.create_scope().unwrap();
    let scope_id = scope.id();
    let child = scope.child().unwrap();
    let child_id = child.id();
    scope
        .on_close(|| async { Ok::<(), &'static str>(()) })
        .unwrap();
    child
        .on_close(|| async { Ok::<(), &'static str>(()) })
        .unwrap();

    assert_eq!(
        runtime.shutdown(Duration::from_secs(2)).unwrap(),
        ShutdownOutcome::Stopped
    );
    let reports = runtime.reports();
    let RuntimeReport::ResourceScope {
        outcome: CloseOutcome::ClosedWithFailures(parent_failures),
        implicit: false,
        ..
    } = reports
        .iter()
        .find(|report| {
            matches!(report,
                RuntimeReport::ResourceScope { scope_id: id, .. } if *id == scope_id
            )
        })
        .unwrap()
    else {
        panic!("parent scope close should be reported");
    };
    assert!(parent_failures.iter().any(|failure| {
        failure.scope_id == scope_id && failure.kind == CloseFailureKind::HookSkippedContextClosed
    }));
    assert!(parent_failures.iter().any(|failure| {
        failure.scope_id == child_id && failure.kind == CloseFailureKind::HookSkippedContextClosed
    }));
    drop(scope);
    drop(child);
}

#[test]
fn scope_closes_children_in_reverse_order_before_parent_hooks() {
    use crate::resource::CloseOutcome;

    let runtime = auto(1, 8);
    let parent = runtime.create_scope().unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut children = Vec::new();
    for label in ["child-1", "child-2"] {
        let child = parent.child().unwrap();
        child
            .on_close({
                let events = Arc::clone(&events);
                move || async move {
                    events.lock().unwrap().push(label);
                    Ok::<(), &'static str>(())
                }
            })
            .unwrap();
        children.push(child);
    }
    parent
        .on_close({
            let events = Arc::clone(&events);
            move || async move {
                events.lock().unwrap().push("parent");
                Ok::<(), &'static str>(())
            }
        })
        .unwrap();

    assert_eq!(
        parent.close_blocking(Duration::from_secs(2)).unwrap(),
        CloseOutcome::Closed
    );
    assert_eq!(*events.lock().unwrap(), ["child-2", "child-1", "parent"]);
    drop(children);
}

#[test]
fn scope_capacity_bounds_live_entries_and_releases_completed_tasks() {
    let runtime = Builder::new().scope_capacity(1).build().unwrap();
    let scope = runtime.create_scope().unwrap();
    let completed = Arc::new(AtomicBool::new(false));
    scope
        .spawn({
            let completed = Arc::clone(&completed);
            async move { completed.store(true, Ordering::SeqCst) }
        })
        .unwrap();
    assert_eq!(
        scope.on_close(|| async { Ok::<(), &'static str>(()) }),
        Err(RuntimeError::AdmissionFull)
    );
    wait_flag(&completed);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match scope.on_close(|| async { Ok::<(), &'static str>(()) }) {
            Ok(()) => break,
            Err(RuntimeError::AdmissionFull) if Instant::now() < deadline => {
                thread::yield_now();
            }
            result => panic!("entry did not become available: {result:?}"),
        }
    }
    scope.close_blocking(Duration::from_secs(2)).unwrap();
}

#[test]
fn runtime_admission_rejection_does_not_double_release_scope_entry() {
    use crate::resource::CloseOutcome;

    let runtime = auto(1, 1);
    let blocker = runtime.create_context();
    let gate = Gate::pending();
    let started = Arc::clone(&gate.started);
    let go = Arc::clone(&gate.go);
    let waker = Arc::clone(&gate.waker);
    blocker.spawn(gate).unwrap();
    wait_flag(&started);

    let scope = runtime.create_scope().unwrap();
    assert_eq!(scope.spawn(async {}), Err(RuntimeError::AdmissionFull));
    scope
        .on_close(|| async { Ok::<(), &'static str>(()) })
        .unwrap();
    assert_eq!(
        scope.close_blocking(Duration::from_secs(2)).unwrap(),
        CloseOutcome::Closed
    );
    go.store(true, Ordering::SeqCst);
    if let Some(waker) = waker.lock().unwrap().take() {
        waker.wake();
    }
    drive_until(&runtime, || runtime.permits_in_use() == 0);
}

#[test]
fn scoped_task_destructor_panic_is_recorded_without_killing_reactor() {
    use crate::resource::{CloseFailureKind, CloseOutcome};
    use std::future::pending;

    struct PanicOnDrop;
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("scoped task destructor panic");
        }
    }

    let runtime = auto(1, 4);
    let scope = runtime.create_scope().unwrap();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    scope
        .spawn(async move {
            let _panic_on_drop = PanicOnDrop;
            started_tx.send(()).unwrap();
            pending::<()>().await;
        })
        .unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let CloseOutcome::ClosedWithFailures(failures) =
        scope.close_blocking(Duration::from_secs(2)).unwrap()
    else {
        panic!("task destructor panic should appear in the outcome");
    };
    assert!(failures.iter().any(|failure| {
        failure.kind == CloseFailureKind::TaskDestructorPanic
            && failure.message == "scoped task destructor panic"
    }));
    assert_eq!(runtime.reactors_alive(), 1);
}

#[test]
fn scope_collects_hook_errors_and_panics_then_continues() {
    use crate::resource::{CloseFailureKind, CloseOutcome};

    let runtime = auto(1, 8);
    let scope = runtime.create_scope().unwrap();
    let later_ran = Arc::new(AtomicBool::new(false));
    scope
        .on_close({
            let later_ran = Arc::clone(&later_ran);
            move || async move {
                later_ran.store(true, Ordering::SeqCst);
                Ok::<(), &'static str>(())
            }
        })
        .unwrap();
    scope
        .on_close(|| async { Err::<(), _>("expected error") })
        .unwrap();
    scope
        .on_close(|| async {
            panic!("expected hook panic");
            #[allow(unreachable_code)]
            Ok::<(), &'static str>(())
        })
        .unwrap();

    let CloseOutcome::ClosedWithFailures(failures) =
        scope.close_blocking(Duration::from_secs(2)).unwrap()
    else {
        panic!("hook failures should be retained");
    };
    assert!(later_ran.load(Ordering::SeqCst));
    assert_eq!(failures.len(), 2);
    assert_eq!(failures[0].kind, CloseFailureKind::HookPanic);
    assert_eq!(failures[1].kind, CloseFailureKind::HookError);
}

#[test]
fn hook_cannot_wait_for_its_own_scope_close() {
    let runtime = auto(1, 4);
    let scope = runtime.create_scope().unwrap();
    let reentrant = scope.send();
    scope
        .on_close(move || async move {
            assert_eq!(
                reentrant.close_blocking(Duration::from_secs(1)),
                Err(RuntimeError::ReentrantClose)
            );
            Ok::<(), &'static str>(())
        })
        .unwrap();
    assert_eq!(
        scope.close_blocking(Duration::from_secs(2)).unwrap(),
        crate::resource::CloseOutcome::Closed
    );
}

#[test]
fn timed_out_waiter_can_join_the_same_cleanup_later() {
    use crate::resource::{CloseFailureKind, CloseOutcome};

    let runtime = auto(1, 4);
    let scope = runtime.create_scope().unwrap();
    let older_hook_ran = Arc::new(AtomicBool::new(false));
    scope
        .on_close({
            let older_hook_ran = Arc::clone(&older_hook_ran);
            move || async move {
                older_hook_ran.store(true, Ordering::SeqCst);
                Ok::<(), &'static str>(())
            }
        })
        .unwrap();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let release = Arc::new(std::sync::Barrier::new(2));
    scope
        .on_close({
            let release = Arc::clone(&release);
            move || async move {
                entered_tx.send(()).unwrap();
                release.wait();
                std::future::pending::<Result<(), &'static str>>().await
            }
        })
        .unwrap();

    let first = scope.close_blocking(Duration::from_millis(20)).unwrap();
    assert_eq!(first, CloseOutcome::TimedOut);
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    release.wait();
    let later = scope.close_blocking(Duration::from_secs(2)).unwrap();
    let CloseOutcome::ClosedWithFailures(failures) = later else {
        panic!("expired cleanup deadline should record a cancelled hook");
    };
    assert!(
        failures
            .iter()
            .any(|failure| { failure.kind == CloseFailureKind::HookCancelledAtDeadline })
    );
    assert!(
        failures
            .iter()
            .any(|failure| { failure.kind == CloseFailureKind::HookSkippedAtDeadline })
    );
    assert!(!older_hook_ran.load(Ordering::SeqCst));
}

#[test]
fn panicking_hook_future_drop_is_reported_and_cleanup_finishes() {
    use crate::resource::{CloseFailureKind, CloseOutcome};
    use std::future::pending;

    struct PanicOnDrop;
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("hook future destructor panic");
        }
    }

    let runtime = auto(1, 4);
    let scope = runtime.create_scope().unwrap();
    scope
        .on_close(|| async {
            let _panic_on_drop = PanicOnDrop;
            pending::<Result<(), &'static str>>().await
        })
        .unwrap();

    assert_eq!(
        scope.close_blocking(Duration::from_millis(10)).unwrap(),
        CloseOutcome::TimedOut
    );
    let outcome = scope.close_blocking(Duration::from_secs(2)).unwrap();
    let CloseOutcome::ClosedWithFailures(failures) = outcome else {
        panic!("forced close should report failures: {outcome:?}");
    };
    assert!(
        failures
            .iter()
            .any(|failure| { failure.kind == CloseFailureKind::HookCancelledAtDeadline })
    );
    assert!(failures.iter().any(|failure| {
        failure.kind == CloseFailureKind::HookPanic
            && failure.message == "hook future destructor panic"
    }));
    assert_eq!(runtime.reactors_alive(), 1);
}

#[test]
fn concurrent_scope_closes_share_one_sequence_and_outcome() {
    use crate::resource::CloseOutcome;

    let runtime = auto(1, 4);
    let scope = runtime.create_scope().unwrap().send();
    let calls = Arc::new(AtomicUsize::new(0));
    scope
        .on_close({
            let calls = Arc::clone(&calls);
            move || async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok::<(), &'static str>(())
            }
        })
        .unwrap();
    let barrier = Arc::new(std::sync::Barrier::new(3));
    let first = {
        let scope = scope.clone();
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            barrier.wait();
            scope.close_blocking(Duration::from_secs(2))
        })
    };
    let second = {
        let scope = scope.clone();
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            barrier.wait();
            scope.close_blocking(Duration::from_secs(2))
        })
    };
    barrier.wait();
    let first = first.join().unwrap().unwrap();
    let second = second.join().unwrap().unwrap();
    assert_eq!(first, CloseOutcome::Closed);
    assert_eq!(first, second);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn scope_waiter_returns_failed_when_its_reactor_fails() {
    use std::future::pending;
    let runtime = Builder::new().build().unwrap();
    let scope = runtime.create_scope().unwrap().send();
    let scope_observer = scope.clone();
    let started = Arc::new(AtomicBool::new(false));
    scope
        .on_close({
            let started = Arc::clone(&started);
            move || async move {
                started.store(true, Ordering::SeqCst);
                pending::<Result<(), &'static str>>().await
            }
        })
        .unwrap();

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let waiter = thread::spawn(move || {
        ready_tx.send(()).unwrap();
        scope.close_blocking(Duration::from_secs(5))
    });
    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    wait_flag(&started);
    runtime.panic_reactor(0);
    assert_eq!(
        waiter.join().unwrap(),
        Err(RuntimeError::Failed),
        "reactor failure must wake a close waiter before its deadline"
    );
    assert!(
        !scope_observer.has_final_outcome(),
        "a failed reactor cannot complete scope cleanup"
    );
    drop(runtime);
}

#[test]
fn context_created_on_reactor_stays_there() {
    let runtime = auto(2, 8);
    let seed = runtime.create_context();
    assert_eq!(seed.reactor_id(), 0);
    let seen = Arc::new(Mutex::new(None));
    seed.run_on_context({
        let seen = Arc::clone(&seen);
        move || {
            let child = Context::create_on_reactor().unwrap();
            let reactor = child.reactor_id();
            let id = child.id();
            child
                .run_on_context(move || {
                    let ok = current_context_id() == Some(id)
                        && crate::current_reactor_id() == Some(reactor);
                    *seen.lock().unwrap() = Some((reactor, ok));
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || seen.lock().unwrap().is_some());
    assert_eq!(*seen.lock().unwrap(), Some((0, true)));
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn off_reactor_contexts_use_round_robin() {
    let runtime = auto(3, 8);
    let reactors: Vec<_> = (0..6)
        .map(|_| runtime.create_context().reactor_id())
        .collect();
    assert_eq!(reactors, vec![0, 1, 2, 0, 1, 2]);
}

#[test]
fn context_from_another_runtime_uses_off_reactor_assignment() {
    let runtime_a = auto(1, 4);
    let runtime_b = auto(2, 4);
    let on_b = runtime_b.create_context();
    assert_eq!(on_b.reactor_id(), 0);
    let on_b = runtime_b.create_context();
    assert_eq!(on_b.reactor_id(), 1);
    let handle_a = runtime_a.submit_handle();
    let assigned = Arc::new(Mutex::new(None));
    let ran = Arc::new(AtomicBool::new(false));
    let seen_thread = Arc::new(Mutex::new(None));
    on_b.run_on_context({
        let assigned = Arc::clone(&assigned);
        let ran = Arc::clone(&ran);
        let seen_thread = Arc::clone(&seen_thread);
        move || {
            let context = handle_a.create_context();
            *assigned.lock().unwrap() = Some(context.reactor_id());
            context
                .run_on_context({
                    let ran = Arc::clone(&ran);
                    let seen_thread = Arc::clone(&seen_thread);
                    move || {
                        *seen_thread.lock().unwrap() = Some(thread::current().id());
                        ran.store(true, Ordering::SeqCst);
                    }
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime_b, || assigned.lock().unwrap().is_some());
    assert_eq!(*assigned.lock().unwrap(), Some(0));
    drive_until(&runtime_a, || ran.load(Ordering::SeqCst));
    assert_eq!(*seen_thread.lock().unwrap(), runtime_a.reactor_thread_id(0));
    assert!(runtime_a.panic_reports().is_empty());
    assert!(runtime_b.panic_reports().is_empty());
}

#[test]
fn context_does_not_migrate() {
    let runtime = auto(2, 8);
    let context = runtime.create_context();
    let bound = context.reactor_id();
    let seen = Arc::new(Mutex::new(Vec::new()));
    for _ in 0..2 {
        let seen = Arc::clone(&seen);
        context
            .run_on_context(move || {
                seen.lock().unwrap().push(crate::current_reactor_id());
            })
            .unwrap();
    }
    drive_until(&runtime, || seen.lock().unwrap().len() == 2);
    assert_eq!(*seen.lock().unwrap(), vec![Some(bound), Some(bound)]);
}

#[test]
fn admission_full_rejects_and_keeps_existing() {
    let runtime = auto(1, 1);
    let context = runtime.create_context();
    let gate = Gate::pending();
    context.spawn(gate).unwrap();
    assert_eq!(runtime.permits_in_use(), 1);
    assert_eq!(context.spawn(async {}), Err(RuntimeError::AdmissionFull));
    assert_eq!(runtime.permits_in_use(), 1);
}

#[test]
fn spawned_tasks_keep_their_permits() {
    let runtime = auto(1, 2);
    let context = runtime.create_context();
    let first = Gate::pending();
    let second = Gate::pending();
    context.spawn(first.clone_gate()).unwrap();
    context.spawn(second.clone_gate()).unwrap();
    drive_until(&runtime, || {
        first.started.load(Ordering::SeqCst) && second.started.load(Ordering::SeqCst)
    });
    assert_eq!(runtime.permits_in_use(), 2);
    assert_eq!(context.spawn(async {}), Err(RuntimeError::AdmissionFull));
    first.wake();
    drive_until(&runtime, || runtime.permits_in_use() == 1);
    context.spawn(async {}).unwrap();
}

#[test]
fn wake_is_polled_while_admission_is_full() {
    let runtime = auto(1, 1);
    let context = runtime.create_context();
    let gate = Gate::pending();
    let polls = Arc::clone(&gate.polls);
    context.spawn(gate.clone_gate()).unwrap();
    drive_until(&runtime, || polls.load(Ordering::SeqCst) >= 1);
    assert_eq!(context.spawn(async {}), Err(RuntimeError::AdmissionFull));
    let seen = polls.load(Ordering::SeqCst);
    gate.wake();
    drive_until(&runtime, || polls.load(Ordering::SeqCst) > seen);
}

#[test]
fn permit_returns_when_the_task_finishes() {
    let runtime = auto(1, 1);
    let context = runtime.create_context();
    let gate = Gate::pending();
    context.spawn(gate.clone_gate()).unwrap();
    assert_eq!(context.spawn(async {}), Err(RuntimeError::AdmissionFull));
    gate.wake();
    drive_until(&runtime, || runtime.permits_in_use() == 0);
    context.spawn(async {}).unwrap();
}

#[test]
fn submit_handle_cannot_shutdown() {
    let runtime = auto(1, 4);
    let submit = runtime.submit_handle();
    let context = submit.create_context();
    let hit = Arc::new(AtomicBool::new(false));
    context
        .run_on_context({
            let submit = submit.clone();
            let hit = Arc::clone(&hit);
            move || {
                drop(submit);
                hit.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    wait_flag(&hit);
    drop(submit);
    assert!(runtime.reactors_alive() >= 1);
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn shutdown_on_reactor_does_not_wait() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let saw = Arc::new(AtomicBool::new(false));
    context
        .run_on_context({
            let saw = Arc::clone(&saw);
            move || {
                let started = Instant::now();
                let shutdown = shutdown_from_current_thread(Duration::from_secs(30));
                let join = join_from_current_thread();
                let fast = started.elapsed() < Duration::from_millis(200);
                saw.store(
                    fast && shutdown == Err(RuntimeError::OnReactor)
                        && join == Err(RuntimeError::OnReactor),
                    Ordering::SeqCst,
                );
            }
        })
        .unwrap();
    wait_flag(&saw);
    assert!(runtime.reactors_alive() >= 1);
}

#[test]
fn shutdown_timeout_is_not_stopped() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let gate = Gate::pending();
    let started = Arc::clone(&gate.started);
    context.spawn(gate).unwrap();
    wait_flag(&started);
    assert_eq!(
        runtime.shutdown(Duration::from_millis(40)).unwrap(),
        ShutdownOutcome::TimedOut
    );
}

#[test]
fn shutdown_timeout_lets_the_reactor_exit() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let gate = Gate::pending();
    let started = Arc::clone(&gate.started);
    let dropped_on = Arc::clone(&gate.dropped_on);
    context.spawn(gate).unwrap();
    wait_flag(&started);
    let reactor = runtime.reactor_thread_id(0).unwrap();
    assert_eq!(
        runtime.shutdown(Duration::from_millis(100)).unwrap(),
        ShutdownOutcome::TimedOut
    );
    let began = Instant::now();
    while runtime.reactors_alive() != 0 {
        if began.elapsed() > Duration::from_secs(2) {
            panic!("reactor stayed alive after timeout");
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(*dropped_on.lock().unwrap(), Some(reactor));
    assert_eq!(context.spawn(async {}), Err(RuntimeError::Rejected));
}

#[test]
fn shutdown_after_timeout_joins_the_same_thread() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let gate = Gate::pending();
    let started = Arc::clone(&gate.started);
    context.spawn(gate).unwrap();
    wait_flag(&started);
    let thread_id = runtime.reactor_thread_id(0).unwrap();
    assert_eq!(
        runtime.shutdown(Duration::from_millis(40)).unwrap(),
        ShutdownOutcome::TimedOut
    );
    assert_eq!(runtime.join().unwrap(), ShutdownOutcome::Stopped);
    assert_eq!(
        runtime.shutdown(Duration::from_millis(40)).unwrap(),
        ShutdownOutcome::Stopped
    );
    assert_eq!(runtime.reactors_alive(), 0);
    assert_eq!(runtime.threads_started(), 1);
    assert_eq!(runtime.reactor_thread_id(0), Some(thread_id));
}

#[test]
fn drop_after_shutdown_timeout_joins_the_same_thread() {
    let runtime = auto(1, 4);
    let creating = thread::current().id();
    let context = runtime.create_context();
    let gate = Gate::pending();
    let started = Arc::clone(&gate.started);
    let dropped_on = Arc::clone(&gate.dropped_on);
    context.spawn(gate).unwrap();
    wait_flag(&started);
    let reactor = runtime.reactor_thread_id(0).unwrap();
    assert_ne!(creating, reactor);
    assert_eq!(
        runtime.shutdown(Duration::from_millis(40)).unwrap(),
        ShutdownOutcome::TimedOut
    );
    drop(runtime);
    assert_eq!(*dropped_on.lock().unwrap(), Some(reactor));
}

#[test]
fn drop_without_shutdown_stops_the_reactor() {
    let runtime = auto(1, 4);
    let submit = runtime.submit_handle();
    let context = runtime.create_context();
    assert!(runtime.reactors_alive() >= 1);
    drop(runtime);
    assert_eq!(submit.reactors_alive(), 0);
    assert_eq!(context.run_on_context(|| {}), Err(RuntimeError::Rejected));

    let runtime = auto(1, 4);
    let submit = runtime.submit_handle();
    let context = runtime.create_context();
    let gate = Gate::pending();
    let started = Arc::clone(&gate.started);
    let dropped_on = Arc::clone(&gate.dropped_on);
    context.spawn(gate.clone_gate()).unwrap();
    wait_flag(&started);
    let reactor = runtime.reactor_thread_id(0).unwrap();
    drop(runtime);
    assert_eq!(*dropped_on.lock().unwrap(), Some(reactor));
    assert_eq!(submit.reactors_alive(), 0);
    assert_eq!(context.spawn(async {}), Err(RuntimeError::Rejected));
}

#[test]
fn shutdown_before_deadline_returns_stopped() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let done = Arc::new(AtomicBool::new(false));
    context
        .spawn({
            let done = Arc::clone(&done);
            async move {
                done.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    wait_flag(&done);
    let started = Instant::now();
    assert_eq!(
        runtime.shutdown(Duration::from_secs(2)).unwrap(),
        ShutdownOutcome::Stopped
    );
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(runtime.reactors_alive(), 0);
}

#[test]
fn shutdown_with_unrepresentable_deadline_waits_without_panicking() {
    // `Instant::now() + Duration::MAX` overflows. A deadline past the end of
    // `Instant` means no deadline, as for `ResourceScope::close`.
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let done = Arc::new(AtomicBool::new(false));
    context
        .spawn({
            let done = Arc::clone(&done);
            async move {
                done.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    wait_flag(&done);
    assert_eq!(
        runtime.shutdown(Duration::MAX).unwrap(),
        ShutdownOutcome::Stopped
    );
    assert_eq!(runtime.reactors_alive(), 0);
}

#[test]
fn failed_startup_leaves_no_reactor_thread() {
    let Err(error) = Builder::new().reactors(2).fail_reactor(1).build() else {
        panic!("startup should fail");
    };
    assert!(error.started >= 1);
    assert_eq!(error.live, 0);
}

#[test]
fn unwind_panic_is_reported_and_reactor_continues() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    context
        .spawn(async {
            panic!("boom");
        })
        .unwrap();
    let ran = Arc::new(AtomicBool::new(false));
    context
        .run_on_context({
            let ran = Arc::clone(&ran);
            move || ran.store(true, Ordering::SeqCst)
        })
        .unwrap();
    drive_until(&runtime, || ran.load(Ordering::SeqCst));
    let reports = runtime.panic_reports();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].message.contains("boom"));
    let panicked = spawns(&runtime.events())[0].1;
    assert_eq!(
        polls(&runtime.events())
            .iter()
            .filter(|(_, task)| *task == panicked)
            .count(),
        1
    );
}

#[test]
fn panic_while_full_returns_the_permit_and_restores_context() {
    let runtime = auto(1, 1);
    let first = runtime.create_context();
    let second = runtime.create_context();
    let first_id = first.id();
    let second_id = second.id();
    first
        .spawn(async {
            panic!("full");
        })
        .unwrap();
    drive_until(&runtime, || !runtime.panic_reports().is_empty());
    let saw = Arc::new(AtomicBool::new(false));
    second
        .run_on_context({
            let saw = Arc::clone(&saw);
            move || {
                saw.store(current_context_id() == Some(second_id), Ordering::SeqCst);
            }
        })
        .unwrap();
    drive_until(&runtime, || saw.load(Ordering::SeqCst));
    assert!(saw.load(Ordering::SeqCst));
    assert_ne!(current_context_id(), Some(first_id));
    assert!(runtime.panic_reports()[0].message.contains("full"));
    let panicked = spawns(&runtime.events())[0].1;
    assert_eq!(
        polls(&runtime.events())
            .iter()
            .filter(|(_, task)| *task == panicked)
            .count(),
        1
    );
}

#[test]
fn synchronous_units_do_not_overlap() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let depth = Arc::new(AtomicUsize::new(0));
    let overlap = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicUsize::new(0));
    for _ in 0..2 {
        let depth = Arc::clone(&depth);
        let overlap = Arc::clone(&overlap);
        let done = Arc::clone(&done);
        context
            .run_on_context(move || {
                if depth.fetch_add(1, Ordering::SeqCst) != 0 {
                    overlap.store(true, Ordering::SeqCst);
                }
                depth.fetch_sub(1, Ordering::SeqCst);
                done.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();
    }
    drive_until(&runtime, || done.load(Ordering::SeqCst) == 2);
    assert!(!overlap.load(Ordering::SeqCst));
}

#[test]
fn await_ready_stays_in_the_same_poll() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let log = Arc::new(Mutex::new(Vec::new()));
    let done = Arc::new(AtomicUsize::new(0));
    context
        .spawn({
            let log = Arc::clone(&log);
            let done = Arc::clone(&done);
            async move {
                log.lock().unwrap().push("start");
                std::future::ready(()).await;
                log.lock().unwrap().push("after");
                done.fetch_add(1, Ordering::SeqCst);
            }
        })
        .unwrap();
    context
        .spawn({
            let log = Arc::clone(&log);
            let done = Arc::clone(&done);
            async move {
                log.lock().unwrap().push("other");
                done.fetch_add(1, Ordering::SeqCst);
            }
        })
        .unwrap();
    drive_until(&runtime, || done.load(Ordering::SeqCst) == 2);
    let entries = log.lock().unwrap().clone();
    let start = entries.iter().position(|mark| *mark == "start").unwrap();
    let after = entries.iter().position(|mark| *mark == "after").unwrap();
    assert!(entries.contains(&"other"));
    assert!(
        entries[start + 1..after]
            .iter()
            .all(|mark| *mark != "other")
    );
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn await_pending_lets_another_task_run() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let flag = Arc::new(AtomicBool::new(false));
    let saw = Arc::new(AtomicBool::new(false));
    let slot = Arc::new(Mutex::new(None));
    context
        .spawn(PendLater {
            started: false,
            flag: Arc::clone(&flag),
            slot: Arc::clone(&slot),
            saw: Arc::clone(&saw),
        })
        .unwrap();
    context
        .run_on_context({
            let flag = Arc::clone(&flag);
            let slot = Arc::clone(&slot);
            move || {
                flag.store(true, Ordering::SeqCst);
                if let Some(waker) = slot.lock().unwrap().take() {
                    waker.wake();
                }
            }
        })
        .unwrap();
    drive_until(&runtime, || saw.load(Ordering::SeqCst));
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn two_contexts_on_one_reactor_have_distinct_ids() {
    let runtime = auto(1, 4);
    let first = runtime.create_context();
    let second = runtime.create_context();
    assert_ne!(first.id(), second.id());
    assert_eq!(first.reactor_id(), second.reactor_id());
}

#[test]
fn callback_runs_with_its_context_current() {
    let runtime = auto(1, 4);
    let first = runtime.create_context();
    let second = runtime.create_context();
    let first_id = first.id();
    let second_id = second.id();
    let saw = Arc::new(AtomicBool::new(false));
    let saw_flag = Arc::clone(&saw);
    first
        .run_on_context(move || {
            let current = current_context_id();
            saw_flag.store(
                current == Some(first_id) && current != Some(second_id),
                Ordering::SeqCst,
            );
        })
        .unwrap();
    let _ = second.id();
    drive_until(&runtime, || saw.load(Ordering::SeqCst));
    assert!(saw.load(Ordering::SeqCst));
}

#[test]
fn handle_of_a_inside_b_cannot_read_a_locals() {
    let runtime = auto(1, 8);
    let seed = runtime.create_context();
    let reads = Arc::new(AtomicUsize::new(0));
    let wrong = Arc::new(AtomicBool::new(false));
    seed.run_on_context({
        let reads = Arc::clone(&reads);
        let wrong = Arc::clone(&wrong);
        move || {
            let first = Context::create_on_reactor().unwrap();
            let second = Context::create_on_reactor().unwrap();
            let first = first.clone();
            second
                .execute(move || {
                    let result = first.with_locals(|map| {
                        reads.fetch_add(1, Ordering::SeqCst);
                        map.get::<u32>().copied()
                    });
                    wrong.store(
                        matches!(result, Err(RuntimeError::WrongContext)),
                        Ordering::SeqCst,
                    );
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || wrong.load(Ordering::SeqCst));
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn inline_reentry_restores_current() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let id = context.id();
    let done = Arc::new(AtomicBool::new(false));
    context
        .run_on_context({
            let context = context.clone();
            let done = Arc::clone(&done);
            move || {
                let epoch = unit_epoch();
                let nested = Arc::new(AtomicBool::new(false));
                context
                    .execute({
                        let nested = Arc::clone(&nested);
                        move || {
                            assert_eq!(current_context_id(), Some(id));
                            assert_eq!(unit_epoch(), epoch);
                            nested.store(true, Ordering::SeqCst);
                        }
                    })
                    .unwrap();
                assert!(nested.load(Ordering::SeqCst));
                assert_eq!(current_context_id(), Some(id));
                done.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    drive_until(&runtime, || done.load(Ordering::SeqCst));
    assert_eq!(runtime.last_restore(), Some(None));
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn nested_with_locals_returns_locals_busy() {
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let direct = Arc::new(AtomicBool::new(false));
    let inline = Arc::new(AtomicBool::new(false));
    let kept = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    seed.run_on_context({
        let direct = Arc::clone(&direct);
        let inline = Arc::clone(&inline);
        let kept = Arc::clone(&kept);
        let done = Arc::clone(&done);
        move || {
            let context = Context::create_on_reactor().unwrap();
            let context_for_body = context.clone();
            context
                .run_on_context(move || {
                    context_for_body
                        .with_locals(|map| {
                            map.insert(7u32);
                            direct.store(
                                context_for_body.with_locals(|_| ())
                                    == Err(RuntimeError::LocalsBusy),
                                Ordering::SeqCst,
                            );
                            let context_for_execute = context_for_body.clone();
                            let inline_flag = Arc::clone(&inline);
                            context_for_body
                                .execute(move || {
                                    inline_flag.store(
                                        context_for_execute.with_locals(|_| ())
                                            == Err(RuntimeError::LocalsBusy),
                                        Ordering::SeqCst,
                                    );
                                })
                                .unwrap();
                            kept.store(map.get::<u32>().copied() == Some(7), Ordering::SeqCst);
                        })
                        .unwrap();
                    let later = context_for_body
                        .with_locals(|map| map.get::<u32>().copied())
                        .unwrap();
                    kept.fetch_and(later == Some(7), Ordering::SeqCst);
                    done.store(true, Ordering::SeqCst);
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || done.load(Ordering::SeqCst));
    assert!(direct.load(Ordering::SeqCst));
    assert!(inline.load(Ordering::SeqCst));
    assert!(kept.load(Ordering::SeqCst));
    assert!(runtime.panic_reports().is_empty());
}

struct DropFlag {
    flag: Arc<AtomicBool>,
    at: Arc<Mutex<Option<thread::ThreadId>>>,
}

impl Drop for DropFlag {
    fn drop(&mut self) {
        *self.at.lock().unwrap() = Some(thread::current().id());
        self.flag.store(true, Ordering::SeqCst);
    }
}

#[test]
fn close_keeps_locals_until_the_running_unit_returns() {
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let dropped = Arc::new(AtomicBool::new(false));
    let at = Arc::new(Mutex::new(None));
    let saw = Arc::new(AtomicBool::new(false));
    let inline_rejected = Arc::new(AtomicBool::new(false));
    let send = Arc::new(Mutex::new(None));
    seed.run_on_context({
        let dropped = Arc::clone(&dropped);
        let at = Arc::clone(&at);
        let saw = Arc::clone(&saw);
        let inline_rejected = Arc::clone(&inline_rejected);
        let send = Arc::clone(&send);
        move || {
            let context = Context::create_on_reactor().unwrap();
            let body = context.clone();
            context
                .run_on_context(move || {
                    *send.lock().unwrap() = Some(body.send());
                    body.with_locals(|map| {
                        map.insert(7u32);
                        map.insert(DropFlag {
                            flag: Arc::clone(&dropped),
                            at: Arc::clone(&at),
                        });
                    })
                    .unwrap();
                    body.close().unwrap();
                    let still = body.with_locals(|map| map.get::<u32>().copied()).unwrap();
                    saw.store(still == Some(7), Ordering::SeqCst);
                    let ran = Arc::new(AtomicBool::new(false));
                    let ran_flag = Arc::clone(&ran);
                    let rejected = body.execute(move || ran_flag.store(true, Ordering::SeqCst));
                    inline_rejected.store(
                        rejected == Err(RuntimeError::Closed) && !ran.load(Ordering::SeqCst),
                        Ordering::SeqCst,
                    );
                    assert_eq!(body.close(), Ok(()));
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || {
        saw.load(Ordering::SeqCst) && dropped.load(Ordering::SeqCst)
    });
    assert!(inline_rejected.load(Ordering::SeqCst));
    assert_eq!(
        *at.lock().unwrap(),
        Some(runtime.reactor_thread_id(0).unwrap())
    );
    let send = send.lock().unwrap().clone().unwrap();
    assert_eq!(send.execute(|| {}), Err(RuntimeError::Closed));
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn close_from_another_thread_drops_idle_locals_on_the_reactor() {
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let dropped = Arc::new(AtomicBool::new(false));
    let at = Arc::new(Mutex::new(None));
    let stored = Arc::new(AtomicBool::new(false));
    let send = Arc::new(Mutex::new(None));
    seed.run_on_context({
        let dropped = Arc::clone(&dropped);
        let at = Arc::clone(&at);
        let stored = Arc::clone(&stored);
        let send = Arc::clone(&send);
        move || {
            let context = Context::create_on_reactor().unwrap();
            let body = context.clone();
            context
                .run_on_context(move || {
                    body.with_locals(|map| {
                        map.insert(DropFlag { flag: dropped, at });
                    })
                    .unwrap();
                    *send.lock().unwrap() = Some(body.send());
                    stored.store(true, Ordering::SeqCst);
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || stored.load(Ordering::SeqCst));
    assert!(!dropped.load(Ordering::SeqCst));
    let send = send.lock().unwrap().clone().unwrap();
    send.close().unwrap();
    assert_eq!(send.close(), Ok(()));
    drive_until(&runtime, || dropped.load(Ordering::SeqCst));
    assert_eq!(
        *at.lock().unwrap(),
        Some(runtime.reactor_thread_id(send.reactor_id()).unwrap())
    );
    assert_eq!(send.spawn(async {}), Err(RuntimeError::Closed));
}

#[test]
fn last_handle_and_unit_drop_cleans_orphan_locals() {
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let dropped = Arc::new(AtomicBool::new(false));
    let at = Arc::new(Mutex::new(None));
    let stored = Arc::new(AtomicBool::new(false));
    seed.run_on_context({
        let dropped = Arc::clone(&dropped);
        let at = Arc::clone(&at);
        let stored = Arc::clone(&stored);
        move || {
            let context = Context::create_on_reactor().unwrap();
            let body = context.clone();
            context
                .run_on_context(move || {
                    body.with_locals(|map| {
                        map.insert(DropFlag { flag: dropped, at });
                    })
                    .unwrap();
                    drop(body);
                    stored.store(true, Ordering::SeqCst);
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || stored.load(Ordering::SeqCst));
    let observed = Arc::new(AtomicBool::new(false));
    let other = runtime.create_context();
    other
        .execute({
            let observed = Arc::clone(&observed);
            move || observed.store(true, Ordering::SeqCst)
        })
        .unwrap();
    drive_until(&runtime, || observed.load(Ordering::SeqCst));
    drive_until(&runtime, || dropped.load(Ordering::SeqCst));
    runtime.shutdown(Duration::from_secs(2)).unwrap();
    assert!(dropped.load(Ordering::SeqCst));
    assert_eq!(
        *at.lock().unwrap(),
        Some(runtime.reactor_thread_id(0).unwrap())
    );
}

#[test]
fn close_runs_a_queued_unit_then_drops_locals() {
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let dropped = Arc::new(AtomicBool::new(false));
    let saw = Arc::new(AtomicBool::new(false));
    seed.run_on_context({
        let dropped = Arc::clone(&dropped);
        let saw = Arc::clone(&saw);
        move || {
            let context = Context::create_on_reactor().unwrap();
            let body = context.clone();
            context
                .run_on_context(move || {
                    body.with_locals(|map| {
                        map.insert(7u32);
                        map.insert(DropFlag {
                            flag: dropped,
                            at: Arc::new(Mutex::new(None)),
                        });
                    })
                    .unwrap();
                    let later = body.clone();
                    body.run_on_context({
                        let saw = Arc::clone(&saw);
                        move || {
                            let value = later.with_locals(|map| map.get::<u32>().copied()).unwrap();
                            saw.store(value == Some(7), Ordering::SeqCst);
                        }
                    })
                    .unwrap();
                    body.close().unwrap();
                    let ran = Arc::new(AtomicBool::new(false));
                    let ran_flag = Arc::clone(&ran);
                    assert_eq!(
                        body.execute(move || ran_flag.store(true, Ordering::SeqCst)),
                        Err(RuntimeError::Closed)
                    );
                    assert!(!ran.load(Ordering::SeqCst));
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || {
        saw.load(Ordering::SeqCst) && dropped.load(Ordering::SeqCst)
    });
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn close_waits_for_a_pending_task() {
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let dropped = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let waker = Arc::new(Mutex::new(None));
    let send = Arc::new(Mutex::new(None));
    seed.run_on_context({
        let dropped = Arc::clone(&dropped);
        let started = Arc::clone(&started);
        let release = Arc::clone(&release);
        let waker = Arc::clone(&waker);
        let send = Arc::clone(&send);
        move || {
            let context = Context::create_on_reactor().unwrap();
            *send.lock().unwrap() = Some(context.send());
            let task_context = context.clone();
            context
                .spawn_local(async move {
                    task_context
                        .with_locals(|map| {
                            map.insert(DropFlag {
                                flag: dropped,
                                at: Arc::new(Mutex::new(None)),
                            });
                        })
                        .unwrap();
                    started.store(true, Ordering::SeqCst);
                    poll_fn(|context| {
                        if release.load(Ordering::SeqCst) {
                            Poll::Ready(())
                        } else {
                            *waker.lock().unwrap() = Some(context.waker().clone());
                            Poll::Pending
                        }
                    })
                    .await;
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || started.load(Ordering::SeqCst));
    let send = send.lock().unwrap().clone().unwrap();
    send.close().unwrap();
    assert!(!dropped.load(Ordering::SeqCst));
    assert_eq!(send.spawn(async {}), Err(RuntimeError::Closed));
    release.store(true, Ordering::SeqCst);
    waker.lock().unwrap().take().unwrap().wake();
    drive_until(&runtime, || dropped.load(Ordering::SeqCst));
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn close_leaves_another_contexts_locals() {
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let first_dropped = Arc::new(AtomicBool::new(false));
    let second_dropped = Arc::new(AtomicBool::new(false));
    let keep = Arc::new(Mutex::new(None));
    let second_stored = Arc::new(AtomicBool::new(false));
    seed.run_on_context({
        let first_dropped = Arc::clone(&first_dropped);
        let second_dropped = Arc::clone(&second_dropped);
        let keep = Arc::clone(&keep);
        let second_stored = Arc::clone(&second_stored);
        move || {
            let first = Context::create_on_reactor().unwrap();
            let second = Context::create_on_reactor().unwrap();
            *keep.lock().unwrap() = Some(second.send());
            let first_body = first.clone();
            let second_body = second.clone();
            first
                .run_on_context(move || {
                    first_body
                        .with_locals(|map| {
                            map.insert(DropFlag {
                                flag: first_dropped,
                                at: Arc::new(Mutex::new(None)),
                            });
                        })
                        .unwrap();
                    let second_in_task = second_body.clone();
                    second_body
                        .run_on_context(move || {
                            second_in_task
                                .with_locals(|map| {
                                    map.insert(DropFlag {
                                        flag: second_dropped,
                                        at: Arc::new(Mutex::new(None)),
                                    });
                                })
                                .unwrap();
                            second_stored.store(true, Ordering::SeqCst);
                        })
                        .unwrap();
                    first_body.close().unwrap();
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || {
        second_stored.load(Ordering::SeqCst) && first_dropped.load(Ordering::SeqCst)
    });
    assert!(!second_dropped.load(Ordering::SeqCst));
    drop(runtime);
    assert!(second_dropped.load(Ordering::SeqCst));
}

#[test]
fn close_on_another_runtime_keeps_that_runtimes_locals() {
    let keep = Arc::new(Mutex::new(None));
    let runtime_a = auto(1, 4);
    let runtime_b = auto(1, 4);
    let seed_a = runtime_a.create_context();
    let seed_b = runtime_b.create_context();
    let a_send = Arc::new(Mutex::new(None));
    let a_published = Arc::new(AtomicBool::new(false));
    let a_dropped = Arc::new(AtomicBool::new(false));
    let a_at = Arc::new(Mutex::new(None));
    let b_dropped = Arc::new(AtomicBool::new(false));
    let b_at = Arc::new(Mutex::new(None));
    let b_id = Arc::new(Mutex::new(None));
    let b_reactor = Arc::new(Mutex::new(None));
    let go_close = Arc::new(AtomicBool::new(false));
    let b_still = Arc::new(AtomicBool::new(false));
    let b_done = Arc::new(AtomicBool::new(false));

    seed_a
        .run_on_context({
            let a_send = Arc::clone(&a_send);
            let a_published = Arc::clone(&a_published);
            let a_dropped = Arc::clone(&a_dropped);
            let a_at = Arc::clone(&a_at);
            move || {
                let context = Context::create_on_reactor().unwrap();
                let body = context.clone();
                context
                    .run_on_context(move || {
                        body.with_locals(|map| {
                            map.insert(DropFlag {
                                flag: a_dropped,
                                at: a_at,
                            });
                        })
                        .unwrap();
                        *a_send.lock().unwrap() = Some(body.send());
                        a_published.store(true, Ordering::SeqCst);
                    })
                    .unwrap();
            }
        })
        .unwrap();
    seed_b
        .run_on_context({
            let a_send = Arc::clone(&a_send);
            let b_dropped = Arc::clone(&b_dropped);
            let b_at = Arc::clone(&b_at);
            let keep = Arc::clone(&keep);
            let b_id = Arc::clone(&b_id);
            let b_reactor = Arc::clone(&b_reactor);
            let go_close = Arc::clone(&go_close);
            let b_still = Arc::clone(&b_still);
            let b_done = Arc::clone(&b_done);
            move || {
                let context = Context::create_on_reactor().unwrap();
                *keep.lock().unwrap() = Some(context.send());
                let body = context.clone();
                context
                    .run_on_context(move || {
                        body.with_locals(|map| {
                            map.insert(7u32);
                            map.insert(DropFlag {
                                flag: b_dropped,
                                at: b_at,
                            });
                        })
                        .unwrap();
                        *b_id.lock().unwrap() = Some(body.id());
                        *b_reactor.lock().unwrap() = Some(body.reactor_id());
                        let start = Instant::now();
                        while !go_close.load(Ordering::SeqCst) {
                            if start.elapsed() > Duration::from_secs(2) {
                                b_done.store(true, Ordering::SeqCst);
                                return;
                            }
                            thread::sleep(Duration::from_millis(1));
                        }
                        let send = a_send.lock().unwrap().clone().unwrap();
                        send.close().unwrap();
                        let still = body.with_locals(|map| map.get::<u32>().copied()).unwrap();
                        b_still.store(still == Some(7), Ordering::SeqCst);
                        b_done.store(true, Ordering::SeqCst);
                    })
                    .unwrap();
            }
        })
        .unwrap();

    // Close only after A's inserting unit has ended, and do it on B's reactor.
    drive_until(&runtime_a, || {
        a_published.load(Ordering::SeqCst) && runtime_a.ended_units() >= 2
    });
    go_close.store(true, Ordering::SeqCst);
    drive_until(&runtime_a, || {
        b_done.load(Ordering::SeqCst) && a_dropped.load(Ordering::SeqCst)
    });

    let send = a_send.lock().unwrap().clone().unwrap();
    let b_context = b_id.lock().unwrap().unwrap();
    assert_eq!(send.id(), b_context);
    assert_eq!(send.id(), 2);
    assert_eq!(send.reactor_id(), 0);
    assert_eq!(*b_reactor.lock().unwrap(), Some(0));
    assert!(b_still.load(Ordering::SeqCst));
    assert!(!b_dropped.load(Ordering::SeqCst));
    assert_eq!(
        *a_at.lock().unwrap(),
        Some(runtime_a.reactor_thread_id(0).unwrap())
    );
    assert!(runtime_a.panic_reports().is_empty());
    assert!(runtime_b.panic_reports().is_empty());
    drop(runtime_a);
    assert!(!b_dropped.load(Ordering::SeqCst));
    let b_thread = runtime_b.reactor_thread_id(0);
    drop(runtime_b);
    assert!(b_dropped.load(Ordering::SeqCst));
    assert_eq!(*b_at.lock().unwrap(), b_thread);
}

struct LogDrop {
    log: Arc<Mutex<Vec<&'static str>>>,
    label: &'static str,
}

impl Drop for LogDrop {
    fn drop(&mut self) {
        self.log.lock().unwrap().push(self.label);
    }
}

struct PendingProbe {
    context: Context,
    started: Arc<AtomicBool>,
    saw: Arc<AtomicBool>,
    log: Arc<Mutex<Vec<&'static str>>>,
    armed: bool,
}

impl Drop for PendingProbe {
    fn drop(&mut self) {
        let seen = self
            .context
            .with_locals(|map| map.get::<u32>().copied())
            .ok()
            .flatten();
        self.saw.store(seen == Some(7), Ordering::SeqCst);
        self.log.lock().unwrap().push("future");
    }
}

impl Future for PendingProbe {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _context: &mut TaskContext<'_>) -> Poll<()> {
        let probe = self.get_mut();
        if !probe.armed {
            let log = Arc::clone(&probe.log);
            probe
                .context
                .with_locals(|map| {
                    map.insert(7u32);
                    map.insert(LogDrop {
                        log,
                        label: "locals",
                    });
                })
                .unwrap();
            probe.armed = true;
            probe.started.store(true, Ordering::SeqCst);
        }
        Poll::Pending
    }
}

fn arm_pending_probe(
    runtime: &Runtime,
) -> (
    crate::ContextSend,
    Arc<AtomicBool>,
    Arc<Mutex<Vec<&'static str>>>,
) {
    let seed = runtime.create_context();
    let started = Arc::new(AtomicBool::new(false));
    let saw = Arc::new(AtomicBool::new(false));
    let log = Arc::new(Mutex::new(Vec::new()));
    let send = Arc::new(Mutex::new(None));
    seed.run_on_context({
        let started = Arc::clone(&started);
        let saw = Arc::clone(&saw);
        let log = Arc::clone(&log);
        let send = Arc::clone(&send);
        move || {
            let context = Context::create_on_reactor().unwrap();
            *send.lock().unwrap() = Some(context.send());
            let probe = context.clone();
            context
                .spawn_local(PendingProbe {
                    context: probe,
                    started,
                    saw,
                    log,
                    armed: false,
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(runtime, || started.load(Ordering::SeqCst));
    let send = send.lock().unwrap().clone().unwrap();
    (send, saw, log)
}

#[test]
fn pending_drop_after_close_sees_locals() {
    let runtime = auto(1, 4);
    let (send, saw, log) = arm_pending_probe(&runtime);
    assert!(log.lock().unwrap().is_empty());
    send.close().unwrap();
    assert!(log.lock().unwrap().is_empty());
    drop(runtime);
    assert!(saw.load(Ordering::SeqCst));
    assert_eq!(*log.lock().unwrap(), ["future", "locals"]);
}

#[test]
fn pending_drop_on_shutdown_sees_locals() {
    let runtime = auto(1, 4);
    let (_send, saw, log) = arm_pending_probe(&runtime);
    assert!(log.lock().unwrap().is_empty());
    drop(runtime);
    assert!(saw.load(Ordering::SeqCst));
    assert_eq!(*log.lock().unwrap(), ["future", "locals"]);
}

struct PanicOnDrop {
    context: Context,
    log: Arc<Mutex<Vec<&'static str>>>,
    armed: bool,
}

impl Drop for PanicOnDrop {
    fn drop(&mut self) {
        self.log.lock().unwrap().push("future");
        panic!("drop-panic");
    }
}

impl Future for PanicOnDrop {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _context: &mut TaskContext<'_>) -> Poll<()> {
        let probe = self.get_mut();
        if !probe.armed {
            let log = Arc::clone(&probe.log);
            probe
                .context
                .with_locals(|map| {
                    map.insert(7u32);
                    map.insert(LogDrop {
                        log,
                        label: "locals",
                    });
                })
                .unwrap();
            probe.armed = true;
        }
        Poll::Ready(())
    }
}

#[test]
fn drop_panic_still_ends_unit() {
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let log = Arc::new(Mutex::new(Vec::new()));
    let send = Arc::new(Mutex::new(None));
    let context_id = Arc::new(Mutex::new(None));
    seed.run_on_context({
        let log = Arc::clone(&log);
        let send = Arc::clone(&send);
        let context_id = Arc::clone(&context_id);
        move || {
            let context = Context::create_on_reactor().unwrap();
            *context_id.lock().unwrap() = Some(context.id());
            *send.lock().unwrap() = Some(context.send());
            let probe = context.clone();
            context
                .spawn_local(PanicOnDrop {
                    context: probe,
                    log,
                    armed: false,
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || {
        !runtime.panic_reports().is_empty() && runtime.ended_units() >= 2
    });
    let context_id = context_id.lock().unwrap().unwrap();
    let reports = runtime.panic_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].context_id, context_id);
    assert!(reports[0].message.contains("drop-panic"));
    assert_eq!(*log.lock().unwrap(), ["future"]);
    assert_eq!(runtime.permits_in_use(), 0);
    let handle = send.lock().unwrap().take().unwrap();
    handle.close().unwrap();
    drive_until(&runtime, || log.lock().unwrap().len() == 2);
    assert_eq!(*log.lock().unwrap(), ["future", "locals"]);
    assert_eq!(runtime.panic_reports().len(), 1);
}

#[test]
fn pending_drop_panic_returns_permit() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let started = Arc::new(AtomicBool::new(false));
    let log = Arc::new(Mutex::new(Vec::new()));
    let context_id = Arc::new(AtomicU64::new(0));
    context
        .spawn(PendingHold {
            started: Arc::clone(&started),
            log: Arc::clone(&log),
            context_id: Arc::clone(&context_id),
            armed: false,
        })
        .unwrap();
    drive_until(&runtime, || started.load(Ordering::SeqCst));
    assert_eq!(runtime.permits_in_use(), 1);
    assert_eq!(
        runtime.shutdown(Duration::from_millis(50)).unwrap(),
        ShutdownOutcome::TimedOut
    );
    drive_until(&runtime, || {
        runtime.permits_in_use() == 0
            && !runtime.panic_reports().is_empty()
            && log.lock().unwrap().len() == 2
            && runtime.clear_current().is_some()
    });
    assert_eq!(runtime.permits_in_use(), 0);
    assert_eq!(*log.lock().unwrap(), ["future", "locals"]);
    assert_eq!(runtime.clear_current(), Some(None));
    let reports = runtime.panic_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].context_id, context_id.load(Ordering::SeqCst));
    assert!(reports[0].message.contains("pending-drop-panic"));
}

struct PendingHold {
    started: Arc<AtomicBool>,
    log: Arc<Mutex<Vec<&'static str>>>,
    context_id: Arc<AtomicU64>,
    armed: bool,
}

impl Drop for PendingHold {
    fn drop(&mut self) {
        self.log.lock().unwrap().push("future");
        panic!("pending-drop-panic");
    }
}

impl Future for PendingHold {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _context: &mut TaskContext<'_>) -> Poll<()> {
        let hold = self.get_mut();
        if !hold.armed {
            let id = tls::current().unwrap();
            hold.context_id.store(id, Ordering::SeqCst);
            let log = Arc::clone(&hold.log);
            tls::with_locals(id, |map| {
                map.insert(LogDrop {
                    log,
                    label: "locals",
                });
            })
            .unwrap();
            hold.armed = true;
            hold.started.store(true, Ordering::SeqCst);
        }
        Poll::Pending
    }
}

struct UnspawnedProbe {
    id: u64,
    other_id: u64,
    saw: Arc<AtomicBool>,
}

impl Drop for UnspawnedProbe {
    fn drop(&mut self) {
        let current = tls::current();
        let own = if current == Some(self.id) {
            tls::with_locals(self.id, |map| map.get::<u32>().copied())
                .ok()
                .flatten()
        } else {
            None
        };
        self.saw.store(
            own == Some(7) && current != Some(self.other_id),
            Ordering::SeqCst,
        );
    }
}

impl Future for UnspawnedProbe {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _context: &mut TaskContext<'_>) -> Poll<()> {
        Poll::Pending
    }
}

struct HoldForUnspawned {
    context: Context,
    other_id: u64,
    release: Arc<AtomicBool>,
    started: Arc<AtomicBool>,
    saw: Arc<AtomicBool>,
    armed: bool,
}

impl Future for HoldForUnspawned {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _context: &mut TaskContext<'_>) -> Poll<()> {
        let hold = self.get_mut();
        if !hold.armed {
            hold.context.with_locals(|map| map.insert(7u32)).unwrap();
            hold.context
                .send()
                .spawn(UnspawnedProbe {
                    id: hold.context.id(),
                    other_id: hold.other_id,
                    saw: Arc::clone(&hold.saw),
                })
                .unwrap();
            hold.armed = true;
            hold.started.store(true, Ordering::SeqCst);
        }
        while !hold.release.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        Poll::Pending
    }
}

#[test]
fn unspawned_drop_observes_locals() {
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let other_ready = Arc::new(AtomicBool::new(false));
    let other_id = Arc::new(Mutex::new(0));
    seed.run_on_context({
        let other_ready = Arc::clone(&other_ready);
        let other_id = Arc::clone(&other_id);
        move || {
            let other = Context::create_on_reactor().unwrap();
            *other_id.lock().unwrap() = other.id();
            let marker = other.clone();
            other
                .execute(move || {
                    marker.with_locals(|map| map.insert(9u32)).unwrap();
                    other_ready.store(true, Ordering::SeqCst);
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || other_ready.load(Ordering::SeqCst));

    let release = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicBool::new(false));
    let saw = Arc::new(AtomicBool::new(false));
    let other = other_id.lock().unwrap().to_owned();
    seed.run_on_context({
        let release = Arc::clone(&release);
        let started = Arc::clone(&started);
        let saw = Arc::clone(&saw);
        move || {
            let context = Context::create_on_reactor().unwrap();
            let hold = context.clone();
            context
                .spawn_local(HoldForUnspawned {
                    context: hold,
                    other_id: other,
                    release,
                    started,
                    saw,
                    armed: false,
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || started.load(Ordering::SeqCst));
    assert!(!saw.load(Ordering::SeqCst));
    assert_eq!(
        runtime.shutdown(Duration::from_millis(100)).unwrap(),
        ShutdownOutcome::TimedOut
    );
    release.store(true, Ordering::SeqCst);
    drive_until(&runtime, || saw.load(Ordering::SeqCst));
    assert!(saw.load(Ordering::SeqCst));
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn send_handle_enqueues_to_its_context_id() {
    let runtime = auto(1, 8);
    let seed = runtime.create_context();
    let seen = Arc::new(Mutex::new(None));
    seed.run_on_context({
        let seen = Arc::clone(&seen);
        move || {
            let first = Context::create_on_reactor().unwrap();
            let second = Context::create_on_reactor().unwrap();
            let first_id = first.id();
            let first_reactor = first.reactor_id();
            let send = first.send();
            second
                .execute(move || {
                    send.run_on_context(move || {
                        *seen.lock().unwrap() = Some((
                            current_context_id(),
                            crate::current_reactor_id(),
                            first_id,
                            first_reactor,
                        ));
                    })
                    .unwrap();
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(&runtime, || seen.lock().unwrap().is_some());
    let (current, reactor, id, expected_reactor) = seen.lock().unwrap().unwrap();
    assert_eq!(current, Some(id));
    assert_eq!(reactor, Some(expected_reactor));
}

#[test]
fn admission_order_is_fifo() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    for _ in 0..3 {
        context.spawn(async {}).unwrap();
    }
    drive_until(&runtime, || spawns(&runtime.events()).len() == 3);
    let spawned = spawns(&runtime.events());
    let ids: Vec<_> = spawned.iter().map(|(_, task)| *task).collect();
    assert_eq!(ids.len(), 3);
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn self_wake_still_lets_a_later_task_run() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let polls = Arc::new(AtomicUsize::new(0));
    let later_done = Arc::new(AtomicBool::new(false));
    let self_done = Arc::new(AtomicBool::new(false));
    context
        .spawn({
            let polls = Arc::clone(&polls);
            let later_done = Arc::clone(&later_done);
            let self_done = Arc::clone(&self_done);
            poll_fn(move |task| {
                polls.fetch_add(1, Ordering::SeqCst);
                if later_done.load(Ordering::SeqCst) {
                    self_done.store(true, Ordering::SeqCst);
                    return Poll::Ready(());
                }
                task.waker().wake_by_ref();
                Poll::Pending
            })
        })
        .unwrap();
    drive_until(&runtime, || polls.load(Ordering::SeqCst) >= 1);
    context
        .spawn({
            let later_done = Arc::clone(&later_done);
            async move {
                later_done.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    drive_until(&runtime, || {
        later_done.load(Ordering::SeqCst) && self_done.load(Ordering::SeqCst)
    });
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn send_handle_cannot_touch_locals() {
    fn assert_locals<T: HasLocals>() {}
    assert_locals::<Context>();
    let runtime = auto(1, 4);
    let send = runtime.create_context();
    let id = send.id();
    let ran = Arc::new(AtomicBool::new(false));
    send.run_on_context({
        let ran = Arc::clone(&ran);
        move || ran.store(current_context_id() == Some(id), Ordering::SeqCst)
    })
    .unwrap();
    drive_until(&runtime, || ran.load(Ordering::SeqCst));
    assert!(ran.load(Ordering::SeqCst));
}

#[test]
fn run_on_context_runs_after_the_caller_returns() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let ran = Arc::new(AtomicBool::new(false));
    let caller_done = Arc::new(AtomicBool::new(false));
    context
        .run_on_context({
            let context = context.clone();
            let ran = Arc::clone(&ran);
            let caller_done = Arc::clone(&caller_done);
            move || {
                context
                    .run_on_context({
                        let ran = Arc::clone(&ran);
                        move || ran.store(true, Ordering::SeqCst)
                    })
                    .unwrap();
                assert!(!ran.load(Ordering::SeqCst));
                caller_done.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    drive_until(&runtime, || {
        caller_done.load(Ordering::SeqCst) && ran.load(Ordering::SeqCst)
    });
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn execute_on_current_context_can_run_inline() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let done = Arc::new(AtomicBool::new(false));
    context
        .run_on_context({
            let context = context.clone();
            let done = Arc::clone(&done);
            move || {
                let ran = Arc::new(AtomicBool::new(false));
                context
                    .execute({
                        let ran = Arc::clone(&ran);
                        move || ran.store(true, Ordering::SeqCst)
                    })
                    .unwrap();
                assert!(ran.load(Ordering::SeqCst));
                done.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    drive_until(&runtime, || done.load(Ordering::SeqCst));
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn execute_of_another_context_does_not_run_inline() {
    let runtime = auto(1, 4);
    let first = runtime.create_context();
    let second = runtime.create_context();
    let ran = Arc::new(AtomicBool::new(false));
    let during_caller = Arc::new(AtomicBool::new(false));
    first
        .run_on_context({
            let second = second.clone();
            let ran = Arc::clone(&ran);
            let during_caller = Arc::clone(&during_caller);
            move || {
                second
                    .execute({
                        let ran = Arc::clone(&ran);
                        move || ran.store(true, Ordering::SeqCst)
                    })
                    .unwrap();
                during_caller.store(!ran.load(Ordering::SeqCst), Ordering::SeqCst);
            }
        })
        .unwrap();
    drive_until(&runtime, || {
        during_caller.load(Ordering::SeqCst) && ran.load(Ordering::SeqCst)
    });
    assert!(during_caller.load(Ordering::SeqCst));
    assert!(ran.load(Ordering::SeqCst));
}

#[test]
fn execute_of_another_runtime_does_not_run_inline() {
    let runtime_a = auto(1, 4);
    let runtime_b = auto(1, 4);
    let context_a = runtime_a.create_context();
    let context_b = runtime_b.create_context();
    assert_eq!(context_a.id(), context_b.id());
    let seen_thread = Arc::new(Mutex::new(None));
    let caller_done = Arc::new(AtomicBool::new(false));
    context_b
        .run_on_context({
            let context_a = context_a.clone();
            let seen_thread = Arc::clone(&seen_thread);
            let caller_done = Arc::clone(&caller_done);
            move || {
                context_a
                    .execute({
                        let seen_thread = Arc::clone(&seen_thread);
                        move || {
                            *seen_thread.lock().unwrap() = Some(thread::current().id());
                        }
                    })
                    .unwrap();
                caller_done.store(true, Ordering::SeqCst);
            }
        })
        .unwrap();
    drive_until(&runtime_b, || caller_done.load(Ordering::SeqCst));
    drive_until(&runtime_a, || seen_thread.lock().unwrap().is_some());
    let thread_a = runtime_a.reactor_thread_id(context_a.reactor_id());
    let thread_b = runtime_b.reactor_thread_id(context_b.reactor_id());
    assert_eq!(*seen_thread.lock().unwrap(), thread_a);
    assert_ne!(*seen_thread.lock().unwrap(), thread_b);
    assert!(runtime_a.panic_reports().is_empty());
    assert!(runtime_b.panic_reports().is_empty());
}

#[test]
fn same_context_request_reply_completes() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    let value = Arc::new(Mutex::new(None));
    let slot = Arc::new(Mutex::new(None));
    let probe = Arc::new(Mutex::new(()));
    let unlocked = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    context
        .spawn(Reply {
            sent: false,
            context: context.clone(),
            value: Arc::clone(&value),
            slot: Arc::clone(&slot),
            probe: Arc::clone(&probe),
            unlocked: Arc::clone(&unlocked),
            done: Arc::clone(&done),
        })
        .unwrap();
    drive_until(&runtime, || done.load(Ordering::SeqCst));
    assert!(unlocked.load(Ordering::SeqCst));
    assert_eq!(*value.lock().unwrap(), Some(1));
    assert!(runtime.panic_reports().is_empty());
}

struct PanicLocal;

impl Drop for PanicLocal {
    fn drop(&mut self) {
        panic!("local-drop-panic");
    }
}

fn install_panicking_local(
    runtime: &Runtime,
) -> (crate::ContextSend, u64, Arc<Mutex<Vec<&'static str>>>) {
    let seed = runtime.create_context();
    let send = Arc::new(Mutex::new(None));
    let id = Arc::new(AtomicU64::new(0));
    let kept = Arc::new(Mutex::new(Vec::new()));
    let stored = Arc::new(AtomicBool::new(false));
    seed.run_on_context({
        let send = Arc::clone(&send);
        let id = Arc::clone(&id);
        let kept = Arc::clone(&kept);
        let stored = Arc::clone(&stored);
        move || {
            let context = Context::create_on_reactor().unwrap();
            let body = context.clone();
            context
                .run_on_context(move || {
                    body.with_locals(|map| {
                        map.insert(LogDrop {
                            log: Arc::clone(&kept),
                            label: "kept",
                        });
                        map.insert(PanicLocal);
                    })
                    .unwrap();
                    id.store(body.id(), Ordering::SeqCst);
                    *send.lock().unwrap() = Some(body.send());
                    stored.store(true, Ordering::SeqCst);
                })
                .unwrap();
        }
    })
    .unwrap();
    drive_until(runtime, || stored.load(Ordering::SeqCst));
    let send = send.lock().unwrap().take().unwrap();
    (send, id.load(Ordering::SeqCst), kept)
}

#[test]
fn local_drop_panic_on_close_is_reported_and_reactor_lives() {
    let runtime = auto(1, 4);
    let (send, id, kept) = install_panicking_local(&runtime);
    let other = runtime.create_context();
    let ran = Arc::new(AtomicBool::new(false));
    send.close().unwrap();
    drive_until(&runtime, || {
        runtime
            .panic_reports()
            .iter()
            .any(|report| report.message.contains("local-drop-panic"))
            && kept.lock().unwrap().contains(&"kept")
    });
    assert!(runtime.reactors_alive() >= 1);
    assert_eq!(send.spawn(async {}), Err(RuntimeError::Closed));
    other
        .execute({
            let ran = Arc::clone(&ran);
            move || ran.store(true, Ordering::SeqCst)
        })
        .unwrap();
    drive_until(&runtime, || ran.load(Ordering::SeqCst));
    let reports = runtime.panic_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].context_id, id);
    assert!(reports[0].message.contains("local-drop-panic"));
    assert_eq!(
        runtime.shutdown(Duration::from_secs(2)).unwrap(),
        ShutdownOutcome::Stopped
    );
}

#[test]
fn local_drop_panic_on_shutdown_is_reported() {
    let runtime = auto(1, 4);
    let (send, id, kept) = install_panicking_local(&runtime);
    assert_eq!(
        runtime.shutdown(Duration::from_secs(2)).unwrap(),
        ShutdownOutcome::Stopped
    );
    assert_eq!(runtime.reactors_alive(), 0);
    assert!(kept.lock().unwrap().contains(&"kept"));
    let reports = runtime.panic_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].context_id, id);
    assert!(reports[0].message.contains("local-drop-panic"));
    assert_eq!(send.spawn(async {}), Err(RuntimeError::Rejected));
}

#[test]
fn panicked_reactor_rejects_submission_and_shutdown() {
    let runtime = auto(1, 4);
    let context = runtime.create_context();
    runtime.panic_reactor(0);
    drive_until(&runtime, || runtime.reactors_alive() == 0);
    assert_eq!(context.spawn(async {}), Err(RuntimeError::Failed));
    assert_eq!(
        runtime.shutdown(Duration::from_secs(2)),
        Ok(ShutdownOutcome::StoppedWithFailures)
    );
    let reports = runtime.panic_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].context_id, 0);
    assert!(reports[0].message.contains("reactor-bomb"));
    assert_eq!(runtime.join(), Ok(ShutdownOutcome::StoppedWithFailures));
    assert_eq!(runtime.reactors_alive(), 0);
}

trait HasLocals {}
impl HasLocals for Context {}

impl Gate {
    fn clone_gate(&self) -> Self {
        Self {
            go: Arc::clone(&self.go),
            waker: Arc::clone(&self.waker),
            polls: Arc::clone(&self.polls),
            started: Arc::clone(&self.started),
            dropped_on: Arc::clone(&self.dropped_on),
        }
    }
}

struct PendLater {
    started: bool,
    flag: Arc<AtomicBool>,
    slot: Arc<Mutex<Option<Waker>>>,
    saw: Arc<AtomicBool>,
}

impl Future for PendLater {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<()> {
        let this = self.get_mut();
        if !this.started {
            this.started = true;
            *this.slot.lock().unwrap() = Some(context.waker().clone());
            return Poll::Pending;
        }
        this.saw
            .store(this.flag.load(Ordering::SeqCst), Ordering::SeqCst);
        Poll::Ready(())
    }
}

struct Reply {
    sent: bool,
    context: crate::ContextSend,
    value: Arc<Mutex<Option<u32>>>,
    slot: Arc<Mutex<Option<Waker>>>,
    probe: Arc<Mutex<()>>,
    unlocked: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl Future for Reply {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<()> {
        let this = self.get_mut();
        if this.value.lock().unwrap().is_some() {
            this.done.store(true, Ordering::SeqCst);
            return Poll::Ready(());
        }
        *this.slot.lock().unwrap() = Some(context.waker().clone());
        if !this.sent {
            this.sent = true;
            let value = Arc::clone(&this.value);
            let slot = Arc::clone(&this.slot);
            this.context
                .run_on_context(move || {
                    *value.lock().unwrap() = Some(1);
                    if let Some(waker) = slot.lock().unwrap().take() {
                        waker.wake();
                    }
                })
                .unwrap();
        }
        this.unlocked
            .store(this.probe.try_lock().is_ok(), Ordering::SeqCst);
        Poll::Pending
    }
}

#[test]
fn fire_and_forget_panic_is_reported() {
    let runtime = auto(1, 4);
    runtime
        .create_context()
        .spawn(async {
            panic!("fire-and-forget");
        })
        .unwrap();
    drive_until(&runtime, || runtime.permits_in_use() == 0);
    let reports = runtime.panic_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].message, "fire-and-forget");
}

#[test]
fn panic_reports_are_bounded_ordered_and_drainable() {
    let runtime = Builder::new().panic_report_capacity(2).build().unwrap();
    for message in ["first", "second", "third"] {
        runtime
            .create_context()
            .spawn(async move {
                panic!("{message}");
            })
            .unwrap();
        drive_until(&runtime, || runtime.permits_in_use() == 0);
    }
    assert_eq!(runtime.dropped_panic_reports(), 1);
    let reports = runtime.take_panic_reports();
    assert_eq!(
        reports
            .iter()
            .map(|r| r.message.as_str())
            .collect::<Vec<_>>(),
        ["second", "third"]
    );
    assert!(runtime.panic_reports().is_empty());
    assert_eq!(runtime.dropped_panic_reports(), 1);
}

#[test]
fn zero_panic_report_capacity_counts_every_report() {
    let runtime = Builder::new().panic_report_capacity(0).build().unwrap();
    runtime
        .create_context()
        .spawn(async {
            panic!("discard-visible");
        })
        .unwrap();
    drive_until(&runtime, || runtime.permits_in_use() == 0);
    assert!(runtime.panic_reports().is_empty());
    assert_eq!(runtime.dropped_panic_reports(), 1);
}

#[test]
fn local_destructor_has_owner_context_and_cannot_recreate_locals() {
    struct Probe {
        context: Context,
        observed: Arc<AtomicBool>,
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            let correct = current_context_id() == Some(self.context.id());
            let denied = matches!(
                self.context.with_locals(|map| map.insert(1u32)),
                Err(RuntimeError::Closed)
            );
            let rejected = self.context.execute(|| {}) == Err(RuntimeError::Closed);
            self.observed
                .store(correct && denied && rejected, Ordering::SeqCst);
        }
    }
    let runtime = auto(1, 4);
    let seed = runtime.create_context();
    let observed = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    seed.run_on_context({
        let observed = Arc::clone(&observed);
        move || {
            let context = Context::create_on_reactor().unwrap();
            let body = context.clone();
            context
                .execute(move || {
                    let probe = Probe {
                        context: body.clone(),
                        observed,
                    };
                    body.with_locals(|map| map.insert(probe)).unwrap();
                    tx.send(body.send()).unwrap();
                })
                .unwrap();
        }
    })
    .unwrap();
    rx.recv_timeout(Duration::from_secs(2))
        .unwrap()
        .close()
        .unwrap();
    drive_until(&runtime, || observed.load(Ordering::SeqCst));
    assert!(runtime.panic_reports().is_empty());
}
