use std::hash::BuildHasher;
use std::sync::atomic::{AtomicBool, Ordering};

use super::rule_log::RuleEvent;
use super::stage_counts;
use super::Translation;
use crate::effects::boundary;
use crate::fast_hash::FixedState;

const COUNT_COLUMNS: [&str; 7] = [
    "created",
    "imported",
    "fired",
    "discarded",
    "reclaim_missing",
    "fired_digest",
    "discarded_digest",
];

static RECORDING: AtomicBool = AtomicBool::new(false);

pub fn enable() {
    RECORDING.store(true, Ordering::Relaxed);
}

fn recording() -> bool {
    RECORDING.load(Ordering::Relaxed)
}

pub fn begin_line() {
    if recording() {
        boundary::begin_event_tally();
        stage_counts::begin_line();
    }
}

pub fn epoch() -> u32 {
    if recording() { boundary::event_tally().epoch } else { 0 }
}

pub fn count_imported(prepared_epoch: u32, events: usize) {
    if recording() && prepared_epoch != epoch() {
        boundary::count_imported(events);
    }
}

pub fn columns() -> Vec<String> {
    let stages = stage_counts::enabled().then(stage_counts::line_count_names).unwrap_or_default();
    COUNT_COLUMNS.iter().chain(&stages).map(|name| (*name).to_owned()).collect()
}

pub fn finish_line(translation: &Translation) -> Option<Vec<String>> {
    if !recording() {
        return None;
    }
    let tally = boundary::event_tally();
    let mut fields = vec![
        tally.created.to_string(),
        tally.imported.to_string(),
        translation.rule_events.len().to_string(),
        translation.discarded_rule_events.len().to_string(),
        tally.reclaim_missing.to_string(),
        format!("{:016x}", multiset_digest(&translation.rule_events)),
        format!("{:016x}", multiset_digest(&translation.discarded_rule_events)),
    ];
    fields.extend(stage_counts::line_counts().into_iter().flatten().map(|count| count.to_string()));
    Some(fields)
}

fn multiset_digest(events: &[RuleEvent]) -> u64 {
    let state = FixedState::default();
    events.iter().fold(0u64, |sum, event| sum.wrapping_add(state.hash_one(format!("{event:?}"))))
}
