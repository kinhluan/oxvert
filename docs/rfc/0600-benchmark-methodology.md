# RFC-0600 — Benchmark Methodology

- Status: Accepted
- Authors: @kinhluan
- Created: 2026-12-10
- Updated: 2026-12-15 (runtime Tokio time feature)
- Depends on: 0005, 0100, 0101
- Tracking issue:
- Upstream reference (tag/commit/path): the pin in [vertx-pin.md](../upstream/vertx-pin.md). This RFC does not treat a Vert.x timing as an OxVert result.

## Summary

This RFC proposes how an OxVert baseline is measured and recorded. The M0 set is startup-to-ready, process cold start, idle RSS, idle CPU, context-dispatch latency, and CPU time per dispatch operation. Build timings stay a separate series. No figure is a pass/fail threshold, a CI gate, or a budget. The harness that runs the M0 runtime series is the example binary `crates/oxvert/examples/m0_baseline.rs`, wrapped by `scripts/m0-baseline.sh`.

## Motivation

The concept names startup, idle footprint, and dispatch cost, and it forbids turning those names into gates before a repeatable baseline exists. [benchmarks/README.md](../benchmarks/README.md) lists the metric names and has no results. Without a written procedure, two later runs can use different clocks, different idle intervals, or different queue depths and still look comparable.

## Goals and non-goals

Goals:

- Define one record and the M0 procedures that fill it.
- Separate process cold start from runtime startup-to-ready.
- Separate spawn-and-dispatch latency from throughput.
- Say which differences make two records incomparable.
- Leave budgets and CI enforcement to later RFCs.

Non-goals:

- Recording a result in this RFC. A result is a separate file under `docs/benchmarks/results/`.
- Choosing a numerical budget. That is reserved RFC-0613.
- Adding a CI gate. That is RFC-0601, and only after a baseline record exists and a review accepts a budget.
- A Cargo bench target, Criterion, or a runtime dependency. The harness is an example binary; its one addition is a Unix-only dev-dependency on `libc` for `getrusage`.
- Adopting the candidate Cargo profiles in the concept. Those stay unadopted until a record compares them.
- Comparing OxVert with Vert.x in one result row.

## Upstream behavior and compatibility

Vert.x has no procedure this RFC copies. Quarkus is an inspiration for reading resident memory from the operating system rather than from the allocator alone, as the concept already cites. Quarkus is not a compatibility target and not a source of OxVert numbers.

The aspirational figures in the concept and in RFC-0005, including cold startup under 50 ms and the three build-time figures, stay labels. This RFC does not use them as pass lines.

## Proposed design

The following is the proposal under review. Nothing here has been run.

### What a baseline is

A baseline is a record of one named workload, taken with the protocol below. [benchmarks/README.md](../benchmarks/README.md) remains the index of metric names. Its result cells stay "not measured" until a result file exists. The index gives runtime startup-to-ready, process cold start, dispatch latency, and CPU time per dispatch their own rows. The concept's cold-startup label, under 50 ms, stays on a separate row. A measured result is recorded on the metric's own row. This RFC adds no result file.

A later result is a new file under `docs/benchmarks/results/`. The file names the git commit it measured. It does not replace an aspirational figure with a gate, and it does not edit the concept's target table.

### Record

Every record includes all of the following. A record that omits one is not a baseline.

- The git commit being measured.
- The date.
- CPU model, CPU count, and RAM size.
- Operating system and version.
- `rustc -vV`.
- Linker name.
- The exact Cargo command, the profile (`dev` or `release`), and whether that profile is the workspace default or an experiment.
- The `Cargo.lock` hash, or another statement of the resolved dependency versions.
- Cache state: `clean`, `warm`, `incremental`, or `CI`.
- Workload name and the parameters in the procedure.
- Reactor count and feature set.
- Container CPU and memory limits, or `none`.
- Warmup count, recorded-sample count, and the summary values this protocol asks for.
- Error count. A record with a non-zero error count is not a successful baseline.
- The run count, and for each run the load average (1, 5 and 15 minutes) before and after it.
- For a battery-powered machine, the power source and charging state at each run.
- CPU pinning and the CPU frequency governor, or `none`.
- A statement that no other benchmark was running on the machine. The statement is the operator's report. The method cannot prove the machine was idle.

A record does not contain secrets, tokens, hostnames used as credentials, or production data.

Release is the profile for the M0 runtime series. A `dev` run is a different series and is not compared with release. The baseline uses the workspace's current default release profile. It does not turn on the concept's candidate `lto` or `codegen-units` settings. A profile experiment is a separate record.

### Clocks and units

Elapsed time uses a monotonic clock. For process cold start, the parent reads that clock immediately before spawn and again after it has read the child's `ready` line. The sample is that difference. Both reads stay in the parent. The parent does not pass a timestamp to the child, and the child does not supply the clock reading. A monotonic clock is not affected by system clock updates. The reference point is undefined, so only the difference of two reads is a duration ([time.monotonic](https://docs.python.org/3/library/time.html#time.monotonic)).

RSS is the operating system's resident set size for the benchmark process, not the allocator's allocated-byte counter.

- On Linux, read `VmRSS` from `/proc/<pid>/status`. The kernel's `kB` in that file is 1024 bytes.
- On macOS, read `rss` from `ps -o rss=`. That value is in 1024-byte units.
- The record names the tool and the unit.
- A Linux RSS number and a macOS RSS number are not one series.

Process CPU time is user time plus system time from `getrusage` on `RUSAGE_SELF`. A Linux record may instead use `utime` plus `stime` from `/proc/<pid>/stat`, but one series uses one source. Idle CPU is the increase in that CPU time divided by the wall interval. The unit is a fraction of one core: `0` means the process used no CPU, and `1` means one core for the whole interval. The record stores the CPU-time numerator, the wall-time denominator, and the fraction. The fraction is not divided by the host CPU count.

### Protocol constants

These counts make two records of the same workload comparable. They are not performance targets. A review may change them before the first result file. After a result file exists, a different count starts a new series.

| Procedure | Discarded warmup | Recorded samples | What the record reports |
|---|---|---|---|
| Process cold start | 10 processes | 50 processes | minimum, median, and maximum of the 50 |
| Runtime startup-to-ready | 10 calls | 50 calls | minimum, median, and maximum of the 50 |
| Dispatch latency | 10 submits | 50 submits | minimum, median, and maximum of the 50 |
| Idle RSS and idle CPU | none | 5 processes | median of the 5; each process observes one 10 s interval |
| CPU time per dispatch | the 10 warmup submits | the same 50 submits | process CPU time across those 50, divided by 50 |
| Build wall time | none | 3 commands | median of the 3; each command is timed after its own untimed reset |
| Runtime series runs | none | 3 complete runs of the five runtime procedures above, back to back in one session | each run's values, the median across the 3 runs, and for a timing metric the largest run median divided by the smallest |

The idle interval is 10 seconds of wall time. A different interval is a different series. The 10 seconds are the stated observation window, not a limit the runtime must meet.

### Timing stability and platform

The median of 50 samples removes noise within one run. It does not remove noise between runs, such as core placement, frequency changes, or the power state of a laptop. The first record showed this: on an Apple M1, startup and dispatch medians split into two levels between back-to-back runs, and forcing the harness onto efficiency cores with `taskpolicy -c background` reproduced the slower level. See [the first record](../benchmarks/results/2026-12-13-m0-runtime-macos-m1.md).

The timing metrics are runtime startup-to-ready, process cold start, dispatch latency, and CPU time per dispatch. A timing metric is a baseline only when both of these hold:

- The record's largest run median divided by its smallest run median is at most 1.20. The ratio is a stability limit for the measurement, not a performance target. A metric above it is recorded and marked unstable.
- The machine pins the harness to fixed CPUs and does not change CPU frequency during the run. On Linux this means `taskset` (or an equivalent cpuset) and the `performance` governor, both written in the record. An operating system that cannot pin a process to one core type, such as macOS on Apple Silicon, gives informative timing figures only.

Idle RSS and idle CPU are not timing metrics. They may be a baseline on any operating system. Each operating-system family is still its own series.

The run count and the 1.20 limit are protocol constants. A different value starts a new series.

### M0 runtime procedures

The M0 series uses one reactor. RFC-0100 has not chosen a product default. A record with another reactor count is a different workload.

The creating thread starts the runtime and holds the owner. It is not a reactor thread. Tasks, when the procedure needs them, use a submit handle. The owner is not dropped during a timed sample. Dropping it would request stop, as RFC-0100 specifies, and the sample would no longer be idle or in service.

After the samples, the creating thread stops the runtime and the process exits. The harness stops it with an explicit shutdown under a harness watchdog and then checks that no reactor thread is alive. An outcome other than `Stopped`, or a reactor thread still alive, makes the record invalid.

**Runtime startup-to-ready.** In a process that is already running, mark the monotonic clock immediately before the startup call. Mark it again when that call returns success. The difference is the sample. A returned error is not a sample. Rollback of a failed startup is not a successful startup time.

**Process cold start.** A parent spawns the benchmark binary. The child starts the runtime, creates one context, and then writes one `ready` line to stdout. The parent reads a monotonic clock immediately before the spawn and again after it has read that line. The difference is the sample. The child then waits until the parent closes its input. The child stops the runtime and exits. A missing `ready` line, a non-zero exit, or a child that does not exit makes the sample invalid. This duration includes the loader and the Rust runtime. It is not substituted for runtime startup-to-ready, and neither duration is compared with the concept's 50 ms label.

**Idle RSS and idle CPU.** Start the runtime, create one context, and submit nothing. After that setup returns, sleep the creating thread for 10 seconds. The creating thread does not spin. Read RSS at the end of the interval. Compute idle CPU across the interval. Stop the runtime only after the read. Five fresh processes supply the five samples. The median RSS and the median idle-CPU fraction are the recorded values.

**Dispatch latency.** Use one process, one reactor, and one context on that reactor. The creating thread submits one callback through the cross-thread path. The callback is not inline `execute`, because the caller is not the reactor. The callback reads a monotonic clock as its first action and sends that reading to the creating thread as its last action. The creating thread blocks on that message; it does not spin. Latency is the time from immediately before the submit call until that timestamp. One callback is in flight at a time: the next submit waits until the previous callback's message has arrived, so the callback body has finished. This is not a throughput run, and it does not fill the admission queue. Ten warmup submits are discarded. The next 50 are the samples.

**CPU time per dispatch operation.** Across those same 50 submits, divide the increase in process CPU time by 50. The 10 warmup submits are outside that interval. The quotient is the CPU time per completed dispatch for this workload only. A later bus or request/reply operation is a different workload and gets its own quotient. It does not overwrite this one.

### Build series

Build measurements are not part of the M0 runtime series and are not required to start M0.

Run `cargo check --workspace` and `cargo build --workspace --timings` as separate workloads. Record the monotonic elapsed time of the timed command. For a release build, also record the size of the produced binaries and the resolved package count from `cargo metadata --format-version 1`. Keep these four cache states in separate records:

- `clean`: empty `target` directory, and no extra compiler cache.
- `warm`: the same command again, with no source change.
- `incremental`: one recorded source edit, then the same command.
- `CI`: the CI job's own command. A CI record is not compared with a laptop record.

The build row records three timed commands and reports their median. Restore that command's cache state before every sample. Start the timer after the restore. The restore is preparation, and its time is omitted from the sample.

- Before each `clean` sample, remove `target` and the extra compiler cache named in the record. Three commands left to reuse one `target` directory yield one clean sample and two warm samples.
- Before each `warm` sample, run the same command once with no source change and leave that run untimed. Time the next run. The untimed run is what leaves the cache warm.
- Before each `incremental` sample, restore the recorded source base and the build cache of that base, then apply the one recorded source edit. Time the command that follows the edit. One edit followed by three commands yields one incremental sample and two warm samples, because the later commands see no further change. The restore and the edit are preparation.

Do not average those four states. The Cargo commands above define the Cargo compatibility series. Bazel is the primary build/test direction under RFC-0603; record its exact targets, Bazel/rules_rust versions, Rust toolchain, flags, execution platform, daemon state, and local/remote cache state in a separate series. Compare build systems only with equivalent workloads and compiler settings; remote cache hits are not cold compiler measurements. Remote execution is a separate series after platform validation. `sccache`, Cranelift, LLD, and mold remain separate experiments.

### Comparisons

Two records can be compared only when the workload name, reactor count, feature set, profile, cache state, operating-system family, CPU-time source, RSS tool, and protocol constants match.

A Tokio-only run of the same operation, on the same machine and profile, may be recorded as its own workload. This RFC does not require that run before an OxVert record, and it does not declare a winner. A Vert.x number is not entered in an OxVert result row.

### Invalid samples

A sample is invalid, and is not reported as a slow success, when any of the following happens:

- Startup returns an error.
- The callback panics or does not run.
- A submission is rejected.
- The owner is dropped during the timed interval.
- After the final drop, a reactor thread is still alive.
- The harness watchdog fires.

A harness may carry a watchdog so a stuck drop does not hang the run. The watchdog is longer than the procedure it guards, and its duration is written in the record. The watchdog is not a product shutdown deadline and is not a performance target. Hitting it invalidates the sample.

## Public API and examples

No public type. The harness is an example binary of the facade crate:

```text
cargo run --release -p oxvert --example m0_baseline -- all
./scripts/m0-baseline.sh --machine-idle > docs/benchmarks/results/<file>.md
```

The binary prints `key: value` lines. The script adds the record fields and refuses a dirty working tree, because a record names one committed revision.

## Normative semantics and invariants

These apply once the proposal is accepted.

- A baseline record contains every field in the record list. An omitted field means the file is not a baseline.
- Process cold start and runtime startup-to-ready are different metrics. Process cold start is the parent's monotonic-clock difference from immediately before spawn until the parent has read `ready`. Neither is a pass/fail use of the concept's 50 ms figure.
- The M0 runtime series uses one reactor, the release profile, and the workspace's default release settings.
- Idle observation starts after startup and context creation, with no submissions, and the owner stays alive until the observation ends.
- Dispatch latency is one queued callback at a time, from before the submit call until the callback starts. Inline `execute` is not the dispatch sample.
- RSS is the operating-system resident size. Linux and macOS RSS numbers are not compared.
- Idle CPU is process CPU time over the wall interval, as a fraction of one core, with the numerator and the denominator stored.
- Protocol constants are part of the series identity. They are not budgets.
- A build cache state is not averaged with another cache state. Each of the three build samples starts from an untimed reset to that sample's cache state. The reset is outside the measured time.
- An invalid sample is not a result.
- A runtime record has 3 runs. A timing metric is a baseline only if its largest run median is at most 1.20 times its smallest, and only on a machine with CPU pinning and a fixed frequency governor. Otherwise it is recorded as unstable or informative.
- Idle RSS and idle CPU may be a baseline on any operating system. Each operating-system family is a separate series.
- This RFC adds no CI gate and no numerical budget.

## Concurrency, ownership and failure modes

The benchmark process follows RFC-0100. The owner stays on the creating thread. A submit handle cannot shut the runtime down. Dropping the owner is the stop used at the end of a procedure, not a step inside the timed interval.

- Startup error: the sample is invalid. It is not timed as success.
- Stuck reactor after drop: the record is invalid. A watchdog may abandon the process. The abandoned process is not a baseline.
- Machine running another benchmark: the record does not join the M0 baseline series.

## Resource limits and shutdown

The procedures do not choose reactor-count defaults, queue capacity, or the product's shutdown deadline. Those stay unresolved in RFC-0100. The one-reactor series is a benchmark parameter.

No numerical resource budget is a CI gate. Reserved RFC-0613 is where a later review would put a budget. Reserved RFC-0614 is where build-time preparation would be judged. Neither becomes a prerequisite for starting M0 by being named here.

## Compile-time and runtime impact

The harness adds no crate and no CI job. It adds a Unix-only dev-dependency on `libc` to the facade crate. A dev-dependency is not part of the library graph that RFC-0003 limits. The library uses only Tokio `rt`, `sync`, and `time`, as allowed by RFC-0100; the harness adds no threshold.

## Security and observability

Records omit secrets, tokens, and production data. No metric backend is introduced.

## Alternatives and trade-offs

- Treating the concept's aspirational timings as CI gates now. Rejected. RFC-0005 and the concept already refuse that, and no baseline exists.
- Using allocator statistics as RSS. Rejected. The concept asks for process resident size.
- One warm process for startup samples. Rejected. That hides process cold start and mixes it with runtime startup.
- A dispatch test that keeps the admission queue full. Not this series. That is a saturation workload for a later messaging benchmark.
- Adopting Criterion, `sccache`, or an alternate linker in this RFC. Not the proposal. Each would be its own recorded experiment.

## Conformance tests and benchmarks

The harness is not a test and adds no result file. A later result file is checked against the invariants above before the index leaves "not measured" for that metric. The check is editorial until RFC-0601 defines enforcement.

The M0 runtime series, once an implementation exists, is the six procedures in the protocol table except build wall time. Build wall time is the separate series.

## Migration / compatibility

There is no previous OxVert baseline to migrate. Existing "not measured" cells stay until a result file for that metric is accepted as a record. Acceptance of a record is not acceptance of a budget.

## Unresolved questions

- The product's default reactor count and queue capacity. The M0 series does not wait for them. It records one reactor.
- The CI machine's CPU, memory, and whether it is shared. A CI record cannot be compared with a laptop record until both records exist and match the comparison rules.

## Pending correction for review

This section proposes a correction. It is not accepted, and the normative text above is unchanged until a review records it under RFC-0000.

### Evidence

Three manual runs of the [`baseline` workflow](../../.github/workflows/baseline.yml) at commit `fc28296` are recorded in [2026-12-18 GitHub-hosted Linux VMs](../benchmarks/results/2026-12-18-m0-runtime-github-linux-vm.md). Each job got a different CPU model (Intel Xeon 6975P-C, AMD EPYC 9V45, AMD EPYC 7763), and none exposed a frequency governor. Inside each job, 11 of 12 timing ratios were at or below 1.20. Across jobs, the timing medians differed by 1.6× to 3.3×. Idle RSS differed by 1.01×.

A hosted runner therefore cannot produce a timing baseline under this RFC, and it cannot repeat a timing series because the CPU model is not selectable. The project has no pinned Linux machine. With the current text, M0 acceptance waits on hardware, not on any open runtime question.

### Proposed change

1. **M0 acceptance uses timing records, not timing baselines.** For M0 acceptance, the four timing metrics (runtime startup-to-ready, process cold start, dispatch latency, CPU time per dispatch) need one complete Linux record in which every timing metric is `informative` or `baseline`, with no `unstable` metric and no invalid sample. Idle RSS and idle CPU still need to be baselines. The concept's M0 checklist item and the roadmap item would be reworded to match when this correction is accepted.
2. **A timing baseline stays the precondition for any timing use beyond M0.** No RFC-0601 gate, RFC-0613 budget, or cross-record timing comparison may use a timing metric unless every record it relies on meets the existing baseline rule: pinned CPUs, a fixed frequency governor, and a ratio of at most 1.20. In a comparison, that means both records, not one of them.
3. **CPU model and virtualization are part of the series identity.** A record names the virtualization type (`none` on bare metal). Two records with different CPU models, or one bare-metal and one virtualized, are different series and are not compared. This turns the observation above into a rule.
4. **An unstable record may be repeated.** Every record is kept as a file. M0 acceptance names the record it relies on.

### Build baseline (separate decision)

This part can be accepted or rejected independently of items 1–4.

The pinned-machine rule above covers the four runtime timing metrics. It does not cover build wall time, and this RFC does not say which machine a build baseline needs. The proposed [build procedure](../benchmarks/build-workloads.md) had asked for the same dedicated Linux machine, which would leave the M0 build item waiting on the same missing hardware.

5. **M0 accepts a build record from a hosted VM.** The record has all Cargo workloads in the `clean` and `incremental` states, three valid samples each, taken in one job on one machine. It reports every sample, the median, and the largest sample divided by the smallest. That ratio is reported without a limit: no build record exists yet from which to choose one.
6. **Such a record has no use beyond M0.** An RFC-0601 gate, a budget, or a cross-record build comparison needs records from a machine with fixed CPUs and a fixed frequency governor. Item 3 applies to build records too.

No build has been measured under this proposal.

The existing pinned-machine rule, the 1.20 limit, the three-run protocol, and the idle rules do not change.

### Trade-off

M0 would be accepted with timing figures that describe one machine and are not reproducible across machines. That limit is stated in the record and in the acceptance. The alternative is to keep the current rule and accept M0 only after a pinned Linux machine (for example a self-hosted runner) produces a timing baseline.

## Review record

| Date | Reviewer | Decision | Reviewed commit | PR / issue |
|---|---|---|---|---|
| 2026-12-13 | kinhluan | Accepted | a1680b450f6f5f60dfac2c4779b1230620bff665 | https://github.com/kinhluan/oxvert/pull/6 |
| 2026-12-13 | kinhluan | Accepted | f402b7962e31a92e9af0e4c3da6fa962afb4fbb9 | https://github.com/kinhluan/oxvert/pull/10 |
| 2026-12-15 | kinhluan | Accepted | f6f3a68ee2490b466edea26795fe1e6e37f2b252 | https://github.com/kinhluan/oxvert/pull/15 |

Decision: the maintainer explicitly instructed Claude to record acceptance under RFC-0000's solo-maintainer procedure. Recorded on behalf of `kinhluan`; the agent's technical review is not the decision. The written review is [2026-12-13 benchmark methodology review](../reviews/2026-12-13-benchmark-methodology-review.md). Acceptance covers the method and the harness at the reviewed commit. It accepts no result, no budget, and no CI gate. This recording change does not alter normative text.

Latest decision: the maintainer explicitly instructed Claude to record acceptance of the timing-stability amendment under RFC-0000's solo-maintainer procedure. Recorded on behalf of `kinhluan`. The written review is [2026-12-13 timing-stability review](../reviews/2026-12-13-benchmark-timing-stability-review.md). The amendment adds the three-run protocol, the 1.20 run-median ratio for timing metrics, the pinned-machine requirement for a timing baseline, and the per-run load, power and pinning fields. The earlier row covers only its own revision. This recording change does not alter normative text.

Latest decision: the maintainer instructed Grok to record acceptance of the library feature alignment under RFC-0000's solo-maintainer procedure. Recorded on behalf of `kinhluan`; the technical review is the same [2026-12-15 Tokio time and reactor-failure review](../reviews/2026-12-15-tokio-time-and-reactor-failure-review.md). This row names the same commit and pull request as the RFC-0100 `time` row, `f6f3a68` in PR #15. The library uses Tokio `rt`, `sync`, and `time`. The harness adds no Tokio feature. This row accepts no result, no budget, and no CI gate. This recording change does not alter normative text.

## References

- [benchmarks/README.md](../benchmarks/README.md)
- [time.monotonic](https://docs.python.org/3/library/time.html#time.monotonic)
- [oxvert-concept.md](../oxvert-concept.md), section 5
- RFC-0005
- RFC-0100
- RFC-0101
- RFC-0601, reserved for measurement and enforcement
- RFC-0613, reserved for resource budgets
- RFC-0614, reserved for startup and optional build-time preparation
