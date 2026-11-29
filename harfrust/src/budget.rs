//! Limits on work and allocations while deriving cached layout data.
//!
//! These are independent of the buffer's shaping limits. They only run while
//! building caches, including lazy builds shared across shaping calls. Once an
//! allowance is insufficient, the affected lookup is discarded and stays
//! skipped. Beyond the limits, the retained lookups can depend on use order.

use alloc::sync::Arc;
use core::mem::size_of;
use core::sync::atomic::{AtomicUsize, Ordering};

/// A font's preprocessing allowance, shared by lazy cache initializers.
///
/// Repeated visits to aliased data consume work again. Allocations consume
/// their requested capacity, even if the resulting cache is later discarded.
/// Neither allowance is replenished between lookup builds or shaping calls.
///
/// A font is not always the only bound. The fonts that a WebAssembly shaper
/// makes during a call are as many as the module likes, so their budgets are
/// [`within`](Self::within) one for the call: work and allocations draw on
/// both, and stop when either is spent.
#[derive(Debug)]
pub(crate) struct Budget {
    work: AtomicUsize,
    bytes: AtomicUsize,
    outer: Option<Arc<Budget>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exhausted;

impl Budget {
    // Calibrated against all lookups in 3716 Google Fonts and the HarfBuzz
    // performance/monster font collections. The highest measured work and
    // allocation use were below 5% of these allowances, including Gulzar's
    // 3625-subtable lookup. Ceilings also bound padding with unused data.
    pub fn for_table_bytes(bytes: usize) -> Self {
        let limit = Self::limit_for_table_bytes(bytes);
        Self::new(limit, limit)
    }

    pub(crate) fn limit_for_table_bytes(bytes: usize) -> usize {
        bytes.saturating_mul(256).clamp(4 << 20, 128 << 20)
    }

    pub const fn new(work: usize, bytes: usize) -> Self {
        Self {
            work: AtomicUsize::new(work),
            bytes: AtomicUsize::new(bytes),
            outer: None,
        }
    }

    /// Makes this budget part of `outer`: work and allocations are taken
    /// from both.
    pub fn within(self, outer: Option<Arc<Budget>>) -> Self {
        Self { outer, ..self }
    }

    pub fn work(&self, visits: usize) -> Result<(), Exhausted> {
        Self::take(&self.work, visits)?;
        if let Some(outer) = &self.outer {
            if outer.work(visits).is_err() {
                self.work.fetch_add(visits, Ordering::Relaxed);
                return Err(Exhausted);
            }
        }
        Ok(())
    }

    pub fn alloc<T>(&self, count: usize) -> Result<(), Exhausted> {
        let bytes = count.checked_mul(size_of::<T>()).ok_or(Exhausted)?;
        Self::take(&self.bytes, bytes)?;
        if let Some(outer) = &self.outer {
            if outer.alloc::<u8>(bytes).is_err() {
                self.bytes.fetch_add(bytes, Ordering::Relaxed);
                return Err(Exhausted);
            }
        }
        Ok(())
    }

    /// Lowers the work and bytes that are left to these, if they are more.
    #[cfg(feature = "wasm")]
    pub fn limit(&self, work: usize, bytes: usize) {
        self.work.fetch_min(work, Ordering::Relaxed);
        self.bytes.fetch_min(bytes, Ordering::Relaxed);
    }

    fn take(counter: &AtomicUsize, amount: usize) -> Result<(), Exhausted> {
        if amount == 0 {
            return Ok(());
        }
        // `try_update` is newer than the MSRV; `fetch_update` is deprecated.
        let mut remaining = counter.load(Ordering::Relaxed);
        loop {
            let next = remaining.checked_sub(amount).ok_or(Exhausted)?;
            match counter.compare_exchange_weak(
                remaining,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(()),
                Err(actual) => remaining = actual,
            }
        }
    }

    #[cfg(any(test, feature = "wasm"))]
    pub fn remaining(&self) -> (usize, usize) {
        (
            self.work.load(Ordering::Relaxed),
            self.bytes.load(Ordering::Relaxed),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowances_are_independent_and_cannot_wrap() {
        let budget = Budget::new(3, 8);
        assert_eq!(budget.work(3), Ok(()));
        assert_eq!(budget.work(1), Err(Exhausted));
        assert_eq!(budget.alloc::<u32>(2), Ok(()));
        assert_eq!(budget.alloc::<u32>(1), Err(Exhausted));
        assert_eq!(budget.alloc::<u32>(usize::MAX), Err(Exhausted));
        assert_eq!(budget.remaining(), (0, 0));
    }

    #[test]
    fn size_scaling_is_bounded() {
        assert_eq!(Budget::for_table_bytes(0).remaining(), (4 << 20, 4 << 20));
        assert_eq!(
            Budget::for_table_bytes(usize::MAX).remaining(),
            (128 << 20, 128 << 20)
        );
    }

    #[test]
    fn a_budget_within_another_draws_on_both() {
        let outer = Arc::new(Budget::new(10, 16));
        let first = Budget::new(8, 8).within(Some(outer.clone()));
        let second = Budget::for_table_bytes(0).within(Some(outer.clone()));
        assert_eq!(first.work(6), Ok(()));
        assert_eq!(first.alloc::<u32>(2), Ok(()));
        assert_eq!(outer.remaining(), (4, 8));
        // Its own allowance is spent first, and then nothing is taken from
        // the one it is part of.
        assert_eq!(first.work(3), Err(Exhausted));
        assert_eq!(first.alloc::<u32>(1), Err(Exhausted));
        assert_eq!(outer.remaining(), (4, 8));
        // However much a budget has, it stops where the outer one does without
        // burning its own allowance when the outer one refuses.
        let inner = Budget::new(6, 12).within(Some(outer.clone()));
        assert_eq!(inner.work(5), Err(Exhausted));
        assert_eq!(inner.remaining(), (6, 12));
        assert_eq!(inner.alloc::<u32>(3), Err(Exhausted));
        assert_eq!(inner.remaining(), (6, 12));
        assert_eq!(second.work(5), Err(Exhausted));
        assert_eq!(second.work(4), Ok(()));
        assert_eq!(second.alloc::<u32>(3), Err(Exhausted));
        assert_eq!(second.alloc::<u32>(2), Ok(()));
        assert_eq!(outer.remaining(), (0, 0));
    }

    #[test]
    #[cfg(feature = "std")]
    fn concurrent_builders_share_the_allowance() {
        let budget = Budget::new(1000, 1000);
        let spent = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        let mut spent = 0;
                        while budget.work(1).is_ok() {
                            spent += 1;
                        }
                        spent
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .sum::<usize>()
        });
        assert_eq!(spent, 1000);
        assert_eq!(budget.remaining(), (0, 1000));
    }
}
