# OxVert — Project Concept & RFC Planning Guide

**Status:** Draft / pre-implementation  
**Repository:** https://github.com/kinhluan/oxvert.git  
**Architecture reference:** the verified pin in [vertx-pin.md](upstream/vertx-pin.md). This page does not restate the tag or commit.
**Language:** Rust, edition 2024 (proposed)  
**Working name history:** Ganglia → OxVert

> Inspired by Vert.x. Built for Rust.

## 1. Vision

OxVert is a Rust-native reactive application toolkit inspired by Eclipse Vert.x. It aims to unify context-oriented concurrency, event-driven communication, deployment lifecycle and resource ownership without sacrificing Rust's memory safety or developer productivity.

**Fast to compile. Fast to start. Fast to react. Built to scale.**

The name combines Ox (oxide, evoking Rust) and Vert (Vertex, Verticle and Vert.x). OxVert is an independent project, not an official Eclipse Vert.x port.

### Design principles

- Port the semantics, not the implementation.
- Strongly typed public APIs, selectively type-erased internals.
- Context-oriented concurrency rather than a thin wrapper over Tokio.
- Explicit lifecycle and bounded resource consumption.
- Compile-time efficiency as a first-class engineering constraint.
- Quarkus-inspired resource efficiency: fast startup, a small runtime footprint, and measured CPU and memory costs without sacrificing build feedback.
- Minimal default dependencies; optional integrations.
- Specification-driven engineering: upstream research → RFC → implementation → conformance tests → benchmarks.
- Rust-native async/await, ownership and error handling; do not recreate Java abstractions unnecessarily.

### Non-goals for the initial release

No custom async runtime, full Java API compatibility, HTTP framework, ORM, distributed cluster, mandatory procedural macros or Mutiny clone. Do not claim wire compatibility, production readiness or performance superiority without evidence.

## 2. Upstream reference strategy

The only version source is [vertx-pin.md](upstream/vertx-pin.md). That note records the primary tag and commit, the secondary tag and commit, the license, and the source paths. If this concept and the pin disagree about a version, the pin wins. Use the primary pin as the reference, and the secondary pin for established behavior and Quarkus integration.

Study the public contracts and corresponding implementations of Vertx, Context, ContextInternal, Verticle, deployment management, EventBus, MessageConsumer, worker execution and resource cleanup. Internal class names differ by version; verify against the pinned source rather than relying on historical names such as EventLoopContext.

| Vert.x subsystem | OxVert strategy |
|---|---|
| Multi-reactor execution | Reproduce execution semantics using Tokio |
| Context | Implement affinity, dispatch and local state |
| Verticle and deployment | Implement Rust-native lifecycle |
| Event Bus | Local first; distributed transport later |
| Future / Promise | Rust Future, Result, oneshot, join/try_join |
| Netty | Tokio / Mio, no direct Netty port |
| Worker pool / timers | Tokio primitives with explicit policy |
| Buffer | bytes::Bytes |
| ReadStream / WriteStream | Stream, Sink, AsyncRead/AsyncWrite as appropriate |
| Shared data | Explicit local map, lock and counter contracts |
| HTTP / WebSocket / TCP / UDP / DNS | Optional networking modules |
| File system | Async filesystem integration later |
| SQL / Redis / gRPC | SQLx / redis-rs / Tonic integrations |
| Web | Hyper / Axum integration |
| Metrics / tracing | tracing, metrics, OpenTelemetry integrations |
| Cluster manager / HA | Later RFCs; transport and membership contracts |
| Virtual threads | No direct port required |

## 3. Architecture

```text
                 Application / oxvert facade
                   |                  |
             Deployment            Event Bus
                   |                  |
                Verticle              |
                   +--------+---------+
                            |
                         Context
                    /       |       \\
               Resource  Scheduler  Timer / Worker
                            |
                         Runtime
                            |
                    Dedicated Reactors
                            |
                     Tokio / OS I/O
```

Networking, clustering and observability are optional extensions. The core must not depend on them.

### 3.1 Reactor and runtime

Initial candidate: one dedicated OS thread per reactor, each running a Tokio current-thread runtime and LocalSet. A context is assigned to a reactor for its lifetime. Runtime owns startup, assignment, cross-thread dispatch and shutdown.

Alternatives: Tokio multithread runtime (task migration complicates affinity); custom Mio runtime (high implementation and maintenance cost). Adopt Tokio first; do not build a general runtime abstraction until a concrete need emerges. Avoid unnecessary leakage of Tokio internals into the public API.

### 3.2 Context — the central contract

Specify thread affinity, context identity, context-local state, propagation, dispatch ordering, cancellation, resource ownership and blocking offload. Thread affinity is not equivalent to serial completion of async handlers: futures can interleave at await points. Define whether the unit of serialization is a synchronous callback/poll or a whole asynchronous operation. Avoid holding a context-wide lock across await; same-context request/reply must not deadlock. Decide Send versus !Send boundaries and how local state may be accessed safely. Document reentrancy and fairness explicitly.

### 3.3 Scheduler, worker pool and timers

Define bounded task admission, fairness, cross-context dispatch and event-loop lag detection. Blocking operations must run outside reactor threads; define worker capacity, queue limits and completion dispatch back to the originating context. Tokio spawn_blocking cannot generally cancel a task already running; shutdown policy must account for that. Timers need cancellation, periodic scheduling policy and missed-tick behavior.

### 3.4 Verticle and deployment

A Verticle is a deployment unit, not necessarily a pure actor. Support start/stop, deployment IDs, instance configuration, failure handling and cleanup. Proposed lifecycle: CREATED → STARTING → RUNNING → STOPPING → STOPPED, with FAILED paths and rollback of partially started resources. Specify factory/instance creation and concurrent deploy/undeploy behavior.

### 3.5 Resource lifecycle

ResourceScope tracks consumers, timers, child tasks, sockets and other owned resources. Undeployment should stop admission, cancel or drain owned work according to policy, close resources and report failures. Define cleanup ordering, deadlines, idempotency and behavior for orphan tasks. Rust Drop alone is insufficient for asynchronous cleanup.

### 3.6 Local Event Bus

Implement local messaging before network transport. Required operations: send (one eligible consumer), publish (all eligible consumers), request/reply (correlated response with timeout). Define address and consumer registry, dispatcher, consumer selection, bounded mailbox, reply registry, codec, headers, delivery options and interceptor hooks.

Use typed APIs at boundaries and a common internal envelope where beneficial. Evaluate Bytes for encoded messages versus type-erased in-process payloads to avoid needless serialization. Specify ordering scope, registration races, no-handler errors, mailbox saturation, late replies, cancellation and cleanup. Do not promise exactly-once delivery. At-most-once is a proposed baseline, subject to precise specification. Distributed transport is deferred.

### 3.7 Illustrative API (not implemented)

```rust
let runtime = OxVert::builder()
    .event_loop_threads(4)
    .build()?;
let context = runtime.create_context();
context.run(|| println!("Hello from OxVert")).await?;
```

Later API sketches: `runtime.deploy(verticle).await`, `runtime.undeploy(id).await`, `bus.consumer(address, handler).await`, `bus.send(...)`, `bus.publish(...)`, `bus.request::<Req, Res>(...).await`. Signatures, trait object compatibility and Send bounds are RFC decisions, not stable API commitments.

## 4. Repository and build strategy

Start with three crates, not the eventual full ecosystem.

```text
oxvert/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── README.md
├── LICENSE
├── crates/
│   ├── oxvert/                 # facade
│   ├── oxvert-core/src/
│   │   ├── reactor/
│   │   ├── runtime/
│   │   ├── context/
│   │   ├── scheduler/
│   │   ├── worker/
│   │   ├── timer/
│   │   ├── resource/
│   │   ├── verticle/
│   │   └── deployment/
│   └── oxvert-eventbus/src/     # registry, dispatcher, envelope, codec
├── docs/
│   ├── README.md
│   ├── vision.md
│   ├── architecture.md
│   ├── roadmap.md
│   ├── rfc/README.md
│   ├── rfc/TEMPLATE.md
│   ├── adr/
│   ├── upstream/
│   ├── specifications/
│   └── benchmarks/
├── examples/
├── benchmarks/
├── tests/
├── scripts/
└── .github/workflows/
```

Dependency direction: oxvert → oxvert-core and oxvert-eventbus → oxvert-core → Tokio. Add optional oxvert-net, oxvert-http, oxvert-web, oxvert-cluster, oxvert-bridge, oxvert-metrics and oxvert-macros only when justified. Cargo owns the lockfile and stays the compatibility build. Bazel builds and tests the workspace beside Cargo. Remote cache, remote execution, and a measured compilation baseline come later. Project license: [Apache-2.0](../LICENSE), approved by the project owner. Third-party code retains its own license obligations; review those before incorporating upstream code.

## 5. Build & Runtime Efficiency

### Resource efficiency — inspired by Quarkus

Quarkus separates build-time augmentation from runtime execution, moving metadata processing out of application startup. OxVert adopts this as a design inspiration rather than a compatibility target. Rust already produces native binaries; an additional augmentation framework is not assumed necessary. See [Quarkus extension architecture](https://quarkus.io/guides/writing-extensions/).

- Prefer explicit module and handler registration over runtime discovery. Prepare immutable metadata ahead of startup where useful. Build-time generation stays optional and requires measured benefits that justify its compilation and maintenance costs; mandatory procedural macros remain a non-goal.
- Keep integrations optional and default features small. Runtime startup should initialize only enabled services. Keep environment-dependent configuration, secrets, sockets, and threads in runtime initialization.
- Budget reactor and worker counts, queue capacity, in-flight tasks and requests, and future connection pools. Evaluate defaults against container CPU and memory limits; more reactors are not automatically faster.
- Wait for events when idle. Avoid busy polling and unnecessary background wakeups. Measure allocation, payload copying, and scheduling overhead on frequently executed paths before optimizing them.
- Evaluate trade-offs explicitly: batching can reduce CPU cost while increasing latency; caching can reduce CPU cost while increasing memory. Preserve fairness, cancellation, and context semantics.

Measure process start to application readiness, first-operation latency, idle and loaded RSS, peak RSS, idle CPU over a stated interval, CPU time per completed operation, throughput, and p50/p99 latency. Record workload, offered load, errors, warmup, reactor count, feature set, container limits, and hardware alongside the existing build environment. Compare identical workloads against Tokio-native baselines. RSS covers process memory beyond allocator statistics; see [Quarkus performance measurement](https://quarkus.io/guides/performance-measure/).

M0 establishes startup, idle RSS, idle CPU, and simple context-dispatch baselines. Loaded and saturation measurements expand as lifecycle and messaging become available. No runtime resource thresholds become acceptance or CI gates until repeatable baselines and an explicit review establish budgets. Fast startup, low memory, low CPU, throughput, and build speed are separate goals; report regressions and trade-offs rather than claiming all improve together.

### Compile-time engineering

- Enable only required Tokio features; avoid tokio/full by default. Candidate dependencies: tokio, bytes, thiserror, tracing, tokio-util; each requires justification.
- Avoid generic propagation through the entire stack. Use type erasure or non-generic internal functions where measured benefits outweigh allocation/dispatch costs.
- No mandatory procedural macros; avoid unnecessary unsafe code in OxVert-owned core.
- Measure crate boundaries rather than assuming more crates always improve builds.
- Use cargo check for fast feedback; compare clean and incremental cargo build with cargo --timings (i.e. cargo build --timings).
- Evaluate sccache for cacheable builds, Cranelift for development, and platform-appropriate linkers (LLD/mold where supported). Measure independently; sccache and incremental compilation have compatibility limitations. Bazel reduces repeated work, not necessarily cold compiler cost.

Candidate Cargo profiles (benchmark before adopting):

```toml
[profile.dev]
opt-level = 0
debug = 1
incremental = true
codegen-units = 256
lto = false

[profile.release]
opt-level = 3
lto = "thin"
codegen-units = 16
```

| Metric | Aspirational target, not measured |
|---|---|
| Clean sample application build | < 30 s |
| Incremental business logic build | < 1 s |
| Incremental event handler build | < 2 s |
| Cold startup | < 50 ms |
| Mandatory procedural macros | 0 |
| Mandatory unsafe in OxVert-owned core | 0 |

Record CPU, OS, Rust version, linker, profile, dependency versions, cache state and workload. Track clean, warm, incremental and CI builds separately. Include binary size, dependency count and compile-time regression checks. Do not impose timing thresholds until a reproducible baseline exists.

## 6. RFC governance and complete backlog

The numbered ranges below supersede earlier sequential numbering proposals. They are reserved planning identifiers, not accepted RFCs. Avoid writing all RFCs upfront. Split or merge as evidence warrants; maintain stable IDs once published.

### 0000–0099 Foundation

| ID | Title | Scope |
|---|---|---|
| 0000 | RFC Process | Status, review, acceptance, supersession |
| 0001 | Design Principles | Vision, goals, non-goals |
| 0002 | Vert.x Compatibility Model | Pinned upstream, semantics and divergences |
| 0003 | Architecture & Module Boundaries | Dependency graph, crate boundaries |
| 0004 | Public API Design | Naming, traits, ownership, Send bounds |
| 0005 | Compile-time Efficiency | Architectural constraints |
| 0006 | Error & Failure Model | Errors, panic isolation, propagation |
| 0007 | Safety Model | Ownership, unsafe policy |

### 0100–0199 Execution

| ID | Title |
|---|---|
| 0100 | Multi-Reactor Runtime |
| 0101 | Context Execution Semantics |
| 0102 | Context Propagation |
| 0103 | Task Scheduling |
| 0104 | Worker Pool |
| 0105 | Timer & Periodic Tasks |
| 0106 | Structured Concurrency |
| 0107 | Cancellation & Deadline |
| 0108 | Blocking Detection |
| 0109 | Runtime Shutdown |
| 0110 | Runtime Abstraction |

### 0200–0299 Lifecycle

| ID | Title |
|---|---|
| 0200 | Verticle Model |
| 0201 | Deployment Engine |
| 0202 | Resource Ownership |
| 0203 | Lifecycle Hooks |
| 0204 | Supervision & Recovery |
| 0205 | Configuration Model |

### 0300–0399 Messaging

| ID | Title |
|---|---|
| 0300 | Local Event Bus |
| 0301 | Message Envelope |
| 0302 | Address & Consumer Registry |
| 0303 | Message Delivery Semantics |
| 0304 | Message Ordering |
| 0305 | Backpressure & Flow Control |
| 0306 | Message Codec |
| 0307 | Request-Reply Protocol |
| 0308 | Delivery Guarantees |
| 0309 | Event Bus Interceptors |
| 0310 | Shared Data |

### 0400–0499 Networking

| ID | Title |
|---|---|
| 0400 | Network Transport Architecture |
| 0401 | TCP Client & Server |
| 0402 | HTTP Client & Server |
| 0403 | WebSocket |
| 0404 | TLS |
| 0405 | Stream & Backpressure |
| 0406 | Buffer Management |
| 0407 | Connection Pooling |

### 0500–0599 Distributed systems

| ID | Title |
|---|---|
| 0500 | Cluster Architecture |
| 0501 | Cluster Membership |
| 0502 | Service Discovery |
| 0503 | Distributed Event Bus |
| 0504 | Cluster Transport Protocol |
| 0505 | Failure Detection |
| 0506 | Network Partition Handling |
| 0507 | High Availability |
| 0508 | Distributed Shared Data |
| 0509 | Vert.x Interoperability |

### 0600–0699 Engineering

| ID | Title |
|---|---|
| 0600 | Benchmark Methodology |
| 0601 | Compilation Performance Budget |
| 0602 | Dependency Governance |
| 0603 | Cargo & Bazel Build Strategy |
| 0604 | Feature Flag Policy |
| 0605 | API Stability & Semantic Versioning |
| 0606 | Testing Strategy |
| 0607 | Observability Architecture |
| 0608 | Security Model |
| 0609 | Platform Support |
| 0610 | Performance Regression Policy |
| 0611 | MSRV Policy |
| 0612 | Documentation Standards |
| 0613 | Runtime Resource Budgets |
| 0614 | Initialization & Build-time Preparation |

RFC-0613 will define thread, queue, task, CPU, and memory budgets and their measurement. RFC-0614 will evaluate explicit registration, startup work, and optional build-time preparation, including build-cost trade-offs. Both are reserved backlog entries, not accepted designs or additional prerequisites for starting M0.

RFC-0005 defines architecture principles; RFC-0601 defines measurement and enforcement to avoid duplication. RFC-0305 covers messaging pressure, RFC-0405 network streaming pressure.

### Initial RFC batch and dependencies

| Order | RFC | Prerequisite | Exit criterion |
|---|---|---|---|
| 1 | 0000 | None | Review and status process |
| 2 | 0001 | 0000 | Agreed goals/non-goals |
| 3 | 0002 | 0001 | Pinned upstream and compatibility matrix |
| 4 | 0003 | 0001, 0002 | Module graph |
| 5 | 0005 | 0003 | Compile-time design constraints |
| 6 | 0100 | 0002, 0003 | Reactor/runtime contract |
| 7 | 0101 | 0100 | Affinity, serialization and interleaving contract |
| 8 | 0600 | 0005, 0100, 0101 | Reproducible baseline methodology |

Before M0 acceptance, also resolve the relevant minimum error, safety, scheduling and shutdown contracts (0006, 0007, 0103, 0109); they can initially be sections in the runtime/context RFCs rather than separate full documents.

### RFC template

```markdown
# RFC-NNNN — Title
- Status: Draft
- Authors:
- Created:
- Updated:
- Depends on:
- Tracking issue:
- Upstream reference (tag/commit/path):

## Summary
## Motivation
## Goals and non-goals
## Upstream behavior and compatibility
## Proposed design
## Public API and examples
## Normative semantics and invariants
## Concurrency, ownership and failure modes
## Resource limits and shutdown
## Compile-time and runtime impact
## Security and observability
## Alternatives and trade-offs
## Conformance tests and benchmarks
## Migration / compatibility
## Unresolved questions
## Review record
## References
```

Status edges are defined in [RFC-0000](rfc/0000-rfc-process.md). Rejected does not lead to Implemented. An RFC is not implemented merely because it was accepted. ADR records why a choice was made; specifications record normative behavior; upstream notes record evidence; benchmarks record measured outcomes. Candidate ADRs: adopt Tokio, dedicated reactor threads, selective type erasure. Keep them proposed until reviewed.

## 7. Milestones and delivery plan

| Milestone | Scope | Indicative version |
|---|---|---|
| M0 | Reactor, Runtime, Context; execution proof | 0.0.1 |
| M1 | ResourceScope, Verticle, deployment | 0.0.2 |
| M2 | Local Event Bus | 0.0.3 |
| M3 | Timer, worker pool, scheduling | 0.0.4 |
| M4 | Backpressure, cancellation, timeout hardening | 0.0.5 |
| M5 | Validated reactive foundation | 0.1.0 |
| Later | TCP/HTTP; Vert.x bridge; distributed bus; production hardening | 0.2–0.5 (tentative) |

Minimal timer/worker and cancellation behavior may be needed earlier for lifecycle tests. Bounded admission and cleanup must be designed before messaging, not retrofitted at M4.

Indicative eight-week sequence: week 1 research/RFCs; week 2 reactor; week 3 context; week 4 scheduler/timer/worker; week 5 resource lifecycle; week 6 deployment; week 7 local bus; week 8 validation. This is a planning estimate, not a commitment; version labels and week order can be reconciled after RFC dependencies are resolved.

### M0 acceptance checklist

- Configured reactor count and clean initialization/rollback.
- Stable context-to-reactor affinity under concurrent dispatch.
- Context-local state isolation and documented propagation.
- No simultaneous execution of synchronous handlers in the same context; explicit async interleaving contract.
- Cross-context dispatch and same-context reentrancy tests.
- Panic behavior tested according to selected unwind/abort policy.
- Bounded queues or explicit admission policy; no silent unbounded growth.
- Graceful shutdown, rejection of new work and no orphan reactor threads.
- Reproducible clean/incremental build baseline.
- Reproducible startup-to-ready, idle RSS, idle CPU, and simple context-dispatch baselines with reactor count and environment recorded; numerical budgets remain pending measurement and review.

### Validation strategy

Use unit tests, integration/conformance tests, stress tests and reproducible benchmarks. Compare against pinned Vert.x behavior where meaningful, and Tokio-native baselines for overhead. Measure event-loop lag, scheduling latency, local bus throughput, request/reply p50/p99, mailbox saturation, memory under slow consumers, deploy/undeploy latency, resource leaks, cold start, build times and binary size. Later use a synthetic payment orchestration workload with deadlines, idempotency and failure injection; no production data required. Do not compare unlike workloads or imply that native Rust is automatically faster than JVM.

## 8. Open decisions and risks

| Decision | Current direction / risk |
|---|---|
| Upstream baseline | Version source is [vertx-pin.md](upstream/vertx-pin.md). This table does not restate the tag or commit |
| Async context serialization | Critical unresolved semantic choice |
| Reactor assignment | Candidate round-robin; load/fairness policy TBD |
| Send / !Send API | Define local vs cross-thread handles |
| Event bus payload | Typed boundary; erased or encoded core to benchmark |
| Queue saturation | Reject, await or other explicit policy; never silent loss by default |
| Shutdown | Drain/cancel deadlines and blocking task handling TBD |
| Panic isolation | Depends on unwind strategy and task boundaries |
| License | Apache-2.0 approved by the project owner; review third-party obligations before incorporating upstream code |
| MSRV/platforms | Rust 2024 proposed; exact MSRV and support matrix TBD |
| Name availability | OxVert chosen; crates.io/trademark availability not verified |
| Performance | No benchmark or implementation results yet |
| Build system | Cargo owns the lockfile and stays the compatibility build. Bazel tests the workspace beside Cargo. Remote cache, remote execution, and a measured compilation baseline are later |

## 9. Reference reading

These are starting points for upstream research, not a claim that the repositories have been inspected for this document.

- Eclipse Vert.x source: https://github.com/eclipse-vertx/vert.x
- Vert.x Core manual: https://vertx.io/docs/vertx-core/java/
- Vert.x API: https://vertx.io/docs/apidocs/io/vertx/core/package-summary.html
- Tokio: https://github.com/tokio-rs/tokio
- LocalSet: https://docs.rs/tokio/latest/tokio/task/struct.LocalSet.html
- Mio: https://github.com/tokio-rs/mio
- Actix: https://github.com/actix/actix
- Ractor: https://github.com/slawlor/ractor
- rules_rust: https://github.com/bazelbuild/rules_rust
- sccache: https://github.com/mozilla/sccache
- Cranelift backend: https://github.com/rust-lang/rustc_codegen_cranelift
- mold: https://github.com/rui314/mold
- Rust RFCs: https://github.com/rust-lang/rfcs
- Kubernetes KEPs: https://github.com/kubernetes/enhancements
- Swift Evolution: https://github.com/swiftlang/swift-evolution

## 10. Immediate next actions

1. Confirm this concept and create docs/vision.md, docs/architecture.md, docs/roadmap.md from it.
2. Pin upstream Vert.x release and write source-backed research notes.
3. Create RFC index and template; plan the eight initial RFCs in dependency order.
4. Initialize minimal Cargo workspace and CI baseline.
5. Review runtime/context contracts, then implement M0 proof of concept and conformance tests.
6. Record measurements and revise architecture before expanding scope.

**Deliverable boundary:** This document consolidates the concept and planning discussions. It is not a set of accepted RFCs, a verified upstream analysis, an implementation, or a repository modification.

## Derived docs

- [vision.md](vision.md) — section 1
- [architecture.md](architecture.md) — sections 3 and 4
- [roadmap.md](roadmap.md) — sections 6, 7, 8, and 10
