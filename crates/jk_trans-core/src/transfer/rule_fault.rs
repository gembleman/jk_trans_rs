use crate::effects::{self, Effect, boundary};

pub fn record(row_id: &'static str) {
    effects::emit(Effect::RuleFault(row_id));
}

pub fn total() -> u64 {
    boundary::fault_total()
}

pub fn report() {
    let Some((total, first)) = boundary::first_fault() else { return };
    eprintln!("rule faults: {total} (first: {first})");
}
