use std::cell::Cell;
use std::future::poll_fn;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::thread;
use std::time::Duration;

use tokio::runtime::Builder;
use tokio::task::LocalSet;

fn main() {
    let runtime = Builder::new_current_thread().build().expect("runtime");
    let local = LocalSet::new();
    runtime.block_on(local.run_until(async {
        self_wake_then_spawn().await;
        wake_before_spawn_inside_poll().await;
        spawn_then_self_wake().await;
        driver_yields_between_spawns().await;
        three_spawns_in_order().await;
        remote_wake().await;
        yield_gaps().await;
        a_then_b_same_poll().await;
        remote_submission_beside_self_wake().await;
        wrapper_permit_context_panic().await;
    }));
}

thread_local! {
    static CURRENT: Cell<Option<u64>> = const { Cell::new(None) };
}

struct Gate {
    live: Arc<AtomicUsize>,
    capacity: usize,
}

struct Permit {
    live: Arc<AtomicUsize>,
}

impl Gate {
    fn new(capacity: usize) -> Self {
        Self {
            live: Arc::new(AtomicUsize::new(0)),
            capacity,
        }
    }

    fn try_admit(&self) -> Result<Permit, &'static str> {
        loop {
            let held = self.live.load(Ordering::SeqCst);
            if held >= self.capacity {
                return Err("full");
            }
            if self
                .live
                .compare_exchange(held, held + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return Ok(Permit {
                    live: Arc::clone(&self.live),
                });
            }
        }
    }

    fn held(&self) -> usize {
        self.live.load(Ordering::SeqCst)
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::SeqCst);
    }
}

fn spawn_unit(
    id: u64,
    mut permit: Option<Permit>,
    saw_panic: Arc<AtomicBool>,
    mut body: impl FnMut(&mut Context<'_>) -> Poll<()> + 'static,
) {
    tokio::task::spawn_local(poll_fn(move |context| {
        let previous = CURRENT.with(|current| current.replace(Some(id)));
        let polled = panic::catch_unwind(AssertUnwindSafe(|| body(context)));
        CURRENT.with(|current| current.set(previous));
        match polled {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(())) => {
                permit.take();
                Poll::Ready(())
            }
            Err(_) => {
                saw_panic.store(true, Ordering::SeqCst);
                permit.take();
                Poll::Ready(())
            }
        }
    }));
}

async fn self_wake_then_spawn() {
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let polls = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let log_a = Arc::clone(&log);
    let polls_a = Arc::clone(&polls);
    let done_a = Arc::clone(&done);
    tokio::task::spawn_local(poll_fn(move |context| {
        let n = polls_a.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 1 || n % 32 == 0 || done_a.load(Ordering::SeqCst) {
            log_a.lock().unwrap().push(format!("A:{n}"));
        }
        if n == 1 {
            let log_b = Arc::clone(&log_a);
            let polls_b = Arc::clone(&polls_a);
            let done_b = Arc::clone(&done_a);
            tokio::task::spawn_local(poll_fn(move |_| {
                let seen = polls_b.load(Ordering::SeqCst);
                log_b.lock().unwrap().push(format!("B:after-A-polls:{seen}"));
                done_b.store(true, Ordering::SeqCst);
                Poll::Ready(())
            }));
        }
        if done_a.load(Ordering::SeqCst) || n >= 10_000 {
            return Poll::Ready(());
        }
        context.waker().wake_by_ref();
        Poll::Pending
    }));
    wait_flag(&done).await;
    println!("self_wake_then_spawn {}", log.lock().unwrap().join(" "));
}

async fn wake_before_spawn_inside_poll() {
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let polls = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let log_a = Arc::clone(&log);
    let polls_a = Arc::clone(&polls);
    let done_a = Arc::clone(&done);
    tokio::task::spawn_local(poll_fn(move |context| {
        let n = polls_a.fetch_add(1, Ordering::SeqCst) + 1;
        log_a.lock().unwrap().push(format!("A:{n}"));
        if n == 1 {
            context.waker().wake_by_ref();
            let log_b = Arc::clone(&log_a);
            let polls_b = Arc::clone(&polls_a);
            let done_b = Arc::clone(&done_a);
            tokio::task::spawn_local(poll_fn(move |_| {
                let seen = polls_b.load(Ordering::SeqCst);
                log_b.lock().unwrap().push(format!("B:after-A-polls:{seen}"));
                done_b.store(true, Ordering::SeqCst);
                Poll::Ready(())
            }));
        }
        if done_a.load(Ordering::SeqCst) || n >= 20 {
            return Poll::Ready(());
        }
        context.waker().wake_by_ref();
        Poll::Pending
    }));
    wait_flag(&done).await;
    println!(
        "wake_before_spawn_inside_poll {}",
        log.lock().unwrap().join(" ")
    );
}

async fn driver_yields_between_spawns() {
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let a_polls = Arc::new(AtomicUsize::new(0));
    let b_ran = Arc::new(AtomicBool::new(false));
    let log_driver = Arc::clone(&log);
    let a_for_driver = Arc::clone(&a_polls);
    let b_for_driver = Arc::clone(&b_ran);
    let log_a = Arc::clone(&log);
    tokio::task::spawn_local(async move {
        log_driver.lock().unwrap().push("driver:spawn-A".into());
        let polls = Arc::clone(&a_for_driver);
        let done = Arc::clone(&b_for_driver);
        let log_a = Arc::clone(&log_a);
        tokio::task::spawn_local(poll_fn(move |context| {
            let n = polls.fetch_add(1, Ordering::SeqCst) + 1;
            if n == 1 || n % 16 == 0 || done.load(Ordering::SeqCst) {
                log_a.lock().unwrap().push(format!("A:{n}"));
            }
            if done.load(Ordering::SeqCst) || n >= 10_000 {
                return Poll::Ready(());
            }
            context.waker().wake_by_ref();
            Poll::Pending
        }));
        tokio::task::yield_now().await;
        let seen = a_for_driver.load(Ordering::SeqCst);
        log_driver.lock().unwrap().push(format!("driver:after-yield:A:{seen}"));
        let log_b = Arc::clone(&log_driver);
        let seen_b = Arc::clone(&a_for_driver);
        let flag = Arc::clone(&b_for_driver);
        tokio::task::spawn_local(poll_fn(move |_| {
            let seen = seen_b.load(Ordering::SeqCst);
            log_b.lock().unwrap().push(format!("B:after-A-polls:{seen}"));
            flag.store(true, Ordering::SeqCst);
            Poll::Ready(())
        }));
        while !b_for_driver.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        log_driver
            .lock()
            .unwrap()
            .push(format!("driver:done:A:{}", a_for_driver.load(Ordering::SeqCst)));
    });
    while !b_ran.load(Ordering::SeqCst) {
        tokio::task::yield_now().await;
    }
    println!(
        "driver_yields_between_spawns {}",
        log.lock().unwrap().join(" ")
    );
}

async fn spawn_then_self_wake() {
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let b_ran = Arc::new(AtomicBool::new(false));
    let a_polls = Arc::new(AtomicUsize::new(0));
    let log_b = Arc::clone(&log);
    let b_flag = Arc::clone(&b_ran);
    let a_seen = Arc::clone(&a_polls);
    tokio::task::spawn_local(poll_fn(move |_| {
        let seen = a_seen.load(Ordering::SeqCst);
        log_b.lock().unwrap().push(format!("B:after-A-polls:{seen}"));
        b_flag.store(true, Ordering::SeqCst);
        Poll::Ready(())
    }));
    let log_a = Arc::clone(&log);
    let a_count = Arc::clone(&a_polls);
    let b_flag = Arc::clone(&b_ran);
    tokio::task::spawn_local(poll_fn(move |context| {
        let n = a_count.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 1 || n % 32 == 0 || b_flag.load(Ordering::SeqCst) {
            log_a.lock().unwrap().push(format!("A:{n}"));
        }
        if b_flag.load(Ordering::SeqCst) || n >= 10_000 {
            return Poll::Ready(());
        }
        context.waker().wake_by_ref();
        Poll::Pending
    }));
    wait_flag(&b_ran).await;
    println!("spawn_then_self_wake {}", log.lock().unwrap().join(" "));
}

async fn three_spawns_in_order() {
    let log = Arc::new(Mutex::new(Vec::<u8>::new()));
    let left = Arc::new(AtomicUsize::new(3));
    for id in 1..=3 {
        let log = Arc::clone(&log);
        let left = Arc::clone(&left);
        tokio::task::spawn_local(poll_fn(move |_| {
            log.lock().unwrap().push(id);
            left.fetch_sub(1, Ordering::SeqCst);
            Poll::Ready(())
        }));
    }
    while left.load(Ordering::SeqCst) > 0 {
        tokio::task::yield_now().await;
    }
    let order = log.lock().unwrap().clone();
    println!("three_spawns_in_order {order:?}");
}

async fn remote_wake() {
    let polls = Arc::new(AtomicUsize::new(0));
    let polls_task = Arc::clone(&polls);
    let slot: Arc<Mutex<Option<std::task::Waker>>> = Arc::new(Mutex::new(None));
    let slot_task = Arc::clone(&slot);
    tokio::task::spawn_local(poll_fn(move |context| {
        let n = polls_task.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 1 {
            *slot_task.lock().unwrap() = Some(context.waker().clone());
            return Poll::Pending;
        }
        Poll::Ready(())
    }));
    while slot.lock().unwrap().is_none() {
        tokio::task::yield_now().await;
    }
    let waker = slot.lock().unwrap().clone().expect("waker");
    let woke = Arc::new(AtomicBool::new(false));
    let woke_thread = Arc::clone(&woke);
    thread::spawn(move || {
        waker.wake();
        woke_thread.store(true, Ordering::SeqCst);
    });
    let start = std::time::Instant::now();
    while polls.load(Ordering::SeqCst) < 2 {
        if start.elapsed() > Duration::from_secs(2) {
            break;
        }
        tokio::task::yield_now().await;
    }
    println!(
        "remote_wake polls={} thread_returned={}",
        polls.load(Ordering::SeqCst),
        woke.load(Ordering::SeqCst)
    );
}

async fn yield_gaps() {
    let polls = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let polls_task = Arc::clone(&polls);
    let stop_task = Arc::clone(&stop);
    tokio::task::spawn_local(poll_fn(move |context| {
        let count = polls_task.fetch_add(1, Ordering::SeqCst) + 1;
        if stop_task.load(Ordering::SeqCst) || count >= 10_000 {
            return Poll::Ready(());
        }
        context.waker().wake_by_ref();
        Poll::Pending
    }));
    let mut gaps = Vec::new();
    for _ in 0..5 {
        let before = polls.load(Ordering::SeqCst);
        tokio::task::yield_now().await;
        gaps.push(polls.load(Ordering::SeqCst) - before);
    }
    stop.store(true, Ordering::SeqCst);
    tokio::task::yield_now().await;
    println!("yield_gaps {gaps:?}");
}

async fn a_then_b_same_poll() {
    let polls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(AtomicUsize::new(usize::MAX));
    let polls_a = Arc::clone(&polls);
    let seen_a = Arc::clone(&seen);
    let polls_b = Arc::clone(&polls);
    let seen_b = Arc::clone(&seen);
    tokio::task::spawn_local(async move {
        tokio::task::spawn_local(poll_fn(move |context| {
            let count = polls_a.fetch_add(1, Ordering::SeqCst) + 1;
            if seen_a.load(Ordering::SeqCst) != usize::MAX || count >= 10_000 {
                return Poll::Ready(());
            }
            context.waker().wake_by_ref();
            Poll::Pending
        }));
        tokio::task::spawn_local(poll_fn(move |_| {
            seen_b.store(polls_b.load(Ordering::SeqCst), Ordering::SeqCst);
            Poll::Ready(())
        }));
    });
    while seen.load(Ordering::SeqCst) == usize::MAX {
        tokio::task::yield_now().await;
    }
    println!(
        "a_then_b_same_poll B:after-A-polls:{}",
        seen.load(Ordering::SeqCst)
    );
}

async fn remote_submission_beside_self_wake() {
    let mut gaps = Vec::new();
    for _ in 0..8 {
        let polls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(AtomicBool::new(false));
        let ran = Arc::new(AtomicBool::new(false));
        let at_notify = Arc::new(AtomicUsize::new(0));
        let at_drainer = Arc::new(AtomicUsize::new(0));
        let notify = Arc::new(tokio::sync::Notify::new());
        let polls_a = Arc::clone(&polls);
        let started_a = Arc::clone(&started);
        let ran_a = Arc::clone(&ran);
        tokio::task::spawn_local(poll_fn(move |context| {
            let count = polls_a.fetch_add(1, Ordering::SeqCst) + 1;
            if count == 1 {
                started_a.store(true, Ordering::SeqCst);
            }
            if ran_a.load(Ordering::SeqCst) || count >= 20_000 {
                return Poll::Ready(());
            }
            context.waker().wake_by_ref();
            Poll::Pending
        }));
        let notify_task = Arc::clone(&notify);
        let polls_task = Arc::clone(&polls);
        let ran_task = Arc::clone(&ran);
        let at_drainer_task = Arc::clone(&at_drainer);
        tokio::task::spawn_local(async move {
            notify_task.notified().await;
            at_drainer_task.store(polls_task.load(Ordering::SeqCst), Ordering::SeqCst);
            let ran_b = Arc::clone(&ran_task);
            tokio::task::spawn_local(poll_fn(move |_| {
                ran_b.store(true, Ordering::SeqCst);
                Poll::Ready(())
            }));
        });
        while !started.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        let notify_thread = Arc::clone(&notify);
        let polls_thread = Arc::clone(&polls);
        let at_notify_thread = Arc::clone(&at_notify);
        let returned = Arc::new(AtomicBool::new(false));
        let returned_thread = Arc::clone(&returned);
        thread::spawn(move || {
            at_notify_thread.store(polls_thread.load(Ordering::SeqCst), Ordering::SeqCst);
            notify_thread.notify_one();
            returned_thread.store(true, Ordering::SeqCst);
        });
        while !ran.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        let from = at_notify.load(Ordering::SeqCst);
        let to = at_drainer.load(Ordering::SeqCst);
        gaps.push(format!("{from}->{to} d={}", to.saturating_sub(from)));
        assert!(returned.load(Ordering::SeqCst));
    }
    println!("remote_submission_beside_self_wake {}", gaps.join(" "));
}

async fn wrapper_permit_context_panic() {
    let gate = Gate::new(1);
    let pending_done = Arc::new(AtomicBool::new(false));
    let pending_polls = Arc::new(AtomicUsize::new(0));
    let during_pending = Arc::new(AtomicUsize::new(0));
    let saw_panic = Arc::new(AtomicBool::new(false));
    let sibling_done = Arc::new(AtomicBool::new(false));
    let sibling_saw = Arc::new(AtomicUsize::new(0));

    let permit = gate.try_admit().expect("first permit");
    let done = Arc::clone(&pending_done);
    let polls = Arc::clone(&pending_polls);
    let during = Arc::clone(&during_pending);
    spawn_unit(1, Some(permit), Arc::new(AtomicBool::new(false)), move |context| {
        let count = polls.fetch_add(1, Ordering::SeqCst) + 1;
        during.store(
            CURRENT.with(|current| current.get().unwrap_or(0)) as usize,
            Ordering::SeqCst,
        );
        if count == 1 {
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        done.store(true, Ordering::SeqCst);
        Poll::Ready(())
    });
    let rejected_while_pending = gate.try_admit().err().unwrap_or("accepted");
    let held_while_pending = gate.held();
    while !pending_done.load(Ordering::SeqCst) {
        tokio::task::yield_now().await;
    }
    let held_after_ready = gate.held();
    let restored_after_ready = CURRENT.with(|current| current.get().is_none());

    let permit = gate.try_admit().expect("permit after ready");
    let panicked = Arc::clone(&saw_panic);
    spawn_unit(7, Some(permit), panicked, move |_| {
        assert_eq!(CURRENT.with(|current| current.get()), Some(7));
        panic!("boom");
    });
    let rejected_while_live = gate.try_admit().err().unwrap_or("accepted");
    while !saw_panic.load(Ordering::SeqCst) {
        tokio::task::yield_now().await;
    }
    let held_after_panic = gate.held();
    let restored_after_panic = CURRENT.with(|current| current.get().is_none());
    let permit = gate.try_admit().expect("permit after panic");
    let sibling = Arc::clone(&sibling_done);
    let sibling_context = Arc::clone(&sibling_saw);
    spawn_unit(8, Some(permit), Arc::new(AtomicBool::new(false)), move |_| {
        sibling_context.store(
            CURRENT.with(|current| current.get().unwrap_or(0)) as usize,
            Ordering::SeqCst,
        );
        sibling.store(true, Ordering::SeqCst);
        Poll::Ready(())
    });
    while !sibling_done.load(Ordering::SeqCst) {
        tokio::task::yield_now().await;
    }
    println!(
        "wrapper during_pending={} rejected_while_pending={} held_while_pending={} held_after_ready={} restored_after_ready={} rejected_while_live={} held_after_panic={} restored_after_panic={} sibling_context={} held_after_sibling={}",
        during_pending.load(Ordering::SeqCst),
        rejected_while_pending,
        held_while_pending,
        held_after_ready,
        restored_after_ready,
        rejected_while_live,
        held_after_panic,
        restored_after_panic,
        sibling_saw.load(Ordering::SeqCst),
        gate.held()
    );
}

async fn wait_flag(flag: &AtomicBool) {
    let start = std::time::Instant::now();
    while !flag.load(Ordering::SeqCst) {
        if start.elapsed() > Duration::from_secs(2) {
            println!("timeout");
            return;
        }
        tokio::task::yield_now().await;
    }
}
