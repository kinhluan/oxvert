use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskContext, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use crate::context::{Context, current_context_id, unit_epoch};
use crate::runtime::{Builder, Runtime, RuntimeError, ShutdownOutcome};
use crate::schedule::{SchedEvent, SchedKind};
use crate::{join_from_current_thread, shutdown_from_current_thread};

fn manual(reactors: usize, capacity: usize) -> Runtime {
    Builder::new()
        .reactors(reactors)
        .capacity(capacity)
        .manual(true)
        .build()
        .unwrap()
}

fn auto(reactors: usize, capacity: usize) -> Runtime {
    Builder::new()
        .reactors(reactors)
        .capacity(capacity)
        .build()
        .unwrap()
}

fn drive_until(runtime: &Runtime, mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        runtime.drive_turn();
    }
    panic!("exceeded scheduling turns: {:?}", runtime.events());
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
fn context_created_on_reactor_stays_there() {
    let runtime = manual(2, 8);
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
    let runtime = manual(3, 8);
    let reactors: Vec<_> = (0..6)
        .map(|_| runtime.create_context().reactor_id())
        .collect();
    assert_eq!(reactors, vec![0, 1, 2, 0, 1, 2]);
}

#[test]
fn context_does_not_migrate() {
    let runtime = manual(2, 8);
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
    let runtime = manual(1, 1);
    let context = runtime.create_context();
    let gate = Gate::pending();
    context.spawn(gate).unwrap();
    assert_eq!(runtime.permits_in_use(), 1);
    assert_eq!(context.spawn(async {}), Err(RuntimeError::AdmissionFull));
    assert_eq!(runtime.permits_in_use(), 1);
}

#[test]
fn spawned_tasks_keep_their_permits() {
    let runtime = manual(1, 2);
    let context = runtime.create_context();
    let first = Gate::pending();
    let second = Gate::pending();
    context.spawn(first.clone_gate()).unwrap();
    context.spawn(second.clone_gate()).unwrap();
    runtime.drive_turn();
    runtime.drive_turn();
    assert_eq!(runtime.permits_in_use(), 2);
    assert_eq!(context.spawn(async {}), Err(RuntimeError::AdmissionFull));
    first.wake();
    drive_until(&runtime, || runtime.permits_in_use() == 1);
    context.spawn(async {}).unwrap();
}

#[test]
fn wake_is_polled_while_admission_is_full() {
    let runtime = manual(1, 1);
    let context = runtime.create_context();
    let gate = Gate::pending();
    let polls = Arc::clone(&gate.polls);
    context.spawn(gate.clone_gate()).unwrap();
    runtime.drive_turn();
    runtime.drive_turn();
    assert_eq!(polls.load(Ordering::SeqCst), 1);
    assert_eq!(context.spawn(async {}), Err(RuntimeError::AdmissionFull));
    gate.wake();
    runtime.drive_turn();
    assert!(polls.load(Ordering::SeqCst) >= 2);
}

#[test]
fn permit_returns_when_the_task_finishes() {
    let runtime = manual(1, 1);
    let context = runtime.create_context();
    context.spawn(async {}).unwrap();
    assert_eq!(context.spawn(async {}), Err(RuntimeError::AdmissionFull));
    runtime.drive_turn();
    assert_eq!(context.spawn(async {}), Err(RuntimeError::AdmissionFull));
    runtime.drive_turn();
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
    assert!(runtime.reactors_alive() >= 1);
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
    assert!(runtime.reactors_alive() >= 1);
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
fn failed_startup_leaves_no_reactor_thread() {
    let Err(error) = Builder::new().reactors(2).fail_reactor(1).build() else {
        panic!("startup should fail");
    };
    assert!(error.started >= 1);
    assert_eq!(error.live, 0);
}

#[test]
fn unwind_panic_is_reported_and_reactor_continues() {
    let runtime = manual(1, 4);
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
    let runtime = manual(1, 1);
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
    let runtime = manual(1, 4);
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
    let runtime = manual(1, 4);
    let context = runtime.create_context();
    let flag = Arc::new(AtomicBool::new(false));
    let bad = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    context
        .spawn(ReadyAwait {
            phase: 0,
            flag: Arc::clone(&flag),
            done: Arc::clone(&done),
        })
        .unwrap();
    context
        .spawn({
            let flag = Arc::clone(&flag);
            let bad = Arc::clone(&bad);
            async move {
                if !flag.load(Ordering::SeqCst) {
                    bad.store(true, Ordering::SeqCst);
                }
            }
        })
        .unwrap();
    drive_until(&runtime, || done.load(Ordering::SeqCst));
    runtime.drive_turn();
    assert!(done.load(Ordering::SeqCst));
    assert!(!bad.load(Ordering::SeqCst));
    assert!(runtime.panic_reports().is_empty());
}

#[test]
fn await_pending_lets_another_task_run() {
    let runtime = manual(1, 4);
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
    let runtime = manual(1, 4);
    let first = runtime.create_context();
    let second = runtime.create_context();
    assert_ne!(first.id(), second.id());
    assert_eq!(first.reactor_id(), second.reactor_id());
}

#[test]
fn callback_runs_with_its_context_current() {
    let runtime = manual(1, 4);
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
    let runtime = manual(1, 8);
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
    let runtime = manual(1, 4);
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
fn send_handle_enqueues_to_its_context_id() {
    let runtime = manual(1, 8);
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
    let runtime = manual(1, 4);
    let context = runtime.create_context();
    for _ in 0..3 {
        context.spawn(async {}).unwrap();
    }
    drive_until(&runtime, || polls(&runtime.events()).len() == 3);
    let spawned = spawns(&runtime.events());
    let polled = polls(&runtime.events());
    assert_eq!(spawned.len(), 3);
    assert_eq!(
        spawned.iter().map(|(_, task)| *task).collect::<Vec<_>>(),
        polled.iter().map(|(_, task)| *task).collect::<Vec<_>>()
    );
    for ((spawn_turn, _), (poll_turn, _)) in spawned.iter().zip(polled.iter()) {
        assert!(poll_turn > spawn_turn);
    }
}

#[test]
fn wake_is_not_ordered_behind_a_new_submission() {
    let runtime = manual(1, 4);
    let context = runtime.create_context();
    context.spawn(async {}).unwrap();
    runtime.drive_turn();
    context.spawn(async {}).unwrap();
    runtime.drive_turn();
    runtime.drive_turn();
    let spawned = spawns(&runtime.events());
    let polled = polls(&runtime.events());
    let first = spawned[0].1;
    let second = spawned[1].1;
    let critical = spawned[1].0;
    assert!(polled.contains(&(critical, first)));
    assert!(!polled.contains(&(critical, second)));
    assert!(
        polled
            .iter()
            .any(|(turn, task)| *task == second && turn > &critical)
    );
}

#[test]
fn self_wake_does_not_postpone_admission() {
    let runtime = manual(1, 4);
    let context = runtime.create_context();
    context
        .spawn(Spin {
            polls: Arc::new(AtomicUsize::new(0)),
        })
        .unwrap();
    runtime.drive_turn();
    runtime.drive_turn();
    context.spawn(async {}).unwrap();
    runtime.drive_turn();
    let spawned = spawns(&runtime.events());
    let spin = spawned[0].1;
    let submission_turn = spawned[1].0;
    let spin_polls: Vec<_> = polls(&runtime.events())
        .into_iter()
        .filter(|(_, task)| *task == spin)
        .collect();
    assert_eq!(
        spin_polls
            .iter()
            .filter(|(turn, _)| *turn == submission_turn)
            .count(),
        1
    );
    runtime.drive_turn();
    let later = polls(&runtime.events())
        .into_iter()
        .filter(|(turn, task)| *task == spin && *turn > submission_turn)
        .count();
    assert!(later >= 1);
    let events = runtime.events();
    let spawn_at = events
        .iter()
        .position(|event| {
            event.turn == submission_turn && matches!(event.kind, SchedKind::Spawn { .. })
        })
        .unwrap();
    let poll_at = events
        .iter()
        .position(|event| {
            event.turn == submission_turn
                && matches!(event.kind, SchedKind::Poll { task } if task == spin)
        })
        .unwrap();
    assert!(poll_at < spawn_at);
}

#[test]
fn send_handle_cannot_touch_locals() {
    fn assert_locals<T: HasLocals>() {}
    assert_locals::<Context>();
    let runtime = manual(1, 4);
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
    let runtime = manual(1, 4);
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
    let runtime = manual(1, 4);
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
    let runtime = manual(1, 4);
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
fn same_context_request_reply_completes() {
    let runtime = manual(1, 4);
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

struct ReadyAwait {
    phase: u8,
    flag: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl Future for ReadyAwait {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<()> {
        let this = self.get_mut();
        if this.phase == 0 {
            this.phase = 1;
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        let ready = Ready;
        assert!(Pin::new(&mut { ready }).poll(context).is_ready());
        this.flag.store(true, Ordering::SeqCst);
        this.done.store(true, Ordering::SeqCst);
        Poll::Ready(())
    }
}

struct Ready;

impl Future for Ready {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _: &mut TaskContext<'_>) -> Poll<()> {
        Poll::Ready(())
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

struct Spin {
    polls: Arc<AtomicUsize>,
}

impl Future for Spin {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<()> {
        self.get_mut().polls.fetch_add(1, Ordering::SeqCst);
        context.waker().wake_by_ref();
        Poll::Pending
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
