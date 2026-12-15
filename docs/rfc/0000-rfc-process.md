# RFC-0000 — RFC Process

- Status: Accepted
- Authors: @kinh.luan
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

Status moves only along these edges:

```text
Draft → Proposed
Proposed → Accepted
Proposed → Rejected
Rejected → Draft
Accepted → Implemented
Accepted → Superseded
Implemented → Superseded
```

Rejected does not lead to Accepted or to Implemented. Draft does not lead to Implemented. Proposed does not lead to Implemented. Superseded does not lead to Implemented.

Accepted is a review outcome. Implemented is a later outcome, when a change lands the behavior the RFC specifies. An RFC is not implemented merely because it was accepted. The change that creates an RFC leaves its status at Draft.

Who may accept or reject:

- The reviewer is a person who can push the default branch.
- This repository has no MAINTAINERS file. Until that file exists and names the reviewers, the reviewer is the GitHub owner of `kinhluan/oxvert`.
- The author of an RFC does not accept that RFC, except in the solo-maintainer case below.
- An agent note, a commit message, or a pull-request comment does not by itself set Accepted or Rejected.

Solo maintainer:

- When only one person can push the default branch, that person may accept or reject an RFC after a technical review is written down. The technical review may be written by an agent.
- The written review is not the decision. The person who can push the default branch makes the decision, and the review record names that person's login.
- This case adds no second reviewer and requires no MAINTAINERS file.
- The recording rules in the next section still apply. The reviewed commit already exists. The commit that adds the row does not change normative sections. The row does not contain that commit's hash.

Where the decision is recorded:

- The RFC has a `## Review record` section.
- A decision row has the date, the reviewer's login, the decision (`Accepted` or `Rejected`), the commit that was reviewed, and a stable pull-request or issue id.
- The reviewed commit already exists when the row is written. The row does not contain the hash of the commit that adds the row. That hash covers the row, so it cannot be filled in beforehand.
- The commit that records the decision is the commit that introduced the row. Readers find it from Git history of the RFC file. It is not copied into the row.
- The recording commit does not change the normative sections. If it does, the reviewed commit is not the text being accepted, and the row is not a valid acceptance.
- The status line and the latest row of that section match. If the section is empty, or the latest row and the status line disagree, the RFC is not Accepted.

What dependencies must have reached:

- Every RFC named in `Depends on` must be Accepted or Implemented before this RFC can be Accepted.
- Draft, Proposed, Rejected, and Superseded dependencies block acceptance.
- One recording commit may accept a chain. Each row added in that commit names the same reviewed commit and the same pull-request or issue id, and the rows list the RFC ids in dependency order. The recording commit's hash is not written into the rows. A later RFC in the chain is not Accepted if an earlier one in that commit is not.

A revision of a Rejected RFC moves it to Draft and does not keep the rejected row as a grant of acceptance. The new review is a new row.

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
- Rejected does not become Implemented.
- A published ID is not reused for a different subject.
- Acceptance requires a matching review record and dependencies that are Accepted or Implemented.
- The review record names the commit that was reviewed and a pull-request or issue id. It does not name the hash of the commit that contains the record.
- The author of an RFC does not accept it, except when that author is the only person who can push the default branch and a technical review is already written down. An agent note does not by itself accept it.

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

None for this draft. The missing MAINTAINERS file is the acceptor rule above. The solo-maintainer case covers the period with one person who can push the default branch. It is not an open status edge.

## Review record

| Date | Login | Decision | Reviewed commit | Pull request or issue |
|---|---|---|---|---|
| 2026-12-10 | kinhluan | Accepted | 1a67932ea517dc4a91a684b4e9c79217f4a5ab69 | https://github.com/kinhluan/oxvert/pull/1 |
| 2026-12-10 | kinhluan | Accepted | 5951e4c48d8ffc759a96aa1f1b9516f412a21da8 | https://github.com/kinhluan/oxvert/issues/2 |

The `1a67932ea517dc4a91a684b4e9c79217f4a5ab69` row records that commit only. Normative edits after that commit are not covered by that row. The latest row records the review of commit `5951e4c48d8ffc759a96aa1f1b9516f412a21da8`. The written review is [2026-12-10 LocalSet scheduling review](../reviews/2026-12-10-localset-scheduling-review.md). That review is not the decision.

## References

- [oxvert-concept.md](../oxvert-concept.md) section 6
- [TEMPLATE.md](TEMPLATE.md)
