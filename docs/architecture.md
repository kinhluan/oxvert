# OxVert Architecture

**Status:** Draft / pre-implementation

Derived from [oxvert-concept.md](oxvert-concept.md) sections 3 and 4. This file describes direction. It is not an accepted specification.

## Shape

```text
                 Application / oxvert facade
                   |                  |
             Deployment            Event Bus
                   |                  |
                Verticle              |
                   +--------+---------+
                            |
                         Context
                    /       |       \
               Resource  Scheduler  Timer / Worker
                            |
                         Runtime
                            |
                    Dedicated Reactors
                            |
                     Tokio / OS I/O
```

Context, scheduler, verticle, resource, and event-bus contracts belong to RFCs. This file describes direction only. It does not decide the serialization unit, `Send` / `!Send` bounds, or queue policy.

Networking, clustering, and observability are optional extensions. The core must not depend on them.

## Reactor and runtime

Initial candidate: one dedicated OS thread per reactor, each running a Tokio current-thread runtime and `LocalSet`. A context is assigned to a reactor for its lifetime. Runtime owns startup, assignment, cross-thread dispatch, and shutdown.

Alternatives recorded in the concept: a Tokio multithread runtime (task migration complicates affinity) and a custom Mio runtime (high implementation and maintenance cost). Adopt Tokio first. Do not build a general runtime abstraction until a concrete need emerges. Avoid unnecessary leakage of Tokio internals into the public API.

## Context

The central contract specifies thread affinity, context identity, context-local state, propagation, dispatch ordering, cancellation, resource ownership, and blocking offload. Thread affinity is not equivalent to serial completion of async handlers: futures can interleave at await points. The unit of serialization — a synchronous callback or poll, or a whole asynchronous operation — remains an open RFC decision. A context-wide lock must not be held across await. Same-context request/reply must not deadlock. `Send` versus `!Send` boundaries, safe access to local state, reentrancy, and fairness remain explicit documentation duties for the context RFC.

## Scheduler, worker pool, and timers

Define bounded task admission, fairness, cross-context dispatch, and event-loop lag detection. Blocking operations run outside reactor threads. Worker capacity, queue limits, and completion dispatch back to the originating context remain to be specified. Tokio `spawn_blocking` cannot generally cancel a task already running; shutdown policy must account for that. Timers need cancellation, a periodic scheduling policy, and missed-tick behavior.

## Verticle and deployment

A Verticle is a deployment unit, not necessarily a pure actor. Support start/stop, deployment IDs, instance configuration, failure handling, and cleanup. Proposed lifecycle: CREATED → STARTING → RUNNING → STOPPING → STOPPED, with FAILED paths and rollback of partially started resources. Factory and instance creation, and concurrent deploy/undeploy behavior, remain to be specified.

## Resource lifecycle

`ResourceScope` tracks consumers, timers, child tasks, sockets, and other owned resources. Undeployment should stop admission, cancel or drain owned work according to policy, close resources, and report failures. Cleanup ordering, deadlines, idempotency, and orphan-task behavior remain to be defined. Rust `Drop` alone is insufficient for asynchronous cleanup.

## Local event bus

Local messaging comes before network transport. Required operations: send (one eligible consumer), publish (all eligible consumers), and request/reply (correlated response with timeout). Define the address and consumer registry, dispatcher, consumer selection, bounded mailbox, reply registry, codec, headers, delivery options, and interceptor hooks.

Use typed APIs at boundaries and a common internal envelope where beneficial. Evaluate `Bytes` for encoded messages versus type-erased in-process payloads. Specify ordering scope, registration races, no-handler errors, mailbox saturation, late replies, cancellation, and cleanup. Do not promise exactly-once delivery. At-most-once is a proposed baseline, subject to a precise specification. Distributed transport is deferred.

## Resource efficiency

Following [concept section 5](oxvert-concept.md#5-build--runtime-efficiency), use explicit registration, small default features, and optional integrations. Budget reactors, workers, queues, and in-flight work against workload and container limits. Prefer event-driven waiting to busy polling; measure allocation, copying, and wakeup costs before optimizing.

Quarkus-inspired build-time preparation is optional and must justify its build cost. Environment-dependent configuration, secrets, sockets, and threads remain runtime concerns. Reactor-count defaults and numerical resource budgets require benchmarks; the current architecture is still a proposal.

## Illustrative API

The concept's builder, deploy, and bus sketches are not implemented and are not stable API commitments. Signatures, trait-object compatibility, and `Send` bounds are RFC decisions.

## Crate boundaries

Start with three crates:

```text
oxvert/          facade
oxvert-core/     reactor, runtime, context, scheduler, worker, timer, resource, verticle, deployment
oxvert-eventbus/ registry, dispatcher, envelope, codec
```

Dependency direction: `oxvert` → `oxvert-core` and `oxvert-eventbus` → `oxvert-core` → Tokio. Optional crates (`oxvert-net`, `oxvert-http`, `oxvert-web`, `oxvert-cluster`, `oxvert-bridge`, `oxvert-metrics`, `oxvert-macros`) are added only when justified. Cargo owns the lockfile and stays the compatibility build. Bazel builds and tests the three crates beside Cargo. Remote cache, remote execution, and a measured compilation baseline are later.

Project license: [Apache-2.0](../LICENSE), approved by the project owner. Third-party code retains its own license obligations; review those before incorporating upstream code.
