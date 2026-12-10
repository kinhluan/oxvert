//! Seeded concurrency checks through the public facade. Every case has an external watchdog.
use std::future::Future;
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::task::{Context as TaskContext, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use oxvert::{
    Builder, Context, RuntimeError, ShutdownOutcome, current_context_id, current_reactor_id,
};

const PRODUCERS: usize = 8;
const CONTEXTS: usize = 32;

fn number(name: &str, default: usize) -> usize {
    std::env::var(name).map_or(default, |value| value.parse().expect(name))
}

struct ChildGuard(std::process::Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        // Also reap on a parent-side assertion or I/O error.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn supervise(mut command: Command, timeout: Duration) -> Result<(), String> {
    let mut child = ChildGuard(command.spawn().map_err(|error| error.to_string())?);
    let started = Instant::now();
    loop {
        if let Some(status) = child.0.try_wait().map_err(|error| error.to_string())? {
            return if status.success() {
                Ok(())
            } else {
                Err(format!("child exited {status}"))
            };
        }
        if started.elapsed() >= timeout {
            return Err(format!("watchdog expired after {timeout:?}"));
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn stress_core() {
    let rounds = number("OXVERT_STRESS_ROUNDS", 2);
    let first_seed = number("OXVERT_STRESS_SEED", 1701) as u64;
    let timeout = Duration::from_secs(number("OXVERT_STRESS_TIMEOUT_SECS", 10) as u64);
    assert!(rounds > 0 && !timeout.is_zero());
    for round in 0..rounds {
        let seed = first_seed.wrapping_add(round as u64);
        for (reactors, capacity) in [(1, 1), (2, 8), (4, 64)] {
            for scenario in ["dispatch", "close", "shutdown"] {
                let label = format!(
                    "seed={seed} reactors={reactors} capacity={capacity} scenario={scenario}"
                );
                eprintln!("STRESS start {label}");
                let mut command = Command::new(std::env::current_exe().unwrap());
                command
                    .args(["--ignored", "--exact", "stress_child", "--nocapture"])
                    .env("OXVERT_STRESS_CHILD", "case")
                    .env("OXVERT_STRESS_CASE", scenario)
                    .env("OXVERT_STRESS_CASE_SEED", seed.to_string())
                    .env("OXVERT_STRESS_REACTORS", reactors.to_string())
                    .env("OXVERT_STRESS_CAPACITY", capacity.to_string())
                    .stdout(Stdio::inherit())
                    .stderr(Stdio::inherit());
                supervise(command, timeout).unwrap_or_else(|error| panic!("{label}: {error}"));
            }
        }
    }
}

#[test]
fn watchdog_kills_a_stuck_child() {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--ignored", "--exact", "stress_child", "--nocapture"])
        .env("OXVERT_STRESS_CHILD", "hang");
    let result = supervise(command, Duration::from_millis(200));
    assert!(result.unwrap_err().contains("watchdog expired"));
}

#[test]
#[ignore = "invoked only by the process supervisor"]
fn stress_child() {
    match std::env::var("OXVERT_STRESS_CHILD").as_deref() {
        Ok("hang") => {
            let runtime = Builder::new().build().unwrap();
            let (tx, rx) = mpsc::channel();
            runtime
                .create_context()
                .run_on_context(move || {
                    tx.send(()).unwrap();
                    loop {
                        thread::park();
                    }
                })
                .unwrap();
            rx.recv().unwrap();
            // This owner Drop cannot join its blocked reactor. Only the parent
            // watchdog can stop this intentionally stuck test process.
            drop(runtime);
        }
        Ok("case") => run_case(),
        _ => panic!("stress_child must be invoked by the supervisor"),
    }
}

#[derive(Default)]
struct Record {
    accepted: AtomicBool,
    polls: AtomicUsize,
    terminal: AtomicU8, // 0 outstanding, 1 completed, 2 cancelled/panicked
    expected_panics: AtomicUsize,
}

struct WakeRequest {
    ready: Arc<AtomicBool>,
    waker: Waker,
}

struct Work {
    record: Arc<Record>,
    ready: Arc<AtomicBool>,
    wakes: mpsc::Sender<WakeRequest>,
    context: u64,
    reactor: usize,
    identity_errors: Arc<AtomicUsize>,
    id: usize,
    inject_panics: bool,
    hold: bool,
}

impl Work {
    fn callback(self) {
        if current_context_id() != Some(self.context)
            || current_reactor_id() != Some(self.reactor)
            || self.record.polls.fetch_add(1, Ordering::SeqCst) != 0
        {
            self.identity_errors.fetch_add(1, Ordering::SeqCst);
        }
        if self.inject_panics && self.id.is_multiple_of(31) {
            self.record.expected_panics.fetch_add(1, Ordering::SeqCst);
            panic!("stress-poll-{}", self.id);
        }
        assert_eq!(self.record.terminal.swap(1, Ordering::SeqCst), 0);
    }
}

impl Future for Work {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<()> {
        let this = self.get_mut();
        if current_context_id() != Some(this.context) || current_reactor_id() != Some(this.reactor)
        {
            this.identity_errors.fetch_add(1, Ordering::SeqCst);
        }
        let poll = this.record.polls.fetch_add(1, Ordering::SeqCst);
        if poll == 0 {
            this.wakes
                .send(WakeRequest {
                    ready: Arc::clone(&this.ready),
                    waker: cx.waker().clone(),
                })
                .unwrap();
            return Poll::Pending;
        }
        if this.hold || !this.ready.load(Ordering::Acquire) {
            return Poll::Pending;
        }
        if this.inject_panics && this.id.is_multiple_of(31) {
            this.record.expected_panics.fetch_add(1, Ordering::SeqCst);
            panic!("stress-poll-{}", this.id);
        }
        assert_eq!(
            this.record.terminal.swap(1, Ordering::SeqCst),
            0,
            "task completed twice"
        );
        Poll::Ready(())
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = self
            .record
            .terminal
            .compare_exchange(0, 2, Ordering::SeqCst, Ordering::SeqCst);
        if self.inject_panics
            && !thread::panicking()
            && self.id.is_multiple_of(97)
            && self.record.polls.load(Ordering::SeqCst) > 0
        {
            self.record.expected_panics.fetch_add(1, Ordering::SeqCst);
            panic!("stress-drop-{}", self.id);
        }
    }
}

struct LocalProbe {
    context: u64,
    reactor: usize,
    drops: Arc<AtomicUsize>,
    errors: Arc<AtomicUsize>,
}
impl Drop for LocalProbe {
    fn drop(&mut self) {
        if current_context_id() != Some(self.context) || current_reactor_id() != Some(self.reactor)
        {
            self.errors.fetch_add(1, Ordering::SeqCst);
        }
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

fn run_case() {
    let reactors = number("OXVERT_STRESS_REACTORS", 1);
    let capacity = number("OXVERT_STRESS_CAPACITY", 1);
    let iterations = number("OXVERT_STRESS_ITERATIONS", 512);
    assert!(iterations >= 2);
    let seed = number("OXVERT_STRESS_CASE_SEED", 1701) as u64;
    let scenario = std::env::var("OXVERT_STRESS_CASE").unwrap();
    let runtime = Builder::new()
        .reactors(reactors)
        .capacity(capacity)
        .panic_report_capacity(32)
        .build()
        .unwrap();
    let identity_errors = Arc::new(AtomicUsize::new(0));
    let local_drops = Arc::new(AtomicUsize::new(0));
    let mut contexts = Vec::new();
    // Context-local setup needs one bootstrap unit plus one queued local unit.
    // Capacity-one cases exercise admission/wake only; other cases also verify locals.
    for _ in 0..CONTEXTS {
        let seed_context = runtime.create_context();
        if capacity == 1 {
            contexts.push(seed_context);
            continue;
        }
        let (tx, rx) = mpsc::channel();
        let drops = Arc::clone(&local_drops);
        let errors = Arc::clone(&identity_errors);
        seed_context
            .run_on_context(move || {
                let context = Context::create_on_reactor().unwrap();
                let body = context.clone();
                context
                    .run_on_context(move || {
                        body.with_locals(|map| {
                            map.insert(LocalProbe {
                                context: body.id(),
                                reactor: body.reactor_id(),
                                drops,
                                errors,
                            })
                        })
                        .unwrap();
                        tx.send(body.send()).unwrap();
                    })
                    .unwrap();
            })
            .unwrap();
        contexts.push(rx.recv_timeout(Duration::from_secs(2)).unwrap());
    }
    let contexts = Arc::new(contexts);
    let records: Arc<Vec<_>> = Arc::new(
        (0..PRODUCERS * iterations)
            .map(|_| Arc::new(Record::default()))
            .collect(),
    );
    let (wake_tx, wake_rx) = mpsc::channel::<WakeRequest>();
    let wake_thread = thread::spawn(move || {
        while let Ok(request) = wake_rx.recv() {
            request.ready.store(true, Ordering::Release);
            request.waker.wake_by_ref();
            request.waker.wake(); // redundant and late wakes must remain safe
        }
    });
    let barrier = Arc::new(Barrier::new(PRODUCERS + 1));
    let mut producers = Vec::new();
    // Expected task panics are counted and checked below rather than printed thousands of times.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or("");
        if !message.starts_with("stress-poll-") && !message.starts_with("stress-drop-") {
            default_hook(info);
        }
    }));
    if scenario == "shutdown" {
        let context = &contexts[0];
        context
            .spawn(Work {
                record: Arc::clone(&records[0]),
                ready: Arc::new(AtomicBool::new(false)),
                wakes: wake_tx.clone(),
                context: context.id(),
                reactor: context.reactor_id(),
                identity_errors: Arc::clone(&identity_errors),
                id: 0,
                inject_panics: true,
                hold: true,
            })
            .unwrap();
        records[0].accepted.store(true, Ordering::SeqCst);
        let started = Instant::now();
        while records[0].polls.load(Ordering::SeqCst) == 0 {
            assert!(started.elapsed() < Duration::from_secs(2));
            thread::yield_now();
        }
    }
    for producer in 0..PRODUCERS {
        let contexts = Arc::clone(&contexts);
        let records = Arc::clone(&records);
        let barrier = Arc::clone(&barrier);
        let wakes = wake_tx.clone();
        let errors = Arc::clone(&identity_errors);
        let inject_panics = scenario == "shutdown";
        producers.push(thread::spawn(move || {
            let mut random = seed.wrapping_add(producer as u64 + 1);
            barrier.wait();
            for index in 0..iterations {
                if index == iterations / 2 {
                    barrier.wait();
                }
                random ^= random << 13;
                random ^= random >> 7;
                random ^= random << 17;
                let context = &contexts[random as usize % contexts.len()];
                let id = producer * iterations + index;
                if inject_panics && id == 0 {
                    continue;
                }
                let record = Arc::clone(&records[id]);
                let work = Work {
                    record: Arc::clone(&record),
                    ready: Arc::new(AtomicBool::new(false)),
                    wakes: wakes.clone(),
                    context: context.id(),
                    reactor: context.reactor_id(),
                    identity_errors: Arc::clone(&errors),
                    id,
                    inject_panics,
                    hold: false,
                };
                let submitted = if random & 3 == 0 {
                    context.run_on_context(move || work.callback())
                } else {
                    context.spawn(work)
                };
                match submitted {
                    Ok(()) => {
                        record.accepted.store(true, Ordering::SeqCst);
                    }
                    Err(
                        RuntimeError::AdmissionFull | RuntimeError::Closed | RuntimeError::Rejected,
                    ) => {}
                    Err(error) => panic!("unexpected submit error: {error}"),
                }
                if random & 7 == 0 {
                    thread::yield_now();
                }
            }
        }));
    }
    barrier.wait();
    barrier.wait(); // producers are about to submit their second half concurrently with control work
    let outcome = if scenario == "shutdown" {
        Some(runtime.shutdown(Duration::from_millis(25)).unwrap())
    } else {
        if scenario == "close" {
            for context in contexts.iter().step_by(2) {
                context.close().unwrap();
            }
        }
        None
    };
    for producer in producers {
        producer.join().unwrap();
    }
    eprintln!(
        "STRESS producers done seed={seed} scenario={scenario} accepted={} terminal={} permits={}",
        records
            .iter()
            .filter(|r| r.accepted.load(Ordering::SeqCst))
            .count(),
        records
            .iter()
            .filter(|r| r.accepted.load(Ordering::SeqCst) && r.terminal.load(Ordering::SeqCst) != 0)
            .count(),
        runtime.permits_in_use()
    );
    if scenario != "shutdown" {
        // Drain normally to distinguish lost wakeups from deliberate shutdown cancellation.
        let start = Instant::now();
        while runtime.permits_in_use() != 0 {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "accepted work failed to progress"
            );
            thread::yield_now();
        }
        for context in contexts.iter() {
            context.close().unwrap();
        }
        assert_eq!(
            runtime.shutdown(Duration::from_secs(2)).unwrap(),
            ShutdownOutcome::Stopped
        );
    } else {
        assert_eq!(outcome, Some(ShutdownOutcome::TimedOut));
    }
    assert_eq!(runtime.join().unwrap(), ShutdownOutcome::Stopped);
    drop(wake_tx);
    wake_thread.join().unwrap();
    let mut accepted = 0;
    let mut completed = 0;
    let mut cancelled = 0;
    let mut expected_panics = 0;
    for record in records.iter() {
        if record.accepted.load(Ordering::SeqCst) {
            accepted += 1;
            match record.terminal.load(Ordering::SeqCst) {
                1 => completed += 1,
                2 => cancelled += 1,
                _ => panic!("accepted work was neither completed nor cancelled"),
            }
            expected_panics += record.expected_panics.load(Ordering::SeqCst);
        } else {
            assert_eq!(
                record.polls.load(Ordering::SeqCst),
                0,
                "rejected task was polled"
            );
        }
    }
    assert!(accepted > 0, "vacuous workload");
    assert_eq!(accepted, completed + cancelled);
    if scenario != "shutdown" {
        assert_eq!(cancelled, 0);
    }
    assert_eq!(identity_errors.load(Ordering::SeqCst), 0);
    assert_eq!(runtime.permits_in_use(), 0);
    assert_eq!(runtime.reactors_alive(), 0);
    assert_eq!(
        local_drops.load(Ordering::SeqCst),
        if capacity == 1 { 0 } else { CONTEXTS }
    );
    assert_eq!(
        runtime.panic_reports().len() as u64 + runtime.dropped_panic_reports(),
        expected_panics as u64
    );
    assert_eq!(contexts[0].spawn(async {}), Err(RuntimeError::Rejected));
    eprintln!(
        "STRESS pass seed={seed} scenario={scenario} reactors={reactors} capacity={capacity} accepted={accepted} rejected={} completed={completed} cancelled={cancelled} panics={expected_panics}",
        records.len() - accepted
    );
}
