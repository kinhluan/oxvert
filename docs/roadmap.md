# OxVert Roadmap

**Status:** Draft / pre-implementation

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

Before M0 acceptance, also resolve the minimum error, safety, scheduling, and shutdown contracts (0006, 0007, 0103, 0109). They can start as sections inside the runtime and context RFCs.

## Startup sequence

1. Confirm the concept and keep vision, architecture, and roadmap derived from it.
2. Pin an upstream Vert.x release and write source-backed research notes.
3. Create the RFC index and template, then draft the initial batch in dependency order.
4. Initialize a minimal Cargo workspace and CI baseline.
5. Review runtime and context contracts, then implement the M0 proof and conformance tests.
6. Record measurements and revise the architecture before expanding scope.

Steps 5 and 6 wait for the M0 gate below. HTTP, cluster, Bazel, and the compile-time thresholds in the concept are not in the startup plan.

## Later

TCP, HTTP, a Vert.x bridge, a distributed bus, production hardening, and Bazel are later work. The aspirational build and startup thresholds in the concept are not measured and are not CI gates. They are not in the startup plan.

## Open decisions

| Decision | Current direction |
|---|---|
| Upstream baseline | Vert.x 5.2.4, commit 52484be1a68f5edf858809e093ef98453af434e5, recorded in docs/upstream/vertx-pin.md. RFC-0002 has not written the compatibility matrix |
| Async context serialization | Critical unresolved semantic choice |
| Reactor assignment | Candidate round-robin; load and fairness policy open |
| Send / !Send API | Define local versus cross-thread handles |
| Event bus payload | Typed boundary; erased or encoded core still to benchmark |
| Queue saturation | Reject, await, or another explicit policy; never silent loss by default |
| Shutdown | Drain and cancel deadlines, and blocking-task handling, are open |
| Panic isolation | Depends on unwind strategy and task boundaries |
| License | Apache-2.0 proposed; review before copying upstream code |
| MSRV and platforms | Rust 2024 proposed; exact MSRV and support matrix open |
| Name availability | OxVert chosen; crates.io and trademark availability not verified |
| Performance | No benchmark or implementation results yet |
| Build system | Cargo baseline first; Bazel later |

## M0 gate

M0 code starts in a separate plan after all of the following are true:

- [x] `docs/upstream/vertx-pin.md` names a verified tag and commit
- [x] RFC-0000, RFC-0001, RFC-0003, and RFC-0005 exist as Draft
- [x] RFC-0100 and RFC-0101 exist and their design sections are still unwritten
- [x] Workspace `cargo test --workspace` passes
- [ ] A reviewer accepts the runtime and context contracts

## Next plan

The next plan is `M0 reactor and context`. It may add code under `crates/oxvert-core` only after a reviewer accepts contracts for:

- assigning a context to one reactor for the life of that context
- the serialization unit: a synchronous callback or poll, or a whole asynchronous task
- the `Send` / `!Send` boundary of a handle
- a bounded queue policy
- shutdown that rejects new work and leaves no reactor thread behind
- panic behavior under the chosen unwind or abort policy

That plan adds Tokio with the features RFC-0100 names explicitly, and it adds tests for the M0 checklist in concept section 7. This startup plan does not implement that code.
