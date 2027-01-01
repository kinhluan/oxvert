# OxVert Roadmap

**Status:** M0 code is in place and M1 is in progress; M0 is not yet accepted. See [M0 acceptance status](#m0-acceptance-status).

Derived from [oxvert-concept.md](oxvert-concept.md) sections 6, 7, 8, and 10. Version labels are indicative. The week sequence is a planning estimate, not a commitment.

## Milestones

| Milestone | Scope | Indicative version |
|---|---|---|
| M0 | Reactor, Runtime, Context; execution proof | 0.0.1 |
| M1 | ResourceScope, Verticle, deployment | 0.0.2 |
| M2 | Local Event Bus | 0.0.3 |
| M3 | Timer, worker pool, scheduling | 0.0.4 |
| M4 | Backpressure, cancellation, timeout hardening | 0.0.5 |
| M5 | Validated reactive foundation | 0.1.0 |
| Later | TCP/HTTP; Vert.x bridge; distributed bus; production hardening | 0.2–0.5 (tentative) |

Releases are Git tags and GitHub releases; crates are not published to crates.io. A milestone's version is tagged only when the milestone is accepted. Before that, pre-releases may be tagged:

| Tag | When |
|---|---|
| v0.0.1-alpha.1 | M0 code done, M0 acceptance still open |
| v0.0.1 | M0 accepted, including the Linux timing and build baselines |
| v0.0.2-alpha.1 | Verticle and deployment run end to end |
| v0.0.2 | M1 accepted |
| v0.0.3 | M2 (local Event Bus) accepted |

See [CHANGELOG.md](../CHANGELOG.md).

Minimal timer, worker, and cancellation behavior may be needed earlier for lifecycle tests. Bounded admission and cleanup must be designed before messaging, not retrofitted at M4.

Indicative eight-week sequence: week 1 research and RFCs; week 2 reactor; week 3 context; week 4 scheduler, timer, and worker; week 5 resource lifecycle; week 6 deployment; week 7 local bus; week 8 validation. Version labels and week order can be reconciled after RFC dependencies are resolved.

## Initial RFC batch

Numbered ranges are reserved planning identifiers. Avoid writing every RFC upfront. IDs stay stable once published.

| Order | RFC | Prerequisite | Exit criterion |
|---|---|---|---|
| 1 | 0000 RFC Process | None | Review and status process |
| 2 | 0001 Design Principles | 0000 | Agreed goals and non-goals |
| 3 | 0002 Vert.x Compatibility Model | 0001 | Pinned upstream and compatibility matrix |
| 4 | 0003 Architecture & Module Boundaries | 0001, 0002 | Module graph |
| 5 | 0005 Compile-time Efficiency | 0003 | Compile-time design constraints |
| 6 | 0100 Multi-Reactor Runtime | 0002, 0003 | Reactor and runtime contract |
| 7 | 0101 Context Execution Semantics | 0100 | Affinity, serialization, and interleaving contract |
| 8 | 0600 Benchmark Methodology | 0005, 0100, 0101 | Reproducible baseline methodology |

The existing accepted RFCs cover the minimum error, safety, scheduling, and shutdown contracts for M0. The [coverage note](reviews/2026-12-15-m0-deferred-contracts-coverage.md) maps each requirement to its source and lists the work deferred to later milestones.

## Startup sequence

1. Confirm the concept and keep vision, architecture, and roadmap derived from it.
2. Pin an upstream Vert.x release and write source-backed research notes.
3. Create the RFC index and template, then draft the initial batch in dependency order.
4. Initialize a minimal Cargo workspace and CI baseline.
5. Review runtime and context contracts, then implement the M0 proof and conformance tests.
6. Record measurements and revise the architecture before expanding scope.

Steps 5 and 6 wait for the M0 gate below. HTTP, cluster, and the compile-time thresholds in the concept are not in the startup plan.

## Later

TCP, HTTP, a Vert.x bridge, a distributed bus, and production hardening are later work. The aspirational build and startup thresholds in the concept are not measured and are not CI gates. They are not in the startup plan.

## Open decisions

| Decision | Current direction |
|---|---|
| Upstream baseline | Version source is [vertx-pin.md](upstream/vertx-pin.md). RFC-0002 is Accepted and records the compatibility matrix |
| Async context serialization | RFC-0101 Accepted: one outermost poll or callback. An inline callback stays inside that unit. `.await` suspends only on `Poll::Pending` |
| Reactor assignment | RFC-0100 Accepted: stay on the current reactor, otherwise round-robin |
| Send / !Send API | RFC-0101 Accepted: a `!Send` local handle and a `Send` enqueue handle |
| Event bus payload | Typed boundary; erased or encoded core still to benchmark |
| Queue saturation | RFC-0100 Accepted: admission permits bound live tasks and submissions not yet spawned. A wake is the task's Tokio `Waker`. Poll order belongs to Tokio |
| Shutdown | RFC-0100 Accepted: a deadline supplied by the owner on the creating thread. A task holds a submit handle. A timeout still owns the reactor thread. Dropping the owner requests stop, then joins from the creating thread, even when shutdown was never called. The duration is not chosen |
| Panic isolation | RFC-0100 Accepted: `catch_unwind` when unwind is enabled. The task is retired, its permit returns, and the current context is restored |
| License | Apache-2.0 approved by the project owner; review third-party obligations before incorporating upstream code |
| MSRV and platforms | Rust 2024 proposed; exact MSRV and support matrix open |
| Name availability | OxVert chosen; crates.io and trademark availability not verified |
| Performance | RFC-0600 is Accepted. It defines the measurement method and the M0 harness. The first record (2026-12-13, macOS M1) gives an idle RSS baseline; its idle CPU record is incomplete; startup and dispatch were unstable across runs |
| Build system | Cargo owns the lockfile and stays the compatibility build. Bazel tests the workspace beside Cargo. Remote cache, remote execution, and a measured compilation baseline are later |

## M0 start gate

This gate allowed M0 code to start. It is not M0 acceptance; see [M0 acceptance status](#m0-acceptance-status). M0 code starts after all of the following are true. They are true:

- [x] `docs/upstream/vertx-pin.md` names a verified tag and commit
- [x] RFC-0000, RFC-0001, RFC-0003, and RFC-0005 are Accepted, and each review record matches that status
- [x] RFC-0002, RFC-0100, and RFC-0101 are Accepted. Each contains a proposed design, invariants, and conformance tests, and each review record matches that status
- [x] RFC-0002, RFC-0100, and RFC-0101 have a review record, and that review has set their status to Accepted
- [x] Workspace `cargo test --workspace` passes
- [x] Reviewer `kinhluan` accepted the runtime and context contracts in those review records

## Resource efficiency validation

M0 acceptance includes reproducible startup-to-ready, idle RSS, idle CPU, and simple context-dispatch baselines, recording reactor count, features, hardware, and container limits. These measurements do not add numerical pass/fail thresholds before budgets are reviewed. Loaded RSS, CPU time per operation, throughput, and p99 latency expand with lifecycle and messaging workloads. See [concept section 5](oxvert-concept.md#5-build--runtime-efficiency).

Reserved RFC-0613 covers runtime resource budgets; RFC-0614 covers initialization and optional build-time preparation. Neither adds a prerequisite for starting M0.

## M0 acceptance status

Checked against the M0 acceptance checklist in [concept section 7](oxvert-concept.md#7-milestones-and-delivery-plan), the resource efficiency validation above, and the deferred contracts listed under the initial RFC batch.

- [x] Configured reactor count, clean initialization and rollback (RFC-0100)
- [x] Stable context-to-reactor affinity, context-local isolation, serialization unit and async interleaving contract (RFC-0101)
- [x] Cross-context dispatch and same-context re-entry tests
- [x] Panic behavior tested under unwind; abort policy stated (RFC-0100)
- [x] Bounded admission; no silent unbounded growth (RFC-0100)
- [x] Graceful shutdown, rejection of new work, no orphan reactor threads (RFC-0100)
- [x] Idle RSS baseline ([2026-12-13 macOS M1](benchmarks/results/2026-12-13-m0-runtime-macos-m1.md))
- [ ] Idle CPU baseline. Reopened on 2027-01-01: the existing records omit the CPU-time numerator and wall-time denominator RFC-0600 requires. The harness now prints them; a new record is needed
- [ ] Reproducible startup-to-ready, process cold start, and context-dispatch baselines. The macOS record is unstable across runs; RFC-0600 needs a Linux machine with CPU pinning and a fixed frequency governor. Three GitHub-hosted Linux VM records ([2026-12-18](benchmarks/results/2026-12-18-m0-runtime-github-linux-vm.md)) are stable within a job but land on different CPU models across jobs; a [pending RFC-0600 correction](rfc/0600-benchmark-methodology.md#pending-correction-for-review) proposes accepting M0 on a timing record instead of a timing baseline.
- [ ] Reproducible clean and incremental build baseline. Not measured; RFC-0600 defines the build workloads; use the proposed [build procedure](benchmarks/build-workloads.md) after review. That procedure now proposes allowing a hosted VM, with limits on use in the [pending RFC-0600 correction](rfc/0600-benchmark-methodology.md#build-baseline-separate-decision)
- [x] On 2026-12-17, maintainer `kinhluan` [accepted the existing coverage](reviews/2026-12-15-m0-deferred-contracts-coverage.md#maintainer-decision) of RFC-0006, RFC-0007, RFC-0103, and RFC-0109 for M0 only.

M0 is accepted when every item is checked on a commit with green CI. No numerical budget is part of acceptance.

## Current work

M0 runtime and context code is in `oxvert-core`, as RFC-0100 and RFC-0101 specify. M1 has started: RFC-0202 (ResourceScope) is Accepted and implemented in `oxvert-core`; its move to Implemented waits for the accepted `!Send` registration (`spawn_local`, `on_close_local`) to be implemented and for an RFC-0000 rule for recording Implemented. Whether runtime shutdown closes root scopes is discussed in [RFD-0001](rfd/0001-runtime-shutdown-and-root-scope.md). RFC-0200 (Verticle Model) and RFC-0201 (Deployment Engine) now have Draft proposals; their behavior is not accepted and implementation must wait for review.
