# RFC-0200 — Verticle Model

- Status: Draft
- Authors: @kinhluan
- Created: 2026-12-16
- Depends on: 0003, 0100, 0101, 0202
- Tracking issue:
- Upstream reference (tag/commit/path): Vert.x 5.2.4 pin in [vertx-pin.md](../upstream/vertx-pin.md). Observations: [m0-contracts.md](../upstream/m0-contracts.md), Deployment lifecycle.

## Summary

This proposal defines the application component instance managed by a deployment. A Verticle has asynchronous start and stop hooks, runs on one OxVert context, and receives a `ResourceScope` for work and resources it owns. RFC-0201 owns deployment ids, parent-child deployments, concurrent deploy/undeploy, and rollback orchestration.

The type sketches below are discussion aids, not a stable API. No code may rely on this RFC until it is accepted.

## Motivation

M1 includes a deployable application unit. Runtime and context alone do not define how application startup, shutdown, and owned resources fit together. Vert.x exposes `init`, `start(Promise<Void>)`, and `stop(Promise<Void>)`; Rust needs an async contract that preserves context affinity and makes owned tasks and cleanup explicit.

## Goals and non-goals

Goals:

- Define one Verticle instance per deployment for the first implementation.
- Run start, stop, and instance-local async work on the deployment's context.
- Give each instance a `ResourceScope` that owns spawned tasks, child scopes, and close hooks.
- Make start and stop failures observable to the deployment manager.
- Deliver the factory to the reactor, construct the instance there, and keep its local state there.

Non-goals:

- Deployment ids, hierarchical deployment management, and atomic publication; RFC-0201 owns them.
- Multiple instances per deployment, clustering, restart, or supervision; these require later RFCs.
- Worker pools, timers, networking, and event-bus APIs.
- A stable trait-object or configuration API in this draft.

## Upstream behavior and compatibility

The pinned Vert.x 5.2.4 public `Verticle` contract has `init`, asynchronous `start(Promise<Void>)`, and asynchronous `stop(Promise<Void>)` (`vertx-core/src/main/java/io/vertx/core/Verticle.java:49-73`, recorded in [m0-contracts.md](../upstream/m0-contracts.md)). The note does not find a public lifecycle enum with `CREATED`, `STARTING`, `RUNNING`, `STOPPING`, `STOPPED`, and `FAILED`.

| Aspect | Vert.x 5.2.4 observation | OxVert proposal | Intent |
|---|---|---|---|
| Lifecycle hooks | `init`, `start(Promise)`, `stop(Promise)` | Async `start` and `stop`; factory constructs on the owner context | Keep async lifecycle; avoid a separate callback-promise API |
| Execution affinity | Deployment work runs through Vert.x contexts | One deployment context and one `ResourceScope` node | Make thread and resource ownership visible in Rust types |
| Child deployment context | Not recorded in the upstream notes. Whether each Vert.x deployment gets its own context must be confirmed against the pin before review | A child deployment shares its parent's context and reactor (RFC-0202 decision 3) | See "Child deployments share one reactor" below |
| Instance count | Vert.x deployments can have multiple instances | One instance per deployment in initial M1 | Keep M1 lifecycle rules small; revisit scaling later |
| Failure and rollback | Deployment manager rolls back failed starts | Deployment manager owns rollback in RFC-0201 | Keep deployment-tree logic out of the Verticle trait |

Compatibility with Java source APIs is not a goal (RFC-0002). These are proposed OxVert choices, not claims about Vert.x.

## Proposed design

### Instance and context

A deployment owns exactly one Verticle instance and one scope node. A root deployment creates a context and root `ResourceScope`; a child deployment creates a child scope from its parent's scope and shares the parent's context, as RFC-0202 specifies for M1. The instance and its start/stop futures are local to that context and may be `!Send`.

The deployment factory or closure must be transferable to the reactor. It constructs the instance only after it reaches that reactor. This prevents a local instance from being created on one thread and moved to another.

The Verticle receives a context and scope view for its whole lifetime. Work it starts must use that scope's registration APIs.

This depends on an API RFC-0202's implementation does not have yet. `ResourceScope::spawn` and `ResourceScope::on_close` currently require `Send` futures and closures (`crates/oxvert-core/src/resource.rs`), while this RFC lets the instance and its work be `!Send`. Before this RFC can be accepted, either RFC-0202 gains a context-local, `!Send` registration API (a known ResourceScope follow-up), or this RFC requires Verticle work registered on the scope to be `Send`. The draft assumes the former. The runtime does not infer ownership of detached work started through an unrelated executor. Configuration is supplied to or captured by the factory for this milestone; a general configuration model belongs to RFC-0205.

### Lifecycle

```text
Created → Starting → Running → Stopping → Stopped
              ↘ Failed      ↗ Failed
```

- The deployment manager constructs the instance on its context and calls `start` once.
- `start` returning success moves the instance to `Running`; only then may RFC-0201 publish the deployment as active.
- A start error or panic moves the instance to `Failed`. RFC-0201 rolls back owned work and resources and returns a deployment failure.
- Undeployment calls `stop` at most once for an instance whose start succeeded. A stop error or panic is recorded, but does not prevent the manager from closing the scope.
- `Stopped` means the stop hook and scope cleanup completed. A caller timeout is an outcome of its wait, not a Verticle lifecycle state.
- No automatic restart occurs in M1.

Whether `stop` should also be called after a failed `start` remains open. The safe default proposal is not to call it: resources acquired during a partial start must be registered with the scope and are cleaned up by rollback.

### API sketch

The exact ownership and error types remain open. A possible shape is:

```rust,ignore
pub trait Verticle: 'static {
    fn start(
        &mut self,
        context: VerticleContext,
    ) -> LocalFuture<'_, Result<(), VerticleError>>;

    fn stop(
        &mut self,
        context: VerticleContext,
    ) -> LocalFuture<'_, Result<(), VerticleError>>;
}

/// Defined in `oxvert-core`; no `futures` crate dependency.
pub type LocalFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;
```

The factory is sent to the owning reactor and invoked there. The resulting Verticle and futures do not need `Send`. `VerticleContext` provides context-bound operations and a scope handle; it does not expose the runtime owner.

## Public API and examples

No signature is committed. RFC-0201 will define how a factory and captured configuration enter `Runtime::deploy`.

## Normative semantics and invariants

Proposed for review:

- One deployment owns one Verticle instance, one scope node, and the context bound to that node. Child deployments share their parent's context in M1.
- Instance construction, `start`, `stop`, and local future polling happen on the owning context's reactor.
- A deployment is not visible as active until `start` succeeds.
- Start and stop hooks run at most once each. Stop runs only after successful start under the current proposal.
- A start or stop error is returned to the deployment manager; it is not swallowed.
- On start failure or panic, the deployment manager closes the owned scope and reports cleanup failures with the start failure.
- Dropping the instance happens on its owning reactor after stop or rollback and scope cleanup finish.
- A non-returning hook or destructor cannot be interrupted; deadline semantics come from RFC-0202 and RFC-0201.

## Concurrency, ownership and failure modes

The Verticle instance is never concurrently entered by two lifecycle hooks. Start and stop do not overlap. Tasks started through the scope may interleave at `.await` according to RFC-0101. A deployment transition first changes manager state, then dispatches the hook to the deployment context.

A panic is handled at the runtime's outermost poll boundary under RFC-0100. The manager must still attempt scope cleanup and make the failure visible. Reactor failure returns `RuntimeError::Failed`; it does not fabricate a successful stop.

## Resource limits and shutdown

The scope node is bounded by RFC-0202's `scope_capacity`. A Verticle cannot override runtime shutdown behavior. Whether runtime shutdown automatically closes root scopes remains the pending RFC-0100 amendment discussed in RFC-0202 and RFD-0001.

## Compile-time and runtime impact

The implementation belongs in `oxvert-core` under RFC-0003. It adds no required dependency. Factories cross the submission boundary; instance state and futures stay local to the reactor. The cost of one instance and scope node has not been measured.

## Security and observability

Start, stop, and cleanup failures must be visible in the deployment result or bounded runtime report queue. This RFC does not define logging, tracing spans, or metric names. Error strings may be application supplied; do not include secrets by default.

## Alternatives and trade-offs

- **Synchronous hooks.** Easier to call, but cannot await asynchronous setup or shutdown. Rejected for the default API.
- **Require `Send` instances and futures.** Easier to move between threads, but conflicts with context-local state and the M0 `!Send` model. Rejected for initial M1.
- **Multiple instances per deployment.** Useful for some workloads, but complicates deployment identity, context ownership, and partial failure. Deferred.
- **Child deployments share one reactor.** Binding a child deployment to a child scope inherits RFC-0202 decision 3: the whole deployment tree runs on one context and one reactor, so child Verticles never run in parallel with each other or with their parent. Spreading Verticles across reactors would then need separate root deployments. The alternative is to decouple the deployment tree from the scope tree: a child deployment gets a new context and root scope, and the deployment manager, not the scope tree, records the parent link and orders undeploy. That restores parallelism but makes cross-reactor undeploy ordering the manager's job, close to RFC-0204. This draft keeps the shared context; reviewers should decide this explicitly.
- **Call `stop` after a failed `start`.** Could allow user rollback, but risks double cleanup and unclear partially initialized state. Open for review; this draft proposes scope-only rollback.

## Conformance tests and benchmarks

Required before this RFC can move to Implemented:

- `verticle_factory_runs_on_the_deployment_context`: factory and instance observe the deployment's reactor/context.
- `verticle_start_is_async_and_runs_once`: start can yield and is called exactly once.
- `deployment_is_not_published_before_start_succeeds`: a failed or pending start is not observable as active.
- `verticle_stop_runs_once_after_successful_start`: stop runs once, after start, on the same context.
- `start_failure_rolls_back_the_root_scope`: registered tasks/resources are cleaned up and failures are reported.
- `stop_failure_does_not_skip_scope_cleanup`: cleanup still runs and both failures remain observable.
- `verticle_panic_is_reported_without_killing_the_reactor`: start/stop panic follows RFC-0100 isolation.
- `verticle_future_may_be_not_send`: a local future is accepted and is never moved across reactors.

No performance threshold is proposed. Startup/stop timing belongs in separate RFC-0600 workloads after the API is implemented.

## Migration / compatibility

There is no released Verticle API. The Java API is not source-compatible. API stability follows RFC-0605 once defined.

## Unresolved questions

- Should `stop` run when `start` has returned an error after partial initialization?
- Should the Verticle receive a `Context`, a `ResourceScope`, or a combined `VerticleContext`?
- Should child deployments share their parent's reactor (current draft), or get their own context with the parent link kept by the deployment manager?
- Does RFC-0202 gain a `!Send` registration API, or must scope-registered Verticle work be `Send`?
- Should the Rust trait be generic over the future type or use a boxed local future?
- How should a factory error be represented and combined with rollback failures?
- Is one instance per deployment sufficient for M1?

## Review record

None yet. RFC-0000 acceptance is required before implementation depends on this contract.

## References

- [RFC-0003: Architecture & Module Boundaries](0003-architecture-module-boundaries.md)
- [RFC-0100: Multi-Reactor Runtime](0100-multi-reactor-runtime.md)
- [RFC-0101: Context Execution Semantics](0101-context-execution-semantics.md)
- [RFC-0201: Deployment Engine](0201-deployment-engine.md)
- [RFC-0202: Resource Ownership](0202-resource-ownership.md)
- [Vert.x 5.2.4 deployment lifecycle observations](../upstream/m0-contracts.md#deployment-lifecycle)
- [Vert.x 5.2.4 pin](../upstream/vertx-pin.md)
