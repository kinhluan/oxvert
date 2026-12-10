# OxVert documentation

**Status:** RFC-0000, RFC-0001, RFC-0002, RFC-0003, RFC-0005, RFC-0100, and RFC-0101 are Accepted. RFC-0600 is Proposed. Reactor and context are implemented in `oxvert-core`. Those RFC status lines stay Accepted.

Read in this order when the pages overlap. The rule under each row says which file wins.

| Read | What it is | When two pages disagree |
|---|---|---|
| [vision.md](vision.md) | Why OxVert exists | An RFC wins |
| [oxvert-concept.md](oxvert-concept.md) | Planning notes the other narrative pages were split from. It repeats vision, architecture, and roadmap | The more specific page wins. This file does not override an RFC or the version pin |
| [architecture.md](architecture.md) | Crate roles and dependency direction | RFC-0003 wins when it is more specific. A Draft RFC is still a proposal, not an accepted decision |
| [roadmap.md](roadmap.md) | Milestone order and the M0 gate | The gate checkboxes on that page are the status of the gate |
| [upstream/vertx-pin.md](upstream/vertx-pin.md) | The only version source: tags, commits, license, paths | This file wins over the concept, the roadmap, and any RFC that restates a tag or commit |
| [upstream/m0-contracts.md](upstream/m0-contracts.md) | Observed Vert.x behavior for M0. The OxVert column is undecided | This file wins over the concept on what the pin does. An RFC may propose a divergence. It does not rewrite the observation |
| [rfc/README.md](rfc/README.md) | RFC index and the status rules in RFC-0000 | An Accepted RFC is the decision. A Draft RFC is a proposal. The concept, vision, architecture, and roadmap do not override either |
| [adr/README.md](adr/README.md) | Why a choice was made, after review | An ADR does not get ahead of the RFC it records |
| [benchmarks/README.md](benchmarks/README.md) | Metric names and results | An unmeasured row is not a threshold and not a CI gate. RFC-0600 is Proposed and defines the method. It sets no gate |

## What is not a source

A review comment, an agent note, or a commit message does not accept an RFC. Acceptance is a review record in the RFC, as RFC-0000 describes. The review records for RFC-0000, RFC-0001, RFC-0002, RFC-0003, RFC-0005, RFC-0100, and RFC-0101 name commit `1a67932ea517dc4a91a684b4e9c79217f4a5ab69` and pull request <https://github.com/kinhluan/oxvert/pull/1>. RFC-0600 has no review record.

`docs/upstream/` holds no Vert.x source. Do not copy that source into this repository.
