use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::schedule::ContextState;

pub(crate) type LocalFuture = Pin<Box<dyn Future<Output = ()> + 'static>>;
pub(crate) type SendFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

pub(crate) enum TaskBody {
    Future(LocalFuture),
    Callback(Option<Box<dyn FnOnce() + 'static>>),
}

pub(crate) struct LocalJob {
    pub task_id: u64,
    pub seq: u64,
    pub state: Arc<ContextState>,
    pub body: LocalBody,
}

pub(crate) enum LocalBody {
    Future(LocalFuture),
    Callback(Box<dyn FnOnce() + 'static>),
}

pub(crate) struct SendJob {
    pub task_id: u64,
    pub seq: u64,
    pub state: Arc<ContextState>,
    pub body: SendBody,
}

/// Internal reactor control work. It occupies a context unit but bypasses the
/// user admission capacity so close can release work when that queue is full.
pub(crate) struct ControlJob {
    pub task_id: u64,
    pub state: Arc<ContextState>,
    pub future: SendFuture,
}

pub(crate) enum SendBody {
    Future(SendFuture),
    Callback(Box<dyn FnOnce() + Send + 'static>),
}

pub(crate) fn local_future(future: SendFuture) -> LocalFuture {
    future
}

pub(crate) fn local_callback(
    callback: Box<dyn FnOnce() + Send + 'static>,
) -> Box<dyn FnOnce() + 'static> {
    callback
}
