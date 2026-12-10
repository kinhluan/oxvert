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
    Builder, Context, ContextSend, LocalMap, PanicReport, Runtime, RuntimeError, ShutdownOutcome,
    StartError, SubmitHandle, current_context_id, current_reactor_id, join_from_current_thread,
    shutdown_from_current_thread, unit_epoch,
};

#[cfg(test)]
mod tests {
    #[test]
    fn package_name_matches_manifest() {
        assert_eq!(env!("CARGO_PKG_NAME"), "oxvert");
    }
}
