# OxVert Architecture

**Status:** Implementation snapshot. Destructor-panic cleanup landed in `12b297f`. This page describes current code; accepted contracts remain in RFCs. It does not declare M0 complete or report performance results.

## Implemented boundary

`oxvert` is the application facade. `oxvert-core` implements reactor startup, context dispatch, bounded task admission, context-local access and close, panic handling around polls/callbacks, and shutdown. `oxvert-eventbus` remains a placeholder. Verticles, deployment, ResourceScope, worker pools, timers, networking, and distributed messaging are future work.

```mermaid
flowchart TD
    App[Application / oxvert facade] --> Owner[Runtime owner on creating thread]
    App --> Handle[SubmitHandle / ContextSend]
    Handle --> Admission[Per-reactor admission queue and permits]
    Admission --> LocalSet[Tokio LocalSet on dedicated reactor thread]
    LocalSet --> Unit[Unit wrapper around callback or future]
    Unit --> Context[Current context and local state]
    Owner --> Stop[Stop admission / drain or cancel / join]
    Stop --> LocalSet
```

Crate edges: `oxvert` → `oxvert-core`, `oxvert` → `oxvert-eventbus`, and `oxvert-eventbus` → `oxvert-core`. Core depends on Tokio with `rt` and `sync`. Networking and clustering are not core dependencies. See [RFC-0003](rfc/0003-architecture-module-boundaries.md).

## Code map

| File | Current responsibility |
|---|---|
| [runtime.rs](../crates/oxvert-core/src/runtime.rs) | Builder, reactor threads, startup rollback, owner and submit handle, LocalSet lifetime |
| [schedule.rs](../crates/oxvert-core/src/schedule.rs) | Per-context state, admission, permits, task wrapper, close cleanup, shutdown coordination |
| [context.rs](../crates/oxvert-core/src/context.rs) | Local and cross-thread handles, inline/enqueue decisions, local access and close |
| [tls.rs](../crates/oxvert-core/src/tls.rs) | Reactor/current-context markers, context maps, local admission queue |
| [job.rs](../crates/oxvert-core/src/job.rs) | Send and local task/callback envelopes |
| [locals.rs](../crates/oxvert-core/src/locals.rs) | TypeId-indexed local values |
| [facade](../crates/oxvert/src/lib.rs) | Re-exports intended for application code |
| [runtime example](../crates/oxvert/examples/runtime.rs) | Callback, async task, result collection, shutdown |

## Ownership and execution

Each reactor owns one OS thread running a Tokio current-thread runtime and LocalSet. The runtime owner is `!Send` and remains on the creating thread. SubmitHandle and ContextSend cross threads; Context is `!Send`. Runtime identity is checked separately from context id: numeric context and reactor ids are runtime-local, and must not be treated as globally unique.

Contexts retain reactor affinity. Creating a context from a reactor of the same runtime reuses that reactor; callers outside that runtime use round-robin assignment. Cross-runtime callers are outside callers, even when their thread is another OxVert reactor.

The wrapper hands admitted submissions to `spawn_local` in FIFO order. Tokio owns ready queues, wakeup deduplication, and poll order. OxVert does not implement an executor or promise a fixed number of polls between tasks. A non-returning callback, poll, or destructor blocks its reactor. The [LocalSet spike](../experiments/localset-spike/README.md) records version-specific observations, not latency guarantees.

One outermost poll/callback is a context execution unit. A Pending return permits interleaving; an already-Ready await does not yield. Inline execute is part of the existing unit and requires the same runtime and current context. Other execute calls enqueue. `run_on_context` always enqueues. Contracts: [RFC-0100](rfc/0100-multi-reactor-runtime.md) and [RFC-0101](rfc/0101-context-execution-semantics.md).

## Admission and synchronization

A permit covers an admitted submission through its task lifetime, including Pending polls. Full admission returns a typed error; waking an existing task takes no new permit. Each reactor has its own queue/permit mutex.

Each context has a `ContextState` shared by its handles and every admitted unit. One atomic word stores the closed bit and in-flight count. Admission reserves with CAS; close atomically sets the bit and observes the count in the same operation. Enqueue and unit completion do not take the runtime-wide lifecycle mutex. Per-reactor slot locks protect permits and admission queues.

Panic reports live in a runtime-owned bounded queue, independent of context lifetime. Builder::panic_report_capacity sets the capacity (default 256); overflow evicts the oldest entry and increments dropped_panic_reports. panic_reports snapshots the queue, and take_panic_reports drains it. Draining does not reset the overflow counter. The queue uses a mutex on the panic path, not the normal per-poll path.

Local state uses checked RefCell borrowing on the reactor. Access requires the current context id; nested borrowing returns LocalsBusy. The entire reactor's local-map collection is borrowed during with_locals, so this is not independent per-map borrowing.

## Context close and cleanup

Dropping one of several handles does not close the context. When the last handle and last admitted unit disappear, orphan locals are queued for removal on their reactor. Locals that retain their own context handle form an ownership cycle and still require explicit close. Explicit close rejects new submissions and lets previously admitted work finish. A Pending task can therefore delay close indefinitely. Once the last tracked task body has been dropped, its context map is removed on the owning reactor. Cross-runtime close requests enqueue cleanup on that owning runtime.

Shutdown stops admission and allows work until the caller's deadline. A timeout stops waiting and signals cancellation; it is not proof of thread exit. StoppedWithFailures means every reactor has exited but at least one reactor failed; repeated join returns the same outcome. Failed remains a submission error for a dead reactor. Join waits for exit. Owner Drop requests immediate stop if needed, then joins without a deadline. A surviving submit handle does not keep the reactor running. Tasks are dropped before remaining local maps; both run on the reactor thread. Drop cannot force a non-returning user poll/destructor to stop.

Poll, callback, and task-destructor panics are caught in `run_in_context`, reported, and the previous current context is restored. The unit still ends. A panic while dropping the panic payload is caught on that path and reported as well. A panic while dropping a context-local value is caught during close and shutdown cleanup, reported on that context, and the other values in the map still drop. The reactor keeps running. Local destructors run with their owner context current, restore the previous context afterwards, and cannot recreate locals or submit to the context being cleaned. A panic that still escapes the reactor thread marks that reactor failed. Later submissions for its contexts return `Failed`; once all threads exit, shutdown/join reports `StoppedWithFailures`. Abort builds terminate the process. A destructor that never returns still blocks the reactor. Panic isolation is not a blanket guarantee for all user code.

The destructor-panic gap in the [architecture review](reviews/2026-12-10-current-architecture-review.md) was fixed in `12b297f`. `FinishUnit` and `RestoreCurrent` run when the future destructor panics. The review text stays as it was written; its Disposition section records the fix.

## Build and verification

Cargo owns Cargo.lock and remains the compatibility path. Bazel/Bzlmod/rules_rust builds and tests the three crates beside Cargo, with a separate generated dependency lock. `rust-toolchain.toml` and `MODULE.bazel` pin Rust 1.99.1. The boundary checker reads Cargo metadata and the three `BUILD.bazel` files. Bazel covers the facade integration test and the runtime example. Remote cache and remote execution are not configured. See [RFC-0003](rfc/0003-architecture-module-boundaries.md) for the current build direction.

At this snapshot, Cargo passes 52 core tests, the facade integration test, and one package-name test in each crate. Format and Clippy pass. The boundary checker has 31 tests. These counts describe this revision, not future coverage or performance. Benchmark methodology is [RFC-0600](rfc/0600-benchmark-methodology.md), currently Proposed; no baseline results are claimed.

## Known limits and next decisions

- Admission is bounded per reactor and panic reports have an entry-count limit. Payload sizes, context creation, locals and ownership cycles still need workload-specific memory budgets. No total-byte memory bound is claimed.
- Public ids are numeric and runtime-local. Typed identity wrappers may reduce misuse; avoid changing the public API without a concrete use case.
- Cancellation handles, deadlines for individual operations, async resource cleanup, and lifecycle/deployment remain unimplemented. Context close is not ResourceScope or cancellation.
- No measured evidence yet establishes low RAM/CPU, startup targets, or throughput superiority. Keep features minimal and measure before adding macros, unsafe code, pooling, or further abstractions.

The next engineering step is stress validation, then a reproducible M0 baseline after RFC-0600 is Accepted. No baseline results exist. Broader toolkit features follow that foundation. The core is not complete.

## License

Project license: [Apache-2.0](../LICENSE), approved by the project owner. Third-party code retains its own obligations.

## Lifecycle correction

The atomic lifecycle word, runtime-owned report queue, orphan-local cleanup, local destructor context and StoppedWithFailures outcome landed in `0ca2738`. The maintainer approval of the matching RFC-0100 and RFC-0101 text is recorded in `44ef9fa`.

The lifecycle word lives in `lifecycle.rs`. Loom model-checks it in CI: close racing one admission, and two closes racing the last unit. Each scenario asserts that exactly one side selects cleanup and that no unit begins after close. See [lifecycle-loom.md](testing/lifecycle-loom.md). This covers the atomic protocol only, not the whole runtime, Tokio scheduling, or local cleanup code.
