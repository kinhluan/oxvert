# OxVert Architecture

**Status:** Implementation snapshot. ResourceScope implementation is underway against accepted RFC-0202. This page describes current code; accepted contracts remain in RFCs. It does not declare M1 complete or report performance results.

## Implemented boundary

`oxvert` is the application facade. `oxvert-core` implements reactor startup, context dispatch, bounded task admission, context-local access and close, panic handling around polls/callbacks, shutdown, and ResourceScope ownership. `oxvert-eventbus` remains a placeholder. Verticles, deployment, worker pools, timers, networking, and distributed messaging are future work.

```mermaid
flowchart TD
    App[Application / oxvert facade] --> Owner[Runtime owner on creating thread]
    App --> Handle[SubmitHandle / ContextSend]
    Handle --> Admission[Per-reactor admission queue and permits]
    Admission --> LocalSet[Tokio LocalSet on dedicated reactor thread]
    LocalSet --> Unit[Unit wrapper around callback or future]
    Unit --> Context[Current context and local state]
    Context --> Scope[ResourceScope tree]
    Scope --> Cleanup[Cancel tasks / close hooks]
    Owner --> Stop[Stop admission / drain or cancel / join]
    Stop --> LocalSet
```

Crate edges: `oxvert` → `oxvert-core`, `oxvert` → `oxvert-eventbus`, and `oxvert-eventbus` → `oxvert-core`. Core depends on Tokio with `rt`, `sync`, and `time`. Networking and clustering are not core dependencies. See [RFC-0003](rfc/0003-architecture-module-boundaries.md).

## Code map

| File | Current responsibility |
|---|---|
| [runtime.rs](../crates/oxvert-core/src/runtime.rs) | Builder, reactor threads, startup rollback, owner and submit handle, LocalSet lifetime |
| [schedule.rs](../crates/oxvert-core/src/schedule.rs) | Per-context state, admission, permits, task wrapper, close cleanup, shutdown coordination |
| [resource.rs](../crates/oxvert-core/src/resource.rs) | Scope tree, bounded registration, task cancellation, hook execution, deadlines and close reports |
| [scope_lifecycle.rs](../crates/oxvert-core/src/scope_lifecycle.rs) | Atomic scope registration/close linearization and Loom model |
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

Runtime reports live in one runtime-owned bounded queue, independent of context lifetime. It retains panic reports and implicit/context-close scope outcomes in recording order. Builder::report_capacity sets total capacity (default 256); the compatibility method `panic_report_capacity` sets the same capacity. Overflow evicts the oldest report and increments `dropped_reports`; panic-only snapshots and drain methods remain available.

## Resource scopes

Each runtime root scope owns a new context; child scopes share their parent's context. A scope bounds live task, child, and hook entries. Close runs child scopes in reverse creation order, waits for their outcomes, cancels owned tasks and waits until their futures have been dropped, then awaits close hooks in LIFO order. Task and hook destructors run with the scope context current. Hook failures are returned in a cloneable outcome; implicit close results and hooks skipped during context teardown enter the runtime report queue.

The first close fixes the cleanup deadline. A caller may stop waiting with `TimedOut`; cleanup can continue. A hook that does not return from its current poll blocks that reactor. A waiter observes `RuntimeError::Failed` if its reactor fails before the scope outcome is finalized. Runtime shutdown still does not close root scopes; the proposed RFC-0100 amendment remains separate. See [RFC-0202](rfc/0202-resource-ownership.md).

Local state uses checked RefCell borrowing on the reactor. Access requires the current context id; nested borrowing returns LocalsBusy. The entire reactor's local-map collection is borrowed during with_locals, so this is not independent per-map borrowing.

## Context close and cleanup

Dropping one of several handles does not close the context. When the last handle and last admitted unit disappear, orphan locals are queued for removal on their reactor. Locals that retain their own context handle form an ownership cycle and still require explicit close. Explicit close rejects new submissions and lets previously admitted work finish. A Pending task can therefore delay close indefinitely. Once the last tracked task body has been dropped, its context map is removed on the owning reactor. Cross-runtime close requests enqueue cleanup on that owning runtime.

Shutdown stops admission and allows work until the caller's deadline. A timeout stops waiting and signals cancellation; it is not proof of thread exit. StoppedWithFailures means every reactor has exited but at least one reactor failed; repeated join returns the same outcome. Failed remains a submission error for a dead reactor. Join waits for exit. Owner Drop requests immediate stop if needed, then joins without a deadline. A surviving submit handle does not keep the reactor running. Tasks are dropped before remaining local maps; both run on the reactor thread. Drop cannot force a non-returning user poll/destructor to stop.

Poll, callback, and task-destructor panics are caught in `run_in_context`, reported, and the previous current context is restored. The unit still ends. A panic while dropping the panic payload is caught on that path and reported as well. A panic while dropping a context-local value is caught during close and shutdown cleanup, reported on that context, and the other values in the map still drop. The reactor keeps running. Local destructors run with their owner context current, restore the previous context afterwards, and cannot recreate locals or submit to the context being cleaned. A panic that still escapes the reactor thread marks that reactor failed. Later submissions for its contexts return `Failed`; once all threads exit, shutdown/join reports `StoppedWithFailures`. Abort builds terminate the process. A destructor that never returns still blocks the reactor. Panic isolation is not a blanket guarantee for all user code.

The destructor-panic gap in the [architecture review](reviews/2026-12-10-current-architecture-review.md) was fixed in `12b297f`. `FinishUnit` and `RestoreCurrent` run when the future destructor panics. The review text stays as it was written; its Disposition section records the fix.

## Build and verification

Cargo owns Cargo.lock and remains the compatibility path. Bazel/Bzlmod/rules_rust builds and tests the three crates beside Cargo, with a separate generated dependency lock. `rust-toolchain.toml` and `MODULE.bazel` pin Rust 1.99.1. The boundary checker reads Cargo metadata and the three `BUILD.bazel` files. Bazel covers the facade integration test and the runtime example. Remote cache and remote execution are not configured. See [RFC-0003](rfc/0003-architecture-module-boundaries.md) for the current build direction.

At this snapshot, Cargo passes 74 core tests, two facade integration tests, and one package-name test in each other crate. Format, Clippy, stress tests, and the boundary checker pass; the checker has 33 tests. Loom runs three context and scope lifecycle models. These counts describe this revision, not future coverage or performance. Benchmark methodology is [RFC-0600](rfc/0600-benchmark-methodology.md), currently Accepted; no new baseline results are claimed.

## Known limits and next decisions

- Admission is bounded per reactor and panic reports have an entry-count limit. Payload sizes, context creation, locals and ownership cycles still need workload-specific memory budgets. No total-byte memory bound is claimed.
- Public ids are numeric and runtime-local. Typed identity wrappers may reduce misuse; avoid changing the public API without a concrete use case.
- Cancellation handles, worker pools, and lifecycle/deployment remain unimplemented. The proposed deployment design, with ownership, deploy, and undeploy diagrams, is in Draft [RFC-0201](rfc/0201-deployment-engine.md); it describes no code. Context close and runtime shutdown remain distinct from explicit ResourceScope close.
- No measured evidence yet establishes low RAM/CPU, startup targets, or throughput superiority. Keep features minimal and measure before adding macros, unsafe code, pooling, or further abstractions.
- RFC-0100's Tokio `time` feature correction and RFC-0600's matching feature statement have review records for commit `f6f3a68` (PR #15). RFC-0202's reactor-failure outcome correction has a separate review record for commit `dd2cc2e` (issue #17). The complete ResourceScope implementation review found the listed conformance contract satisfied and recommends `Implemented`; RFC-0202 remains `Accepted` until the project defines how to record that transition. See [the implementation review](reviews/2026-12-15-rfc-0202-implementation-review.md). On 2026-12-17 the maintainer accepted the remaining RFC-0100 and RFC-0202 corrections at `cbfd6bd` (issue #28): provisional defaults, internal `create_deployment_context`, decision 7, and `!Send` scope registration. `create_deployment_context` and the `!Send` registration are not implemented yet. Runtime shutdown still does not close root scopes; that remains a separate RFC-0100 amendment.

RFC-0600 is Accepted. The first record, [2026-12-13 macOS M1](benchmarks/results/2026-12-13-m0-runtime-macos-m1.md), sets an idle RSS baseline; its idle CPU record is incomplete and its timing metrics are informative only. A timing baseline needs a Linux machine with CPU pinning and a fixed frequency governor. Broader toolkit features follow that foundation. The core is not complete.

## License

Project license: [Apache-2.0](../LICENSE), approved by the project owner. Third-party code retains its own obligations.

## Lifecycle correction

The atomic lifecycle word, runtime-owned report queue, orphan-local cleanup, local destructor context and StoppedWithFailures outcome landed in `0ca2738`. The maintainer approval of the matching RFC-0100 and RFC-0101 text is recorded in `44ef9fa`.

The context lifecycle word lives in `lifecycle.rs`; scope registration and close use `scope_lifecycle.rs`. Loom model-checks both protocols in CI. These models cover atomic ordering only, not Tokio scheduling or the full cleanup sequence. See [lifecycle-loom.md](testing/lifecycle-loom.md).
