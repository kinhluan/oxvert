# M0 deferred contracts coverage — technical note — 2026-12-15

Reviewer: Claude (agent). This note is technical evidence. It is not a maintainer decision and does not change any RFC status.

## Maintainer decision

On 2026-12-17, `kinhluan` accepted the coverage described below as sufficient for M0. This resolves the [deferred contracts checklist item](../roadmap.md#m0-acceptance-status). The remaining gaps stay with RFC-0006, RFC-0007, RFC-0103, and RFC-0109 for later work. This decision changes no RFC status.

## Question

[roadmap.md](../roadmap.md) and the [RFC index](../rfc/README.md) say: "Before M0 acceptance, also resolve 0006, 0007, 0103, and 0109. They can start as sections in the runtime and context RFCs." None of those four RFC files exists. This note checks whether the accepted RFCs and the code already settle the parts M0 needs, so that the maintainer can decide whether each item is resolved for M0 or needs its own RFC first.

Checked on `main` at `4c8cf68`.

## 0103 Task Scheduling — covered for M0

- RFC-0100 "Admission and wakes" and "Poll order": admission permits bound live tasks and submissions not yet spawned; a full admission returns `RuntimeError::AdmissionFull` and stores nothing; admitted submissions are handed to `spawn_local` in FIFO order; poll order after that belongs to Tokio, and the RFC deliberately sets no fairness bound.
- RFC-0101 defines the serialization unit (one outermost poll or synchronous callback) and the async interleaving contract.
- Conformance tests named in RFC-0100 exist, including `admission_full_rejects_and_keeps_existing` and the panic-while-full test.

Not covered, and not needed for M0: priorities, a worker pool (RFC-0104) and timers (RFC-0105), which the roadmap places in M3.

## 0109 Runtime Shutdown — covered for M0

- RFC-0100 "Owner and submit handle", "Shutdown", and "Resource limits and shutdown": caller-supplied deadline, rejection of new work, `TimedOut` meaning only that the caller stopped waiting, owner `Drop` joining from the creating thread, refusal of shutdown or join on a reactor thread, startup rollback, and `StoppedWithFailures`.
- Conformance tests include `shutdown_before_deadline_returns_stopped`, `drop_after_shutdown_timeout_joins_the_same_thread`, `drop_without_shutdown_stops_the_reactor`, `shutdown_on_reactor_does_not_wait`, and `failed_startup_leaves_no_reactor_thread`.

Open, but scoped to M1: whether shutdown closes root `ResourceScope`s ([RFD-0001](../rfd/0001-runtime-shutdown-and-root-scope.md), the proposed RFC-0100 amendment in RFC-0202).

## 0007 Safety Model — covered for M0

- RFC-0005: OxVert-owned core does not require `unsafe`; its metric table sets mandatory unsafe in core to 0.
- The workspace enforces it: `Cargo.toml` sets `unsafe_code = "deny"` for every crate. A target that needs `unsafe` must opt out explicitly. No library crate does; the benchmark example `crates/oxvert/examples/m0_baseline.rs` is the only opt-out.
- Thread ownership: RFC-0101 splits a `!Send` local handle from a `Send` enqueue handle; RFC-0100 makes the runtime owner `!Send` and confines shutdown, join, and drop to the creating thread.

Not covered: the opt-out rule ("`#![allow(unsafe_code)]` plus a SAFETY comment per block") lives only in a `Cargo.toml` comment, not in an RFC. Its only user is that benchmark example.

## 0006 Error & Failure Model — covered for M0 except propagation

- Typed errors: `RuntimeError` (`crates/oxvert-core/src/runtime.rs`) has one variant per rule in RFC-0100, RFC-0101 and RFC-0202: `AdmissionFull`, `Rejected`, `OnReactor`, `WrongContext`, `NotOnReactor`, `LocalsBusy`, `Closed`, `Failed`, `ReentrantClose`.
- Panic isolation: RFC-0100 "Panic" and RFC-0101's unit boundary — on unwind, the panicked task is retired, its permit returns, the current context is restored, and the panic is reported on that context through an entry-bounded report queue with a dropped-report counter. On abort, the process ends.
- Reactor failure: `RuntimeError::Failed` for submissions to a failed reactor, and for ResourceScope close waiters (RFC-0202).

Not covered: propagation of a task's own error to whoever submitted it. In M0 this has no subject: `execute`, `spawn_local`, and `spawn` take futures and callbacks with output `()` and return only a submission error. Result-carrying work arrives with request/reply messaging (M2) and lifecycle results (M1 deployment). A propagation rule belongs with those RFCs.

## Summary

| Item | M0 part settled in | Gap | Gap blocks M0? |
|---|---|---|---|
| 0103 | RFC-0100, RFC-0101 | Priorities, workers, timers | No (M3) |
| 0109 | RFC-0100 | Root-scope close on shutdown | No (M1, RFD-0001) |
| 0007 | RFC-0005, RFC-0100, RFC-0101, workspace lint | Unsafe opt-out rule is only a comment | No (only a benchmark example opts out) |
| 0006 | RFC-0100, RFC-0101, RFC-0202, `RuntimeError` | Error propagation of task results | No (M0 has no result-carrying API) |

Technical result: each of the four items is settled for M0 by an accepted RFC. Deciding whether that satisfies the roadmap condition is the maintainer's call. If it does, the roadmap can say so and point here. The gaps above should be carried into RFC-0006, RFC-0007, RFC-0103 and RFC-0109 when those files are written.

## Maintainer decision

| Date | Reviewer | Decision | Reviewed commit | PR / issue |
|---|---|---|---|---|
| 2026-12-17 | kinhluan | Settled for M0 | a7d248d5990aabfb634fbfd1fce1bfc1155a9673 | https://github.com/kinhluan/oxvert/issues/24 |

The maintainer accepted the scope above: 0006, 0007, 0103 and 0109 are settled for M0 by the accepted RFC sections this note lists. Recorded on behalf of `kinhluan`; this note's technical review is not the decision. The decision covers M0 only. It does not accept RFC-0006, RFC-0007, RFC-0103 or RFC-0109, which have no files yet, and it does not accept any pending correction in RFC-0100 or RFC-0202. The gaps in the summary table remain assigned to later milestones and must be covered by those RFCs before a later feature depends on them. Adding this section does not change the technical content above.
