use std::collections::BTreeMap;

use super::capture::{NoStore, mark_no_store};
use super::store;
use crate::case_frame::Logged;
use crate::token::LexicalChoice;
use crate::transfer::carry_log::CarryEvent;
use crate::transfer::rewrite_table::vacant_probe::{Entry as VacantEntry, Key as VacantKey};
use crate::transfer::rule_log::RuleEvent;

fn boundary<T>(operation: impl FnOnce() -> T) -> T {
    mark_no_store(NoStore::BOUNDARY_OP);
    operation()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventTally {
    pub epoch: u32,
    pub created: u32,
    pub imported: u32,
    pub reclaim_missing: u32,
}

impl EventTally {
    pub(super) const EMPTY: Self = Self { epoch: 0, created: 0, imported: 0, reclaim_missing: 0 };
}

pub fn begin_event_tally() {
    boundary(store::begin_event_tally);
}

pub fn event_tally() -> EventTally {
    boundary(store::event_tally)
}

pub fn count_imported(events: usize) {
    boundary(|| store::count_imported(events));
}

pub fn count_reclaim_missing() {
    boundary(store::count_reclaim_missing);
}

pub fn events_len() -> usize {
    boundary(store::events_len)
}

pub fn truncate_events(len: usize) {
    boundary(|| store::truncate_events(len));
}

pub fn take_events() -> Vec<RuleEvent> {
    boundary(store::take_events)
}

pub fn detach_events_since(mark: usize) -> Vec<RuleEvent> {
    boundary(|| store::detach_events_since(mark))
}

pub fn adopt_events(carried: Vec<RuleEvent>) {
    boundary(|| store::adopt_events(carried));
}

pub fn stash_exploratory(events: Vec<RuleEvent>) {
    boundary(|| store::stash_exploratory(events));
}

pub fn stash_exploratory_at_exit(events: Vec<RuleEvent>) {
    boundary(|| store::stash_exploratory_at_exit(events));
}

pub fn take_discarded() -> Vec<RuleEvent> {
    boundary(store::take_discarded)
}

pub fn take_exploratory() -> Vec<RuleEvent> {
    boundary(store::take_exploratory)
}

pub fn begin_uses(on: bool) {
    boundary(|| store::begin_uses(on));
}

pub fn uses_len() -> usize {
    boundary(store::uses_len)
}

pub fn truncate_uses(len: usize) {
    boundary(|| store::truncate_uses(len));
}

pub fn take_uses() -> Vec<LexicalChoice> {
    boundary(store::take_uses)
}

pub fn begin_case_frame_log(on: bool) {
    boundary(|| store::begin_case_frame_log(on));
}

pub fn case_frame_log_len() -> usize {
    boundary(store::case_frame_log_len)
}

pub fn truncate_case_frame_log(len: usize) {
    boundary(|| store::truncate_case_frame_log(len));
}

pub fn take_case_frame_log() -> Option<Vec<Logged>> {
    boundary(store::take_case_frame_log)
}

pub fn begin_carry_log(on: bool) {
    boundary(|| store::begin_carry_log(on));
}

pub fn carry_log_len() -> usize {
    boundary(store::carry_log_len)
}

pub fn truncate_carry_log(len: usize) {
    boundary(|| store::truncate_carry_log(len));
}

pub fn take_carry_log() -> Vec<CarryEvent> {
    boundary(store::take_carry_log)
}

pub fn fault_total() -> u64 {
    boundary(store::fault_total)
}

pub fn first_fault() -> Option<(u64, &'static str)> {
    boundary(store::first_fault)
}

pub fn read_stage_tally<R>(read: impl FnOnce(&BTreeMap<(&'static str, String), (u64, u64)>) -> R) -> R {
    boundary(|| store::read_stage_tally(read))
}

pub fn merged_vacant_tally() -> BTreeMap<VacantKey, VacantEntry> {
    boundary(store::merged_vacant_tally)
}
