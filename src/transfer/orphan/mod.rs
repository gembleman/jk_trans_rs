use crate::token::{CopulaForm, joined_surface, pos};
use crate::dictionary::EntryRef;
use crate::ja_form::JaForm;
use super::*;
use super::boundary::TokenCue;
use crate::transfer::context::punct::{ELLIPSIS_MARKS, TILDE_MARKS};
use crate::transfer::normalize::NormalizedSpan;
use crate::semantic_class::{self, SemClass};
use crate::transfer::grammar::predicate_chain::ends_open_degree_means;
use crate::transfer::table_eval::columns::{EnumIn, ShapeInputs};
use crate::transfer::table_eval::handle::TableRef;
use crate::transfer::table_eval::truth;
use crate::transfer::table_eval::static_tables::{
    DIALECT_FINAL_DROP_REF, DialectFinalRowIn, ORPHAN_BARE_NO_KA_REF, ORPHAN_CAUSE_NO_KA_REF, OrphanBareRowIn,
    OrphanCauseRowIn, TRAILING_PARTICLE_BLOCK_REF, TrailingBlockRowIn,
};
use jk_trans_core::transfer::orphan_hosts::selected_out;
use jk_trans_rules_ir::generate_schema::{OrphanFinalCond, Truth};
use jk_trans_rules_ir::table_ir::fixed::Realization;
use jk_trans_rules_ir::table_ir::result_kind;
use jk_trans_rules_ir::table_ref::Shape;

mod comma;
mod conjunction;
mod tail;

pub(in crate::transfer) use self::{comma::*, conjunction::*, tail::*};
pub(super) use crate::transfer::surface_marks::{CLOSING_BRACKET_PUNCT, is_break_mark_token, is_clause_final_at, is_closing_bracket_punct, is_opening_punctuation, nante_host_ok, nante_koto_nai};

pub(super) fn is_spoken_sign(token: &Token) -> bool {
    matches!(token.surface.as_ref(), "%" | "+")
}


pub(in crate::transfer) use jk_trans_core::transfer::orphan_hosts::{fact_cell, is_orphan_da_sokuon, is_orphan_da_terminal};

fn selected_word<'a, S>(table: TableRef<S>, input: &S::In<'a>) -> Option<&'static str>
where
    S: Shape<Result = result_kind::Realization>,
    S::In<'a>: ShapeInputs,
{
    let Realization::Word(word) = selected_out(table, input)? else { return None };
    Some(word)
}

pub(super) fn is_orphan_desu(token: &Token) -> bool {
    token.is_desu_aux()
}

pub(super) fn is_orphan_da_or_desu(token: &Token) -> bool {
    token.is_copula(CopulaForm::Plain) || token.is_copula(CopulaForm::Polite)
}

pub(super) fn is_orphan_da_de(token: &Token) -> bool {
    token.is_de_copula()
}

pub(super) fn is_orphan_de(token: &Token) -> bool {
    token.is_surface(pos::CASE_PARTICLE, "で") || is_orphan_da_de(token)
}


const VOWEL_STRETCH_MARKS: &str = "ーぁぃぅぇぉァィゥェォ";

fn is_ellipsis_run(surface: &str) -> bool {
    surface.chars().all(|c| ELLIPSIS_MARKS.contains(&c))
}

fn is_tilde_run(surface: &str) -> bool {
    surface.chars().all(|c| TILDE_MARKS.contains(&c))
}

fn is_vowel_stretch_run(surface: &str) -> bool {
    surface.chars().all(|c| VOWEL_STRETCH_MARKS.contains(c))
}

fn is_tilde_or_vowel_stretch_run(surface: &str) -> bool {
    surface.chars().all(|c| TILDE_MARKS.contains(&c) || VOWEL_STRETCH_MARKS.contains(c))
}

fn is_ellipsis_or_leader_surface(surface: &str) -> bool {
    matches!(surface, "…" | "‥")
}

fn is_ellipsis_leader_or_dot(token: &Token) -> bool {
    matches!(token.surface.as_ref(), "…" | "‥" | "⋯" | ".")
}

fn is_comma_or_ellipsis_surface(token: &Token) -> bool {
    matches!(token.surface.as_ref(), "、" | "," | "…" | "‥")
}

fn is_elongation_surface(surface: &str) -> bool {
    matches!(surface, "ー" | "っ" | "~" | "〜")
}

fn is_non_closing_punct(token: &Token) -> bool {
    is_punctuation(token) && !is_closing_bracket_punct(&token.surface)
}

fn is_nominal_tte_host(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::ADVERB)
        || token.is(pos::SYMBOL_CHARACTER)
        || token.is(pos::SUFFIX_NOMINAL)
}

#[derive(Clone, Copy)]
struct Neighbours<'a> {
    previous: Option<&'a Token>,
    before_previous: Option<&'a Token>,
    next: Option<&'a Token>,
}

impl<'a> Neighbours<'a> {
    fn around(tokens: &'a [Token], span: &NormalizedSpan) -> Self {
        let before = |back: usize| span.start.checked_sub(back).map(|index| &tokens[index]);
        Self { previous: before(1), before_previous: before(2), next: tokens.get(span.end) }
    }

    fn after_comma(&self) -> bool {
        self.previous.is_some_and(|previous| previous.is(pos::COMMA))
    }

    fn after_open_bracket(&self) -> bool {
        self.previous.is_some_and(|previous| previous.is(pos::BRACKET_OPEN))
    }

    fn after_two_dots(&self) -> bool {
        self.previous.is_some_and(|previous| previous.surface.as_ref() == ".")
            && self.before_previous.is_some_and(|before| before.surface.as_ref() == ".")
    }

    fn next_is_punctuation(&self) -> bool {
        self.next.is_none_or(is_punctuation)
    }
}

pub(super) fn dict_phrase_entry<'dict>(
    tokens: &[Token],
    segment: &Bunsetsu,
    origins: Origins,
    dictionary: &'dict Dictionary,
) -> Option<EntryRef<'dict>> {
    match segment.accepted.filter(|carried| carried.is_gap_row_over(&segment.content)) {
        Some(carried) => Some(dictionary.resolve(carried.row)),
        None => lookup_phrase_entry(tokens, segment, origins, dictionary),
    }
}

fn lookup_phrase_entry<'dict>(
    tokens: &[Token],
    segment: &Bunsetsu,
    origins: Origins,
    dictionary: &'dict Dictionary,
) -> Option<EntryRef<'dict>> {
    let span = bunsetsu::span_tokens(tokens, &segment.content);
    let written = joined_surface(span).into_owned();
    let spelled: String = (segment.content.start..segment.content.end)
        .map(|at| origins.spelled_surface(tokens, at))
        .collect();
    let first = span.first()?;
    let surfaces = [spelled, written];
    let by_surface = |surface: &String| {
        dictionary
            .phrase(surface)
            .and_then(|entry| accept_content_entry(entry, surface))
            .or_else(|| {
                dictionary.lookup(surface, &first.pos).and_then(|entry| accept_content_entry(entry, surface))
            })
    };
    surfaces
        .iter()
        .enumerate()
        .filter(|&(at, surface)| at == 0 || *surface != surfaces[0])
        .find_map(|(_, surface)| by_surface(surface))
        .or_else(|| {
            let site = rule_log::SpanSite::UNLOCATED;
            crate::transfer::lexicon::lookup_lemma_phrase_entry(dictionary, span, crate::transfer::lexicon::WordRole::Open, site)
        })
}

fn is_interjectional_sa_surface(token: &Token) -> bool {
    semantic_class::has_sym(token.surface.sym(), SemClass::OrphanInterjectionalSaSurface)
}

pub(super) fn interjection_sa_start(tokens: &[Token], segment: &Bunsetsu) -> Option<usize> {
    let end = segment.span.end;
    let sa_start = match end.checked_sub(2).and_then(|index| tokens.get(index)) {
        Some(sa) if end - 2 >= segment.function.start
            && sa.is_surface(pos::FINAL_PARTICLE, "さ")
            && tokens[end - 1].is_surface(pos::FINAL_PARTICLE, "ね") =>
        {
            end - 2
        }
        _ => {
            let last = tokens.get(end.checked_sub(1)?)?;
            if !(last.is(pos::FINAL_PARTICLE) && is_interjectional_sa_surface(last)) {
                return None;
            }
            end - 1
        }
    };
    (sa_start >= segment.function.start && sa_start > segment.span.start).then_some(sa_start)
}

fn follows_word_in_clause(tokens: &[Token], at: usize) -> bool {
    at.checked_sub(1).and_then(|index| tokens.get(index)).is_some_and(|before| {
        !crate::transfer::phrase::is_punctuation(before)
            && before.surface.as_ref().chars().any(char::is_alphanumeric)
            && !before.is(pos::FINAL_PARTICLE)
            && !is_interjectional_sa_surface(before)
    })
}

pub(super) fn is_sa_filler_after_word(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let at = segment.span.start;
    segment.span.end == at + 1
        && bunsetsu::is_filler_sa_before_comma(tokens, at)
        && follows_word_in_clause(tokens, at)
}

fn is_stretched_ne(line: Line, index: usize) -> bool {
    let tokens = line.tokens();
    let token = &tokens[index];
    let follows_exclamatory_particle = index > 0
        && tokens[index - 1].is(pos::PARTICLE)
        && !tokens[index - 1].is(pos::FINAL_PARTICLE)
        && semantic_class::has_sym(
            tokens[index - 1].surface.sym(),
            SemClass::OrphanExclamatoryParticleSurface,
        )
        && !(tokens[index - 1].surface.as_ref() == "は"
            && index > 1
            && semantic_class::has_sym(
                tokens[index - 2].surface.sym(),
                SemClass::OrphanDeJaDewaSurface,
            ));
    if follows_exclamatory_particle {
        return false;
    }
    token.is(pos::FINAL_PARTICLE)
        && (token.surface.starts_with('ね') && token.surface.chars().count() > 1
            || {
                let original = line.original(index).token.surface.as_ref();
                original.starts_with('ね') && original.chars().count() > 1
            })
}

#[derive(Clone, Copy)]
pub(super) enum CutRefusal {
    TailHasKa,
    FrontParticle,
    TteKoto,
    NegationContinuative,
    VolitionalFront,
    MonMonoAfterNai,
    MoAfterTa,
    AuxBlockLemma,
    AuxN,
    NonindepFirst,
    SurfaceRa,
    KuruKudasai,
    Deshi,
    ChauToku,
    TeNonindep,
    JaDeDewaNai,
    FrontAuxIrrealis,
    NaiFrontContinuative,
    NaiFrontCopula,
    FrontConditionalAdjective,
    FrontDeshiMashiAux,
    YouSurface,
    StretchedNe,
    ProhibitiveNa,
    NeAfterIrrealis,
    FinalParticlesOnly,
}

impl std::fmt::Display for CutRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::TailHasKa => "tail_cut_blocked:ka_in_tail",
            Self::FrontParticle => "tail_cut_blocked:front_particle",
            Self::TteKoto => "tail_cut_blocked:tte_koto",
            Self::NegationContinuative => "tail_cut_blocked:negation_continuative",
            Self::VolitionalFront => "tail_cut_blocked:volitional_front",
            Self::MonMonoAfterNai => "tail_cut_blocked:mon_mono_after_nai",
            Self::MoAfterTa => "tail_cut_blocked:mo_after_ta",
            Self::AuxBlockLemma => "aux_block_lemma",
            Self::AuxN => "aux_n",
            Self::NonindepFirst => "nonindep_first",
            Self::SurfaceRa => "surface_ra",
            Self::KuruKudasai => "kuru_kudasai",
            Self::Deshi => "deshi",
            Self::ChauToku => "chau_toku",
            Self::TeNonindep => "te_nonindep",
            Self::JaDeDewaNai => "ja_de_dewa_nai",
            Self::FrontAuxIrrealis => "front_aux_irrealis",
            Self::NaiFrontContinuative => "nai_front_continuative",
            Self::NaiFrontCopula => "nai_front_copula",
            Self::FrontConditionalAdjective => "front_conditional_adjective",
            Self::FrontDeshiMashiAux => "front_deshi_mashi_aux",
            Self::YouSurface => "you_surface",
            Self::StretchedNe => "stretched_ne",
            Self::ProhibitiveNa => "prohibitive_na",
            Self::NeAfterIrrealis => "ne_after_irrealis",
            Self::FinalParticlesOnly => "final_particles_only",
        })
    }
}

pub(super) struct CutCandidate {
    pub(super) cut: usize,
    pub(super) refusal: Option<CutRefusal>,
}

pub(super) fn trailing_particle_run_starts(
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Vec<CutCandidate> {
    let end = segment.span.end;
    let mut result = Vec::new();
    let mut start = end;
    while end - start < 4 && start > segment.function.start && start > segment.span.start + 1 {
        let Some(token) = start.checked_sub(1).and_then(|index| tokens.get(index)) else {
            break;
        };
        if !token.is(pos::PARTICLE) || token.surface.trim().is_empty() {
            break;
        }
        start -= 1;
        let refusal = tail_cut_refusal(tokens, start, end).or_else(|| {
            tokens[start..end]
                .iter()
                .all(|t| t.is(pos::FINAL_PARTICLE) && t.is_droppable_final_particle())
                .then_some(CutRefusal::FinalParticlesOnly)
        });
        result.push(CutCandidate { cut: start, refusal });
    }
    result
}

pub(super) fn ends_with_connective(tokens: &[Token], end: usize) -> bool {
    end.checked_sub(1).and_then(|index| tokens.get(index)).is_some_and(|last| {
        last.is(pos::CONJUNCTIVE_PARTICLE)
            && semantic_class::has_sym(
                last.surface.sym(),
                SemClass::OrphanConnectiveTeTariSurface,
            )
    })
}

fn connective_tail_keeps_meaning(first: &str) -> bool {
    semantic_class::has(first, SemClass::OrphanConnectiveKeepsMeaning)
}

fn tail_cut_refusal(tokens: &[Token], start: usize, end: usize) -> Option<CutRefusal> {
    let tail = &tokens[start..end];
    let front_last = &tokens[start - 1];
    let first = tail[0].surface.as_ref();
    if tail.iter().any(|t| t.is(pos::PARTICLE) && t.surface.starts_with('か') && t.surface.as_ref() != "から") {
        return Some(CutRefusal::TailHasKa);
    }
    if front_last.is(pos::PARTICLE)
        && !semantic_class::has_sym(
            front_last.surface.sym(),
            SemClass::OrphanFrontBreakParticle,
        )
        && !(ends_with_connective(tokens, start)
            && start >= 2
            && [pos::VERB, pos::ADJECTIVE, pos::AUX_VERB].iter().any(|&class| tokens[start - 2].is(class))
            && !connective_tail_keeps_meaning(first))
    {
        return Some(CutRefusal::FrontParticle);
    }
    if start >= 2
        && front_last.surface.as_ref() == "って"
        && tokens[start - 2].is_ta_aux()
        && (semantic_class::has(first, SemClass::OrphanTteKotoHead)
            || (first == "の" && tail.len() == 3 && tail[1].surface.as_ref() == "だ" && tail[2].surface.as_ref() == "と"))
    {
        return Some(CutRefusal::TteKoto);
    }
    if (front_last.is(pos::AUX_VERB) || front_last.is(pos::ADJECTIVE))
        && semantic_class::has_untagged(&front_last.lemma, SemClass::NegationUntagged)
        && front_last.form.is(JaForm::Continuative)
    {
        return Some(CutRefusal::NegationContinuative);
    }
    if front_last.form.is(JaForm::Volitional)
        && semantic_class::has(first, SemClass::OrphanVolitionalFrontParticle)
    {
        return Some(CutRefusal::VolitionalFront);
    }
    if semantic_class::has(first, SemClass::OrphanMonMonoSurface)
        && semantic_class::has_untagged(&front_last.lemma, SemClass::NonexistenceAdjective)
    {
        return Some(CutRefusal::MonMonoAfterNai);
    }
    (first == "も"
        && front_last.is(pos::AUX_VERB)
        && front_last.surface.as_ref() == "た"
        && !tokens.get(end).is_some_and(|next| next.is(pos::NOUN)))
    .then_some(CutRefusal::MoAfterTa)
}

#[derive(Clone, Copy)]
struct CutWindow<'a> {
    tokens: &'a [Token],
    cut: usize,
    end: usize,
}

impl<'a> CutWindow<'a> {
    fn tail(&self) -> &'a [Token] {
        &self.tokens[self.cut..self.end]
    }

    fn front_last(&self) -> &'a Token {
        &self.tokens[self.cut - 1]
    }

    fn first(&self) -> &'a Token {
        &self.tokens[self.cut]
    }
}

fn general_tail_cut_refusal(line: Line, cut: usize, end: usize) -> Option<CutRefusal> {
    let tokens = line.tokens();
    let window = CutWindow { tokens, cut, end };
    tail_cut_refusal(tokens, cut, end)
        .or_else(|| first_aux_cut_refusal(&window))
        .or_else(|| first_surface_cut_refusal(&window))
        .or_else(|| first_te_ja_cut_refusal(&window))
        .or_else(|| front_aux_cut_refusal(&window))
        .or_else(|| you_surface_cut_refusal(&window))
        .or_else(|| final_particle_cut_refusal(line, &window))
}

fn first_aux_cut_refusal(window: &CutWindow<'_>) -> Option<CutRefusal> {
    let first = window.first();
    let is_aux_like = |token: &Token| token.is(pos::AUX_VERB) || token.is(pos::ADJECTIVE) || token.is(pos::VERB);
    if is_aux_like(first) {
        if semantic_class::has_untagged(&first.lemma, SemClass::OrphanAuxBlockLemma) {
            return Some(CutRefusal::AuxBlockLemma);
        }
        if first.is(pos::AUX_VERB) && first.surface.as_ref() == "ん" {
            return Some(CutRefusal::AuxN);
        }
    }
    let dependent_after_degree_means = ends_open_degree_means(window.tokens, window.cut);
    ((first.is(pos::VERB_NON_INDEPENDENT) || first.is(pos::ADJECTIVE_NON_INDEPENDENT)) && !dependent_after_degree_means)
        .then_some(CutRefusal::NonindepFirst)
}

fn first_surface_cut_refusal(window: &CutWindow<'_>) -> Option<CutRefusal> {
    let (first, front_last) = (window.first(), window.front_last());
    if [first, front_last].iter().any(|t| {
        t.surface.starts_with("らっ") || t.surface.starts_with("らし") || t.surface.starts_with("いらっ")
    }) {
        return Some(CutRefusal::SurfaceRa);
    }
    let front_ends_with_kuru_contraction = semantic_class::has_sym(
        front_last.surface.sym(),
        SemClass::OrphanKuruContractionSurface,
    );
    let tail_starts_with_kudasai_rest = first.surface.starts_with(['だ', 'ざ'])
        && (first.surface.as_ref() == "だ" || first.surface.starts_with("ださ") || first.surface.starts_with("だし"));
    if front_ends_with_kuru_contraction && tail_starts_with_kudasai_rest {
        return Some(CutRefusal::KuruKudasai);
    }
    if semantic_class::has_sym(first.surface.sym(), SemClass::OrphanDeshiSurface) {
        return Some(CutRefusal::Deshi);
    }
    (first.surface.starts_with("ちゃ") || first.surface.starts_with("ちま") || first.surface.starts_with("とく"))
        .then_some(CutRefusal::ChauToku)
}

fn first_te_ja_cut_refusal(window: &CutWindow<'_>) -> Option<CutRefusal> {
    let (tail, first) = (window.tail(), window.first());
    if (first.is_te_de() || (first.is(pos::AUX_VERB) && first.surface.as_ref() == "で"))
        && tail.get(1).is_some_and(|next| next.is(pos::VERB_NON_INDEPENDENT) || next.is(pos::ADJECTIVE_NON_INDEPENDENT))
    {
        return Some(CutRefusal::TeNonindep);
    }
    (semantic_class::has_sym(first.surface.sym(), SemClass::OrphanJaDeDewaSurface)
        && tail
            .iter()
            .skip(1)
            .any(|t| semantic_class::has_untagged(&t.lemma, SemClass::OrphanNaiNuUntagged)))
    .then_some(CutRefusal::JaDeDewaNai)
}

fn front_aux_cut_refusal(window: &CutWindow<'_>) -> Option<CutRefusal> {
    let (first, front_last) = (window.first(), window.front_last());
    if front_last.is(pos::AUX_VERB)
        && (front_last.form.is(JaForm::Irrealis)
            || front_last.form.is(JaForm::Conditional))
    {
        return Some(CutRefusal::FrontAuxIrrealis);
    }
    if semantic_class::has_untagged(&front_last.lemma, SemClass::NonexistenceAdjective)
        && (front_last.is(pos::ADJECTIVE) || front_last.is(pos::AUX_VERB))
        && (front_last.form.is(JaForm::Continuative)
            || front_last.form.is(JaForm::Conditional)
            || semantic_class::has_sym(first.surface.sym(), SemClass::OrphanToTteBaNaraSurface))
    {
        return Some(CutRefusal::NaiFrontContinuative);
    }
    if semantic_class::has_untagged(&front_last.lemma, SemClass::NonexistenceAdjective)
        && (front_last.is(pos::ADJECTIVE) || front_last.is(pos::AUX_VERB))
        && (first.surface.as_ref() == "ん"
            || first.is_da_aux()
            || (first.is_desu_aux() && first.surface.starts_with("でしょ")))
    {
        return Some(CutRefusal::NaiFrontCopula);
    }
    if front_last.form.is(JaForm::Conditional) && first.is(pos::ADJECTIVE) {
        return Some(CutRefusal::FrontConditionalAdjective);
    }
    (front_last.is(pos::AUX_VERB)
        && semantic_class::has_sym(front_last.surface.sym(), SemClass::OrphanDeshiMashiSurface)
        && first.is(pos::AUX_VERB))
    .then_some(CutRefusal::FrontDeshiMashiAux)
}

fn you_surface_cut_refusal(window: &CutWindow<'_>) -> Option<CutRefusal> {
    window
        .tail()
        .iter()
        .any(|t| semantic_class::has_sym(t.surface.sym(), SemClass::OrphanYouSurface))
        .then_some(CutRefusal::YouSurface)
}

fn final_particle_cut_refusal(line: Line, window: &CutWindow<'_>) -> Option<CutRefusal> {
    let tokens = window.tokens;
    for index in window.cut..window.end {
        if is_stretched_ne(line, index) {
            return Some(CutRefusal::StretchedNe);
        }
        let surface = tokens[index].surface.as_ref();
        if tokens[index].is(pos::FINAL_PARTICLE)
            && surface.starts_with('な')
            && tokens
                .get(index.wrapping_sub(1))
                .is_some_and(prohibitive_na_previous)
        {
            return Some(CutRefusal::ProhibitiveNa);
        }
        if surface == "ね"
            && tokens[index].is(pos::FINAL_PARTICLE)
            && tokens
                .get(index.wrapping_sub(1))
                .is_some_and(|previous| {
                    (previous.is(pos::VERB) || previous.is(pos::AUX_VERB)) && previous.form.is(JaForm::Irrealis)
                })
        {
            return Some(CutRefusal::NeAfterIrrealis);
        }
    }
    None
}

pub(super) fn general_tail_cut_starts(line: Line, segment: &Bunsetsu) -> Vec<CutCandidate> {
    let tokens = line.tokens();
    let end = segment.span.end;
    if segment.kind == BunsetsuKind::Nominal
        && segment.function.start > segment.span.start
        && segment.function.end == end
        && end - segment.function.start == 1
        && is_nominal_tte_host(&tokens[segment.function.start - 1])
        && tokens[segment.function.start].is_tte_surface_quote()
    {
        return vec![CutCandidate { cut: segment.function.start, refusal: None }];
    }
    let first_cut = segment.function.start + 1;
    if first_cut >= end || first_cut <= segment.span.start {
        return Vec::new();
    }
    (first_cut..end)
        .rev()
        .map(|cut| CutCandidate { cut, refusal: general_tail_cut_refusal(line, cut, end) })
        .collect()
}

fn prohibitive_na_previous(previous: &Token) -> bool {
    if previous.surface.ends_with(['ん', 'ン'])
        || (previous.is(pos::AUX_VERB)
            && semantic_class::has_exact_lemma(previous, SemClass::ZuNuLemma))
    {
        return true;
    }
    (previous.is(pos::VERB)
        || (previous.is(pos::AUX_VERB)
            && previous.has_voice_lemma()))
        && matches!(previous.form.function, JaForm::Terminal | JaForm::Adnominal | JaForm::Irrealis)
}

fn is_old_style_no(tokens: &[Token], index: usize, segment_start: usize) -> bool {
    let token = &tokens[index];
    if !token.is(pos::PARTICLE)
        || !semantic_class::has_sym(token.surface.sym(), SemClass::OrphanNoSurface)
    {
        return false;
    }
    let boundary = tokens
        .get(index + 1)
        .is_none_or(|next| next.is(pos::SUPPLEMENTARY_SYMBOL) || next.is(pos::FINAL_PARTICLE));
    if !(token.is(pos::FINAL_PARTICLE) || boundary) {
        return false;
    }
    let Some(previous) = index.checked_sub(1).and_then(|previous| tokens.get(previous)) else {
        return false;
    };
    if previous.is(pos::AUX_VERB) {
        if index - 1 <= segment_start {
            return false;
        }
        let listing = previous.surface.as_ref() == "だ"
            && (tokens.get(index + 1).is_some_and(|next| next.is(pos::COMMA))
                || [pos::VERB, pos::ADJECTIVE, pos::AUX_VERB].iter().any(|&class| tokens[index - 2].is(class))
                || tokens[..index - 1]
                    .windows(2)
                    .rev()
                    .take_while(|pair| !pair[0].is(pos::PERIOD))
                    .any(|pair| pair[0].is_surface(pos::AUX_VERB, "だ") && pair[1].surface.as_ref() == "の"));
        return !listing
            && semantic_class::has_sym(previous.surface.sym(), SemClass::OrphanDaDesuSurface);
    }
    previous.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(previous.surface.sym(), SemClass::OrphanKaraShiKedoSurface)
}

enum FinalParticleScan {
    Reject,
    Stop,
    Drop { dialect: bool },
}

fn is_dialect_final_drop(tokens: &[Token], index: usize) -> bool {
    let fact = |cond: OrphanFinalCond| dialect_drop_cond_holds(tokens, index, cond);
    let input = DialectFinalRowIn {
        token: tokens.get(index),
        prev: index.checked_sub(1).and_then(|previous| tokens.get(previous)),
        prev2: index.checked_sub(2).and_then(|before| tokens.get(before)),
        next: tokens.get(index + 1),
        when: fact_cell(&fact),
    };
    matches!(selected_out(DIALECT_FINAL_DROP_REF, &input), Some(Truth::Holds))
}

fn dialect_drop_cond_holds(tokens: &[Token], index: usize, cond: OrphanFinalCond) -> bool {
    let previous = index.checked_sub(1).and_then(|previous| tokens.get(previous));
    let before = index.checked_sub(2).and_then(|before| tokens.get(before));
    let terminal_or_adnominal =
        |token: &Token| token.form.is(JaForm::Terminal) || token.form.is(JaForm::Adnominal);
    match cond {
        OrphanFinalCond::NenPrevPredicate => previous.is_some_and(|p| {
            !p.form.is(JaForm::Irrealis)
                && !(p.is(pos::ADJECTIVE) && p.form.is(JaForm::Continuative))
        }),
        OrphanFinalCond::Prev2NotIrrealis => before.is_some_and(|b| !b.form.is(JaForm::Irrealis)),
        OrphanFinalCond::PrevTerminalOrAdnominal => previous.is_some_and(terminal_or_adnominal),
        OrphanFinalCond::PrevTaTerminalOrAdnominal => {
            previous.is_some_and(|p| p.is_ta_aux() && terminal_or_adnominal(p))
        }
        OrphanFinalCond::NextQuestionMark => {
            tokens.get(index + 1).is_some_and(Token::is_question_mark)
        }
        _ => false,
    }
}

fn is_stretched_ne_follow(line: Line, index: usize) -> bool {
    let stretched_next = |next: &str| next.starts_with(['え', 'ぇ', 'ェ', 'エ', 'ー']);
    let following = index + 1;
    line.tokens().get(following).is_some_and(|next| stretched_next(&next.surface))
        || line.original_get(following).is_some_and(|next| stretched_next(&next.token.surface))
}

fn is_final_particle_kept(line: Line, index: usize, surface: &str) -> bool {
    let tokens = line.tokens();
    let previous = index.checked_sub(1).and_then(|previous| tokens.get(previous));
    is_stretched_ne(line, index)
        || (surface == "ね" && is_stretched_ne_follow(line, index))
        || (surface == "ぞ"
            && previous.is_some_and(|p| {
                semantic_class::has_sym(p.surface.sym(), SemClass::OrphanDouDooSurface)
            }))
        || (surface == "ね"
            && previous.is_some_and(|p| {
                (p.is(pos::VERB) || p.is(pos::AUX_VERB)) && p.form.is(JaForm::Irrealis)
            }))
}

fn final_particle_scan(line: Line, segment: &Bunsetsu, index: usize) -> FinalParticleScan {
    let tokens = line.tokens();
    let Some(token) = tokens.get(index) else {
        return FinalParticleScan::Reject;
    };
    if is_old_style_no(tokens, index, segment.span.start) {
        return FinalParticleScan::Drop { dialect: true };
    }
    if !token.is(pos::FINAL_PARTICLE) {
        return FinalParticleScan::Stop;
    }
    let surface = token.surface.as_ref();
    if is_dialect_final_drop(tokens, index) {
        return FinalParticleScan::Drop { dialect: true };
    }
    if is_final_particle_kept(line, index, surface) {
        return FinalParticleScan::Reject;
    }
    if !token.is_droppable_final_particle() {
        return FinalParticleScan::Stop;
    }
    let after_shushi_verb = surface.starts_with('な')
        && index
            .checked_sub(1)
            .and_then(|previous| tokens.get(previous))
            .is_some_and(prohibitive_na_previous);
    if after_shushi_verb {
        return FinalParticleScan::Reject;
    }
    FinalParticleScan::Drop { dialect: false }
}

fn blocks_trailing_particle_start(
    line: Line,
    segment: &Bunsetsu,
    start: usize,
    dialect_dropped: bool,
) -> bool {
    let tokens = line.tokens();
    let fact = |cond: OrphanFinalCond| trailing_block_cond_holds(line, segment, start, cond);
    let input = TrailingBlockRowIn {
        prev: start.checked_sub(1).and_then(|at| tokens.get(at)),
        prev2: start.checked_sub(2).and_then(|at| tokens.get(at)),
        dialect: EnumIn::Value(truth(dialect_dropped)),
        when: fact_cell(&fact),
    };
    matches!(selected_out(TRAILING_PARTICLE_BLOCK_REF, &input), Some(Truth::Holds))
}

fn trailing_block_cond_holds(
    line: Line,
    segment: &Bunsetsu,
    start: usize,
    cond: OrphanFinalCond,
) -> bool {
    match cond {
        OrphanFinalCond::StretchedNeBeforeTail => {
            start.checked_sub(1).is_some_and(|before| is_stretched_ne(line, before))
        }
        OrphanFinalCond::NegatingPrefixBeforeTail => {
            line.tokens()[segment.span.start..start].iter().any(is_negating_prefix)
        }
        _ => false,
    }
}

fn is_negating_prefix(token: &Token) -> bool {
    token.is(pos::PREFIX) && semantic_class::has_exact_lemma(token, SemClass::NegatingPrefix)
}

pub(super) fn trailing_final_particle_start(line: Line, segment: &Bunsetsu) -> Option<usize> {
    let end = segment.span.end;
    let mut start = end;
    let mut dialect_dropped = false;
    while end - start < 3 && start > segment.function.start && start > segment.span.start + 1 {
        let index = start - 1;
        match final_particle_scan(line, segment, index) {
            FinalParticleScan::Reject => return None,
            FinalParticleScan::Stop => break,
            FinalParticleScan::Drop { dialect } => {
                dialect_dropped |= dialect;
                start = index;
            }
        }
    }
    if start == 0 || start >= end || start < segment.function.start || start <= segment.span.start {
        return None;
    }
    if blocks_trailing_particle_start(line, segment, start, dialect_dropped) {
        return None;
    }
    Some(start)
}

fn orphan_cause_no_ka(rest: &[Token], next: Option<&Token>, past: bool) -> Option<&'static str> {
    let fact = |cond: OrphanFinalCond| cause_no_ka_cond_holds(rest, next, cond);
    let input = OrphanCauseRowIn {
        no: rest.get(1),
        ka: rest.get(2),
        tail1: rest.get(3),
        tail2: rest.get(4),
        past: EnumIn::Value(truth(past)),
        when: fact_cell(&fact),
    };
    selected_word(ORPHAN_CAUSE_NO_KA_REF, &input)
}

fn cause_no_ka_cond_holds(rest: &[Token], next: Option<&Token>, cond: OrphanFinalCond) -> bool {
    match cond {
        OrphanFinalCond::OrphanNaAdnominal => rest.first().is_some_and(Token::is_plain_adnominal_da),
        OrphanFinalCond::ContinuesAfter => continues_after(next),
        OrphanFinalCond::NaFinalParticle => {
            rest.get(3).is_some_and(|t| {
                t.is_lemma(pos::FINAL_PARTICLE, "な") && !t.has_wave_dash()
            })
        }
        _ => false,
    }
}

fn orphan_bare_no_ka(more: &[Token], next: Option<&Token>, at_edge: bool) -> Option<&'static str> {
    let fact = |cond: OrphanFinalCond| bare_no_ka_cond_holds(next, cond);
    let input = OrphanBareRowIn {
        tail1: more.first(),
        tail2: more.get(1),
        tail3: more.get(2),
        at_edge: EnumIn::Value(truth(at_edge)),
        when: fact_cell(&fact),
    };
    selected_word(ORPHAN_BARE_NO_KA_REF, &input)
}

fn bare_no_ka_cond_holds(next: Option<&Token>, cond: OrphanFinalCond) -> bool {
    match cond {
        OrphanFinalCond::ContinuesAfter => continues_after(next),
        OrphanFinalCond::NextNotPunct => next.is_some_and(|t| !is_punctuation(t)),
        _ => false,
    }
}

fn continues_after(next: Option<&Token>) -> bool {
    next.is_some_and(|t| t.is(pos::COMMA) || !is_punctuation(t))
}

pub(super) fn orphan_nante_extra(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    next: &grammar::NextContext<'_>,
) -> Option<OrphanComma> {
    orphan_nante_after_clause(origins, tokens, segment, next.quote.nante_quote())
        .or_else(|| orphan_nante_koto_nai(origins, tokens, segment))
        .or_else(|| orphan_nante_koto(origins, tokens, segment))
        .or_else(|| orphan_nante_iu(origins, tokens, segment))
        .or_else(|| orphan_nante_after_stop(tokens, segment, next))
        .or_else(|| orphan_da_nante(origins, tokens, segment, next))
}

pub(super) fn orphan_nante_koto(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<OrphanComma> {
    if !is_lone_nante(tokens, segment, is_nante_surface)
        || !previous_mark_allows_nante(tokens, segment.span.start)
    {
        return None;
    }
    let koto = origins.skip_slots(tokens, segment.span.end);
    let koto_token = tokens.get(koto)?;
    if !(koto_token.is(pos::NOUN) && koto_token.lemma.as_ref() == "事") {
        return None;
    }
    let skipped = koto - segment.span.end;
    let after = tokens.get(koto + 1);
    if after.is_some_and(|t| t.is(pos::COMMA)) {
        return None;
    }
    let clause_end = tokens[koto + 1..]
        .iter()
        .position(is_punctuation)
        .map_or(tokens.len(), |p| koto + 1 + p);
    if tokens[koto + 1..clause_end].iter().any(|t| {
        semantic_class::has_sym(t.surface.sym(), SemClass::OrphanTaraBaNaraRebaSurface)
            || t.is_surface(pos::CONJUNCTIVE_PARTICLE, "と")
    }) {
        return None;
    }
    let has_wo = after.is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "を"));
    let verb = tokens.get(koto + 1 + usize::from(has_wo));
    let ends = |t: Option<&Token>| t.is_none_or(is_punctuation);
    let absorbed = |count: usize| skipped + count;
    if let Some(verb) = verb.filter(|t| t.is(pos::VERB)) {
        let said_verb = verb.mark.retag == Some(crate::token::RetagMark::SaidVerb);
        let text = if semantic_class::has_exact_lemma(verb, SemClass::OrphanNanteSayLemma)
            || (said_verb && verb.lemma.as_ref() == "為る")
        {
            "무슨 소리를"
        } else if semantic_class::has_exact_lemma(verb, SemClass::OrphanNanteDoLemma) {
            "무슨 짓을"
        } else {
            return None;
        };
        return Some(OrphanComma::WordAbsorbing(text, absorbed(1 + usize::from(has_wo))));
    }
    if has_wo && ends(verb) {
        return Some(OrphanComma::WordAbsorbing("무슨 짓을", absorbed(2)));
    }
    if after.is_some_and(|t| t.is_copula(CopulaForm::Plain)) && ends(tokens.get(koto + 2)) {
        return Some(OrphanComma::WordAbsorbing("이게 무슨 일이야", absorbed(2)));
    }
    let after_is_break = after.is_some() && is_break_mark_at(origins, tokens, koto + 1);
    (ends(after) && !after_is_break)
        .then_some(OrphanComma::WordAbsorbing("이게 무슨 일이야", absorbed(1)))
}

pub(super) fn orphan_da_nante(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    next: &grammar::NextContext<'_>,
) -> Option<OrphanComma> {
    let [da, nante] = bunsetsu::span_tokens(tokens, &segment.span) else {
        return None;
    };
    if !(da.is_copula(CopulaForm::Plain) && nante.is_nante_particle()) {
        return None;
    }
    let mark_index = segment.span.start.checked_sub(1)?;
    let mark = &tokens[mark_index];
    if !(mark.is(pos::COMMA) || is_break_mark_at(origins, tokens, mark_index)) {
        return None;
    }
    let after_comma = mark.is(pos::COMMA);
    let attach = |josa: &'static str| {
        if after_comma { OrphanComma::Word(josa) } else { OrphanComma::Josa(josa, josa) }
    };
    if next.quote.nante_quote_neg_thought() {
        return Some(attach("라고는"));
    }
    if next.quote.nante_quote() {
        return Some(attach("라고"));
    }
    None
}

pub(super) fn orphan_nante_koto_nai(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<OrphanComma> {
    if !is_lone_nante(tokens, segment, is_nante_token) {
        return None;
    }
    let slotted = origins.slotted_owned(tokens);
    let start = slotted.position(segment.span.start);
    if !previous_mark_allows_nante(&slotted.tokens, start)
        || !nante_host_ok(&slotted.tokens, start)
    {
        return None;
    }
    let koto = origins.skip_slots(tokens, segment.span.end);
    let (len, text) = nante_koto_nai(tokens, koto)?;
    Some(OrphanComma::WordAbsorbing(text, koto - segment.span.end + len))
}

pub(super) fn clause_end_before_marks(
    origins: Origins,
    tokens: &[Token],
    start: usize,
) -> Option<usize> {
    let mut at = start;
    while at > 0
        && (is_break_mark_at(origins, tokens, at - 1)
            || tokens[at - 1].is(pos::COMMA)
            || matches!(tokens[at - 1].surface.as_ref(), "・" | "." | "ー"))
    {
        at -= 1;
    }
    (at < start && at > 0).then_some(at)
}

fn first_token_of<'t>(tokens: &'t [Token], segment: &Bunsetsu) -> Option<&'t Token> {
    tokens.get(segment.span.start).filter(|_| !segment.span.is_empty())
}

fn opens_with_nante(tokens: &[Token], segment: &Bunsetsu) -> bool {
    first_token_of(tokens, segment).is_some_and(|first| first.is_nante_particle())
}

fn opens_with_nante_like(tokens: &[Token], segment: &Bunsetsu) -> bool {
    first_token_of(tokens, segment).is_some_and(|first| {
        first.is_nante_particle()
            || (first.is(pos::ADVERBIAL_PARTICLE)
                && semantic_class::has_sym(first.surface.sym(), SemClass::TailNanteNanka))
            || first.is_da_aux()
    })
}

fn is_ka_kana_particle(token: &Token) -> bool {
    token.is(pos::PARTICLE)
        && semantic_class::has_sym(token.surface.sym(), SemClass::OrphanKaKanaSurface)
}

fn is_ka_na_final(last: &Token, before: Option<&Token>) -> bool {
    last.is(pos::FINAL_PARTICLE)
        && last.lemma.as_ref() == "な"
        && before.is_some_and(|p| p.is_surface(pos::FINAL_PARTICLE, "か"))
}

fn nante_wonder_tail(last: &Token, before: Option<&Token>) -> bool {
    is_ka_kana_particle(last)
        || (last.is_surface(pos::BINDING_PARTICLE, "も")
            && before.is_some_and(|p| p.is_surface(pos::ADVERBIAL_PARTICLE, "か")))
        || is_ka_na_final(last, before)
        || last.is_full_conjecture_volitional()
}

fn tte_wonder_tail(last: &Token, before: Option<&Token>) -> bool {
    is_ka_kana_particle(last)
        || (last.is_surface(pos::BINDING_PARTICLE, "も")
            && before.is_some_and(|p| p.is(pos::PARTICLE) && p.surface.as_ref() == "か"))
        || is_ka_na_final(last, before)
        || (last.is(pos::FINAL_PARTICLE)
            && last.lemma.as_ref() == "ね"
            && before.is_some_and(|p| p.is_surface(pos::FINAL_PARTICLE, "よ")))
        || last.is_full_conjecture_volitional()
}

struct AfterClauseNante<'a> {
    tokens: &'a [Token],
    span: &'a [Token],
    mark: &'a Token,
    mark_is_break: bool,
    last: &'a Token,
    before_last: Option<&'a Token>,
    next: Option<&'a Token>,
    next_is_punctuation: bool,
    end: usize,
    nante_quote_next: bool,
}

impl AfterClauseNante<'_> {
    fn quotes_noun_before_break_mark(&self) -> bool {
        let (next, last) = (self.next, self.last);
        self.span.len() == 1
            && self.mark_is_break
            && !is_tilde_run(&self.mark.surface)
            && (last.is(pos::NOUN) || last.is(pos::PRONOUN) || last.is(pos::ADJECTIVAL_NOUN))
            && !last.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            && !(next.is_some_and(|n| n.is(pos::VERB) && n.lemma.as_ref() == "言う")
                && self.tokens[self.end + 1..self.tokens.len().min(self.end + 5)].iter().any(|t| {
                    semantic_class::has_sym(t.surface.sym(), SemClass::OrphanTaraBaKaSurface)
                }))
    }

    fn comma_follow_ok(&self) -> bool {
        !self.next.is_some_and(|n| n.is(pos::COMMA))
            || self.tokens.get(self.end + 1).is_some_and(|after| {
                after.is(pos::INTERJECTION)
                    || after.is(pos::PARTICLE)
                    || semantic_class::starts_with_class(
                        after.surface.as_ref(),
                        SemClass::OrphanDemonstrativePrefix,
                    )
            })
    }

    fn noun_or_case_before_comma(&self) -> Option<OrphanComma> {
        let last = self.last;
        if last.is_noun_or_pronoun() && !last.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        {
            return Some(OrphanComma::Copula("이라니", "라니"));
        }
        last.is(pos::CASE_PARTICLE).then_some(OrphanComma::Word("라니"))
    }

    fn after_unfinished_clause(&self) -> Option<OrphanComma> {
        if self.quotes_noun_before_break_mark() {
            if self.nante_quote_next {
                return Some(OrphanComma::Josa("이라고", "라고"));
            }
            if self.next_is_punctuation {
                return Some(OrphanComma::Josa("이라니", "라니"));
            }
        }
        if self.span.len() == 1
            && self.mark.is(pos::COMMA)
            && self.next_is_punctuation
            && self.comma_follow_ok()
        {
            return self.noun_or_case_before_comma();
        }
        None
    }

    fn is_joke_tail(&self) -> bool {
        self.span.len() >= 2
            && self.span[1..].iter().all(|t| {
                t.is_surface(pos::FINAL_PARTICLE, "ね")
                    || t.is(pos::FINAL_PARTICLE) && t.lemma.as_ref() == "な"
            })
    }

    fn thought_follows(&self) -> bool {
        self.next.is_some_and(|n| {
            n.is(pos::VERB) && semantic_class::has_sym(n.lemma.sym(), SemClass::ThinkFollowFeel)
        })
    }

    fn exclaims_after_adjectival(&self) -> bool {
        let (last, before) = (self.last, self.before_last);
        (self.thought_follows() || self.next_is_punctuation)
            && last.is(pos::FINAL_PARTICLE)
            && semantic_class::has_exact_lemma(last, SemClass::FinalNeNa)
            && before.is_some_and(|p| {
                p.is(pos::ADJECTIVE)
                    || p.is(pos::AUX_VERB)
                    || (p.is(pos::VERB) && !p.form.is(JaForm::Terminal))
            })
    }

    fn wonders_aloud(&self) -> bool {
        let wonder_tail = nante_wonder_tail(self.last, self.before_last);
        (wonder_tail && (self.next_is_punctuation || self.thought_follows()))
            || self.exclaims_after_adjectival()
    }

    fn after_finished_clause(&self) -> Option<OrphanComma> {
        if self.is_joke_tail() {
            return self.next_is_punctuation.then_some(OrphanComma::Word("라는 건 농담이야"));
        }
        if self.span.len() != 1 {
            return None;
        }
        if self.wonders_aloud() {
            return Some(OrphanComma::Word("하고"));
        }
        let wave = is_tilde_run(&self.mark.surface);
        let after_comma = self.mark.is(pos::COMMA);
        let attach = |josa: &'static str| {
            if after_comma { OrphanComma::Word(josa) } else { OrphanComma::Josa(josa, josa) }
        };
        if self.nante_quote_next {
            return Some(attach("라고"));
        }
        if self.next_is_punctuation {
            return Some(attach(if wave { "라고" } else { "라니" }));
        }
        None
    }
}

pub(super) fn orphan_nante_after_clause(
    compact_origins: Origins,
    compact_tokens: &[Token],
    compact_segment: &Bunsetsu,
    nante_quote_next: bool,
) -> Option<OrphanComma> {
    if !opens_with_nante(compact_tokens, compact_segment) {
        return None;
    }
    let slotted = compact_origins.slotted_owned(compact_tokens);
    let origins = compact_origins.over_slotted(&slotted);
    let (tokens, segment) = (&slotted.tokens[..], &slotted.segment(compact_segment));
    let start = segment.span.start;
    let end = segment.span.end;
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    let first = span.first()?;
    if !first.is_nante_particle() {
        return None;
    }
    let mark_index = start.checked_sub(1)?;
    let mark = &tokens[mark_index];
    let mark_is_break = is_break_mark_at(origins, tokens, mark_index);
    if !(mark.is(pos::COMMA) || mark_is_break) {
        return None;
    }
    let at = clause_end_before_marks(origins, tokens, start)?;
    let site = AfterClauseNante {
        tokens,
        span,
        mark,
        mark_is_break,
        last: &tokens[at - 1],
        before_last: at.checked_sub(2).map(|i| &tokens[i]),
        next: tokens.get(end),
        next_is_punctuation: tokens.get(end).is_none_or(is_punctuation),
        end,
        nante_quote_next,
    };
    if is_clause_final_at(tokens, at - 1) {
        site.after_finished_clause()
    } else {
        site.after_unfinished_clause()
    }
}

fn is_nante_token(token: &Token) -> bool {
    token.is_nante_particle()
}

fn is_nante_surface(token: &Token) -> bool {
    token.is_surface(pos::ADVERBIAL_PARTICLE, "なんて")
}

fn is_lone_nante(tokens: &[Token], segment: &Bunsetsu, is_nante: fn(&Token) -> bool) -> bool {
    matches!(bunsetsu::span_tokens(tokens, &segment.span), [nante] if is_nante(nante))
}

fn is_na_tail_token(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE)
        && semantic_class::has_sym(token.surface.sym(), SemClass::NaVariantSurface)
}

fn is_how_nante_after_no_ni(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let start = segment.span.start;
    if start >= 2
        && tokens[start - 1].is_surface(pos::CASE_PARTICLE, "に")
        && tokens[start - 2].is_lemma(pos::NOMINALIZING_PARTICLE, "の")
        && let [nante] = bunsetsu::span_tokens(tokens, &segment.span)
        && is_nante_surface(nante)
        && tokens.get(segment.span.end).is_some_and(|next| {
            next.is(pos::ADJECTIVE) || next.is(pos::ADJECTIVAL_NOUN) || next.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        })
    {
        return true;
    }
    false
}

fn previous_mark_allows_nante(tokens: &[Token], start: usize) -> bool {
    start.checked_sub(1).is_none_or(|index| is_non_closing_punct(&tokens[index]))
}

struct NanteSite<'a> {
    origins: Origins<'a>,
    tokens: &'a [Token],
    segment: &'a Bunsetsu,
    next_kind: Option<BunsetsuKind>,
    previous: Option<&'a Token>,
    start: usize,
    ellipsis: bool,
    after_comma: bool,
    after_period_or_dashes: bool,
    next: Option<&'a Token>,
    next_is_comma_or_period: bool,
    before_previous: Option<&'a Token>,
}

impl<'a> NanteSite<'a> {
    fn new(
        origins: Origins<'a>,
        tokens: &'a [Token],
        segment: &'a Bunsetsu,
        next_kind: Option<BunsetsuKind>,
    ) -> Self {
        let neighbours = Neighbours::around(tokens, &segment.span);
        let (start, previous, next) = (segment.span.start, neighbours.previous, neighbours.next);
        let ellipsis = previous
            .is_some_and(|previous| is_ellipsis_or_leader_surface(&previous.surface))
            || neighbours.after_two_dots();
        let after_period_or_dashes = previous
            .is_none_or(|previous| previous.is(pos::PERIOD) && !ellipsis)
            || (0..start).all(|at| {
                let dash = tokens[at].surface.chars().all(|c| "―—─".contains(c));
                is_break_mark_at(origins, tokens, at) && dash
            });
        Self {
            origins,
            tokens,
            segment,
            next_kind,
            previous,
            start,
            ellipsis,
            after_comma: neighbours.after_comma(),
            after_period_or_dashes,
            next,
            next_is_comma_or_period: next
                .is_none_or(|next| next.is(pos::COMMA) || next.is(pos::PERIOD)),
            before_previous: neighbours.before_previous,
        }
    }

    fn after_mark(&self) -> bool {
        self.after_comma || self.ellipsis
    }

    fn clause_end_word(&self) -> Option<&Token> {
        clause_end_before_marks(self.origins, self.tokens, self.start).map(|at| &self.tokens[at - 1])
    }

    fn is_sentence_start_nanka(&self, nanka: &Token) -> bool {
        nanka.is_surface(pos::ADVERBIAL_PARTICLE, "なんか")
            && self.after_period_or_dashes
            && self.next.is_some_and(|next| next.is(pos::COMMA))
    }

    fn nante_asks_what(&self) -> Option<&'static str> {
        let tokens = self.tokens;
        let ask_content = tokens.get(self.segment.span.end..).unwrap_or(&[]);
        let say_verb = ask_content.first().is_some_and(|t| t.is_say_verb());
        let after_filler = self.after_mark()
            && self.clause_end_word().is_some_and(|word| word.is(pos::INTERJECTION));
        if grammar::predicate_chain::nante_ask_verb_content(ask_content)
            && (say_verb || self.after_period_or_dashes || after_filler)
        {
            return Some("뭐라고");
        }
        if self.after_comma
            && self.before_previous.is_some_and(|time| {
                grammar::predicate_chain::is_nante_time_word(time)
                    && time.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            })
            && self.next.is_none_or(|next| next.is(pos::SUPPLEMENTARY_SYMBOL))
        {
            return Some("뭐라고");
        }
        None
    }

    fn nante_after_dash(&self) -> Option<&'static str> {
        (self.previous.is_some_and(|p| p.surface.as_ref() == "ー")
            && self.before_previous.is_some_and(|before| {
                !before.is(pos::INTERJECTION) && !before.is(pos::PARTICLE)
            })
            && self.next_kind == Some(BunsetsuKind::Predicate))
        .then_some("따위")
    }

    fn after_interjection(&self) -> bool {
        self.after_mark()
            && self.clause_end_word().is_some_and(|word| {
                word.is(pos::INTERJECTION)
                    && word.surface.chars().all(|c| "あうえふへはひほくすっッ".contains(c))
                    && word.surface.chars().filter(|c| "ふへはひほ".contains(*c)).count() >= 2
            })
    }

    fn nante_exclaim(&self) -> Option<&'static str> {
        let (origins, tokens, start) = (self.origins, self.tokens, self.start);
        let previous_is_break = start > 0 && is_break_mark_at(origins, tokens, start - 1);
        let quote_clause_before = (self.after_mark() || previous_is_break)
            && self.clause_end_word().is_some_and(|word| {
                word.is(pos::VERB)
                    || word.is(pos::AUX_VERB)
                    || word.is(pos::CONJUNCTIVE_PARTICLE)
                    || word.is_question_or_exclaim_mark()
            });
        let exclaim_follows = nante_exclaim_follows(origins, tokens, self.segment.span.end);
        if self.after_interjection() || quote_clause_before || !exclaim_follows {
            return None;
        }
        let thought_in_clause = tokens[self.segment.span.end..]
            .iter()
            .take_while(|t| !is_punctuation(t))
            .any(|t| t.is(pos::VERB) && semantic_class::has_sym(t.lemma.sym(), SemClass::ThinkVerbClause));
        Some(if thought_in_clause { "라고" } else { "어쩜 이렇게" })
    }

    fn nante_before_predicate_or_nominal(&self) -> Option<&'static str> {
        if !self.after_mark() {
            return None;
        }
        match self.next_kind {
            Some(BunsetsuKind::Predicate) => Some("하고"),
            Some(BunsetsuKind::Nominal) => Some("라는"),
            _ => None,
        }
    }

    fn nante_joke(&self, nante: &Token) -> Option<&'static str> {
        let (origins, tokens, start) = (self.origins, self.tokens, self.start);
        let drawn_out_joke = nante.surface.contains('ー')
            && (0..start).all(|at| is_break_mark_at(origins, tokens, at));
        ((self.after_period_or_dashes || self.after_interjection() || drawn_out_joke) && self.next_is_comma_or_period)
            .then_some("농담이야")
    }

    fn single_nante(&self, nante: &Token) -> Option<&'static str> {
        self.nante_asks_what()
            .or_else(|| self.nante_after_dash())
            .or_else(|| self.nante_exclaim())
            .or_else(|| self.nante_before_predicate_or_nominal())
            .or_else(|| self.nante_joke(nante))
    }

    fn is_repeated_nante_joke(&self, span: &[Token]) -> bool {
        let [first, rest @ ..] = span else {
            return false;
        };
        is_nante_token(first)
            && !rest.is_empty()
            && rest.iter().all(|token| {
                is_nante_token(token) || token.is_surface(pos::FINAL_PARTICLE, "ね") || is_na_tail_token(token)
            })
            && (self.after_period_or_dashes
                || (self.after_mark()
                    && !clause_end_before_marks(self.origins, self.tokens, self.start)
                        .is_some_and(|at| is_clause_final_at(self.tokens, at - 1))))
            && self.next_is_comma_or_period
    }

    fn translate(&self) -> Option<&'static str> {
        let span = bunsetsu::span_tokens(self.tokens, &self.segment.span);
        match span {
            [nanka] if self.is_sentence_start_nanka(nanka) => Some("왠지"),
            [nante] if is_nante_token(nante) => self.single_nante(nante),
            _ if self.is_repeated_nante_joke(span) => Some("농담이야"),
            [da, nante]
                if da.is_copula(CopulaForm::Plain)
                    && is_nante_token(nante)
                    && (self.after_comma || self.after_period_or_dashes || self.ellipsis) =>
            {
                Some("라니")
            }
            _ => None,
        }
    }
}

pub(super) fn orphan_nante_translation(
    compact_origins: Origins,
    compact_tokens: &[Token],
    compact_segment: &Bunsetsu,
    next_kind: Option<BunsetsuKind>,
) -> Option<&'static str> {
    if !opens_with_nante_like(compact_tokens, compact_segment) {
        return None;
    }
    let slotted = compact_origins.slotted_owned(compact_tokens);
    let origins = compact_origins.over_slotted(&slotted);
    let (tokens, segment) = (&slotted.tokens[..], &slotted.segment(compact_segment));
    if is_how_nante_after_no_ni(tokens, segment) {
        return Some("어쩜 이렇게");
    }
    if !previous_mark_allows_nante(tokens, segment.span.start) {
        return None;
    }
    NanteSite::new(origins, tokens, segment, next_kind).translate()
}

pub(super) fn orphan_nante_after_stop(
    tokens: &[Token],
    segment: &Bunsetsu,
    next: &grammar::NextContext<'_>,
) -> Option<OrphanComma> {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    let first = span.first()?;
    if !first.is_nante_particle() {
        return None;
    }
    let mark = segment.span.start.checked_sub(1).map(|i| &tokens[i])?;
    let stop_mark = is_non_closing_punct(mark)
        && mark.surface.chars().all(|c| matches!(c, '?' | '!' | '。' | '―' | '—' | '─'));
    if !stop_mark {
        return None;
    }
    let end = segment.span.end;
    let following = tokens.get(end);
    let next_is_non_opening_break =
        following.is_none_or(|t| is_punctuation(t) && !is_opening_punctuation(&t.surface));
    let joke_tail = span.len() == 1 && first.surface.contains('ー')
        || (span.len() >= 2
            && span[1..].iter().all(|t| {
                t.is(pos::FINAL_PARTICLE)
                    && semantic_class::has_sym(t.surface.sym(), SemClass::FinalNeNa)
            }));
    if joke_tail {
        return next_is_non_opening_break.then_some(OrphanComma::Word("농담이야"));
    }
    if span.len() != 1 {
        return None;
    }
    if next.quote.nante_quote() && next.content_first_token.is_some_and(grammar::predicate_chain::nante_thought_verb) {
        return Some(OrphanComma::Word(if next.quote.nante_quote_neg_thought() { "라고는" } else { "라고" }));
    }
    let noun = following.filter(|t| {
        t.is(pos::NOUN)
            && semantic_class::has_sym(t.surface.sym(), SemClass::OrphanNanteNounSurface)
    });
    noun.map(|_| OrphanComma::Word("라는"))
}

fn nante_exclaim_follows(origins: Origins, tokens: &[Token], from: usize) -> bool {
    let mut at = origins.skip_slots(tokens, from);
    let skipped_comma = tokens.get(at).is_some_and(|t| t.is(pos::COMMA));
    if skipped_comma {
        at += 1;
    }
    if tokens.get(at).is_some_and(|t| {
        t.is(pos::PREFIX)
            && semantic_class::has_sym(t.surface.sym(), SemClass::HonorificPrefixSurface)
    }) {
        at += 1;
    }
    let Some(token) = tokens.get(at) else {
        return false;
    };
    let copula_next = tokens.get(at + 1).is_some_and(|t| {
        t.is(pos::AUX_VERB)
            && semantic_class::has_sym(t.surface.sym(), SemClass::NaDaSurface)
    });
    if token.surface.ends_with("んな") {
        return false;
    }
    (token.is(pos::ADJECTIVE) && !(skipped_comma && token.form.is(JaForm::Continuative)))
        || (token.is(pos::ADJECTIVAL_NOUN) && !tokens.get(at + 1).is_some_and(|t| t.is(pos::NOUN)))
        || (token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) && copula_next)
        || (token.is(pos::NOUN) && tokens.get(at + 1).is_some_and(|t| t.surface.as_ref() == "的"))
}

pub(super) fn orphan_nante_iu(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<OrphanComma> {
    if !is_lone_nante(tokens, segment, is_nante_surface)
        || !previous_mark_allows_nante(tokens, segment.span.start)
    {
        return None;
    }
    let end = segment.span.end;
    let iu = tokens.get(end)?;
    if !(iu.is_say_verb()
        && (iu.form.is(JaForm::Terminal) || iu.form.is(JaForm::Adnominal)))
    {
        return None;
    }
    let tail = tokens.get(end + 1)?;
    let after = tokens.get(end + 2);
    let breaks = after
        .is_some_and(|t| t.is(pos::COMMA) || is_break_mark_at(origins, tokens, end + 2));
    let ok = (tail.is_surface(pos::ADVERBIAL_PARTICLE, "か") || tail.is_surface(pos::FINAL_PARTICLE, "か"))
        && (breaks || after.is_none_or(|t| !is_punctuation(t) && !t.is(pos::PARTICLE) && !t.is(pos::AUX_VERB)))
        || (tail.surface.as_ref() == "の" && tail.is(pos::PARTICLE) && breaks);
    ok.then_some(OrphanComma::WordAbsorbing("뭐랄까", 2))
}

pub(super) fn is_tte_host_mark(token: &Token) -> bool {
    is_break_mark_token(token)
        || (token.is(pos::SUPPLEMENTARY_SYMBOL)
            && !token.is_vacant()
            && is_vowel_stretch_run(&token.surface))
}

pub(super) fn is_break_mark_at(origins: Origins, tokens: &[Token], index: usize) -> bool {
    !origins.token_cue(tokens, index, TokenCue::Vacant) && is_break_mark_token(&tokens[index])
}

pub(super) fn is_tte_host_mark_at(origins: Origins, tokens: &[Token], index: usize) -> bool {
    !origins.token_cue(tokens, index, TokenCue::Vacant) && is_tte_host_mark(&tokens[index])
}

pub(super) fn tte_after_break_mark(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    next_kind: Option<BunsetsuKind>,
    previous: &Token,
) -> Option<OrphanComma> {
    let end = segment.span.end;
    let wave = is_tilde_or_vowel_stretch_run(&previous.surface);
    let break_josa = if wave { "라고" } else { "라니" };
    let wonder_tail = wonder_tail_before_tte(origins, tokens, segment.span.start);
    let Some(next) = tokens.get(end) else {
        return Some(tte_at_break(wonder_tail, false, break_josa));
    };
    if is_punctuation(next) {
        let quoted_later = next.is(pos::COMMA) && sentence_ends_in_quote_verb(&tokens[end + 1..]);
        return Some(tte_at_break(wonder_tail, quoted_later, break_josa));
    }
    if next.is_say_verb()
        && next.form.is(JaForm::Adnominal)
        && tokens.get(end + 1).is_some_and(|named| {
            named.is(pos::NOUN) || named.is(pos::COMMA)
        })
    {
        return Some(OrphanComma::JosaAbsorbingIu("라는", "라는"));
    }
    tte_before_phrase(next, next_kind?, wave, break_josa)
}

fn wonder_tail_before_tte(origins: Origins, tokens: &[Token], tte_at: usize) -> bool {
    let mut at = tte_at;
    while at > 0 && is_tte_host_mark_at(origins, tokens, at - 1) {
        at -= 1;
    }
    let last = at.checked_sub(1).map(|i| &tokens[i]);
    let before = at.checked_sub(2).map(|i| &tokens[i]);
    last.is_some_and(|last| tte_wonder_tail(last, before))
}

fn sentence_ends_in_quote_verb(rest: &[Token]) -> bool {
    rest.iter()
        .take_while(|t| !t.is(pos::PERIOD) && !t.is_question_or_exclaim_mark())
        .filter(|t| t.is(pos::VERB) && !t.is(pos::VERB_NON_INDEPENDENT))
        .last()
        .is_some_and(|t| semantic_class::has_sym(t.lemma.sym(), SemClass::QuoteVerbOrphan))
}

fn tte_at_break(wonder_tail: bool, quoted_later: bool, break_josa: &'static str) -> OrphanComma {
    if wonder_tail && !quoted_later {
        return OrphanComma::Word("하고");
    }
    let josa = if quoted_later { "라고" } else { break_josa };
    OrphanComma::Josa(josa, josa)
}

fn tte_before_phrase(
    next: &Token,
    next_kind: BunsetsuKind,
    wave: bool,
    break_josa: &'static str,
) -> Option<OrphanComma> {
    let break_reading = OrphanComma::Josa(break_josa, break_josa);
    match next_kind {
        BunsetsuKind::Predicate => Some(tte_before_predicate(next, wave, break_josa)),
        BunsetsuKind::Nominal if next.is(pos::PRONOUN) => Some(break_reading),
        BunsetsuKind::Nominal if next.is(pos::NOUN) => {
            let josa = if is_quote_modified_noun(next) { "라는" } else { break_josa };
            Some(OrphanComma::Josa(josa, josa))
        }
        BunsetsuKind::Independent | BunsetsuKind::Adverbial => Some(break_reading),
        _ => None,
    }
}

fn tte_before_predicate(next: &Token, wave: bool, break_josa: &'static str) -> OrphanComma {
    if next.is(pos::VERB) && grammar::predicate_chain::takes_tte_quote(next) {
        OrphanComma::quote_josa()
    } else if !wave {
        OrphanComma::Josa(break_josa, break_josa)
    } else if next.is(pos::ADJECTIVE) {
        OrphanComma::Josa("라는 건", "라는 건")
    } else {
        OrphanComma::Word("하고")
    }
}

pub(super) fn is_quote_modified_noun(next: &Token) -> bool {
    semantic_class::has_exact_lemma(next, SemClass::OrphanQuoteModifiedNoun)
        || semantic_class::has_sym(next.surface.sym(), SemClass::OrphanQuoteModifiedNoun)
        || semantic_class::has_exact_lemma(next, SemClass::OrphanFaceNoun)
}
