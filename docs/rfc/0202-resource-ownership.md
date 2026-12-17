# RFC-0202 — Resource Ownership

- Status: Accepted
- Authors: @kinhluan
- Created: 2026-12-14
- Updated: 2026-12-15 (reactor failure during close)
- Depends on: 0003, 0100, 0101
- Tracking issue:
- Upstream reference (tag/commit/path): Vert.x `5.2.4`, `52484be1a68f5edf858809e093ef98453af434e5`, `vertx-core/src/main/java/io/vertx/core/internal/CloseFuture.java` and `CloseSequence.java`. Evidence: [m1-resource-ownership.md](../upstream/m1-resource-ownership.md).

## Summary

This RFC proposes `ResourceScope`, the owner of everything an application unit starts: tasks, child scopes, and asynchronous close hooks.

- A scope belongs to one context, and its cleanup runs on that context's reactor.
- Closing a scope runs one cleanup sequence in a fixed order:
  1. stop new registrations;
  2. close child scopes;
  3. cancel owned tasks;
  4. run close hooks in reverse registration order.
- The first close fixes a cleanup deadline. When the deadline passes, cleanup stops waiting on hooks and finishes in a forced mode.
- A caller's wait is separate from the cleanup itself. A caller whose own wait ends first gets `TimedOut`. That means only that the caller stopped waiting; cleanup has not necessarily finished. RFC-0100 makes the same distinction between `TimedOut` and `Stopped`.
- Every failure is reported as a cloneable `CloseFailure` record.

RFC-0200 (Verticle) and RFC-0201 (Deployment) will build undeploy on top of this. This RFC does not define verticles.

## Motivation

`Context::close` stops admission and cleans context-local state. It does not:

- cancel tasks that are already running;
- run asynchronous cleanup;
- define what a context's owned work is.

The concept (section 3.5, "Resource lifecycle") asks for:

- tracking of consumers, timers, child tasks and sockets;
- an undeploy that stops admission, cancels or drains work, closes resources, and reports failures;
- a defined order, deadlines, and idempotency;
- an answer for orphan tasks.

It also notes that Rust `Drop` cannot run asynchronous cleanup.

The roadmap requires cleanup to be designed before messaging (M2): "not retrofitted at M4". Every later resource type will register with a scope: an event bus consumer, a timer, a worker job, a socket. If the scope contract is wrong, each of those resource types inherits the error.

## Goals and non-goals

Goals:

- One owner per resource, and a tree of scopes.
- Refused registration after close starts.
- Deterministic close order, one cleanup deadline, idempotent close, and reported failures.
- Task cancellation defined in terms of Rust futures.
- Defined behavior for a dropped scope handle.
- A bounded number of tracked entries per scope.

Non-goals:

- Verticle and deployment state machines. They belong to RFC-0200 and RFC-0201.
- Drain, meaning a grace period in which tasks finish on their own before they are cancelled. Drain needs cooperative cancellation, which belongs to RFC-0107. M1 cancels without a grace period.
- Per-operation deadlines and cancellation tokens passed into user code (RFC-0107).
- Timers, workers, sockets and event bus consumers themselves. This RFC defines only how they register.
- Scopes that span reactors, and supervision and restart. Both belong to RFC-0204 (Supervision & Recovery).

## Upstream behavior and compatibility

Vert.x tracks ownership with `CloseFuture`. The observed behavior is recorded in [m1-resource-ownership.md](../upstream/m1-resource-ownership.md).

| Aspect | Vert.x 5.2.4 | This proposal | Reason |
|---|---|---|---|
| Registration after close | `add` returns `false` | Returns `RuntimeError::Closed` | Same semantics, with a Rust error type |
| One owner per child | `IllegalStateException` on a second owner | Enforced by construction: a child is created *from* its parent | No runtime check is needed |
| Repeated close | Returns the same future | Joins the same cleanup and gets the same final outcome | Same |
| Order of sibling hooks | Concurrent, in `HashMap` order | One at a time, in reverse registration order | Deterministic, mirrors Rust drop order, and is safe for dependent resources |
| Hook failure | Swallowed; the owner completes successfully | Recorded in the outcome | RFC-0001: failures are observable |
| Deadline | None | One cleanup deadline, plus a wait bound for each caller | RFC-0100 shutdown style |
| Running work | Each resource decides what to cancel | Owned tasks are cancelled by drop | Rust futures support this directly |
| Parent and child order | Deployment closes children first | Scope closes children first | Same |

Compatibility with code written for Vert.x is not a goal (RFC-0002). The table records each divergence on purpose.

## Proposed design

### Structure

A `ResourceScope` is a node in a tree.

- A **root scope** is created by the runtime together with a new context. The scope is bound to that context.
- A **child scope** is created from a parent and is bound to the parent's context.
- In M1 every scope in one tree shares one context and one reactor. A tree that spans reactors would need cleanup to cross reactors. That is a supervisor-style design for RFC-0204, not an extension of this one.

A scope owns three kinds of entries:

- **Tasks** started through the scope. Each task is a future spawned on the scope's context.
- **Child scopes.**
- **Close hooks.** A hook is an asynchronous closure. It runs at most once, when the scope closes.

A task that finishes on its own removes its entry. A child scope that closes removes its entry from the parent. A long-lived scope therefore does not grow with completed work.

### States

```text
Open ──first close()──▶ Closing ──cleanup sequence ends──▶ Closed
```

- `Open` becomes `Closing` exactly once. That change and registration share one linearization point, as RFC-0101's lifecycle word does for context admission.
  - A registration that succeeds before the change belongs to the scope and is cleaned up.
  - A registration after the change fails with `Closed`.
- `Closing` becomes `Closed` only when the cleanup sequence has ended, normally or in forced mode.
- `TimedOut` is not a state. It is what a caller receives when its own wait ends first. The scope can still be `Closing` at that moment.

### Cleanup sequence

The first `close` starts the cleanup sequence on the scope's context. The sequence has these steps:

1. **Stop admission.** The scope moves to `Closing`. New tasks, hooks and child scopes are refused.
2. **Close children.** Child scopes close in reverse creation order. Each child runs this same sequence under the parent's cleanup deadline. The parent waits for each child to reach `Closed`. The child's failures are added to the parent's outcome, tagged with the child's scope id.
3. **Cancel tasks.** M1 cancels without a grace period. Each owned task that has not finished is dropped on the reactor thread, between polls, with the scope's context current. Dropping a Rust future cancels it. A destructor that panics is caught and recorded.
4. **Run hooks.** Hooks run one at a time, in reverse registration order. Each one is awaited before the next starts. A hook that returns an error or panics is recorded, and the next hook still runs.
5. **Finish.** The scope moves to `Closed`, records its final outcome, detaches from its parent, and wakes every waiting caller.

Children close before the parent's own tasks and hooks, so a parent's hook may rely on its children being closed. Vert.x orders deployments the same way: children are undeployed first.

Tasks are cancelled before hooks run. A hook can therefore release a resource that a task was using, and the task will not touch it again.

### Deadlines: cleanup and wait

Two deadlines exist, and they are kept apart.

**The cleanup deadline** is set by the call that starts the cleanup: the first `close`, or runtime shutdown. Calls that come later do not move it. When it passes, cleanup switches to **forced mode**:

- A hook that is running is cancelled. The scope drops the hook's future the next time the reactor regains control from it, which is when its current poll returns. A poll that is in progress is never interrupted. The hook is recorded as `HookCancelledAtDeadline`.
- Hooks that have not started are not run. Each one is recorded as `HookSkippedAtDeadline`.
- Child scopes that are still closing switch to forced mode as well, because they share the deadline.
- Task cancellation (step 3) is a sequence of drops that does not wait on anything, so forced mode leaves it unchanged.

Forced mode ends the sequence as soon as the current poll returns. The scope then moves to `Closed`, with a `ClosedWithFailures` outcome that lists the cancelled and skipped entries.

A poll or destructor that never returns cannot be interrupted. RFC-0100 states the same limit for reactors. In that case the scope stays `Closing`, and only the callers' waits end.

**A caller's wait** is bounded by the deadline passed to that call. Each caller waits for the scope to reach `Closed`:

- If the scope reaches `Closed` first, the caller gets the final outcome.
- If the caller's own deadline passes first, the caller gets `TimedOut`, and cleanup continues. A later `close` waits again, on the same sequence, and gets the final outcome once the scope is `Closed`.

This is the split RFC-0100 makes for shutdown: a `TimedOut` caller has stopped waiting, and `TimedOut` is not proof that cleanup finished.

### Outcome

```rust
pub enum CloseOutcome {
    /// Cleanup ended and nothing failed.
    Closed,
    /// Cleanup ended. At least one entry failed, panicked, or was cancelled or
    /// skipped in forced mode.
    ClosedWithFailures(Vec<CloseFailure>),
    /// The caller's wait ended first. Cleanup may still be running.
    TimedOut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseFailure {
    pub scope_id: u64,
    pub kind: CloseFailureKind,
    /// Registration index of the hook or task, when the failure is about one entry.
    pub index: Option<usize>,
    /// The hook's error text or the panic message.
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseFailureKind {
    HookError,
    HookPanic,
    HookCancelledAtDeadline,
    HookSkippedAtDeadline,
    HookSkippedContextClosed,
    TaskDestructorPanic,
}
```

- The final outcome is recorded once, when the scope reaches `Closed`. Every caller that waits long enough gets a clone of that same value. Repeated `close` never runs a step twice.
- Hooks may return any error type that implements `Display`. The runtime converts the error into a `CloseFailure` record at the boundary. The public outcome holds no `Box<dyn Error>`, because the outcome must be cloneable and comparable when it is returned more than once.

### Dropping a scope handle

Rust cannot await inside `Drop`. Neither plain option is acceptable:

- leaking keeps tasks and hooks alive with no owner;
- dropping hooks without running them silently skips cleanup.

Instead, when the last handle of an open scope is dropped, the scope schedules its own close on its context, with no cleanup deadline. The final outcome of that implicit close goes to the runtime's report queue (the bounded queue from RFC-0101), marked as implicit. The class comment of Vert.x's `CloseFuture` describes the same idea: a close future can be closed "when the future is unreachable".

An application that needs a deadline or the outcome calls `close` explicitly.

### Relation to context close

A scope uses its context to run cleanup. If the context is closed while a scope on it is still `Open`:

- the scope's tasks are dropped during the context's own teardown;
- the scope's hooks do not run;
- each skipped hook is reported to the runtime's report queue as `HookSkippedContextClosed`.

This is a programming error. It is reported, not silently tolerated. RFC-0201 is expected to close a deployment's root scope before its context.

A scope that is already `Closing` is not cut short by a context close. Its cleanup units were already admitted, and RFC-0101 lets admitted units finish.

### Runtime shutdown (proposed amendment to RFC-0100)

Proposed: runtime shutdown closes every open root scope before it stops the reactors.

- Shutdown uses its own deadline as the scopes' cleanup deadline.
- If a hook has not finished when that deadline passes, the scopes enter forced mode, and shutdown may return `TimedOut` under RFC-0100's existing meaning.

This changes the shutdown contract of RFC-0100, which is Accepted. The change takes effect only after an RFC-0100 amendment is reviewed and accepted on its own. Until then, shutdown follows the context-close rule above: tasks are dropped, and skipped hooks are reported. No implementation may depend on shutdown closing scopes before that amendment is accepted.

### Bounds

A scope tracks at most `scope_capacity` live entries: tasks, hooks, and child scopes together.

- The initial default is 4096, configurable on `Builder`.
- A registration beyond the limit returns `RuntimeError::AdmissionFull`, the error the reactor queue uses.
- The limit counts entries in one scope. It is not a memory limit for the whole runtime, and it does not promise a RAM budget.
- The per-entry memory cost is measured (see Conformance tests) before the default is tuned.

The limit stops a scope that keeps registering hooks without closing from growing without bound. Completed tasks and closed children free their entries.

## Public API and examples

A sketch only. Names and bounds are decided at implementation review.

```rust
let runtime = Builder::new().build()?;
let scope = runtime.create_scope()?;          // new context plus root scope

let child = scope.child()?;                   // same context as the parent
scope.spawn(async { serve().await })?;        // owned task, cancelled on close
scope.on_close(|| async {                     // runs once on close, in LIFO order
    flush_buffers().await?;                   // any error type that implements Display
    Ok(())
})?;

// From a non-reactor thread: start cleanup with a 5 s cleanup deadline,
// and wait at most 5 s for it.
match scope.close_blocking(Duration::from_secs(5))? {
    CloseOutcome::Closed => {}
    CloseOutcome::ClosedWithFailures(failures) => report(&failures),
    CloseOutcome::TimedOut => { /* cleanup still running; close again to wait */ }
}
```

- `ResourceScope` is `!Send`, like `Context`. `ResourceScope::send()` returns a `Send` handle that can register `Send` tasks and close the scope from another thread.
- *(Pending correction.)* `ResourceScope::spawn_local(future)` and `ResourceScope::on_close_local(hook)` register a `!Send` task or close hook. Like `Context::spawn_local`, they succeed only when called on the reactor that owns the scope's context, and return `RuntimeError::NotOnReactor` elsewhere. A local entry follows the same admission, capacity, cleanup order, deadline and reporting rules as a `Send` entry. It is polled, run, and dropped only on the owning reactor, including when cleanup is forced, when a hook is skipped because the context closed, and when the reactor stops.
- *(Pending correction.)* Storage: the shared scope state holds the lifecycle word, the capacity, the `Send` entries, and, for each local entry, only its index. The local task or hook itself is stored in reactor-local storage on the owning reactor, keyed by scope id and index, the way context locals are. Both kinds take one index from the same counter and one slot of the same `scope_capacity`, so cleanup runs hooks in one LIFO order across both kinds and cancels tasks of both kinds before any hook. A step of cleanup that meets a local index runs on the owning reactor. `ResourceScopeSend` stays `Send` because it never holds a local value.
- `close` is asynchronous. Poll its returned future inside a Tokio runtime with time enabled; it completes on that caller runtime when the outcome is known. Synchronous callers use `close_blocking`.
- `close_blocking` blocks a thread that is not a reactor thread. On a reactor thread it returns `RuntimeError::OnReactor`, as `shutdown` does.

## Normative semantics and invariants

These apply once this RFC is accepted.

**Ownership**
- A scope is bound to exactly one context for its whole life. All of its cleanup runs on that context's reactor, with that context current.
- In M1, a child scope uses the same context as its parent.
- Every entry has exactly one owner scope. A child scope is created from its parent and cannot move.

**Close sequence**
- `Open` becomes `Closing` once. That change is the single linearization point between registration and close. A registration either comes before it and is cleaned up, or fails with `Closed`.
- The close order is:
  1. stop admission;
  2. close children, in reverse creation order;
  3. cancel tasks, without a grace period;
  4. run hooks, in reverse registration order, one at a time.
- A failed or panicking hook does not stop later hooks. Every failure is in the final outcome as a `CloseFailure`.

**Deadlines and outcome**
- The cleanup deadline is fixed by the call that starts cleanup, and later calls do not change it.
- When the cleanup deadline passes, forced mode applies:
  - the running hook is dropped when its current poll returns;
  - hooks that have not started are skipped;
  - both are recorded in the final outcome.
- `Closed` is reached only when the sequence ends. `TimedOut` means that the caller stopped waiting, and is never a scope state.
- The final outcome is recorded once, is cloneable, and is the same for every caller that receives it.

**Drop and context close**
- Dropping the last handle of an open scope schedules an implicit close with no cleanup deadline. Its final outcome goes to the runtime's report queue.
- Hooks of a scope that is still `Open` when its context closes do not run, and each one is reported.

**Bounds and shutdown**
- A scope's live entries never exceed `scope_capacity`. A registration beyond that fails with `AdmissionFull`.
- Shutdown does not close scopes until a separate amendment to RFC-0100 is accepted.

## Concurrency, ownership and failure modes

- **Registration racing close.** Registration and close go through one atomic state, so no registration can be accepted and then never cleaned up. A Loom model of this race, like the RFC-0101 lifecycle model, is a conformance requirement.
- **Close from another thread.** The `Send` handle submits the close as a unit on the scope's context. All entry bookkeeping stays on the reactor thread, so no lock is held across an await. Each waiting caller is woken by the scope's completion signal. The signal retains the final outcome, so a waiter that arrives after completion still observes it.
- **A hook that registers with its own scope.** The registration gets `Closed`, because the scope is already `Closing`.
- **A hook that closes its own scope.** Awaiting the scope's own completion inside one of its hooks would deadlock the sequence: the scope cannot reach `Closed` until the hook returns, and the hook would be waiting for `Closed`. The call returns `RuntimeError::ReentrantClose` immediately and does not wait. The hook is still running on the correct context. `WrongContext` stays reserved for a call whose context is not current.
- **A task that is polling when cancellation starts.** It is dropped after the current poll returns. A poll that never returns blocks the reactor, as it does today.
- **A panic in a task destructor or in a hook.** It is caught, recorded, and the sequence continues.
- **Reactor failure during close.** Waiting callers receive `RuntimeError::Failed` as soon as the reactor failure is observed. The scope never reaches `Closed` and has no final close outcome. `TimedOut` remains reserved for a caller whose wait deadline expires while cleanup may still be running; a later close can observe the final outcome only if the reactor remains alive and cleanup completes.

## Resource limits and shutdown

- `scope_capacity` bounds the tracked entries of one scope. The default is 4096, and it is configurable. It is not a runtime-wide memory limit.
- Runtime shutdown stays as RFC-0100 defines it until the amendment described above is accepted.
- Close holds no lock across an await, and keeps its bookkeeping on the reactor thread.

## Compile-time and runtime impact

- No new dependency. The code lives in `oxvert-core`, which RFC-0003 assigns `resource` to.
- Each owned task carries one entry in a scope-local table. Cancellation uses the abort handle that Tokio's `spawn_local` returns.
- A hook is a boxed closure and a boxed future, allocated only when the hook is registered.
- The scope table is touched only on the reactor thread, so the M0 dispatch path gains no atomic operation.

## Security and observability

- Every close sequence that completes has a final outcome. If the owning reactor fails before the sequence completes, waiting callers receive `RuntimeError::Failed` and the scope has no final outcome. Implicit closes and hooks skipped by a context close go to the runtime's bounded report queue, which counts overflow.
- Failure text is supplied by the application. The runtime does not log it.
- Each failure carries a scope id, so it can be traced to its owner.

## Alternatives and trade-offs

- **Concurrent hooks, as in Vert.x.** Faster when hooks are independent, but the order is undefined and dependent resources race. Rejected as the default. A hook that wants concurrency can join several futures itself.
- **Swallowing hook failures, as in Vert.x.** Simpler, but it hides leaks. Rejected under RFC-0001.
- **One deadline for both cleanup and the wait.** Simpler, but it either reports a cleanup as finished when it is not, or makes a late caller move the cleanup deadline. Rejected in favor of the split RFC-0100 already uses.
- **Dropping a running hook mid-poll.** Impossible in Rust without a separate thread. The hook is dropped at the next point the reactor regains control.
- **`Box<dyn Error>` in the public outcome.** It is not cloneable or comparable, so the same outcome could not be returned to several callers. Rejected in favor of `CloseFailure` records.
- **Making `Context::close` close its scopes.** It would make context close asynchronous and change an Accepted API. Deferred to RFC-0201, which owns deployment order.
- **A synchronous `Drop` that runs hooks without awaiting them.** Impossible for asynchronous hooks, and dropping them without running them skips cleanup silently. Rejected.
- **Drain before cancel.** Gentler, but it needs cooperative cancellation (RFC-0107). Deferred. M1 cancels without a grace period.
- **Structured concurrency only, with no detached scope handles.** Every task would be awaited by its parent. That is safer, but it does not fit deploy and undeploy, where the owner outlives the call that started the work.

## Conformance tests and benchmarks

Required before this RFC can move to Implemented:

- **Registration racing close:** a Loom model in which exactly one of these happens: the entry is registered and cleaned up, or the registration is refused with `Closed`.
- **Close order:** children, then tasks, then hooks in reverse order. A test records the observed order.
- **Hook failures:** a failing hook and a panicking hook both appear in `ClosedWithFailures`, as `HookError` and `HookPanic`, and later hooks still run.
- **Forced mode:** a hook that awaits forever is cancelled at the cleanup deadline (`HookCancelledAtDeadline`), and the hooks after it are reported as `HookSkippedAtDeadline`. The scope reaches `Closed`.
- **Wait versus cleanup:**
  - a caller with a short wait receives `TimedOut` while cleanup continues;
  - a later `close` receives the final outcome;
  - neither call reruns a step, and the cleanup deadline stays the one fixed by the first call.
- **Idempotency:** two concurrent closes produce one sequence and equal final outcomes.
- **Implicit close:** dropping the last handle runs an implicit close, and its outcome appears in the report queue.
- **Context closed under an open scope:** the hooks are skipped and reported as `HookSkippedContextClosed`.
- **Capacity:** registration number `scope_capacity + 1` fails with `AdmissionFull`, and completed tasks free their entries.
- **Cancellation context:** task destructors run with the scope's context current.
- **Reentrant close:** a hook that calls `close` on its own scope receives `RuntimeError::ReentrantClose` without waiting, and the cleanup sequence continues.
- **Local entries (pending correction):** `scope_local_task_and_hook_run_on_the_owner_reactor` registers a `!Send` task and hook on the owner reactor and observes cleanup order; `scope_local_registration_off_reactor_is_rejected` requires `NotOnReactor` off that reactor; `skipped_local_hook_is_dropped_on_the_owner_reactor` closes the context with a local hook registered and requires the hook's destructor to run on the owner reactor.
- **Reactor failure:** `scope_waiter_returns_failed_when_its_reactor_fails` starts close with a wait deadline, fails the owning reactor before that deadline, and requires the waiter to return `RuntimeError::Failed` promptly.

Benchmarks (RFC-0600, separate workloads, not gates):

- close latency of a scope with N tasks and N hooks;
- memory per scope entry. This number is needed before the default `scope_capacity` is tuned.

## Migration / compatibility

The change is additive except for one point. `Context`, `Runtime` and their outcomes are unchanged. Code that does not use scopes behaves as before. `RuntimeError` gains the variant `ReentrantClose`. `RuntimeError` is not `#[non_exhaustive]`, so a downstream exhaustive `match` on it stops compiling; under 0.x versioning this ships in a minor release with a changelog note. Shutdown keeps its current contract until a separate amendment to RFC-0100 is accepted.

## Decisions taken during drafting

The maintainer settled decisions 1–6 on 2026-12-14. Decision 7 was revised on 2026-12-15 and is pending review; see "Pending correction for review" below.

1. **Cancel, no drain in M1.** Owned tasks are cancelled when the sequence reaches that step. Drain and grace periods need cooperative cancellation, which is reserved for RFC-0107.
2. **`scope_capacity` = 4096 initially, configurable.** It limits entries per scope. It is not a runtime-wide memory commitment. Per-entry memory will be measured before the default is tuned.
3. **Children share the parent's context in M1.** Spanning reactors would be a supervisor-style design (RFC-0204).
4. **Shutdown should close root scopes first, under the shutdown deadline, and may return `TimedOut`.** This amends RFC-0100, so it needs its own review and approval before any implementation relies on it.
5. **A dedicated, cloneable `CloseFailure` record in the public outcome.** Hooks may return any error, and the runtime converts it into a record.
6. **`RuntimeError::ReentrantClose` for a hook that closes its own scope.** The call fails immediately. `WrongContext` is not reused, because the hook is on the correct context and the failure is re-entry.
7. **Use `tokio::sync::Notify` with a stored final outcome for cross-thread completion.** The stored outcome is the source of truth; `Notify` only wakes waiters. A waiter checks for an outcome before awaiting and checks again after every wake, so completion before a waiter starts cannot be lost. No new dependency is added.

## Unresolved questions

None, once the revised decision 7 is reviewed.

## Pending correction for review

The existing review rows cover decision 7 as it stood at `dd2cc2edc74a129676dd8ffeb17fdc8be46206d7`: the completion signal was chosen at implementation, `tokio::sync::watch` was preferred, and a bare `Notify` was not sufficient on its own. This revision specifies `tokio::sync::Notify` together with a stored final outcome, where the stored outcome is the source of truth and `Notify` only wakes waiters. The existing rows do not approve this correction; a review must identify the commit containing it.

A second correction adds context-local registration: `ResourceScope::spawn_local` and `ResourceScope::on_close_local` for `!Send` tasks and hooks, accepted only on the owning reactor, with every local entry dropped on that reactor, and stored in reactor-local storage while the shared state keeps only its index. RFC-0200 lets a Verticle and its futures be `!Send` and requires its work to be registered on its scope; with `Send`-only registration the scope could not own that work. The accepted text and the implementation offer only `Send` registration. The existing rows do not approve this correction either; it is not implemented, and a review must identify the commit containing it.

## Review record

| Date | Reviewer | Decision | Reviewed commit | PR / issue |
|---|---|---|---|---|
| 2026-12-14 | kinhluan | Accepted | 67ea92fec9f3745046f38f58c9c65482d311a992 | https://github.com/kinhluan/oxvert/pull/13 |
| 2026-12-15 | kinhluan | Accepted | dd2cc2edc74a129676dd8ffeb17fdc8be46206d7 | https://github.com/kinhluan/oxvert/issues/17 |

Decision: the maintainer explicitly instructed Claude to record acceptance under RFC-0000's solo-maintainer procedure. Recorded on behalf of `kinhluan`; the agent's technical review is not the decision. The written review is [2026-12-14 resource ownership review](../reviews/2026-12-14-resource-ownership-review.md), and its three conditions apply at implementation review. Acceptance does not accept the proposed RFC-0100 shutdown amendment, which needs its own review record. This recording change does not alter normative text.

Latest decision: the maintainer instructed Codex to record acceptance of the reactor-failure outcome correction under RFC-0000's solo-maintainer procedure. Recorded on behalf of `kinhluan`; the technical review is [2026-12-15 RFC-0202 close outcome correction review](../reviews/2026-12-15-rfc-0202-close-outcome-correction-review.md). This decision covers commit `dd2cc2e`, which clarifies that a completed close sequence has a final outcome while reactor failure before completion returns `RuntimeError::Failed` and leaves no final outcome. It does not mark RFC-0202 Implemented and does not accept the separate RFC-0100 shutdown amendment. This recording change does not alter normative text.

## References

- [m1-resource-ownership.md](../upstream/m1-resource-ownership.md)
- [m0-contracts.md](../upstream/m0-contracts.md), deployment lifecycle and cleanup
- [oxvert-concept.md](../oxvert-concept.md), section 3.5
- RFC-0003, RFC-0100, RFC-0101
- RFC-0107, reserved for cancellation and deadlines
- RFC-0200 and RFC-0201, reserved for verticles and deployment
- RFC-0204, reserved for supervision and recovery
