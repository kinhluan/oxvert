# M0 runtime baseline — 2026-12-13, macOS, Apple M1

Method: RFC-0600 M0 runtime series. These values are a record, not a budget
or a CI gate.

## Record

| Field | Value |
|---|---|
| Commit | `56fa2b8b748daa042ca8f4aee7684cdca36d3e0c` |
| Date (UTC) | 2026-12-13T15:50:31Z to 2026-12-13T15:52:16Z (three runs) |
| CPU | Apple M1 |
| CPU count | 8 |
| RAM | 16 GiB |
| OS | macOS 26.3.1 (25D771280a) |
| Linker | cc: Apple clang version 17.0.0 (clang-1700.6.3.2); ld: @(#)PROGRAM:ld PROJECT:ld-1230.1 |
| Cargo command | `cargo build --release --locked -p oxvert --example m0_baseline` |
| Profile | release, workspace default (no lto/codegen-units experiment) |
| Cargo.lock sha256 | `3cef76e8cad584a265dbdad3868e239946965cd5b0594351532f9b374503996c` |
| Cache state | warm (runtime series; build time is not measured here) |
| Workload | m0_baseline all |
| Reactors / features | 1 / default |
| Container limits | none |
| Power source | AC Power |
| Error count | 0 (the harness exits non-zero on any invalid sample) |
| Machine idle | operator statement: no other benchmark was running |

`rustc -vV`:

```text
rustc 1.99.1 (58cf8f9c3 2026-10-13)
binary: rustc
commit-hash: 58cf8f9c35b355199727627d07ae34a4e2846d67
commit-date: 2026-10-13
host: aarch64-apple-darwin
release: 1.99.1
LLVM version: 23.1.1
```

## Runs

The script ran three times in a row on the same commit and machine, on AC power. The battery was at 16% and macOS reported "AC attached; not charging". The record format predates the charging-state field. Each run is a complete RFC-0600 record. The table gives each run's medians; the raw output of every run follows.

| Metric | Run 1 | Run 2 | Run 3 | Baseline status |
|---|---|---|---|---|
| Runtime startup-to-ready median (ns) | 21208 | 53479 | 53750 | unstable: bimodal across runs |
| Dispatch latency median (ns) | 3229 | 7958 | 8271 | unstable: bimodal across runs |
| CPU per dispatch (ns) | 8400 | 18600 | 19020 | unstable: bimodal across runs |
| Process cold start median (ns) | 8193646 | 10191375 | 7981000 | unstable: 8.0–10.2 ms across runs |
| Idle RSS median (KiB) | 1792 | 1792 | 1792 | baseline |
| Idle CPU median (fraction of one core) | 0.000003 | 0.000003 | 0.000005 | baseline |

Load average (1 / 5 / 15 min), before and after each run:

- Run 1: 2.96 / 2.61 / 4.90 → 2.90 / 2.67 / 4.79
- Run 2: 2.90 / 2.67 / 4.79 → 3.19 / 2.88 / 4.75
- Run 3: 3.19 / 2.88 / 4.75 → 3.23 / 2.90 / 4.64

## Interpretation

- Idle RSS and idle CPU were identical or near-identical in all three runs. Idle RSS is the M0 baseline on this machine: about 1.8 MiB resident with one reactor and one context. Idle CPU was effectively zero. **Correction (2027-01-01):** idle CPU is not a baseline, despite the status in the table above, because the harness discarded the CPU-time numerator and wall-time denominator that RFC-0600 requires.
- Startup-to-ready, dispatch latency, and CPU per dispatch split into two levels across runs (about 21 µs vs 53 µs startup, 3 µs vs 8 µs dispatch). The split is between runs. Run 1's startup samples (17.9–33.3 µs) do not overlap those of runs 2 and 3 (44.0–150.0 µs), and the same holds for dispatch minimums (1.7 µs vs 6.0–6.5 µs). Individual samples within a run still have long tails. The slower level matches efficiency-core placement: forcing the harness onto efficiency cores reproduces it (see the experiment below). These figures are recorded but are not a baseline. Under the amended RFC-0600, macOS timing figures are informative only, because macOS cannot pin a process to performance cores. A per-run median of 50 samples does not remove this kind of noise.
- Earlier runs on the same machine (not committed) gave startup medians of 19, 45 and 70 µs, the last one on battery power.
- None of these figures is a budget or a CI gate.

## Follow-up: charging, and an efficiency-core experiment

These runs used commit `9fe189211e0e2f7b325ed11cb0b0f2534c0bff81`. The harness is the same as at `56fa2b8`; only documentation changed between the two commits.

Three more script runs, with the battery charging (21%, "charging"):

| Metric | Run 4 | Run 5 | Run 6 |
|---|---|---|---|
| Runtime startup-to-ready median (ns) | 21125 | 32166 | 24521 |
| Dispatch latency median (ns) | 1770 | 5229 | 5000 |
| CPU per dispatch (ns) | 4760 | 10820 | 10220 |
| Process cold start median (ns) | 10086771 | 7641208 | 10003667 |
| Idle RSS median (KiB) | 1808 | 1808 | 1792 |
| Idle CPU median (fraction of one core) | 0.000002 | 0.000002 | 0.000001 |

Load average (1 / 5 / 15 min) went from 3.16 / 3.72 / 4.41 before run 4 to 1.42 / 2.76 / 3.91 after run 6. None of these runs reached the 53 µs startup level. The ratio of the largest to the smallest run median is still 1.52 for startup and 2.95 for dispatch, above the 1.20 stability limit.

Next, the harness's `startup` and `dispatch` modes ran alone, alternating between the default scheduling and `taskpolicy -c background`. That policy moves a process to efficiency cores.

| Pair | Mode | Startup median (ns) | Dispatch median (ns) | CPU per dispatch (ns) |
|---|---|---|---|---|
| 1 | default | 32375 | 4291 | 12540 |
| 1 | efficiency cores | 52812 | 7375 | 16060 |
| 2 | default | 29834 | 2729 | 8180 |
| 2 | efficiency cores | 42667 | 7395 | 15080 |
| 3 | default | 26937 | 4166 | 11880 |
| 3 | efficiency cores | 49937 | 6000 | 14900 |

With efficiency cores forced, startup was 43–53 µs and dispatch 6.0–7.4 µs. That matches the slower level of runs 2 and 3 above. The default runs stayed between 27 and 32 µs. macOS offers no way to pin a process to performance cores, so this experiment shows the cause but cannot remove it.

## Raw output

### Run 1

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 17875
startup_to_ready_median_ns: 21208
startup_to_ready_max_ns: 33291
dispatch_latency_min_ns: 1708
dispatch_latency_median_ns: 3229
dispatch_latency_max_ns: 44459
cpu_per_dispatch_ns: 8400
cpu_per_dispatch_total_ns: 420000
process_cold_start_min_ns: 5902167
process_cold_start_median_ns: 8193646
process_cold_start_max_ns: 87789083
idle_interval_s: 10
idle_rss_tool: ps -o rss= (KiB)
idle_rss_kib_median: 1792
idle_cpu_fraction_median: 0.000003
```

### Run 2

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 44042
startup_to_ready_median_ns: 53479
startup_to_ready_max_ns: 150000
dispatch_latency_min_ns: 6542
dispatch_latency_median_ns: 7958
dispatch_latency_max_ns: 17333
cpu_per_dispatch_ns: 18600
cpu_per_dispatch_total_ns: 930000
process_cold_start_min_ns: 7215042
process_cold_start_median_ns: 10191375
process_cold_start_max_ns: 13557625
idle_interval_s: 10
idle_rss_tool: ps -o rss= (KiB)
idle_rss_kib_median: 1792
idle_cpu_fraction_median: 0.000003
```

### Run 3

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 47042
startup_to_ready_median_ns: 53750
startup_to_ready_max_ns: 122167
dispatch_latency_min_ns: 5958
dispatch_latency_median_ns: 8271
dispatch_latency_max_ns: 9125
cpu_per_dispatch_ns: 19020
cpu_per_dispatch_total_ns: 951000
process_cold_start_min_ns: 5504375
process_cold_start_median_ns: 7981000
process_cold_start_max_ns: 13165208
idle_interval_s: 10
idle_rss_tool: ps -o rss= (KiB)
idle_rss_kib_median: 1792
idle_cpu_fraction_median: 0.000005
```
