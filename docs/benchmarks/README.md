# Benchmarks

Benchmark records store measured outcomes. Nothing in this directory has been measured. RFC-0600 will define the methodology. RFC-0601 will define measurement and enforcement. The thresholds below are aspirational figures from the concept. They are not CI gates. Idle RSS, idle CPU, and CPU time per completed operation are baselines named in the concept. They are not measured and they are not gates.

| Metric | Result |
|---|---|
| Clean sample application build (aspirational < 30 s) | not measured |
| Incremental business logic build (aspirational < 1 s) | not measured |
| Incremental event handler build (aspirational < 2 s) | not measured |
| Cold startup (aspirational < 50 ms) | not measured |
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
