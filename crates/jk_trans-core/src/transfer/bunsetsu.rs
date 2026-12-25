use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::ja_form::{CForm, JaForm};
use super::boundary::{BoundaryPurpose, EventId, slotted_bars};
use super::carry_log::{self, CarrySite};
use super::line::{Line, SubLine};
use super::normalize::NormalizedSpan;
use super::pattern_trace::{self, Outcome, Phase};
use super::token_origins::{Origins, TokenOrigin};
use crate::dictionary::Dictionary;
use crate::effects::{self, NoStore};
use crate::transfer::construction::{
    AdjFollowKind, AdjSource, ConstructionMatch, ConstructionOp, Demonstrative, DerivedKind,
    FixedCopula, FrameCandidate, FrameMatch, FixedKind, KamoShireru, KotoKind, PermissionLead, PermissionVerb, ResemblanceKind,
    TokoroDaShape, inherit_construction, kamo_merge_shape,
};
use crate::token::Token;
use crate::transfer::stage_counts::{self, LineCount};
use crate::transfer::grammar::{
    IkaForm, is_ikeru_or_naru, is_retagged_ikenai, obligation2_trigger_len, obligation_trigger_len,
    prohibition_trigger_len,
};
use crate::transfer::grammar::nominal_chain::{
    PpanashiForm, is_counter_pos, is_merged_sahen_suffix, ppanashi_text,
};
use crate::transfer::grammar::predicate_chain::{
    adjective_naru_stem, suffix_adjective_stem, suffix_noun_korean,
};
use crate::transfer::{final_run_closes_before, is_mark_punctuation, is_punctuation};
use crate::transfer::lexicon::{
    is_arabic_digit_token, is_kanji_numeral_token, joined_compound_verb_entry, takes_purpose_ni,
    is_latin_letter_token, is_moushiwake_noun, is_number_separator_symbol, is_suru_capable_noun,
    is_renyou_host_of_noun,
    lookup_compound_entry_with_surface, peek_content_word, lookup_gap_compound_entry,
    RenyouSuffix, renyou_noun_entry, renyou_noun_in_context, renyou_suffix, shidai_is_as_soon_as,
};

pub mod accepted_prefix;
pub mod compound_particle;
pub mod construction;
pub mod construction_table;
pub mod merge_rules;
pub mod nominal_merge;
pub mod planning_merge;
pub mod segment_core;
pub mod split;
pub mod word_merge;

pub use self::{
    accepted_prefix::*, compound_particle::*, construction::*, nominal_merge::*, word_merge::*,
};
use self::{construction_table::*, merge_rules::*, segment_core::segment_core, split::*};

const HONORIFIC_NI_NARU_TOKENS: usize = 4;
const HONORIFIC_NO_HEAD_TOKENS: usize = 4;

fn numeral_comma_before_counter(tokens: &[Token], content_start: usize, content_end: usize) -> bool {
    let after_comma = tokens.get(content_end + 1..).unwrap_or_default();
    let second_numerals = after_comma.iter().take_while(|token| is_kanji_numeral_token(token)).count();
    tokens[content_start..content_end].iter().all(is_kanji_numeral_token)
        && tokens.get(content_end).is_some_and(|token| token.is_surface(pos::COMMA, "、"))
        && second_numerals > 0
        && after_comma.get(second_numerals).is_some_and(is_counter_pos)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BunsetsuKind {
    Nominal,
    Predicate,
    Adverbial,
    Independent,
    Symbol,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case", prefix = "seg.")]
pub enum SegRule {
    AdjElongation,
    AdjAri,
    AdjMieru,
    AdjNaru,
    AdjNegative,
    AdjNoun,
    AdverbQuote,
    Adverbial,
    AppearanceNominal,
    ChigaiNai,
    CompoundNoun,
    CompoundParticle,
    CompoundVerb,
    Construction,
    ConstructionTable,
    CopulaAux,
    CopulaEru,
    DakeSplitNominal,
    DakeSplitPredicate,
    DearuBeki,
    DemonstrativeIu,
    DemonstrativeNo,
    DemonstrativeYou,
    DerivedNominal,
    DictCompound,
    DictPhrase,
    FixedPredicate,
    FrameNominal,
    GachiSuffix,
    HearsaySouNominal,
    HonorificNiNaru,
    HonorificVerb,
    Independent,
    KuraiKiriSplitNominal,
    LatinRun,
    Moushiwake,
    Nominal,
    NumberRun,
    ObligationNominal,
    OrphanFunction,
    PermissionDeNominal,
    PpanashiNiSuru,
    Predicate,
    RenyouNoun,
    ResemblanceMitai,
    ResemblanceNo,
    ShapedNaru,
    ShapedYouNi,
    SoreNiShitemo,
    SuffixNaku,
    SuffixNaru,
    SuffixNoun,
    SugiNominal,
    SuruDekiru,
    SuruVerb,
    Symbol,
    Boundary(EventId),
    TekiNominal,
    TokoroDa,
    ToiuNominal,
    ToiuNoSplit,
    YoiEasy,
    KiGaSuru,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bunsetsu {
    pub span: NormalizedSpan,
    pub content: NormalizedSpan,
    pub function: NormalizedSpan,
    pub kind: BunsetsuKind,
    pub content_kind: BunsetsuKind,
    pub rule_id: SegRule,
    pub merged_from: Option<Vec<Bunsetsu>>,
    pub construction: Option<ConstructionMatch>,
    pub frame_match: Option<Box<FrameMatch>>,
    pub absorbs: Option<jk_trans_rules_ir::table_ir::fixed::Absorption>,
    pub accepted: Option<AcceptedPrefix>,
}

impl Bunsetsu {
    pub fn drop_accepted(&self, site: CarrySite) {
        if self.accepted.is_some() {
            carry_log::dropped(site);
        }
    }

    pub fn recontent(&mut self, content: NormalizedSpan, site: CarrySite) {
        self.accepted = self.accepted_in(&content, site);
        self.content = content;
    }

    pub fn accepted_in(&self, content: &NormalizedSpan, site: CarrySite) -> Option<AcceptedPrefix> {
        let accepted = self.accepted?;
        if accepted.survives(self.content.start, content) {
            return Some(accepted);
        }
        carry_log::dropped(site);
        None
    }

    pub fn heads_noun(&self) -> bool {
        self.kind == BunsetsuKind::Nominal || self.content_kind == BunsetsuKind::Nominal
    }

    pub fn leaf(
        start: usize,
        content_end: usize,
        end: usize,
        kind: BunsetsuKind,
        rule_id: SegRule,
    ) -> Self {
        Self {
            span: NormalizedSpan::new(start, end),
            content: NormalizedSpan::new(start, content_end),
            function: NormalizedSpan::new(content_end, end),
            kind,
            content_kind: kind,
            rule_id,
            merged_from: None,
            construction: None,
            frame_match: None,
            absorbs: None,
            accepted: None,
        }
    }

    pub fn whole_content(start: usize, end: usize, kind: BunsetsuKind, rule_id: SegRule) -> Self {
        Self::leaf(start, end, end, kind, rule_id)
    }

    pub fn one_token_content(
        start: usize,
        end: usize,
        kind: BunsetsuKind,
        rule_id: SegRule,
    ) -> Self {
        Self::leaf(start, start + 1, end, kind, rule_id)
    }

    pub fn orphan_tail(cut: usize, end: usize) -> Self {
        Self::leaf(cut, cut, end, BunsetsuKind::Independent, SegRule::OrphanFunction)
    }

    pub fn boundary(cut: usize, event: EventId) -> Self {
        Self::leaf(cut, cut, cut, BunsetsuKind::Symbol, SegRule::Boundary(event))
    }

    pub fn head_half(&self, cut: usize) -> Self {
        Self {
            span: NormalizedSpan::new(self.span.start, cut),
            content: self.content.clone(),
            function: NormalizedSpan::new(self.content.end, cut),
            kind: self.kind,
            content_kind: self.content_kind,
            rule_id: self.rule_id,
            merged_from: None,
            construction: None,
            frame_match: None,
            absorbs: None,
            accepted: self.accepted,
        }
    }

    pub fn own_construction_before(&self, bound: usize) -> Option<ConstructionMatch> {
        self.construction.clone().filter(|record| {
            record.op.is_bunsetsu_own() && !record.is_follow() && record.tail.end < bound
        })
    }

    pub fn remapped(&self, position_of: &[usize], total: usize) -> Self {
        self.drop_accepted(CarrySite::Remapped);
        let position = |cut: usize| position_of.get(cut).copied().unwrap_or(total);
        let map = |span: &NormalizedSpan| match span.is_empty() {
            true => NormalizedSpan::new(position(span.start), position(span.start)),
            false => NormalizedSpan::new(position(span.start), position(span.end - 1) + 1),
        };
        Self {
            span: map(&self.span),
            content: map(&self.content),
            function: map(&self.function),
            kind: self.kind,
            content_kind: self.content_kind,
            rule_id: self.rule_id,
            merged_from: None,
            construction: None,
            frame_match: None,
            absorbs: None,
            accepted: None,
        }
    }

    pub fn event(&self) -> Option<EventId> {
        match self.rule_id {
            SegRule::Boundary(event) => Some(event),
            _ => None,
        }
    }

    pub fn drop_merged_pieces(&mut self) {
        self.merged_from = None;
        if self.construction.as_ref().is_some_and(ConstructionMatch::is_follow) {
            self.construction = self
                .construction
                .take()
                .and_then(|record| record.inner.map(|inner| *inner));
        }
    }

    pub fn own_op(&self) -> Option<ConstructionOp> {
        self.construction.as_ref().map(|record| record.op)
    }

    pub fn function_after<'a>(
        &self,
        tokens: &'a [Token],
        tail: &NormalizedSpan,
    ) -> Option<&'a [Token]> {
        (self.function.start <= tail.start && tail.end <= self.function.end)
            .then(|| &tokens[tail.end..self.function.end])
    }

    pub fn content<'a>(&self, tokens: &'a [Token]) -> &'a [Token] {
        &tokens[self.content.start..self.content.end]
    }

    pub fn honorific_prefix_len(&self, tokens: &[Token]) -> usize {
        usize::from(matches!(self.content(tokens), [prefix, _, ..] if prefix.is_go_prefix()))
    }

    pub fn content_after_honorific_prefix<'a>(&self, tokens: &'a [Token]) -> &'a [Token] {
        &self.content(tokens)[self.honorific_prefix_len(tokens)..]
    }

    pub fn function<'a>(&self, tokens: &'a [Token]) -> &'a [Token] {
        &tokens[self.function.start..self.function.end]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VacantSlots {
    Join,
    Cut,
}

pub fn segment_merged(
    tokens: &[Token],
    origins: Origins,
    dictionary: &Dictionary,
) -> Vec<Bunsetsu> {
    segment_merged_with(tokens, origins, dictionary, VacantSlots::Join)
}

fn segment_merged_with(
    tokens: &[Token],
    origins: Origins,
    dictionary: &Dictionary,
    slots: VacantSlots,
) -> Vec<Bunsetsu> {
    let mut segments = segment(tokens, origins, dictionary, slots);
    planning_merge::merge_orphan_da_to(tokens, origins, &mut segments);
    planning_merge::merge_gapped_janai(tokens, origins, &mut segments);
    segments
}

fn heads_content_bunsetsu(token: &Token) -> bool {
    classify_kind(Some(token)).1 != SegRule::OrphanFunction
}

fn content_host_before(tokens: &[Token], run_start: usize, cut: usize) -> bool {
    tokens[run_start..cut]
        .iter()
        .rev()
        .find(|token| !is_function_word(token))
        .is_some_and(heads_content_bunsetsu)
}

fn helper_follows_te(tokens: &[Token], cut: usize) -> bool {
    let after_te = cut > 0 && tokens[cut - 1].is_te_de();
    after_te
        && tokens.get(cut).is_some_and(|helper| {
            helper.is(pos::VERB_NON_INDEPENDENT) || helper.is(pos::ADJECTIVE_NON_INDEPENDENT)
        })
}

fn function_tail_follows_vacant_slots(
    tokens: &[Token],
    origins: Origins,
    run_start: usize,
    cut: usize,
) -> bool {
    (tokens.get(cut).is_some_and(is_function_word) || helper_follows_te(tokens, cut))
        && !origins.gap_before(cut)
        && origins.only_plain_vacant_slots_at(cut)
        && content_host_before(tokens, run_start, cut)
}

fn with_slot_boundaries(pieces: Vec<Bunsetsu>, slots: &[(usize, EventId)]) -> Vec<Bunsetsu> {
    let mut result = Vec::with_capacity(pieces.len() + slots.len());
    let mut pending = slots.iter().copied().peekable();
    for piece in pieces {
        while let Some((cut, event)) = pending.next_if(|&(cut, _)| cut < piece.span.end) {
            if cut <= piece.span.start {
                result.push(Bunsetsu::boundary(cut, event));
            }
        }
        result.push(piece);
    }
    result
}

fn segment(
    tokens: &[Token],
    origins: Origins,
    dictionary: &Dictionary,
    slots: VacantSlots,
) -> Vec<Bunsetsu> {
    let mut result = Vec::new();
    let mut run_start = 0;
    let mut transparent_slots: Vec<(usize, EventId)> = Vec::new();
    for cut in 0..=tokens.len() {
        let events = origins.events_at(cut);
        if events.is_empty() && cut < tokens.len() {
            continue;
        }
        let joins_slots = slots == VacantSlots::Join
            && cut > run_start
            && function_tail_follows_vacant_slots(tokens, origins, run_start, cut);
        if joins_slots {
            transparent_slots.extend(events.iter().map(|&event| (cut, event)));
            continue;
        }
        if cut > run_start {
            let left = origins.events_at(run_start);
            let line = LineSoFar { tokens, origins, segments: &result };
            let run = segment_between_barriers(line, run_start..cut, (left, events), dictionary);
            let run = if run_start == 0 {
                run
            } else {
                run.into_iter().map(|piece| shift_bunsetsu(piece, run_start)).collect()
            };
            result.extend(with_slot_boundaries(run, &transparent_slots));
            transparent_slots.clear();
        }
        result.extend(events.iter().map(|&event| Bunsetsu::boundary(cut, event)));
        run_start = cut;
    }
    result
}

#[derive(Clone, Copy)]
pub struct LineSoFar<'a> {
    pub tokens: &'a [Token],
    pub origins: Origins<'a>,
    pub segments: &'a [Bunsetsu],
}

pub struct PrecedingSegments<'a> {
    line: LineSoFar<'a>,
    run_start: usize,
    stand_ins: usize,
    run_len: usize,
}

pub struct HostLine<'a> {
    pub tokens: &'a [Token],
    pub origins: Origins<'a>,
    pub segments: Vec<Bunsetsu>,
    pub host: usize,
}

impl<'a> PrecedingSegments<'a> {
    pub fn through_host(&self, run_segments: &[Bunsetsu], host: usize) -> Option<HostLine<'a>> {
        effects::unmodelled(NoStore::PRECEDING);
        stage_counts::count(LineCount::ThroughHost, 1);
        let inside = self.stand_ins..self.stand_ins + self.run_len;
        if !inside.contains(&run_segments.get(host)?.span.start) {
            return None;
        }
        let offset = self.run_start.wrapping_sub(self.stand_ins);
        let run_pieces = run_segments[..=host].iter();
        let pieces = run_pieces.filter(|piece| inside.contains(&piece.span.start));
        stage_counts::count(LineCount::SegmentCopied, self.line.segments.len());
        let mut segments = self.line.segments.to_vec();
        segments.extend(pieces.map(|piece| shift_bunsetsu(piece.clone(), offset)));
        let host = segments.len() - 1;
        Some(HostLine { tokens: self.line.tokens, origins: self.line.origins, segments, host })
    }
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum LocalScope {
    Run,
    SubLine,
}

fn open_local_scope(
    kind: LocalScope,
    parent: &std::ops::Range<usize>,
    (stand_in_left, stand_in_right): (usize, usize),
) -> pattern_trace::TokenScopeGuard {
    let guard = pattern_trace::begin_token_scope(kind.into());
    pattern_trace::record(|record| {
        record
            .phase(Phase::Scan)
            .event("local_scope")
            .interval("parent_g", parent.start, parent.end)
            .number("base", parent.start)
            .number("stand_in_left", stand_in_left)
            .number("stand_in_right", stand_in_right);
    });
    guard
}

fn trace_segment_pass(pass: &str, segments: &[Bunsetsu]) {
    pattern_trace::record(|record| {
        let rules: Vec<&str> = segments.iter().map(|piece| <&str>::from(piece.rule_id)).collect();
        record
            .phase(Phase::Merge)
            .event("segment_pass")
            .text("pass", pass)
            .intervals("g", segments.iter().map(|piece| (piece.span.start, piece.span.end)))
            .text("rules", &rules.join(","));
    });
}

fn trace_reconcile(span: &NormalizedSpan, result: Outcome, reason: &str) {
    pattern_trace::record(|record| {
        record
            .phase(Phase::Merge)
            .event("reconcile")
            .interval("g", span.start, span.end)
            .result(result)
            .reason(reason);
    });
}

fn segment_between_barriers(
    line: LineSoFar,
    run: std::ops::Range<usize>,
    (left, right): (&[EventId], &[EventId]),
    dictionary: &Dictionary,
) -> Vec<Bunsetsu> {
    let (tokens, origins) = (line.tokens, line.origins);
    let run_len = run.len();
    let run_origins = origins.run(run.clone());
    if left.is_empty() && right.is_empty() {
        let _scope = open_local_scope(LocalScope::Run, &run, (0, 0));
        return segment_run(&tokens[run], run_origins, dictionary);
    }
    let stand_ins = |ids: &[EventId]| -> Vec<Token> {
        ids.iter().filter_map(|&id| origins.event(id)).map(|event| event.stand_in_token()).collect()
    };
    let (left_tokens, right_tokens) = (stand_ins(left), stand_ins(right));
    let run_start = run.start;
    let extended: Vec<Token> =
        left_tokens.iter().chain(&tokens[run]).chain(&right_tokens).cloned().collect();
    let run_slice = run_origins.slice(0..run_len);
    let first_origin = run_slice.first().cloned().unwrap_or_else(|| unreachable!("a run has tokens"));
    let last_origin = run_slice.last().cloned().unwrap_or_else(|| unreachable!("a run has tokens"));
    let origin_list: Vec<TokenOrigin> = std::iter::repeat_n(first_origin, left_tokens.len())
        .chain(run_slice.iter().cloned())
        .chain(std::iter::repeat_n(last_origin, right_tokens.len()))
        .collect();
    let stand_ins = left_tokens.len();
    let _scope = open_local_scope(
        LocalScope::Run,
        &(run_start..run_start + run_len),
        (stand_ins, right_tokens.len()),
    );
    let preceding = PrecedingSegments { line, run_start, stand_ins, run_len };
    let extended_origins = origins.over_stand_ins(&origin_list, &preceding);
    let pieces = segment_run(&extended, extended_origins, dictionary);
    let back = left_tokens.len().wrapping_neg();
    let inside = pieces
        .into_iter()
        .filter(|piece| (left_tokens.len()..left_tokens.len() + run_len).contains(&piece.span.start));
    if back == 0 {
        return inside.collect();
    }
    inside.map(|piece| shift_bunsetsu(piece, back)).collect()
}

fn segment_run(
    tokens: &[Token],
    origins: Origins,
    dictionary: &Dictionary,
) -> Vec<Bunsetsu> {
    stage_counts::count(LineCount::SegmentRun, 1);
    effects::capture(dictionary, || segment_run_pieces(tokens, origins, dictionary)).value
}

fn segment_run_pieces(
    tokens: &[Token],
    origins: Origins,
    dictionary: &Dictionary,
) -> Vec<Bunsetsu> {
    let merged = segment_core(tokens, origins, dictionary, Some(dictionary));
    trace_segment_pass("dictionary", &merged);
    let result = if merged.iter().any(is_dict_merge) {
        let plain = segment_core(tokens, origins, dictionary, None);
        trace_segment_pass("plain", &plain);
        reconcile_dict_merges(tokens, merged, &plain)
    } else {
        merged
    };
    let result = split_kurai_kiri_nominal(tokens, split_dake_nominal(tokens, origins, result));
    let result = split_interjection_tteba(tokens, split_nante_exclamation(tokens, result));
    let result = split_toka_after_final_particle(tokens, result);
    merge_quote_tte_before_nominal(tokens, result)
}

pub fn segment_range(
    line: Line,
    dictionary: &Dictionary,
    start: usize,
    end: usize,
) -> Option<Vec<Bunsetsu>> {
    let sub_line = SubLine::of(line, start, end)?;
    let sub = sub_line.line();
    let _scope = open_local_scope(LocalScope::SubLine, &(start..end), (0, 0));
    let segments = segment(sub.tokens(), sub.origins(), dictionary, VacantSlots::Join);
    Some(segments.into_iter().map(|segment| shift_bunsetsu(segment, start)).collect())
}

pub fn segment_range_cut_at_events(
    line: Line,
    dictionary: &Dictionary,
    span: &NormalizedSpan,
) -> Option<Vec<Bunsetsu>> {
    let sub_line = SubLine::of(line, span.start, span.end)?;
    let sub = sub_line.line();
    let _scope = open_local_scope(LocalScope::SubLine, &(span.start..span.end), (0, 0));
    let segments = segment_merged_with(sub.tokens(), sub.origins(), dictionary, VacantSlots::Cut);
    Some(segments.into_iter().map(|segment| shift_bunsetsu(segment, span.start)).collect())
}

fn shift_bunsetsu(mut bunsetsu: Bunsetsu, offset: usize) -> Bunsetsu {
    let shift = |span: &NormalizedSpan| {
        NormalizedSpan::new(span.start.wrapping_add(offset), span.end.wrapping_add(offset))
    };
    bunsetsu.span = shift(&bunsetsu.span);
    bunsetsu.content = shift(&bunsetsu.content);
    bunsetsu.function = shift(&bunsetsu.function);
    bunsetsu.merged_from = bunsetsu
        .merged_from
        .map(|pieces| pieces.into_iter().map(|piece| shift_bunsetsu(piece, offset)).collect());
    bunsetsu.construction = bunsetsu.construction.map(|matched| matched.shifted(offset));
    bunsetsu
}

pub fn dict_content_pieces(merge: &Bunsetsu, plain: &[Bunsetsu]) -> Option<Vec<Bunsetsu>> {
    let content = &merge.content;
    let cut = content.end;
    let breaks_content = plain.iter().any(|piece| {
        let ends_inside = content.start < piece.span.end && piece.span.end < cut;
        let runs_past = piece.span.start < cut && cut < piece.span.end;
        ends_inside || (runs_past && piece.content.end < cut)
    });
    if !is_dict_merge(merge) || merge.function.is_empty() || !breaks_content {
        return None;
    }
    let mut pieces = vec![merge.head_half(cut)];
    match plain.iter().position(|piece| piece.span.start == cut) {
        Some(tail) => pieces.extend_from_slice(&plain[tail..]),
        None => pieces.push(Bunsetsu::orphan_tail(cut, merge.span.end)),
    }
    Some(pieces)
}

pub fn is_noun_phrase_entry(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.rule_id == SegRule::DictPhrase
        && segment.function.is_empty()
        && span_tokens(tokens, &segment.content).last().is_some_and(Token::is_nominal_word)
}

fn is_dict_merge(bunsetsu: &Bunsetsu) -> bool {
    matches!(bunsetsu.rule_id, SegRule::DictCompound | SegRule::DictPhrase)
}

fn is_te_closed_dict_compound(tokens: &[Token], end: usize) -> bool {
    tokens[end - 1].is_te_de() && tokens.get(end).is_some_and(|next| next.is(pos::VERB))
}

fn plain_reads_phrase_whole(tokens: &[Token], bunsetsu: &Bunsetsu, plain_slice: &[Bunsetsu]) -> bool {
    let content = &bunsetsu.content;
    bunsetsu.rule_id == SegRule::DictPhrase
        && !bunsetsu.function.is_empty()
        && plain_slice.len() == 1
        && sentence_alone_tail_end(tokens, content.start, content.end - content.start).is_none()
}

struct PlainPieces {
    slice: Vec<Bunsetsu>,
    ends_with_merge: bool,
}

enum MergeVerdict {
    KeptWithPlainAlternative,
    KeptWithoutPlainAlignment,
    Reverted(&'static str),
}

fn stands_without_plain_check(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    !is_dict_merge(bunsetsu)
        || (bunsetsu.rule_id == SegRule::DictCompound
            && bunsetsu.function.is_empty()
            && is_te_closed_dict_compound(tokens, bunsetsu.span.end))
}

fn plain_pieces_over(plain: &[Bunsetsu], merge: &NormalizedSpan) -> PlainPieces {
    let mut pieces = PlainPieces { slice: Vec::new(), ends_with_merge: false };
    let mut cursor = merge.start;
    for candidate in plain {
        if candidate.span.start < cursor {
            continue;
        }
        if candidate.span.start != cursor || candidate.span.start >= merge.end {
            break;
        }
        pieces.slice.push(candidate.clone());
        cursor = candidate.span.end;
        if cursor == merge.end {
            pieces.ends_with_merge = true;
            break;
        }
        if cursor > merge.end {
            break;
        }
    }
    pieces
}

fn judge_dict_merge(tokens: &[Token], bunsetsu: &Bunsetsu, pieces: &PlainPieces) -> MergeVerdict {
    if pieces.slice.is_empty() {
        MergeVerdict::KeptWithoutPlainAlignment
    } else if plain_reads_phrase_whole(tokens, bunsetsu, &pieces.slice) {
        MergeVerdict::Reverted("plain_reads_phrase_whole")
    } else if pieces.ends_with_merge {
        MergeVerdict::KeptWithPlainAlternative
    } else {
        MergeVerdict::Reverted("plain_unaligned")
    }
}

fn reconcile_dict_merges(
    tokens: &[Token],
    merged: Vec<Bunsetsu>,
    plain: &[Bunsetsu],
) -> Vec<Bunsetsu> {
    let mut result: Vec<Bunsetsu> = Vec::with_capacity(merged.len());
    for bunsetsu in merged {
        if result.last().is_some_and(|covering| bunsetsu.span.end <= covering.span.end) {
            trace_reconcile(&bunsetsu.span, Outcome::Rejected, "covered_by_previous");
            bunsetsu.drop_accepted(CarrySite::Reconciled);
            continue;
        }
        if stands_without_plain_check(tokens, &bunsetsu) {
            result.push(bunsetsu);
            continue;
        }
        let pieces = plain_pieces_over(plain, &bunsetsu.span);
        match judge_dict_merge(tokens, &bunsetsu, &pieces) {
            MergeVerdict::KeptWithPlainAlternative => {
                trace_reconcile(&bunsetsu.span, Outcome::Adopted, "kept_with_plain_alternative");
                let mut with_retry = bunsetsu;
                with_retry.merged_from = Some(pieces.slice);
                result.push(with_retry);
            }
            MergeVerdict::KeptWithoutPlainAlignment => {
                trace_reconcile(&bunsetsu.span, Outcome::Adopted, "kept_without_plain_alignment");
                result.push(bunsetsu);
            }
            MergeVerdict::Reverted(reason) => {
                trace_reconcile(&bunsetsu.span, Outcome::Reverted, reason);
                bunsetsu.drop_accepted(CarrySite::Reconciled);
                result.extend(pieces.slice);
            }
        }
    }
    result
}

fn segmenter_record(
    tokens: &[Token],
    span: &NormalizedSpan,
    content: &NormalizedSpan,
    function: &NormalizedSpan,
    kind: BunsetsuKind,
    rule_id: SegRule,
    fixed: Option<FixedKind>,
) -> Option<ConstructionMatch> {
    match rule_id {
        SegRule::FixedPredicate => {
            let fixed = fixed?;
            let copula = FixedCopula::of_function_head(
                (function.start < function.end).then(|| &tokens[function.start]),
            );
            Some(ConstructionMatch::own(
                1,
                NormalizedSpan::new(content.end - 1, content.end),
                ConstructionOp::FixedPredicate { kind: fixed, copula },
            ))
        }
        SegRule::HonorificNiNaru => {
            let reru = (function.start < function.end).then(|| &tokens[function.start])?;
            let naru = tokens.get(content.end.checked_sub(1)?)?;
            (reru.is_passive_aux()
                && naru.is_lemma(pos::VERB_NON_INDEPENDENT, "成る")
                && naru.form.is(JaForm::Irrealis))
            .then(|| {
                ConstructionMatch::own(
                    1,
                    NormalizedSpan::new(content.end - 1, function.start + 1),
                    ConstructionOp::HonorificNiNaru,
                )
            })
        }
        SegRule::DearuBeki => Some(ConstructionMatch::own(
            1,
            NormalizedSpan::new(function.start, function.start + DEARU_BEKI_TOKENS),
            ConstructionOp::DearuBeki,
        )),
        SegRule::DerivedNominal => {
            let (at, derived) = (content.start..content.end)
                .rev()
                .find_map(|at| DerivedKind::of_suffix(&tokens[at]).map(|derived| (at, derived)))?;
            Some(ConstructionMatch::own(
                1,
                NormalizedSpan::new(at, at + 1),
                ConstructionOp::Derived(derived),
            ))
        }
        SegRule::AdjNegative if kind == BunsetsuKind::Independent => {
            let [rashiku, rest @ ..] = &tokens[span.start..span.end] else {
                return None;
            };
            let (width, nai) = match rest {
                [mo, nai, ..] if mo.is_surface(pos::BINDING_PARTICLE, "も") => (3, nai),
                [nai, ..] => (2, nai),
                [] => return None,
            };
            (rashiku.is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい")
                && rashiku.form.is_plain(JaForm::Continuative)
                && nai.is(pos::ADJECTIVE_NON_INDEPENDENT)
                && nai.lemma_untagged() == "無い")
                .then(|| {
                    ConstructionMatch::own(
                        1,
                        NormalizedSpan::new(span.start, span.start + width),
                        ConstructionOp::RashikuNai,
                    )
                })
        }
        _ => None,
    }
}

const DEARU_BEKI_TOKENS: usize = 3;

fn begins_with_dearu_beki(function: &[Token]) -> bool {
    matches!(
        function,
        [de, aru, beki, ..]
            if de.is_da_aux()
                && de.surface.as_ref() == "で"
                && aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
                && aru.surface.as_ref() == "ある"
                && beki.is_lemma(pos::AUX_VERB, "べし")
                && beki.surface.as_ref() == "べき"
    )
}

fn is_negation_lemma(token: &Token) -> bool {
    semantic_class::has_exact_lemma(token, SemClass::NaiNuZuLemma)
}

pub fn span_tokens<'a>(tokens: &'a [Token], span: &NormalizedSpan) -> &'a [Token] {
    &tokens[span.start..span.end]
}

pub fn takes_manner_to(adverb: &Token) -> bool {
    let manner = crate::transfer::rewrite_table::CommonList::AdverbToManner;
    manner.contains_untagged(&adverb.lemma) || manner.contains_exact(&adverb.surface)
}

pub fn is_manner_to_host(token: &Token) -> bool {
    token.is(pos::ADJECTIVAL_NOUN_TARI) || (token.is(pos::ADVERB) && takes_manner_to(token))
}

const QUOTE_VERB_CLASSES: [SemClass; 4] = [
    SemClass::QuoteVerbSay,
    SemClass::QuoteVerbName,
    SemClass::QuoteVerbThink,
    SemClass::QuoteVerbPerceive,
];

pub fn is_quote_verb(candidate: &Token) -> bool {
    QUOTE_VERB_CLASSES.iter().any(|class| semantic_class::has_exact_lemma(candidate, *class))
}

fn is_quote_focus(token: &Token) -> bool {
    token.is(pos::BINDING_PARTICLE)
        && semantic_class::has_sym(token.surface.sym(), SemClass::MoWaSurface)
}

fn is_concessive_iu(candidate: &Token) -> bool {
    semantic_class::has_sym(candidate.lemma.sym(), SemClass::QuoteCueIeba)
}

fn quote_verb_follows_to(after_adverb: &[Token]) -> bool {
    let after_limit = match after_adverb {
        [limit, rest @ ..] if limit.is(pos::ADVERBIAL_PARTICLE) => rest,
        _ => after_adverb,
    };
    let [to, rest @ ..] = after_limit else {
        return false;
    };
    let verb = match rest {
        [focus, verb, ..] if is_quote_focus(focus) => verb,
        [verb, ..] => verb,
        [] => return false,
    };
    to.is_surface(pos::CASE_PARTICLE, "と") && (is_quote_verb(verb) || is_concessive_iu(verb))
}

pub fn routes_adverb_quote(tokens: &[Token], content: &NormalizedSpan) -> bool {
    let [adverb] = span_tokens(tokens, content) else {
        return false;
    };
    adverb.is(pos::ADVERB)
        && !takes_manner_to(adverb)
        && quote_verb_follows_to(&tokens[content.end..])
}

fn classify_kind(first_content_token: Option<&Token>) -> (BunsetsuKind, SegRule) {
    let Some(token) = first_content_token else {
        return (BunsetsuKind::Independent, SegRule::OrphanFunction);
    };
    if token.is(pos::VERB) || token.is(pos::ADJECTIVE) {
        (BunsetsuKind::Predicate, SegRule::Predicate)
    } else if token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::SUFFIX_NOMINAL)
    {
        (BunsetsuKind::Nominal, SegRule::Nominal)
    } else if is_latin_letter_token(token) {
        (BunsetsuKind::Nominal, SegRule::LatinRun)
    } else if token.is(pos::ADVERB) {
        (BunsetsuKind::Adverbial, SegRule::Adverbial)
    } else if token.is(pos::CONJUNCTION) || token.is(pos::INTERJECTION) || token.is(pos::ADNOMINAL) {
        (BunsetsuKind::Independent, SegRule::Independent)
    } else {
        (BunsetsuKind::Independent, SegRule::OrphanFunction)
    }
}

fn segments_partition_tokens(segments: &[Bunsetsu], token_count: usize) -> bool {
    if segments.is_empty() {
        return token_count == 0;
    }
    if segments[0].span.start != 0 {
        return false;
    }
    for pair in segments.windows(2) {
        if pair[0].span.end != pair[1].span.start {
            return false;
        }
    }
    for segment in segments {
        if segment.content.start != segment.span.start
            || segment.content.end != segment.function.start
            || segment.function.end != segment.span.end
        {
            return false;
        }
    }
    segments
        .last()
        .is_some_and(|last| last.span.end == token_count)
}
