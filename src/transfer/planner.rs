use crate::token::{ctype, pos};
use crate::ja_form::JaForm;
use crate::transfer::context::punct::{has_clause_feeling_mark, is_closing_quote_surface};
use crate::semantic_class::{self, SemClass};
use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::ops::{ControlFlow, Deref, DerefMut, Index, IndexMut, Range, RangeFrom, RangeFull, RangeTo};
use std::slice::SliceIndex;
use super::token_origins::SlottedOwned;
use super::*;
use crate::dictionary::{CollocationParts, CollocationTable, CollocationVoice, LeadParticle};
use crate::transfer::pattern_trace::{self, AttemptGuard};

const PLANNER_RETRY_ATTEMPT: &str = "planner_retry";
const MERGED_PIECES_ATTEMPT: &str = "merged_pieces";
const ANSWER_LOOKAHEAD_TOKENS: usize = 10;
const SUBJECT_LOOKBACK_NODES: usize = 20;
const SECOND_PERSON_LOOKBACK_NODES: usize = 12;
const AGENTIVE_LOOKBACK_NODES: usize = 12;
const AGENT_LOOKBACK_NODES: usize = 6;
const CAUSEE_LOOKBACK_NODES: usize = 12;

mod adverbial;
mod collocation;
mod condition;
mod consume;
mod copula_residue;
mod detached_tail;
mod fallback_tail;
mod fixed_phrase;
mod fixed_phrase_table;
mod formal_phrase;
mod host;
mod hou;
mod independent;
mod kikareru;
mod nante;
mod nominal;
mod nominal_tail;
mod orphan_tail;
mod polite_tail;
mod predicate;
mod predicate_tail;
mod question_tail;
mod quote;
mod retry;
mod retry_trace;
mod run;
mod stages;
mod te_chain;
mod voice;
mod word_sense;

pub(super) use copula_residue::check_copula_residue;
pub(super) use polite_tail::record_last_resort_tails;
pub(super) use retry_trace::{LoggedFailure, RetryVariant, Unadopted};
pub(super) use run::LineFacts;
use retry_trace::{
    MergedRetryPath, MergedRetryStep, trace_merged_piece, trace_merged_pieces, trace_merged_retry,
};
use polite_tail::TailPass;
use collocation::{CollocationNoun, SplitNoun};
use voice::{VerbReading, short_causative_base};
use jk_trans_rules_ir::generate_schema::CollocCond;
use jk_trans_rules_ir::lexicon_rules::CollocCondSet;

#[derive(Clone)]
pub(super) struct UnknownEntry {
    pub(super) surface: String,
    pub(super) start: usize,
    pub(super) resolved: bool,
}

const UNSUPPORTED_STEP: &str = "UNSUPPORTED";

fn dead_end_summary(steps: &[String]) -> Option<String> {
    let parsed: Vec<(&str, &str)> = steps.iter().filter_map(|step| step.rsplit_once('→')).collect();
    let stuck = parsed.iter().position(|&(_, category)| category == UNSUPPORTED_STEP)?;
    let (_, recognized) = parsed.get(stuck.checked_sub(1)?)?;
    Some(format!("{recognized}→{}", parsed[stuck].0))
}

fn stuck_token_positions(tokens: &[Token], segment: &Bunsetsu, summary: &str) -> Vec<usize> {
    let Some((_, stuck_surface)) = summary.rsplit_once('→') else {
        return Vec::new();
    };
    (segment.function.start..segment.function.end.min(tokens.len()))
        .filter(|&position| tokens[position].surface.as_ref() == stuck_surface)
        .collect()
}

fn dead_end_line(positions: &[usize], summary: &str) -> String {
    let joined: Vec<String> = positions.iter().map(usize::to_string).collect();
    format!("{DEAD_END_LINE_PREFIX}{}\t{summary}", joined.join(","))
}

fn stuck_token_read_by_chain(nodes: &[PlanNode], position: usize) -> bool {
    nodes.iter().any(|node| {
        matches!(&node.origin, PlanOrigin::Tokens(span) if span.start <= position && position < span.end)
            && matches!(node.kind(), PlanNodeKind::Predicate(_) | PlanNodeKind::StutterFiller)
    })
}

fn plan_kind_name(kind: &PlanNodeKind) -> &'static str {
    match kind {
        PlanNodeKind::Word { .. } => "Word",
        PlanNodeKind::Nominal(_) => "Nominal",
        PlanNodeKind::Predicate(_) => "Predicate",
        PlanNodeKind::Punctuation { .. } => "Punctuation",
        PlanNodeKind::QuotedJosa { .. } => "QuotedJosa",
        PlanNodeKind::ClosingBracketParticles(_) => "ClosingBracketParticles",
        PlanNodeKind::CommaCopula { .. } => "CommaCopula",
        PlanNodeKind::StopCopula { .. } => "StopCopula",
        PlanNodeKind::PoliteTail { .. } => "PoliteTail",
        PlanNodeKind::Layout(_) => "Layout",
        PlanNodeKind::Residual(_) => "Residual",
        PlanNodeKind::KanaTail(_) => "KanaTail",
        PlanNodeKind::StutterStart { .. } => "StutterStart",
        PlanNodeKind::StutterFiller => "StutterFiller",
    }
}

fn covering_kind_name(nodes: &[PlanNode], positions: &[usize]) -> &'static str {
    let Some(&position) = positions.iter().find(|&&position| !stuck_token_read_by_chain(nodes, position))
    else {
        return "NoPos";
    };
    nodes
        .iter()
        .find(|node| {
            matches!(&node.origin, PlanOrigin::Tokens(span) if span.start <= position && position < span.end)
        })
        .map_or("None", |node| plan_kind_name(node.kind()))
}

pub(super) fn settle_dead_ends(lines: &mut Vec<String>, nodes: &[PlanNode]) {
    lines.retain_mut(|line| {
        let Some(body) = line.strip_prefix(DEAD_END_LINE_PREFIX) else {
            return true;
        };
        let Some((positions, summary)) = body.split_once('\t') else {
            return true;
        };
        let positions: Vec<usize> = positions.split(',').filter_map(|text| text.parse().ok()).collect();
        let stopped = positions.is_empty()
            || positions.iter().any(|&position| !stuck_token_read_by_chain(nodes, position));
        if stopped {
            let kind = covering_kind_name(nodes, &positions);
            *line = format!("{DEAD_END_LINE_PREFIX}{summary}@{kind}");
        }
        stopped
    });
}

pub(super) fn unresolved_surfaces(entries: Vec<UnknownEntry>) -> Vec<String> {
    let mut order: Vec<(String, bool)> = Vec::new();
    let mut position: HashMap<String, usize> = HashMap::default();
    for entry in entries {
        let at = *position.entry(entry.surface.clone()).or_insert_with(|| {
            order.push((entry.surface.clone(), false));
            order.len() - 1
        });
        order[at].1 |= !entry.resolved;
    }
    order.into_iter().filter_map(|(surface, alive)| alive.then_some(surface)).collect()
}

pub(super) struct TransferPlanner<'a> {
    pub(super) dictionary: &'a Dictionary,
    pub(super) line_cues: &'a grammar::LineCues,
    pub(super) options: &'a Options,
    pub(super) schedule: ResidualSchedule,
    pub(super) state: PlannerState,
    pub(super) line: Line<'a>,
    pub(super) slotted_cache: OnceCell<SlottedOwned>,
    pub(super) phrase_starts: OnceCell<fixed_phrase_table::PhraseStarts>,
    pub(super) retry: RetryFlags,
    pub(super) te_split_depth: usize,
    pub(super) late_tails_reached: bool,
}

#[derive(Clone)]
struct Lookback<V>(RefCell<Vec<(usize, V)>>);

impl<V: Copy + Default> Lookback<V> {
    fn over(
        &self,
        nodes: &[PlanNode],
        step: impl Fn(&PlanNode) -> ControlFlow<V, V>,
        join: fn(V, V) -> V,
    ) -> V {
        let mut marks = self.0.borrow_mut();
        let (known, known_value) = marks.last().copied().unwrap_or_default();
        let mut found = V::default();
        let mut at = nodes.len();
        while at > known {
            at -= 1;
            match step(&nodes[at]) {
                ControlFlow::Continue(value) => found = join(found, value),
                ControlFlow::Break(value) => {
                    found = join(found, value);
                    break;
                }
            }
            if at == known {
                found = join(found, known_value);
            }
        }
        if nodes.len() == known {
            return known_value;
        }
        marks.push((nodes.len(), found));
        found
    }

    fn forget_beyond(&mut self, len: usize) {
        let marks = self.0.get_mut();
        while marks.last().is_some_and(|&(marked, _)| marked > len) {
            marks.pop();
        }
    }
}

#[derive(Clone)]
pub(super) struct PlanNodes {
    nodes: Vec<PlanNode>,
    compound_agent: Lookback<voice::CompoundAgentScan>,
    clause: Lookback<Option<predicate::ClauseLookback>>,
}

impl PlanNodes {
    fn changed_from(&mut self, at: usize) {
        self.compound_agent.forget_beyond(at);
        self.clause.forget_beyond(at);
    }

    pub(super) fn push(&mut self, node: PlanNode) {
        self.nodes.push(node);
    }

    pub(super) fn pop(&mut self) -> Option<PlanNode> {
        let popped = self.nodes.pop();
        self.changed_from(self.nodes.len());
        popped
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.changed_from(len);
        self.nodes.truncate(len);
    }

    pub(super) fn get_mut(&mut self, at: usize) -> Option<&mut PlanNode> {
        self.changed_from(at);
        self.nodes.get_mut(at)
    }

    pub(super) fn last_mut(&mut self) -> Option<&mut PlanNode> {
        self.changed_from(self.nodes.len().saturating_sub(1));
        self.nodes.last_mut()
    }

    pub(super) fn into_vec(self) -> Vec<PlanNode> {
        self.nodes
    }
}

impl From<Vec<PlanNode>> for PlanNodes {
    fn from(nodes: Vec<PlanNode>) -> Self {
        let compound_agent = Lookback(RefCell::default());
        let clause = Lookback(RefCell::default());
        Self { nodes, compound_agent, clause }
    }
}

impl Deref for PlanNodes {
    type Target = Vec<PlanNode>;

    fn deref(&self) -> &Vec<PlanNode> {
        &self.nodes
    }
}

impl DerefMut for PlanNodes {
    fn deref_mut(&mut self) -> &mut Vec<PlanNode> {
        self.changed_from(0);
        &mut self.nodes
    }
}

pub(super) trait NodeIndex: SliceIndex<[PlanNode]> {
    fn first_reached(&self) -> usize;
}

impl NodeIndex for usize {
    fn first_reached(&self) -> usize {
        *self
    }
}

impl NodeIndex for Range<usize> {
    fn first_reached(&self) -> usize {
        self.start
    }
}

impl NodeIndex for RangeFrom<usize> {
    fn first_reached(&self) -> usize {
        self.start
    }
}

impl NodeIndex for RangeTo<usize> {
    fn first_reached(&self) -> usize {
        0
    }
}

impl NodeIndex for RangeFull {
    fn first_reached(&self) -> usize {
        0
    }
}

impl<I: NodeIndex> Index<I> for PlanNodes {
    type Output = I::Output;

    fn index(&self, at: I) -> &I::Output {
        &self.nodes[at]
    }
}

impl<I: NodeIndex> IndexMut<I> for PlanNodes {
    fn index_mut(&mut self, at: I) -> &mut I::Output {
        self.changed_from(at.first_reached());
        &mut self.nodes[at]
    }
}

#[derive(Clone)]
pub(super) struct PlannerState {
    pub(super) nodes: PlanNodes,
    pub(super) chain_trace_lines: Vec<String>,
    pub(super) census: Census,
    pub(super) fallback_count: usize,
    pub(super) unknown: Vec<UnknownEntry>,
    pub(super) unknown_seen: HashSet<(String, usize)>,
    pub(super) fail_reasons: HashMap<(usize, usize), FailReason>,
    pub(super) fail_partials: HashMap<(usize, usize), fail_reason::Partial>,
    pub(super) fail_kinds: HashMap<(usize, usize), FailureType>,
    pub(super) fail_log: Vec<LoggedFailure>,
    pub(super) retry_rejections: usize,
    pub(super) fallbacks: Vec<FallbackSpan>,
    pub(super) punct_planned: Vec<punct::PunctDrop>,
    pub(super) collocation_fallthroughs: Vec<std::ops::Range<usize>>,
    pub(super) claims: ResidualClaims,
    pub(super) event_claims: EventClaims,
}

impl PlannerState {
    pub(super) fn resolve_unknown_at(&mut self, start: usize) {
        self.resolve_unknown_in(start..start + 1);
    }

    pub(super) fn resolve_unknown_in(&mut self, starts: std::ops::Range<usize>) {
        for entry in self.unknown.iter_mut().filter(|entry| starts.contains(&entry.start)) {
            entry.resolved = true;
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum Carry<T> {
    #[default]
    Keep,
    Set(T),
}

impl<T> Carry<T> {
    fn later(self, later: Carry<T>) -> Carry<T> {
        match later {
            Carry::Keep => self,
            Carry::Set(_) => later,
        }
    }

    fn onto(self, current: T) -> T {
        match self {
            Carry::Keep => current,
            Carry::Set(value) => value,
        }
    }
}

impl Carry<bool> {
    fn latched(self, later: Carry<bool>) -> Carry<bool> {
        match (self, later) {
            (Carry::Set(earlier), Carry::Set(later)) => Carry::Set(earlier || later),
            (Carry::Keep, other) | (other, Carry::Keep) => other,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct SegmentCarry {
    pub(super) de_mo: Carry<Option<DeMoRole>>,
    pub(super) koto: Carry<bool>,
    pub(super) hou: Carry<bool>,
    pub(super) gaman_pending: Carry<Option<bool>>,
    pub(super) contrast_focus: Carry<bool>,
}

impl SegmentCarry {
    pub(super) const NONE: Self = Self {
        de_mo: Carry::Keep,
        koto: Carry::Keep,
        hou: Carry::Keep,
        gaman_pending: Carry::Keep,
        contrast_focus: Carry::Keep,
    };

    pub(super) fn de_mo(role: Option<DeMoRole>) -> Self {
        Self { de_mo: Carry::Set(role), ..Self::default() }
    }

    pub(super) fn koto() -> Self {
        Self { koto: Carry::Set(true), ..Self::default() }
    }

    pub(super) fn hou() -> Self {
        Self { hou: Carry::Set(true), ..Self::default() }
    }

    pub(super) fn gaman_pending(pending: Option<bool>) -> Self {
        Self { gaman_pending: Carry::Set(pending), ..Self::default() }
    }

    pub(super) fn contrast_focus() -> Self {
        Self { contrast_focus: Carry::Set(true), ..Self::default() }
    }

    pub(super) fn then(self, later: Self) -> Self {
        Self {
            de_mo: self.de_mo.later(later.de_mo),
            koto: self.koto.latched(later.koto),
            hou: self.hou.latched(later.hou),
            gaman_pending: self.gaman_pending.later(later.gaman_pending),
            contrast_focus: self.contrast_focus.latched(later.contrast_focus),
        }
    }
}

pub(super) struct Dispatched {
    pub(super) handled: bool,
    pub(super) carry: SegmentCarry,
}

impl Dispatched {
    pub(super) const DONE: Self = Self { handled: true, carry: SegmentCarry::NONE };
    pub(super) const DECLINED: Self = Self { handled: false, carry: SegmentCarry::NONE };

    pub(super) fn done(carry: SegmentCarry) -> Self {
        Self { handled: true, carry }
    }

    pub(super) fn declined(carry: SegmentCarry) -> Self {
        Self { handled: false, carry }
    }

    fn settle(self, into: &mut SegmentCarry) -> bool {
        *into = into.then(self.carry);
        self.handled
    }
}

#[derive(Clone, Copy)]
pub(super) struct Carried<T> {
    pub(super) value: T,
    pub(super) carry: SegmentCarry,
}

impl<T> Carried<T> {
    pub(super) fn plain(value: T) -> Self {
        Self { value, carry: SegmentCarry::NONE }
    }

    pub(super) fn with(value: T, carry: SegmentCarry) -> Self {
        Self { value, carry }
    }
}


#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RetryFlags {
    pub(super) sa: bool,
    pub(super) particle: bool,
    pub(super) final_: bool,
    pub(super) tail: bool,
}

impl RetryFlags {
    fn none(self) -> bool {
        !(self.sa || self.particle || self.final_ || self.tail)
    }
}

#[derive(Clone, Copy)]
enum RetryFlag {
    Sa,
    Particle,
    Final,
    Tail,
}

fn census_kind_of(kind: BunsetsuKind) -> usize {
    match kind {
        BunsetsuKind::Nominal => CENSUS_NOMINAL,
        BunsetsuKind::Predicate => CENSUS_PREDICATE,
        BunsetsuKind::Adverbial => CENSUS_ADVERBIAL,
        BunsetsuKind::Independent => CENSUS_INDEPENDENT,
        BunsetsuKind::Symbol => CENSUS_SYMBOL,
    }
}

pub(super) fn is_written_line(tokens: &[Token]) -> bool {
    !tokens.iter().any(is_spoken_marker) && !has_clause_feeling_mark(tokens.iter())
}

pub(super) fn is_polite_line(tokens: &[Token]) -> bool {
    tokens.iter().any(is_polite_ending)
}

fn is_polite_ending(token: &Token) -> bool {
    token.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(token, SemClass::DesuMasuLemma)
}

pub(super) fn is_spoken_marker(token: &Token) -> bool {
    let final_particle = || token.is(pos::FINAL_PARTICLE) && token.surface.as_ref() != "か";
    let exclaiming_mark = || {
        token.is(pos::SUPPLEMENTARY_SYMBOL)
            && (token.is_elongation_tilde()
                || matches!(token.surface.as_ref(), "!" | "?" | "…"))
    };
    let explanatory_n = || token.is(pos::NOMINALIZING_PARTICLE) && token.surface.as_ref() == "ん";
    let spoken_contraction = || {
        semantic_class::has_sym(token.lemma.sym(), SemClass::SpokenContraction)
            || ((token.is(pos::PARTICLE) || token.is(pos::AUX_VERB))
                && semantic_class::has_sym(token.surface.sym(), SemClass::SpokenContractionForm))
    };
    token.is(pos::INTERJECTION)
        || final_particle()
        || exclaiming_mark()
        || explanatory_n()
        || is_polite_ending(token)
        || spoken_contraction()
}

fn trimmed_segment(segment: &Bunsetsu, end: usize) -> Bunsetsu {
    let mut trimmed = segment.clone();
    trimmed.span = NormalizedSpan::new(segment.span.start, end);
    trimmed.function = NormalizedSpan::new(segment.function.start, end);
    trimmed.drop_merged_pieces();
    trimmed
}

struct PlannerCheckpoint {
    state: PlannerState,
    index: usize,
    case_frame_log: usize,
    carry_events: usize,
    rule_events: usize,
    sense_uses: usize,
    fail: fail_reason::FailSnapshot,
    _attempt: AttemptGuard,
}

impl PlannerCheckpoint {
    fn no_new_fallback(&self, planner: &TransferPlanner<'_>) -> bool {
        planner.state.fallback_count == self.state.fallback_count
    }
}

impl TransferPlanner<'_> {
    fn slotted(&self) -> &SlottedOwned {
        self.slotted_cache.get_or_init(|| self.line.origins().slotted_owned(self.line.tokens()))
    }

    fn checkpoint(&self, index: usize) -> PlannerCheckpoint {
        PlannerCheckpoint {
            state: self.state.clone(),
            index,
            case_frame_log: crate::case_frame::log_len(),
            carry_events: carry_log::len(),
            rule_events: rule_log::len(),
            sense_uses: crate::sense_choice::use_log_len(),
            fail: fail_reason::snapshot(),
            _attempt: pattern_trace::begin_attempt(PLANNER_RETRY_ATTEMPT),
        }
    }

    fn undo_census_attempt(&mut self, segment: &Bunsetsu, census_kind: usize) {
        if self.options.census && segment.merged_from.is_none() {
            self.state.census.attempted[census_kind] -= 1;
        }
    }

    fn tail_read_cleanly(&self, from: usize) -> bool {
        self.state.nodes[from.min(self.state.nodes.len())..]
            .iter()
            .all(|node| {
                !(matches!(node.kind(), PlanNodeKind::Word { .. })
                    && matches!(node.tag(), NodeTag::Unknown | NodeTag::Word))
            })
    }

    fn dispatch_flagged(
        &mut self,
        flag: RetryFlag,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> SegmentCarry {
        self.dispatch_flagged_related(flag, tokens, segment, ctx, None, index)
    }

    fn dispatch_flagged_related(
        &mut self,
        flag: RetryFlag,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        relation: Option<ir::Rel>,
        index: &mut usize,
    ) -> SegmentCarry {
        self.set_retry_flag(flag, true);
        let mut ctx = ctx.clone();
        ctx.retried_prefix = ctx.retried_prefix || matches!(flag, RetryFlag::Tail);
        if matches!(flag, RetryFlag::Tail) && ends_with_connective(tokens, segment.span.end) {
            ctx.next = NextContext::default();
            ctx.next.site.as_comma();
        } else if matches!(flag, RetryFlag::Tail) && cut_tail_starts_with_nominalizer(tokens, segment) {
            ctx.next.site.as_nominalized_head();
        }
        ctx.next.site.relation = relation;
        let carry = self.dispatch_bunsetsu(tokens, segment, &ctx, index);
        self.set_retry_flag(flag, false);
        carry
    }

    fn set_retry_flag(&mut self, flag: RetryFlag, value: bool) {
        match flag {
            RetryFlag::Sa => self.retry.sa = value,
            RetryFlag::Particle => self.retry.particle = value,
            RetryFlag::Final => self.retry.final_ = value,
            RetryFlag::Tail => self.retry.tail = value,
        }
    }

    fn restore_state(&mut self, checkpoint: PlannerCheckpoint, index: &mut usize) {
        self.state = checkpoint.state;
        *index = checkpoint.index;
        crate::case_frame::truncate_log(checkpoint.case_frame_log);
        carry_log::truncate(checkpoint.carry_events);
        rule_log::truncate(checkpoint.rule_events);
        crate::sense_choice::truncate_use_log(checkpoint.sense_uses);
        fail_reason::restore(checkpoint.fail);
    }

    fn record_chain_ops(&mut self, tokens: &[Token], segment: &Bunsetsu, ops: Option<Vec<String>>) {
        let Some(ops) = ops else {
            return;
        };
        let (compete, plain): (Vec<String>, Vec<String>) = ops
            .into_iter()
            .partition(|op| op.starts_with(COMPETE_LINE_PREFIX) || op.starts_with(ALT_LINE_PREFIX));
        if self.options.dead_end
            && let Some(summary) = dead_end_summary(&plain)
        {
            let positions = stuck_token_positions(tokens, segment, &summary);
            self.state.chain_trace_lines.push(dead_end_line(&positions, &summary));
        }
        if self.options.trace && !plain.is_empty() {
            let content = plan_span_surface(tokens, &segment.content);
            self.state.chain_trace_lines
                .push(format!("{content}: {}", plain.join(", ")));
        }
        self.state.chain_trace_lines.extend(compete);
    }

    fn previous_node_fits_suru_passive(&self, segment: &Bunsetsu, quoted: bool) -> bool {
        let Some(node) = self.state.nodes.last() else {
            return false;
        };
        let PlanOrigin::Tokens(span) = &node.origin else {
            return false;
        };
        let kind = node.kind();
        (if quoted {
            matches!(kind, PlanNodeKind::QuotedJosa { .. })
        } else {
            matches!(kind, PlanNodeKind::Nominal(_))
        })
            && self.line.adjoins(span, &segment.span)
    }

    fn previous_node_is_adverb_alone(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        previous_last: Option<&Token>,
    ) -> bool {
        let Some(adverb) = previous_last
            .and_then(|last| grammar::predicate_chain::select_stem::adverbial_before(tokens, segment, last))
        else {
            return false;
        };
        matches!(
            self.state.nodes.last(),
            Some(PlanNode { origin: PlanOrigin::Tokens(span), .. })
                if span.start == adverb.index && self.line.adjoins(span, &segment.span)
        )
    }

    fn previous_node_is_nominalized(&self, segment: &Bunsetsu) -> bool {
        let Some(node) = self.state.nodes.last() else {
            return false;
        };
        let (PlanOrigin::Tokens(span), PlanNodeKind::Predicate(chain)) = (&node.origin, node.kind())
        else {
            return false;
        };
        chain.inflection.ending.same_shape(ir::FrameEnding::NOMINALIZED)
            && self.line.adjoins(span, &segment.span)
    }

    fn retry_merged(
        &mut self,
        tokens: &[Token],
        originals: &[Bunsetsu],
        ctx: &NeighborContext<'_>,
        head_suru_passive: Option<grammar::predicate_chain::SuruPassive>,
        index: &mut usize,
    ) -> SegmentCarry {
        let _attempt = pattern_trace::begin_attempt(MERGED_PIECES_ATTEMPT);
        trace_merged_pieces(originals);
        let mut carry = SegmentCarry::NONE;
        let originals_heads = dependency::adnominal_heads(tokens, self.line.origins(), originals);
        let originals_flags = line_flags(tokens, originals, &originals_heads);
        let role_site = RoleSite {
            flags: &originals_flags,
            tokens,
            origins: self.line.origins(),
            segments: originals,
        };
        let mut gaman = ctx.gaman;
        let mut tame_after: Option<(usize, jk_trans_rules_ir::generate_schema::TameReading)> = None;
        let mut previous_carry: Option<(usize, SegmentCarry)> = None;
        for (original_index, original) in originals.iter().enumerate() {
            if let Some(event) = original.event() {
                let unclaimed = !self.state.event_claims.is_claimed(event);
                if unclaimed && *index == original.span.start {
                    self.emit_boundary_event(*index, event);
                    previous_carry = Some((original_index, SegmentCarry::NONE));
                    tame_after = None;
                }
                continue;
            }
            if *index >= original.span.end {
                continue;
            }
            if *index > original.span.start {
                self.consume_through(tokens, &original.span, index);
                continue;
            }
            let mut sub = neighbor_context(
                tokens,
                originals,
                &originals_heads,
                &originals_flags,
                self.line_cues,
                original_index,
                self.line.origins(),
                self.dictionary,
            );
            sub.compete = self.options.compete;
            sub.chain_alt = self.options.chain_alt;
            let position = ChunkPosition::of(original_index, originals.len());
            inherit_chunk_cues(&mut sub, ctx, position, head_suru_passive);
            sub.gaman = gaman;
            let pair_carry = run::PairCarry::before(original_index, tame_after, previous_carry);
            run::fill_head_pairs(&mut sub, role_site, original_index, pair_carry);
            let nodes_before = self.state.nodes.len();
            let fallbacks_before = self.state.fallback_count;
            let chunk_carry = self.dispatch_bunsetsu(tokens, original, &sub, index);
            trace_merged_piece(original, self.state.fallback_count > fallbacks_before);
            debug_assert!(*index >= original.span.end, "a phrase dispatch ends after the end of the phrase");
            carry = carry.then(chunk_carry);
            previous_carry = Some((original_index, chunk_carry));
            tame_after = self
                .tame_reading_added_since(nodes_before)
                .map(|reading| (original_index, reading));
            gaman = gaman.spent_by(original.kind);
        }
        carry
    }

    pub(super) fn pop_nodes_from(&mut self, start: usize) {
        self.state.nodes.pop();
        while self.state.nodes.last().is_some_and(|node| {
            matches!(&node.origin, PlanOrigin::Tokens(span) if span.start >= start)
        }) {
            self.state.nodes.pop();
        }
    }

    fn question_quote_precedes(&self, tokens: &[Token], segment: &Bunsetsu) -> bool {
        let Some(node) = self.state.nodes.last() else {
            return false;
        };
        let PlanOrigin::Tokens(span) = &node.origin else {
            return false;
        };
        if node.tag() != NodeTag::ClosingBracketJosa
            || !self.line.adjoins(span, &segment.span)
            || span.end - span.start != 1
            || span.start < 2
        {
            return false;
        }
        let quote_end = &tokens[span.start - 1];
        let mark = &tokens[span.start - 2];
        tokens[span.start].surface.as_ref() == "と"
            && is_closing_quote_surface(quote_end.surface.as_ref())
            && mark.is_question_mark()
    }

    fn claim_residual(&mut self, id: ResidualId) -> std::ops::Range<usize> {
        self.state.claims.claim(id);
        self.line.document().residuals[id.0].clone()
    }

    fn release_residual(&mut self, range: &std::ops::Range<usize>) {
        let released = self.line.document().residuals.iter().position(|residual| residual == range);
        if let Some(id) = released {
            self.state.claims.release(ResidualId(id));
        }
    }

    fn claim_cut_residual(&mut self, cut: usize) -> Option<std::ops::Range<usize>> {
        let id = self.schedule.scheduled_residuals(cut).find(|&id| !self.state.claims.is_claimed(id))?;
        Some(self.claim_residual(id))
    }

    fn claim_interior(&mut self, span: &NormalizedSpan) -> Vec<std::ops::Range<usize>> {
        let ids: Vec<ResidualId> = (span.start + 1..span.end)
            .flat_map(|cut| self.schedule.scheduled_residuals(cut))
            .filter(|&id| !self.state.claims.is_claimed(id))
            .collect();
        ids.into_iter().map(|id| self.claim_residual(id)).collect()
    }

    fn push_boundary_event(&mut self, cut: usize, id: EventId) {
        let Some(event) = self.line.origins().event(id) else { return };
        let removed = RemovedNode::presenting(&event.presentation);
        let origin = PlanOrigin::Tokens(NormalizedSpan::new(cut, cut));
        self.push_node_full(origin, removed.kind, removed.rule_id, removed.tag, NodeEffect::Plain);
        self.state.event_claims.claim(id);
        if let Some(node) = self.state.nodes.last_mut() {
            node.event = Some(id);
        }
    }

    pub(super) fn emit_boundary_event(&mut self, cut: usize, id: EventId) {
        if self.state.event_claims.is_claimed(id) {
            return;
        }
        let entries: Vec<CutEntry> = self.schedule.entries_at(cut).to_vec();
        for entry in entries {
            match entry {
                CutEntry::Residual(residual) if !self.state.claims.is_claimed(residual) => {
                    let range = self.claim_residual(residual);
                    let text = self.line.document().source_slice(range.clone()).unwrap_or("").to_owned();
                    self.push_node(PlanOrigin::Residual(range), PlanNodeKind::Layout(text), "layout.gap");
                }
                CutEntry::Event(event) if event == id => {
                    self.push_boundary_event(cut, id);
                    return;
                }
                _ => {}
            }
        }
    }

    fn absorb_interior_events(&mut self, span: &NormalizedSpan) {
        for cut in span.start + 1..span.end {
            for &id in self.line.origins().events_at(cut) {
                if !self.state.event_claims.is_claimed(id) {
                    self.state.event_claims.claim(id);
                }
            }
        }
    }

    fn release_interior_events(&mut self, span: &NormalizedSpan) {
        for cut in span.start + 1..span.end {
            self.release_events_at(cut);
        }
    }

    pub(super) fn consume_through(
        &mut self,
        tokens: &[Token],
        span: &NormalizedSpan,
        index: &mut usize,
    ) {
        while *index < span.end && *index < tokens.len() {
            if *index > span.start {
                self.release_events_at(*index);
                self.emit_events_at(*index);
            }
            *index += self.consume(tokens, *index);
        }
    }

    fn release_events_at(&mut self, cut: usize) {
        for &id in self.line.origins().events_at(cut) {
            self.state.event_claims.release(id);
        }
    }

    fn emit_events_at(&mut self, cut: usize) {
        for &id in self.line.origins().events_at(cut) {
            self.emit_boundary_event(cut, id);
        }
    }

    pub(super) fn emit_trailing_residuals(&mut self) {
        let last = self.schedule.last_cut();
        let entries: Vec<CutEntry> = self.schedule.entries_at(last).to_vec();
        for entry in entries {
            match entry {
                CutEntry::Residual(id) if !self.state.claims.is_claimed(id) => {
                    let residual = self.claim_residual(id);
                    if let Some(source) = self.line.document().source_slice(residual.clone()) {
                        self.push_node(
                            PlanOrigin::Residual(residual),
                            PlanNodeKind::Residual(source.to_owned()),
                            "residual",
                        );
                    }
                }
                CutEntry::Event(id) if !self.state.event_claims.is_claimed(id) => {
                    self.push_boundary_event(last, id);
                }
                _ => {}
            }
        }
    }

    pub(super) fn finish_cuts(&self) {
        assert!(
            self.state.claims.all_claimed(),
            "residual schedule left a residual unclaimed: {}",
            self.line.document().original_source()
        );
        assert!(
            self.state.event_claims.all_claimed(),
            "boundary events were left unclaimed: {}",
            self.line.document().original_source()
        );
    }

    fn handle_gap_before(&mut self, index: usize) {
        if let Some(residual) = self.claim_cut_residual(index) {
            let text = self.line.document().source_slice(residual.clone()).unwrap_or("").to_owned();
            self.push_node(PlanOrigin::Residual(residual), PlanNodeKind::Layout(text), "layout.gap");
        }
    }

    fn push_interior_gaps(&mut self, span: &NormalizedSpan) {
        if span.end < span.start + 2 {
            return;
        }
        for residual in self.claim_interior(span) {
            self.push_node_with(
                PlanOrigin::Residual(residual),
                PlanNodeKind::Layout(String::new()),
                RULE_GAP_INNER,
                NodeEffect::CoverageOnly,
            );
        }
    }

    fn emit_span(
        &mut self,
        index: &mut usize,
        span: NormalizedSpan,
        kind: PlanNodeKind,
        (rule_id, tag): (&'static str, NodeTag),
    ) {
        self.handle_gap_before(*index);
        let end = span.end;
        self.push_node_tagged(PlanOrigin::Tokens(span.clone()), kind, rule_id, tag);
        self.push_interior_gaps(&span);
        *index = end;
    }

    fn emit_segment(
        &mut self,
        segment: &Bunsetsu,
        index: &mut usize,
        kind: PlanNodeKind,
        rule_id: &'static str,
    ) {
        self.emit_segment_full(segment, index, kind, rule_id, NodeTag::Other, NodeEffect::Plain);
    }

    fn emit_nominal(&mut self, segment: &Bunsetsu, index: &mut usize, chain: grammar::nominal_chain::NominalChainMatch) {
        self.emit_segment_tagged(segment, index, PlanNodeKind::Nominal(chain), "chain.nominal", NodeTag::ChainNominal);
    }

    fn emit_adverbial(&mut self, segment: &Bunsetsu, index: &mut usize, chain: grammar::nominal_chain::NominalChainMatch) {
        self.emit_segment_tagged(segment, index, PlanNodeKind::Nominal(chain), "chain.adverbial", NodeTag::ChainAdverbial);
    }

    fn emit_segment_tagged(
        &mut self,
        segment: &Bunsetsu,
        index: &mut usize,
        kind: PlanNodeKind,
        rule_id: &'static str,
        tag: NodeTag,
    ) {
        self.emit_segment_full(segment, index, kind, rule_id, tag, NodeEffect::Plain);
    }

    fn emit_segment_full(
        &mut self,
        segment: &Bunsetsu,
        index: &mut usize,
        kind: PlanNodeKind,
        rule_id: &'static str,
        tag: NodeTag,
        effect: NodeEffect,
    ) {
        self.handle_gap_before(*index);
        self.push_node_full(PlanOrigin::Tokens(segment.span.clone()), kind, rule_id, tag, effect);
        if let Some(node) = self.state.nodes.last_mut() {
            node.absorbs = segment.absorbs.or(node.absorbs);
        }
        self.push_interior_gaps(&segment.span);
        *index = segment.span.end;
    }

    fn push_token(&mut self, index: usize, kind: PlanNodeKind, rule_id: &'static str) {
        self.push_token_tagged(index, kind, rule_id, NodeTag::Other);
    }

    fn push_token_tagged(&mut self, index: usize, kind: PlanNodeKind, rule_id: &'static str, tag: NodeTag) {
        let origin = PlanOrigin::Tokens(NormalizedSpan::new(index, index + 1));
        self.push_node_tagged(origin, kind, rule_id, tag);
    }

    pub(super) fn push_node(&mut self, origin: PlanOrigin, kind: PlanNodeKind, rule_id: &'static str) {
        self.push_node_full(origin, kind, rule_id, NodeTag::Other, NodeEffect::Plain);
    }

    pub(super) fn push_node_tagged(&mut self, origin: PlanOrigin, kind: PlanNodeKind, rule_id: &'static str, tag: NodeTag) {
        self.push_node_full(origin, kind, rule_id, tag, NodeEffect::Plain);
    }

    pub(super) fn push_node_with(
        &mut self,
        origin: PlanOrigin,
        kind: PlanNodeKind,
        rule_id: &'static str,
        effect: NodeEffect,
    ) {
        self.push_node_full(origin, kind, rule_id, NodeTag::Other, effect);
    }

    pub(super) fn push_node_full(
        &mut self,
        origin: PlanOrigin,
        kind: PlanNodeKind,
        rule_id: &'static str,
        tag: NodeTag,
        effect: NodeEffect,
    ) {
        if let PlanOrigin::Tokens(span) = &origin {
            self.absorb_interior_events(span);
        }
        self.state.nodes.push(PlanNode::new(origin, kind, rule_id, tag, effect));
    }

    fn note_unknown(&mut self, surface: &str, start: usize) {
        if self.state.unknown_seen.insert((surface.to_owned(), start)) {
            self.state.unknown.push(UnknownEntry { surface: surface.to_owned(), start, resolved: false });
        }
    }

    fn forget_unknown(&mut self, surface: &str, start: usize) {
        if self.state.unknown_seen.remove(&(surface.to_owned(), start)) {
            self.state.unknown.retain(|entry| !(entry.surface == surface && entry.start == start));
        }
    }

    fn note_unknown_words(&mut self, chain: &NominalChainMatch, start: usize) {
        for word in &chain.words {
            if word.unknown {
                self.note_unknown(&word.korean, start);
            }
        }
    }

    fn record_attempt(&mut self, kind: usize, segment: &Bunsetsu, after_merge: bool) {
        if !self.options.census || segment.merged_from.is_some() != after_merge {
            return;
        }
        self.state.census.attempted[kind] += 1;
    }

    pub(super) fn clear_fail_reason(&self) {
        fail_reason::clear();
    }

    fn record_fallback(&mut self, tokens: &[Token], segment: &Bunsetsu) {
        let suspect = fail_reason::analysis_suspect(tokens, &segment.span);
        let failure = if suspect {
            Some(FailureType::SuspectAnalysis)
        } else {
            self.state.fail_kinds.get(&(segment.span.start, segment.span.end)).copied()
        };
        let (start, end) = (segment.span.start, segment.span.end);
        self.state.fallbacks.push(FallbackSpan { start, end, failure });
    }

    pub(super) fn note_fail_reason(&mut self, segment: &Bunsetsu) {
        if let Some(kind) = fail_reason::take_kind() {
            self.state.fail_kinds.entry((segment.span.start, segment.span.end)).or_insert(kind);
        }
        if !(self.options.census || self.options.trace) {
            return;
        }
        let partial = fail_reason::take_partial();
        if let Some(reason) = fail_reason::take() {
            let key = (segment.span.start, segment.span.end);
            if self.options.trace {
                self.state.fail_log.push(LoggedFailure { span: key, reason: reason.clone() });
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = self.state.fail_reasons.entry(key) {
                slot.insert(reason);
                if let Some(partial) = partial {
                    self.state.fail_partials.insert(key, partial);
                }
            }
        }
    }

    fn recorded_reason(&self, segment: &Bunsetsu) -> FailReason {
        self.state
            .fail_reasons
            .get(&(segment.span.start, segment.span.end))
            .cloned()
            .unwrap_or(FailReason::Other)
    }

    fn record_failure(&mut self, tokens: &[Token], segment: &Bunsetsu, reason: FailReason) {
        let suspect = fail_reason::analysis_suspect(tokens, &segment.span);
        if self.options.trace {
            let mut line = format!(
                "#fail {}..{} {}",
                segment.span.start,
                segment.span.end,
                <&str>::from(&reason)
            );
            let detail = reason.detail();
            if !detail.is_empty() {
                line.push(' ');
                line.push_str(&detail);
            }
            if suspect {
                line.push_str(" suspect");
            }
            self.state.chain_trace_lines.push(line);
            if let Some(partial) = self.state.fail_partials.get(&(segment.span.start, segment.span.end)) {
                self.state.chain_trace_lines.push(partial.trace_line(segment.span.start, segment.span.end));
            }
        }
        if !self.options.census {
            return;
        }
        let content = plan_span_surface(tokens, &segment.content);
        let function = tokens[segment.function.start..segment.function.end]
            .iter()
            .map(|view| view.surface.to_string())
            .collect();
        let content_last = if segment.content.is_empty() {
            String::new()
        } else {
            let token = &tokens[segment.content.end - 1];
            let major = token.pos.split('-').next().unwrap_or("");
            format!("{major}/{}", token.form)
        };
        self.state.census.failures.push(BunsetsuFailure {
            kind: bunsetsu_kind_label(segment.kind),
            content,
            function,
            content_last,
            reason,
            suspect,
        });
    }
}

#[derive(Clone, Copy)]
struct ChunkPosition {
    first: bool,
    last: bool,
}

impl ChunkPosition {
    fn of(index: usize, count: usize) -> Self {
        Self { first: index == 0, last: index + 1 == count }
    }
}

fn inherit_first_chunk_cues<'a>(
    chunk: &mut NeighborContext<'a>,
    outer: &NeighborContext<'a>,
    head_suru_passive: Option<grammar::predicate_chain::SuruPassive>,
) {
    chunk.suru_passive = head_suru_passive;
    chunk.scope = grammar::ScopeCues { lazy: chunk.scope.lazy, ..outer.scope };
    chunk.previous_content_last_token = outer.previous_content_last_token;
    chunk.prev.force_previous_degree_demo(outer.prev.previous_degree_demo());
    chunk.prev.previous_nominal_ga_content_last_token =
        outer.prev.previous_nominal_ga_content_last_token;
    chunk.prev.previous_explicit_ga_content_last_token =
        outer.prev.previous_explicit_ga_content_last_token;
    chunk.prev.previous_explicit_ni_content_last_token =
        outer.prev.previous_explicit_ni_content_last_token;
    chunk.prev.inherit_first_chunk_facts(&outer.prev);
    chunk.prev.previous_wonder = outer.prev.previous_wonder;
    chunk.prev.previous_de_mo = outer.prev.previous_de_mo;
    chunk.prev.previous_de_mo_clause = outer.prev.previous_de_mo_clause;
    chunk.prev.previous_verb_ha_mo = outer.prev.previous_verb_ha_mo;
    chunk.prev.previous_ha_mo_stative = outer.prev.previous_ha_mo_stative;
}

fn inherit_last_chunk_cues<'a>(chunk: &mut NeighborContext<'a>, outer: &NeighborContext<'a>) {
    chunk.next = outer.next.clone();
    chunk.shushi_adnominal = outer.shushi_adnominal;
    chunk.adnominal_head_content_first_token = outer.adnominal_head_content_first_token;
    chunk.adnominal_head_hou_sense = outer.adnominal_head_hou_sense;
}

fn inherit_chunk_cues<'a>(
    chunk: &mut NeighborContext<'a>,
    outer: &NeighborContext<'a>,
    position: ChunkPosition,
    head_suru_passive: Option<grammar::predicate_chain::SuruPassive>,
) {
    chunk.prev.suppress_same_verb_with_ba();
    chunk.prev.previous_contrast_focus = outer.prev.previous_contrast_focus;
    if position.last {
        inherit_last_chunk_cues(chunk, outer);
    }
    if position.first {
        inherit_first_chunk_cues(chunk, outer, head_suru_passive);
    }
}

fn cut_tail_starts_with_nominalizer(tokens: &[Token], segment: &Bunsetsu) -> bool {
    tokens.get(segment.span.end).is_some_and(Token::is_nominalizing_no)
}

fn ends_in_conditional_form(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment
        .span
        .end
        .checked_sub(1)
        .and_then(|i| tokens.get(i))
        .is_some_and(|last| last.form.is(JaForm::Conditional))
}

fn final_retry_applies(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    next_kind: Option<BunsetsuKind>,
) -> bool {
    if ends_in_conditional_form(tokens, segment) {
        return false;
    }
    if let Some(last) = segment.span.end.checked_sub(1).and_then(|i| tokens.get(i))
        && last.is(pos::PARTICLE)
        && !last.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(last.surface.sym(), SemClass::PlanTteTsuTeSurface)
    {
        return false;
    }
    match next_kind {
        Some(BunsetsuKind::Independent | BunsetsuKind::Adverbial) => {
            tokens[segment.span.end..]
                .iter()
                .find(|t| !t.surface.trim().is_empty())
                .is_some_and(|first| !first.is(pos::PARTICLE) && !first.is(pos::AUX_VERB))
        }
        Some(BunsetsuKind::Symbol) => origins
            .token_after(tokens, segment.span.end)
            .is_some_and(|next| !next.surface.trim().is_empty()),
        _ => false,
    }
}
