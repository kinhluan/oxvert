# Benchmarks

Benchmark records store measured outcomes. The first M0 runtime record is [2026-12-13 macOS M1](results/2026-12-13-m0-runtime-macos-m1.md): idle RSS is a baseline on that machine; idle CPU is an incomplete record, because the harness discarded the numerator and denominator RFC-0600 requires; the startup and dispatch figures were unstable across runs and, under RFC-0600, macOS timing is informative only. A timing baseline needs a pinned Linux machine. RFC-0600 is Accepted and defines the measurement method. It sets no pass/fail threshold. RFC-0601 will define enforcement. The figures below are aspirational labels from the concept, plus the M0 metric names from that method. They are not CI gates. Runtime startup-to-ready, process cold start, dispatch latency, and CPU time per dispatch each have their own row. The cold-startup row keeps the aspirational 50 ms label and does not receive those results. Idle RSS, idle CPU, and CPU time per completed operation stay separate rows. Rows without a record link are unmeasured. No row is a gate.

| Metric | Result |
|---|---|
| Clean sample application build (aspirational < 30 s) | not measured |
| Incremental business logic build (aspirational < 1 s) | not measured |
| Incremental event handler build (aspirational < 2 s) | not measured |
| Cold startup (aspirational < 50 ms) | not measured |
| Runtime startup-to-ready | informative only (macOS, unstable): 21–54 µs median across 3 runs, [2026-12-13 macOS M1](results/2026-12-13-m0-runtime-macos-m1.md); informative only (Linux VM, CPU model differs per job; one job unstable): 14–47 µs job medians across 3 jobs, [2026-12-18 GitHub Linux VMs](results/2026-12-18-m0-runtime-github-linux-vm.md) |
| Process cold start | informative only (macOS, unstable): 8.0–10.2 ms median across 3 runs, [2026-12-13 macOS M1](results/2026-12-13-m0-runtime-macos-m1.md); informative only (Linux VM, CPU model differs per job): 0.50–0.80 ms job medians across 3 jobs, [2026-12-18 GitHub Linux VMs](results/2026-12-18-m0-runtime-github-linux-vm.md) |
| Dispatch latency | informative only (macOS, unstable): 3.2–8.3 µs median across 3 runs, [2026-12-13 macOS M1](results/2026-12-13-m0-runtime-macos-m1.md); informative only (Linux VM, CPU model differs per job): 1.5–3.4 µs job medians across 3 jobs, [2026-12-18 GitHub Linux VMs](results/2026-12-18-m0-runtime-github-linux-vm.md) |
| CPU time per dispatch | informative only (macOS, unstable): 8.4–19.0 µs across 3 runs, [2026-12-13 macOS M1](results/2026-12-13-m0-runtime-macos-m1.md); informative only (Linux VM, CPU model differs per job): 2.6–7.3 µs job medians across 3 jobs, [2026-12-18 GitHub Linux VMs](results/2026-12-18-m0-runtime-github-linux-vm.md) |
| Idle RSS | 1792 KiB (macOS `ps`, 1 reactor, 1 context), [2026-12-13 macOS M1](results/2026-12-13-m0-runtime-macos-m1.md); 2692–2716 KiB (Linux VM `VmRSS`, 3 jobs), [2026-12-18 GitHub Linux VMs](results/2026-12-18-m0-runtime-github-linux-vm.md) |
| Idle CPU | incomplete records, not a baseline: ≈0 (0.000003–0.000005 of one core), [2026-12-13 macOS M1](results/2026-12-13-m0-runtime-macos-m1.md); ≈0 (0.000003–0.000005, Linux VM), [2026-12-18 GitHub Linux VMs](results/2026-12-18-m0-runtime-github-linux-vm.md) |
| CPU time per completed operation | not measured |
| Binary size | not measured |
| Dependency count | not measured |
| Event-loop lag | not measured |
| Local-bus throughput | not measured |
| Request/reply p50 | not measured |
| Request/reply p99 | not measured |
| Mailbox saturation | not measured |
| Memory under slow consumers | not measured |
| Deploy/undeploy latency | not measured |
| Resource leaks | not measured |

The manual [`baseline` workflow](../../.github/workflows/baseline.yml) (`workflow_dispatch` only, not a gate) runs `scripts/m0-baseline.sh` on a GitHub-hosted Ubuntu runner and uploads the record as an artifact. That runner is a shared cloud VM with no exposed frequency governor, so its timing figures are informative under RFC-0600 even when pinned with `taskset`; idle RSS and idle CPU may be a separate Linux-VM baseline. The script labels a timing metric a baseline only when the pinned CPU reports the `performance` governor.

Record CPU, OS, Rust version, linker, profile, dependency versions, cache state, and workload with any future measurement. Track clean, warm, incremental, and CI builds separately. Do not compare unlike workloads.

The proposed procedure for RFC-0600's build workloads (the incremental edit, dependency prefetch, environment, and how results fill these rows) is in [build-workloads.md](build-workloads.md). It requires review before its results are treated as M0 baselines. The event-handler workload remains deferred until M2 provides a real target.
