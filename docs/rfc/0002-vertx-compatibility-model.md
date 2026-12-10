# RFC-0002 — Vert.x Compatibility Model

- Status: Proposed
- Authors:
- Created: 2026-12-10
- Updated: 2026-12-10
- Depends on: 0001
- Tracking issue:
- Upstream reference (tag/commit/path): the pin in [vertx-pin.md](../upstream/vertx-pin.md). Observations are in [m0-contracts.md](../upstream/m0-contracts.md). This RFC does not restate the tag or commit.

## Summary

This RFC proposes which Vert.x 5.2.4 behaviors OxVert will reproduce, which it will diverge from, and which it defers. The matrix is a proposal. It is not an accepted decision, and [m0-contracts.md](../upstream/m0-contracts.md) keeps every OxVert decision at undecided until a review accepts the RFC that owns the row.

## Motivation

Callers need one place that says what "compatible with the pin" means. Copying the upstream note into a design would hide the difference between an observation and a choice.

## Goals and non-goals

Goals:

- Map each M0-relevant observation to reproduce, diverge, defer, or out of scope.
- Point the OxVert side of a row at RFC-0100 or RFC-0101 when that RFC holds the proposal.
- State that 4.5.37 was not read and is not evidence for these rows.

Non-goals:

- Accepting the matrix or the runtime proposals.
- Claiming Java API compatibility or a wire protocol.
- Copying Vert.x source.
- Choosing reactor count, queue capacity, a shutdown duration, or an MSRV.

## Upstream behavior and compatibility

Observations live in [m0-contracts.md](../upstream/m0-contracts.md). The version lives in [vertx-pin.md](../upstream/vertx-pin.md). This section does not replace either file. If a row below and the upstream note disagree about what the pin does, the upstream note wins.

## Proposed design

The proposal is the matrix. "Relation" is the claim under review, not a result from a running OxVert build.

| Area | Pinned observation | OxVert proposal | Relation |
|---|---|---|---|
| Context stays on one event loop | Execution model: the executor is stored for the context | One reactor for the life of the context (RFC-0100) | Reproduce the affinity |
| Assignment off a reactor | Execution model: `stickyEventLoop()` by thread id, or `EXTERNAL` when a provider returns an executor | Round-robin across reactors. No `EXTERNAL`. No cache by thread id | Diverge |
| Assignment on a reactor thread | Execution model: the current executor | The same reactor | Reproduce |
| Worker-thread assignment | Execution model: `eventLoopGroup.next()` and `WORKER` | No worker-context assignment in M0 | Defer |
| `runOnContext` | Context ordering: schedule after the current execution | Always enqueue (RFC-0101) | Reproduce |
| `execute` on the owning thread | Context ordering: run inline when `executor().inThread()` is true | Inline only when the target context id is already current. Another context on the same reactor enqueues (RFC-0101) | Diverge |
| A second task | Context ordering: another scheduled `Runnable`. Those types have no `.await` | The outermost poll's return ends the unit. An inline callback stays inside that unit. `.await` suspends only when the operand returns `Poll::Pending` (RFC-0101) | Diverge |
| Context-local state | Context-local state: one array per context; `duplicate` gets a new array | One store per context. A `Send` handle cannot read it (RFC-0101) | Reproduce the isolation |
| Same-context reply | Same-context request/reply: `reply` takes no lock | The reply is a later task. No context-wide lock is held when the sender's poll returns `Poll::Pending` (RFC-0101) | Reproduce the outcome |
| Event-loop queue full | Non-findings: no reject-versus-wait policy was specified for the event loop | Admission permits bound live tasks. A full admission state rejects a new submission and does not drop a wake (RFC-0100) | New |
| Worker-pool rejection | Blocking: a rejected pool fails with `RejectedExecutionException` | No M0 worker pool | Defer |
| Shutdown bound | Cleanup: worker pools close, then `shutdownGracefully(0, 10, SECONDS)` | Only the owner, on the creating thread, may shutdown, join, or drop-join. A task holds a submit handle. A timeout means the owner stopped waiting and the runtime still owns the thread. Dropping the owner requests stop, then joins that thread from the creating thread, including when shutdown was never called. It does not detach the thread (RFC-0100). The 0 and 10 second arguments are not adopted | Diverge on the value |
| Panic | Non-findings: `reportException`; no unwind policy | `catch_unwind` around the outermost poll or callback when unwind is enabled. The task is retired, its permit returns, and the current context is restored. `panic=abort` aborts the process (RFC-0100) | New |
| Public verticle states | Deployment lifecycle: no public `CREATED`…`FAILED` enum | Not M0 | Defer |
| Rollback cleanup | Deployment lifecycle: `cleanup` runs only when the child undeploy result succeeded | Not M0 | Defer |
| 4.5.37 | Non-findings: that tree was not checked out | Not a target of this matrix | Out of scope |
| Java API and wire protocol | Not an OxVert goal (RFC-0001) | No compatibility claim | Diverge |
| Upstream source | The pin is evidence | Do not copy Vert.x source into the repository | Constraint |

RFC-0100 and RFC-0101 are Draft proposals. Listing them here does not accept them.

Next step: request review under RFC-0000. The proposal is already written from the upstream notes. Review is the remaining step.

## Public API and examples

None. This RFC does not add a type or a function.

## Normative semantics and invariants

- A compatibility claim names a row in this matrix and the upstream section that row cites.
- A row marked Diverge, New, Defer, or Out of scope is not a claim that OxVert matches the pin.
- Behavior of tag 4.5.37 is not evidence for a row.
- The decision column in [m0-contracts.md](../upstream/m0-contracts.md) stays undecided until the RFC that owns the row is Accepted.
- This file stays Draft until its review record sets another status.

## Concurrency, ownership and failure modes

The concurrency proposals are RFC-0100 and RFC-0101. This RFC only classifies them against the pin.

## Resource limits and shutdown

The shutdown row is a classification. The deadline is not chosen here. See RFC-0100.

## Compile-time and runtime impact

None. This RFC adds no dependency.

## Security and observability

None for this draft.

## Alternatives and trade-offs

Treating the upstream note as the design was rejected. The note records what Vert.x does, including paths this proposal does not port (`EXTERNAL`, sticky thread id, virtual threads, the 0 and 10 second shutdown arguments).

Claiming compatibility with 4.5.37 was rejected because that tree was not read.

## Conformance tests and benchmarks

- The future tests named in RFC-0100 and RFC-0101 cover the rows those RFCs own.
- No test in this change runs OxVert against a Vert.x process. Nothing in the workspace implements the matrix.
- A later test that claims Reproduce must cite the row and the section in [m0-contracts.md](../upstream/m0-contracts.md). A test must not cite a Diverge or Defer row as a match.

## Migration / compatibility

There is no released OxVert API to migrate.

## Unresolved questions

Reactor count, queue capacity, the caller's shutdown deadline, and the MSRV are not chosen. They stay unresolved in RFC-0100.

## Review record

Technical follow-up: [2026-12-10 agent review](../reviews/2026-12-10-m0-proposal-review.md). This is supporting evidence, not an acceptance decision.

None. Status stays Draft until a reviewer writes a row here with the date, login, decision, the commit that was reviewed, and a pull-request or issue id. The commit that adds the row is found from Git history and is not written into the row. An agent note is not a review record.

## References

- [vertx-pin.md](../upstream/vertx-pin.md)
- [m0-contracts.md](../upstream/m0-contracts.md)
- RFC-0001
- RFC-0100
- RFC-0101
