# LocalSet scheduling revision — technical review — 2026-12-10

Reviewer: agent technical review. This file is not an RFC-0000 acceptance decision.

Reviewed commit: `5951e4c48d8ffc759a96aa1f1b9516f412a21da8`.

The commit author is `luan.bui <luanbhk@gmail.com>`. The decision row names login `kinhluan`, the GitHub owner of `kinhluan/oxvert`, because the project owner instructed that record under the solo-maintainer case. This file does not decide.

## Scope

The commit contains the LocalSet spike, the workspace exclude, and the normative edits to RFC-0000, RFC-0100, and RFC-0101, plus the two roadmap lines that repeat that contract. It does not contain the benchmark edits or any `oxvert-core` change.

`cargo metadata --offline --no-deps` from the repository root lists `oxvert`, `oxvert-core`, and `oxvert-eventbus` only.

## Evidence check

`experiments/localset-spike/RESULT.txt` is the run RFC-0100 cites. The bullets match that file:

- `yield_gaps` is `[61, 61, 61, 61, 61]`. In the local Tokio 1.54.1 source, `LocalSet` uses `MAX_TASKS_PER_TICK = 61`. The RFC states that 61 is an observation, not an OxVert limit.
- The remote-resume gaps are 7, 20, 37, 22, 13, 25, 6, and 14. One of them is greater than 31. The RFC does not treat 31 as a bound.
- A second task spawned from the same poll first runs after one poll of the self-waking task. A task spawned only after the driver has yielded first runs after 62 polls. A task already queued ahead of the self-waker runs first.
- One `Waker::wake` from another OS thread produced `polls=2`. The run does not measure a second wake.
- The wrapper source sets the context id, restores the previous id before the poll returns, holds the permit until `Ready` or a caught panic, and the printed line shows the permit released and a later task running.

The spike does not execute a poll that never returns. RFC-0100 states that case as a condition: such a poll keeps the reactor thread. `three_spawns_in_order` printed `[1, 2, 3]` for three empty tasks. The RFC does not make that poll order normative.

## Findings

No blocking defect in the revised normative text. The revised contract is bounded admission, FIFO handoff into `spawn_local`, and Tokio poll order, with progress only while every poll returns. It does not keep the private scheduling turn.

The product runtime in `0ea298242c63271716d670640693c354b8a445bd` still owns a ready queue. This commit does not claim that queue is gone. Status stays Accepted. Accepted is not Implemented.

Sentences that still say the text is a draft, or that the RFC does not add Tokio, were already present and were left in place. They are not the scheduling rule.

## Decision

The project owner instructed acceptance of this commit. The stable id is https://github.com/kinhluan/oxvert/issues/2. The row that records the decision is in each RFC. This file is the written review that row refers to.
