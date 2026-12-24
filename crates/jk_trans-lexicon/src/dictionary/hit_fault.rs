#[cfg(feature = "memo_fault")]
mod armed {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    static DROP_HITS: AtomicBool = AtomicBool::new(false);
    static INJECTIONS: AtomicU64 = AtomicU64::new(0);

    pub fn arm_drop_hits() {
        DROP_HITS.store(true, Ordering::Relaxed);
    }

    pub fn injections() -> u64 {
        INJECTIONS.load(Ordering::Relaxed)
    }

    pub(in crate::dictionary) fn drops() -> bool {
        let dropped = DROP_HITS.load(Ordering::Relaxed);
        if dropped {
            INJECTIONS.fetch_add(1, Ordering::Relaxed);
        }
        dropped
    }
}

#[cfg(feature = "memo_fault")]
pub use armed::{arm_drop_hits, injections};
#[cfg(feature = "memo_fault")]
pub(super) use armed::drops;

#[cfg(not(feature = "memo_fault"))]
#[inline(always)]
pub(super) fn drops() -> bool {
    false
}
