//! Multi-reactor runtime and context execution.
//!
//! RFC-0100 and RFC-0101 are Accepted. This crate implements that behavior.
//! Those RFC status lines stay Accepted.

mod context;
mod job;
mod locals;
mod runtime;
mod schedule;
mod tls;

pub use context::{Context, ContextSend, current_context_id, current_reactor_id, unit_epoch};
pub use locals::LocalMap;
pub use runtime::{
    Builder, PanicReport, Runtime, RuntimeError, ShutdownOutcome, StartError, SubmitHandle,
};

/// Shutdown or join check used by the owner and by a callback on a reactor thread.
///
/// On one of this runtime's reactor threads the call returns [`RuntimeError::OnReactor`]
/// and does not wait.
pub fn shutdown_from_current_thread(
    deadline: std::time::Duration,
) -> Result<ShutdownOutcome, RuntimeError> {
    schedule::with_session(|shared| shared.shutdown(deadline))
        .unwrap_or(Err(RuntimeError::NotOnReactor))
}

/// Join check used from the current thread. It does not request stop.
pub fn join_from_current_thread() -> Result<ShutdownOutcome, RuntimeError> {
    schedule::with_session(|shared| shared.join()).unwrap_or(Err(RuntimeError::NotOnReactor))
}

#[cfg(test)]
mod tests;
