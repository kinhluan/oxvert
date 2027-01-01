//! RFC-0600 M0 runtime series harness.
//!
//! ```text
//! cargo run --release -p oxvert --example m0_baseline -- all
//! cargo run --release -p oxvert --example m0_baseline -- startup|dispatch|idle|cold-start
//! ```
//!
//! This binary measures the five M0 runtime procedures through the public
//! facade and prints `key: value` lines. It does not write a result file and
//! does not collect the machine fields of an RFC-0600 record; the wrapper
//! `scripts/m0-baseline.sh` adds those. Nothing printed here is a threshold.
//!
//! Internal modes `idle-child` and `ready-child` are the fresh processes the
//! parent spawns for idle observation and process cold start.

// getrusage has no safe std wrapper; each unsafe block carries a SAFETY note.
#![allow(unsafe_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use oxvert::{Builder, Runtime, ShutdownOutcome};

// Protocol constants from the RFC-0600 table. Part of the series identity.
const WARMUP: usize = 10;
const SAMPLES: usize = 50;
const IDLE_PROCESSES: usize = 5;
const IDLE_INTERVAL: Duration = Duration::from_secs(10);
const REACTORS: usize = 1;

// Harness watchdogs. Longer than the procedure they guard; not product deadlines.
const DISPATCH_WATCHDOG: Duration = Duration::from_secs(5);
const STOP_WATCHDOG: Duration = Duration::from_secs(5);
const CHILD_WATCHDOG: Duration = Duration::from_secs(30);

type Fallible<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "all".into());
    let result = match mode.as_str() {
        "all" => run_all(),
        "startup" => startup_to_ready(),
        "dispatch" => dispatch(),
        "idle" => idle(),
        "cold-start" => cold_start(),
        "idle-child" => idle_child(),
        "ready-child" => ready_child(),
        other => Err(format!("unknown mode {other}").into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // An invalid sample invalidates the run; it is never a slow success.
            eprintln!("invalid: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_all() -> Fallible<()> {
    println!("reactors: {REACTORS}");
    println!("warmup: {WARMUP}");
    println!("samples: {SAMPLES}");
    println!("dispatch_watchdog_ms: {}", DISPATCH_WATCHDOG.as_millis());
    println!("stop_watchdog_ms: {}", STOP_WATCHDOG.as_millis());
    println!("child_watchdog_ms: {}", CHILD_WATCHDOG.as_millis());
    startup_to_ready()?;
    dispatch()?;
    cold_start()?;
    idle()
}

/// Runtime startup-to-ready: monotonic clock around one successful build call.
fn startup_to_ready() -> Fallible<()> {
    let mut samples = Vec::with_capacity(SAMPLES);
    for index in 0..WARMUP + SAMPLES {
        let started = Instant::now();
        let runtime = Builder::new().reactors(REACTORS).build()?;
        let elapsed = started.elapsed();
        stop(runtime)?;
        if index >= WARMUP {
            samples.push(elapsed);
        }
    }
    print_durations("startup_to_ready", &samples);
    Ok(())
}

/// Dispatch latency and CPU time per dispatch over the same 50 submits.
fn dispatch() -> Fallible<()> {
    let runtime = Builder::new().reactors(REACTORS).build()?;
    let context = runtime.create_context();
    let mut samples = Vec::with_capacity(SAMPLES);
    let mut cpu_start = Duration::ZERO;
    for index in 0..WARMUP + SAMPLES {
        if index == WARMUP {
            cpu_start = process_cpu_time()?;
        }
        let (sender, receiver) = mpsc::channel();
        let submitted = Instant::now();
        // The creating thread is not a reactor, so this takes the cross-thread
        // path. The timestamp is the callback's first action; the send is its
        // last, so a received value means the callback body has finished.
        context.execute(move || {
            let started = Instant::now();
            let _ = sender.send(started);
        })?;
        // Block rather than spin, so the creating thread adds no CPU time.
        let started = receiver.recv_timeout(DISPATCH_WATCHDOG)?;
        if index >= WARMUP {
            samples.push(started.saturating_duration_since(submitted));
        }
    }
    let cpu = process_cpu_time()?.saturating_sub(cpu_start);
    print_durations("dispatch_latency", &samples);
    println!("cpu_per_dispatch_ns: {}", cpu.as_nanos() / SAMPLES as u128);
    println!("cpu_per_dispatch_total_ns: {}", cpu.as_nanos());
    stop(runtime)
}

/// Process cold start: parent clock from before spawn until `ready` is read.
fn cold_start() -> Fallible<()> {
    let exe = std::env::current_exe()?;
    let mut samples = Vec::with_capacity(SAMPLES);
    for index in 0..WARMUP + SAMPLES {
        let started = Instant::now();
        let mut child = Command::new(&exe)
            .arg("ready-child")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().ok_or("child stdout missing")?;
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line)?;
        let elapsed = started.elapsed();
        if line.trim() != "ready" {
            let _ = child.kill();
            return Err(format!("child wrote {line:?} instead of ready").into());
        }
        // Closing stdin tells the child to drop its owner and exit.
        drop(child.stdin.take());
        wait_child(&mut child)?;
        if index >= WARMUP {
            samples.push(elapsed);
        }
    }
    print_durations("process_cold_start", &samples);
    Ok(())
}

fn ready_child() -> Fallible<()> {
    let runtime = Builder::new().reactors(REACTORS).build()?;
    let _context = runtime.create_context();
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "ready")?;
    stdout.flush()?;
    drop(stdout);
    let mut rest = Vec::new();
    std::io::stdin().read_to_end(&mut rest)?;
    stop(runtime)
}

/// Idle RSS and idle CPU: five fresh processes, medians of their readings.
/// RFC-0600 requires a record to keep each sample's CPU-time numerator and
/// wall-time denominator, so both are printed in sample order.
fn idle() -> Fallible<()> {
    let exe = std::env::current_exe()?;
    let mut rss = Vec::with_capacity(IDLE_PROCESSES);
    let mut fractions = Vec::with_capacity(IDLE_PROCESSES);
    let mut samples = Vec::with_capacity(IDLE_PROCESSES);
    for _ in 0..IDLE_PROCESSES {
        let mut child = Command::new(&exe)
            .arg("idle-child")
            .stdout(Stdio::piped())
            .spawn()?;
        let mut output = String::new();
        child
            .stdout
            .take()
            .ok_or("child stdout missing")?
            .read_to_string(&mut output)?;
        wait_child(&mut child)?;
        let field = |key: &str| -> Fallible<f64> {
            output
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .ok_or_else(|| format!("idle child omitted {key}"))?
                .trim()
                .parse::<f64>()
                .map_err(Into::into)
        };
        rss.push(field("rss_kib:")?);
        fractions.push(field("cpu_fraction:")?);
        samples.push((field("cpu_ns:")?, field("wall_ns:")?));
    }
    println!("idle_interval_s: {}", IDLE_INTERVAL.as_secs());
    println!("idle_rss_tool: {}", rss_tool());
    println!("idle_rss_kib_median: {}", median_f64(&mut rss));
    for (index, (cpu_ns, wall_ns)) in samples.iter().enumerate() {
        let sample = index + 1;
        println!("idle_cpu_sample_{sample}_cpu_ns: {cpu_ns}");
        println!("idle_cpu_sample_{sample}_wall_ns: {wall_ns}");
    }
    println!(
        "idle_cpu_fraction_median: {:.6}",
        median_f64(&mut fractions)
    );
    Ok(())
}

fn idle_child() -> Fallible<()> {
    let runtime = Builder::new().reactors(REACTORS).build()?;
    let _context = runtime.create_context();
    let cpu_before = process_cpu_time()?;
    let wall_before = Instant::now();
    std::thread::sleep(IDLE_INTERVAL);
    let wall = wall_before.elapsed();
    let cpu = process_cpu_time()?.saturating_sub(cpu_before);
    let rss_kib = resident_kib()?;
    println!("rss_kib: {rss_kib}");
    println!("cpu_ns: {}", cpu.as_nanos());
    println!("wall_ns: {}", wall.as_nanos());
    println!(
        "cpu_fraction: {:.6}",
        cpu.as_secs_f64() / wall.as_secs_f64()
    );
    stop(runtime)
}

/// Stops outside any timed interval. A reactor still alive invalidates the run.
fn stop(runtime: Runtime) -> Fallible<()> {
    let outcome = runtime.shutdown(STOP_WATCHDOG)?;
    if outcome != ShutdownOutcome::Stopped || runtime.reactors_alive() != 0 {
        return Err(format!("runtime did not stop cleanly: {outcome:?}").into());
    }
    Ok(())
}

fn wait_child(child: &mut std::process::Child) -> Fallible<()> {
    let deadline = Instant::now() + CHILD_WATCHDOG;
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(format!("child exited with {status}").into())
            };
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return Err("child watchdog fired".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// User plus system time from `getrusage(RUSAGE_SELF)`.
fn process_cpu_time() -> Fallible<Duration> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: `getrusage` writes a full `rusage` into the pointer on success.
    let code = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
    if code != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: initialized by the successful call above.
    let usage = unsafe { usage.assume_init() };
    let timeval = |tv: libc::timeval| {
        Duration::from_secs(tv.tv_sec as u64) + Duration::from_micros(tv.tv_usec as u64)
    };
    Ok(timeval(usage.ru_utime) + timeval(usage.ru_stime))
}

/// Resident set size in KiB, read from the operating system, not the allocator.
fn resident_kib() -> Fallible<u64> {
    if cfg!(target_os = "linux") {
        let status = std::fs::read_to_string("/proc/self/status")?;
        let line = status
            .lines()
            .find(|line| line.starts_with("VmRSS:"))
            .ok_or("VmRSS missing")?;
        let value = line
            .split_whitespace()
            .nth(1)
            .ok_or("VmRSS value missing")?;
        Ok(value.parse()?)
    } else {
        let output = Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()?;
        Ok(String::from_utf8(output.stdout)?.trim().parse()?)
    }
}

fn rss_tool() -> &'static str {
    if cfg!(target_os = "linux") {
        "/proc/self/status VmRSS (KiB)"
    } else {
        "ps -o rss= (KiB)"
    }
}

fn print_durations(name: &str, samples: &[Duration]) {
    let mut sorted = samples.to_vec();
    sorted.sort();
    let middle = sorted.len() / 2;
    let median = if sorted.len().is_multiple_of(2) {
        (sorted[middle - 1] + sorted[middle]) / 2
    } else {
        sorted[middle]
    };
    println!("{name}_min_ns: {}", sorted[0].as_nanos());
    println!("{name}_median_ns: {}", median.as_nanos());
    println!("{name}_max_ns: {}", sorted[sorted.len() - 1].as_nanos());
}

fn median_f64(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    }
}
