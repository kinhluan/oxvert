# Tokio `time` and reactor-failure close — technical review — 2026-12-15

Reviewer: Grok (agent). This file is technical evidence. It is not the maintainer decision. RFC-0000 says an agent note does not set Accepted or Rejected. The task that requested this review also said not to record acceptance unless that grant was explicit. No acceptance row is added here, and no normative RFC sentence is edited.

## Scope

Reviewed the normative corrections introduced in `f6f3a68ee2490b466edea26795fe1e6e37f2b252` and present on `origin/main` through merge `b72577c25202d14805047e8e0f60823df014eb8c` ([PR #15](https://github.com/kinhluan/oxvert/pull/15)). That pull request also contains `6829542c3837fe93ccee22b351f879ca2b051af0`, which changes only the context-close publication sweep in `resource.rs`. It does not change the RFC text.

The checks below ran on `5c2da0f4d3465d858aaea1ecacf293fa44267391` ([PR #16](https://github.com/kinhluan/oxvert/pull/16)), which is that merge plus an authors-line and architecture-metadata commit. PR #16 does not contain the corrections. The older acceptance rows do not cover `f6f3a68`:

- RFC-0100 latest row: `0ca2738f622e71cacbc5402fc934b1739c0aad82`, issue #4. It covers `rt` and `sync`.
- RFC-0202 row: `67ea92fec9f3745046f38f58c9c65482d311a992`, PR #13. It covers the earlier rule that reactor failure during close returns `TimedOut`.
- RFC-0600 latest row: `f402b7962e31a92e9af0e4c3da6fa962afb4fbb9`, PR #10.

## RFC-0100

Summary and Goals now state the accepted runtime contract: one reactor for the life of a context, admission permits, Tokio's waker with no private ready queue, caller-supplied shutdown, and unwind versus abort. They no longer present those accepted rules as an open proposal.

The `time` extension is stated in the reactors section and fenced by "Pending correction for review". The runtime enables `rt`, `sync`, and `time`. `time` exists so a current-thread reactor can poll `tokio::time::sleep_until` and wake at a deadline. `full`, `macros`, `net`, and every other Tokio feature stay forbidden. The non-goal that still names timers is the public timer facility. This correction does not add that facility.

`crates/oxvert-core/Cargo.toml` enables exactly `rt`, `sync`, and `time`, with default features off. Each reactor is built with `enable_time()`. Deadline waits in `resource.rs` poll `sleep_until`. The product code does not call `std::thread::sleep` on that path. `scripts/check_crate_boundaries.py` allows only that set, and its tests reject `full`, `macros`, and `net`. The facade harness adds a Unix `libc` dev-dependency and no Tokio feature. `experiments/localset-spike` still records the old `rt` and `sync` observation and stays outside the product workspace, matching the historical note in RFC-0100.

Shutdown still does not close root scopes. RFC-0202 still marks that behavior as a separate RFC-0100 amendment. `runtime_shutdown_reports_hooks_skipped_for_open_scopes` observes skipped hooks, not a scope close started by shutdown.

Technical result: the feature correction matches the code and the boundary checker. It is not accepted by this review.

## RFC-0202

The reactor-failure paragraph and the conformance bullet match the code and `scope_waiter_returns_failed_when_its_reactor_fails`:

- The test starts `close_blocking` with a five-second wait, holds a hook on `pending`, fails reactor 0 after the hook has started, and requires `Err(RuntimeError::Failed)` before that deadline.
- It also requires `has_final_outcome()` to be false.
- `notify_reactor_failed` stores `RuntimeError::Failed` as the start error only when no final outcome exists, then wakes async and blocking waiters.
- `CloseWait::poll` and `close_blocking` observe that failure before they can return `TimedOut`.
- `run_cleanup` returns on `Err` without calling `finish`, so the scope is not stored as `Closed` or `ClosedWithFailures`.
- After the reactor is marked failed, context teardown does not call `context_closed`, so the skipped-hook path does not invent an outcome either.

`TimedOut` remains the caller's own wait expiring while cleanup can continue. `timed_out_waiter_can_join_the_same_cleanup_later` still sees `TimedOut` and then a later final outcome. `TimedOut` is not a scope state.

One sentence was not updated with this rule. Under Security and observability, RFC-0202 still says "Every close has a final outcome." The new failure-mode rule says a failed reactor leaves the scope without a final close outcome. The code follows the failure-mode rule. Accepting `f6f3a68` as written would accept both sentences. That is a normative inconsistency, so this review does not recommend an acceptance row for this commit. The fix belongs in a later commit that changes the sentence. The review of that commit has to name the new hash. This file cannot serve as that review.

The required conformance tests for the rest of the accepted contract are present and passed in this run, including Loom `registration_racing_close_is_published_or_refused`, close order, hook failure and panic, forced mode, wait versus cleanup, idempotent close, implicit close, context-close skip reports, capacity, cancellation context, and `ReentrantClose`. The per-entry memory benchmark is still absent. The RFC requires it before tuning `scope_capacity`, not as a pass gate.

The completion signal is `tokio::sync::Notify` plus the stored `final_outcome`. A late waiter reads the stored value, so a bare notify is not the whole mechanism. That meets decision 7. `watch` remains the stated preference and was not used. No new dependency was added.

Technical result: the failure behavior matches the new paragraph and the named test. The security sentence is already in the accepted text from `67ea92f` and was not edited in `f6f3a68`. The new paragraph contradicts it. Recording acceptance of the RFC-0202 correction against `f6f3a68` would leave both sentences in force. This review does not recommend that row until a later commit aligns the security sentence and a new review names that commit.

## RFC-0600

The library feature sentence now says `rt`, `sync`, and `time`, as allowed by the proposed RFC-0100 correction. The harness adds no Tokio feature and no threshold. The pending note correctly says the accepted rows predate `time` and that the same reviewed commit should cover the alignment. This review does not accept a result, a budget, or a CI gate.

Technical result: the alignment is accurate. The RFC-0100 and RFC-0600 corrections do not depend on the RFC-0202 security sentence. A maintainer can accept those two against `f6f3a68` without accepting the reactor-failure paragraph. This review does not write those rows.

## Validation

Run on 2026-12-15 from `5c2da0f`, whose product code matches `origin/main`:

- `cargo fmt --all -- --check` exited 0.
- `cargo test --workspace --offline` exited 0. Core reported 73 passed, including `scope_waiter_returns_failed_when_its_reactor_fails`. Facade reported 2 passed. Workspace stress reported 2 passed and 1 ignored child. Event bus reported 1 passed. The facade README doctest passed.
- `cargo clippy --workspace --all-targets --offline -- -D warnings` exited 0.
- `./scripts/check-crate-boundaries.sh` exited 0. The script reported 31 tests and `crate boundaries ok`.
- `./scripts/test-lifecycle-loom.sh` exited 0. Three Loom models passed.
- `bazelisk test //...` exited 0: 6 test targets passed, all cached, 0 executed in this invocation. This cached run did not print `MACOSX_DEPLOYMENT_TARGET`. A cached success does not show whether a fresh compile would warn that 10.11 is below Rust 1.99's 10.12 minimum. That warning, when a compile prints it, is an environment warning and is not a test failure.

## Status

Leave RFC-0100, RFC-0202, and RFC-0600 at Accepted. Do not mark RFC-0202 Implemented. The landed close path matches the new failure rule, and the older conformance tests passed, but the accepted review row still covers the `TimedOut` rule. The security sentence still contradicts the new paragraph, so the written contract is not yet one rule. Implemented requires the accepted text and the code to state the same contract.

## Still open

- A one-sentence normative fix for "Every close has a final outcome", then a new review that names the commit containing the fix.
- The maintainer's acceptance row for `time` and for the failure rule, in a commit that does not edit normative sections and does not contain its own hash.
- The separate RFC-0100 amendment for shutdown closing root scopes. No implementation may depend on that behavior before the amendment is accepted.
- Per-entry memory of `scope_capacity` before the default is tuned.
- Follow-ups deliberately outside this review: `!Send` tasks, polling `close()` outside a Tokio runtime, closing a parent scope from a child hook, handle reference cycles, and a registry sweep.
