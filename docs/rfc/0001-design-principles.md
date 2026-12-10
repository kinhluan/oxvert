# RFC-0001 — Design Principles

- Status: Proposed
- Authors:
- Created: 2026-12-10
- Updated: 2026-12-10
- Depends on: 0000
- Tracking issue:
- Upstream reference (tag/commit/path): none

## Summary

This RFC records the vision, design principles, and initial non-goals from the concept. Agreement on those goals is a review of this draft, not a claim this file has already been agreed.

## Motivation

Later RFCs need one statement of what OxVert is for and what the first release refuses to be.

## Goals and non-goals

OxVert is a Rust-native reactive application toolkit inspired by Eclipse Vert.x. It aims to unify context-oriented concurrency, event-driven communication, deployment lifecycle, and resource ownership without sacrificing Rust's memory safety or developer productivity.

Principles, carried from the concept:

- Port the semantics, not the implementation.
- Strongly typed public APIs, selectively type-erased internals.
- Context-oriented concurrency rather than a thin wrapper over Tokio.
- Explicit lifecycle and bounded resource consumption.
- Compile-time efficiency as a first-class engineering constraint.
- Quarkus-inspired resource efficiency: fast startup, a small runtime footprint, and measured CPU and memory costs without sacrificing build feedback.
- Minimal default dependencies; optional integrations.
- Specification-driven engineering: upstream research, then RFC, then implementation, then conformance tests, then benchmarks.
- Rust-native async/await, ownership, and error handling. Do not recreate Java abstractions unnecessarily.

Non-goals for the initial release: no custom async runtime, no full Java API compatibility, no HTTP framework, no ORM, no distributed cluster, no mandatory procedural macros, and no Mutiny clone. Do not claim wire compatibility, production readiness, or performance superiority without evidence.

OxVert is an independent project. It is not an official Eclipse Vert.x port.

## Upstream behavior and compatibility

None for this draft. Compatibility with a pinned Vert.x release is RFC-0002.

## Proposed design

Treat the goals and non-goals above as the review target for this RFC. Do not add a principle in a later RFC without saying which line above it changes.

## Public API and examples

None for this draft.

## Normative semantics and invariants

- The initial release excludes the non-goals listed above.
- A performance or compatibility claim needs evidence recorded outside this RFC.

## Concurrency, ownership and failure modes

None for this draft. Those contracts are later execution and safety RFCs.

## Resource limits and shutdown

Bounded consumption is a principle here. Quarkus-inspired resource efficiency is the principle listed above: fast startup, a small runtime footprint, and measured CPU and memory costs without sacrificing build feedback. The limits and budgets are later RFCs. This RFC sets no numerical gate.

## Compile-time and runtime impact

Compile-time efficiency is a principle here. The constraints are RFC-0005. Measurement is RFC-0601.

## Security and observability

None for this draft.

## Alternatives and trade-offs

None for this draft.

## Conformance tests and benchmarks

None for this draft.

## Migration / compatibility

None for this draft.

## Review record

None. Status stays Draft until a reviewer writes a row here with the date, login, decision, the commit that was reviewed, and a pull-request or issue id. The commit that adds the row is found from Git history and is not written into the row. An agent note is not a review record.

## Unresolved questions

The open decisions in concept section 8 stay open. This RFC does not settle context serialization, `Send` bounds, queue policy, shutdown, panic isolation, MSRV, or the crates.io name.

## References

- [oxvert-concept.md](../oxvert-concept.md) section 1 and section 8
- [vision.md](../vision.md)
