# RFC-0100 and RFC-0202 corrections — technical review — 2026-12-17

Reviewer: Claude (agent). This is the technical review required by RFC-0000's solo-maintainer procedure. It is not the maintainer's decision.

## Scope

Reviewed commit `cbfd6bd03675ea3b18519635af067d64931bdb5c`, tracked by [issue #28](https://github.com/kinhluan/oxvert/issues/28). It contains four corrections, introduced in PRs #18, #21, #23 and #26 and given their final wording in that commit:

| RFC | Correction | Implemented |
|---|---|---|
| RFC-0100 | Provisional defaults: 1 reactor, 32 admission permits per reactor, both configurable | Yes |
| RFC-0100 | Internal `create_deployment_context`, round-robin even on a reactor; public `create_context` unchanged | No |
| RFC-0202 | Decision 7: `tokio::sync::Notify` with a stored final outcome | Yes |
| RFC-0202 | `ResourceScope::spawn_local` and `on_close_local` for `!Send` entries, with reactor-local storage | No |

RFC-0100 and RFC-0202 text did not change between `48db60c` (PR #26) and `70366f6` (PR #27); PR #27 changed RFC-0201 only. `cbfd6bd` removes the inline "pending" markers and states the defaults directly. It does not change behavior.

## Findings

**Provisional defaults.** `Builder::new()` sets `reactors: 1` and `capacity: 32` (`crates/oxvert-core/src/runtime.rs`). `Builder::capacity` is documented as the maximum admitted tasks per reactor, matching "32 permits per reactor". Both are configurable. The text calls them provisional and not tuned, and keeps the tuned values as unresolved questions, so it does not claim a measured choice.

**`create_deployment_context`.** The accepted assignment rules are unchanged for the public `create_context`. The new entry point is internal and used only by the deployment manager. The round-robin path already exists: `Shared::open_context(None)` takes a ticket from `next_rr` (`crates/oxvert-core/src/schedule.rs`). Implementing the entry point is a call path, not a new mechanism. It is consistent with the pinned Vert.x, whose context builder takes `next()` from the event-loop group ([m0-contracts.md](../upstream/m0-contracts.md#deployment-contexts)).

**Decision 7.** Matches the implementation and the 2026-12-15 implementation review: `CloseWait::poll` enables its notification before reading the stored outcome and re-reads it after each wake; completion stores the outcome before notifying; blocking waiters check under the outcome mutex. A late waiter reads the stored outcome, so `Notify` keeping no permit is not a lost-wakeup risk. No dependency was added.

**`!Send` registration.** The API mirrors `Context::spawn_local`: it succeeds only on the owning reactor and returns `RuntimeError::NotOnReactor` elsewhere. The storage rule resolves the one structural problem: `ScopeState` is shared across threads behind a `Mutex<Entries>`, so it cannot hold a `!Send` value. The correction keeps only the entry's index in shared state and stores the value in reactor-local storage keyed by scope id and index, as context locals are stored. One index counter and one `scope_capacity` across both kinds preserve the single LIFO hook order and the "tasks before hooks" rule. `ResourceScopeSend` stays `Send` because it never holds a local value. Three conformance tests are named. The hard case for implementation is a context-close sweep that runs off the owning reactor: the text requires local entries to be dropped on the owning reactor in that path too, so the sweep must hand them to that reactor rather than drop them where it runs.

## Result

No technical findings block acceptance. Two corrections are specification-first: accepting them does not make RFC-0100 or RFC-0202 Implemented, and RFC-0202 cannot move to Implemented until `spawn_local`, `on_close_local` and their three conformance tests exist. RFC-0201 depends on both unimplemented corrections.

Validation: `git diff --check` on `cbfd6bd`. No code changed in the reviewed commits beyond what PR #21 already tested (`cargo test --workspace`, 74 core tests on `main`).
