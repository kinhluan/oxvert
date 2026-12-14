# RFC-0202 resource ownership technical review — 2026-12-14

Reviewer: Claude (agent). This is technical evidence, not the maintainer decision. The maintainer explicitly asked for acceptance to be recorded. The RFC review record names the reviewed commit and pull request.

## Scope and outcome

Reviewed RFC-0202 at `67ea92fec9f3745046f38f58c9c65482d311a992` (PR #13; the draft came in through PR #12). The review covers the design text, the upstream evidence in [m1-resource-ownership.md](../upstream/m1-resource-ownership.md), and the fit with the code on `main`. No blocking finding remains. Three points are conditions for the implementation review, listed below.

- Dependencies RFC-0003, RFC-0100 and RFC-0101 are Accepted. RFC-0003 assigns `resource` to `oxvert-core`.
- The upstream table matches the evidence file: `CloseFuture.add` refuses after close, one owner per child, idempotent close, concurrent hooks in `HashMap` order, swallowed hook failures, no deadline. Each divergence has a stated reason.
- One linearization point separates registration from close, as the RFC-0101 lifecycle word does for admission. A Loom model is a conformance requirement.
- The cleanup deadline and each caller's wait are separate. `TimedOut` is never a scope state. This matches the `TimedOut` versus `Stopped` split in RFC-0100.
- Forced mode never interrupts a poll. The RFC states the limit for a poll or destructor that never returns.
- The final outcome is recorded once and is cloneable, so repeated and late callers get equal values.
- The shutdown change is marked as a proposed amendment to RFC-0100. The normative section says shutdown does not close scopes until that amendment is accepted. Acceptance of RFC-0202 does not accept the amendment.
- `ReentrantClose` avoids a self-deadlock and leaves `WrongContext` with its current meaning. The Migration section records that the new variant breaks exhaustive matches, because `RuntimeError` is not `#[non_exhaustive]`.

## Conditions for the implementation review

1. **Report queue shape.** The queue from RFC-0101 holds `PanicReport { context_id, message }` today (`crates/oxvert-core/src/runtime.rs`). The RFC sends implicit-close outcomes and `HookSkippedContextClosed` to "the runtime's report queue". That needs a wider report type or a second queue. The choice changes public API and must be named at implementation review. Reports are subject to the existing oldest-entry eviction and dropped-report counter.
2. **Tasks are gone before hooks start.** `AbortHandle::abort` on a `spawn_local` task defers the drop to the scheduler. To keep the order "cancel tasks, then run hooks", the sequence must await each aborted task's completion before step 4, so task destructors have run. The "cancellation context" test must also confirm that those destructors run with the scope's context current, because the drop happens inside Tokio's scheduler, not inside a call made by the scope.
3. **A waiter must not hang after reactor failure.** The RFC says waiters get `TimedOut` at their deadlines. If the completion signal's sender is dropped with a failed reactor, a waiter can learn this at once and should report `RuntimeError::Failed` rather than wait out its deadline. An async `close` without a wait bound would otherwise never return.

## Limits and risks

- Implicit close has no cleanup deadline. A hook that never finishes keeps that scope `Closing`. The RFC accepts this; an application that needs a bound calls `close` explicitly.
- Whether a parent's entry for a child counts as a handle for the "last handle dropped" rule is left to implementation. If it counts, a child dropped by the user is not closed until its parent closes. The implementation review should state which.
- `scope_capacity` = 4096 is not measured. The RFC requires the per-entry memory benchmark before tuning.
- The cross-thread signal primitive stays open. The contract requires that it keep the final outcome and add no dependency.

## Maintainer decision

The maintainer's chat instruction to record acceptance is distinct from this review. It is recorded under the solo-maintainer procedure in RFC-0000. The commit that records it does not change normative text.
