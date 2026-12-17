# RFC-0100 — Multi-Reactor Runtime

- Status: Accepted
- Authors: @kinhluan
- Created: 2026-12-10
- Updated: 2026-12-15 (Tokio time for reactor deadlines)
- Depends on: 0002, 0003
- Tracking issue:
- Upstream reference (tag/commit/path): the pin in [vertx-pin.md](../upstream/vertx-pin.md). Observations are in [m0-contracts.md](../upstream/m0-contracts.md).

## Summary

This RFC defines how an OxVert runtime binds a context to one reactor, how admission permits bound live tasks, how a wake of an admitted task is kept, and how a shutdown timeout differs from a stopped reactor. Its accepted design uses Tokio's current-thread runtime and `LocalSet`.

## Motivation

M0 required accepted decisions for reactor assignment, queue admission, shutdown, and panic handling. The upstream note records Vert.x behavior; this RFC records the accepted OxVert contract. Normative corrections require a new review record for the revised commit.

## Goals and non-goals

Goals:

- Bind each context to one reactor for its lifetime, using round-robin only for contexts created off a reactor.
- Bound live tasks and submissions not yet passed to the reactor's `LocalSet` with admission permits. A full admission returns a typed error and stores nothing.
- Use the Tokio `Waker` for a task that already holds a permit. Tokio schedules that wake, including a wake from another thread; the reactor owns no ready queue or dedupe flag.
- Stop admission and wait only until the caller-supplied shutdown deadline. A timeout does not mean the thread exited. The runtime owner stays on the creating thread and dropping it requests stop and joins without detaching the reactor.
- On unwind, retire the panicked task, return its permit, and restore the current context. On abort, the process ends.
- Define the Tokio feature allowlist for the runtime.

Non-goals:

- Adding a dependency, a public type, or a runtime implementation in this change.
- Porting `ThreadingModel.EXTERNAL`, virtual threads, or sticky assignment by thread id.
- Choosing a reactor count, a queue capacity, or a default deadline.
- Defining the serialization unit. That is RFC-0101.
- Defining worker pools, timers, deployment, or networking.

## Upstream behavior and compatibility

[m0-contracts.md](../upstream/m0-contracts.md) is the evidence. In short, and only as that note records it:

- A context keeps the event-loop executor it was constructed with (Execution model).
- A Vert.x event-loop thread reuses the current executor. Any other non-worker thread uses `stickyEventLoop()`, which caches an event loop under the current thread id, and may build an `EXTERNAL` context when a provider returns an executor (Execution model).
- Event-loop queue saturation was not specified in the files that note read. The traced rejection path is the worker pool's `RejectedExecutionException` (Blocking, Non-findings).
- Instance shutdown closes worker pools, then calls `eventLoopGroup.shutdownGracefully(0, 10, SECONDS)` (Cleanup). Those two numbers are evidence that the pin's shutdown is bounded. They are not an OxVert duration.
- The traced failure path reports a throwable. No unwind policy was found (Non-findings).

The compatibility classification of each choice is a row in RFC-0002. This RFC does not restate the pin's tag or commit.

## Proposed design

The following is the accepted design. The Tokio `time` feature correction is accepted in the review record below.

### Reactors

One OS thread per reactor. That thread runs a Tokio current-thread runtime and a `LocalSet`. The runtime creates reactors, binds contexts, enqueues cross-thread work, and shuts down.

The runtime enables Tokio features `rt`, `sync`, and `time`. The `time` feature supplies deadline timers on each current-thread reactor; a reactor uses `tokio::time::sleep_until` so it can wake at a deadline without blocking its thread. The runtime does not enable `full`, `macros`, or `net`.

### Assignment

- A context created on a reactor is bound to that reactor.
- A context created off a reactor is bound by round-robin across the configured reactors.
- *(Pending correction.)* An internal entry point, `create_deployment_context`, binds a new context by round-robin even when called on a reactor. Only the deployment manager (RFC-0201) uses it. The public `create_context` keeps the two rules above. M1 adds no public assignment option.
- The binding lasts until the context is dropped. The context does not migrate.

Round-robin is a deliberate divergence from `stickyEventLoop()`. Alternatives remain listed below so a review can choose a different rule.

### Admission and wakes

One bounded queue of not-yet-spawned work does not bound tasks that have already been spawned. The runtime keeps two counts.

- An **admission permit** is required to create a task. The number of permits is the capacity. The capacity is an unresolved number. A submission that cannot take a permit returns a typed error to the submitter and is not stored. The submitter does not wait. The reactor does not call `spawn_local` for that submission.
- The **admission queue** holds submissions that already hold a permit and have not been passed to `spawn_local`. The wrapper passes them to `spawn_local` in enqueue order. That call spawns the task. It is not a poll. Live tasks plus submissions still in the admission queue are at most the capacity.
- A **live task** is a task `spawn_local` has taken that has not finished and has not been dropped. It still holds its permit.

On the reactor thread, the wrapper calls `spawn_local` before the submitting call returns. Off the reactor thread, the wrapper sends the submission to that reactor and wakes the reactor through Tokio. `spawn_local` runs when the reactor drains that send. The wrapper owns this admission queue. Tokio owns the queue of tasks waiting to be polled.

A wake is the `Waker` Tokio passed into the poll of a live task. The wrapper calls that waker. It does not store the wake on a queue of its own, and it does not deduplicate it. A full admission state does not reject that wake and does not drop it. A wake is not a new submission and does not take a second permit. A submission still in the admission queue has no waker yet. `spawn_local` is what schedules its first poll.

A permit returns when the task's poll returns `Poll::Ready`, when the task is dropped, or when the wrapper retires the task after a panic. It does not return when the task moves from the admission queue to the live set, and it does not return when a poll returns `Poll::Pending`.

### Poll order

The reactor defines no scheduling turn. It does not snapshot a ready set, it does not cap a task at one poll before the next `spawn_local`, and it does not take one admission item per pass. RFC-0001 excludes a custom async runtime. A private ready queue would be that runtime.

Poll order among tasks Tokio has already spawned belongs to Tokio. A task that returns `Poll::Pending` and wakes itself may be polled again before a task spawned later, and it may be polled again before the drain that calls `spawn_local` for a submission still in the admission queue.

Progress has two conditions.

- A poll, a synchronous callback, or a task `Drop` that does not return keeps the reactor thread. No other task on that reactor runs.
- When every poll returns, a task that Tokio has already queued still gets polled. The wrapper adds no numeric fairness bound of its own. The counts below are one observation of Tokio 1.54.1. They are not an OxVert limit. A later Tokio release can change them.

Observed on rustc 1.99.1 (`58cf8f9c3`, 2026-10-13), Tokio 1.54.1, one current-thread runtime and one `LocalSet`, features `rt` and `sync` only. The program is [`experiments/localset-spike`](../../experiments/localset-spike/README.md). It is excluded from the product workspace. The run recorded there is the source of the counts below.

- A peer that awaited `yield_now` resumed after 61 polls of a self-waking task, on each of five yields. In that Tokio source, `LocalSet` polls at most 61 tasks per tick.
- A task blocked on `Notify`, woken by `notify_one` from another OS thread, resumed after 7, 20, 37, 22, 13, 25, 6, and 14 further polls of the self-waking task. The gap is the polls observed between the waking thread's sample and the waiting task's resume. It is not one number.
- Two tasks passed to `spawn_local` during one poll, the first of them self-waking, produced the second task's first poll after one poll of the first.
- A driver that spawned the self-waking task, awaited `yield_now`, and only then spawned the second task produced that second task's first poll after 62 polls of the first.
- A `Waker` cloned on the reactor thread and called from another OS thread caused one further poll (`polls=2`).
- A wrapper future set the current context id for the poll, restored the previous id before returning to `LocalSet`, held its permit across `Poll::Pending`, released it on `Poll::Ready` and on a caught panic, and rejected a second admission while the permit was held. After the caught panic, a later task ran.

The promise those runs support is conditional. Queued work progressed while every poll returned. A self-wake was polled again before a submission that had not yet reached `spawn_local`. This RFC promises bounded admission, FIFO handoff into `spawn_local`, and retention of a live task's Tokio waker. It promises no ordering between that handoff and the self-waking task's next poll.

The reject outcome for a new submission follows the worker-pool evidence that a rejected execution fails the caller. It does not import that exception type.

### Startup failure

If starting a reactor fails after another reactor has started, the runtime stops every reactor it started and returns the error. It does not leave a started thread behind.

### Owner and submit handle

The runtime owner is the value returned by startup. It stays on the thread that created the runtime. That thread is not one of this runtime's reactor threads. The owner is `!Send`. It is the only value that may call shutdown, call join, or join by being dropped.

A task does not receive the owner. It receives a submit handle. The submit handle is `Send`. It can submit work, and nothing else. It has no shutdown method and no join method. Dropping it does not join a thread and does not shut the runtime down. A context handle cannot shut the runtime down either.

The owner is not stored in context-local state. No API moves the owner onto a reactor thread. A task therefore cannot drop the owner on the reactor that the owner's `Drop` would join.

shutdown and join run on the creating thread. Each call checks the calling thread. If that thread is one of this runtime's reactor threads, the call returns a typed error and does not wait. The check is what refuses a self-join: the reactor thread does not wait for itself. `Drop` of the owner is reachable only on the creating thread, because the owner is `!Send` and that thread is not a reactor. The `Drop` joins from outside the reactor.

If a later change made that `Drop` reachable on one of its own reactor threads, the `Drop` would still be forbidden to wait. Waiting there joins the thread to itself. This draft does not provide that path.

### Shutdown

Only the owner may shut down. Shutdown stops admission first. A new submission is rejected and takes no permit. Work that already holds a permit may run until a deadline the owner supplies. The owner calls shutdown from the creating thread.

Two results are different:

- **Stopped.** Every reactor thread in this shutdown has exited. The runtime no longer owns those threads. Remaining tasks and context-local state for those reactors were dropped on the reactor thread before it exited.
- **Timed out.** The owner has stopped waiting. The reactor has not stopped. The runtime still owns the thread, the tasks that still hold permits, and their context-local state. This result is not Stopped.

After a timeout the reactor continues the stop on that same thread. It does not detach the thread and it does not start a replacement thread. It drops the remaining live tasks and the context-local state on the reactor thread, then the thread exits. A task `Drop`, and the `Drop` of context-local state, runs on that reactor thread. Each of those drops runs to completion and must return, and it must not submit new work.

The owner may call shutdown again with a new deadline, or call join. Both run on the creating thread. Join waits until the thread has exited and has no deadline of its own. If the thread has already exited, join and a later shutdown return Stopped without waiting. The first call's timed-out result stays the result of that call. A submit handle cannot make either call.

Dropping the owner requests stop, then joins. The request is the same stop that shutdown uses. Admission rejects new submissions, and each reactor drops its remaining tasks and context-local state on its own thread, then that thread exits. `Drop` does not wait for a `Pending` task to return `Ready`, and it does not wait for an idle reactor to leave the loop by itself. If shutdown has already made that request, including after a timeout, `Drop` does not make a second request. It joins the stop already in progress.

The join has no deadline and runs on the creating thread. The `Drop` returns only after every reactor thread that owner still owns has exited. If the thread has already exited, the `Drop` returns without waiting. While the `Drop` is waiting, the owner value being dropped is still the owner. The `Drop` does not detach a thread and does not move a thread to a leaked handle, a static, or another runtime.

A submit handle that is still alive does not own the thread and does not cancel the stop. After stop is requested, a submission on that handle is rejected and takes no permit. Dropping the handle still does not join.

Join does not request stop. It only waits. A join that was not preceded by shutdown, or by this `Drop`, waits while the reactor is still running.

A poll, a synchronous callback, or a task `Drop` that does not return prevents the thread from exiting. The owner's `Drop` then does not return either. The runtime still owns the thread and does not report Stopped while the thread is alive. M0 does not kill the thread. The conformance tests use polls, callbacks, and task drops that return.

Vert.x's `0` and `10` second arguments show that the pin bounds shutdown. This proposal does not use those numbers. The owner's deadline bounds the wait. It does not redefine Stopped.

### Panic

This is the RFC-0006 proposal until that RFC is split into its own file.

When the process allows unwind, the reactor wraps each outermost poll or callback in `catch_unwind`, as RFC-0101 defines that outermost call. If the call panics, the reactor reports the panic on the context that was current for that unit, then applies all of the following before it runs another task:

- The task is retired. The wrapper returns from the caught poll and drops that task, so Tokio does not poll it again.
- The task is not polled again.
- Its admission permit returns.
- The current context is restored to the value from before that unit was entered, including none. RFC-0101 states the same restore for a normal return.

A panic inside an inline callback unwinds the outermost unit that contains it, unless the task catches that panic. The retired task is the task the reactor dispatched. The inline callback is not a separate task and does not hold a second permit.

When the process is built with `panic = "abort"`, the process aborts. No later task runs, and the restore above is not observable. There is no upstream unwind policy to copy. `reportException` is the pin's report path only.

Deployment rollback, orphan undeploy, and `deployment.cleanup` stay evidence in the upstream note. They are not M0 runtime behavior.

This design is Accepted. The review record below lists each reviewed revision.

## Public API and examples

No signature is committed. The builder sketch in the concept is not an API of this RFC. The test names in the conformance section are future test names, not functions this change adds.

## Normative semantics and invariants

These are the normative rules. An owned ready queue is stricter than these rules and is not required here. This RFC stays Accepted.

- A live context has one reactor, chosen at creation, and that choice does not change. The context also has an id, defined in RFC-0101. The reactor id is not that id.
- The synchronous part of a task for that context runs only on that reactor's thread. What ends the synchronous part is RFC-0101.
- Submissions in the admission queue plus live tasks are at most the permit capacity. A rejected submission is not stored, holds no permit, and is not passed to `spawn_local`.
- Passing a submission to `spawn_local` does not return its permit. The permit returns when the task finishes, is dropped, or is retired after a panic.
- A wake of a live task is that task's Tokio `Waker`. The wrapper keeps no ready queue. A full admission state does not drop that waker.
- The wrapper passes admitted submissions to `spawn_local` in enqueue order. On the reactor thread it does so before the submitting call returns. Poll order after `spawn_local` belongs to Tokio. A self-wake may be polled again before a later submission is spawned or polled. This RFC defines no scheduling turn and no numeric fairness bound.
- The runtime owner is `!Send` and stays on the creating thread. That thread is not a reactor of this runtime. A task holds a submit handle and cannot shutdown, join, or drop the owner.
- shutdown, join, and `Drop` of the owner run on the creating thread. A shutdown or join invoked on one of this runtime's reactor threads returns a typed error and does not wait.
- After stop is requested, by shutdown or by `Drop` of the owner, a new submission is rejected. A submit handle that is still alive does not keep the reactor running.
- `Drop` of the owner requests that stop when shutdown has not already requested it, then joins. The reactor drops remaining tasks and locals on its own thread and exits. An idle reactor exits too. `Drop` does not only join.
- Join does not request stop. It only waits for an exit that shutdown or owner `Drop` has already requested.
- A timed-out shutdown means the owner stopped waiting and the runtime still owns the reactor thread. A stopped shutdown means that thread has exited.
- After a timeout, the same thread drops remaining tasks and locals and then exits. The thread is not detached. Join, a later shutdown, or `Drop` of the owner on the creating thread observes that exit.
- `Drop` of the owner joins every reactor thread that owner still owns. It does not detach a thread and it does not transfer that thread to another owner. The `Drop` has no deadline and does not run on a reactor it joins.
- A poll, a synchronous callback, or a task `Drop` that does not return keeps the thread owned. The owner's `Drop` does not return while that thread is alive. The runtime does not report Stopped while the thread is alive.
- A task whose outermost poll or callback panics is removed, is not polled again, and returns its permit. The current context is restored before another task runs. `panic = "abort"` aborts the process.
- A failed startup does not leave a reactor thread running.
- While this RFC's status is Draft, Proposed, Rejected, or Superseded, the workspace dependency graph does not contain `tokio`.

## Concurrency, ownership and failure modes

A cross-thread submission enqueues for one context id on that context's reactor. It does not run the task on the caller. The reactor thread is the only thread that polls tasks bound to that reactor.

- Admission full: typed error, existing permits unchanged. Wakes of tasks that already hold a permit are still polled.
- Shutdown deadline elapsed while tasks remain: the owner's call returns timed out. The runtime still owns the thread. A later join or shutdown returns Stopped only after that thread exits. `Drop` of the owner on the creating thread returns only after that exit. It does not detach the thread.
- Owner dropped before shutdown: `Drop` requests stop, then joins. The reactor exits even when no task is running and even when a submit handle is still alive. A later submission on that handle is rejected.
- shutdown or join on one of this runtime's reactor threads: typed error, no wait. The submit handle has neither operation.
- Startup failure: stop the reactors already started, then return the startup error.
- Unwind panic: report on the context, retire that task, return its permit, restore the current context, and keep the reactor thread. Abort: the process ends.

## Resource limits and shutdown

The admission permits bound how many tasks exist. Queueing a wake does not grant a permit. Admitted submissions are passed to `spawn_local` in enqueue order, and Tokio chooses when those tasks are polled. The shutdown wait is bounded by the deadline the owner supplies. A timed-out return does not drop ownership of the thread. Dropping the owner requests stop, then joins from the creating thread and has no deadline of its own. Neither the capacity nor the deadline is chosen in this draft. No numerical resource budget is a CI gate.

## Compile-time and runtime impact

The runtime depends on Tokio with only `rt`, `sync`, and `time`. The boundary checker permits exactly these runtime features; `full`, `macros`, `net`, and other Tokio features remain forbidden. No new crate or external dependency is added for deadline timers.

## Security and observability

Panic reports are recorded independently of context lifetime in a runtime-owned bounded queue. The default capacity is 256 entries, configurable through Builder::panic_report_capacity (zero retains no entries). When full, the oldest entry is evicted and dropped_panic_reports increments; overflow is observable. panic_reports snapshots retained entries and take_panic_reports drains them without resetting the overflow counter. Recording order is preserved across context destruction. This is an entry-count bound, not a bound on message bytes.

StoppedWithFailures means all reactor threads have exited but at least one failed. Repeated shutdown/join preserves that outcome. TimedOut still means the caller stopped waiting; Failed remains the submission error for a failed reactor. Owner-thread misuse remains an error, not a stopped outcome.

## Alternatives and trade-offs

- Sticky assignment by creator thread id, closer to `stickyEventLoop()`. Not the proposal. An OxVert caller is not a Java thread whose id the runtime controls, and a cache per OS thread can pin many contexts to one reactor. A review can still choose this rule.
- Load-based assignment. Deferred. No load signal is defined.
- A Tokio multithreaded runtime. Not the proposal. Tasks can move between threads, and the affinity rule would be a convention.
- An unbounded queue, or waiting forever when the queue is full. Rejected. Silent drop is rejected.
- A private ready queue that polls each already-ready task once and then takes one admission item. That queue would be a custom async runtime, which RFC-0001 excludes. On Tokio 1.54.1, `LocalSet` polled a self-waking task again before a later submission was spawned. That turn is not the rule.
- A `Send` owner that a task can drop on its reactor. Rejected. That drop would join the reactor thread to itself.
- An owner `Drop` that only joins and does not request stop. Rejected. An idle reactor would leave that join waiting.
- Using the pin's 0 and 10 second shutdown arguments as the OxVert deadline. Rejected. The owner supplies the deadline.

## Conformance tests and benchmarks

The names below are the contract. A test that requires the earlier scheduling turn is not part of this contract.

- `context_created_on_reactor_stays_there`: a context created on reactor A runs its callback on A.
- `off_reactor_contexts_use_round_robin`: contexts created off a reactor spread one by one across the configured reactors.
- `context_does_not_migrate`: after creation, later callbacks stay on the same reactor.
- `admission_full_rejects_and_keeps_existing`: when every permit is held, another submission returns an error and the held count stays the same.
- `spawned_tasks_keep_their_permits`: after every admission-queue item has been spawned, a new submission still fails until one live task finishes or is dropped.
- `wake_is_polled_while_admission_is_full`: a live task is woken while every permit is held. Tokio polls that task. The wake is not rejected, and the wrapper does not drop the waker.
- `permit_returns_when_the_task_finishes`: after a task returns `Poll::Ready`, a submission that the full set would have rejected is accepted.
- `submit_handle_cannot_shutdown`: the handle held by a task has no shutdown and no join. Dropping that handle leaves the reactor thread running.
- `shutdown_on_reactor_does_not_wait`: shutdown or join invoked on one of this runtime's reactor threads returns an error. The thread does not wait for itself.
- `shutdown_timeout_is_not_stopped`: a live task stays `Pending`. The owner calls shutdown with a short deadline from the creating thread. The call returns timed out, and the runtime still owns the reactor thread.
- `shutdown_after_timeout_joins_the_same_thread`: after a timed-out shutdown, a later join or shutdown from the creating thread returns Stopped and that same thread has exited. No replacement thread was started.
- `drop_after_shutdown_timeout_joins_the_same_thread`: shutdown returns timed out, and the creating thread then drops the owner. The drop returns only after that same thread has exited. The drop did not run on that reactor thread. The thread was not detached, and no replacement thread was started.
- `drop_without_shutdown_stops_the_reactor`: shutdown has not been called. A submit handle is still alive, and no task is running. Dropping the owner on the creating thread stops admission and returns only after the reactor thread has exited. A submission on the surviving handle is rejected. The handle does not keep the thread alive. A task that stays `Pending` is dropped on the reactor thread as part of the same stop. The drop does not wait for that task to return `Ready`.
- `shutdown_before_deadline_returns_stopped`: when the tasks are dropped or finish and the thread exits before the deadline, the call returns Stopped.
- `failed_startup_leaves_no_reactor_thread`: if a later reactor fails to start, no reactor thread from that attempt is still running.
- `unwind_panic_is_reported_and_reactor_continues`: a panicking poll is reported, that task is not polled again, and a later task on that reactor still runs, when unwind is enabled.
- `panic_while_full_returns_the_permit_and_restores_context`: every permit is held, and one live task's outermost poll panics. That task is not polled again. A submission that the full set would have rejected is then accepted. The next dispatched callback observes its own context id.
- `tokio_feature_allowlist_is_rt_sync_time`: the resolved runtime dependency enables `rt`, `sync`, and `time`; `full`, `macros`, `net`, and every other Tokio feature remain rejected by the boundary checker.

Benchmarks are RFC-0600. No figure here is a threshold.

## Migration / compatibility

There is no released runtime to migrate. Relation to the pin is RFC-0002.

## Unresolved questions

- The default reactor count. The implementation uses 1 provisionally; see "Pending correction for review".
- The queue capacity. The implementation uses 32 provisionally; see "Pending correction for review".
- Whether a later API has a default deadline, and what a caller must be able to express.
- Inline re-entry of the current context id is proposed in RFC-0101.
- The MSRV.

## Pending correction for review

The accepted text lists the default reactor count and the queue capacity as unresolved, and makes choosing them a non-goal. The implementation nevertheless has defaults: `Builder::new()` builds one reactor with an admission capacity of 32 permits per reactor. Both are configurable through `Builder::reactors` and `Builder::capacity`. This revision records those values as provisional defaults of the implementation, not as tuned or recommended values. A later measured revision may change them. The existing review rows do not approve this correction; a review must identify the commit containing it.

A second correction adds the internal entry point `create_deployment_context` under Assignment. The accepted rule binds a context created on a reactor to that reactor. Applied to deployments, it would put every child deployed from inside a Verticle on its parent's reactor, so the Verticles of one tree could never run in parallel. Draft RFC-0201 needs round-robin for deployment contexts, as the pinned Vert.x takes `next()` from its event-loop group. The implementation already has the round-robin path for off-reactor creation (`Shared::open_context(None)` in `schedule.rs`). The public assignment rules do not change. The existing review rows do not approve this correction either; a review must identify the commit containing it.

## Review record

Technical follow-up: [2026-12-10 agent review](../reviews/2026-12-10-m0-proposal-review.md). This is supporting evidence, not an acceptance decision.

| Date | Login | Decision | Reviewed commit | Pull request or issue |
|---|---|---|---|---|
| 2026-12-10 | kinhluan | Accepted | 1a67932ea517dc4a91a684b4e9c79217f4a5ab69 | https://github.com/kinhluan/oxvert/pull/1 |
| 2026-12-10 | kinhluan | Accepted | 5951e4c48d8ffc759a96aa1f1b9516f412a21da8 | https://github.com/kinhluan/oxvert/issues/2 |
| 2026-12-10 | kinhluan | Accepted | 0ca2738f622e71cacbc5402fc934b1739c0aad82 | https://github.com/kinhluan/oxvert/issues/4 |
| 2026-12-15 | kinhluan | Accepted | f6f3a68ee2490b466edea26795fe1e6e37f2b252 | https://github.com/kinhluan/oxvert/pull/15 |

The `1a67932ea517dc4a91a684b4e9c79217f4a5ab69` row records that commit only. Normative edits after that commit are not covered by that row. The latest row records the review of commit `5951e4c48d8ffc759a96aa1f1b9516f412a21da8`. The written review is [2026-12-10 LocalSet scheduling review](../reviews/2026-12-10-localset-scheduling-review.md). That review is not the decision.


Latest decision: the maintainer explicitly instructed Codex to record acceptance and commit/push this revision under RFC-0000's solo-maintainer procedure. Recorded on behalf of `kinhluan`; the agent's technical review is not the decision. Dependency order for this acceptance is RFC-0100, then RFC-0101; their other dependencies are already Accepted.

The accepted revision is `0ca2738f622e71cacbc5402fc934b1739c0aad82`. The [lifecycle correction technical review](../reviews/2026-12-10-lifecycle-correction-review.md) covers the implementation and API changes. The maintainer accepts the explicit relaxation from indefinite retention of every panic report to an entry-bounded queue with oldest-entry eviction and an observable dropped-report counter, as well as orphan-local cleanup, atomic close/admit, local destructor context, and StoppedWithFailures. Earlier acceptance rows cover only their own revisions. This recording change does not alter normative text.

Latest decision: the maintainer instructed Grok to record acceptance of the Tokio `time` feature under RFC-0000's solo-maintainer procedure. Recorded on behalf of `kinhluan`; the technical review is [2026-12-15 Tokio time and reactor-failure review](../reviews/2026-12-15-tokio-time-and-reactor-failure-review.md). This decision covers commit `f6f3a68` as merged in PR #15. The runtime feature set is `rt`, `sync`, and `time`. `time` supplies `sleep_until` so a current-thread reactor can wake at a deadline without blocking its thread. `full`, `macros`, `net`, and every other Tokio feature stay forbidden. Earlier rows cover only `rt` and `sync`. This row does not accept a shutdown change that closes root scopes, and it does not mark any RFC Implemented. This recording change does not alter normative text.

## References

- [m0-contracts.md](../upstream/m0-contracts.md)
- [vertx-pin.md](../upstream/vertx-pin.md)
- RFC-0002
- RFC-0003
- RFC-0101
- [oxvert-concept.md](../oxvert-concept.md) section 3.1

## Lifecycle correction

The bounded report policy and StoppedWithFailures text above revise the earlier contract. Approval of this revision must be identified by its reviewed commit in the Review record. The implementation's corresponding tests are fire_and_forget_panic_is_reported, panic_reports_are_bounded_ordered_and_drainable, zero_panic_report_capacity_counts_every_report, and panicked_reactor_rejects_submission_and_shutdown. The technical review is [lifecycle correction review](../reviews/2026-12-10-lifecycle-correction-review.md); it does not itself grant acceptance.
