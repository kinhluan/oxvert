# Benchmarks

Benchmark records store measured outcomes. Nothing in this directory has been measured. RFC-0600 is Proposed and defines the measurement method. It sets no pass/fail threshold. RFC-0601 will define enforcement. The figures below are aspirational labels from the concept, plus the M0 metric names from that method. They are not CI gates. Runtime startup-to-ready, process cold start, dispatch latency, and CPU time per dispatch each have their own row. The cold-startup row keeps the aspirational 50 ms label and does not receive those results. Idle RSS, idle CPU, and CPU time per completed operation stay separate rows. Every row below is unmeasured, and none of them is a gate.

| Metric | Result |
|---|---|
| Clean sample application build (aspirational < 30 s) | not measured |
| Incremental business logic build (aspirational < 1 s) | not measured |
| Incremental event handler build (aspirational < 2 s) | not measured |
| Cold startup (aspirational < 50 ms) | not measured |
| Runtime startup-to-ready | not measured |
| Process cold start | not measured |
| Dispatch latency | not measured |
| CPU time per dispatch | not measured |
| Idle RSS | not measured |
| Idle CPU | not measured |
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

Record CPU, OS, Rust version, linker, profile, dependency versions, cache state, and workload with any future measurement. Track clean, warm, incremental, and CI builds separately. Do not compare unlike workloads.
