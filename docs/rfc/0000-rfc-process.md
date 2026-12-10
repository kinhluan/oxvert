# RFC-0000 — RFC Process

- Status: Draft
- Authors:
- Created: 2026-12-10
- Updated: 2026-12-10
- Depends on: none
- Tracking issue:
- Upstream reference (tag/commit/path): none

## Summary

This RFC defines how an OxVert RFC is written, reviewed, and replaced. It does not accept any design.

## Motivation

The concept reserves numbered RFC ranges and names a status sequence. The repository needs that sequence written down before other drafts cite it.

## Goals and non-goals

Goals:

- Name the status sequence and the records that sit beside an RFC.
- Keep a published ID stable.
- Separate acceptance of a document from implementation of that document.

Non-goals:

- Accepting any runtime, context, or messaging design.
- Writing the full backlog now.

## Upstream behavior and compatibility

None for this draft.

## Proposed design

An RFC moves Draft → Proposed → Accepted or Rejected → Implemented. Superseded applies when a later RFC replaces it.

Accepted is a review outcome. Implemented is a later outcome. An RFC is not implemented merely because it was accepted. The change that creates an RFC leaves its status at Draft. A reviewer changes the status in a later change.

Other records keep the roles named in the concept:

- An ADR records why a choice was made, after review.
- A specification records normative behavior.
- An upstream note records evidence from a pinned source.
- A benchmark records a measured outcome.

Ranges 0000–0099, 0100–0199, 0200–0299, 0300–0399, 0400–0499, 0500–0599, and 0600–0699 are the reserved planning ranges in [the RFC index](README.md). Once an ID is published, it stays attached to that subject. A split or a merge allocates a new ID or keeps the original, and the index says which.

## Public API and examples

None for this draft.

## Normative semantics and invariants

- A new RFC file is created with status Draft.
- Status names are Draft, Proposed, Accepted, Rejected, Implemented, and Superseded.
- Accepted does not mean Implemented.
- A published ID is not reused for a different subject.

## Concurrency, ownership and failure modes

None for this draft.

## Resource limits and shutdown

None for this draft.

## Compile-time and runtime impact

None for this draft.

## Security and observability

None for this draft.

## Alternatives and trade-offs

Writing every reserved RFC now was rejected by the concept: ranges are planning identifiers, and documents are written when evidence warrants them.

## Conformance tests and benchmarks

None for this draft. A review of this process is a document review, not a test suite.

## Migration / compatibility

None for this draft.

## Unresolved questions

None for this draft.

## References

- [oxvert-concept.md](../oxvert-concept.md) section 6
- [TEMPLATE.md](TEMPLATE.md)
