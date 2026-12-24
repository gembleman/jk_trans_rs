use super::fixed_phrase::FixedPhraseCall;
use super::*;
use crate::transfer::construction::ConstructionOp;
use crate::transfer::stage_counts;
use crate::token::pos;
use crate::transfer::table_eval::columns::{EnumAfterIn, EnumIn, FactsIn, TokensWithGapsIn};
use crate::transfer::table_eval::handle::{self, Chosen, ShapeLookup, expect_column};
use crate::transfer::table_eval;
use crate::transfer::table_eval::word_gate::{PresentWords, RowNeeds, WordGate, WordGateBuilder};
use crate::transfer::pattern_trace;
use jk_trans_rules_ir::generate_schema::SchemaEnum;
use std::sync::OnceLock;
use crate::transfer::table_eval::static_tables::{FIXED_PHRASE_REF, FixedPhraseRow, FixedPhraseRowIn};
use jk_trans_rules_ir::generate_schema::{PhraseEmit, PhraseFit, PhraseGuard, PhraseRun};
use jk_trans_rules_ir::table_ir::fixed::FixedPhrase;
use jk_trans_rules_ir::table_ref::col;

expect_column!(FixedPhraseRow::WINDOW: col::PrefixTokens);

pub(super) struct PhraseMatch {
    pub(super) phrase: FixedPhrase,
    pub(super) consumed: usize,
}

struct PhraseGate {
    words: WordGate,
    needs: RowNeeds,
    unconditional_runs: Vec<(usize, usize)>,
    runs_by_first_clause: Vec<Vec<(usize, usize)>>,
}

impl PhraseGate {
    fn build() -> Self {
        let mut builder = WordGateBuilder::default();
        let needs = builder.needs(FIXED_PHRASE_REF, FixedPhraseRow::WINDOW);
        let words = builder.finish();
        let mut unconditional_runs = Vec::new();
        let mut runs_by_first_clause = vec![Vec::new(); words.clause_count()];
        let row_runs = handle::rows(FIXED_PHRASE_REF)
            .enumerate()
            .flat_map(|(at, row)| {
                let runs = row.enums(FixedPhraseRow::RUN);
                let allowed = PhraseRun::ALL.iter().filter(move |&&run| runs.allows(run));
                allowed.map(move |&run| (at, run as usize))
            });
        for (row, run) in row_runs {
            match needs.first_clause(row) {
                Some(clause) => runs_by_first_clause[clause].push((row, run)),
                None => unconditional_runs.push((row, run)),
            }
        }
        Self { words, needs, unconditional_runs, runs_by_first_clause }
    }
}

pub(in crate::transfer) struct PhraseStarts {
    gate: &'static PhraseGate,
    present: PresentWords,
    limits: Box<[u32]>,
}

impl PhraseStarts {
    fn of(tokens: &[Token]) -> Self {
        static GATE: OnceLock<PhraseGate> = OnceLock::new();
        let gate = GATE.get_or_init(PhraseGate::build);
        let present = gate.words.present(tokens);
        let mut limits = vec![0; PhraseRun::ALL.len()].into_boxed_slice();
        let found = present.found_clauses().flat_map(|clause| &gate.runs_by_first_clause[clause]);
        for &(row, run) in gate.unconditional_runs.iter().chain(found) {
            limits[run] = limits[run].max(gate.needs.start_limit(row, &present));
        }
        Self { gate, present, limits }
    }

    fn reaches(&self, run: PhraseRun, from: usize) -> bool {
        self.limits[run as usize] as usize > from
    }

    fn row_reaches(&self, row: usize, from: usize) -> bool {
        self.gate.needs.possible_from(row, &self.present, from)
    }
}

fn is_na_stretch(token: Option<&Token>) -> bool {
    token.is_some_and(|token| {
        let mut chars = token.surface.chars();
        match chars.next() {
            Some('な') => chars.all(|c| matches!(c, 'ぁ' | 'あ' | 'ァ' | 'ー')),
            Some('ね') => chars.all(|c| matches!(c, 'ぇ' | 'え' | 'ェ' | 'ー')),
            _ => false,
        }
    })
}

fn token_before(tokens: &[Token], anchor: usize, distance: usize) -> Option<&Token> {
    anchor.checked_sub(distance).map(|at| &tokens[at])
}

impl TransferPlanner<'_> {
    pub(super) fn run_fixed_phrase_table(&mut self, call: &mut FixedPhraseCall<'_>, run: PhraseRun) -> bool {
        let Some(found) = self.find_fixed_phrase(call, run) else { return false };
        self.emit_fixed_phrase(call, found.phrase, found.consumed);
        true
    }

    fn phrase_fit(
        &self,
        run: PhraseRun,
        tokens: &[Token],
        segment: &Bunsetsu,
        anchor: usize,
        consumed: usize,
    ) -> PhraseFit {
        let end = anchor + consumed;
        match run {
            PhraseRun::TokoroDe
            | PhraseRun::CommaIdioms
            | PhraseRun::WonderKotoDe
            | PhraseRun::NakuIdiom
            | PhraseRun::Nanchara
            | PhraseRun::NegativeAdverb => {
                if end == segment.span.end { PhraseFit::Whole } else { PhraseFit::Partial }
            }
            PhraseRun::IdiomTail => {
                if end < segment.span.end {
                    PhraseFit::Short
                } else if self.clause_closed(tokens, end) {
                    PhraseFit::ReachingClosed
                } else {
                    PhraseFit::ReachingOpen
                }
            }
            PhraseRun::NaniIdiom | PhraseRun::OkitaiIiKo => {
                if end >= segment.span.end { PhraseFit::Reaching } else { PhraseFit::Short }
            }
            PhraseRun::InterjectionNa => {
                let before = end.checked_sub(1).and_then(|index| tokens.get(index));
                if is_na_stretch(before) { PhraseFit::NaStretch } else { PhraseFit::NoNaStretch }
            }
            PhraseRun::Mizushirazu
            | PhraseRun::KitaiGreeting
            | PhraseRun::DaToStutter
            | PhraseRun::DouiuKoto
            | PhraseRun::TekiNa
            | PhraseRun::IkuraNaniDemo
            | PhraseRun::ShittaKoto => PhraseFit::Unjudged,
        }
    }

    fn clause_closed(&self, tokens: &[Token], at: usize) -> bool {
        tokens.get(at).is_none_or(is_punctuation) || self.line.origins().barrier_before(at)
    }

    pub(super) fn find_fixed_phrase(&self, call: &FixedPhraseCall<'_>, run: PhraseRun) -> Option<PhraseMatch> {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = *call.index;
        let starts = self.phrase_starts_of(tokens);
        if starts.is_some_and(|starts| !starts.reaches(run, index)) {
            return None;
        }
        let from_anchor = tokens.get(index..).unwrap_or(&[]);
        let partition = (FixedPhraseRow::RUN, run);
        let window = FixedPhraseRow::WINDOW;
        let possible = |row| starts.is_none_or(|starts| starts.row_reaches(row, index));
        let no_candidate =
            !handle::first_token_candidate_exists(FIXED_PHRASE_REF, partition, window, from_anchor, possible);
        if no_candidate && !stage_counts::enabled() {
            return None;
        }
        let fit = |consumed: usize| self.phrase_fit(run, tokens, segment, index, consumed);
        let guard = |guard: PhraseGuard| self.phrase_guard_holds(guard, call, index);
        let no_class = |_: &str| false;
        let input = FixedPhraseRowIn {
            run: EnumIn::Value(run),
            window: TokensWithGapsIn::of(from_anchor, self.line.origins(), index),
            before2: token_before(tokens, index, 2),
            before: token_before(tokens, index, 1),
            fit: EnumAfterIn(&fit),
            when: FactsIn { lemma: None, head: None, fact: &guard, class: &no_class },
        };
        let found = match table_eval::select(FIXED_PHRASE_REF, &input) {
            ShapeLookup::Selected(Chosen { row, consumed }) => {
                Some(PhraseMatch { phrase: row.out(), consumed })
            }
            ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
        };
        if no_candidate {
            stage_counts::record(stage_counts::FIXED_PHRASE_SKIP_HIT, || format!("{run:?}"), found.is_some());
            stage_counts::record(stage_counts::FIXED_PHRASE_RUN, || format!("{run:?}"), false);
            return None;
        }
        stage_counts::record(stage_counts::FIXED_PHRASE_RUN, || format!("{run:?}"), found.is_some());
        found
    }

    fn phrase_starts_of(&self, tokens: &[Token]) -> Option<&PhraseStarts> {
        let line = self.line.tokens();
        if !std::ptr::eq(tokens, line) || pattern_trace::enabled() || stage_counts::enabled() {
            return None;
        }
        Some(self.phrase_starts.get_or_init(|| PhraseStarts::of(line)))
    }

    fn phrase_guard_holds(&self, guard: PhraseGuard, call: &FixedPhraseCall<'_>, index: usize) -> bool {
        let segment = call.segment;
        match guard {
            PhraseGuard::FixedPredicateOp => matches!(segment.own_op(), Some(ConstructionOp::FixedPredicate { .. })),
            PhraseGuard::SingleTokenSegment => segment.span.end == segment.span.start + 1,
            PhraseGuard::NominalSegment => segment.kind == BunsetsuKind::Nominal,
            PhraseGuard::AdverbialSegment => segment.kind == BunsetsuKind::Adverbial,
            PhraseGuard::CommaPreviousNominalHost => call.ctx.comma_previous().is_some_and(|before| before.nominal_host),
            PhraseGuard::NextIsComma => call.ctx.next.is_comma(),
            PhraseGuard::AfterChainPredicate => {
                self.state.nodes.last().is_some_and(|node| node.tag() == NodeTag::ChainPredicate)
            }
            PhraseGuard::LoneContentSegment => {
                segment.function.is_empty()
                    && segment.content.start == segment.span.start
                    && segment.content.end == segment.span.start + 1
                    && segment.span.end == segment.content.end
            }
            PhraseGuard::AdverbHeadVerbalNegated => call.ctx.next.adverb_head_verbal_negated(),
            PhraseGuard::AdverbHeadNegated => call.ctx.next.adverb_head_negated(),
            PhraseGuard::AdverbHeadVerbalAffirmative => {
                call.ctx.next.adverb_head_verbal_affirmative()
            }
            PhraseGuard::AdverbHeadAffirmative => call.ctx.next.adverb_head_affirmative(),
            PhraseGuard::AdverbHeadDegreeGrowth => call.ctx.next.adverb_head_degree_growth(),
            PhraseGuard::AfterComparisonMarker => {
                grammar::nominal_chain::follows_comparison_marker(call.tokens, segment.span.start)
            }
            PhraseGuard::WrittenLine => call.ctx.scope.written_line(),
            PhraseGuard::AdverbHeadPotentialNegated => call.ctx.next.adverb_head_potential_negated(),
            PhraseGuard::IndefiniteHeadAffirmative => call.ctx.next.indefinite_head_affirmative(),
            PhraseGuard::ClosedThreeAhead => self.clause_closed(call.tokens, index + 3),
            PhraseGuard::NiSuruAfterTwo => {
                call.tokens.get(index + 2).is_some_and(Token::is_ni_case_or_copula)
                    && call.tokens.get(index + 3).is_some_and(|token| token.is_lemma(pos::VERB_NON_INDEPENDENT, "為る"))
            }
        }
    }

    fn emit_fixed_phrase(
        &mut self,
        call: &mut FixedPhraseCall<'_>,
        phrase: FixedPhrase,
        consumed: usize,
    ) {
        let segment = call.segment;
        let index = &mut *call.index;
        let text = phrase.text;
        match phrase.emit {
            PhraseEmit::Word
            | PhraseEmit::WordGapped
            | PhraseEmit::WordGappedCounted
            | PhraseEmit::Stutter => {
                if phrase.emit == PhraseEmit::WordGappedCounted {
                    self.record_attempt(CENSUS_NOMINAL, segment, true);
                }
                self.handle_gap_before(*index);
                let span = NormalizedSpan::new(*index, *index + consumed);
                let kind = if phrase.emit == PhraseEmit::Stutter {
                    PlanNodeKind::StutterFiller
                } else {
                    PlanNodeKind::word(text)
                };
                self.push_node(PlanOrigin::Tokens(span.clone()), kind, phrase.rule);
                if matches!(phrase.emit, PhraseEmit::WordGapped | PhraseEmit::WordGappedCounted) {
                    self.push_interior_gaps(&span);
                }
                *index += consumed;
            }
            PhraseEmit::Segment => {
                self.emit_segment(segment, index, PlanNodeKind::word(text), phrase.rule)
            }
            PhraseEmit::SegmentCounted => {
                self.record_attempt(CENSUS_NOMINAL, segment, segment.merged_from.is_some());
                self.emit_segment(segment, index, PlanNodeKind::word(text), phrase.rule);
            }
            PhraseEmit::SegmentCountedMerged => {
                self.record_attempt(CENSUS_NOMINAL, segment, true);
                self.emit_segment(segment, index, PlanNodeKind::word(text), phrase.rule);
            }
            PhraseEmit::SegmentOrphanComma => {
                self.record_attempt(CENSUS_NOMINAL, segment, true);
                self.emit_segment_tagged(
                    segment,
                    index,
                    PlanNodeKind::word(text),
                    phrase.rule,
                    NodeTag::OrphanComma,
                );
            }
        }
    }
}
