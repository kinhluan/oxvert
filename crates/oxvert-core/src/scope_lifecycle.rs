#[cfg(loom)]
use loom::sync::atomic::{AtomicUsize, Ordering};
#[cfg(not(loom))]
use std::sync::atomic::{AtomicUsize, Ordering};

/// Coordinates bounded registration with the one transition from Open to Closing.
pub(crate) struct ScopeLifecycle {
    word: AtomicUsize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RegistrationError {
    Closed,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseAction {
    Start,
    Wait,
    AlreadyClosing,
}

impl ScopeLifecycle {
    const CLOSED: usize = 1usize << (usize::BITS - 1);
    const HALF_BITS: u32 = (usize::BITS - 1) / 2;
    const ENTRY_MASK: usize = (1usize << Self::HALF_BITS) - 1;
    const PENDING_ONE: usize = 1usize << Self::HALF_BITS;
    const PENDING_MASK: usize = Self::ENTRY_MASK << Self::HALF_BITS;

    pub(crate) fn new() -> Self {
        Self {
            word: AtomicUsize::new(0),
        }
    }

    /// Reserves one bounded entry and one in-flight publication while Open.
    pub(crate) fn begin_registration(&self, capacity: usize) -> Result<(), RegistrationError> {
        let capacity = capacity.min(Self::ENTRY_MASK);
        let mut current = self.word.load(Ordering::Acquire);
        loop {
            if current & Self::CLOSED != 0 {
                return Err(RegistrationError::Closed);
            }
            if current & Self::ENTRY_MASK >= capacity {
                return Err(RegistrationError::Full);
            }
            if current & Self::PENDING_MASK == Self::PENDING_MASK {
                return Err(RegistrationError::Full);
            }

            match self.word.compare_exchange_weak(
                current,
                current + 1 + Self::PENDING_ONE,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(()),
                Err(observed) => current = observed,
            }
        }
    }

    /// Ends publication; true means this registration must start deferred cleanup.
    pub(crate) fn finish_registration(&self) -> bool {
        let previous = self.word.fetch_sub(Self::PENDING_ONE, Ordering::AcqRel);
        debug_assert!(previous & Self::PENDING_MASK >= Self::PENDING_ONE);
        previous & Self::CLOSED != 0 && previous & Self::PENDING_MASK == Self::PENDING_ONE
    }

    /// Selects the first closer. If accepted registrations are still publishing,
    /// the last publisher owns the transition that starts cleanup.
    pub(crate) fn close(&self) -> CloseAction {
        let previous = self.word.fetch_or(Self::CLOSED, Ordering::AcqRel);
        if previous & Self::CLOSED != 0 {
            CloseAction::AlreadyClosing
        } else if previous & Self::PENDING_MASK == 0 {
            CloseAction::Start
        } else {
            CloseAction::Wait
        }
    }

    /// True while an accepted registration has not finished publishing its entry.
    pub(crate) fn has_pending(&self) -> bool {
        self.word.load(Ordering::Acquire) & Self::PENDING_MASK != 0
    }

    pub(crate) fn release_entry(&self) {
        let previous = self.word.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(previous & Self::ENTRY_MASK > 0);
    }

    #[cfg(all(test, loom))]
    pub(crate) fn has_entries(&self) -> bool {
        self.word.load(Ordering::Acquire) & Self::ENTRY_MASK != 0
    }

    #[cfg(all(test, loom))]
    pub(crate) fn is_closing(&self) -> bool {
        self.word.load(Ordering::Acquire) & Self::CLOSED != 0
    }
}

#[cfg(all(test, loom))]
mod loom_tests {
    use super::{CloseAction, ScopeLifecycle};
    use loom::sync::Arc;
    use loom::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use loom::thread;

    #[test]
    fn registration_racing_close_is_published_or_refused() {
        loom::model(|| {
            let lifecycle = Arc::new(ScopeLifecycle::new());
            let published = Arc::new(AtomicBool::new(false));
            let cleanup_starts = Arc::new(AtomicUsize::new(0));

            let registering_lifecycle = Arc::clone(&lifecycle);
            let registering_published = Arc::clone(&published);
            let registering_cleanups = Arc::clone(&cleanup_starts);
            let registration = thread::spawn(move || {
                if registering_lifecycle.begin_registration(1).is_err() {
                    return false;
                }

                registering_published.store(true, Ordering::SeqCst);
                thread::yield_now();
                if registering_lifecycle.finish_registration() {
                    assert!(registering_published.load(Ordering::SeqCst));
                    registering_cleanups.fetch_add(1, Ordering::SeqCst);
                }
                true
            });

            let closing_lifecycle = Arc::clone(&lifecycle);
            let closing_published = Arc::clone(&published);
            let closing_cleanups = Arc::clone(&cleanup_starts);
            let close = thread::spawn(move || {
                if closing_lifecycle.close() == CloseAction::Start {
                    assert!(
                        closing_published.load(Ordering::SeqCst)
                            || !closing_lifecycle.has_entries()
                    );
                    closing_cleanups.fetch_add(1, Ordering::SeqCst);
                }
            });

            let accepted = registration.join().unwrap();
            close.join().unwrap();

            assert_eq!(published.load(Ordering::SeqCst), accepted);
            assert_eq!(cleanup_starts.load(Ordering::SeqCst), 1);
            assert!(lifecycle.is_closing());
            assert!(lifecycle.begin_registration(1).is_err());
        });
    }
}
