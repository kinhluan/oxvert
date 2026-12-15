use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};

use crate::job::LocalJob;
use crate::locals::LocalMap;

thread_local! {
    static REACTOR: Cell<Option<usize>> = const { Cell::new(None) };
    static CLEANUP: Cell<Option<u64>> = const { Cell::new(None) };
    static SCOPE_HOOK: Cell<Option<u64>> = const { Cell::new(None) };
    static CURRENT: Cell<Option<u64>> = const { Cell::new(None) };
    static UNIT_EPOCH: Cell<u64> = const { Cell::new(0) };
    static LOCALS: RefCell<HashMap<u64, LocalMap>> = RefCell::new(HashMap::new());
    static LOCAL_ADMISSION: RefCell<VecDeque<LocalJob>> = const { RefCell::new(VecDeque::new()) };
}

pub(crate) fn set_reactor(id: Option<usize>) {
    REACTOR.set(id);
}

pub(crate) fn reactor() -> Option<usize> {
    REACTOR.get()
}

pub(crate) fn current() -> Option<u64> {
    CURRENT.get()
}

pub(crate) fn replace_current(id: Option<u64>) -> Option<u64> {
    CURRENT.replace(id)
}

pub(crate) fn bump_epoch() -> u64 {
    let next = UNIT_EPOCH.get() + 1;
    UNIT_EPOCH.set(next);
    next
}

#[cfg(test)]
pub(crate) fn epoch() -> u64 {
    UNIT_EPOCH.get()
}

pub(crate) fn with_locals<R>(id: u64, f: impl FnOnce(&mut LocalMap) -> R) -> Result<R, ()> {
    LOCALS.with(|locals| {
        let mut locals = locals.try_borrow_mut().map_err(|_| ())?;
        let map = locals.entry(id).or_default();
        Ok(f(map))
    })
}

/// Moves every context map out of this reactor. The caller drops each map.
pub(crate) fn take_all_locals() -> Vec<(u64, LocalMap)> {
    LOCALS.with(|locals| locals.borrow_mut().drain().collect())
}

/// Removes one context map. `Err` means the reactor is already lending some map.
/// The returned map is dropped by the caller, outside this borrow.
pub(crate) fn try_remove_locals(id: u64) -> Result<Option<LocalMap>, ()> {
    LOCALS.with(|locals| {
        let mut locals = locals.try_borrow_mut().map_err(|_| ())?;
        Ok(locals.remove(&id))
    })
}

pub(crate) fn push_local(job: LocalJob) {
    LOCAL_ADMISSION.with(|queue| queue.borrow_mut().push_back(job));
}

pub(crate) fn local_len() -> usize {
    LOCAL_ADMISSION.with(|queue| queue.borrow().len())
}

pub(crate) fn local_front_seq() -> Option<u64> {
    LOCAL_ADMISSION.with(|queue| queue.borrow().front().map(|job| job.seq))
}

pub(crate) fn pop_local() -> Option<LocalJob> {
    LOCAL_ADMISSION.with(|queue| queue.borrow_mut().pop_front())
}

pub(crate) fn drain_local() -> Vec<LocalJob> {
    LOCAL_ADMISSION.with(|queue| queue.borrow_mut().drain(..).collect())
}

pub(crate) struct CleanupGuard(Option<u64>);
impl Drop for CleanupGuard {
    fn drop(&mut self) {
        CLEANUP.set(self.0);
    }
}
pub(crate) fn begin_cleanup(id: u64) -> CleanupGuard {
    CleanupGuard(CLEANUP.replace(Some(id)))
}
pub(crate) fn is_cleaning(id: u64) -> bool {
    CLEANUP.get() == Some(id)
}

pub(crate) fn replace_scope_hook(id: Option<u64>) -> Option<u64> {
    SCOPE_HOOK.replace(id)
}

pub(crate) fn current_scope_hook() -> Option<u64> {
    SCOPE_HOOK.get()
}
