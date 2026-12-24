use std::cell::Cell;
use std::str::FromStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::effects::Effect;

const SPEC_ENV: &str = "JK_TRANS_MEMO_FAULT";
const PANIC_PREFIX: &str = "panic_mid_run:";
const DROP_PREFIX: &str = "drop_";

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
enum Dropped {
    Event,
    SenseUse,
    CaseFrame,
    RuleFault,
    StageTally,
    VacantProbe,
    DictionaryHit,
}

impl Dropped {
    fn of(effect: &Effect) -> Self {
        match effect {
            Effect::Event(_) => Self::Event,
            Effect::SenseUse(_) => Self::SenseUse,
            Effect::CaseFrame(_) => Self::CaseFrame,
            Effect::RuleFault(_) => Self::RuleFault,
            Effect::StageTally { .. } => Self::StageTally,
            Effect::VacantProbe { .. } => Self::VacantProbe,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    PanicMidRun { after_emits: u64 },
    Drop(Dropped),
}

struct Armed {
    spec: String,
    fault: Fault,
}

static ARMED: OnceLock<Option<Armed>> = OnceLock::new();
static INJECTIONS: AtomicU64 = AtomicU64::new(0);
static PANICKED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static EMITS_IN_RUN: Cell<u64> = const { Cell::new(0) };
}

fn parse(spec: &str) -> Option<Fault> {
    if let Some(after_emits) = spec.strip_prefix(PANIC_PREFIX) {
        return after_emits.parse().ok().map(|after_emits| Fault::PanicMidRun { after_emits });
    }
    let kind = spec.strip_prefix(DROP_PREFIX)?;
    Dropped::from_str(kind).ok().map(Fault::Drop)
}

fn arm() -> Option<Armed> {
    let spec = std::env::var(SPEC_ENV).ok()?;
    let fault = parse(&spec).unwrap_or_else(|| panic!("{SPEC_ENV}={spec}: unknown memo fault"));
    if matches!(fault, Fault::Drop(Dropped::DictionaryHit)) {
        jk_trans_lexicon::dictionary::hit_fault::arm_drop_hits();
    }
    Some(Armed { spec, fault })
}

fn active() -> Option<&'static Armed> {
    ARMED.get_or_init(arm).as_ref()
}

pub(in crate::effects) fn run_begins() {
    EMITS_IN_RUN.set(0);
    active();
}

pub(in crate::effects) fn drops(effect: &Effect) -> bool {
    let Some(Armed { fault: Fault::Drop(kind), .. }) = active() else { return false };
    let dropped = Dropped::of(effect) == *kind;
    if dropped {
        INJECTIONS.fetch_add(1, Ordering::Relaxed);
    }
    dropped
}

pub(in crate::effects) fn after_emit() {
    let Some(Armed { fault: Fault::PanicMidRun { after_emits }, .. }) = active() else { return };
    let emitted = EMITS_IN_RUN.get() + 1;
    EMITS_IN_RUN.set(emitted);
    if emitted >= *after_emits && !PANICKED.swap(true, Ordering::SeqCst) {
        INJECTIONS.fetch_add(1, Ordering::Relaxed);
        panic!("memo_fault panic_mid_run after {emitted} emits");
    }
}

pub fn report() {
    let Some(Armed { spec, .. }) = active() else { return };
    let injections = INJECTIONS.load(Ordering::Relaxed)
        + jk_trans_lexicon::dictionary::hit_fault::injections();
    eprintln!("memo_fault {spec} injections={injections}");
}
