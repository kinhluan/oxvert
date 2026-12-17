# OxVert documentation

**Status:** RFC-0000, RFC-0001, RFC-0002, RFC-0003, RFC-0005, RFC-0100, RFC-0101, RFC-0202, and RFC-0600 are Accepted. Reactor and context are implemented in `oxvert-core`. Those RFC status lines stay Accepted.

Read in this order when the pages overlap. The rule under each row says which file wins.

| Read | What it is | When two pages disagree |
|---|---|---|
| [vision.md](vision.md) | Why OxVert exists | An RFC wins |
| [oxvert-concept.md](oxvert-concept.md) | Planning notes the other narrative pages were split from. It repeats vision, architecture, and roadmap | The more specific page wins. This file does not override an RFC or the version pin |
| [architecture.md](architecture.md) | Current implementation, ownership, execution flow, and known limits | RFC-0003 wins when it is more specific. A Draft RFC is still a proposal, not an accepted decision |
| [roadmap.md](roadmap.md) | Milestone order, the M0 start gate, and M0 acceptance status | The checkboxes on that page are the status of each list. The start gate is not acceptance |
| [upstream/vertx-pin.md](upstream/vertx-pin.md) | The only version source: tags, commits, license, paths | This file wins over the concept, the roadmap, and any RFC that restates a tag or commit |
| [upstream/m0-contracts.md](upstream/m0-contracts.md) | Observed Vert.x behavior for M0. The OxVert column is undecided | This file wins over the concept on what the pin does. An RFC may propose a divergence. It does not rewrite the observation |
| [upstream/m1-resource-ownership.md](upstream/m1-resource-ownership.md) | Observed Vert.x close and ownership behavior for M1 (CloseFuture, CloseSequence) | Evidence for RFC-0202. It does not choose OxVert behavior |
| [rfc/README.md](rfc/README.md) | RFC index and the status rules in RFC-0000 | An Accepted RFC is the decision. A Draft RFC is a proposal. The concept, vision, architecture, and roadmap do not override either |
| [rfd/README.md](rfd/README.md) | Open design questions and cross-project lessons | An RFD is discussion material only. It does not change an RFC or record an accepted decision |
| [rfc/0200-verticle-model.md](rfc/0200-verticle-model.md) | Draft Verticle lifecycle contract for M1 | RFC-0200 is a proposal until reviewed and accepted |
| [rfc/0201-deployment-engine.md](rfc/0201-deployment-engine.md) | Draft deployment and rollback contract for M1 | RFC-0201 is a proposal until reviewed and accepted |
| [benchmarks/build-workloads.md](benchmarks/build-workloads.md) | Proposed procedure for RFC-0600 build records: the incremental edit, dependency prefetch, environment, and row mapping | RFC-0600 owns the workloads; this page changes none and contains no measurement or threshold |
| [adr/README.md](adr/README.md) | Why a choice was made, after review | An ADR does not get ahead of the RFC it records |
| [benchmarks/README.md](benchmarks/README.md) | Metric names and results | An unmeasured row is not a threshold and not a CI gate. RFC-0600 is Accepted and defines the method. It sets no gate |
| [testing/lifecycle-loom.md](testing/lifecycle-loom.md) | Loom coverage for context and ResourceScope registration/close atomic ordering | It covers lifecycle protocols, not the whole runtime |

## What is not a source

A review comment, an agent note, or a commit message does not accept an RFC. Acceptance is a review record in the RFC, as RFC-0000 describes. The first row for RFC-0000, RFC-0001, RFC-0002, RFC-0003, RFC-0005, RFC-0100, and RFC-0101 names commit `1a67932ea517dc4a91a684b4e9c79217f4a5ab69` and pull request <https://github.com/kinhluan/oxvert/pull/1>. RFC-0000, RFC-0100, and RFC-0101 also name commit `5951e4c48d8ffc759a96aa1f1b9516f412a21da8` and issue <https://github.com/kinhluan/oxvert/issues/2>. RFC-0003 and RFC-0005 also name commit `78a5dd48464938fa6a911875be2aaa14e9bd9799` and issue <https://github.com/kinhluan/oxvert/issues/3>. RFC-0600 names commits `a1680b450f6f5f60dfac2c4779b1230620bff665` (pull request <https://github.com/kinhluan/oxvert/pull/6>) and `f402b7962e31a92e9af0e4c3da6fa962afb4fbb9` (pull request <https://github.com/kinhluan/oxvert/pull/10>). RFC-0202 names commit `67ea92fec9f3745046f38f58c9c65482d311a992` and pull request <https://github.com/kinhluan/oxvert/pull/13>.

`docs/upstream/` holds no Vert.x source. Do not copy that source into this repository.

## Implementation review

[Current architecture review](reviews/2026-12-10-current-architecture-review.md) records the implementation review at `f294e6a`. Its destructor-panic finding is fixed in `12b297f`. The Disposition section of that review says so. The file is technical evidence, not an RFC acceptance record.

## Testing

[Core stress testing](testing/core-stress.md) documents the process watchdog, scenario matrix, reproducible seeds and CI commands. It produces correctness evidence, not performance measurements.

[Lifecycle atomic model check](testing/lifecycle-loom.md) documents the bounded Loom exploration run in CI.
