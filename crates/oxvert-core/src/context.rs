use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;

use crate::job::{LocalBody, SendBody};
use crate::locals::LocalMap;
use crate::runtime::RuntimeError;
use crate::schedule::{self, Shared};
use crate::tls;

/// `!Send` handle for one context. Local access requires that this id is current.
pub struct Context {
    id: u64,
    reactor: usize,
    shared: Arc<Shared>,
    _not_send: PhantomData<*const ()>,
}

/// `Send` handle that enqueues work for one context id.
#[derive(Clone)]
pub struct ContextSend {
    id: u64,
    reactor: usize,
    shared: Arc<Shared>,
}

impl Context {
    pub(crate) fn new(id: u64, reactor: usize, shared: Arc<Shared>) -> Self {
        Self {
            id,
            reactor,
            shared,
            _not_send: PhantomData,
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn reactor_id(&self) -> usize {
        self.reactor
    }

    pub fn send(&self) -> ContextSend {
        ContextSend {
            id: self.id,
            reactor: self.reactor,
            shared: Arc::clone(&self.shared),
        }
    }

    /// Creates a context bound to the reactor that is running the caller.
    pub fn create_on_reactor() -> Result<Self, RuntimeError> {
        let shared = crate::schedule::session().ok_or(RuntimeError::NotOnReactor)?;
        let reactor = tls::reactor().ok_or(RuntimeError::NotOnReactor)?;
        let (id, reactor) = shared.assign_reactor(Some(reactor));
        Ok(Self::new(id, reactor, shared))
    }

    /// Lends this context's locals. A nested call while the map is borrowed
    /// returns [`RuntimeError::LocalsBusy`] instead of panicking.
    pub fn with_locals<R>(&self, f: impl FnOnce(&mut LocalMap) -> R) -> Result<R, RuntimeError> {
        if tls::current() != Some(self.id) {
            return Err(RuntimeError::WrongContext);
        }
        tls::with_locals(self.id, f).map_err(|_| RuntimeError::LocalsBusy)
    }

    /// Runs `f` now when this context is already current on this runtime. Otherwise enqueues it.
    pub fn execute<F>(&self, f: F) -> Result<(), RuntimeError>
    where
        F: FnOnce() + 'static,
    {
        if schedule::on_runtime(&self.shared) && tls::current() == Some(self.id) {
            if self.shared.is_closed(self.id) {
                return Err(RuntimeError::Closed);
            }
            f();
            return Ok(());
        }
        self.shared
            .enqueue_local(self.reactor, self.id, LocalBody::Callback(Box::new(f)))
    }

    /// Closes this context on its reactor.
    ///
    /// Dropping a [`Context`] or [`ContextSend`] does not close it and does not
    /// remove its locals. After `close`, a new submission for this id returns
    /// [`RuntimeError::Closed`]. Locals stay until every admitted callback and
    /// task of this id has finished, panicked, or been dropped. The body is
    /// dropped first, including a job admitted and not yet spawned, so its
    /// destructor still observes those locals. A panic in that destructor is
    /// reported and the unit still ends. The reactor
    /// then drops that map. An inline [`Context::execute`] is part of the
    /// caller's unit. A second `close` returns `Ok(())`.
    pub fn close(&self) -> Result<(), RuntimeError> {
        self.shared.close_context(self.reactor, self.id)
    }

    /// Always enqueues. The callback is not part of the caller's unit.
    pub fn run_on_context<F>(&self, f: F) -> Result<(), RuntimeError>
    where
        F: FnOnce() + 'static,
    {
        self.shared
            .enqueue_local(self.reactor, self.id, LocalBody::Callback(Box::new(f)))
    }

    pub fn spawn_local<F>(&self, future: F) -> Result<(), RuntimeError>
    where
        F: Future<Output = ()> + 'static,
    {
        if tls::reactor() != Some(self.reactor) {
            return Err(RuntimeError::NotOnReactor);
        }
        self.shared
            .enqueue_local(self.reactor, self.id, LocalBody::Future(Box::pin(future)))
    }
}

impl Clone for Context {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            reactor: self.reactor,
            shared: Arc::clone(&self.shared),
            _not_send: PhantomData,
        }
    }
}

impl ContextSend {
    pub(crate) fn new(id: u64, reactor: usize, shared: Arc<Shared>) -> Self {
        Self {
            id,
            reactor,
            shared,
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn reactor_id(&self) -> usize {
        self.reactor
    }

    pub fn execute<F>(&self, f: F) -> Result<(), RuntimeError>
    where
        F: FnOnce() + Send + 'static,
    {
        if schedule::on_runtime(&self.shared) && tls::current() == Some(self.id) {
            if self.shared.is_closed(self.id) {
                return Err(RuntimeError::Closed);
            }
            f();
            return Ok(());
        }
        self.shared
            .enqueue_send(self.reactor, self.id, SendBody::Callback(Box::new(f)))
    }

    /// Closes this context. The local map is dropped on its reactor.
    ///
    /// See [`Context::close`]. Dropping this handle does not close the context.
    pub fn close(&self) -> Result<(), RuntimeError> {
        self.shared.close_context(self.reactor, self.id)
    }

    pub fn run_on_context<F>(&self, f: F) -> Result<(), RuntimeError>
    where
        F: FnOnce() + Send + 'static,
    {
        self.shared
            .enqueue_send(self.reactor, self.id, SendBody::Callback(Box::new(f)))
    }

    pub fn spawn<F>(&self, future: F) -> Result<(), RuntimeError>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.shared
            .enqueue_send(self.reactor, self.id, SendBody::Future(Box::pin(future)))
    }
}

pub fn current_context_id() -> Option<u64> {
    tls::current()
}

pub fn current_reactor_id() -> Option<usize> {
    tls::reactor()
}

#[cfg(test)]
pub(crate) fn unit_epoch() -> u64 {
    tls::epoch()
}
