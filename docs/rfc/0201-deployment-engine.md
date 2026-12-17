# RFC-0201 — Deployment Engine

- Status: Draft
- Authors: @kinhluan
- Created: 2026-12-16
- Depends on: 0003, 0100, 0101, 0200, 0202
- Tracking issue:
- Upstream reference (tag/commit/path): Vert.x 5.2.4 pin in [vertx-pin.md](../upstream/vertx-pin.md). Observations: [m0-contracts.md](../upstream/m0-contracts.md), Deployment lifecycle and Cleanup.

## Summary

This proposal defines how OxVert creates, publishes, and undeploys Verticle instances. A deployment owns one Verticle instance and a `ResourceScope` node; child deployments form an ownership tree. Startup is transactional: an active deployment is published only after start succeeds and its parent has accepted it. Undeploy stops new children, undeploys children in reverse order, calls the Verticle stop hook, closes its scope, then releases the instance.

This RFC is Draft. It does not change runtime shutdown; automatic root-scope closure remains a separate RFC-0100 amendment.

## Motivation

RFC-0202 provides resource ownership but does not define deployment ids, startup publication, parent-child deployment races, or rollback. The concept requires failed startup to roll back partial resources, child deployments to stop before parents, and concurrent deploy/undeploy to have deterministic outcomes.

## Goals and non-goals

Goals:

- Give each live deployment a stable id and one lifecycle state machine.
- Own each Verticle instance and scope node from construction through cleanup.
- Make a deployment visible only after successful start and parent adoption.
- Define rollback if factory creation or start fails.
- Make undeploy idempotent and safe under concurrent callers.
- Close child deployments before the parent Verticle and its scope.
- Keep failures observable while continuing best-effort cleanup.

Non-goals:

- Runtime root-scope shutdown policy; see RFC-0100 amendment and RFD-0001.
- Restart, health checks, supervision, hot redeploy, or cross-reactor deployment trees (RFC-0204).
- Multiple Verticle instances per deployment in M1.
- Service discovery, cluster deployment, worker pools, and event bus.

## Upstream behavior and compatibility

The pinned Vert.x 5.2.4 deployment manager records deployments while they are in progress, invokes start, publishes on success, and rolls back on failure. If a parent refuses a child after its start has succeeded, Vert.x undeploys the orphan and fails the deployment. Rollback undeploys children before cleanup. Normal undeploy closes children before the Verticle and cleanup. These observations and source locations (`DefaultDeploymentManager.java:126-158`, `166-195`, `202-232`) are recorded in [m0-contracts.md](../upstream/m0-contracts.md).

| Aspect | Vert.x 5.2.4 observation | OxVert proposal | Intent |
|---|---|---|---|
| Deployment lifecycle | Internal `DEPLOYED`, `UNDEPLOYING`, `UNDEPLOYED` states | Explicit `Created`, `Starting`, `Active`, `Undeploying`, terminal outcomes | Make transitions and failures reviewable |
| Parent race | A started child rejected by a closing parent is undeployed as an orphan and deploy fails | Reserve child ownership before start; do not start if the parent is already closing | Avoid starting work that cannot be adopted |
| Rollback | Children undeployed first; cleanup runs only after child rollback succeeds | Always attempt child, stop, and scope cleanup; collect all failures | Preserve cleanup effort and report partial failure |
| Repeated undeploy | An already undeployed deployment is refused by the manager | Repeated callers join the same cleanup and observe its outcome | Idempotent asynchronous API |

The proposal intentionally changes when child ownership is reserved and how cleanup failures are collected. It does not claim these are Vert.x behaviors.

## Proposed design

### Deployment record

The manager tracks each live deployment by a runtime-local `DeploymentId`. A record owns:

- the Verticle instance and its deployment context;
- its scope node (`ResourceScope`);
- an optional parent deployment id and ordered child deployment ids;
- a state and the shared in-progress start/undeploy result.

The registry contains only live or transitioning deployments. Completed deployments are removed after their terminal result has been published to current waiters. IDs are not global across runtimes and are not reused while live.

### Deploy

1. Validate the runtime is accepting new deployments.
2. If a parent is supplied, reserve a child scope from that parent's scope and reserve the child id in the parent's deployment record before invoking the factory. RFC-0202's registration/close linearization decides whether the parent accepted the child.
3. For a root deployment, create a context and root scope. For a child deployment, reuse the parent's context and create a child scope.
4. Allocate the deployment record in `Starting` and dispatch the factory and `Verticle::start` on the deployment context. The factory constructs the instance there; local instance state is not moved across threads.
5. On successful start, publish `Active`. A parent close that began after reservation owns the child and will undeploy it rather than reject it after start.
6. If reservation loses to parent close, return `Closed` without invoking the factory. On factory or start failure/panic, roll back any descendants and the scope, collect failures, remove the deployment record, and return a deployment error. Whether `stop` runs after failed start remains open in RFC-0200.

Starting deployments are tracked before user code runs, so parent undeploy can find in-progress child work. No caller receives an active deployment handle before start succeeds.

### Undeploy

The first undeploy call changes `Active` to `Undeploying`; concurrent calls join that same operation. The proposed cleanup order is:

1. Refuse new child deployments and other deployment-owned registrations.
2. Undeploy child deployments in reverse successful adoption order, continuing after a child failure.
3. Call the Verticle stop hook once, if start succeeded. The scope is still open at this point: tasks the Verticle registered keep running while `stop` runs, so `stop` can signal or drain them. They are cancelled in step 4.
4. Close the deployment scope node. It closes remaining child scopes, cancels owned tasks, and runs hooks under RFC-0202.
5. Drop the Verticle instance on its owning reactor and publish the terminal result.

The manager collects child, stop-hook, scope, and destructor failures. One failure does not skip later cleanup. If the reactor fails, waiters receive `RuntimeError::Failed` and no successful terminal result is invented.

### Deadlines and results

The first undeploy caller sets the cleanup deadline. Later callers may use different wait deadlines without moving cleanup's deadline, following RFC-0202. A wait timeout means that caller stopped waiting; undeploy may still be running. A later call joins the same operation.

An API sketch is:

```rust,ignore
let deployment = runtime.deploy(factory).await?;
let outcome = runtime.undeploy(deployment.id(), timeout).await?;
```

Exact result types are unresolved. They should preserve `RuntimeError::Failed`, distinguish caller wait timeout from completed cleanup with failures, and carry cloneable failure records.

## Public API and examples

No signature is committed. Runtime shutdown does not automatically close root scopes under this Draft; that requires the separate RFC-0100 amendment. The deployment manager must expose an explicit way to undeploy all deployments before the caller closes the runtime if it needs completed outcomes.

## Normative semantics and invariants

Proposed invariants:

- A deployment has one id, one Verticle instance, one scope node, and one context. Child deployments share their parent's context in M1.
- A child is reserved with its parent before factory/start code runs.
- `Active` is observable only after start succeeds.
- A deployment's stop and scope cleanup run at most once.
- Child deployments are undeployed in reverse adoption order before parent stop.
- Cleanup continues after child, stop, scope-hook, or destructor failures; all such failures remain observable.
- Repeated or concurrent undeploy calls do not rerun cleanup.
- A timed-out caller does not cancel or restart the shared cleanup operation.
- On reactor failure, the operation does not report successful completion.
- No deployment tree spans reactors in M1; descendants share their parent's context per RFC-0202.

## Concurrency, ownership and failure modes

Parent child reservation and parent close use RFC-0202's linearization rule. If reservation wins, the parent deployment manager owns and undeploys the child even if its start is pending. If parent close wins, the new deploy returns a typed `Closed` error before factory invocation. This avoids starting a child that cannot be adopted.

Start failure triggers rollback before any handle is returned. A panic follows RFC-0100's task panic isolation. A stop failure does not prevent scope close. A non-returning poll or destructor cannot be interrupted, as RFC-0100 and RFC-0202 specify.

An undeploy request for an unknown or already removed id, parent cancellation during `Starting`, and a runtime stop racing a root deploy need final error/result variants. The result must be deterministic and must not leak a live record.

## Resource limits and shutdown

Each deployment scope node uses `scope_capacity` from RFC-0202. The number of concurrent deployments is a separate limit and is not chosen here. Explicit undeploy must complete or return a wait timeout before the caller closes the runtime if it needs final outcomes. The pending automatic root-scope shutdown amendment may later change that sequence.

## Compile-time and runtime impact

Implementation belongs in `oxvert-core`. No new dependency is proposed. A deployment record, child-id list, and per-deployment scope add memory proportional to live deployments and owned resources. Measure deployment/undeploy latency and live-record memory under RFC-0600 before setting a deployment-count default.

## Security and observability

Deployment ids are runtime-local identifiers, not secrets or authorization tokens. Start, stop, and cleanup failures must be observable; the runtime must not log application error strings by default. Reports that outlive a caller use the bounded runtime report queue.

## Alternatives and trade-offs

- **Start first, then attach to parent.** Matches the observed Vert.x orphan path but runs user code for a child that may immediately be rejected. Rejected in this proposal in favor of pre-reservation.
- **Stop at first cleanup error.** Simpler result handling, but leaves later resources live. Rejected; cleanup proceeds and aggregates failures.
- **One global runtime deployment context.** Reduces context count but breaks per-deployment context affinity. Rejected for M1.
- **Restart on failure.** Useful for supervision but requires retry policy and failure budgets. Deferred to RFC-0204.

## Conformance tests and benchmarks

Required before this RFC can move to Implemented:

- `deploy_reserves_parent_before_factory`: a closing parent rejects deploy without invoking the factory.
- `deploy_publishes_only_after_start_succeeds`: no active id is observable during pending or failed start.
- `parent_close_owns_a_child_whose_start_is_pending`: a reserved child is cleaned up even if its parent begins undeploy during start.
- `start_failure_rolls_back_scope_and_removes_record`: partial resources close and the id is not left live.
- `children_undeploy_in_reverse_adoption_order`: all child cleanup precedes parent stop.
- `stop_failure_does_not_skip_scope_close`: cleanup continues and exposes both outcomes.
- `concurrent_undeploy_shares_one_operation`: one stop and one scope close occur; callers observe the same completed result when they wait long enough.
- `undeploy_timeout_does_not_restart_cleanup`: a later waiter joins the original operation.
- `reactor_failure_fails_deployment_waiters`: no successful undeploy result is fabricated after owner-reactor failure.
- `deploy_while_runtime_stopping_is_rejected`: no new factory runs after runtime admission stops.

Benchmarks (separate from conformance and not gates): deployment startup and undeploy latency for one deployment, then for a tree of N children; report failures and cleanup outcomes separately from timings.

## Migration / compatibility

No OxVert deployment API has been released. Vert.x source and behavioral compatibility are not goals. API stability is reserved for RFC-0605.

## Unresolved questions

- Should a child deployment share its parent's context (current draft, from RFC-0202 decision 3), or get its own context with the parent link kept here? See RFC-0200's alternatives.
- Should runtime shutdown automatically undeploy every root deployment? RFC-0202's proposed root-scope amendment does not yet answer deployment-manager ordering.
- Should failed startup invoke `stop`, or is root-scope rollback the only cleanup path?
- Should a `DeploymentId` be a monotonic `u64`, opaque newtype, or random identifier?
- What should unknown and already undeployed ids return?
- What exact result type preserves both cleanup failures and caller wait timeout?
- Is pre-reserving a parent child slot sufficient to avoid all start/undeploy races?
- What bounds concurrent deployments?

## Review record

None yet. RFC-0000 acceptance is required before implementation depends on this contract.

## References

- [RFC-0200: Verticle Model](0200-verticle-model.md)
- [RFC-0202: Resource Ownership](0202-resource-ownership.md)
- [RFC-0100: Multi-Reactor Runtime](0100-multi-reactor-runtime.md)
- [RFC-0101: Context Execution Semantics](0101-context-execution-semantics.md)
- [Vert.x 5.2.4 deployment lifecycle observations](../upstream/m0-contracts.md#deployment-lifecycle)
- [Vert.x 5.2.4 resource ownership](../upstream/m1-resource-ownership.md)
- [Vert.x 5.2.4 pin](../upstream/vertx-pin.md)
