# RFC-0202 implementation review — 2026-12-15

Reviewer: Codex (agent). This is a technical review of the accepted ResourceScope contract against the implementation. It is not a status transition or a maintainer decision.

## Scope

Reviewed the RFC-0202 completion-signal correction at `14795ce` and the ResourceScope implementation in `f6f3a68` plus its context-close publication fix `6829542`. The review covers the RFC's required conformance list, public close behavior, and the reactor-failure correction recorded against `dd2cc2e`.

## Contract review

The required conformance items have implementation and test coverage:

| RFC requirement | Evidence |
|---|---|
| Registration racing close is either published and cleaned or rejected | Loom model `registration_racing_close_is_published_or_refused` |
| Child scopes close in reverse order, before parent hooks; tasks drop before hooks | `scope_closes_children_in_reverse_order_before_parent_hooks`; `scope_cancels_tasks_before_running_lifo_hooks` |
| Hook errors and panics are reported while later hooks continue | `scope_collects_hook_errors_and_panics_then_continues` |
| Forced close cancels the running hook and reports later hooks as skipped | `timed_out_waiter_can_join_the_same_cleanup_later`; `panicking_hook_future_drop_is_reported_and_cleanup_finishes` |
| Wait timeout does not cancel cleanup; a later close sees the same final outcome | `timed_out_waiter_can_join_the_same_cleanup_later` |
| Concurrent close calls share one cleanup sequence and outcome | `concurrent_scope_closes_share_one_sequence_and_outcome` |
| Dropping the last handle schedules implicit close and retains its outcome | `implicit_scope_close_is_retained_in_runtime_reports` |
| Context close reports skipped hooks | `runtime_shutdown_reports_hooks_skipped_for_open_scopes` |
| Capacity is bounded and completed tasks release entries | `scope_capacity_bounds_live_entries_and_releases_completed_tasks` |
| Task destructors run with the owner context current | `scope_cancels_tasks_before_running_lifo_hooks` |
| Reentrant close of the same scope is rejected | `hook_cannot_wait_for_its_own_scope_close` |
| Reactor failure wakes waiters with `RuntimeError::Failed`, without a final outcome | `scope_waiter_returns_failed_when_its_reactor_fails` |

The completion signal is now specified as `tokio::sync::Notify` plus the stored final outcome. `CloseWait` arms its owned notification before checking the outcome and checks the stored state on each poll. Completion publishes the outcome before notifying. Blocking waiters check under the outcome mutex and use the matching condition variable. A late waiter therefore reads the stored outcome even though `Notify` itself does not retain old notifications. Reactor failure is a separate error path. This matches the implementation and preserves the distinction between `TimedOut` and `Failed`.

Runtime shutdown does not start root-scope close. Context teardown still handles open scopes under the accepted context-close rule. This review does not depend on the separate proposed shutdown amendment. The per-entry memory benchmark remains a condition before tuning the default capacity, not a requirement in RFC-0202's Implemented conformance list.

## Validation

Run on 2026-12-15 against the workspace containing the implementation and RFC-0202 correction:

- `cargo fmt --all -- --check` passed.
- `cargo test --workspace --offline` passed: 73 core tests, facade tests, stress suite, event-bus test, and README doctest. The stress harness intentionally ignores its child test in the parent process and runs its supervised scenarios.
- `cargo clippy --workspace --all-targets --offline -- -D warnings` passed.
- `./scripts/check-crate-boundaries.sh` passed: 31 tests and `crate boundaries ok`.
- `./scripts/test-lifecycle-loom.sh` passed: all three lifecycle models.

## Result

No gap was found in the explicitly required conformance behavior. The implementation is technically ready for RFC-0202 to move to `Implemented`. The RFC-0000 process defines how to record `Accepted` and `Rejected`, but has no corresponding convention for an `Implemented` review. No status change is made by this technical review. A maintainer can either set the status with this report as evidence, or first define an implementation-record convention.

This review does not settle follow-up API questions such as `!Send` task support, polling `close()` outside a Tokio runtime, closing a parent scope from a child hook, handle reference cycles, or registry cleanup. Those behaviors are not required by RFC-0202's listed conformance tests. It does not mark the separate root-scope shutdown amendment as accepted or implemented.
