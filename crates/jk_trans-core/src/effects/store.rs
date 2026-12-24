use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::boundary::EventTally;
use crate::case_frame::Logged;
use crate::token::LexicalChoice;
use crate::transfer::carry_log::{CarryEvent, CarryLog};
use crate::transfer::rewrite_table::vacant_probe::{
    EXAMPLE_ATTEMPTS_PER_KEY, EXAMPLES_PER_KEY, Entry as VacantEntry, Key as VacantKey,
};
use crate::transfer::rule_log::RuleEvent;

type StageTally = BTreeMap<(&'static str, String), (u64, u64)>;
type VacantTally = BTreeMap<VacantKey, VacantEntry>;

struct Faults {
    total: u64,
    first: Option<&'static str>,
}

static FAULTS: Mutex<Faults> = Mutex::new(Faults { total: 0, first: None });
static STAGE_TALLY: Mutex<StageTally> = Mutex::new(BTreeMap::new());
static VACANT_SHARDS: Mutex<Vec<Arc<Mutex<VacantTally>>>> = Mutex::new(Vec::new());

thread_local! {
    static EVENTS: RefCell<Vec<RuleEvent>> = const { RefCell::new(Vec::new()) };
    static EVENT_TALLY: Cell<EventTally> = const { Cell::new(EventTally::EMPTY) };
    static DISCARDED: RefCell<Vec<RuleEvent>> = const { RefCell::new(Vec::new()) };
    static EXPLORATORY: RefCell<Vec<RuleEvent>> = const { RefCell::new(Vec::new()) };
    static USES: RefCell<Option<Vec<LexicalChoice>>> = const { RefCell::new(None) };
    static CASE_FRAME_LOG: RefCell<Option<Vec<Logged>>> = const { RefCell::new(None) };
    static CARRY_LOG: RefCell<Option<CarryLog>> = const { RefCell::new(None) };
    static VACANT_LOCAL: Arc<Mutex<VacantTally>> = {
        let shard = Arc::new(Mutex::new(VacantTally::new()));
        locked(&VACANT_SHARDS).push(Arc::clone(&shard));
        shard
    };
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("the vacant_probe total is not poisoned")
}

fn stage_tally_locked() -> MutexGuard<'static, StageTally> {
    STAGE_TALLY.lock().expect("the stage_counts total is not poisoned")
}

fn faults_locked() -> MutexGuard<'static, Faults> {
    FAULTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn update_event_tally(update: impl FnOnce(&mut EventTally)) {
    EVENT_TALLY.with(|cell| {
        let mut tally = cell.get();
        update(&mut tally);
        cell.set(tally);
    });
}

pub(super) fn begin_event_tally() {
    update_event_tally(|tally| {
        *tally = EventTally { epoch: tally.epoch.wrapping_add(1), ..EventTally::EMPTY };
    });
}

pub(super) fn event_tally() -> EventTally {
    EVENT_TALLY.with(Cell::get)
}

pub(super) fn count_imported(events: usize) {
    update_event_tally(|tally| tally.imported = tally.imported.saturating_add(events as u32));
}

pub(super) fn count_reclaim_missing() {
    update_event_tally(|tally| tally.reclaim_missing = tally.reclaim_missing.saturating_add(1));
}

pub(super) fn push_event(event: RuleEvent) {
    update_event_tally(|tally| tally.created = tally.created.saturating_add(1));
    EVENTS.with(|events| events.borrow_mut().push(event));
}

pub(super) fn events_len() -> usize {
    EVENTS.with(|events| events.borrow().len())
}

pub(super) fn truncate_events(len: usize) {
    EVENTS.with(|events| {
        let mut events = events.borrow_mut();
        if events.len() > len {
            DISCARDED.with(|discarded| discarded.borrow_mut().extend(events.drain(len..)));
        }
    });
}

pub(super) fn take_events() -> Vec<RuleEvent> {
    EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

pub(super) fn detach_events_since(mark: usize) -> Vec<RuleEvent> {
    EVENTS.with(|events| {
        let mut events = events.borrow_mut();
        let from = mark.min(events.len());
        events.drain(from..).collect()
    })
}

pub(super) fn adopt_events(carried: Vec<RuleEvent>) {
    EVENTS.with(|events| events.borrow_mut().extend(carried));
}

pub(super) fn stash_exploratory(events: Vec<RuleEvent>) {
    EXPLORATORY.with(|exploratory| exploratory.borrow_mut().extend(events));
}

pub(super) fn stash_exploratory_at_exit(events: Vec<RuleEvent>) {
    let _ = EXPLORATORY.try_with(|exploratory| exploratory.borrow_mut().extend(events));
}

pub(super) fn take_discarded() -> Vec<RuleEvent> {
    DISCARDED.with(|discarded| std::mem::take(&mut *discarded.borrow_mut()))
}

pub(super) fn take_exploratory() -> Vec<RuleEvent> {
    EXPLORATORY.with(|exploratory| std::mem::take(&mut *exploratory.borrow_mut()))
}

pub(super) fn begin_uses(on: bool) {
    USES.with(|uses| *uses.borrow_mut() = on.then(Vec::new));
}

pub(super) fn uses_open() -> bool {
    USES.with(|uses| uses.borrow().is_some())
}

pub(super) fn push_use(choice: LexicalChoice) {
    USES.with(|uses| {
        if let Some(log) = uses.borrow_mut().as_mut() {
            log.push(choice);
        }
    });
}

pub(super) fn uses_len() -> usize {
    USES.with(|uses| uses.borrow().as_ref().map_or(0, Vec::len))
}

pub(super) fn truncate_uses(len: usize) {
    USES.with(|uses| {
        if let Some(log) = uses.borrow_mut().as_mut() {
            log.truncate(len);
        }
    });
}

pub(super) fn take_uses() -> Vec<LexicalChoice> {
    USES.with(|uses| uses.borrow_mut().take().unwrap_or_default())
}

pub(super) fn begin_case_frame_log(on: bool) {
    CASE_FRAME_LOG.with(|log| *log.borrow_mut() = on.then(Vec::new));
}

pub(super) fn case_frame_log_open() -> bool {
    CASE_FRAME_LOG.with(|log| log.borrow().is_some())
}

pub(super) fn push_case_frame(logged: Logged) {
    CASE_FRAME_LOG.with(|log| {
        if let Some(entries) = log.borrow_mut().as_mut() {
            entries.push(logged);
        }
    });
}

pub(super) fn case_frame_log_len() -> usize {
    CASE_FRAME_LOG.with(|log| log.borrow().as_ref().map_or(0, Vec::len))
}

pub(super) fn truncate_case_frame_log(len: usize) {
    CASE_FRAME_LOG.with(|log| {
        if let Some(entries) = log.borrow_mut().as_mut() {
            entries.truncate(len);
        }
    });
}

pub(super) fn take_case_frame_log() -> Option<Vec<Logged>> {
    CASE_FRAME_LOG.with(|log| log.borrow_mut().take())
}

pub(super) fn begin_carry_log(on: bool) {
    CARRY_LOG.with(|log| *log.borrow_mut() = on.then(CarryLog::default));
}

pub(super) fn carry_log_open() -> bool {
    CARRY_LOG.with(|log| log.borrow().is_some())
}

pub(super) fn push_carry_event(event: CarryEvent) {
    CARRY_LOG.with(|log| {
        if let Some(entries) = log.borrow_mut().as_mut() {
            entries.push(event);
        }
    });
}

pub(super) fn carry_log_len() -> usize {
    CARRY_LOG.with(|log| log.borrow().as_ref().map_or(0, CarryLog::len))
}

pub(super) fn truncate_carry_log(len: usize) {
    CARRY_LOG.with(|log| {
        if let Some(entries) = log.borrow_mut().as_mut() {
            entries.truncate(len);
        }
    });
}

pub(super) fn take_carry_log() -> Vec<CarryEvent> {
    CARRY_LOG.with(|log| log.borrow_mut().take().map_or_else(Vec::new, CarryLog::into_events))
}

pub(super) fn push_fault(row_id: &'static str) {
    let mut faults = faults_locked();
    faults.total += 1;
    faults.first.get_or_insert(row_id);
}

pub(super) fn fault_total() -> u64 {
    faults_locked().total
}

pub(super) fn first_fault() -> Option<(u64, &'static str)> {
    let faults = faults_locked();
    faults.first.map(|first| (faults.total, first))
}

pub(super) fn tally_stage(kind: &'static str, name: String, hit: bool) {
    let mut tally = stage_tally_locked();
    let (tries, hits) = tally.entry((kind, name)).or_default();
    *tries += 1;
    *hits += u64::from(hit);
}

pub(super) fn read_stage_tally<R>(read: impl FnOnce(&StageTally) -> R) -> R {
    read(&stage_tally_locked())
}

fn takes_example(entry: &VacantEntry) -> bool {
    entry.count <= EXAMPLE_ATTEMPTS_PER_KEY && entry.examples.len() < EXAMPLES_PER_KEY
}

fn takes_example_after_next_count(entry: &VacantEntry) -> bool {
    entry.count < EXAMPLE_ATTEMPTS_PER_KEY && entry.examples.len() < EXAMPLES_PER_KEY
}

pub(super) fn vacant_wants_example(key: &VacantKey) -> bool {
    VACANT_LOCAL.with(|shard| {
        let tally = locked(shard);
        tally.get(key).map_or_else(
            || takes_example_after_next_count(&VacantEntry::default()),
            takes_example_after_next_count,
        )
    })
}

pub(super) fn tally_vacant_probe(key: VacantKey, example: Option<String>) {
    VACANT_LOCAL.with(|shard| {
        let mut tally = locked(shard);
        let entry = tally.entry(key).or_default();
        entry.count += 1;
        if let Some(example) = example
            && takes_example(entry)
            && !entry.examples.contains(&example)
        {
            entry.examples.push(example);
        }
    })
}

pub(super) fn merged_vacant_tally() -> BTreeMap<VacantKey, VacantEntry> {
    let mut merged = VacantTally::new();
    for shard in locked(&VACANT_SHARDS).iter() {
        for (key, entry) in locked(shard).iter() {
            let total = merged.entry(*key).or_default();
            total.count += entry.count;
            for example in &entry.examples {
                if total.examples.len() < EXAMPLES_PER_KEY && !total.examples.contains(example) {
                    total.examples.push(example.clone());
                }
            }
        }
    }
    merged
}
