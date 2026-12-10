# RFC-0100 — Multi-Reactor Runtime

- Status: Draft
- Authors:
- Created: 2026-12-10
- Updated: 2026-12-10
- Depends on: 0002, 0003
- Tracking issue:
- Upstream reference (tag/commit/path): Vert.x 5.2.4, commit 52484be1a68f5edf858809e093ef98453af434e5. See [vertx-pin.md](../upstream/vertx-pin.md) and [m0-contracts.md](../upstream/m0-contracts.md).

## Summary

None for this draft.

## Motivation

None for this draft.

## Goals and non-goals

None for this draft.

## Upstream behavior and compatibility

None for this draft. Upstream notes are linked above and are not a design.

## Proposed design

Not written. Blocked on a reviewed design after docs/upstream/m0-contracts.md.

## Public API and examples

None for this draft.

## Normative semantics and invariants

None for this draft.

## Concurrency, ownership and failure modes

None for this draft.

## Resource limits and shutdown

None for this draft.

## Compile-time and runtime impact

None for this draft. Tokio features, if any, are named when this design is written. Until then the workspace does not depend on Tokio.

## Security and observability

None for this draft.

## Alternatives and trade-offs

None for this draft.

## Conformance tests and benchmarks

None for this draft.

## Migration / compatibility

None for this draft.

## Unresolved questions

- How many reactors are configured, and how a context is assigned to one.
- How shutdown rejects new work and how initialization rolls back on failure.
- RFC-0006 (error and failure), RFC-0007 (safety), RFC-0103 (task scheduling), and RFC-0109 (runtime shutdown) are sections of the runtime and context RFCs before they become separate files.

## References

- [m0-contracts.md](../upstream/m0-contracts.md)
