# M0 runtime records — 2026-12-18, GitHub-hosted Linux VMs

Method: RFC-0600 M0 runtime series, produced by the manual [`baseline` workflow](../../../.github/workflows/baseline.yml) at commit `fc282962a85c4047c47c63da4d07bdd0b4a315d8`, with `cpu=1` and `runs=3`. These values are records, not budgets or CI gates.

Each job ran on a GitHub-hosted `ubuntu-latest` runner: a cloud VM with 4 vCPUs and 15 GiB RAM, harness pinned with `taskset -c 1`. The jobs did not share a virtualization type: `systemd-detect-virt` reports `amazon` for job 50299219346 (AWS kernel) and `microsoft` for jobs 50306377942 and 50306399040 (Azure kernel). The CPU frequency governor is not exposed and `cgroup cpu.max` is absent, so under RFC-0600 every timing metric is informative at best. Idle RSS may be a baseline; it forms a Linux VM series, separate from macOS.

**Correction (2027-01-01):** idle CPU in this file is not a baseline. RFC-0600 requires the CPU-time numerator and wall-time denominator, but the harness at this commit discarded both and printed only the median fraction, so they cannot be recovered. The `baseline` status on the idle CPU rows in the embedded records below is the script's original output, left unchanged.

## Across jobs

Each cell is that job's median of 3 run medians, with the job's own max/min run-median ratio in brackets.

| Metric | Job 50299219346 (Intel Xeon 6975P-C) | Job 50306377942 (AMD EPYC 9V45) | Job 50306399040 (AMD EPYC 7763) | Max/min across jobs |
|---|---|---|---|---|
| Startup-to-ready (ns) | 14167 (1.03, informative) | 22424 (1.25, unstable) | 46671 (1.04, informative) | 3.29 |
| Dispatch latency (ns) | 1472 (1.03, informative) | 2604 (1.03, informative) | 3431 (1.04, informative) | 2.33 |
| CPU per dispatch (ns) | 2600 (1.11, informative) | 5620 (1.10, informative) | 7260 (1.10, informative) | 2.79 |
| Process cold start (ns) | 499563 (1.02, informative) | 571474 (1.04, informative) | 797772 (1.20, informative) | 1.60 |
| Idle RSS (KiB) | 2696 (baseline) | 2692 (baseline) | 2716 (baseline) | 1.01 |
| Idle CPU (fraction of one core) | 0.000003 (incomplete) | 0.000003 (incomplete) | 0.000005 (incomplete) | n/a (fraction near zero) |

## Findings

- Within one job, timing is mostly steady: 10 of 12 timing ratios are at most 1.11. Job 50306399040's process cold start sits at the 1.20 limit. Job 50306377942's startup-to-ready ratio of 1.25 is above it and is marked unstable.
- Across jobs, timing is not reproducible. Each job received a different CPU model, and the job medians differ by 1.6× (process cold start) to 3.3× (startup-to-ready). A hosted runner cannot select the CPU model, so a later job cannot repeat an earlier series.
- Idle RSS (2692–2716 KiB, 1.01× across jobs) and idle CPU (0.000003–0.000005 of one core) do not depend on the CPU model in these records.

## Records

### Job 50299219346

Run: https://github.com/kinhluan/oxvert/actions/runs/50299219346

Method: RFC-0600 M0 runtime series. These values are a record, not a budget
or a CI gate.

#### Record

| Field | Value |
|---|---|
| Commit | `fc282962a85c4047c47c63da4d07bdd0b4a315d8` |
| Date (UTC) | 2026-12-18T12:55:56Z |
| CPU | Intel(R) Xeon(R) 6975P-C |
| CPU count | 4 |
| RAM | 15 GiB |
| OS | Ubuntu 26.04.1 LTS kernel 7.0.0-1021-aws, virtualization amazon |
| Linker | cc: cc (Ubuntu 15.2.0-16ubuntu1) 15.2.0 |
| Cargo command | `cargo build --release --locked -p oxvert --example m0_baseline` |
| Profile | release, workspace default (no lto/codegen-units experiment) |
| Cargo.lock sha256 | `b6f21ce9de325d7f7feb6d0ea4300816610133728dcb994efd082e6c24e9cdb7` |
| Cache state | warm (runtime series; build time is not measured here) |
| Workload | m0_baseline all |
| Reactors / features | 1 / default |
| Container limits | none |
| CPU pinning | taskset -c 1, governor unknown (no fixed frequency governor; timing is informative only) |
| Runs | 3 |
| Stability limit | largest run median / smallest run median <= 1.20 |
| Error count | 0 (the harness exits non-zero on any invalid sample) |
| Machine idle | operator statement: no other benchmark was running |

`rustc -vV`:

```text
rustc 1.99.1 (58cf8f9c3 2026-10-13)
binary: rustc
commit-hash: 58cf8f9c35b355199727627d07ae34a4e2846d67
commit-date: 2026-10-13
host: x86_64-unknown-linux-gnu
release: 1.99.1
LLVM version: 23.1.1
```

#### Summary across runs

Durations are nanoseconds from `std::time::Instant`. RSS is KiB.

| Metric | Run 1 | Run 2 | Run 3 | Median of runs | Max/min | Status |
|---|---|---|---|---|---|---|
| Runtime startup-to-ready median (ns) | 13876 | 14167 | 14269 | 14167 | 1.03 | informative |
| Dispatch latency median (ns) | 1472 | 1452 | 1501 | 1472 | 1.03 | informative |
| CPU per dispatch (ns) | 2540 | 2600 | 2820 | 2600 | 1.11 | informative |
| Process cold start median (ns) | 499563 | 492105 | 501788 | 499563 | 1.02 | informative |
| Idle RSS median (KiB) | 2692 | 2716 | 2696 | 2696 | n/a | baseline |
| Idle CPU median (fraction of one core) | 0.000003 | 0.000003 | 0.000003 | 0.000003 | n/a | baseline |

#### Runs

##### Run 1

- Power: not recorded on Linux
- Load average (1 / 5 / 15 min): 0.68 / 0.35 / 0.14 before, 0.41 / 0.33 / 0.14 after

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 10687
startup_to_ready_median_ns: 13876
startup_to_ready_max_ns: 34873
dispatch_latency_min_ns: 1178
dispatch_latency_median_ns: 1472
dispatch_latency_max_ns: 1743
cpu_per_dispatch_ns: 2540
cpu_per_dispatch_total_ns: 127000
process_cold_start_min_ns: 476515
process_cold_start_median_ns: 499563
process_cold_start_max_ns: 529052
idle_interval_s: 10
idle_rss_tool: /proc/self/status VmRSS (KiB)
idle_rss_kib_median: 2692
idle_cpu_fraction_median: 0.000003
```

##### Run 2

- Power: not recorded on Linux
- Load average (1 / 5 / 15 min): 0.41 / 0.33 / 0.14 before, 0.17 / 0.28 / 0.13 after

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 11662
startup_to_ready_median_ns: 14167
startup_to_ready_max_ns: 32979
dispatch_latency_min_ns: 1154
dispatch_latency_median_ns: 1452
dispatch_latency_max_ns: 1606
cpu_per_dispatch_ns: 2600
cpu_per_dispatch_total_ns: 130000
process_cold_start_min_ns: 471878
process_cold_start_median_ns: 492105
process_cold_start_max_ns: 580334
idle_interval_s: 10
idle_rss_tool: /proc/self/status VmRSS (KiB)
idle_rss_kib_median: 2716
idle_cpu_fraction_median: 0.000003
```

##### Run 3

- Power: not recorded on Linux
- Load average (1 / 5 / 15 min): 0.17 / 0.28 / 0.13 before, 0.07 / 0.23 / 0.12 after

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 13398
startup_to_ready_median_ns: 14269
startup_to_ready_max_ns: 71869
dispatch_latency_min_ns: 1188
dispatch_latency_median_ns: 1501
dispatch_latency_max_ns: 1691
cpu_per_dispatch_ns: 2820
cpu_per_dispatch_total_ns: 141000
process_cold_start_min_ns: 477466
process_cold_start_median_ns: 501788
process_cold_start_max_ns: 738113
idle_interval_s: 10
idle_rss_tool: /proc/self/status VmRSS (KiB)
idle_rss_kib_median: 2696
idle_cpu_fraction_median: 0.000003
```

### Job 50306377942

Run: https://github.com/kinhluan/oxvert/actions/runs/50306377942

Method: RFC-0600 M0 runtime series. These values are a record, not a budget
or a CI gate.

#### Record

| Field | Value |
|---|---|
| Commit | `fc282962a85c4047c47c63da4d07bdd0b4a315d8` |
| Date (UTC) | 2026-12-18T13:38:48Z |
| CPU | AMD EPYC 9V45 96-Core Processor |
| CPU count | 4 |
| RAM | 15 GiB |
| OS | Ubuntu 26.04.1 LTS kernel 7.0.0-1024-azure, virtualization microsoft |
| Linker | cc: cc (Ubuntu 15.2.0-16ubuntu1) 15.2.0 |
| Cargo command | `cargo build --release --locked -p oxvert --example m0_baseline` |
| Profile | release, workspace default (no lto/codegen-units experiment) |
| Cargo.lock sha256 | `b6f21ce9de325d7f7feb6d0ea4300816610133728dcb994efd082e6c24e9cdb7` |
| Cache state | warm (runtime series; build time is not measured here) |
| Workload | m0_baseline all |
| Reactors / features | 1 / default |
| Container limits | none |
| CPU pinning | taskset -c 1, governor unknown (no fixed frequency governor; timing is informative only) |
| Runs | 3 |
| Stability limit | largest run median / smallest run median <= 1.20 |
| Error count | 0 (the harness exits non-zero on any invalid sample) |
| Machine idle | operator statement: no other benchmark was running |

`rustc -vV`:

```text
rustc 1.99.1 (58cf8f9c3 2026-10-13)
binary: rustc
commit-hash: 58cf8f9c35b355199727627d07ae34a4e2846d67
commit-date: 2026-10-13
host: x86_64-unknown-linux-gnu
release: 1.99.1
LLVM version: 23.1.1
```

#### Summary across runs

Durations are nanoseconds from `std::time::Instant`. RSS is KiB.

| Metric | Run 1 | Run 2 | Run 3 | Median of runs | Max/min | Status |
|---|---|---|---|---|---|---|
| Runtime startup-to-ready median (ns) | 27872 | 22424 | 22299 | 22424 | 1.25 | unstable |
| Dispatch latency median (ns) | 2634 | 2554 | 2604 | 2604 | 1.03 | informative |
| CPU per dispatch (ns) | 5640 | 5120 | 5620 | 5620 | 1.10 | informative |
| Process cold start median (ns) | 592908 | 571474 | 570423 | 571474 | 1.04 | informative |
| Idle RSS median (KiB) | 2692 | 2716 | 2692 | 2692 | n/a | baseline |
| Idle CPU median (fraction of one core) | 0.000002 | 0.000003 | 0.000003 | 0.000003 | n/a | baseline |

#### Runs

##### Run 1

- Power: not recorded on Linux
- Load average (1 / 5 / 15 min): 1.27 / 0.29 / 0.09 before, 0.77 / 0.31 / 0.11 after

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 22063
startup_to_ready_median_ns: 27872
startup_to_ready_max_ns: 46069
dispatch_latency_min_ns: 2614
dispatch_latency_median_ns: 2634
dispatch_latency_max_ns: 3375
cpu_per_dispatch_ns: 5640
cpu_per_dispatch_total_ns: 282000
process_cold_start_min_ns: 571155
process_cold_start_median_ns: 592908
process_cold_start_max_ns: 690085
idle_interval_s: 10
idle_rss_tool: /proc/self/status VmRSS (KiB)
idle_rss_kib_median: 2692
idle_cpu_fraction_median: 0.000002
```

##### Run 2

- Power: not recorded on Linux
- Load average (1 / 5 / 15 min): 0.77 / 0.31 / 0.11 before, 0.33 / 0.26 / 0.10 after

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 21543
startup_to_ready_median_ns: 22424
startup_to_ready_max_ns: 30516
dispatch_latency_min_ns: 2533
dispatch_latency_median_ns: 2554
dispatch_latency_max_ns: 2985
cpu_per_dispatch_ns: 5120
cpu_per_dispatch_total_ns: 256000
process_cold_start_min_ns: 552365
process_cold_start_median_ns: 571474
process_cold_start_max_ns: 595841
idle_interval_s: 10
idle_rss_tool: /proc/self/status VmRSS (KiB)
idle_rss_kib_median: 2716
idle_cpu_fraction_median: 0.000003
```

##### Run 3

- Power: not recorded on Linux
- Load average (1 / 5 / 15 min): 0.33 / 0.26 / 0.10 before, 0.29 / 0.26 / 0.11 after

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 21573
startup_to_ready_median_ns: 22299
startup_to_ready_max_ns: 31949
dispatch_latency_min_ns: 2563
dispatch_latency_median_ns: 2604
dispatch_latency_max_ns: 3004
cpu_per_dispatch_ns: 5620
cpu_per_dispatch_total_ns: 281000
process_cold_start_min_ns: 552035
process_cold_start_median_ns: 570423
process_cold_start_max_ns: 605696
idle_interval_s: 10
idle_rss_tool: /proc/self/status VmRSS (KiB)
idle_rss_kib_median: 2692
idle_cpu_fraction_median: 0.000003
```

### Job 50306399040

Run: https://github.com/kinhluan/oxvert/actions/runs/50306399040

Method: RFC-0600 M0 runtime series. These values are a record, not a budget
or a CI gate.

#### Record

| Field | Value |
|---|---|
| Commit | `fc282962a85c4047c47c63da4d07bdd0b4a315d8` |
| Date (UTC) | 2026-12-18T13:41:47Z |
| CPU | AMD EPYC 7763 64-Core Processor |
| CPU count | 4 |
| RAM | 15 GiB |
| OS | Ubuntu 26.04.1 LTS kernel 7.0.0-1024-azure, virtualization microsoft |
| Linker | cc: cc (Ubuntu 15.2.0-16ubuntu1) 15.2.0 |
| Cargo command | `cargo build --release --locked -p oxvert --example m0_baseline` |
| Profile | release, workspace default (no lto/codegen-units experiment) |
| Cargo.lock sha256 | `b6f21ce9de325d7f7feb6d0ea4300816610133728dcb994efd082e6c24e9cdb7` |
| Cache state | warm (runtime series; build time is not measured here) |
| Workload | m0_baseline all |
| Reactors / features | 1 / default |
| Container limits | none |
| CPU pinning | taskset -c 1, governor unknown (no fixed frequency governor; timing is informative only) |
| Runs | 3 |
| Stability limit | largest run median / smallest run median <= 1.20 |
| Error count | 0 (the harness exits non-zero on any invalid sample) |
| Machine idle | operator statement: no other benchmark was running |

`rustc -vV`:

```text
rustc 1.99.1 (58cf8f9c3 2026-10-13)
binary: rustc
commit-hash: 58cf8f9c35b355199727627d07ae34a4e2846d67
commit-date: 2026-10-13
host: x86_64-unknown-linux-gnu
release: 1.99.1
LLVM version: 23.1.1
```

#### Summary across runs

Durations are nanoseconds from `std::time::Instant`. RSS is KiB.

| Metric | Run 1 | Run 2 | Run 3 | Median of runs | Max/min | Status |
|---|---|---|---|---|---|---|
| Runtime startup-to-ready median (ns) | 45715 | 46671 | 47418 | 46671 | 1.04 | informative |
| Dispatch latency median (ns) | 3431 | 3527 | 3376 | 3431 | 1.04 | informative |
| CPU per dispatch (ns) | 7060 | 7800 | 7260 | 7260 | 1.10 | informative |
| Process cold start median (ns) | 787779 | 797772 | 944671 | 797772 | 1.20 | informative |
| Idle RSS median (KiB) | 2692 | 2716 | 2724 | 2716 | n/a | baseline |
| Idle CPU median (fraction of one core) | 0.000004 | 0.000005 | 0.000005 | 0.000005 | n/a | baseline |

#### Runs

##### Run 1

- Power: not recorded on Linux
- Load average (1 / 5 / 15 min): 1.03 / 0.35 / 0.13 before, 0.59 / 0.34 / 0.14 after

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 44603
startup_to_ready_median_ns: 45715
startup_to_ready_max_ns: 74890
dispatch_latency_min_ns: 3276
dispatch_latency_median_ns: 3431
dispatch_latency_max_ns: 4228
cpu_per_dispatch_ns: 7060
cpu_per_dispatch_total_ns: 353000
process_cold_start_min_ns: 757273
process_cold_start_median_ns: 787779
process_cold_start_max_ns: 833424
idle_interval_s: 10
idle_rss_tool: /proc/self/status VmRSS (KiB)
idle_rss_kib_median: 2692
idle_cpu_fraction_median: 0.000004
```

##### Run 2

- Power: not recorded on Linux
- Load average (1 / 5 / 15 min): 0.59 / 0.34 / 0.14 before, 0.26 / 0.28 / 0.13 after

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 41197
startup_to_ready_median_ns: 46671
startup_to_ready_max_ns: 76983
dispatch_latency_min_ns: 3036
dispatch_latency_median_ns: 3527
dispatch_latency_max_ns: 37700
cpu_per_dispatch_ns: 7800
cpu_per_dispatch_total_ns: 390000
process_cold_start_min_ns: 761830
process_cold_start_median_ns: 797772
process_cold_start_max_ns: 901630
idle_interval_s: 10
idle_rss_tool: /proc/self/status VmRSS (KiB)
idle_rss_kib_median: 2716
idle_cpu_fraction_median: 0.000005
```

##### Run 3

- Power: not recorded on Linux
- Load average (1 / 5 / 15 min): 0.26 / 0.28 / 0.13 before, 0.31 / 0.29 / 0.13 after

```text
reactors: 1
warmup: 10
samples: 50
dispatch_watchdog_ms: 5000
stop_watchdog_ms: 5000
child_watchdog_ms: 30000
startup_to_ready_min_ns: 40956
startup_to_ready_median_ns: 47418
startup_to_ready_max_ns: 72626
dispatch_latency_min_ns: 3075
dispatch_latency_median_ns: 3376
dispatch_latency_max_ns: 6432
cpu_per_dispatch_ns: 7260
cpu_per_dispatch_total_ns: 363000
process_cold_start_min_ns: 902832
process_cold_start_median_ns: 944671
process_cold_start_max_ns: 1218641
idle_interval_s: 10
idle_rss_tool: /proc/self/status VmRSS (KiB)
idle_rss_kib_median: 2724
idle_cpu_fraction_median: 0.000005
```
