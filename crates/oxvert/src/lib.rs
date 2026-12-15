//! Application facade.
//!
//! Application code depends on this crate. Reactor and context behavior is
//! implemented in `oxvert-core` and re-exported here. The event bus dependency
//! stays in the crate graph; it has no API to export yet.
//!
//! The `runtime` example is the user path: create a runtime, create a context,
//! submit a callback and an async task, read both results, then shut down.

#[doc(inline)]
pub use oxvert_core::{
    Builder, CloseFailure, CloseFailureKind, CloseOutcome, Context, ContextSend, LocalMap,
    PanicReport, ResourceScope, ResourceScopeSend, Runtime, RuntimeError, RuntimeReport,
    ScopeCloseFuture, ShutdownOutcome, StartError, SubmitHandle, current_context_id,
    current_reactor_id,
};

/// Compiles and runs the Rust code blocks in the repository README, so the
/// quick example cannot drift from the API. Only `cargo test` sees this item.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
pub struct ReadmeDoctests;

#[cfg(test)]
mod tests {
    #[test]
    fn package_name_matches_manifest() {
        assert_eq!(env!("CARGO_PKG_NAME"), "oxvert");
    }
}
