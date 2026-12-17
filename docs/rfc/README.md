# OxVert RFCs

**Status:** RFC-0000, RFC-0001, RFC-0002, RFC-0003, RFC-0005, RFC-0100, RFC-0101, RFC-0202, and RFC-0600 are Accepted.

Derived from [oxvert-concept.md](../oxvert-concept.md) section 6. Ranges below are reserved planning identifiers, not accepted RFCs. Avoid writing every RFC upfront. Split or merge as evidence warrants. Keep an ID stable once it is published.

Status changes follow [RFC-0000](0000-rfc-process.md). Draft leads to Proposed. Proposed leads to Accepted or to Rejected. Rejected leads back to Draft when the RFC is revised, and does not lead to Implemented. Accepted leads to Implemented, or to Superseded when a later RFC replaces it. Implemented leads to Superseded in that same case. An accepted RFC is not implemented merely because it was accepted.

| Record | Role |
|---|---|
| RFC | Proposes a design and its normative intent |
| ADR | Records why a choice was made, after review |
| Specification | Records normative behavior |
| Upstream note | Records evidence from a pinned source |
| Benchmark | Records measured outcomes |

Candidate ADRs remain proposed until reviewed: adopt Tokio, dedicated reactor threads, selective type erasure. See [adr/README.md](../adr/README.md).

## Initial batch files

| ID | Status | File |
|---|---|---|
| 0000 | Accepted | [0000-rfc-process.md](0000-rfc-process.md) |
| 0001 | Accepted | [0001-design-principles.md](0001-design-principles.md) |
| 0002 | Accepted | [0002-vertx-compatibility-model.md](0002-vertx-compatibility-model.md) |
| 0003 | Accepted | [0003-architecture-module-boundaries.md](0003-architecture-module-boundaries.md) |
| 0005 | Accepted | [0005-compile-time-efficiency.md](0005-compile-time-efficiency.md) |
| 0100 | Accepted | [0100-multi-reactor-runtime.md](0100-multi-reactor-runtime.md) |
| 0101 | Accepted | [0101-context-execution-semantics.md](0101-context-execution-semantics.md) |
| 0202 | Accepted | [0202-resource-ownership.md](0202-resource-ownership.md) |
| 0600 | Accepted | [0600-benchmark-methodology.md](0600-benchmark-methodology.md) |

## M1 proposals

These are Drafts. Their presence in the index does not accept their behavior.

| ID | Status | File |
|---|---|---|
| 0200 | Draft | [0200-verticle-model.md](0200-verticle-model.md) |
| 0201 | Draft | [0201-deployment-engine.md](0201-deployment-engine.md) |

## Initial batch and dependencies

| Order | RFC | Prerequisite | Exit criterion |
|---|---|---|---|
| 1 | 0000 | None | Review and status process |
| 2 | 0001 | 0000 | Agreed goals and non-goals |
| 3 | 0002 | 0001 | Pinned upstream and compatibility matrix |
| 4 | 0003 | 0001, 0002 | Module graph |
| 5 | 0005 | 0003 | Compile-time design constraints |
| 6 | 0100 | 0002, 0003 | Reactor and runtime contract |
| 7 | 0101 | 0100 | Affinity, serialization, and interleaving contract |
| 8 | 0600 | 0005, 0100, 0101 | Reproducible baseline methodology |

The [maintainer decision](../reviews/2026-12-15-m0-deferred-contracts-coverage.md#maintainer-decision) confirms that existing contracts cover M0. IDs 0006, 0007, 0103, and 0109 remain reserved for the broader contracts.

RFC-0005 defines architecture principles. RFC-0601 defines measurement and enforcement. RFC-0305 covers messaging pressure. RFC-0405 covers network streaming pressure.

## 0000–0099 Foundation

| ID | Title | Scope |
|---|---|---|
| 0000 | RFC Process | Status, review, acceptance, supersession |
| 0001 | Design Principles | Vision, goals, non-goals |
| 0002 | Vert.x Compatibility Model | Pinned upstream, semantics, and divergences |
| 0003 | Architecture & Module Boundaries | Dependency graph, crate boundaries |
| 0004 | Public API Design | Naming, traits, ownership, Send bounds |
| 0005 | Compile-time Efficiency | Architectural constraints |
| 0006 | Error & Failure Model | Errors, panic isolation, propagation |
| 0007 | Safety Model | Ownership, unsafe policy |

## 0100–0199 Execution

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

## 0200–0299 Lifecycle

| ID | Title |
|---|---|
| 0200 | Verticle Model |
| 0201 | Deployment Engine |
| 0202 | Resource Ownership |
| 0203 | Lifecycle Hooks |
| 0204 | Supervision & Recovery |
| 0205 | Configuration Model |

## 0300–0399 Messaging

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

## 0400–0499 Networking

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

## 0500–0599 Distributed systems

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

## 0600–0699 Engineering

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

RFC-0613 will define runtime resource budgets and measurement. RFC-0614 will evaluate initialization and optional build-time preparation with compilation-cost trade-offs. These are reserved backlog entries, not accepted designs or additional prerequisites for starting M0.

Use [TEMPLATE.md](TEMPLATE.md) for new RFCs.
