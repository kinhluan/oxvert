# Core concurrency stress

For exhaustive interleaving checks of the context lifecycle atomic, see
[lifecycle-loom.md](lifecycle-loom.md). The stress suite exercises runtime
behavior under concurrent submissions; Loom checks the close/admission atomic
protocol directly.

This runner tests the runtime contracts through `oxvert`, not internal scheduler hooks. It is not a throughput benchmark or an exhaustive race proof. Seeded input choices are repeatable; OS/Tokio interleavings are not deterministic, so repeat a failing seed when diagnosing it.

## Local and PR runs

```sh
cargo test -p oxvert --test stress -- --nocapture
bazelisk test //crates/oxvert:stress --nocache_test_results --test_output=streamed
```

The default matrix has two seeds (1701, 1702), three paired configurations (reactors/capacity: 1/1, 2/8, 4/64), and dispatch, close, and shutdown scenarios: 18 child processes. Each case has eight producer threads, 32 contexts, 512 submission attempts per producer, and one remote wake thread. Roughly a quarter of submissions are synchronous callbacks; the rest are futures that first return Pending and are woken from another OS thread. Redundant/late wakes are included.

Every case executes in a child copy of the integration-test executable. The parent imposes a 10-second per-case watchdog, kills and reaps a stuck child, and fails with its seed/configuration. A separate test intentionally blocks a reactor and owner Drop to check the watchdog path. Child stdout/stderr are inherited, avoiding pipe-buffer deadlocks; start, intermediate and final accounting appear in local output and CI logs. Internal barriers/channels arrange the control races; the parent's polling sleep is only for process supervision.

## Assertions

- Task/callback context and reactor identity match the target; callbacks do not run twice.
- Rejected work is never polled. Every accepted item has exactly one terminal state: completed or cancelled/panicked.
- Dispatch and close cases drain admitted work before shutdown and require zero cancellations.
- Close overlaps the producers' second half; contexts retain local state until admitted work finishes.
- Shutdown overlaps producers, always includes one deliberately Pending task, and exercises deadline cancellation and destructor-panic reporting. Joining must stop every reactor and return all permits.
- Poll/callback and future-destructor panics are injected in shutdown cases. Destructor injection is skipped during an already active unwind: a deliberate double panic aborts Rust and is outside this isolation workload. Retained report count plus visible overflow must equal expected panic count.
- Local values drop exactly once on their owning context/reactor. Local setup needs two permits; capacity-one cases therefore exercise admission/wake without local values.
- Submission after stop is rejected. No Tokio poll-count/order guarantee is asserted.

Producer completion emits counters before drain/join. A hang before that point may have only the last start/configuration line. `cancelled` includes tasks retired after panic; the separate panic counter disambiguates these. Capacity is per reactor. The matrix uses paired configurations, not the full Cartesian product.

## Longer and reproducible runs

```sh
OXVERT_STRESS_SEED=1701 OXVERT_STRESS_ROUNDS=20 OXVERT_STRESS_ITERATIONS=4096 \
  cargo test -p oxvert --test stress -- --nocapture

bazelisk test //crates/oxvert:stress --nocache_test_results --test_output=streamed \
  --test_timeout=900 --test_env=OXVERT_STRESS_SEED=1701 \
  --test_env=OXVERT_STRESS_ROUNDS=20 --test_env=OXVERT_STRESS_ITERATIONS=4096
```

`OXVERT_STRESS_TIMEOUT_SECS` overrides the per-child watchdog; iterations must be at least two and rounds/timeout must be positive. Increase the outer Bazel timeout for larger matrices. These settings are test parameters, not runtime performance budgets. To isolate a seed use rounds=1; the runner still covers all three configurations/scenarios.

CI runs the short workload through Cargo and explicitly runs the Bazel stress target without test-result caching. A manual `workflow_dispatch` adds an extended run with configurable rounds and iterations. CI logs retain seed/counters even on failure; no benchmark result or baseline is produced. This change does not install a recurring nightly schedule.
