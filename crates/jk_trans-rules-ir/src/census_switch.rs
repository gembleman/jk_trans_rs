use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static PAUSED: Cell<bool> = const { Cell::new(false) };
}

pub fn paused<T>(run: impl FnOnce() -> T) -> T {
    let before = PAUSED.with(|paused| paused.replace(true));
    let output = run();
    PAUSED.with(|paused| paused.set(before));
    output
}

pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed) && !PAUSED.with(Cell::get)
}
