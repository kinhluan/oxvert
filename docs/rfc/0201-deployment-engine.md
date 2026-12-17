# RFC-0201 — Deployment Engine

- Status: Draft
- Authors: @kinhluan
- Created: 2026-12-16
- Depends on: 0003, 0100, 0101, 0200, 0202
- Tracking issue:
- Upstream reference (tag/commit/path): Vert.x 5.2.4 pin in [vertx-pin.md](../upstream/vertx-pin.md). Observations: [m0-contracts.md](../upstream/m0-contracts.md), Deployment lifecycle and Cleanup.

## Summary

This proposal defines how OxVert creates, publishes, and undeploys Verticle instances. A deployment owns one Verticle instance, its own context, and that context's root `ResourceScope`; the deployment manager keeps the parent-child links that form the deployment tree. Startup is transactional: an active deployment is published only after start succeeds and its parent has accepted it. Undeploy stops new children, undeploys children in reverse order, calls the Verticle stop hook, closes its scope, then releases the instance.

This RFC is Draft. It does not change runtime shutdown; automatic root-scope closure remains a separate RFC-0100 amendment.

## Motivation

RFC-0202 provides resource ownership but does not define deployment ids, startup publication, parent-child deployment races, or rollback. The concept requires failed startup to roll back partial resources, child deployments to stop before parents, and concurrent deploy/undeploy to have deterministic outcomes.

## Goals and non-goals

Goals:

- Give each live deployment a stable id and one lifecycle state machine.
- Own each Verticle instance, its context, and its root scope from construction through cleanup.
- Make a deployment visible only after successful start, and only under a parent that reserved it.
- Define rollback if factory creation or start fails.
- Make undeploy idempotent and safe under concurrent callers.
- Close child deployments before the parent Verticle and its scope.
- Keep failures observable while continuing best-effort cleanup.

Non-goals:

- Runtime root-scope shutdown policy; see RFC-0100 amendment and RFD-0001.
- Restart, health checks, supervision, or hot redeploy (RFC-0204).
- Multiple Verticle instances per deployment in M1.
- Service discovery, cluster deployment, worker pools, and event bus.

## Upstream behavior and compatibility

The pinned Vert.x 5.2.4 deployment manager records deployments while they are in progress, invokes start, publishes on success, and rolls back on failure. If a parent refuses a child after its start has succeeded, Vert.x undeploys the orphan and fails the deployment. Rollback undeploys children before cleanup. Normal undeploy closes children before the Verticle and cleanup. These observations and source locations (`DefaultDeploymentManager.java:126-158`, `166-195`, `202-232`) are recorded in [m0-contracts.md](../upstream/m0-contracts.md).

| Aspect | Vert.x 5.2.4 observation | OxVert proposal | Intent |
|---|---|---|---|
| Deployment context | Each instance gets a new context; the manager keeps the parent link in `DeploymentContextImpl` ([m0-contracts.md](../upstream/m0-contracts.md#deployment-contexts)) | Each deployment gets a new context and root scope; the manager keeps the parent link | Match the pin's ownership shape; keep scope trees within one context |
| Deployment lifecycle | Internal `DEPLOYED`, `UNDEPLOYING`, `UNDEPLOYED` states | Explicit `Created`, `Starting`, `Active`, `Undeploying`, terminal outcomes | Make transitions and failures reviewable |
| Parent race | A started child rejected by a closing parent is undeployed as an orphan and deploy fails | Reserve child ownership before start; do not start if the parent is already closing | Avoid starting work that cannot be adopted |
| Rollback | Children undeployed first; cleanup runs only after child rollback succeeds | Always attempt child, stop, and scope cleanup; collect all failures | Preserve cleanup effort and report partial failure |
| Repeated undeploy | An already undeployed deployment is refused by the manager | Repeated callers join the same cleanup and observe its outcome | Idempotent asynchronous API |

The proposal intentionally changes when child ownership is reserved and how cleanup failures are collected. It does not claim these are Vert.x behaviors.

## Proposed design

### Ownership

The deployment tree and the scope trees are separate structures. The manager owns the deployment tree, which may span reactors. Each deployment owns one context and that context's root scope; a scope tree never leaves its context.

```mermaid
flowchart LR
    subgraph Manager[Deployment manager]
        DA[Deployment A] --> DB[Deployment B]
        DA --> DC[Deployment C]
    end
    subgraph R0[Reactor 0]
        CA[Context A] --> SA[Root scope A]
        SA --> SA1[Child scope]
        CC[Context C] --> SC[Root scope C]
    end
    subgraph R1[Reactor 1]
        CB[Context B] --> SB[Root scope B]
    end
    DA -. owns .-> CA
    DB -. owns .-> CB
    DC -. owns .-> CC
```

Solid arrows inside the manager are parent-child deployment links. Solid arrows inside a reactor are RFC-0202 scope links, which stay within one context. Dotted arrows are ownership. Round-robin assignment may put a child on its parent's reactor, as C is here, but never in its parent's context.

### Deployment record

The manager tracks each live deployment by a runtime-local `DeploymentId`. A record owns:

- the Verticle instance;
- its own context and that context's root `ResourceScope`;
- an optional parent deployment id and ordered child deployment ids;
- a state and the shared in-progress start/undeploy result.

The registry contains only live or transitioning deployments. Completed deployments are removed after their terminal result has been published to current waiters. IDs are not global across runtimes and are not reused while live.

### Deploy

1. Validate the runtime is accepting new deployments.
2. Create the child's deployment record in `Starting` and, if a parent is supplied, add the child id to the parent's record, as one step under the manager's lock on the parent record. That step and the parent's change to `Undeploying` are ordered by that lock: one happens first. A parent that finds a reserved child id therefore always finds its record.
3. Create a new context and its root scope through `create_deployment_context`, an internal runtime entry point that always assigns round-robin across reactors, whatever thread calls deploy. The public `create_context` keeps RFC-0100's rule: a context created on a reactor stays on that reactor. Under that rule every child deployed from inside a Verticle would land on its parent's reactor. Round-robin matches the pin, whose context builder takes `next()` from the event-loop group. RFC-0100's pending correction adds this entry point; until it is accepted, this step is not implementable. A child deployment does not use its parent's context or a child scope of its parent's scope; RFC-0202 binds a child scope to its parent's context.
4. Dispatch the factory and `Verticle::start` on the deployment context. The factory constructs the instance there; local instance state is not moved across threads.
5. On successful start, publish `Active`. A parent undeploy that began after step 2 owns the child and undeploys it rather than reject it after start.
6. If step 2 loses to the parent's change to `Undeploying`, return `Closed` without invoking the factory. On factory or start failure or panic, roll back the scope, the instance and the context in the undeploy order below, collect failures, remove the deployment record and its id from the parent, and return a deployment error. `stop` is not called after a failed start, RFC-0200's proposed default; that question stays open there.

Starting deployments are tracked before user code runs, so parent undeploy can find in-progress child work. No caller receives an active deployment handle before start succeeds.

```mermaid
sequenceDiagram
    participant Caller
    participant M as Manager
    participant P as Parent record
    participant RC as Child's reactor
    Caller->>M: deploy(factory, parent)
    M->>P: reserve child id (under parent record lock)
    alt parent already Undeploying
        P-->>M: refused
        M-->>Caller: Err(Closed), factory never runs
    else reserved
        M->>M: create context (round-robin) and root scope, record Starting
        M->>RC: send factory
        RC->>RC: construct Verticle, await start()
        alt start succeeds
            RC-->>M: Ok
            M->>M: publish Active
            M-->>Caller: deployment handle
        else start fails or panics
            RC-->>M: failure
            M->>RC: roll back: close root scope, drop instance, close context (no stop)
            M->>P: remove reserved child id
            M-->>Caller: deployment error with cleanup failures
        end
    end
```

If the parent begins undeploy after step 2 but before `start` returns, the parent owns the child. The child's undeploy waits for `start` to settle, but only until the cleanup deadline. At the deadline the pending `start` future is dropped on the child's reactor, `stop` is not called, the child's root scope and context are rolled back, and the failure `StartCancelledAtDeadline` is recorded. The parent then continues. A `start` that never returns `Ready` therefore cannot hold the parent's undeploy past its deadline; only a poll that does not return can, as RFC-0100 and RFC-0202 already state.

### Undeploy

The first undeploy call changes `Active` to `Undeploying`; concurrent calls join that same operation. The proposed cleanup order is:

1. Refuse new child deployments. This is the manager's own state and needs nothing from RFC-0202. Registrations on the deployment's root scope are not refused here: the scope stays open, and any handle, including a `ResourceScopeSend` issued earlier, may still register tasks and hooks until step 4 closes the scope. RFC-0202's registration/close linearization decides whether each such registration is cleaned up by that close or refused by it. `stop` may rely on this, for example to spawn a task that drains work.
2. Undeploy every child in the parent's record, including children still `Starting`, in reverse order of reservation, continuing after a child failure. Children may run on other reactors. The parent's undeploy waits for each child's undeploy outcome through that child's shared result; it does not run the child's cleanup on the parent's reactor. If a child's reactor fails, that child's outcome is `Abandoned`: see "Child reactor failure" below.
3. Call the Verticle stop hook once, if start succeeded. The scope is still open at this point: tasks the Verticle registered keep running while `stop` runs, so `stop` can signal or drain them. They are cancelled in step 4. `stop` is bounded by the cleanup deadline: if it has not returned `Ready` by then, its future is dropped on the owning reactor, `StopCancelledAtDeadline` is recorded, and step 4 starts with the scope already in forced mode. If the deadline has already passed when step 3 is reached, `stop` is not called and `StopSkippedAtDeadline` is recorded.
4. Close the deployment's root scope. It closes the Verticle's own child scopes, cancels owned tasks, and runs hooks under RFC-0202.
5. Drop the Verticle instance on its owning reactor, while its context is still open, so that its destructor can still use the context.
6. Close the deployment's context and publish the terminal result.

The order is the same for undeploy and for rollback after a failed start: children, `stop` (only after a successful start), root scope, instance, context.

The manager collects child, stop-hook, scope, and destructor failures. One failure does not skip later cleanup. If the reactor fails, waiters receive `RuntimeError::Failed` and no successful terminal result is invented.

```mermaid
sequenceDiagram
    participant Caller
    participant M as Manager
    participant RC as Child reactors
    participant RP as Parent's reactor
    Caller->>M: undeploy(parent, timeout)
    M->>M: Active to Undeploying (later callers join)
    M->>M: refuse new child reservations
    loop each reserved child (incl. Starting), reverse reservation order
        M->>RC: undeploy child (same sequence, recursively)
        alt child completes
            RC-->>M: child outcome, failures recorded
        else child still Starting at the cleanup deadline
            RC-->>M: start dropped, rolled back, StartCancelledAtDeadline
        else child's reactor fails
            RC-->>M: Abandoned, recorded
        end
    end
    alt before cleanup deadline
        M->>RP: await stop() (scope still open, tasks still run)
        RP-->>M: stop result, or StopCancelledAtDeadline
    else deadline already passed
        M->>M: StopSkippedAtDeadline
    end
    M->>RP: close root scope (cancel tasks, LIFO hooks)
    RP-->>M: scope outcome
    M->>RP: drop instance (context still open)
    M->>RP: close context
    M-->>Caller: outcome with all failures
```

A caller whose wait deadline passes receives a timeout and the sequence continues. A later `undeploy` joins the same sequence.

### Child reactor failure

A child's root scope, context, and Verticle instance are bound to the child's reactor. When that reactor fails, RFC-0202 leaves the scope without a final outcome, and nothing on another reactor can run the child's hooks, drop its tasks, or drop its instance. The manager does not pretend otherwise:

- The child's outcome is `Abandoned`. It records that the child's resources were not reclaimed by OxVert and lists what was still owned when the failure was observed: the number of live tasks and pending hooks in its scope, and whether `stop` had run.
- The child's record leaves the parent's child list, so the parent can continue. The child id is not reused while the runtime lives.
- The parent's terminal outcome contains the `Abandoned` child. A parent whose children were abandoned does not report clean completion.
- What a failed reactor's memory and threads do afterwards is RFC-0100's reactor-failure rule, not this RFC's.

### Deadlines and results

#### Deadlines in a deployment tree

Deadlines are absolute instants, and each deployment's cleanup deadline is fixed by the first undeploy that reaches it, as RFC-0202 fixes a scope's.

- When a parent's undeploy starts a child's undeploy, it passes its own absolute cleanup deadline. The child uses it as its cleanup deadline.
- If the child's undeploy is already running, started earlier by another caller, its cleanup deadline stays as it was. The parent joins that operation and waits for its outcome. A parent does not move a child's deadline in either direction.
- The parent's stop hook runs only after every child's outcome is known. If that happens after the parent's own cleanup deadline, the parent's `stop` is not called (`StopSkippedAtDeadline`) and its scope is closed in forced mode at once.
- A parent's cleanup therefore ends no later than the latest cleanup deadline in its subtree, plus the time of any poll or destructor that does not return, which no deadline can interrupt.
- A caller's wait deadline is separate from all of this. A caller whose wait ends first receives a wait timeout, and the cleanup continues. A wait timeout is not a cleanup outcome and is never recorded as one.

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

- A deployment has one id, one Verticle instance, one context, and that context's root scope. A child deployment never shares its parent's context.
- A child is reserved with its parent before factory/start code runs.
- `Active` is observable only after start succeeds.
- A deployment's stop and scope cleanup run at most once.
- Every reserved child, including one still `Starting`, is undeployed in reverse reservation order before parent stop.
- Cleanup continues after child, stop, scope-hook, or destructor failures; all such failures remain observable.
- Repeated or concurrent undeploy calls do not rerun cleanup.
- A timed-out caller does not cancel or restart the shared cleanup operation.
- On reactor failure, the operation does not report successful completion.
- A deployment tree may span reactors. The manager orders undeploy across them: every child's undeploy outcome is known before the parent's stop hook runs.

## Concurrency, ownership and failure modes

Child reservation and the parent's change to `Undeploying` are serialized by the manager's lock on the parent record. If reservation wins, the parent deployment manager owns and undeploys the child even if its start is pending. If parent close wins, the new deploy returns a typed `Closed` error before factory invocation. This avoids starting a child that cannot be adopted.

Start failure triggers rollback before any handle is returned. A panic follows RFC-0100's task panic isolation. A stop failure does not prevent scope close. A non-returning poll or destructor cannot be interrupted, as RFC-0100 and RFC-0202 specify.

An undeploy request for an unknown or already removed id, parent cancellation during `Starting`, and a runtime stop racing a root deploy need final error/result variants. The result must be deterministic and must not leak a live record.

## Resource limits and shutdown

Each deployment's root scope uses `scope_capacity` from RFC-0202. The number of concurrent deployments is a separate limit and is not chosen here. Explicit undeploy must complete or return a wait timeout before the caller closes the runtime if it needs final outcomes. The pending automatic root-scope shutdown amendment may later change that sequence.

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
- `children_undeploy_in_reverse_reservation_order`: every reserved child, including one still `Starting`, is undeployed before parent stop, in reverse order of reservation.
- `reserved_child_always_has_a_record`: a parent undeploy racing a child deploy finds either no reservation or a `Starting` record, never an id without a record.
- `pending_child_start_is_dropped_at_the_cleanup_deadline`: a child whose `start` never completes is rolled back at the parent's cleanup deadline with `StartCancelledAtDeadline`; `stop` is not called; the parent completes.
- `pending_stop_is_dropped_at_cleanup_deadline`: a `stop` that never completes is dropped on the owning reactor at the cleanup deadline; `StopCancelledAtDeadline` is recorded and the scope closes in forced mode.
- `parent_joins_a_child_undeploy_already_running`: a child already undeploying with a later deadline keeps that deadline; the parent waits for its outcome, then skips its own `stop` if its deadline has passed.
- `child_inherits_the_parent_cleanup_deadline`: a child whose undeploy is started by its parent uses the parent's absolute deadline.
- `old_send_handle_can_register_until_scope_close`: during `stop`, a `ResourceScopeSend` issued before undeploy can still register a task, which is cancelled at scope close.
- `instance_is_dropped_before_its_context_closes`: the Verticle's destructor observes its context as current and open.
- `child_deployment_gets_its_own_context`: a child deployment's context id differs from its parent's, and its root scope is not a child scope of the parent's scope.
- `parent_undeploy_waits_for_children_on_other_reactors`: with a child on another reactor, the parent's stop hook runs only after the child's undeploy outcome is known.
- `child_reactor_failure_is_reported_as_abandoned`: a child's reactor fails during undeploy; the parent records the child as `Abandoned` with what it still owned, still runs its own stop, scope close, instance drop and context close, and does not report clean completion.
- `stop_failure_does_not_skip_scope_close`: cleanup continues and exposes both outcomes.
- `concurrent_undeploy_shares_one_operation`: one stop and one scope close occur; callers observe the same completed result when they wait long enough.
- `undeploy_timeout_does_not_restart_cleanup`: a later waiter joins the original operation.
- `reactor_failure_fails_deployment_waiters`: no successful undeploy result is fabricated after owner-reactor failure.
- `deploy_while_runtime_stopping_is_rejected`: no new factory runs after runtime admission stops.

Benchmarks (separate from conformance and not gates): deployment startup and undeploy latency for one deployment, then for a tree of N children; report failures and cleanup outcomes separately from timings.

## Migration / compatibility

No OxVert deployment API has been released. Vert.x source and behavioral compatibility are not goals. API stability is reserved for RFC-0605.

## Unresolved questions

- Should a later deploy option let the caller ask for the current reactor instead of round-robin? Not in M1.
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
