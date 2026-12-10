use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};

use crate::job::{LocalJob, Task};
use crate::locals::LocalMap;

thread_local! {
    static REACTOR: Cell<Option<usize>> = const { Cell::new(None) };
    static CURRENT: Cell<Option<u64>> = const { Cell::new(None) };
    static UNIT_EPOCH: Cell<u64> = const { Cell::new(0) };
    static LOCALS: RefCell<HashMap<u64, LocalMap>> = RefCell::new(HashMap::new());
    static TASKS: RefCell<HashMap<u64, Task>> = RefCell::new(HashMap::new());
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

pub(crate) fn epoch() -> u64 {
    UNIT_EPOCH.get()
}

pub(crate) fn with_locals<R>(id: u64, f: impl FnOnce(&mut LocalMap) -> R) -> R {
    LOCALS.with(|locals| {
        let mut locals = locals.borrow_mut();
        let map = locals.entry(id).or_default();
        f(map)
    })
}

pub(crate) fn clear_locals() {
    LOCALS.with(|locals| locals.borrow_mut().clear());
}

pub(crate) fn insert_task(task: Task) {
    TASKS.with(|tasks| {
        tasks.borrow_mut().insert(task.id, task);
    });
}

pub(crate) fn remove_task(id: u64) -> Option<Task> {
    TASKS.with(|tasks| tasks.borrow_mut().remove(&id))
}

pub(crate) fn task_ids() -> Vec<u64> {
    TASKS.with(|tasks| tasks.borrow().keys().copied().collect())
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
