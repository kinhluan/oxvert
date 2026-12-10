# Current architecture review — 2026-12-10

Reviewer: Codex, technical review only. Reviewed implementation: `f294e6a`. This note does not change RFC status or record human acceptance.

## Direction

The separation is appropriate for the current scope: Tokio owns execution, the wrapper owns context/admission/lifecycle, and the facade exposes a working application path. The prior task-before-locals cleanup finding is addressed in normal cleanup paths. No new scheduler or product crate is warranted at this stage.

The architecture page had become stale: it still described the project as pre-implementation and treated settled context semantics as open. It now maps implemented modules and distinguishes future toolkit components from running code.

## P1 — Destructor unwind skips Unit cleanup

`Unit::drop` sets the current context and drops the task body before restoring the previous context, releasing any remaining permit, and decrementing the context's unit count. A panic from that body destructor unwinds past all of those statements. Poll's catch_unwind does not cover this path.

Reproduced with a public-API program outside the repository: a future returns Ready and panics in Drop; its context owns a local value with an observable destructor. Closing the context afterwards does not destroy that value, and panic_reports is empty. The retained unit count prevents normal close cleanup. A Pending future destroyed during cancellation also risks retaining its permit on this path.

Use unwind-safe cleanup guards for context restoration and accounting. Define how destructor panics are reported without repolling the future, and how a further panic during unwinding is handled. Add tests for both completed and cancelled futures with panicking destructors, checking local cleanup, permits and subsequent context identity.

## Disposition

Fixed in `12b297f`. `FinishUnit` and `RestoreCurrent` run when the future destructor panics. `run_in_context` reports that panic. `drop_panic_still_ends_unit` covers a completed task. `pending_drop_panic_returns_permit` covers a cancelled Pending task, including the permit, the local drop order, the panic report, and the cleared current context. The finding above describes `f294e6a` and stays as it was written.

The resource follow-up below is handled by `ContextState`. The closed flag and the unit count are atomics on that state. Panic reports live there too. The state is dropped when the last handle and the last in-flight unit are gone, so a closed context does not leave a runtime-lifetime tombstone.

## Resource follow-up

Task admission is bounded, but context ids stored in closed and panic reports can accumulate for the entire runtime lifetime. Establish an explicit retention/budget policy before advertising bounded total memory. This is follow-up design work, not evidence that existing workloads already exceed a budget.

## Validation

Cargo format, Clippy with warnings denied, workspace tests (46 core tests plus facade integration and package-name tests), and 23 boundary-checker tests passed. The destructor-panic reproduction demonstrated the gap despite those passing tests. No performance benchmark or upstream revalidation was performed. Source code was not modified by this review.
