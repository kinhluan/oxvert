# OxVert documentation

**Status:** Draft map. No RFC is accepted. No runtime is implemented.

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
| [benchmarks/README.md](benchmarks/README.md) | Metric names and results | An unmeasured row is not a threshold and not a CI gate. RFC-0600 will define the method. It has not done so |

## What is not a source

A review comment, an agent note, or a commit message does not accept an RFC. Acceptance is a review record in the RFC, as RFC-0000 describes. The record for RFC-0002, RFC-0100, and RFC-0101 is empty, so those designs are written and not accepted.

`docs/upstream/` holds no Vert.x source. Do not copy that source into this repository.
