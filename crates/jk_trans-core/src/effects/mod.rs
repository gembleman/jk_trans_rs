pub mod boundary;
mod capture;
mod proof;
mod store;

use jk_trans_lexicon::dictionary::HitLog;

use crate::case_frame::Logged;
use crate::dictionary::Dictionary;
use crate::token::LexicalChoice;
use crate::transfer::carry_log::CarryEvent;
use crate::transfer::token_origins::{DocAnswer, DocQuery, ReadLog};
use crate::transfer::rewrite_table::vacant_probe::Key as VacantKey;
use crate::transfer::rule_log::RuleEvent;

pub use capture::NoStore;
pub use proof::report as report_memo_fault;

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Event(RuleEvent),
    SenseUse(LexicalChoice),
    CaseFrame(Logged),
    RuleFault(&'static str),
    StageTally { kind: &'static str, name: Box<str>, hit: bool },
    VacantProbe { key: VacantKey, example: Option<String> },
}

#[derive(Debug, PartialEq)]
pub struct EffectLog {
    pub core: Box<[Effect]>,
    pub dictionary: HitLog,
}

pub struct Captured<T> {
    pub value: T,
    #[expect(dead_code, reason = "replayed by the segmentation memo from step S1")]
    pub log: EffectLog,
    #[expect(dead_code, reason = "validates the segmentation memo hit from step S1")]
    pub reads: ReadLog,
    #[expect(dead_code, reason = "gates the segmentation memo store from step S1")]
    pub no_store: NoStore,
}

pub fn capture<T>(dictionary: &Dictionary, run: impl FnOnce() -> T) -> Captured<T> {
    let frame = capture::FrameGuard::open();
    let (value, hits) = dictionary.capture_hits(run);
    let (core, reads, no_store) = frame.close();
    let log = EffectLog { core: core.into_boxed_slice(), dictionary: hits };
    Captured { value, log, reads, no_store }
}

pub fn emit(effect: Effect) {
    if !capture::is_open() {
        write(effect);
        return;
    }
    if proof::drops(&effect) {
        capture::record(effect);
        return;
    }
    let copy = effect.clone();
    write(effect);
    capture::record(copy);
    proof::after_emit();
}

fn write(effect: Effect) {
    match effect {
        Effect::Event(event) => store::push_event(event),
        Effect::SenseUse(choice) => store::push_use(choice),
        Effect::CaseFrame(logged) => store::push_case_frame(logged),
        Effect::RuleFault(row_id) => store::push_fault(row_id),
        Effect::StageTally { kind, name, hit } => store::tally_stage(kind, name.into_string(), hit),
        Effect::VacantProbe { key, example } => store::tally_vacant_probe(key, example),
    }
}

pub fn emit_sense_use(choice: LexicalChoice) {
    if store::uses_open() {
        emit(Effect::SenseUse(choice));
    }
}

pub fn emit_case_frame(logged: impl FnOnce() -> Logged) {
    if store::case_frame_log_open() {
        emit(Effect::CaseFrame(logged()));
    }
}

pub fn case_frame_log_open() -> bool {
    store::case_frame_log_open()
}

pub fn carry_log_open() -> bool {
    store::carry_log_open()
}

pub fn record_carry_event(event: CarryEvent) {
    if store::carry_log_open() {
        boundary_op();
        store::push_carry_event(event);
    }
}

pub fn emit_vacant_probe(key: VacantKey, window: impl FnOnce() -> String) {
    let example = store::vacant_wants_example(&key).then(window);
    emit(Effect::VacantProbe { key, example });
}

pub fn record_read(query: DocQuery, answer: impl FnOnce() -> DocAnswer) {
    capture::record_read(query, answer);
}

pub fn boundary_op() {
    capture::mark_no_store(NoStore::BOUNDARY_OP);
}

pub fn unmodelled(reason: NoStore) {
    capture::mark_no_store(reason);
}

pub fn reset_frames() {
    capture::reset();
}
