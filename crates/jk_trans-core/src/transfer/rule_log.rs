use std::cell::Cell;

use super::decision::DecisionPoint;
use super::lexicon::{LookupGuard, RowScope, Selection};
use super::token_origins::Origins;
use crate::dictionary::SurfaceRow;
use crate::feature_dump::{SpanProvenance, reject_char_span};
use crate::conjugate::{PredOp, TextOriginScope};
use crate::effects::{self, Effect, boundary};
use jk_trans_lexicon::lex_record::{GlossSitesScope, Recording};
use jk_trans_rules_ir::reader::Phase;

thread_local! {
    static FLAGS: Cell<DiagnosticFlags> = const {
        Cell::new(DiagnosticFlags {
            rule_log: false,
            check_ops: false,
            punct_events: false,
            text_origin: false,
            recording: Recording::Off,
        })
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum ChainOutcome {
    Apply,
    Done,
    Fail,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuleEvent {
    Rewrite { stage: &'static str, id: &'static str, at: u32 },
    Branch { family: &'static str, id: String },
    Chain { id: &'static str, class: &'static str, outcome: ChainOutcome, from: u32, to: u32 },
    ChainOps { id: &'static str, class: &'static str, outcome: ChainOutcome, relation: String, verdict: OpsVerdict },
    ChainStem {
        id: &'static str,
        from: u32,
        to: u32,
        text: String,
        layers: String,
        outer_op: Option<PredOp>,
        source_benefactive: bool,
    },
    Decision { point: DecisionPoint, start: u32, end: u32, chosen: &'static str, rule: &'static str },
    Word { rule: &'static str, at: u32, surface: String, korean: String, lemma: Option<String> },
    LookupReject {
        tokens: u32,
        surface: String,
        reason: LookupGuard,
        branch: RowScope,
        at: SpanProvenance,
        rows: Vec<SurfaceRow>,
        selection: Selection,
    },
    SpanReject {
        tokens: u32,
        surface: String,
        reason: SpanVeto,
        at: SpanProvenance,
        rows: Vec<SurfaceRow>,
        selection: Selection,
    },
}

#[derive(Clone, Copy)]
pub struct SpanSite<'a> {
    located: Option<(Origins<'a>, usize, usize)>,
}

impl<'a> SpanSite<'a> {
    pub const UNLOCATED: Self = Self { located: None };

    pub fn at(origins: Origins<'a>, start: usize, len: usize) -> Self {
        Self { located: Some((origins, start, len)) }
    }

    pub fn sub(&self, offset: usize, len: usize) -> SpanSite<'a> {
        Self { located: self.located.map(|(origins, start, _)| (origins, start + offset, len)) }
    }

    pub fn provenance(&self) -> SpanProvenance {
        match self.located {
            Some((origins, start, len)) => reject_char_span(origins, start..start + len),
            None => SpanProvenance::Ambiguous,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum SpanVeto {
    SpanGapBefore,
    SpanPunctuation,
    SpanBoundaryBar,
    SpanNumeralTail,
    SpanIndirectQuestion,
    PhraseContextBlocked,
    InsideLongerWord,
    SouWithoutTo,
    KaBeforeMo,
    NiBeforeKimaru,
    ShapedNiBeforeNaru,
    RenyouBeforeLightVerb,
    KotoBeforeFrameTail,
    NumeralSpanRejected,
    PersonGlossOverSideHou,
    ExtentSuffixTail,
    TabiNoun,
    VerbDerivedPair,
    SouAfterContinuative,
    TariLightVerb,
    GreetingPhraseGloss,
    CompoundCutsAdjectiveStemSou,
    NaruAfterContinuative,
    PurposeVerbAfterContinuative,
    HonorificNiNaru,
    HonorificNoHead,
    PhraseEndsAfterMiss,
    PermissionHeadAfterTeMo,
    TeBeforeTeAuxiliary,
    KaBeforeTrailingQuote,
    ToShiteInNounPhrase,
    StateWithNiArgument,
}

#[derive(Clone, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum OpsVerdict {
    Match(Vec<usize>),
    Mismatch,
    Undeclared,
    #[strum(serialize = "-")]
    Fail,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpsAlternative {
    pub group: String,
    pub outcome: &'static str,
    pub text: String,
}

fn declarations() -> &'static [super::chain_ops::Decl<'static>] {
    super::rules_loaded::chain_ops()
}

pub fn chain_ops_alternatives() -> Vec<OpsAlternative> {
    declarations()
        .iter()
        .map(|decl| OpsAlternative {
            group: decl.group.to_owned(),
            outcome: if decl.done { "done" } else { "apply" },
            text: decl.text(),
        })
        .collect()
}

pub fn judge_chain_ops(
    id: &str,
    outcome: ChainOutcome,
    stem: &[&'static str],
    polarity: &[&'static str],
    time: &[&'static str],
    after: &[&'static str],
) -> OpsVerdict {
    if outcome == ChainOutcome::Fail {
        return OpsVerdict::Fail;
    }
    let done = outcome == ChainOutcome::Done;
    let mut declared = false;
    let mut hits = Vec::new();
    for (index, decl) in declarations().iter().enumerate() {
        if decl.group != id || decl.done != done {
            continue;
        }
        declared = true;
        if decl.matches(stem, polarity, time, after) {
            hits.push(index);
        }
    }
    if !hits.is_empty() {
        OpsVerdict::Match(hits)
    } else if declared {
        OpsVerdict::Mismatch
    } else {
        OpsVerdict::Undeclared
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuleInfo {
    pub stage: &'static str,
    pub id: &'static str,
    pub class: &'static str,
    pub order: u32,
}

pub const STAGES: [&str; 5] = [
    Phase::Lexical.name(),
    Phase::Analysis.name(),
    Phase::Grammar.name(),
    Phase::Branch.name(),
    Phase::Chain.name(),
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DiagnosticFlags {
    pub rule_log: bool,
    pub check_ops: bool,
    pub punct_events: bool,
    pub text_origin: bool,
    pub recording: Recording,
}

pub struct DiagnosticScope {
    previous: DiagnosticFlags,
    _text_origin: TextOriginScope,
    _gloss_sites: GlossSitesScope,
}

impl DiagnosticScope {
    pub fn enter(flags: DiagnosticFlags) -> Self {
        Self {
            previous: FLAGS.with(|cell| cell.replace(flags)),
            _text_origin: TextOriginScope::enter(flags.text_origin),
            _gloss_sites: GlossSitesScope::enter(flags.recording),
        }
    }
}

impl Drop for DiagnosticScope {
    fn drop(&mut self) {
        FLAGS.with(|cell| cell.set(self.previous));
    }
}

pub fn enabled() -> bool {
    FLAGS.with(|cell| cell.get().rule_log)
}

pub fn check_ops_enabled() -> bool {
    FLAGS.with(|cell| cell.get().check_ops)
}

pub fn punct_events_enabled() -> bool {
    FLAGS.with(|cell| cell.get().punct_events)
}

pub fn push(event: RuleEvent) {
    effects::emit(Effect::Event(event));
}

pub fn push_branch(family: &'static str, id: impl FnOnce() -> String) {
    if enabled() {
        push(RuleEvent::Branch { family, id: id() });
    }
}

pub fn len() -> usize {
    boundary::events_len()
}

pub fn truncate(len: usize) {
    boundary::truncate_events(len);
}

pub fn take() -> Vec<RuleEvent> {
    if !enabled() {
        return Vec::new();
    }
    boundary::take_events()
}

pub fn explore_taken() {
    let events = take();
    if !events.is_empty() {
        boundary::stash_exploratory(events);
    }
}

pub fn reclaim_counted(holder: &mut Vec<RuleEvent>, events: &[RuleEvent]) {
    for event in events {
        match holder.iter().position(|held| held == event) {
            Some(at) => {
                holder.remove(at);
            }
            None => boundary::count_reclaim_missing(),
        }
    }
}

pub fn take_discarded() -> Vec<RuleEvent> {
    boundary::take_discarded()
}

pub fn take_exploratory() -> Vec<RuleEvent> {
    boundary::take_exploratory()
}

#[derive(Debug, Default)]
pub struct AnalysisEvents(Vec<RuleEvent>);

impl AnalysisEvents {
    pub fn detach_since(mark: usize) -> Self {
        if !enabled() {
            return Self::default();
        }
        Self(boundary::detach_events_since(mark))
    }

    pub fn adopt(&mut self) {
        if self.0.is_empty() {
            return;
        }
        boundary::adopt_events(std::mem::take(&mut self.0));
    }
}

impl Clone for AnalysisEvents {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Drop for AnalysisEvents {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        boundary::stash_exploratory_at_exit(std::mem::take(&mut self.0));
    }
}

pub fn rule_catalog() -> Vec<RuleInfo> {
    let mut rules = Vec::new();
    for stage in ["lexical", "analysis", "grammar", "branch"] {
        let rows = super::rewrite_table::rule_rows(stage);
        rules.extend(rows.into_iter().enumerate().map(|(position, id)| RuleInfo { stage, id, class: "-", order: position as u32 + 1 }));
    }
    rules.extend(super::grammar::predicate_chain::chain_groups().enumerate().map(|(position, (id, class))| RuleInfo {
        stage: "chain",
        id,
        class,
        order: position as u32 + 1,
    }));
    rules
}
