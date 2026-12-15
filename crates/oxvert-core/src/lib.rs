//! Multi-reactor runtime and context execution.
//!
//! RFC-0100 and RFC-0101 are Accepted. This crate implements that behavior.
//! Those RFC status lines stay Accepted.

mod context;
mod job;
mod lifecycle;
mod locals;
mod resource;
mod runtime;
mod schedule;
mod scope_lifecycle;
mod tls;

pub use context::{Context, ContextSend, current_context_id, current_reactor_id};
pub use locals::LocalMap;
pub use resource::{
    CloseFailure, CloseFailureKind, CloseOutcome, ResourceScope, ResourceScopeSend,
    ScopeCloseFuture,
};
pub use runtime::{
    Builder, PanicReport, Runtime, RuntimeError, RuntimeReport, ShutdownOutcome, StartError,
    SubmitHandle,
};

/// Shutdown check for a callback on a reactor thread.
///
/// On one of this runtime's reactor threads the call returns [`RuntimeError::OnReactor`]
/// and does not wait.
#[cfg(test)]
pub(crate) fn shutdown_from_current_thread(
    deadline: std::time::Duration,
) -> Result<ShutdownOutcome, RuntimeError> {
    schedule::with_session(|shared| shared.shutdown(deadline))
        .unwrap_or(Err(RuntimeError::NotOnReactor))
}

/// Join check for a callback on a reactor thread. It does not request stop.
#[cfg(test)]
pub(crate) fn join_from_current_thread() -> Result<ShutdownOutcome, RuntimeError> {
    schedule::with_session(|shared| shared.join()).unwrap_or(Err(RuntimeError::NotOnReactor))
}

#[cfg(test)]
mod tests;
