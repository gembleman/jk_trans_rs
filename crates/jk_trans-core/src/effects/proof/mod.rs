#[cfg(feature = "memo_fault")]
mod armed;
#[cfg(not(feature = "memo_fault"))]
mod disarmed;

#[cfg(feature = "memo_fault")]
pub use armed::report;
#[cfg(feature = "memo_fault")]
pub(super) use armed::{after_emit, drops, run_begins};
#[cfg(not(feature = "memo_fault"))]
pub use disarmed::report;
#[cfg(not(feature = "memo_fault"))]
pub(super) use disarmed::{after_emit, drops, run_begins};
