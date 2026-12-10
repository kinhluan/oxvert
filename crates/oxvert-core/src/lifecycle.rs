//! Atomic lifecycle state shared by context admission and close.

#[cfg(loom)]
use loom::sync::atomic::{AtomicUsize, Ordering};
#[cfg(not(loom))]
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) struct Lifecycle {
    word: AtomicUsize,
}

impl Lifecycle {
    const CLOSED: usize = 1usize << (usize::BITS - 1);
    const COUNT: usize = Self::CLOSED - 1;

    pub(crate) fn new() -> Self {
        Self {
            word: AtomicUsize::new(0),
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.word.load(Ordering::Acquire) & Self::CLOSED != 0
    }

    /// Reserves one in-flight unit. `Err` means the lifecycle is closed.
    pub(crate) fn begin_unit(&self) -> Result<(), ()> {
        let mut current = self.word.load(Ordering::Acquire);
        loop {
            if current & Self::CLOSED != 0 {
                return Err(());
            }
            // Unreachable in practice: admission permits bound in-flight units
            // far below 2^63. Refuse rather than carry into the CLOSED bit, and
            // flag it in debug builds because the caller would report `Closed`.
            if current & Self::COUNT == Self::COUNT {
                debug_assert!(false, "context unit count saturated");
                return Err(());
            }
            match self.word.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(()),
                Err(observed) => current = observed,
            }
        }
    }

    /// Closes the lifecycle and returns true only when this call owns cleanup.
    pub(crate) fn close(&self) -> bool {
        let previous = self.word.fetch_or(Self::CLOSED, Ordering::AcqRel);
        previous & Self::CLOSED == 0 && previous & Self::COUNT == 0
    }

    /// Marks closed when cleanup has already been selected by another path.
    pub(crate) fn mark_closed(&self) {
        self.word.fetch_or(Self::CLOSED, Ordering::AcqRel);
    }

    /// Returns true when the last admitted unit owns cleanup after close.
    pub(crate) fn end_unit(&self) -> bool {
        let previous = self.word.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(previous & Self::COUNT > 0);
        previous & Self::CLOSED != 0 && previous & Self::COUNT == 1
    }
}

#[cfg(all(test, loom))]
mod loom_tests {
    use super::Lifecycle;
    use loom::sync::Arc;
    use loom::sync::atomic::{AtomicUsize, Ordering};
    use loom::thread;

    #[test]
    fn close_and_admit_select_cleanup_once() {
        loom::model(|| {
            let lifecycle = Arc::new(Lifecycle::new());
            let cleanups = Arc::new(AtomicUsize::new(0));

            let admitting = Arc::clone(&lifecycle);
            let admitting_cleanups = Arc::clone(&cleanups);
            let admit = thread::spawn(move || {
                if admitting.begin_unit().is_ok() {
                    thread::yield_now();
                    if admitting.end_unit() {
                        admitting_cleanups.fetch_add(1, Ordering::SeqCst);
                    }
                    true
                } else {
                    false
                }
            });

            let closing = Arc::clone(&lifecycle);
            let closing_cleanups = Arc::clone(&cleanups);
            let close = thread::spawn(move || {
                if closing.close() {
                    closing_cleanups.fetch_add(1, Ordering::SeqCst);
                    true
                } else {
                    false
                }
            });

            admit.join().unwrap();
            close.join().unwrap();

            assert_eq!(
                cleanups.load(Ordering::SeqCst),
                1,
                "exactly one side must own cleanup"
            );
            assert!(lifecycle.is_closed());
            assert!(lifecycle.begin_unit().is_err());
        });
    }

    /// Two closers race one unit that was admitted before either close.
    ///
    /// Setup: `begin_unit()` succeeds on the main thread before spawning, so the
    /// count starts at 1. Then spawn three threads:
    ///   - closer A: `close()`, count a cleanup if it returns true
    ///   - closer B: `close()`, count a cleanup if it returns true
    ///   - finisher: `end_unit()`, count a cleanup if it returns true
    ///
    /// Invariants checked after joining all three:
    ///   - exactly one cleanup was selected (which side wins depends on order)
    ///   - a closer selects cleanup only when the finisher did not, i.e. only
    ///     after the unit had already ended; at most one closer ever wins
    ///   - the word ends closed with a zero count, and `begin_unit()` fails
    ///
    /// The "unit still counted" check is expressed through return values, not
    /// a separate `unit_done` flag: `end_unit` and a flag store are two steps,
    /// so a flag would report false failures when close lands between them.
    #[test]
    fn concurrent_closes_and_last_unit_select_cleanup_once() {
        loom::model(|| {
            let lifecycle = Arc::new(Lifecycle::new());
            lifecycle.begin_unit().expect("open lifecycle admits");

            let spawn_closer = |lifecycle: &Arc<Lifecycle>| {
                let lifecycle = Arc::clone(lifecycle);
                thread::spawn(move || lifecycle.close())
            };
            let closer_a = spawn_closer(&lifecycle);
            let closer_b = spawn_closer(&lifecycle);
            let finisher = {
                let lifecycle = Arc::clone(&lifecycle);
                thread::spawn(move || lifecycle.end_unit())
            };

            let a_won = closer_a.join().unwrap();
            let b_won = closer_b.join().unwrap();
            let finisher_won = finisher.join().unwrap();

            let closers_won = usize::from(a_won) + usize::from(b_won);
            assert!(closers_won <= 1, "two closers both selected cleanup");
            assert_eq!(
                closers_won + usize::from(finisher_won),
                1,
                "exactly one side must own cleanup"
            );
            assert_eq!(
                lifecycle.word.load(Ordering::SeqCst),
                Lifecycle::CLOSED,
                "closed with no counted unit"
            );
            assert!(lifecycle.begin_unit().is_err());
        });
    }
}
