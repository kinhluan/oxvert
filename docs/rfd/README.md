# Requests for Discussion

RFDs are a lightweight place to explore an open OxVert design question and compare lessons from Rust and related projects. They can combine evidence from Vert.x, Quarkus, Tokio, Rust, and other sources, but they do not replace source notes or decisions.

## Which document owns what

| Document | Purpose | Authority |
|---|---|---|
| `docs/upstream/` note | Record behavior observed in a pinned upstream version, with source paths and evidence | Evidence about that upstream version only |
| RFD | Frame a question, compare options, record trade-offs, and invite discussion | Non-binding; it cannot change OxVert behavior |
| RFC | Propose normative OxVert behavior and record its review status | Accepted RFCs define the decision, following RFC-0000 |
| ADR | Explain why an already reviewed decision was chosen | Rationale; it does not supersede the RFC |

An RFD may link to an RFC that already contains a proposal. In that case it makes the open question and outside evidence easier to discuss; the RFC remains the only place to change normative language. If discussion settles a design, update or create an RFC through the process in RFC-0000. Do not treat RFD comments, status, or recommendations as acceptance or implementation approval.

## Statuses

- **Draft** — being assembled; ready for focused feedback when shared.
- **Discussion** — open for comments and revision.
- **Promoted** — the question or a selected option has moved into an RFC. The RFD remains a record of the discussion and links to that RFC.
- **Withdrawn** — no longer being pursued; include a short reason.

These are discussion statuses, not decision statuses. A promoted RFD does not mean its RFC was accepted.

## Writing an RFD

- Give it a stable `RFD-NNNN` identifier and a concise question as its title.
- State the OxVert decision that is open and link related RFCs, implementation notes, and upstream notes.
- Separate observed facts from interpretation. Name the project, version or commit, and source for each external claim.
- Compare practical options against OxVert's accepted constraints, including resource use, failure visibility, ownership, and implementation cost where relevant.
- End with focused questions or a tentative recommendation. Do not write normative “must” language as if it were already accepted.
- Keep source-specific observations in `docs/upstream/`; keep the RFD's synthesis and discussion here.

Use [TEMPLATE.md](TEMPLATE.md). IDs are independent of RFC IDs.

## Index

| ID | Status | Topic | Related RFCs |
|---|---|---|---|
| 0001 | Discussion | Runtime shutdown and root-scope ownership | RFC-0100, RFC-0202 |
| 0002 | Discussion | Prior art: actix, ractor, glommio and Tokio local runtimes | RFC-0100, RFC-0101, RFC-0201, RFC-0202 |
