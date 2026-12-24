use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::RangeInclusive;

use super::bunsetsu::{AcceptedPrefix, Spelling};
use super::rule_log::SpanVeto;
use crate::dictionary::{Dictionary, EntryRef, HitLog, RowHandle};
use crate::effects::{self, boundary};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum CarryStage {
    CompoundSlot,
    DictPhrase,
    DerivedLookup,
    CounterSpan,
    GoPrefix,
    BeyondNumeral,
    CoveringNumeral,
    TekiBase,
    PpanashiText,
    TariCompound,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum CarryVerdict {
    Same,
    Diverged,
    None,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum CarrySite {
    Remapped,
    Reconciled,
    MergeRule,
    AdjFollow,
    SuffixNoun,
    NominalChainCut,
    NominalChainHead,
    NominalPredicateRest,
    ResemblanceAnchor,
    CommaJosa,
    TailFrom,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Identity {
    Full,
    Order,
    Other,
}

impl Identity {
    fn of(carried: &RowHandle, got: Option<&RowHandle>) -> Self {
        match got {
            Some(row) if row == carried => Self::Full,
            Some(row) if row.same_row(carried) => Self::Order,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    Admitted,
    Vetoed(SpanVeto),
}

impl Admission {
    fn of(rejection: Option<SpanVeto>) -> Self {
        rejection.map_or(Self::Admitted, Self::Vetoed)
    }
}

impl fmt::Display for Admission {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Admitted => formatter.write_str("ok"),
            Self::Vetoed(veto) => formatter.write_str((*veto).into()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum AtLenKind {
    Below,
    Beyond,
    Reserved,
    Unreached,
    Miss,
    Hit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtLen {
    Below,
    Beyond,
    Reserved,
    Unreached,
    Miss,
    Hit { got: Option<RowHandle>, identity: Identity, admission: Admission },
}

impl AtLen {
    pub fn kind(&self) -> AtLenKind {
        match self {
            Self::Below => AtLenKind::Below,
            Self::Beyond => AtLenKind::Beyond,
            Self::Reserved => AtLenKind::Reserved,
            Self::Unreached => AtLenKind::Unreached,
            Self::Miss => AtLenKind::Miss,
            Self::Hit { .. } => AtLenKind::Hit,
        }
    }
}

impl fmt::Display for AtLen {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind: &'static str = self.kind().into();
        formatter.write_str(kind)?;
        let Self::Hit { got, identity, admission } = self else {
            return Ok(());
        };
        let identity: &'static str = (*identity).into();
        let facts = (layer_text(got.as_ref()), phrase_text(got.as_ref()));
        write!(
            formatter,
            " got={} glay={} gph={} id={identity} adm={admission}",
            RowLabel(*got),
            facts.0,
            facts.1
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    None,
    Equal(Option<RowHandle>),
    Longer(usize, Option<RowHandle>),
    Shorter(usize, Option<RowHandle>),
}

impl Outcome {
    fn of(carried_len: usize, got: Option<(&EntryRef<'_>, usize)>) -> Self {
        let Some((entry, len)) = got else {
            return Self::None;
        };
        match len.cmp(&carried_len) {
            Ordering::Equal => Self::Equal(entry.row),
            Ordering::Greater => Self::Longer(len, entry.row),
            Ordering::Less => Self::Shorter(len, entry.row),
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => formatter.write_str("none"),
            Self::Equal(row) => write!(formatter, "equal row={}", RowLabel(*row)),
            Self::Longer(len, row) => write!(formatter, "longer:{len} row={}", RowLabel(*row)),
            Self::Shorter(len, row) => write!(formatter, "shorter:{len} row={}", RowLabel(*row)),
        }
    }
}

struct RowLabel(Option<RowHandle>);

impl fmt::Display for RowLabel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(row) => write!(formatter, "{row}"),
            None => formatter.write_str("synthetic"),
        }
    }
}

const UNKNOWN_FACT: &str = "-";
const NO_OPS: &str = "-";

fn layer_text(row: Option<&RowHandle>) -> &'static str {
    row.map_or(UNKNOWN_FACT, |row| row.layer().label())
}

fn phrase_text(row: Option<&RowHandle>) -> &'static str {
    match row.map(RowHandle::is_phrase) {
        Some(true) => "1",
        Some(false) => "0",
        None => UNKNOWN_FACT,
    }
}

fn spelling_text(spelling: Spelling) -> &'static str {
    match spelling {
        Spelling::Written => "written",
        Spelling::Source => "source",
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attempt {
    pub stage: CarryStage,
    pub carried: AcceptedPrefix,
    pub at_len: AtLen,
    pub outcome: Outcome,
    pub ops: HitLog,
    pub rolled_back: bool,
}

impl Attempt {
    pub fn verdict(&self) -> CarryVerdict {
        match self.outcome {
            Outcome::None => CarryVerdict::None,
            Outcome::Equal(Some(row)) if row.same_row(&self.carried.row) => CarryVerdict::Same,
            Outcome::Equal(_) | Outcome::Longer(..) | Outcome::Shorter(..) => {
                CarryVerdict::Diverged
            }
        }
    }

    fn rolled_back(self) -> Self {
        Self { rolled_back: true, ..self }
    }
}

impl fmt::Display for Attempt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let stage: &'static str = self.stage.into();
        let carried = &self.carried;
        let row = Some(&carried.row);
        write!(
            formatter,
            "{CARRY_LINE_PREFIX}{stage} carried={}:{} lay={} ph={} sp={} awe={} eq={} out={} ops=",
            carried.row,
            carried.len,
            layer_text(row),
            phrase_text(row),
            spelling_text(carried.spelling),
            u8::from(carried.word_entry),
            self.at_len,
            self.outcome,
        )?;
        if self.ops.is_empty() {
            formatter.write_str(NO_OPS)?;
        } else {
            write!(formatter, "{}", self.ops)?;
        }
        if self.rolled_back {
            formatter.write_str(" rb")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CarryEvent {
    Attempt(Attempt),
    Dropped(CarrySite),
}

impl CarryEvent {
    pub fn trace_line(&self) -> Option<String> {
        match self {
            Self::Attempt(attempt) => Some(attempt.to_string()),
            Self::Dropped(_) => None,
        }
    }

    fn into_attempt(self) -> Option<Attempt> {
        match self {
            Self::Attempt(attempt) => Some(attempt),
            Self::Dropped(_) => None,
        }
    }
}

pub const CARRY_LINE_PREFIX: &str = "#carry ";

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CarryCensus {
    pub compared: BTreeMap<(CarryStage, CarryVerdict), usize>,
    pub at_len: BTreeMap<(CarryStage, AtLenKind), usize>,
    pub dropped: BTreeMap<CarrySite, usize>,
}

impl CarryCensus {
    pub fn tally(events: &[CarryEvent]) -> Self {
        let mut census = Self::default();
        for event in events {
            match event {
                CarryEvent::Attempt(attempt) if attempt.rolled_back => {}
                CarryEvent::Attempt(attempt) => {
                    *census.compared.entry((attempt.stage, attempt.verdict())).or_default() += 1;
                    *census.at_len.entry((attempt.stage, attempt.at_len.kind())).or_default() += 1;
                }
                CarryEvent::Dropped(site) => *census.dropped.entry(*site).or_default() += 1,
            }
        }
        census
    }
}

#[derive(Default)]
pub(crate) struct CarryLog {
    events: Vec<CarryEvent>,
    rolled_back: Vec<Attempt>,
}

impl CarryLog {
    pub(crate) fn len(&self) -> usize {
        self.events.len()
    }

    pub(crate) fn push(&mut self, event: CarryEvent) {
        self.events.push(event);
    }

    pub(crate) fn truncate(&mut self, len: usize) {
        if len < self.events.len() {
            let cut = self.events.split_off(len);
            let attempts = cut.into_iter().filter_map(CarryEvent::into_attempt);
            self.rolled_back.extend(attempts.map(Attempt::rolled_back));
        }
    }

    pub(crate) fn into_events(self) -> Vec<CarryEvent> {
        let Self { mut events, rolled_back } = self;
        events.extend(rolled_back.into_iter().map(CarryEvent::Attempt));
        events
    }
}

pub fn begin(recording: bool) {
    boundary::begin_carry_log(recording);
}

pub fn finish() -> Vec<CarryEvent> {
    boundary::take_carry_log()
}

pub fn len() -> usize {
    boundary::carry_log_len()
}

pub fn truncate(len: usize) {
    boundary::truncate_carry_log(len);
}

pub fn dropped(site: CarrySite) {
    effects::record_carry_event(CarryEvent::Dropped(site));
}

struct LiveAttempt {
    stage: CarryStage,
    carried: AcceptedPrefix,
    at_len: AtLen,
    ops: HitLog,
}

impl LiveAttempt {
    fn open(stage: CarryStage, carried: AcceptedPrefix, tried: &RangeInclusive<usize>) -> Self {
        let len = usize::from(carried.len);
        let at_len = if len < *tried.start() {
            AtLen::Below
        } else if len > *tried.end() {
            AtLen::Beyond
        } else {
            AtLen::Unreached
        };
        Self { stage, carried, at_len, ops: HitLog::default() }
    }

    fn carried_len(&self) -> usize {
        usize::from(self.carried.len)
    }
}

pub struct AttemptRecorder {
    live: Option<LiveAttempt>,
}

pub fn attempt(
    stage: CarryStage,
    carrier: Option<&AcceptedPrefix>,
    tried: RangeInclusive<usize>,
) -> AttemptRecorder {
    let live = carrier
        .filter(|_| effects::carry_log_open())
        .map(|carried| LiveAttempt::open(stage, *carried, &tried));
    AttemptRecorder { live }
}

impl AttemptRecorder {
    fn at_carried_len(&mut self, len: usize) -> Option<&mut LiveAttempt> {
        self.live.as_mut().filter(|live| live.carried_len() == len)
    }

    pub fn reserved(&mut self, len: usize) {
        if let Some(live) = self.at_carried_len(len) {
            live.at_len = AtLen::Reserved;
        }
    }

    pub fn lookup<T>(&mut self, len: usize, dictionary: &Dictionary, run: impl FnOnce() -> T) -> T {
        let Some(live) = self.at_carried_len(len) else {
            return run();
        };
        let (found, ops) = dictionary.capture_hits(run);
        live.ops = ops;
        found
    }

    pub fn looked(
        &mut self,
        len: usize,
        found: Option<&EntryRef<'_>>,
        rejection: Option<SpanVeto>,
    ) {
        let Some(live) = self.at_carried_len(len) else {
            return;
        };
        live.at_len = match found {
            None => AtLen::Miss,
            Some(entry) => AtLen::Hit {
                got: entry.row,
                identity: Identity::of(&live.carried.row, entry.row.as_ref()),
                admission: Admission::of(rejection),
            },
        };
    }

    pub fn finish(self, got: Option<(&EntryRef<'_>, usize)>) {
        let Some(live) = self.live else {
            return;
        };
        let outcome = Outcome::of(live.carried_len(), got);
        let LiveAttempt { stage, carried, at_len, ops } = live;
        let attempt = Attempt { stage, carried, at_len, outcome, ops, rolled_back: false };
        effects::record_carry_event(CarryEvent::Attempt(attempt));
    }
}

pub fn lookup_once<'dict>(
    stage: CarryStage,
    carrier: Option<&AcceptedPrefix>,
    dictionary: &'dict Dictionary,
    len: usize,
    lookup: impl FnOnce() -> Option<EntryRef<'dict>>,
) -> Option<EntryRef<'dict>> {
    let mut recorder = attempt(stage, carrier, len..=len);
    let found = recorder.lookup(len, dictionary, lookup);
    recorder.looked(len, found.as_ref(), None);
    recorder.finish(found.as_ref().map(|entry| (entry, len)));
    found
}
