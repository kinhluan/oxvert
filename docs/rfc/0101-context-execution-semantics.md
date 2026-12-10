# RFC-0101 — Context Execution Semantics

- Status: Proposed
- Authors:
- Created: 2026-12-10
- Updated: 2026-12-10
- Depends on: 0100
- Tracking issue:
- Upstream reference (tag/commit/path): the pin in [vertx-pin.md](../upstream/vertx-pin.md). Observations are in [m0-contracts.md](../upstream/m0-contracts.md).

## Summary

This RFC proposes the serialization unit of a context, when a poll returns to the reactor, which context id may touch local state, and how a same-context reply avoids waiting inside the sender's poll. It is a Draft proposal. It does not accept that design.

## Motivation

Affinity alone does not say whether two tasks on one context can overlap after a poll returns, or whether a reply to the same context can deadlock. The concept requires those rules to be explicit. The upstream note records Java behavior and has no `Send` bound and no `.await`.

## Goals and non-goals

Goals:

- Propose one outermost poll or synchronous callback, dispatched by the reactor, as the serialization unit. An inline callback stays inside that unit.
- Propose that `.await` suspends that unit only when the awaited future returns `Poll::Pending`.
- Propose when work runs inline and when it is queued.
- Propose a context id, a current-context rule, a `!Send` handle, and a `Send` handle that only enqueues.
- Propose same-context request/reply as a later task, with no context-wide lock held when the sender's poll returns `Poll::Pending`.

Non-goals:

- Implementing the handles or the tests in this change.
- Defining reactor assignment, queue capacity, or shutdown. Those are RFC-0100.
- Defining local propagation across a spawn. That is RFC-0102, which is not a file yet.
- Defining cancellation, worker offload, or the event bus.

## Upstream behavior and compatibility

[m0-contracts.md](../upstream/m0-contracts.md) records the evidence this proposal is answering:

- Context ordering: `runOnContext` schedules the action after the current execution. `execute` runs inline when the caller is already on the context executor, and otherwise schedules. Re-entry is possible on the inline path. A second task is another scheduled `Runnable`. Those types have no Rust `.await`.
- Context-local state: each context has its own array. `duplicate` builds a new array.
- Same-context request/reply: `reply` takes no lock. The future lock is held only while the result is published. The ordered-worker queue lock is not held across the callable body.
- Non-findings: no `Send` / `!Send` distinction exists in the Java types that were read.

RFC-0002 classifies which of the choices below reproduce the pin and which diverge. The upstream decision column stays undecided.

## Proposed design

The following is the proposal under review.

### Serialization unit

A unit is the outermost poll or synchronous callback that the reactor dispatches on a context. It starts when the reactor enters that call. It ends when that call returns to the reactor. The return may be `Poll::Ready`, `Poll::Pending`, or the callback's own return. A panic caught at that same boundary also ends the unit. The next outermost dispatch is a new unit. The runtime may run another unit of the same context only after this one has ended. It must not run two units of the same context at the same time.

An inline callback is part of the unit that is already running. Calling it does not start a unit, and its return does not end the unit. Only a poll or callback that the reactor dispatches at the outermost level opens a new unit.

Reaching the `.await` token does not end the unit. The await expression polls its operand, as the [Rust reference](https://doc.rust-lang.org/reference/expressions/await-expr.html) describes:

- If that poll returns `Poll::Ready`, the await expression produces the value and this same outer poll continues. No other unit of this context runs between that `Ready` and the following statements of this poll.
- If that poll returns `Poll::Pending`, the outer poll returns `Poll::Pending` to the reactor. That return ends the unit. Another unit of the same context may run before this task is polled again.

A chain of `.await` expressions whose operands are already `Ready` stays inside one unit.

### Inline execution and enqueue

`run_on_context` always enqueues for the handle's context id, including when that id is already current. The callback does not run inside the caller's unit. That follows `Context.runOnContext`.

`execute` runs inline only when its target context id is already the current context id. That callback is part of the caller's unit. `execute` of any other context id enqueues, including another context bound to the same reactor. The enqueued work becomes a unit when the reactor later dispatches it. The inline callback must not `.await`. Inline execution is re-entrant and can run before older queued tasks. That fairness consequence is part of the proposal, not an accident. The pin runs inline when `executor().inThread()` is true ([m0-contracts.md](../upstream/m0-contracts.md)). Sharing a reactor thread is not enough for this proposal.

### Locks and same-context reply

No context-wide lock is held when a poll returns `Poll::Pending`. A task that needs exclusion takes it inside one unit and drops it before that return. An await whose operand returns `Poll::Ready` does not return to the reactor, so it does not by itself end the unit.

Same-context request/reply enqueues the consumer as its own task and registers the reply continuation as a later poll of the sender. If the reply is not ready, the sender's poll returns `Poll::Pending`. It does not wait inside the current unit for the consumer to run. If the reply is already `Ready`, the sender continues in the same poll. A reply to the same context therefore cannot deadlock on a context-wide lock. The pin's `reply` also takes no lock. The scheduling shape is this proposal, because the pin has no `.await`.

### Context identity

Each context has an id. The id is unique among live contexts. The reactor id is not a context id. Several contexts may be bound to one reactor. Affinity and `!Send` do not tell those contexts apart.

`Context` is `!Send` and stores the context id. `ContextSend` is `Send` and stores the context id and the reactor id. An enqueue from either handle names that context id. It does not name the current context, and it does not name an arbitrary context on the same reactor.

### Current context

The reactor has one current context id, or none.

- Before the reactor dispatches an outermost poll or callback for context C, it sets the current context to C.
- When that outermost call returns, it restores the previous current context, including the case where the previous value was none. The same restore runs when the reactor catches a panic at that boundary. RFC-0100 then retires the dispatched task.
- Inline `execute` runs inside the caller's unit only when its target context id is already the current context id. The current id stays that id through the nested callback. The nested return does not restore the current context, because the outermost unit has not ended.
- `execute` of any other context id, even on the same reactor, enqueues work for that id. It does not run inline and does not change the current context. The reactor opens a unit for that work when it dispatches the work.
- `run_on_context` always enqueues for the handle's context id, including when that id is already current.

### Local state

Local values are owned by one context id. They are read and written only when the current context id equals the id being accessed. `Context::with_locals` checks that equality. If the handle's id is not current, it returns `WrongContext` and does not touch the store. Holding a `Context` for A while the current context is B does not grant access to A's locals, even when both handles are `!Send` and both contexts share a reactor.

`!Send` only keeps the handle on the reactor thread. It is not the access check. `ContextSend` has no locals method.

A later `duplicate` operation must create a new context id and a new store. Duplicate is not an M0 API. The rule is stated so a later change cannot share one array by accident. The pin's `duplicate` already uses a new array.

### Scheduling order

The only FIFO commitment is the order in which submissions are taken from the admission queue defined in RFC-0100. The reactor takes those submissions in enqueue order.

A later poll of a task that is already live is not part of that FIFO. The task is scheduled when it is woken, on the ready queue from RFC-0100. A new submission still sitting in the admission queue does not determine when that later poll runs.

Ordering between the two queues is the scheduling turn in RFC-0100. The ready pass polls each task that was already ready at most once. A wake during that pass, including a task that wakes itself, waits for a later turn. The admission pass then takes at most one waiting submission and spawns it. A task that was already ready is therefore polled once before that submission is taken and spawned, and it is not polled a second time before the spawn. Spawn is not the new task's first poll. The next turn may poll the self-waking task before it polls the task just spawned. This proposal does not order two tasks inside one ready snapshot. A self-wake cannot postpone the spawn without a bound.

Inline `execute` of the current context runs inside the current unit, before the reactor takes another admission item or another ready task. `run_on_context` does not.

These names are proposal labels. They are not a committed signature.

Next step: request review under RFC-0000. The proposal is already written from the upstream notes. Review is the remaining step.

## Public API and examples

No signature is committed. A later accepted revision chooses the type names and the function names. The concept's `context.run` sketch is not an API of this RFC.

## Normative semantics and invariants

These apply if the proposal is accepted. They are not implemented.

- Two units of one context do not run at the same time. A unit is the outermost poll or synchronous callback the reactor dispatches. An inline callback is part of that unit. The unit ends when the outermost call returns to the reactor, or when a panic is caught at that boundary.
- Reaching `.await` does not end the unit. `Poll::Ready` from the awaited future continues the same poll. `Poll::Pending` makes the outer poll return, and that return ends the unit.
- After a poll returns `Poll::Pending`, another unit of the same context may run before this task is polled again. No other unit of this context runs during the statements that follow a `Poll::Ready` await in the same poll.
- A context id identifies one context. A reactor id does not. Enqueued work runs with that context id set as the current context when the reactor dispatches it. The previous current context is restored when that outermost unit returns, and when a panic is caught at that boundary.
- Local state for context A is accessed only while the current context id is A. A handle for A used while the current context is B does not read or write A's locals.
- The `Send` handle's only effect is to enqueue work for its context id. It cannot read or write locals.
- `run_on_context` does not run its callback inside the caller's unit.
- Inline `execute` runs inside the caller's unit only when its context id is already current. That callback does not `.await`.
- Submissions leave the admission queue in enqueue order. A later poll of an already live task is scheduled by its wake, not by that submission order. One scheduling turn polls each already-ready task at most once, then takes at most one admission-queue submission and spawns it. Spawn is not that task's first poll. A self-wake does not add a poll inside that turn.
- Same-context request/reply completes without a context-wide lock held when the sender's poll returns `Poll::Pending`, provided the consumer replies.

## Concurrency, ownership and failure modes

The context owns its local store. The store is reachable only while that context id is current. The `Send` handle does not share the store. Dropping either handle does not by itself shut the reactor down. Admission permits, wakes, and shutdown ownership are RFC-0100.

Re-entry is allowed only for inline `execute` of the context id that is already current. That re-entry stays inside the current unit. The reactor restores the previous current context when the outermost unit returns, and when it catches a panic at that boundary. A `Send` enqueue from another thread does not re-enter the caller's stack.

A reply that never arrives is not completed by this RFC. Timeouts are later work. The invariant is the absence of a deadlock when the consumer does reply.

## Resource limits and shutdown

None beyond RFC-0100. This RFC adds no queue and no thread.

## Compile-time and runtime impact

The `!Send` bound keeps the local-state handle on the reactor thread. The context-id check rejects use of context A's handle while context B is current. This draft adds no dependency. No cost is measured.

## Security and observability

Context-local state of A is not readable while the current context is B, and it is not readable from the `Send` handle. No tracing field is defined here.

## Alternatives and trade-offs

- The whole asynchronous task as the serialization unit, so one task runs to completion and `.await` does not interleave. Not the proposal. Rust futures await, and the concept asks for an explicit interleaving rule. A review can still choose the coarser unit.
- Never running inline. Every `execute` enqueues. Fairness is simpler, and the rule diverges from `ContextBase.execute`.
- Letting a task that wakes itself run again before the next admission take. Not the proposal. That task could postpone a submission without a bound. The turn polls it at most once first.
- A `Send` context that locks the local store. Not the proposal. Access follows the current context id, checked on the `!Send` handle. A guard held while the poll returns `Poll::Pending` would block the consumer that needs the same context.

## Conformance tests and benchmarks

The following tests are specified and not implemented. This change adds no Rust test for them.

- `synchronous_units_do_not_overlap`: two tasks on one context never have their polls running together.
- `await_ready_stays_in_the_same_poll`: task A awaits a future that returns `Poll::Ready`, then sets a flag. Task B on the same context is already eligible to run. B does not run between the start of A's poll and that flag.
- `await_pending_lets_another_task_run`: task A awaits a future that returns `Poll::Pending`, and A's poll returns. Task B then runs and writes a flag. A later poll of A sees B's write.
- `two_contexts_on_one_reactor_have_distinct_ids`: two contexts bound to one reactor do not share a context id.
- `callback_runs_with_its_context_current`: a callback enqueued for A observes current id A while context B exists on the same reactor.
- `handle_of_a_inside_b_cannot_read_a_locals`: during B's callback, `Context` for A returns `WrongContext` and does not read A's store.
- `inline_reentry_restores_current`: inline `execute` of the current context sees that same id. The nested callback does not start a unit, and the id is unchanged when the nested callback returns. The caller's unit continues until the outermost call returns to the reactor. When that outer call returns, that id is no longer current.
- `send_handle_enqueues_to_its_context_id`: `ContextSend` for A, used while B is current, later runs on A's reactor with current id A.
- `admission_order_is_fifo`: three submissions, with no other task already ready before the first take, are taken in enqueue order. The first poll of each happens on a later turn than the turn that spawned it. Those first polls occur in enqueue order only in this setup. This test does not order a newly spawned task ahead of a task that was already ready.
- `wake_is_not_ordered_behind_a_new_submission`: a live task is already on the ready queue while a new submission sits in the admission queue. The ready pass polls that task once before the admission pass takes the submission and spawns it. The new task is not polled in that same turn.
- `self_wake_does_not_postpone_admission`: a live task wakes itself from every poll, and a submission is already waiting. The task is polled once. The submission is taken from the admission queue and spawned before that task is polled again. The test does not require the new task's first poll to happen before that second poll.
- `send_handle_cannot_touch_locals`: the `Send` handle has no locals operation.
- `run_on_context_runs_after_the_caller_returns`: a nested `run_on_context` does not run before the caller's unit returns.
- `execute_on_current_context_can_run_inline`: a nested synchronous `execute` of the current context runs before the caller returns.
- `execute_of_another_context_does_not_run_inline`: `execute` of a different context id on the same reactor does not run before the caller returns.
- `same_context_request_reply_completes`: a consumer on the same context replies, and the sender's later poll runs, with no context-wide lock held when the sender's poll returned `Poll::Pending`.

Landing these tests is M0 work, and only after this RFC and RFC-0100 are Accepted.

## Migration / compatibility

There is no released context API to migrate. Relation to the pin is RFC-0002.

## Unresolved questions

- The concrete type and function names.
- How locals propagate to work spawned from a context. Not this draft.
- Cancellation and deadlines. Not this draft.

## Review record

Technical follow-up: [2026-12-10 agent review](../reviews/2026-12-10-m0-proposal-review.md). This is supporting evidence, not an acceptance decision.

None. Status stays Draft until a reviewer writes a row here with the date, login, decision, the commit that was reviewed, and a pull-request or issue id. The commit that adds the row is found from Git history and is not written into the row. An agent note is not a review record.

## References

- [m0-contracts.md](../upstream/m0-contracts.md)
- [vertx-pin.md](../upstream/vertx-pin.md)
- RFC-0100
- RFC-0002
- [oxvert-concept.md](../oxvert-concept.md) section 3.2
- [Await expressions](https://doc.rust-lang.org/reference/expressions/await-expr.html), Rust reference
