# RFC-0101 — Context Execution Semantics

- Status: Draft
- Authors:
- Created: 2026-12-10
- Updated: 2026-12-10
- Depends on: 0100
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

None for this draft.

## Security and observability

None for this draft.

## Alternatives and trade-offs

None for this draft.

## Conformance tests and benchmarks

None for this draft.

## Migration / compatibility

None for this draft.

## Unresolved questions

- Thread affinity for the life of a context.
- Whether the serialization unit is a synchronous callback or poll, or a whole asynchronous task.
- Where async work may interleave at an await point.
- The rule that a context-wide lock is not held across an await, and that same-context request/reply does not deadlock.
- The `Send` / `!Send` boundary and how local state is accessed.
- Reentrancy and fairness.
- RFC-0006, RFC-0007, RFC-0103, and RFC-0109 are sections of the runtime and context RFCs before they become separate files.

## References

- [m0-contracts.md](../upstream/m0-contracts.md)
- [oxvert-concept.md](../oxvert-concept.md) section 3.2
