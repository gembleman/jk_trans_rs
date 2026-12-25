use std::cell::{Cell, OnceCell};
use std::sync::OnceLock;
use std::ops::Range;

use jk_trans_rules_ir::generate_schema::{
    DeMoHeadCond, DeMoHeadKind, DeMoShape, EnumKind, TameReading, TameRoleCond,
};

use jk_trans_rules_ir::lexicon_rules::CollocCondSet;
use crate::conjugate::StemFocus;
use crate::case_frame::{
    GenitiveDrop, GenitiveDropCond, GenitivePair, GenitivePairCond, KotoHeadCond, KotoRoleCond, KotoWord,
    KotoWordSlot, LexemeClasses, LexemeInput,
};
pub use crate::case_frame::{KotoHead, KotoOutcome};
pub use jk_trans_rules_ir::generate_schema::{DeMoRole, TameRole};
use crate::effects;
use crate::noun_class::NounClass;
use crate::verb_transitivity::{Transitivity, transitivity_of_verb};
use crate::transfer::pattern_trace;
use crate::token::{
    GenitiveMark, HouComparison, HouCopulaSettle, HouPersonEvidence, HouSense, HouSettled, pos,
};
use crate::transfer::bunsetsu::sahen_host_transitivity;
use crate::transfer::construction::{ConstructionOp, Demonstrative};
use crate::transfer::kakari::{KakariTree, Level, Link};
use crate::transfer::line_facts::LineFacts;
use crate::transfer::normalize::NormalizedDocument;
use crate::transfer::token_origins::GrammarTokens;
use super::*;
use super::memo_site::{MemoSite, cond_slots};
use super::predicate_chain::head_nominal::{FollowRun, gi_head_row, noun_head_row};
use super::predicate_chain::segment_negated;
use super::predicate_chain::voice::negated_ability_is_marked;
use crate::transfer::grammar::{NextContext, is_interrogative_word};
use crate::transfer::idiom_value::{Idiom, KeyKind, idiom_value};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeMoHead {
    Even { existential_noun: bool },
    Fixed,
    Demonstrative,
    Other,
}

impl DeMoHead {
    pub fn is_choice_eligible(self) -> bool {
        matches!(self, Self::Even { .. } | Self::Fixed)
    }
}

pub fn is_de_sura(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    bunsetsu.kind == BunsetsuKind::Nominal
        && matches!(
            bunsetsu.function(tokens),
            [de, sura]
                if de.is_de_copula_or_case()
                    && sura.is_lemma(pos::ADVERBIAL_PARTICLE, "すら")
        )
}

struct DeMoTail {
    shape: DeMoShape,
    has_lead: bool,
}

fn closing_bracket_host<'a>(tokens: &'a [Token], bunsetsu: &Bunsetsu) -> Option<&'a Token> {
    let is_orphan =
        bunsetsu.kind == BunsetsuKind::Independent && bunsetsu.rule_id == SegRule::OrphanFunction;
    let closer = tokens.get(bunsetsu.span.start.checked_sub(1)?)?;
    (is_orphan && closer.is(pos::BRACKET_CLOSE)).then_some(closer)
}

fn bracket_host_view(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<Bunsetsu> {
    closing_bracket_host(tokens, bunsetsu)?;
    let start = bunsetsu.span.start;
    Some(Bunsetsu {
        span: bunsetsu.span.clone(),
        content: NormalizedSpan::new(start, start),
        function: bunsetsu.span.clone(),
        kind: bunsetsu.kind,
        content_kind: bunsetsu.content_kind,
        rule_id: bunsetsu.rule_id,
        merged_from: None,
        construction: None,
        frame_match: None,
        absorbs: None,
        accepted: None,
    })
}

fn de_mo_host_head<'a>(tokens: &'a [Token], bunsetsu: &Bunsetsu) -> Option<&'a Token> {
    bunsetsu.content(tokens).last().or_else(|| closing_bracket_host(tokens, bunsetsu))
}

fn bracket_depth(token: &Token) -> isize {
    if token.is(pos::BRACKET_CLOSE) {
        1
    } else if token.is(pos::BRACKET_OPEN) {
        -1
    } else {
        0
    }
}

pub fn closing_bracket_host_opener(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<usize> {
    closing_bracket_host(tokens, bunsetsu)?;
    closing_bracket_opener(tokens, bunsetsu.span.start - 1)
}

pub fn closing_bracket_opener(tokens: &[Token], closer: usize) -> Option<usize> {
    let mut depth = 0;
    (0..=closer).rev().find(|&at| {
        depth += bracket_depth(&tokens[at]);
        depth == 0
    })
}

fn de_mo_tail(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<DeMoTail> {
    let shape = match bunsetsu.kind {
        BunsetsuKind::Nominal => DeMoShape::NominalMo,
        BunsetsuKind::Adverbial => DeMoShape::AdverbialMo,
        _ if closing_bracket_host(tokens, bunsetsu).is_some() => DeMoShape::NominalMo,
        _ => return None,
    };
    let function = bunsetsu.function(tokens);
    let mut spoken = function.iter().rev().filter(|token| !token.is(pos::WHITESPACE));
    let (mo, de) = (spoken.next()?, spoken.next()?);
    if !de.is_de_copula_or_case() || !mo.is_surface(pos::BINDING_PARTICLE, "も") {
        return None;
    }
    let has_lead = spoken.next().is_some();
    let nominal_only = !has_lead || matches!(shape, DeMoShape::NominalMo);
    nominal_only.then_some(DeMoTail { shape, has_lead })
}

fn de_mo_has_lead(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    de_mo_tail(tokens, bunsetsu).is_some_and(|tail| tail.has_lead)
}

pub fn de_mo_head(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<DeMoHead> {
    let host = bracket_host_view(tokens, bunsetsu);
    let bunsetsu = host.as_ref().unwrap_or(bunsetsu);
    let function = de_mo_shape(tokens, bunsetsu)?;
    let head = de_mo_host_head(tokens, bunsetsu)?;
    let holds = |cond: DeMoHeadCond| de_mo_head_holds(tokens, bunsetsu, head, cond);
    Some(de_mo_head_of(case_frame::lookup_de_mo_head(function, head, holds)?))
}

pub fn is_de_mo_pair(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let host = bracket_host_view(tokens, bunsetsu);
    let bunsetsu = host.as_ref().unwrap_or(bunsetsu);
    de_mo_tail(tokens, bunsetsu).is_some() && de_mo_host_head(tokens, bunsetsu).is_some()
}

fn de_mo_head_or_other(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<DeMoHead> {
    de_mo_head(tokens, bunsetsu)
        .or_else(|| is_de_mo_pair(tokens, bunsetsu).then_some(DeMoHead::Other))
}

fn de_mo_shape(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<DeMoShape> {
    if is_de_sura(tokens, bunsetsu) {
        return Some(DeMoShape::NominalSura);
    }
    de_mo_tail(tokens, bunsetsu).filter(|tail| !tail.has_lead).map(|tail| tail.shape)
}

fn de_mo_head_holds(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    cond: DeMoHeadCond,
) -> bool {
    let surface = head.surface.as_ref();
    match cond {
        DeMoHeadCond::SingleContent => bunsetsu.content(tokens).len() == 1,
        DeMoHeadCond::SooKooAaSurface => {
            semantic_class::has_sym(head.surface.sym(), SemClass::SooKooAaAdverb)
        }
        DeMoHeadCond::PersonalHead => is_personal(head),
        DeMoHeadCond::PersonalPronounHead => is_personal_pronoun(head),
        DeMoHeadCond::WakeNoun => head.is_lemma(pos::NOUN, "訳"),
        DeMoHeadCond::AlsoAtPlace => {
            let de_index = bunsetsu.span.start + bunsetsu.content(tokens).len();
            is_also_at_place(tokens, de_index, head)
        }
        DeMoHeadCond::SeasonDaypart => semantic_class::has(surface, SemClass::SeasonDaypartWord),
        DeMoHeadCond::KotoMonoSurface => semantic_class::has(surface, SemClass::KotoMonoSurface),
    }
}

fn de_mo_head_of(kind: DeMoHeadKind) -> DeMoHead {
    match kind {
        DeMoHeadKind::Even => DeMoHead::Even { existential_noun: false },
        DeMoHeadKind::EvenExistential => DeMoHead::Even { existential_noun: true },
        DeMoHeadKind::Fixed => DeMoHead::Fixed,
        DeMoHeadKind::Demonstrative => DeMoHead::Demonstrative,
        DeMoHeadKind::Other => DeMoHead::Other,
    }
}

pub fn demonstrative_de_mo_negative(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
) -> Option<NominalChainMatch> {
    if de_mo_head(tokens, bunsetsu)? != DeMoHead::Demonstrative {
        return None;
    }
    let surface = bunsetsu.content(tokens).last()?.surface.as_ref();
    let korean = idiom_value(Idiom::DemonstrativeDeMo, KeyKind::Surface, surface)?.korean;
    Some(NominalChainMatch::fixed(korean, "lex.demonstrative_de_mo_negative"))
}

fn continues_after_ne(next: &Token) -> bool {
    !is_punctuation(next) || next.is(pos::COMMA)
}

pub fn de_mo_nee_fixed(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<NominalChainMatch> {
    let [de, mo, nee] = bunsetsu.function(tokens) else {
        return None;
    };
    if !de.is_surface(pos::CASE_PARTICLE, "で")
        || !mo.is_surface(pos::BINDING_PARTICLE, "も")
        || !nee.is(pos::FINAL_PARTICLE)
        || !(nee.has_nai_colloquial_surface() || nee.surface.as_ref() == "ね")
    {
        return None;
    }
    if nee.surface.as_ref() == "ね"
        && tokens.get(bunsetsu.span.end).is_some_and(continues_after_ne)
    {
        return None;
    }
    let [head] = bunsetsu.content(tokens) else {
        return None;
    };
    if !head.is(pos::PRONOUN) {
        return None;
    }
    let korean = idiom_value(Idiom::DeMoNee, KeyKind::Lemma, head.lemma.as_ref())?.korean;
    Some(NominalChainMatch::fixed(korean, "lex.de_mo_nee"))
}

fn even_predicate_stem(chain: &NominalChainMatch) -> Option<&Stem> {
    let NominalTail::Predicate(stem, inflection) = &chain.tail else {
        return None;
    };
    (chain.words.is_empty()
        && chain.particles.is_empty()
        && ir::has_relation(inflection.ending, Rel::Even))
    .then_some(stem)
}

fn negated_predicate_head(chain: &NominalChainMatch) -> Option<(NominalChainMatch, DeMoRole)> {
    let stem = even_predicate_stem(chain)?;
    let negation_role = match stem.kind {
        PredKind::Action => DeMoRole::NegativeAction,
        _ => DeMoRole::NegativeDescriptive,
    };
    let focused = stem.attach(&format!("지{}", StemFocus::Also.negation_particle()));
    let head = NominalChainMatch::fixed(focused, "chain.de_mo_negative_predicate");
    Some((head, negation_role))
}

pub fn apply_de_mo_role(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
    role: DeMoRole,
) -> Option<DeMoRole> {
    let host = bracket_host_view(tokens, bunsetsu);
    let bunsetsu = host.as_ref().unwrap_or(bunsetsu);
    let head = de_mo_head_or_other(tokens, bunsetsu)?;
    if is_de_sura(tokens, bunsetsu) {
        return (role == DeMoRole::Negative).then_some(role);
    }
    if role == DeMoRole::Negative
        && let Some((negated, negation_role)) = negated_predicate_head(chain)
    {
        *chain = negated;
        return Some(negation_role);
    }
    if role == DeMoRole::Also
        && let Some(stem) = even_predicate_stem(chain)
    {
        *chain = NominalChainMatch::fixed(stem.attach("기도"), "chain.de_mo_also_predicate");
        return Some(role);
    }
    let has_lead = de_mo_has_lead(tokens, bunsetsu);
    let copula_even = (has_lead || chain.particles.is_empty())
        && matches!(
            &chain.tail,
            NominalTail::Copula(inflection)
                if ir::is_relation(inflection.ending, Rel::Even)
        );
    if chain.tail != NominalTail::None && !copula_even {
        return None;
    }
    let host_head = de_mo_host_head(tokens, bunsetsu)?;
    if copula_even
        && role == DeMoRole::Also
        && host_head.is(pos::ADJECTIVAL_NOUN)
        && let NominalTail::Copula(inflection) = &mut chain.tail
    {
        inflection.replace_ending(ir::KI_ALSO);
        return Some(role);
    }
    let lemma = host_head.lemma.clone();
    let fixed_pronoun_word =
        head == DeMoHead::Fixed && chain.effect == ChainEffect::PronounDe && chain.words.len() == 1;
    if fixed_pronoun_word {
        let korean = case_frame::lookup_de_mo_pronoun(role, lemma.as_ref())?;
        chain.words[0].set_text(korean);
        return Some(role);
    }
    let (lead_entries, current) = if copula_even {
        (chain.particles.len(), ParticleKind::EvenCopula)
    } else {
        let (particle, before) = chain.particles.split_last()?;
        (before.len(), *particle)
    };
    if lead_entries > 0 && !has_lead {
        return None;
    }
    let replaced = match (role, current, head) {
        (
            DeMoRole::Negative,
            ParticleKind::AlsoAt
            | ParticleKind::EvenCopula
            | ParticleKind::AlsoIn
            | ParticleKind::AlsoInPerson
            | ParticleKind::Additive,
            _,
        ) => ParticleKind::Additive,
        (
            DeMoRole::Also,
            ParticleKind::AlsoAt | ParticleKind::EvenCopula,
            DeMoHead::Even { .. },
        ) => ParticleKind::AlsoBe,
        (
            DeMoRole::Existential,
            ParticleKind::AlsoAt | ParticleKind::EvenCopula,
            DeMoHead::Even { .. },
        ) => ParticleKind::EvenCopula,
        (DeMoRole::Choice, ParticleKind::EvenCopula, DeMoHead::Even { .. }) => {
            ParticleKind::ChoiceCopula
        }
        _ => return None,
    };
    chain.tail = NominalTail::None;
    chain.particles.truncate(lead_entries);
    chain.particles.push(replaced);
    Some(role)
}

pub fn apply_de_mo_role_to_particles(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    particles: &mut Vec<ParticleKind>,
    role: DeMoRole,
) -> Option<DeMoRole> {
    let mut chain = NominalChainMatch { particles: std::mem::take(particles), ..Default::default() };
    let applied = apply_de_mo_role(tokens, bunsetsu, &mut chain, role);
    *particles = chain.particles;
    applied
}

pub fn apply_everyone_subject(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
) {
    let [who] = bunsetsu.content(tokens) else {
        return;
    };
    let [mo, ga] = bunsetsu.function(tokens) else {
        return;
    };
    if !who.is_lemma(pos::PRONOUN, "誰")
        || !mo.is_surface(pos::BINDING_PARTICLE, "も")
        || !ga.is_surface(pos::CASE_PARTICLE, "が")
        || chain.tail != NominalTail::None
        || chain.words.len() != 1
    {
        return;
    }
    chain.words[0].set_text("누구나");
    chain.particles = vec![ParticleKind::Subject];
}

fn detach_compound_genitive(tokens: &[Token], bunsetsu: &Bunsetsu, chain: &mut NominalChainMatch) {
    if bunsetsu.function(tokens).is_empty()
        && chain.tail == NominalTail::None
        && chain.particles.is_empty()
        && let Some(word) = chain.words.last_mut()
        && let Some(stripped) = word.korean.strip_suffix('의')
    {
        word.set_text(stripped.to_owned());
        chain.particles = vec![ParticleKind::Genitive];
    }
}

pub fn is_fault_noun(token: &Token) -> bool {
    token.is(pos::NOUN) && semantic_class::has_sym(token.lemma.sym(), SemClass::CauseSeiOkageNoun)
}

pub fn is_fault_bunsetsu(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    matches!(bunsetsu.content(tokens), [noun] if is_fault_noun(noun))
}

pub fn is_tame_head(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let content = bunsetsu.content(tokens);
    let function = bunsetsu.function(tokens);
    let Some(last) = content.last() else {
        return false;
    };
    match function {
        [no] if no.is_no_case_particle() => {
            last.is(pos::NOUN) || last.is(pos::PRONOUN) || last.is(pos::SUFFIX_NOMINAL)
        }
        [] => last.is_no_case_particle() && content.len() >= 2,
        _ => false,
    }
}

pub fn is_na_tame_head(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    matches!(
        bunsetsu.function(tokens),
        [na] if na.is_da_aux() && na.surface.as_ref() == "な"
    ) && bunsetsu
        .content(tokens)
        .last()
        .is_some_and(|last| last.is(pos::ADJECTIVAL_NOUN) || last.is(pos::ADJECTIVAL_CAPABLE))
}

pub fn is_past_copula_tame_head(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    matches!(
        bunsetsu.function(tokens),
        [da, ta] if da.is_copula_past()
            && ta.is_ta_aux()
    ) && !bunsetsu.content(tokens).is_empty()
}

const SIDE_LEMMA: &str = "方";

fn is_time_noun(token: &Token) -> bool {
    token.is(pos::NOUN)
        && crate::noun_class::token_noun_classes(token).contains(&NounClass::Time)
}

fn names_a_state(token: &Token) -> bool {
    is_time_noun(token) || semantic_class::has(&token.surface, SemClass::KochiraPronounSurface)
}

fn argument_is_a_state(argument: &[Token]) -> bool {
    let Some((last, before)) = argument.split_last() else {
        return false;
    };
    if last.lemma_base() != SIDE_LEMMA {
        return names_a_state(last);
    }
    match before.split_last() {
        Some((no, owner)) if no.is_surface(pos::CASE_PARTICLE, "の") => {
            owner.last().is_some_and(names_a_state)
        }
        Some((link, _)) => {
            link.is(pos::VERB)
                || link.is(pos::VERB_NON_INDEPENDENT)
                || link.is(pos::ADJECTIVE)
                || link.is(pos::AUX_VERB)
        }
        None => false,
    }
}

pub(super) fn likes_a_state(tokens: &[Token], predicate_at: usize) -> bool {
    let Some(liked) = tokens.get(predicate_at) else {
        return false;
    };
    if !semantic_class::has_base(&liked.lemma, SemClass::GaObjectShaped) {
        return false;
    }
    let before = &tokens[..predicate_at];
    let marker = before
        .iter()
        .rposition(|token| !token.is(pos::ADVERB) && !token.is(pos::SUPPLEMENTARY_SYMBOL));
    marker.is_some_and(|at| {
        before[at].is_surface(pos::CASE_PARTICLE, "が") && argument_is_a_state(&before[..at])
    })
}

pub fn is_dearu_pair(de: &Token, aru: &Token) -> bool {
    de.is_da_aux() && de.surface.as_ref() == "で" && aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
}

pub fn is_dearu_tame_head(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    match bunsetsu.function(tokens) {
        [de, aru] => is_dearu_pair(de, aru),
        [de, aru, ta] => is_dearu_pair(de, aru) && ta.is_ta_aux(),
        _ => false,
    }
}

pub fn is_copula_cause_head(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    is_na_tame_head(tokens, bunsetsu)
        || is_past_copula_tame_head(tokens, bunsetsu)
        || is_dearu_tame_head(tokens, bunsetsu)
}

pub fn tame_head_is_cause_noun(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    bunsetsu
        .content(tokens)
        .last()
        .is_some_and(|last| last.is(pos::NOUN) && semantic_class::has_sym(last.lemma.sym(), SemClass::TameCause))
}

pub fn tame_head_is_nani(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    match bunsetsu.content(tokens) {
        [nani] => nani.lemma.as_ref() == "何",
        [nani, no] => nani.lemma.as_ref() == "何" && no.is_no_case_particle(),
        _ => false,
    }
}

pub fn tame_head_forces_purpose(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    tame_head_is_nani(tokens, bunsetsu)
        || matches!(bunsetsu.content(tokens), [nen] if nen.lemma.as_ref() == "念")
}

pub fn tame_head_is_sahen(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    bunsetsu
        .content(tokens)
        .last()
        .is_some_and(|token| token.is(pos::NOUN_COMMON_SURU_CAPABLE))
}

pub fn is_tame_bunsetsu(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    is_tame_content(bunsetsu.content(tokens))
}

pub fn is_tame_content(content: &[Token]) -> bool {
    matches!(content, [tame] if tame.is_tame_noun())
}

pub fn tame_role_from_function(
    tokens: &[Token],
    tame: &Bunsetsu,
    bare_final: bool,
    head_purpose: bool,
) -> Option<TameRole> {
    let function = tame.function(tokens);
    if function.is_empty() {
        return case_frame::lookup_tame_role_bare(|cond| match cond {
            TameRoleCond::BareFinal => bare_final,
            TameRoleCond::HeadPurpose => head_purpose,
        });
    }
    case_frame::lookup_tame_role_function(function)
}

pub fn apply_tame_head(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
    role: TameRole,
    dictionary: &Dictionary,
    next: &NextContext<'_>,
) {
    if matches!(role, TameRole::Cause | TameRole::Purpose)
        && is_na_tame_head(tokens, bunsetsu)
        && let NominalTail::Predicate(_, inflection) = &mut chain.tail
        && inflection.ending.same_shape(FrameEnding::ADNOMINAL)
    {
        inflection.replace_ending(FrameEnding::NOMINALIZED);
        return;
    }
    if matches!(role, TameRole::Cause | TameRole::Purpose)
        && is_dearu_tame_head(tokens, bunsetsu)
        && let Some(inflection) = chain.tail.inflection_mut()
    {
        if inflection.tense == Tense::Past {
            inflection.replace_ending(FrameEnding::NOMINALIZED_FOLDED);
        } else if inflection.ending.same_shape(FrameEnding::ADNOMINAL) {
            inflection.replace_ending(FrameEnding::NOMINALIZED);
        }
        return;
    }
    if role == TameRole::Cause
        && is_past_copula_tame_head(tokens, bunsetsu)
        && let Some(inflection) = chain.tail.inflection_mut()
        && inflection.tense == Tense::Past
    {
        inflection.replace_ending(FrameEnding::NOMINALIZED_FOLDED);
        return;
    }
    if role != TameRole::Fault && tame_head_is_nani(tokens, bunsetsu) {
        chain.words = vec![NominalWord::plain("뭘", "lex.tame_nani")];
        chain.particles.clear();
        chain.tail = NominalTail::None;
        return;
    }
    detach_compound_genitive(tokens, bunsetsu, chain);
    if role == TameRole::Fault {
        if chain.tail == NominalTail::None
            && chain.particles == [ParticleKind::Genitive]
            && !bunsetsu.content(tokens).last().is_some_and(|last| last.is(pos::PRONOUN))
        {
            chain.particles.clear();
        }
        return;
    }
    if chain.tail != NominalTail::None || chain.particles != [ParticleKind::Genitive] {
        return;
    }
    if let [nen] = bunsetsu.content(tokens)
        && nen.lemma.as_ref() == "念"
        && let [word] = chain.words.as_mut_slice()
    {
        word.set_text("만일");
    }
    chain.particles = match role {
        TameRole::Cause | TameRole::Fault => Vec::new(),
        TameRole::Purpose | TameRole::PurposeFinal => {
            purpose_dependent_particles(tokens, bunsetsu, dictionary, next)
        }
    };
}

fn purpose_dependent_particles(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    next: &NextContext<'_>,
) -> Vec<ParticleKind> {
    if tame_takes_collocation(dictionary, next) {
        let personal = argument_is_person(bunsetsu.content(tokens));
        return vec![ParticleKind::Dative { personal }];
    }
    vec![ParticleKind::Object]
}

fn tame_takes_collocation(dictionary: &Dictionary, next: &NextContext<'_>) -> bool {
    let (Some(tame), [particle], Some(verb)) = (
        next.content_first_token,
        next.function_tokens,
        next.next_next_content_first_token,
    ) else {
        return false;
    };
    dictionary
        .collocation(
            &[tame.lemma_base()],
            particle.surface.as_ref(),
            &[verb.lemma_base()],
            CollocCondSet::NONE,
        )
        .is_some()
}

pub fn apply_guess_before_noun(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
    next: &NextContext<'_>,
) {
    let guesses = bunsetsu.function(tokens).last().is_some_and(|token| {
        token.form.is(crate::ja_form::JaForm::Volitional)
            && (token.is_da_or_desu_aux() || token.lemma.as_ref() == "有る")
    });
    if !guesses || next.lone_head_noun().is_none() {
        return;
    }
    let NominalTail::Copula(inflection) = &mut chain.tail else {
        return;
    };
    inflection.replace_ending(FrameEnding::ADNOMINAL_DAKE);
}

pub fn apply_tame_clause_host(chain: &mut NominalChainMatch, next: &NextContext<'_>) {
    let Some(head) = next.lone_head_noun() else {
        return;
    };
    let NominalTail::Copula(inflection) = &mut chain.tail else {
        return;
    };
    if !inflection.ending.same_shape(FrameEnding::ADNOMINAL) {
        return;
    }
    if gi_head_row(head, inflection.tense, &|| Some(TameReading::Cause)).is_none() {
        return;
    }
    inflection.replace_ending(FrameEnding::NOMINALIZED_FOLDED);
    inflection.role = crate::transfer::inflection::InflectionRole::TameClause(TameReading::Cause);
}

pub fn apply_tame(
    tokens: &[Token],
    tame: &Bunsetsu,
    chain: &mut NominalChainMatch,
    role: TameRole,
) {
    let function = tame.function(tokens);
    let Some(korean) = tame_korean(role, function) else {
        if role != TameRole::Cause && !function.is_empty() {
            retarget_purpose_head(tokens, tame, chain);
        }
        return;
    };
    if let [word] = chain.words.as_mut_slice() {
        word.set_text(korean);
        chain.particles.clear();
        chain.tail = NominalTail::None;
    }
}

pub fn apply_clause_head(
    tokens: &[Token],
    head: &Bunsetsu,
    chain: &mut NominalChainMatch,
    reading: TameReading,
    bare_final: bool,
) {
    let [token] = head.content(tokens) else {
        return;
    };
    let Some(row) = gi_head_row(token, Tense::NonPast, &|| Some(reading)) else {
        return;
    };
    let [word] = chain.words.as_mut_slice() else {
        return;
    };
    if !word.is_unrewritten(&[token.lemma.as_ref()]) {
        return;
    }
    word.set_text(row.head.word);
    let cause_head = noun_head_row(token, Tense::NonPast, &|| Some(TameReading::Cause));
    let is_cause = cause_head.is_some_and(|cause| cause.head.word == row.head.word);
    if is_cause && head.function(tokens).is_empty() && !bare_final {
        apply_tame(tokens, head, chain, TameRole::Cause);
    }
}

fn retarget_purpose_head(tokens: &[Token], tame: &Bunsetsu, chain: &mut NominalChainMatch) {
    let Some(purpose) = tame_korean(TameRole::PurposeFinal, &[]) else {
        return;
    };
    let [word] = chain.words.as_mut_slice() else {
        return;
    };
    if let Some(DerivedForm::KamoFused { prefix }) = word.derived {
        if let Some(text) = kamo_fused_text(prefix, purpose) {
            word.set_text(text);
        }
        return;
    }
    let Some(head) = tame.content(tokens).first() else {
        return;
    };
    if !word.is_unrewritten(&[head.lemma.as_ref()]) {
        return;
    }
    word.set_text(purpose);
    if purpose_absorbs_dative(head) {
        absorb_leading_dative(&mut chain.particles);
    }
    match (chain.particles.first().copied(), tame_adnominal(tame.function(tokens))) {
        (Some(ParticleKind::Genitive), Some(adnominal)) => {
            chain.particles.remove(0);
            word.set_text(adnominal);
        }
        (Some(ParticleKind::NominalizerNo), Some(adnominal)) => {
            chain.particles[0] = ParticleKind::NominalizerNoAdnominal;
            word.set_text(adnominal);
        }
        _ => {}
    }
}

fn purpose_absorbs_dative(head: &Token) -> bool {
    noun_head_row(head, Tense::NonPast, &|| Some(TameReading::Purpose))
        .is_some_and(|row| row.follow == FollowRun::AbsorbDative)
}

fn absorb_leading_dative(particles: &mut Vec<ParticleKind>) {
    match particles.first().copied() {
        Some(ParticleKind::Dative { .. }) => {
            particles.remove(0);
        }
        Some(
            marked @ (ParticleKind::TopicIn
            | ParticleKind::TopicInPerson
            | ParticleKind::AlsoIn
            | ParticleKind::AlsoInPerson),
        ) => {
            if let Some(marker) = marker_particle(marked) {
                particles[0] = marker;
            }
        }
        _ => {}
    }
}

fn tame_adnominal(function: &[Token]) -> Option<&'static str> {
    let first = function.first()?;
    if !first.is(pos::PARTICLE) {
        return None;
    }
    idiom_value(Idiom::TameCase, KeyKind::Surface, first.surface.as_ref()).map(|row| row.korean)
}

fn tame_korean(role: TameRole, function: &[Token]) -> Option<&'static str> {
    let row = match function {
        [] => idiom_value(Idiom::TameBare, KeyKind::Role, role.name()),
        _ if role == TameRole::Cause => None,
        [particle] if particle.is(pos::CASE_PARTICLE) => {
            idiom_value(Idiom::TameCase, KeyKind::Surface, particle.surface.as_ref())
        }
        [aux] if aux.is(pos::AUX_VERB) => {
            idiom_value(Idiom::TameAux, KeyKind::Surface, aux.surface.as_ref())
        }
        [case, last] if case.is(pos::CASE_PARTICLE) && last.is(pos::BINDING_PARTICLE) => {
            idiom_value(Idiom::TameBinding, KeyKind::Lemma, last.lemma.sense_free()).or_else(|| {
                idiom_value(Idiom::TameBinding, KeyKind::Surface, last.surface.as_ref())
            })
        }
        _ => None,
    };
    row.map(|row| row.korean)
}

pub fn is_doushi_suffix(token: &Token) -> bool {
    token.is(pos::SUFFIX) && token.lemma.as_ref() == "同士"
}

pub fn is_magnitude_unit(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL) && matches!(counter_table(token.surface.as_ref()), Some("백" | "천" | "만" | "억" | "조"))
}

pub fn unit_attaches_to_digits(tokens: &[Token], offset: usize) -> bool {
    is_magnitude_unit(&tokens[offset])
        && offset >= 1
        && (is_arabic_digit_token(&tokens[offset - 1]) || unit_attaches_to_digits(tokens, offset - 1))
}

fn names_listable_thing(token: &Token) -> bool {
    !token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        && !token.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
        && !token.is_lemma(pos::NOUN, "気")
}

fn closes_listed_noun(token: &Token) -> bool {
    token.is(pos::CASE_PARTICLE)
        || token.is(pos::BINDING_PARTICLE)
        || token.is_surface(pos::ADVERBIAL_PARTICLE, "まで")
        || token.is(pos::SUPPLEMENTARY_SYMBOL)
}

fn lists_next_noun(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let first_item_is_noun = bunsetsu.content(tokens).last().is_some_and(|item| {
        (item.is(pos::NOUN) || item.is(pos::PRONOUN) || item.is(pos::SUFFIX_NOMINAL))
            && names_listable_thing(item)
    });
    let rest = tokens.get(bunsetsu.function.end..).unwrap_or_default();
    let next_noun_len = rest
        .iter()
        .take_while(|token| {
            (token.is(pos::NOUN) || token.is(pos::SUFFIX_NOMINAL)) && names_listable_thing(token)
        })
        .count();
    first_item_is_noun
        && rest.first().is_some_and(|head| head.is(pos::NOUN))
        && next_noun_len > 0
        && rest.get(next_noun_len).is_none_or(closes_listed_noun)
}

fn opens_with_mind_noun(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    tokens.get(bunsetsu.function.end).is_some_and(|head| head.is_lemma(pos::NOUN, "気"))
}

fn opens_with_state(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let Some([state, after @ ..]) = tokens.get(bunsetsu.function.end..) else {
        return false;
    };
    let modifies_noun = matches!(after, [na, noun, ..] if na.surface.as_ref() == "な" && noun.is(pos::NOUN));
    state.is(pos::ADJECTIVAL_NOUN) && !modifies_noun
}

pub fn apply_toka(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
    next: QuoteNextContext<'_>,
) {
    use ParticleKind as P;
    if chain.particles.first() != Some(&P::OrSomething) {
        return;
    }
    let answers_somehow = matches!(chain.particles.get(1), Some(P::FinalMaliya));
    if matches!(bunsetsu.content(tokens), [nani] if nani.surface.as_ref() == "何" || (answers_somehow && nani.surface.as_ref() == "なん"))
    {
        let predicate = next.kind() == Some(BunsetsuKind::Predicate);
        let korean = if answers_somehow || (predicate && (next.next_is_naru() || next.next_is_suru())) {
            "어떻게든"
        } else {
            "뭐시기"
        };
        chain.words = vec![NominalWord::plain(korean, "lex.nantoka")];
        chain.particles.remove(0);
        return;
    }
    match (chain.particles.as_slice(), &chain.tail) {
        ([_], NominalTail::None) => {
            let replaced = if next.toka_follows() {
                P::OrSome
            } else if next.is_comma() || next.is_terminal_punct() || next.next_is_doing_thing() {
                return;
            } else {
                match next.kind() {
                    Some(BunsetsuKind::Predicate) => P::LikeText(" 같은 거"),
                    Some(BunsetsuKind::Nominal)
                        if opens_with_mind_noun(tokens, bunsetsu) || opens_with_state(tokens, bunsetsu) =>
                    {
                        P::LikeText(" 같은 거")
                    }
                    Some(BunsetsuKind::Nominal) if lists_next_noun(tokens, bunsetsu) => P::OrSome,
                    Some(BunsetsuKind::Nominal) if next.next_is_object() => P::LikeText(" 같은 거"),
                    Some(BunsetsuKind::Nominal) => P::LikeText(" 같은"),
                    _ => return,
                }
            };
            chain.particles = vec![replaced];
        }
        ([_], NominalTail::Copula(inflection)) if inflection.polarity == Polarity::Negative => {
            chain.particles = vec![P::LikeText(" 같은 것")];
        }
        ([_, particle], NominalTail::None) => {
            let text = match particle {
                P::Subject => " 같은 게",
                P::Object => " 같은 걸",
                P::Topic => " 같은 건",
                P::Additive => " 같은 것도",
                P::Dative { personal: true } => " 같은 사람한테",
                P::Dative { .. } => " 같은 데에",
                P::Instrumental => " 같은 걸로",
                P::Comparative => " 같은 것보다",
                P::Comitative => " 같은 거랑",
                P::Locative | P::From(_) => " 같은 데서",
                P::Direction => " 같은 데로",
                P::Until => " 같은 것까지",
                P::Genitive => " 같은",
                _ => return,
            };
            chain.particles = vec![P::LikeText(text)];
        }
        _ => {}
    }
}

pub fn apply_doushi(tokens: &[Token], bunsetsu: &Bunsetsu, chain: &mut NominalChainMatch) {
    if !bunsetsu.content(tokens).last().is_some_and(is_doushi_suffix) {
        return;
    }
    let Some(first) = bunsetsu.function(tokens).first() else {
        return;
    };
    let is_de = first.surface.as_ref() == "で"
        && (first.is_surface(pos::CASE_PARTICLE, "で") || first.is_da_aux());
    if is_de
        && chain.tail == NominalTail::None
        && matches!(
            chain.particles.first(),
            Some(ParticleKind::Locative | ParticleKind::Instrumental)
        )
    {
        chain.particles.remove(0);
    }
}

const HOU_SIDE_SURFACE: &str = "ほう";

pub fn hou_sense_at(tokens: &[Token], index: usize) -> HouSense {
    match tokens.get(index).and_then(|token| token.mark.hou_reading().sense()) {
        Some(sense) => sense,
        None => computed_hou_sense_at(tokens, index),
    }
}

fn computed_hou_sense_at(tokens: &[Token], index: usize) -> HouSense {
    sense_given_evidence(tokens, index, live_person_evidence(tokens, index))
}

fn sense_given_evidence(tokens: &[Token], index: usize, evidence: HouPersonEvidence) -> HouSense {
    if evidence.reads_person() {
        HouSense::Person
    } else if let Some(sense) = demonstrative_hou_sense(tokens, index) {
        sense
    } else if tokens[index].hou_sense() == HouSense::Side {
        HouSense::Side
    } else {
        unmarked_hou_sense(tokens, index)
    }
}

fn unmarked_hou_sense(tokens: &[Token], index: usize) -> HouSense {
    if !is_hou_noun_at(tokens, index) {
        return HouSense::Unknown;
    }
    match tokens[index].surface.as_ref() {
        HOU_SIDE_SURFACE => HouSense::Side,
        _ if follows_kata_demonstrative(tokens, index) => HouSense::Person,
        _ => HouSense::Side,
    }
}

fn hou_head_sense(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<HouSense> {
    hou_noun_head(tokens, bunsetsu)?;
    Some(hou_sense_at(tokens, bunsetsu.content.start))
}

pub fn is_hou_noun_at(tokens: &[Token], index: usize) -> bool {
    tokens[index].is(pos::NOUN) && tokens[index].lemma.as_ref() == "方"
}

pub fn is_hou_reading_noun(tokens: &[Token], index: usize) -> bool {
    is_hou_noun_at(tokens, index) && hou_sense_at(tokens, index) == HouSense::Side
}

fn follows_kata_demonstrative(tokens: &[Token], hou: usize) -> bool {
    hou.checked_sub(1).and_then(|before| tokens.get(before)).is_some_and(|demonstrative| {
        demonstrative.is(pos::ADNOMINAL)
            && demonstrative_kata_words(demonstrative.surface.as_ref()).is_some()
    })
}

pub fn settle_hou_person(
    grammar: &mut GrammarTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
) {
    settle_hou_copula(grammar, document, dictionary);
    settle_person_marks(&mut grammar.tokens);
}

fn settle_person_marks(tokens: &mut [Token]) {
    let settled: Vec<(usize, HouSettled)> = (0..tokens.len())
        .filter(|&index| is_hou_noun_at(tokens, index))
        .map(|index| (index, settled_hou_reading(tokens, index)))
        .collect();
    for (index, settled) in settled {
        tokens[index].mark.set_hou_settled(settled);
    }
}

fn settled_hou_reading(tokens: &[Token], index: usize) -> HouSettled {
    let comparison = HouComparison {
        settle_veto: hou_clause_reads_comparison(tokens, index),
        yori: hou_clause_has_comparison_yori(tokens, index),
    };
    let evidence = person_evidence_unless(tokens, index, || comparison.settle_veto);
    let sense = tokens[index]
        .mark
        .hou_reading()
        .sense()
        .unwrap_or_else(|| sense_given_evidence(tokens, index, evidence));
    let person_evidence = if evidence.reads_person() {
        evidence
    } else if follows_kata_demonstrative(tokens, index) {
        HouPersonEvidence::KataDemonstrative
    } else {
        HouPersonEvidence::None
    };
    HouSettled {
        sense,
        person_evidence,
        person_settled: sense == HouSense::Person && person_evidence != HouPersonEvidence::None,
        comparison,
    }
}

fn settle_hou_copula(
    grammar: &mut GrammarTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
) {
    let closings: Vec<(usize, Option<CopulaClosing>)> = (0..grammar.tokens.len())
        .filter(|&at| is_hou_noun_at(&grammar.tokens, at))
        .map(|at| (at, hou_copula_closing(&grammar.tokens, at)))
        .collect();
    let tree = closings
        .iter()
        .any(|(_, closing)| closing.is_some())
        .then(|| FrameTree::of(grammar, document, dictionary));
    let verdicts: Vec<(usize, HouCopulaSettle)> = closings
        .into_iter()
        .map(|(at, closing)| {
            let settled = match (closing, &tree) {
                (Some(closing), Some(tree)) => tree.settle(&grammar.tokens, at, closing),
                _ => HouCopulaSettle::OutsideFrame,
            };
            (at, settled)
        })
        .collect();
    for (at, settled) in verdicts {
        grammar.tokens[at].mark.set_hou_degree(settled);
    }
}

pub fn is_hou_bunsetsu(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    hou_head_sense(tokens, bunsetsu) == Some(HouSense::Side) && has_hou_particle(tokens, bunsetsu)
}

fn has_ga_function(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    matches!(bunsetsu.function(tokens), [ga] if ga.is_surface(pos::CASE_PARTICLE, "が"))
}

pub fn hou_reads_comparison(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    has_ga_function(tokens, bunsetsu) || hou_comparison_yori_at(tokens, bunsetsu.content.start)
}

pub fn is_comparative_hou(tokens: &[Token], bunsetsu: &Bunsetsu, modifier: &[Token]) -> bool {
    let [.., noun, no] = modifier else {
        return false;
    };
    no.is_surface(pos::CASE_PARTICLE, "の")
        && has_ga_function(tokens, bunsetsu)
        && is_comparable_modifier(noun)
        && predicate_after_hou_reads_comparison(tokens, bunsetsu.span.end)
}

fn is_comparable_modifier(noun: &Token) -> bool {
    (noun.is(pos::PRONOUN) && !is_place_pronoun(noun))
        || ((noun.is(pos::NOUN_PROPER) || noun.is(pos::NOUN_COMMON) && !is_place_noun(noun))
            && !is_honored_person_noun(noun))
}

fn is_place_noun(noun: &Token) -> bool {
    crate::noun_class::token_noun_classes(noun).contains(&crate::noun_class::NounClass::Place)
}

fn is_path_noun(noun: &Token) -> bool {
    let classes = crate::noun_class::token_noun_classes(noun);
    classes.contains(&NounClass::Place) && !classes.iter().copied().any(NounClass::moves_by_itself)
}

fn is_honored_person_noun(noun: &Token) -> bool {
    matches!(
        crate::noun_class::token_noun_classes(noun).first(),
        Some(crate::noun_class::NounClass::Person | crate::noun_class::NounClass::Group)
    )
}

fn is_time_reference_yori_at(tokens: &[Token], at: usize) -> bool {
    tokens.get(at + 1).is_some_and(|next| {
        semantic_class::has_untagged(&next.lemma, SemClass::YoriTimeReferenceNoun)
    })
}

fn is_comparison_yori_at(tokens: &[Token], at: usize) -> bool {
    tokens[at].is_surface(pos::CASE_PARTICLE, "より") && !is_time_reference_yori_at(tokens, at)
}

fn ends_hou_clause(token: &Token) -> bool {
    let terminal_predicate =
        (token.is(pos::VERB) || token.is(pos::AUX_VERB)) && token.form.is(JaForm::Terminal);
    let clause_joining_particle = token.is(pos::CONJUNCTIVE_PARTICLE) && !token.is_te_de();
    token.is_sentence_break_mark() || terminal_predicate || clause_joining_particle
}

fn hou_clause_comparison_yori(tokens: &[Token], hou: usize) -> impl Iterator<Item = usize> + '_ {
    let end = tokens[hou..]
        .iter()
        .position(ends_hou_clause)
        .map_or(tokens.len(), |index| hou + index);
    (clause_start_before(tokens, hou)..end).filter(move |&at| is_comparison_yori_at(tokens, at))
}

fn hou_clause_has_comparison_yori(tokens: &[Token], hou: usize) -> bool {
    hou_clause_comparison_yori(tokens, hou).next().is_some()
}

fn is_superlative_yori_at(tokens: &[Token], at: usize) -> bool {
    at.checked_sub(1).is_some_and(|before| is_interrogative_word(&tokens[before]))
}

const AFTER_GA_OFFSET: usize = 2;
const HONORIFIC_PREFIX_STEM_LEN: usize = 2;
const NI_NARU_LEN: usize = 2;
const NARU_INDEX_IN_NI_NARU: usize = 1;
const ATTRIBUTIVE_FORM_REACH: usize = 2;
const HONORIFIC_PREFIX_REACH: usize = 4;
const PEOPLE_QUANTITY_FACET: &str = "people_quantity";

fn is_clause_argument(token: &Token) -> bool {
    [pos::NOUN, pos::PRONOUN, pos::PARTICLE, pos::PREFIX, pos::SUFFIX]
        .into_iter()
        .any(|class| token.is(class))
}

fn is_attributive_predicate_at(tokens: &[Token], index: usize) -> bool {
    tokens
        .get(index..)
        .unwrap_or_default()
        .iter()
        .take(ATTRIBUTIVE_FORM_REACH)
        .any(Token::is_plain_adnominal_predicate)
}

fn is_adverbial_link(token: &Token) -> bool {
    (token.is_da_aux() && token.form == CForm::CONTINUATIVE_NI)
        || token.is_surface(pos::CASE_PARTICLE, "と")
}

fn is_modified_verb_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(|next| {
        next.is(pos::VERB) && !next.has_nai_or_aru_lemma() && !next.has_naru_suru_lemma()
    }) || is_suru_noun_verb_at(tokens, index)
}

fn adverbial_modifier_len(tokens: &[Token], head: usize) -> Option<usize> {
    let token = tokens.get(head)?;
    let len = if token.is(pos::ADJECTIVE) && token.form.is(JaForm::Continuative) {
        1
    } else if (token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE))
        && tokens.get(head + 1).is_some_and(is_adverbial_link)
    {
        2
    } else {
        return None;
    };
    is_modified_verb_at(tokens, head + len).then_some(len)
}

fn is_clause_predicate_gradable(tokens: &[Token], at: usize) -> bool {
    let head = predicate_head_index(tokens, at);
    is_gradable_head(tokens, at)
        && !is_attributive_predicate_at(tokens, head)
        && adverbial_modifier_len(tokens, head).is_none()
}

fn ga_clause_predicate_start(tokens: &[Token], hou: usize) -> Option<usize> {
    let from = hou + AFTER_GA_OFFSET;
    let end = tokens
        .get(from..)
        .unwrap_or_default()
        .iter()
        .position(ends_hou_clause)
        .map_or(tokens.len(), |index| from + index);
    let mut at = from;
    while at < end {
        if let Some(modifier_len) = adverbial_modifier_len(tokens, at) {
            at += modifier_len;
        } else if is_clause_argument(&tokens[at]) || is_attributive_predicate_at(tokens, at) {
            at += 1;
        } else {
            return Some(at);
        }
    }
    None
}

fn ga_clause_predicate_gradable(tokens: &[Token], hou: usize) -> bool {
    let after_ga = hou + AFTER_GA_OFFSET;
    let clause_start = ga_clause_predicate_start(tokens, hou).filter(|&at| at != after_ga);
    std::iter::once(after_ga)
        .chain(clause_start)
        .any(|at| is_clause_predicate_gradable(tokens, at))
}

fn ga_predicate_reads_comparison(tokens: &[Token], hou: usize) -> bool {
    tokens.get(hou + 1).is_some_and(|ga| ga.is_surface(pos::CASE_PARTICLE, "が"))
        && (is_comparative_degree_adverb_at(tokens, hou + AFTER_GA_OFFSET)
            || ga_clause_predicate_gradable(tokens, hou))
}

fn hou_precedes_plural_suffix(tokens: &[Token], hou: usize) -> bool {
    tokens.get(hou + 1).is_some_and(is_tachi_suffix)
}

fn hou_clause_reads_comparison(tokens: &[Token], hou: usize) -> bool {
    !hou_precedes_plural_suffix(tokens, hou)
        && (hou_clause_has_comparison_yori(tokens, hou)
            || ga_predicate_reads_comparison(tokens, hou))
}

fn is_written_hou(token: &Token) -> bool {
    token.is(pos::NOUN) && token.lemma.as_ref() == "方" && token.surface.as_ref() == "方"
}

fn opens_clause(token: &Token) -> bool {
    token.is_sentence_break_mark()
        || token.is(pos::COMMA)
        || token.is(pos::BRACKET_OPEN)
        || (token.is(pos::PARTICLE) && !token.is_surface(pos::CASE_PARTICLE, "の"))
}

fn is_plain_subject_hou(tokens: &[Token], hou: usize) -> bool {
    let before = &tokens[..hou];
    let nominal_genitive = matches!(
        before,
        [.., noun, no]
            if (noun.is(pos::NOUN) || noun.is(pos::SUFFIX_NOMINAL))
                && no.is_surface(pos::CASE_PARTICLE, "の")
    );
    is_written_hou(&tokens[hou])
        && tokens.get(hou + 1).is_some_and(is_ga_mo_wa_particle)
        && (nominal_genitive || before.last().is_none_or(opens_clause))
}

fn is_honorific_lexeme_verb(token: &Token) -> bool {
    token.is(pos::VERB)
        && semantic_class::has_untagged(&token.lemma, SemClass::HonorificLexemeVerb)
}

fn honorific_ni_naru_end(tokens: &[Token], prefix: usize) -> Option<usize> {
    let [go, stem, ..] = tokens.get(prefix..).unwrap_or_default() else {
        return None;
    };
    let continuative_verb = stem.is(pos::VERB) && stem.form.is_stem_continuative();
    let ni_at = prefix + HONORIFIC_PREFIX_STEM_LEN;
    (go.is_go_prefix()
        && (continuative_verb || crate::transfer::bunsetsu::is_go_honorific_sahen_noun(go, stem))
        && crate::transfer::bunsetsu::has_ni_naru_at(tokens, ni_at))
    .then_some(ni_at + NI_NARU_LEN)
}

fn predicate_chain_from(tokens: &[Token], start: usize) -> &[Token] {
    let rest = tokens.get(start..).unwrap_or_default();
    let run = rest.iter().take_while(|token| token.continues_verb_chain()).count();
    let end = rest[..run].iter().position(ends_hou_clause).map_or(run, |at| at + 1);
    &rest[..end]
}

fn chain_is_subject_predicate_head(tokens: &[Token], start: usize) -> bool {
    let chain = predicate_chain_from(tokens, start);
    let derives_adjective =
        tokens.get(start + chain.len()).is_some_and(|token| token.is(pos::SUFFIX_ADJECTIVAL));
    let addresses_listener = chain.iter().any(|token| token.form.is(JaForm::Imperative));
    !derives_adjective && !addresses_listener
}

fn chain_has_honorific_lexeme(tokens: &[Token], start: usize) -> bool {
    predicate_chain_from(tokens, start).iter().any(is_honorific_lexeme_verb)
        && chain_is_subject_predicate_head(tokens, start)
}

fn is_before_clause_predicate(token: &Token) -> bool {
    (is_clause_argument(token)
        || token.is(pos::ADVERB)
        || token.is(pos::ADNOMINAL)
        || token.is(pos::COMMA)
        || token.is(pos::BRACKET))
        && !ends_hou_clause(token)
}

fn is_subject_host(token: &Token) -> bool {
    (token.is(pos::NOUN) || token.is(pos::PRONOUN) || token.is(pos::SUFFIX))
        && !token.is(pos::ADVERBIAL_CAPABLE)
}

fn leaves_subject_clause(tokens: &[Token], at: usize) -> bool {
    let token = &tokens[at];
    let host_before = tokens[..at].last().is_some_and(is_subject_host);
    token.is_surface(pos::CASE_PARTICLE, "が")
        || (is_ga_mo_wa_particle(token) && host_before)
        || (ends_hou_clause(token) && !token.continues_verb_chain())
}

fn is_attributive_after_argument(tokens: &[Token], at: usize, argument_seen: bool) -> bool {
    argument_seen && is_attributive_predicate_at(tokens, at)
}

fn is_quote_opener(token: &Token) -> bool {
    token.is(pos::BRACKET_OPEN)
}

fn quote_close_index(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    (open..tokens.len()).find(|&at| {
        depth -= bracket_depth(&tokens[at]);
        depth == 0
    })
}

fn quoted_span_end(tokens: &[Token], open: usize) -> Option<usize> {
    if !is_quote_opener(&tokens[open]) {
        return None;
    }
    let particle_at = quote_close_index(tokens, open)? + 1;
    tokens.get(particle_at)?.is_quote_particle().then_some(particle_at + 1)
}

fn naru_index_before(end: usize) -> usize {
    end - NI_NARU_LEN + NARU_INDEX_IN_NI_NARU
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AttributivePolicy {
    SkipAfterArgument,
    FirstPredicate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SubjectPredicate {
    Head(usize),
    Elided { names_person: bool },
    OtherClause,
}

fn ends_clause_without_predicate(token: &Token) -> bool {
    let trailing_symbol =
        token.is(pos::SUPPLEMENTARY_SYMBOL) && !token.is(pos::COMMA) && !token.is(pos::BRACKET);
    token.is_sentence_break_mark() || trailing_symbol
}

fn is_argument_case_particle(token: &Token) -> bool {
    token.is(pos::CASE_PARTICLE) && !token.is_surface(pos::CASE_PARTICLE, "の")
}

fn is_phrase_content(token: &Token) -> bool {
    !(token.is(pos::PARTICLE) || token.is(pos::COMMA) || token.is(pos::BRACKET))
}

fn elided_clause_names_person(walked: &[Token]) -> bool {
    let last_content = walked.iter().rev().find(|token| is_phrase_content(token));
    walked.iter().any(is_argument_case_particle) || last_content.is_some_and(is_identified_person)
}

fn hou_subject_predicate(
    tokens: &[Token],
    hou: usize,
    policy: AttributivePolicy,
) -> SubjectPredicate {
    let skips_attributive = policy == AttributivePolicy::SkipAfterArgument;
    let start = hou + AFTER_GA_OFFSET;
    let elided_at = |end: usize| SubjectPredicate::Elided {
        names_person: elided_clause_names_person(tokens.get(start..end).unwrap_or_default()),
    };
    let mut at = start;
    let mut argument_seen = false;
    while let Some(token) = tokens.get(at) {
        let skippable = skips_attributive && argument_seen;
        if let Some(end) = honorific_ni_naru_end(tokens, at) {
            if !is_attributive_after_argument(tokens, naru_index_before(end), skippable) {
                return SubjectPredicate::Head(at);
            }
            at = end;
        } else if let Some(end) = quoted_span_end(tokens, at) {
            at = end;
        } else if ends_clause_without_predicate(token) {
            return elided_at(at);
        } else if leaves_subject_clause(tokens, at) {
            return SubjectPredicate::OtherClause;
        } else if let Some(modifier_len) = adverbial_modifier_len(tokens, at) {
            at += modifier_len;
        } else if is_before_clause_predicate(token) {
            argument_seen |= is_clause_argument(token);
            at += 1;
        } else if is_attributive_after_argument(tokens, at, skippable) {
            at += 1;
        } else {
            return SubjectPredicate::Head(at);
        }
    }
    elided_at(at)
}

fn is_go_prefixed_predicate(tokens: &[Token], head: usize) -> bool {
    let stem_at = if tokens[head].is_da_or_desu_aux() { head.saturating_sub(1) } else { head };
    let stem = &tokens[stem_at];
    let go_before = tokens[..stem_at].last().is_some_and(Token::is_go_prefix);
    go_before && (stem.is(pos::ADJECTIVE) || stem.is(pos::ADJECTIVAL_NOUN_LIKE))
}

fn hou_subject_predicate_is_honorific(tokens: &[Token], hou: usize) -> bool {
    let policy = AttributivePolicy::SkipAfterArgument;
    let SubjectPredicate::Head(head) = hou_subject_predicate(tokens, hou, policy) else {
        return false;
    };
    match honorific_ni_naru_end(tokens, head) {
        Some(end) => chain_is_subject_predicate_head(tokens, end),
        None => chain_has_honorific_lexeme(tokens, head) || is_go_prefixed_predicate(tokens, head),
    }
}

fn is_realized_aspect_lemma(token: &Token) -> bool {
    semantic_class::has_untagged(&token.lemma, SemClass::HouRealizedAspectLemma)
}

fn chain_has_realized_aspect(tokens: &[Token], start: usize) -> bool {
    let chain = predicate_chain_from(tokens, start);
    let after_te = |at: usize| at.checked_sub(1).is_some_and(|before| chain[before].is_te_de());
    chain.iter().enumerate().any(|(at, token)| {
        token.is_ta_aux()
            || (is_realized_aspect_lemma(token) && (token.is(pos::AUX_VERB) || after_te(at)))
    })
}

fn is_identified_person(token: &Token) -> bool {
    is_honored_person_noun(token)
        || super::reading::is_name_honorific(token)
        || token.is(pos::NOUN_PROPER_PERSON)
}

fn is_suffix_of_class(token: &Token, class: SemClass) -> bool {
    (token.is(pos::SUFFIX) || token.is(pos::NOUN))
        && semantic_class::has_sym(token.surface.sym(), class)
}

fn follows_person_common_noun(before: &[Token]) -> bool {
    before
        .last()
        .is_some_and(|previous| previous.is(pos::NOUN_COMMON) && is_honored_person_noun(previous))
}

fn is_respected_person(head: &[Token]) -> bool {
    let Some((noun, before)) = head.split_last() else {
        return false;
    };
    is_suffix_of_class(noun, SemClass::RespectfulNameSuffix)
        || (is_suffix_of_class(noun, SemClass::PersonNounRespectfulSuffix)
            && follows_person_common_noun(before))
        || semantic_class::is_honored_title(noun)
        || before.last().is_some_and(Token::is_go_prefix)
}

fn is_identification_copula_at(tokens: &[Token], at: usize) -> bool {
    let identified = tokens[..at].iter().rev().find(|token| !token.is(pos::BRACKET));
    tokens[at].is_da_or_desu_aux() && identified.is_some_and(is_identified_person)
}

fn predicate_head_realizes_event(tokens: &[Token], head: usize) -> bool {
    let chain_start = honorific_ni_naru_end(tokens, head).map_or(head, naru_index_before);
    chain_has_realized_aspect(tokens, chain_start)
        || is_identification_copula_at(tokens, head)
}

fn hou_subject_predicate_realizes_event(tokens: &[Token], hou: usize) -> bool {
    match hou_subject_predicate(tokens, hou, AttributivePolicy::FirstPredicate) {
        SubjectPredicate::Head(head) => predicate_head_realizes_event(tokens, head),
        SubjectPredicate::Elided { names_person } => names_person,
        SubjectPredicate::OtherClause => false,
    }
}

fn is_proposition_demonstrative(token: &Token) -> bool {
    token.is(pos::ADNOMINAL)
        && semantic_class::has_untagged(&token.lemma, SemClass::HouPropositionDemonstrative)
}

fn is_unmarked_kanji_hou_before_ga(tokens: &[Token], hou: usize) -> bool {
    let token = &tokens[hou];
    is_hou_noun_at(tokens, hou)
        && token.surface.as_ref() == "方"
        && token.mark.hou() == HouSense::Unknown
        && tokens.get(hou + 1).is_some_and(|ga| ga.is_surface(pos::CASE_PARTICLE, "が"))
}

fn demonstrative_hou_sense(tokens: &[Token], hou: usize) -> Option<HouSense> {
    let demonstrative = tokens.get(hou.checked_sub(1)?)?;
    if !(is_proposition_demonstrative(demonstrative)
        && is_unmarked_kanji_hou_before_ga(tokens, hou))
    {
        return None;
    }
    let reads_person = hou_subject_predicate_is_honorific(tokens, hou)
        || (!hou_clause_has_comparison_yori(tokens, hou)
            && hou_subject_predicate_realizes_event(tokens, hou));
    Some(if reads_person { HouSense::Person } else { HouSense::Side })
}

fn hou_predicate_evidence_holds(tokens: &[Token], hou: usize) -> bool {
    is_plain_subject_hou(tokens, hou) && hou_subject_predicate_is_honorific(tokens, hou)
}

fn hou_compound_names_person(tokens: &[Token], hou: usize) -> bool {
    is_honorific_headcount(&tokens[..hou])
        || crate::noun_class::spanning_noun_classes(&tokens[..=hou]).contains(&NounClass::Person)
}

fn is_honorific_headcount(before: &[Token]) -> bool {
    matches!(
        before,
        [.., prefix, numeral]
            if prefix.is_lemma(pos::PREFIX, "御") && numeral.is(pos::NOUN_NUMERAL)
    )
}

fn person_evidence_unless(
    tokens: &[Token],
    hou: usize,
    comparison_vetoes: impl Fn() -> bool,
) -> HouPersonEvidence {
    match tokens[hou].mark.hou() {
        HouSense::Person if !comparison_vetoes() => HouPersonEvidence::Mark,
        HouSense::Unknown
            if hou_predicate_evidence_holds(tokens, hou) && !comparison_vetoes() =>
        {
            HouPersonEvidence::HonorificPredicate
        }
        HouSense::Unknown if hou_copula_reading(tokens, hou) == Some(HouCopulaReading::Person) => {
            HouPersonEvidence::Copula
        }
        HouSense::Unknown if hou_compound_names_person(tokens, hou) && !comparison_vetoes() => {
            HouPersonEvidence::CompoundClass
        }
        HouSense::Person | HouSense::Unknown | HouSense::Side => HouPersonEvidence::None,
    }
}

fn live_person_evidence(tokens: &[Token], hou: usize) -> HouPersonEvidence {
    person_evidence_unless(tokens, hou, || hou_clause_reads_comparison(tokens, hou))
}

fn hou_person_evidence_at(tokens: &[Token], hou: usize) -> HouPersonEvidence {
    match tokens[hou].mark.hou_reading().settled {
        Some(settled) => settled.person_evidence,
        None => live_person_evidence(tokens, hou),
    }
}

pub fn hou_reads_person(tokens: &[Token], hou: usize) -> bool {
    hou_person_evidence_at(tokens, hou).reads_person()
}

fn comparison_settled_side(token: &Token) -> bool {
    token.mark.hou_reading().settled.is_some_and(|settled| {
        settled.sense == HouSense::Side && settled.comparison.settle_veto
    })
}

pub fn hou_side_evidenced(tokens: &[Token], hou: usize) -> bool {
    let token = &tokens[hou];
    is_hou_noun_at(tokens, hou)
        && (token.hou_sense() == HouSense::Side || comparison_settled_side(token))
}

fn hou_comparison_yori_at(tokens: &[Token], hou: usize) -> bool {
    match tokens.get(hou).and_then(|token| token.mark.hou_reading().settled) {
        Some(settled) => settled.comparison.yori,
        None => hou_clause_has_comparison_yori(tokens, hou),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HouCopulaReading {
    Person,
    Degree,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CopulaClosing {
    Final,
    EvidenceOnly,
}

pub fn hou_copula_reading(tokens: &[Token], hou: usize) -> Option<HouCopulaReading> {
    match tokens[hou].mark.hou_reading().degree {
        HouCopulaSettle::Person => Some(HouCopulaReading::Person),
        HouCopulaSettle::Degree => Some(HouCopulaReading::Degree),
        HouCopulaSettle::NotComputed
        | HouCopulaSettle::OutsideFrame
        | HouCopulaSettle::NoEvidence => None,
    }
}

fn settled_copula(reading: Option<HouCopulaReading>) -> HouCopulaSettle {
    match reading {
        Some(HouCopulaReading::Person) => HouCopulaSettle::Person,
        Some(HouCopulaReading::Degree) => HouCopulaSettle::Degree,
        None => HouCopulaSettle::NoEvidence,
    }
}

fn copula_reading_in_frame(
    tokens: &[Token],
    frame: &CopulaFrame,
    hou: usize,
    closing: CopulaClosing,
) -> Option<HouCopulaReading> {
    match closing {
        CopulaClosing::EvidenceOnly if !is_written_hou(&tokens[hou]) => {
            frame.reads_degree(tokens).then_some(HouCopulaReading::Degree)
        }
        CopulaClosing::EvidenceOnly => copula_evidence(tokens, frame),
        CopulaClosing::Final if !is_written_hou(&tokens[hou]) => Some(HouCopulaReading::Degree),
        CopulaClosing::Final => Some(
            copula_evidence(tokens, frame)
                .unwrap_or_else(|| copula_default_reading(tokens, frame, hou + 1)),
        ),
    }
}

fn copula_evidence(tokens: &[Token], frame: &CopulaFrame) -> Option<HouCopulaReading> {
    let subjects = frame.subjects;
    [
        frame.is_honorific(tokens).then_some(HouCopulaReading::Person),
        frame.has_degree_cue(tokens).then_some(HouCopulaReading::Degree),
        subjects.copula_reading(),
        subjects.inner_names_person().then_some(HouCopulaReading::Person),
        subjects.copula_is_first_person().then_some(HouCopulaReading::Degree),
        frame
            .has_adverb(tokens, HouAdverbClass::Intensifier)
            .then_some(HouCopulaReading::Person),
        subjects.inner_is_non_person().then_some(HouCopulaReading::Degree),
    ]
    .into_iter()
    .flatten()
    .next()
}

fn copula_default_reading(
    tokens: &[Token],
    frame: &CopulaFrame,
    copula: usize,
) -> HouCopulaReading {
    let polite = match &frame.quote {
        CopulaQuote::Unquoted => copula_is_polite_itself(tokens, copula),
        CopulaQuote::Quoted { predicate } => predicate
            .as_ref()
            .is_some_and(|predicate| quoted_predicate_is_polite(tokens, predicate.clone())),
    };
    if polite { HouCopulaReading::Person } else { HouCopulaReading::Degree }
}

fn hou_copula_closing(tokens: &[Token], hou: usize) -> Option<CopulaClosing> {
    let modifier_end = tokens.get(hou.checked_sub(1)?)?;
    let is_open_hou = is_hou_noun_at(tokens, hou) && tokens[hou].mark.hou() == HouSense::Unknown;
    if !(is_open_hou && is_copula_frame_left(modifier_end)) {
        return None;
    }
    copula_closing(tokens, hou + 1)
}

fn is_copula_frame_left(token: &Token) -> bool {
    token.is_plain_adnominal_predicate()
        || is_adnominal_adjectival_suffix(token)
        || is_non_demonstrative_adnominal(token)
}

fn is_adnominal_adjectival_suffix(token: &Token) -> bool {
    token.is(pos::SUFFIX_ADJECTIVAL) && token.form.is_plain(JaForm::Adnominal)
}

fn is_non_demonstrative_adnominal(token: &Token) -> bool {
    token.is(pos::ADNOMINAL) && !is_demonstrative_adnominal(token) && !is_genitive_adnominal(token)
}

fn is_genitive_adnominal(token: &Token) -> bool {
    token.lemma.sense_free().ends_with('の')
}

fn is_demonstrative_adnominal(token: &Token) -> bool {
    is_proposition_demonstrative(token)
        || token.is_deictic_adnominal_lemma()
        || Demonstrative::from_you_lemma(token.lemma.sense_free()).is_some()
}

fn copula_closing(tokens: &[Token], at: usize) -> Option<CopulaClosing> {
    let copula = tokens.get(at).filter(|token| token.is_da_or_desu_aux())?;
    if semantic_class::has_sym(copula.surface_sym(), SemClass::HouCopulaConnectiveSurface) {
        return connective_de_closing(tokens, at);
    }
    let negative =
        semantic_class::has_sym(copula.surface_sym(), SemClass::HouCopulaNegativeSurface);
    let closing = if negative { CopulaClosing::EvidenceOnly } else { CopulaClosing::Final };
    if quote_predicate_start(tokens, at).is_some() {
        return Some(closing);
    }
    closing_before_follower(tokens, at, closing)
}

fn connective_de_closing(tokens: &[Token], de: usize) -> Option<CopulaClosing> {
    let next = tokens.get(de + 1)?;
    if next.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る") {
        return polite_run_closing(tokens, de + 1);
    }
    if next.is_lemma(pos::VERB_NON_INDEPENDENT, "有る") {
        return aru_closing(tokens, de + 1);
    }
    let negated_topic = next.is_surface(pos::BINDING_PARTICLE, "は")
        && negative_predicate_starts(tokens, de + 2);
    negated_topic.then_some(CopulaClosing::EvidenceOnly)
}

fn aru_closing(tokens: &[Token], aru: usize) -> Option<CopulaClosing> {
    let form = tokens[aru].form;
    if tokens.get(aru + 1).is_some_and(Token::is_masu) {
        polite_run_closing(tokens, aru)
    } else if form.is(JaForm::Continuative) {
        Some(CopulaClosing::EvidenceOnly)
    } else if form.function.ends_clause() {
        closing_before_follower(tokens, aru, CopulaClosing::Final)
    } else {
        None
    }
}

fn polite_run_closing(tokens: &[Token], stem: usize) -> Option<CopulaClosing> {
    if tokens.get(stem + 1).is_some_and(Token::is_masu_mase) {
        return Some(CopulaClosing::EvidenceOnly);
    }
    closing_before_follower(tokens, masu_run_end(tokens, stem), CopulaClosing::Final)
}

fn masu_run_end(tokens: &[Token], stem: usize) -> usize {
    stem + tokens[stem + 1..].iter().take_while(|token| token.is_masu()).count()
}

fn negative_predicate_starts(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_some_and(|token| {
        token.is_nai()
            || (token.is_polite_existence_stem()
                && tokens.get(at + 1).is_some_and(Token::is_masu_mase))
    })
}

fn closing_before_follower(
    tokens: &[Token],
    end: usize,
    closing: CopulaClosing,
) -> Option<CopulaClosing> {
    match tokens.get(end + 1) {
        Some(next) if next.is_surface(pos::CONJUNCTIVE_PARTICLE, "て") => {
            Some(CopulaClosing::EvidenceOnly)
        }
        Some(next) if matches!(next.surface.as_ref(), "と" | "って") => None,
        _ => Some(closing),
    }
}

fn quote_predicate_start(tokens: &[Token], copula: usize) -> Option<usize> {
    let quote = tokens.get(copula + 1)?;
    let start = copula + 2;
    let concessive = quote.is_surface(pos::CASE_PARTICLE, "と")
        && tokens.get(start).is_some_and(|next| next.is_lemma(pos::VERB, "する"));
    (tokens[copula].is_da_aux() && quote.is_quote_particle() && !concessive).then_some(start)
}

fn copula_is_polite_itself(tokens: &[Token], copula: usize) -> bool {
    let token = &tokens[copula];
    token.has_desu_lemma() || token.surface.as_ref() == "な" || de_closing_is_polite(tokens, copula)
}

fn de_closing_is_polite(tokens: &[Token], copula: usize) -> bool {
    tokens.get(copula + 1).is_some_and(|next| {
        next.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る")
            || (next.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
                && tokens.get(copula + 2).is_some_and(Token::is_masu))
    })
}

fn quoted_predicate_is_polite(tokens: &[Token], predicate: Range<usize>) -> bool {
    predicate.into_iter().find(|&at| tokens[at].is(pos::VERB)).is_some_and(|verb| {
        tokens[verb..]
            .iter()
            .take_while(|token| token.continues_verb_chain())
            .any(|token| token.is_desu_aux() || token.is_masu())
            || chain_has_honorific_lexeme(tokens, verb)
    })
}

fn clause_start_before(tokens: &[Token], hou: usize) -> usize {
    tokens[..hou].iter().rposition(ends_hou_clause).map_or(0, |at| at + 1)
}

struct FrameTree {
    segments: Vec<Bunsetsu>,
    kakari: KakariTree,
}

impl FrameTree {
    fn of(grammar: &GrammarTokens, document: &NormalizedDocument, dictionary: &Dictionary) -> Self {
        let LineFacts { segments, flags, .. } =
            LineFacts::of(&grammar.tokens, grammar.view(document), dictionary);
        Self { segments, kakari: flags.into_kakari() }
    }

    fn segment_at(&self, token: usize) -> Option<usize> {
        let index = self.segments.partition_point(|segment| segment.span.end <= token);
        self.segments.get(index).filter(|segment| segment.span.start <= token).map(|_| index)
    }

    fn settle(&self, tokens: &[Token], hou: usize, closing: CopulaClosing) -> HouCopulaSettle {
        let Some(root) = self.segment_at(hou) else {
            return HouCopulaSettle::NoEvidence;
        };
        let frame = CopulaFrame::of(tokens, &self.segments, &self.kakari, root, closing);
        settled_copula(copula_reading_in_frame(tokens, &frame, hou, closing))
    }
}

enum CopulaQuote {
    Unquoted,
    Quoted { predicate: Option<Range<usize>> },
}

struct CopulaFrame {
    spans: Vec<Range<usize>>,
    runs: Vec<Range<usize>>,
    subjects: CopulaSubjects,
    quote: CopulaQuote,
}

impl CopulaFrame {
    fn of(
        tokens: &[Token],
        segments: &[Bunsetsu],
        kakari: &KakariTree,
        root: usize,
        closing: CopulaClosing,
    ) -> Self {
        let region = FrameRegion::of(tokens, segments, kakari, root);
        let spans: Vec<Range<usize>> = region
            .all()
            .iter()
            .map(|&index| segment_tokens(&segments[index]))
            .collect();
        Self {
            runs: contiguous_runs(&spans),
            spans,
            subjects: region.subjects(tokens, segments, kakari, closing),
            quote: copula_quote(tokens, segments, kakari, root),
        }
    }

    fn is_honorific(&self, tokens: &[Token]) -> bool {
        self.spans.iter().any(|span| span_is_honorific(tokens, span))
    }

    fn has_adverb(&self, tokens: &[Token], wanted: HouAdverbClass) -> bool {
        self.runs.iter().any(|run| run_has_hou_adverb(tokens, run.clone(), wanted))
    }

    fn has_degree_yori(&self, tokens: &[Token]) -> bool {
        self.spans
            .iter()
            .flat_map(|span| span.clone())
            .any(|at| is_comparison_yori_at(tokens, at) && !is_superlative_yori_at(tokens, at))
    }

    fn has_degree_cue(&self, tokens: &[Token]) -> bool {
        self.has_adverb(tokens, HouAdverbClass::RelativeDegree) || self.has_degree_yori(tokens)
    }

    fn reads_degree(&self, tokens: &[Token]) -> bool {
        self.has_degree_cue(tokens) || self.subjects.reads_degree()
    }
}

fn segment_tokens(segment: &Bunsetsu) -> Range<usize> {
    segment.span.start..segment.span.end
}

fn contiguous_runs(spans: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for span in spans {
        match runs.last_mut() {
            Some(run) if run.end == span.start => run.end = span.end,
            _ => runs.push(span.clone()),
        }
    }
    runs
}

fn is_clause_level_link(kakari: &KakariTree, segment: usize) -> bool {
    kakari.link(segment) == Some(Link::Adverbial(Level::D))
}

fn frame_dependents(kakari: &KakariTree, segment: usize) -> Vec<usize> {
    kakari
        .dependents(segment)
        .filter(|&dependent| !is_clause_level_link(kakari, dependent))
        .collect()
}

fn is_particled_argument(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let ends_in_argument_particle = segment
        .function(tokens)
        .last()
        .is_some_and(|last| last.is(pos::PARTICLE) && !last.is(pos::CONJUNCTIVE_PARTICLE));
    segment.kind == BunsetsuKind::Nominal
        && ends_in_argument_particle
        && !tokens[segment_tokens(segment)].iter().any(Token::is_da_or_desu_aux)
}

fn frame_descent(
    tokens: &[Token],
    segments: &[Bunsetsu],
    kakari: &KakariTree,
    roots: Vec<usize>,
) -> Vec<usize> {
    let mut region = Vec::new();
    let mut pending = roots;
    while let Some(segment) = pending.pop() {
        region.push(segment);
        if !is_particled_argument(tokens, &segments[segment]) {
            pending.extend(frame_dependents(kakari, segment));
        }
    }
    region.sort_unstable();
    region
}

fn covers_frame(
    segments: &[Bunsetsu],
    kakari: &KakariTree,
    skipper: usize,
    root: usize,
) -> bool {
    let landing = kakari.head(skipper);
    let mut candidate =
        (skipper + 1..segments.len()).find(|&next| kakari.link(next) != Some(Link::None));
    while let Some(passed) = candidate {
        if passed == root {
            return true;
        }
        if Some(passed) == landing {
            return false;
        }
        candidate = kakari.head(passed).filter(|&head| head > passed);
    }
    false
}

fn covering_skippers(segments: &[Bunsetsu], kakari: &KakariTree, root: usize) -> Vec<usize> {
    let ancestors = std::iter::successors(kakari.head(root), |&head| {
        kakari.head(head).filter(|&next| next > head)
    });
    ancestors
        .flat_map(|ancestor| kakari.dependents(ancestor))
        .filter(|&skipper| {
            skipper < root
                && !is_clause_level_link(kakari, skipper)
                && covers_frame(segments, kakari, skipper, root)
        })
        .collect()
}

fn leading_adverbs(segments: &[Bunsetsu], kakari: &KakariTree, skipper: usize) -> Vec<usize> {
    let landing = kakari.head(skipper);
    (0..skipper)
        .rev()
        .take_while(|&before| {
            segments[before].kind == BunsetsuKind::Adverbial && kakari.head(before) == landing
        })
        .collect()
}

fn modifier_predicates(segments: &[Bunsetsu], kakari: &KakariTree, root: usize) -> Vec<usize> {
    kakari
        .dependents(root)
        .filter(|&dependent| {
            segments[dependent].kind == BunsetsuKind::Predicate
                && kakari.link(dependent) == Some(Link::Adnominal)
        })
        .collect()
}

fn leftmost_descendant(kakari: &KakariTree, segment: usize) -> usize {
    kakari
        .dependents(segment)
        .map(|dependent| leftmost_descendant(kakari, dependent))
        .fold(segment, usize::min)
}

fn before_modifier_clauses(segments: &[Bunsetsu], kakari: &KakariTree, root: usize) -> Vec<usize> {
    modifier_predicates(segments, kakari, root)
        .into_iter()
        .filter_map(|predicate| leftmost_descendant(kakari, predicate).checked_sub(1))
        .collect()
}

struct FrameRegion {
    direct: Vec<usize>,
    inside: Vec<usize>,
    skippers: Vec<usize>,
    outside: Vec<usize>,
    before_modifier: Vec<usize>,
}

impl FrameRegion {
    fn of(tokens: &[Token], segments: &[Bunsetsu], kakari: &KakariTree, root: usize) -> Self {
        let direct = frame_dependents(kakari, root);
        let mut skippers = covering_skippers(segments, kakari, root);
        let adverbs: Vec<usize> = skippers
            .iter()
            .flat_map(|&skipper| leading_adverbs(segments, kakari, skipper))
            .collect();
        skippers.extend(adverbs);
        skippers.sort_unstable();
        skippers.dedup();
        Self {
            inside: frame_descent(tokens, segments, kakari, direct.clone()),
            outside: frame_descent(tokens, segments, kakari, skippers.clone()),
            before_modifier: before_modifier_clauses(segments, kakari, root),
            direct,
            skippers,
        }
    }

    fn all(&self) -> Vec<usize> {
        let mut all: Vec<usize> = self.inside.iter().chain(&self.outside).copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    fn subjects(
        &self,
        tokens: &[Token],
        segments: &[Bunsetsu],
        kakari: &KakariTree,
        closing: CopulaClosing,
    ) -> CopulaSubjects {
        let mut copula_level = self.direct.clone();
        let mut inner_level: Vec<usize> =
            self.inside.iter().copied().filter(|index| !self.direct.contains(index)).collect();
        if closing == CopulaClosing::Final {
            copula_level.extend(&self.skippers);
            inner_level.extend(
                self.outside.iter().copied().filter(|index| !self.skippers.contains(index)),
            );
        }
        let modifier_subjects: Vec<usize> = self
            .before_modifier
            .iter()
            .copied()
            .filter(|&index| {
                subject_kind(tokens, segments, kakari, index)
                    .is_some_and(SubjectKind::is_non_person_noun)
            })
            .collect();
        copula_level.retain(|index| !modifier_subjects.contains(index));
        inner_level.extend(modifier_subjects);
        CopulaSubjects {
            copula: nearest_subject_kind(tokens, segments, kakari, copula_level),
            inner: nearest_subject_kind(tokens, segments, kakari, inner_level),
        }
    }
}

fn span_is_honorific(tokens: &[Token], span: &Range<usize>) -> bool {
    let starts_chain = |at: &usize| {
        tokens[*at].continues_verb_chain()
            && (*at == span.start || !tokens[*at - 1].continues_verb_chain())
    };
    !span.is_empty()
        && (span.clone().filter(starts_chain).any(|at| chain_has_honorific_lexeme(tokens, at))
            || is_go_prefixed_predicate(tokens, span.end - 1)
            || span_closes_ni_naru(tokens, span))
}

fn span_closes_ni_naru(tokens: &[Token], span: &Range<usize>) -> bool {
    let closes_span = |end: usize| {
        end <= span.end && tokens[end..span.end].iter().all(Token::continues_verb_chain)
    };
    span.clone().any(|at| honorific_ni_naru_end(tokens, at).is_some_and(closes_span))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SubjectKind {
    Thing,
    FirstPerson,
    Person,
    PlainPerson,
    Classified,
    Unclassified,
}

impl SubjectKind {
    fn is_non_person_noun(self) -> bool {
        matches!(self, Self::Classified | Self::Unclassified)
    }

    fn names_person(self) -> bool {
        matches!(self, Self::Person | Self::PlainPerson)
    }
}

#[derive(Clone, Copy, Default)]
struct CopulaSubjects {
    copula: Option<SubjectKind>,
    inner: Option<SubjectKind>,
}

impl CopulaSubjects {
    fn copula_reading(self) -> Option<HouCopulaReading> {
        match self.copula? {
            SubjectKind::Person => Some(HouCopulaReading::Person),
            SubjectKind::Thing | SubjectKind::Classified => Some(HouCopulaReading::Degree),
            SubjectKind::FirstPerson | SubjectKind::PlainPerson | SubjectKind::Unclassified => None,
        }
    }

    fn copula_is_first_person(self) -> bool {
        self.copula == Some(SubjectKind::FirstPerson)
    }

    fn inner_names_person(self) -> bool {
        self.inner == Some(SubjectKind::Person)
    }

    fn inner_is_non_person(self) -> bool {
        self.inner.is_some_and(|kind| !kind.names_person())
    }

    fn reads_degree(self) -> bool {
        self.copula_is_first_person()
            || self.copula_reading() == Some(HouCopulaReading::Degree)
            || self.inner_is_non_person()
    }
}

struct SubjectSite {
    noun: usize,
    particle: usize,
    after_ni: bool,
}

fn subject_site(tokens: &[Token], segment: &Bunsetsu) -> Option<SubjectSite> {
    let function = &segment.function;
    if function.start >= function.end {
        return None;
    }
    let after_copula =
        function.start + usize::from(tokens[function.start].is_na_surface_copula());
    let nominalized = after_copula < function.end && tokens[after_copula].is_nominalizing_no();
    if after_copula != function.start && !nominalized {
        return None;
    }
    let (noun, marker_start) = if nominalized {
        (after_copula, after_copula + 1)
    } else {
        let noun = function.start.checked_sub(1).filter(|&at| at >= segment.content.start)?;
        (noun, function.start)
    };
    let after_ni = marker_start < function.end
        && !nominalized
        && tokens[marker_start].is_surface(pos::CASE_PARTICLE, "に");
    let particle = marker_start + usize::from(after_ni);
    let marker = tokens.get(particle).filter(|_| particle < function.end)?;
    let is_subject_marker =
        if after_ni { is_ga_mo_wa_particle(marker) } else { is_thing_topic_particle(marker) };
    let only_final_particles_follow =
        tokens[particle + 1..function.end].iter().all(|token| token.is(pos::FINAL_PARTICLE));
    (is_subject_marker && only_final_particles_follow).then_some(SubjectSite {
        noun,
        particle,
        after_ni,
    })
}

fn non_person_subject_kind(noun: &Token) -> SubjectKind {
    if crate::noun_class::token_noun_classes(noun).is_empty() {
        SubjectKind::Unclassified
    } else {
        SubjectKind::Classified
    }
}

fn subject_kind(
    tokens: &[Token],
    segments: &[Bunsetsu],
    kakari: &KakariTree,
    index: usize,
) -> Option<SubjectKind> {
    let site = subject_site(tokens, &segments[index])?;
    let noun = &tokens[site.noun];
    let particle = &tokens[site.particle];
    let koto_modifier_is = |names: fn(&[Token]) -> bool| {
        noun.lemma_base() == "事"
            && koto_genitive_modifier_is(tokens, segments, kakari, index, names)
    };
    let names_person = is_identified_person(noun) || koto_modifier_is(content_names_person);
    if !site.after_ni && is_first_person_token(noun) && is_first_person_topic_particle(particle) {
        Some(SubjectKind::FirstPerson)
    } else if names_person {
        let respected =
            is_respected_person(&tokens[..=site.noun]) || koto_modifier_is(is_respected_person);
        let kind = if respected { SubjectKind::Person } else { SubjectKind::PlainPerson };
        (!site.after_ni && is_person_subject_particle(particle)).then_some(kind)
    } else if !site.after_ni && is_thing_topic_head(tokens, site.noun) {
        Some(SubjectKind::Thing)
    } else if is_ga_mo_wa_particle(particle)
        && noun.is(pos::NOUN)
        && !noun.is(pos::ADVERBIAL_CAPABLE)
    {
        Some(non_person_subject_kind(noun))
    } else {
        None
    }
}

fn nearest_subject_kind(
    tokens: &[Token],
    segments: &[Bunsetsu],
    kakari: &KakariTree,
    mut candidates: Vec<usize>,
) -> Option<SubjectKind> {
    candidates.sort_unstable_by(|left, right| right.cmp(left));
    candidates.into_iter().find_map(|index| subject_kind(tokens, segments, kakari, index))
}

fn koto_genitive_modifier_is(
    tokens: &[Token],
    segments: &[Bunsetsu],
    kakari: &KakariTree,
    koto: usize,
    names: fn(&[Token]) -> bool,
) -> bool {
    kakari.dependents(koto).any(|dependent| {
        let modifier = &segments[dependent];
        matches!(modifier.function(tokens), [no] if no.is_surface(pos::CASE_PARTICLE, "の"))
            && names(modifier.content(tokens))
    })
}

fn content_names_person(content: &[Token]) -> bool {
    koto_is_person(content) || content.last().is_some_and(is_identified_person)
}

fn quote_closes_segment(tokens: &[Token], segments: &[Bunsetsu], root: usize) -> bool {
    let ends_in_quote = match &tokens[segment_tokens(&segments[root])] {
        [.., quote, say] if say.is_say_verb() => quote.is_quote_particle(),
        [.., last] => last.is_quote_particle(),
        [] => false,
    };
    ends_in_quote
        || segments[root + 1..]
            .iter()
            .find(|next| next.event().is_none())
            .is_some_and(|next| tokens.get(next.span.start).is_some_and(Token::is_quote_particle))
}

fn is_nominalized_noun(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment
        .content(tokens)
        .last()
        .is_some_and(|last| last.is_nominalizing_no() || last.lemma_base() == "事")
}

fn copula_quote(
    tokens: &[Token],
    segments: &[Bunsetsu],
    kakari: &KakariTree,
    root: usize,
) -> CopulaQuote {
    if !quote_closes_segment(tokens, segments, root) {
        return CopulaQuote::Unquoted;
    }
    let quoting_segment = |head: usize| {
        if is_nominalized_noun(tokens, &segments[head]) { kakari.head(head) } else { Some(head) }
    };
    let predicate = kakari
        .head(root)
        .and_then(quoting_segment)
        .map(|index| segment_tokens(&segments[index]));
    CopulaQuote::Quoted { predicate }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HouAdverbClass {
    RelativeDegree,
    Intensifier,
}

const HOU_ADVERB_CLASSES: [(SemClass, HouAdverbClass); 2] = [
    (SemClass::HouRelativeDegreeAdverb, HouAdverbClass::RelativeDegree),
    (SemClass::HouIntensifierAdverb, HouAdverbClass::Intensifier),
];

struct HouAdverbRun {
    end: usize,
    class: HouAdverbClass,
}

fn hou_adverb_class_of(span: &str) -> Option<HouAdverbClass> {
    HOU_ADVERB_CLASSES
        .iter()
        .find_map(|&(class, kind)| semantic_class::has(span, class).then_some(kind))
}

fn longest_hou_adverb_run(tokens: &[Token], start: usize, end: usize) -> Option<HouAdverbRun> {
    let mut span = String::new();
    let mut longest = None;
    for (offset, token) in tokens[start..end].iter().enumerate() {
        span.push_str(token.surface.as_ref());
        if let Some(class) = hou_adverb_class_of(&span) {
            longest = Some(HouAdverbRun { end: start + offset + 1, class });
        }
    }
    longest
}

fn run_has_hou_adverb(tokens: &[Token], run: Range<usize>, wanted: HouAdverbClass) -> bool {
    let mut at = run.start;
    while at < run.end {
        match longest_hou_adverb_run(tokens, at, run.end) {
            Some(found) if found.class == wanted => return true,
            Some(found) => at = found.end,
            None => at += 1,
        }
    }
    false
}

fn is_thing_topic_particle(token: &Token) -> bool {
    is_ga_mo_wa_particle(token) || token.is_surface(pos::ADVERBIAL_PARTICLE, "って")
}

fn is_thing_topic_head(tokens: &[Token], at: usize) -> bool {
    tokens[at].is_nominalizing_no()
        || tokens[at].lemma_base() == "事"
        || (tokens[at].is(pos::PRONOUN)
            && semantic_class::has_exact_lemma(&tokens[at], SemClass::DeicticThingPronoun))
}

fn is_first_person_topic_particle(token: &Token) -> bool {
    token.is_ha_or_mo() || token.is_surface(pos::ADVERBIAL_PARTICLE, "って")
}

fn is_person_subject_particle(token: &Token) -> bool {
    token.is_surface(pos::CASE_PARTICLE, "が") || token.is_ha_or_mo()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HouPersonModifier {
    Counted,
    Honorific,
    Role,
    Collective,
    HonorificPredicate,
}

pub fn hou_modifier_is_person(tokens: &[Token], hou: usize) -> bool {
    matches!(
        &tokens[..hou],
        [.., head, no]
            if no.is_surface(pos::CASE_PARTICLE, "の")
                && (is_honored_person_noun(head) || super::reading::is_name_honorific(head))
    )
}

pub fn is_people_counter(unit: &Token) -> bool {
    super::reading::is_counter_pos(unit)
        && crate::transfer::rewrite_table::CommonList::PeopleCounterLemmas
            .contains(unit.lemma_base())
}

pub fn hou_person_modifier(tokens: &[Token], hou: usize) -> HouPersonModifier {
    let before = &tokens[..hou];
    let counted = matches!(
        before,
        [.., numeral, unit, no]
            if numeral.is(pos::NOUN_NUMERAL)
                && is_people_counter(unit)
                && no.is_surface(pos::CASE_PARTICLE, "の")
    );
    if counted {
        HouPersonModifier::Counted
    } else if before.iter().rev().take(HONORIFIC_PREFIX_REACH).any(Token::is_go_prefix) {
        HouPersonModifier::Honorific
    } else if matches!(
        hou_person_evidence_at(tokens, hou),
        HouPersonEvidence::Mark | HouPersonEvidence::CompoundClass
    ) {
        marked_person_modifier(tokens, hou)
    } else {
        HouPersonModifier::HonorificPredicate
    }
}

fn marked_person_modifier(tokens: &[Token], hou: usize) -> HouPersonModifier {
    if hou_modifier_is_people_quantity(tokens, hou) {
        HouPersonModifier::Collective
    } else if hou_predicate_evidence_holds(tokens, hou) {
        HouPersonModifier::HonorificPredicate
    } else {
        HouPersonModifier::Role
    }
}

fn is_people_quantity_beyond_wlsp(token: &Token) -> bool {
    crate::transfer::rewrite_table::CommonList::PeopleQuantityBeyondWlsp
        .contains_untagged(&token.lemma)
}

fn has_people_quantity_facet(tokens: &[Token], index: usize) -> bool {
    crate::noun_facet::token_has_noun_facet(
        tokens,
        index,
        &crate::noun_facet::facet_ids(std::iter::once(PEOPLE_QUANTITY_FACET)),
    )
}

fn hou_modifier_is_people_quantity(tokens: &[Token], hou: usize) -> bool {
    match &tokens[..hou] {
        [.., quantity, no] if no.is_surface(pos::CASE_PARTICLE, "の") => {
            is_people_quantity_beyond_wlsp(quantity) || has_people_quantity_facet(tokens, hou - 2)
        }
        [.., merged] => is_people_quantity_beyond_wlsp(merged),
        [] => false,
    }
}

fn predicate_after_hou_reads_comparison(tokens: &[Token], predicate_start: usize) -> bool {
    let head = predicate_head_index(tokens, predicate_start);
    let hou = hou_index_before(tokens, predicate_start);
    let personal_modifier = is_personal_pronoun_genitive(&tokens[..hou]);
    let verb_head = tokens.get(head).is_some_and(|token| token.is(pos::VERB));
    hou_comparison_yori_at(tokens, hou)
        || (!is_ii_at(tokens, head)
            && (is_gradable_head(tokens, head) || (verb_head && !personal_modifier)))
}

pub fn comparative_prefix_applies(tokens: &[Token], predicate_start: usize) -> bool {
    let head = predicate_head_index(tokens, predicate_start);
    let hou = hou_index_before(tokens, predicate_start);
    let suru_noun_verb =
        is_suru_noun_verb_at(tokens, head) && !is_honored_person_genitive(&tokens[..hou]);
    !is_ii_at(tokens, head)
        && (predicate_after_hou_reads_comparison(tokens, predicate_start) || suru_noun_verb)
        && (hou_comparison_yori_at(tokens, hou) || !is_existence_predicate_at(tokens, head))
        && !degree_adverb_run_has_more_adverb(tokens, predicate_start)
}

fn has_adverb_class(token: &Token, class: SemClass) -> bool {
    token.is(pos::ADVERB) && semantic_class::has_untagged(&token.lemma, class)
}

fn is_degree_class_adverb(token: &Token) -> bool {
    [
        SemClass::ComparativeMuchAdverb,
        SemClass::ComparativeMoreAdverb,
        SemClass::ComparativeDegreeAdverb,
    ]
    .into_iter()
    .any(|class| has_adverb_class(token, class))
}

fn is_degree_intensifier_at(tokens: &[Token], index: usize) -> bool {
    tokens
        .get(index)
        .is_some_and(|token| has_adverb_class(token, SemClass::ComparativeDegreeIntensifier))
        && tokens
            .get(index + 1)
            .is_some_and(|token| has_adverb_class(token, SemClass::ComparativeIntensifierFollower))
}

fn clause_tail_negated(tokens: &[Token], from: usize) -> bool {
    let tail = tokens.get(from..).unwrap_or_default();
    let clause_end = tail
        .iter()
        .position(|token| token.is_sentence_break_mark() || token.is(pos::COMMA))
        .unwrap_or(tail.len());
    segment_negated(&tail[..clause_end])
}

pub fn is_polarity_adverb(token: &Token) -> bool {
    has_adverb_class(token, SemClass::PolarityComparativeAdverb)
}

fn is_difference_head(tokens: &[Token], index: usize) -> bool {
    tokens
        .get(predicate_head_index(tokens, index))
        .is_some_and(|head| semantic_class::has_untagged(&head.lemma, SemClass::DifferencePredicate))
}

fn is_affirmative_polarity_adverb_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(is_polarity_adverb)
        && !is_difference_head(tokens, index + 1)
        && !clause_tail_negated(tokens, index + 1)
}

pub fn is_comparative_degree_adverb_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(is_degree_class_adverb)
        || is_degree_intensifier_at(tokens, index)
        || is_affirmative_polarity_adverb_at(tokens, index)
}

pub fn is_comparative_much_adverb_at(tokens: &[Token], index: usize) -> bool {
    tokens
        .get(index)
        .is_some_and(|token| has_adverb_class(token, SemClass::ComparativeMuchAdverb))
        || is_affirmative_polarity_adverb_at(tokens, index)
}

fn is_comparative_more_adverb_at(tokens: &[Token], index: usize) -> bool {
    tokens
        .get(index)
        .is_some_and(|token| has_adverb_class(token, SemClass::ComparativeMoreAdverb))
        || is_degree_intensifier_at(tokens, index)
}

fn degree_adverb_run_has_more_adverb(tokens: &[Token], predicate_start: usize) -> bool {
    let before = (0..predicate_start)
        .rev()
        .take_while(|&at| is_comparative_degree_adverb_at(tokens, at));
    let from = (predicate_start..tokens.len())
        .take_while(|&at| is_comparative_degree_adverb_at(tokens, at));
    before.chain(from).any(|at| is_comparative_more_adverb_at(tokens, at))
}

fn is_suru_noun_verb_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(crate::transfer::bunsetsu::is_suru_host)
        && tokens.get(index + 1).is_some_and(is_suru_light_verb)
}

fn is_suru_light_verb(token: &Token) -> bool {
    use crate::transfer::bunsetsu::{is_dekiru_verb, is_nasaru_verb};
    token.is_suru_verb() || is_nasaru_verb(token) || is_dekiru_verb(token)
}

fn hou_index_before(tokens: &[Token], predicate_start: usize) -> usize {
    (0..predicate_start)
        .rev()
        .find(|&at| {
            !tokens[at].is(pos::PARTICLE)
                && !is_comparative_degree_adverb_at(tokens, at)
                && !is_tachi_suffix(&tokens[at])
        })
        .unwrap_or(0)
}

fn genitive_head(modifier: &[Token]) -> Option<&Token> {
    let [before_no @ .., no] = modifier else {
        return None;
    };
    no.is_surface(pos::CASE_PARTICLE, "の")
        .then(|| before_no.iter().rfind(|token| !is_tachi_suffix(token)))
        .flatten()
}

fn is_personal_pronoun_genitive(modifier: &[Token]) -> bool {
    genitive_head(modifier).is_some_and(|head| head.is(pos::PRONOUN) && is_personal_pronoun(head))
}

fn is_person_genitive(modifier: &[Token]) -> bool {
    is_personal_pronoun_genitive(modifier)
        || is_honored_person_genitive(modifier)
        || genitive_head(modifier).is_some_and(is_personal)
}

fn is_honored_person_genitive(modifier: &[Token]) -> bool {
    genitive_head(modifier).is_some_and(is_honored_person_noun)
}

fn is_person_possessed_hou(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let modifier = &tokens[..bunsetsu.content.start];
    is_hou_noun_bunsetsu(tokens, bunsetsu) && is_person_genitive(modifier)
}

fn is_existence_predicate_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(|head| {
        let lemma = head.lemma_untagged();
        let existence_verb = head.is(pos::VERB)
            && semantic_class::has(lemma, SemClass::ExistencePredicateLemma)
            && !has_adjectival_extension_at(tokens, index + 1);
        let nonexistence_adjective = head.is(pos::ADJECTIVE)
            && semantic_class::has(lemma, SemClass::NonexistenceAdjective);
        existence_verb || nonexistence_adjective
    })
}

fn predicate_head_index(tokens: &[Token], from: usize) -> usize {
    from + (from..tokens.len())
        .take_while(|&at| tokens[at].is(pos::PREFIX) || is_comparative_degree_adverb_at(tokens, at))
        .count()
}

pub fn is_adverbial_noun_head(tokens: &[Token], index: usize) -> bool {
    let first = predicate_head_index(tokens, index);
    let head = first
        + tokens
            .iter()
            .skip(first)
            .take_while(|token| token.is(pos::ADNOMINAL))
            .count();
    tokens.get(head).is_some_and(|token| token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
}

pub fn is_gradable_head(tokens: &[Token], index: usize) -> bool {
    let index = predicate_head_index(tokens, index);
    tokens.get(index).is_some_and(|head| {
        head.is(pos::ADJECTIVAL_NOUN)
            || head.is(pos::ADJECTIVE)
            || is_shaped_noun_copula(&tokens[index..])
            || (head.is(pos::VERB) && has_adjectival_extension_at(tokens, index + 1))
    })
}

fn has_adjectival_extension_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(|next| {
        next.is(pos::SUFFIX_ADJECTIVAL) || next.is_lemma(pos::AUX_VERB, "たい")
    })
}

fn is_ii_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(|token| token.lemma.as_ref() == "良い")
}

fn is_shaped_noun_copula(from: &[Token]) -> bool {
    matches!(
        from,
        [noun, copula, ..]
            if noun.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) && copula.is_da_or_desu_aux()
    )
}

pub fn is_hou_koso_bunsetsu(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    hou_head_sense(tokens, bunsetsu) == Some(HouSense::Side)
        && match bunsetsu.function(tokens) {
            [koso] => koso.is_surface(pos::BINDING_PARTICLE, "こそ"),
            [koso, p] => {
                koso.is_surface(pos::BINDING_PARTICLE, "こそ")
                    && (p.is_surface(pos::CASE_PARTICLE, "が") || p.is_lemma(pos::BINDING_PARTICLE, "は"))
            }
            _ => false,
        }
}

pub fn koso_hou_person(content: &[Token]) -> bool {
    content.last().is_some_and(|last| last.is(pos::PRONOUN)) || koto_content_is_person(content)
}

pub fn is_first_person_token(token: &Token) -> bool {
    token.is(pos::PRONOUN) && token.is_first_person_pronoun()
}

fn is_ga_mo_wa_particle(token: &Token) -> bool {
    token.is(pos::PARTICLE) && semantic_class::has_sym(token.surface_sym(), SemClass::GaMoWaSurface)
}

pub fn has_hou_particle(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    matches!(bunsetsu.function(tokens), [particle] if is_ga_mo_wa_particle(particle))
}

pub fn is_kata_bunsetsu(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    hou_head_sense(tokens, bunsetsu) == Some(HouSense::Person)
}

pub fn is_person_hou_bunsetsu(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    hou_noun_head(tokens, bunsetsu).is_some() && hou_reads_person(tokens, bunsetsu.content.start)
}

pub fn has_hou_plural_suffix(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    hou_noun_head(tokens, bunsetsu).is_some() && bunsetsu.content.end - bunsetsu.content.start > 1
}

pub fn is_kata_as_hou_bunsetsu(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    is_kata_bunsetsu(tokens, bunsetsu) && has_hou_particle(tokens, bunsetsu)
}

fn is_tachi_suffix(token: &Token) -> bool {
    token.is(pos::SUFFIX)
        && semantic_class::has_sym(token.surface.sym(), SemClass::PluralSuffixTachi)
}

fn hou_noun_head<'a>(tokens: &'a [Token], bunsetsu: &Bunsetsu) -> Option<&'a Token> {
    if bunsetsu.kind != BunsetsuKind::Nominal {
        return None;
    }
    match bunsetsu.content(tokens) {
        [hou, plural @ ..]
            if hou.is(pos::NOUN)
                && semantic_class::has_sym(hou.lemma.sym(), SemClass::HouNounLemma)
                && plural.iter().all(is_tachi_suffix) =>
        {
            Some(hou)
        }
        _ => None,
    }
}

pub fn is_hou_noun_bunsetsu(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    hou_noun_head(tokens, bunsetsu).is_some()
}

pub fn demonstrative_kata_words(surface: &str) -> Option<&'static str> {
    idiom_value(Idiom::DemonstrativeKata, KeyKind::Surface, surface).map(|row| row.korean)
}

fn is_ability_agent(token: &Token) -> bool {
    is_dative_personal(token)
        && !semantic_class::has_sym(token.surface.sym(), SemClass::AbilityObjectPerson)
        && !semantic_class::has_base(&token.lemma, SemClass::AbilityObjectPerson)
}

fn skill_subject_is_person(content: &[Token]) -> bool {
    content.iter().any(|token| is_personal(token) || is_ability_agent(token))
        || content.last().is_some_and(|token| semantic_class::has_sym(token.surface.sym(), SemClass::HouNoun))
}

fn is_dekiru_resultative(tokens: &[Token], head: &Bunsetsu, next: &Bunsetsu) -> bool {
    let function = next.function(tokens);
    let Some(len) = super::predicate_chain::progressive_prefix_len(function, 0) else {
        return false;
    };
    let negated = super::predicate_chain::te_aux::starts_with_negation(&function[len..]);
    let sahen_ready = head.content(tokens).last().is_some_and(|noun| {
        semantic_class::has_base(&noun.lemma, SemClass::SahenReady)
    });
    head.kind == BunsetsuKind::Nominal && (!negated || sahen_ready)
}

fn is_degree_or_comparison_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let degree_adverb = segment.kind == BunsetsuKind::Adverbial && segment.function.is_empty();
    let comparison = segment.kind == BunsetsuKind::Nominal
        && segment
            .function(tokens)
            .first()
            .is_some_and(|than| than.is_surface(pos::PARTICLE, "より"));
    degree_adverb || comparison || is_quantity_segment(tokens, segment) || is_adverb_with_extent_particle(tokens, segment)
}

fn is_adverb_with_extent_particle(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let content = segment.content(tokens);
    segment.kind != BunsetsuKind::Predicate
        && !content.is_empty()
        && content.first().is_some_and(|first| first.is(pos::ADVERB))
        && content.iter().all(|token| token.is(pos::ADVERB) || token.is(pos::ADVERBIAL_PARTICLE))
        && segment.function(tokens).iter().all(|token| token.is(pos::ADVERBIAL_PARTICLE))
}

fn is_quantity_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let content = segment.content(tokens);
    segment.kind != BunsetsuKind::Predicate
        && content.last().is_some_and(|last| last.is(pos::NOUN_NUMERAL))
        && content.iter().all(|token| token.is(pos::NOUN_NUMERAL) || token.is(pos::SUFFIX))
        && segment.function(tokens).iter().all(|token| token.is(pos::ADVERBIAL_PARTICLE))
}

fn is_contiguous_run(run: &[Bunsetsu]) -> bool {
    run.windows(2).all(|pair| pair[0].span.end == pair[1].span.start)
}

fn contiguous_predicate_index(
    segments: &[Bunsetsu],
    index: usize,
    next_index: usize,
) -> Option<usize> {
    is_contiguous_run(&segments[index..=next_index]).then_some(next_index)
}

fn adjacent_predicate_index(segments: &[Bunsetsu], index: usize) -> Option<usize> {
    let next_index = (index + 1 < segments.len()).then_some(index + 1)?;
    contiguous_predicate_index(segments, index, next_index)
}

fn predicate_index_after_gap(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
) -> Option<usize> {
    let next_index = (index + 1..segments.len())
        .find(|&at| !is_degree_or_comparison_segment(tokens, &segments[at]))?;
    contiguous_predicate_index(segments, index, next_index)
}

fn is_ga_phrase(tokens: &[Token], head: &Bunsetsu) -> bool {
    head.kind == BunsetsuKind::Nominal
        && matches!(head.function(tokens), [ga] if ga.is_surface(pos::CASE_PARTICLE, "が"))
}

fn is_nominalized_ga_clause(tokens: &[Token], head: &Bunsetsu) -> bool {
    head.kind == BunsetsuKind::Predicate
        && matches!(head.function(tokens),
            [.., marker, ga] if is_clause_nominalizer(marker) && ga.is_surface(pos::CASE_PARTICLE, "が"))
}

fn is_clause_nominalizer(token: &Token) -> bool {
    token.is(pos::NOMINALIZING_PARTICLE) || token.is_lemma(pos::PARTICLE, "たり")
}

pub(crate) fn names_judged_person(content: &[Token], judging: &Token) -> bool {
    semantic_class::has(judging.lemma.as_ref(), SemClass::PersonJudgingVerb)
        && !content.iter().any(|token| {
            token.is_first_person_pronoun() || semantic_class::has(token.lemma.as_ref(), SemClass::JudgingGroupLemma)
        })
        && content
            .last()
            .is_some_and(|person| super::is_personal_pronoun(person) || person.lemma.as_ref() == "自分")
}

fn rareru_of_transitive(verb: &Token) -> bool {
    verb.is(pos::VERB)
        && (verb.conjugation_type.is(crate::token::ctype::MODERN_ICHIDAN)
            || verb.conjugation_type.is(crate::token::ctype::SA_IRREGULAR))
        && crate::verb_government::any_frame_has(
            crate::transfer::grammar::headword_government_key_of(verb, false),
            crate::verb_government::SlotSet::ACC,
        )
            .unwrap_or(false)
}

pub fn is_thing_done_by_ability(noun: &[Token], predicate: &[Token]) -> bool {
    predicate.windows(2).any(|pair| pair[1].is_passive_aux() && rareru_of_transitive(&pair[0]))
        && (names_food(noun)
            || !(argument_is_person(noun) || argument_is_actor_group(noun) || skill_subject_is_person(noun)))
}

fn names_food(noun: &[Token]) -> bool {
    noun.last().is_some_and(|last| crate::noun_class::token_noun_classes(last).contains(&NounClass::Food))
}

pub(crate) fn is_rareru_potential(
    tokens: &[Token],
    segments: &[Bunsetsu],
    predicate_index: usize,
    verb: &Token,
) -> bool {
    let predicate = &segments[predicate_index];
    let function = predicate.function(tokens);
    rareru_of_transitive(verb)
        && function.first().is_some_and(|rareru| {
            rareru.is(pos::AUX_VERB)
                && semantic_class::has_exact_lemma(rareru, SemClass::ReruLemma)
                && (rareru.mark.rareru != Some(crate::token::RareruReading::Other)
                    || negated_ability_is_marked(tokens, segments, predicate_index))
        })
        && (function.iter().any(|token| {
            semantic_class::has_exact_lemma(token, SemClass::NroleNaiNuLemma)
                || token.surface.as_ref() == "ませ"
        }) || reads_as_ability_when_affirmed(verb, function))
}

fn reads_as_ability_when_affirmed(verb: &Token, function: &[Token]) -> bool {
    let lemma = verb.lemma.as_ref();
    let Some((rareru, tail)) = function.split_first() else {
        return false;
    };
    (semantic_class::has(lemma, SemClass::RareruPotentialVerb)
        || semantic_class::has(lemma, SemClass::RareruAbilityVerb))
        && !semantic_class::has(lemma, SemClass::RareruThingPassiveVerb)
        && !semantic_class::has(lemma, SemClass::RareruHarmedObjectVerb)
        && (!verb.is_lemma(pos::VERB, "見る") || rareru.form.is(JaForm::Adnominal))
        && tail
            .iter()
            .take_while(|token| !token.is(pos::NOMINALIZING_PARTICLE))
            .all(|token| token.is_masu() || token.is(pos::FINAL_PARTICLE))
}

fn is_desired_transitive_verb(tokens: &[Token], predicate: &Bunsetsu, verb: &Token) -> bool {
    verb.is(pos::VERB)
        && predicate.function(tokens).first().is_some_and(|tai| tai.is_lemma(pos::AUX_VERB, "たい"))
        && crate::verb_government::any_frame_has(
            crate::transfer::grammar::headword_government_key_of(verb, false),
            crate::verb_government::SlotSet::ACC,
        )
            .unwrap_or(false)
}

pub(crate) fn argument_is_person(content: &[Token]) -> bool {
    subject_content_is_person(content)
        || content.iter().any(is_personal)
        || content.last().is_some_and(|last| {
            crate::noun_class::token_noun_classes(last).iter().any(|class| class.is_animate())
        })
}

fn argument_is_actor_group(content: &[Token]) -> bool {
    content.last().is_some_and(|last| {
        let classes = crate::noun_class::token_noun_classes(last);
        classes.iter().any(|class| matches!(class, NounClass::Group | NounClass::Org))
    })
}

fn object_argument_is_person(tokens: &[Token], head: &Bunsetsu) -> bool {
    argument_is_person(head.content(tokens)) || is_person_possessed_hou(tokens, head)
}

const DEKIRU_LEMMA: &str = "出来る";

#[derive(Clone, Copy)]
enum GaPredicateKind {
    SahenPotential,
    PotentialVerb,
    WantedAdjective,
    DesiredTransitive,
    GodanPotential,
    RareruPotential,
}

impl GaPredicateKind {
    const CHECK_ORDER: [Self; 6] = [
        Self::SahenPotential,
        Self::PotentialVerb,
        Self::WantedAdjective,
        Self::DesiredTransitive,
        Self::GodanPotential,
        Self::RareruPotential,
    ];
    const OBJECT_BEFORE_NOUN: [Self; 3] =
        [Self::SahenPotential, Self::GodanPotential, Self::RareruPotential];
}

struct ObjectGaSite<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    index: usize,
    next_index: usize,
    genitive_case: bool,
    last: &'a Token,
    rest: &'a [Token],
}

impl<'a> ObjectGaSite<'a> {
    fn locate(tokens: &'a [Token], segments: &'a [Bunsetsu], index: usize) -> Option<Self> {
        let head = &segments[index];
        let genitive_case = matches!(head.function(tokens), [no] if no.is_no_case_particle());
        let next_index = if genitive_case {
            adjacent_predicate_index(segments, index)?
        } else {
            predicate_index_after_gap(tokens, segments, index)?
        };
        let genitive_head = genitive_case && head.kind == BunsetsuKind::Nominal;
        let ga_head = is_ga_phrase(tokens, head) || is_nominalized_ga_clause(tokens, head);
        if !(genitive_head || ga_head) {
            return None;
        }
        let (last, rest) = segments[next_index].content(tokens).split_last()?;
        Some(Self { tokens, segments, index, next_index, genitive_case, last, rest })
    }

    fn head(&self) -> &'a Bunsetsu {
        &self.segments[self.index]
    }

    fn next(&self) -> &'a Bunsetsu {
        &self.segments[self.next_index]
    }

    fn head_content(&self) -> &'a [Token] {
        self.head().content(self.tokens)
    }

    fn lemma(&self) -> &'a str {
        self.last.lemma.as_ref()
    }

    fn is_dekiru(&self) -> bool {
        self.lemma() == DEKIRU_LEMMA
    }

    fn skipped_between(&self) -> bool {
        self.next_index > self.index + 1
    }

    fn head_noun_can_do(&self) -> bool {
        self.head_content().last().is_some_and(|who| {
            !semantic_class::has_base(&who.lemma, SemClass::AbilityObjectPerson)
                && !semantic_class::has_sym(who.surface.sym(), SemClass::HouNoun)
                && (is_personal(who) || is_ability_agent(who))
        })
    }

    fn transitive_understand(&self) -> bool {
        let lemma = self.lemma();
        self.last.is(pos::VERB)
            && semantic_class::has(lemma, SemClass::UnderstandKnowVerb)
            && semantic_class::has(lemma, SemClass::GaPotentialVerb)
            && !skill_subject_is_person(self.head_content())
    }

    fn predicate_reports_a_finding(&self) -> bool {
        self.transitive_understand()
            && crate::gloss_choice::switched_korean(self.last)
                .is_some_and(crate::verb_government::korean_verb_has_no_object_slot)
    }

    fn transitive_sahen_potential(&self) -> bool {
        self.is_dekiru()
            && matches!(self.rest, [noun]
                if semantic_class::has_base(&noun.lemma, SemClass::TransitiveSahen))
            && !skill_subject_is_person(self.head_content())
    }

    fn is_shaped_object_noun(&self) -> bool {
        let lemma = self.lemma();
        (self.last.is(pos::ADJECTIVAL_NOUN) || self.last.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE))
            && !likes_a_state(self.tokens, self.next().span.start)
            && (semantic_class::has(lemma, SemClass::GaObjectShaped)
                || (semantic_class::has(lemma, SemClass::GaSkillShaped)
                    && !skill_subject_is_person(self.head_content())))
    }

    fn compounded_main_verb(&self) -> Option<&'a Token> {
        let (main, prefixes) = self.rest.split_last()?;
        (self.last.is_godan_potential_verb()
            && main.is(pos::VERB)
            && main.form.is(JaForm::Continuative)
            && prefixes.iter().all(|token| token.is(pos::PREFIX)))
        .then_some(main)
    }

    fn compounds_intransitive(&self) -> bool {
        self.compounded_main_verb().is_some_and(|main| {
            crate::verb_transitivity::is_intransitive_without_path_object(main.lemma_base())
        })
    }

    fn is_path_object(&self) -> bool {
        self.head_content().last().is_some_and(is_path_noun)
            && !has_open_object_before(self.tokens, self.head())
    }

    fn is_predicate_of_kind(&self, kind: GaPredicateKind) -> bool {
        let (tokens, next, last, lemma) = (self.tokens, self.next(), self.last, self.lemma());
        match kind {
            GaPredicateKind::SahenPotential => self.transitive_sahen_potential(),
            GaPredicateKind::PotentialVerb => {
                last.is(pos::VERB) && semantic_class::has(lemma, SemClass::GaPotentialVerb)
            }
            GaPredicateKind::WantedAdjective => last.is(pos::ADJECTIVE) && lemma == "欲しい",
            GaPredicateKind::DesiredTransitive => is_desired_transitive_verb(tokens, next, last),
            GaPredicateKind::GodanPotential => {
                last.is_godan_potential_verb()
                    && !crate::verb_transitivity::is_potential_of_intransitive(
                        last,
                        self.is_path_object(),
                    )
                    && !semantic_class::has(lemma, SemClass::GaPotentialIntransitive)
                    && !self.compounds_intransitive()
            }
            GaPredicateKind::RareruPotential => {
                is_rareru_potential(tokens, self.segments, self.next_index, last)
            }
        }
    }

    fn is_person_judged_by_another(&self, kind: GaPredicateKind) -> bool {
        matches!(kind, GaPredicateKind::GodanPotential | GaPredicateKind::RareruPotential)
            && names_judged_person(self.head_content(), self.last)
            && !has_open_object_before(self.tokens, self.head())
    }

    fn person_blocks(&self, kind: GaPredicateKind) -> bool {
        if self.is_person_judged_by_another(kind) {
            return false;
        }
        let content = self.head_content();
        match kind {
            GaPredicateKind::DesiredTransitive => {
                object_argument_is_person(self.tokens, self.head())
            }
            GaPredicateKind::GodanPotential | GaPredicateKind::RareruPotential => {
                argument_is_person(content) || skill_subject_is_person(content)
            }
            GaPredicateKind::SahenPotential
            | GaPredicateKind::PotentialVerb
            | GaPredicateKind::WantedAdjective => false,
        }
    }

    fn next_is_you_ni_manner(&self) -> bool {
        self.next().own_op() == Some(ConstructionOp::ShapedYouNi)
    }

    fn is_object_predicate(&self) -> bool {
        match self.next().kind {
            BunsetsuKind::Nominal => self.is_shaped_object_noun() && !self.next_is_you_ni_manner(),
            BunsetsuKind::Predicate => GaPredicateKind::CHECK_ORDER
                .iter()
                .any(|&kind| self.is_predicate_of_kind(kind) && !self.person_blocks(kind)),
            _ => false,
        }
    }

    fn shaped_adnominal(&self) -> bool {
        let content = self.head_content();
        self.next().kind == BunsetsuKind::Nominal
            && !skill_subject_is_person(content)
            && !subject_content_is_person(content)
            && self.segments.get(self.next_index + 1).is_some_and(|modified| {
                let modified_content = modified.content(self.tokens);
                modified_content.first().is_some_and(Token::is_formal_noun)
                    || subject_content_is_person(modified_content)
            })
    }

    fn is_lasting_rareru(&self) -> bool {
        let function = self.next().function(self.tokens);
        function.first().is_some_and(|rareru| {
            semantic_class::has_exact_lemma(rareru, SemClass::ReruLemma)
        }) && function.iter().any(Token::is_te_de)
    }

    fn is_thing_ability_object(&self) -> bool {
        let content = self.head_content();
        self.next().kind == BunsetsuKind::Predicate
            && !argument_is_person(content)
            && !argument_is_actor_group(content)
            && !skill_subject_is_person(content)
            && !self.is_lasting_rareru()
            && GaPredicateKind::OBJECT_BEFORE_NOUN
                .iter()
                .any(|&kind| self.is_predicate_of_kind(kind))
    }

    fn adnominal_form_refused(&self, transitive_understand: bool) -> bool {
        let next_tokens = span_tokens(self.tokens, &self.next().span);
        next_tokens.last().is_none_or(|next_last| {
            next_last.form.is(JaForm::Adnominal)
                && !transitive_understand
                && !self.shaped_adnominal()
                && !self.dekiru_of_inanimate()
        })
    }

    fn dekiru_of_inanimate(&self) -> bool {
        let content = self.head_content();
        let can_act = |noun: &Token| {
            crate::noun_class::token_noun_classes(noun).iter().any(|&class| {
                class.moves_by_itself()
                    || matches!(class, NounClass::Group | NounClass::Org | NounClass::Device)
            })
        };
        let names_a_task = self.segments.get(self.next_index + 1).is_some_and(|modified| {
            modified.content(self.tokens).last().is_some_and(|noun| {
                crate::noun_class::token_noun_classes(noun).contains(&NounClass::Activity)
            })
        });
        self.is_dekiru()
            && self.rest.is_empty()
            && self.next().kind == BunsetsuKind::Predicate
            && !names_a_task
            && !skill_subject_is_person(content)
            && !subject_content_is_person(content)
            && content.last().is_some_and(|noun| {
                !can_act(noun) && !semantic_class::has_base(&noun.lemma, SemClass::CompleteSubject)
            })
    }

    fn function_is_nominalized_tail(&self) -> bool {
        let function = self.next().function(self.tokens);
        function.iter().any(|token| token.is(pos::NOMINALIZING_PARTICLE))
            && function.last().is_some_and(|token| {
                token.is(pos::PARTICLE)
                    && !token.is(pos::FINAL_PARTICLE)
                    && !token.is(pos::NOMINALIZING_PARTICLE)
            })
    }

    fn is_dekiru_action_object(&self) -> bool {
        self.is_dekiru()
            && self.rest.is_empty()
            && self.head_content().last().is_some_and(|noun| {
                (noun.is(pos::SURU_CAPABLE)
                    || semantic_class::has_exact_lemma(noun, SemClass::DeicticThingPronoun)
                    || noun.is_lemma(pos::PRONOUN, "何"))
                    && !semantic_class::has_base(&noun.lemma, SemClass::CompleteSubject)
            })
    }

    fn accepts(&self) -> bool {
        if self.predicate_reports_a_finding() {
            return false;
        }
        if self.skipped_between()
            && (self.is_dekiru() || subject_content_is_person(self.head_content()))
        {
            return false;
        }
        let transitive_understand = self.transitive_understand();
        let object_under_no = transitive_understand
            || self.transitive_sahen_potential()
            || self.is_dekiru_action_object();
        if self.genitive_case
            && !(object_under_no
                && ga_no_subject_role(self.tokens, self.segments, self.index))
        {
            return false;
        }
        let rest_is_prefix_only = self.rest.iter().all(|token| token.is(pos::PREFIX));
        if !self.transitive_sahen_potential()
            && !rest_is_prefix_only
            && self.compounded_main_verb().is_none()
        {
            return false;
        }
        if !self.is_object_predicate() {
            return false;
        }
        if self.is_dekiru()
            && self.rest.is_empty()
            && (self.head_noun_can_do()
                || is_dekiru_resultative(self.tokens, self.head(), self.next()))
        {
            return false;
        }
        self.is_dekiru_action_object()
            || self.is_thing_ability_object()
            || (!self.adnominal_form_refused(transitive_understand)
                && !self.function_is_nominalized_tail())
    }
}

pub fn object_ga_role(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    marks_travelled_route(tokens, segments, index)
        || ObjectGaSite::locate(tokens, segments, index).is_some_and(|site| site.accepts())
}

fn marks_travelled_route(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let (Some(route), Some(next)) = (segments.get(index), segments.get(index + 1)) else {
        return false;
    };
    let [verb] = next.content(tokens) else {
        return false;
    };
    is_no_phrase_touching(tokens, route, next)
        && route
            .content(tokens)
            .last()
            .is_some_and(|noun| is_in_class_by_any_spelling(noun, SemClass::DeRouteNoun))
        && semantic_class::has_base(&verb.lemma, SemClass::TravelledRouteVerb)
        && span_tokens(tokens, &next.span)
            .last()
            .is_some_and(|last| last.form.is(JaForm::Adnominal))
}

pub fn reported_koto_role(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    ObjectGaSite::locate(tokens, segments, index).is_some_and(|site| {
        !site.genitive_case
            && site.head_content().last().is_some_and(|noun| noun.lemma.as_ref() == "事")
            && site.predicate_reports_a_finding()
    })
}

fn is_adnominal_modifier_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Independent
        && !segment.content(tokens).is_empty()
        && segment.function(tokens).is_empty()
        && segment.content(tokens).iter().all(|token| token.is(pos::ADNOMINAL))
}

fn is_attributive_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let attributive = |token: &Token| token.is(pos::ADJECTIVE) || token.is(pos::ADJECTIVAL_NOUN);
    !segment.content(tokens).is_empty()
        && segment.content(tokens).iter().all(attributive)
        && span_tokens(tokens, &segment.span)
            .last()
            .is_some_and(|last| last.form.is(JaForm::Adnominal))
}

fn attributive_run_end(tokens: &[Token], segments: &[Bunsetsu], from: usize) -> usize {
    (from..segments.len())
        .find(|&at| {
            !is_adnominal_modifier_segment(tokens, &segments[at])
                && !is_attributive_predicate(tokens, &segments[at])
        })
        .unwrap_or(segments.len())
}

fn is_attributed_manner_clause(tokens: &[Token], clause: &Bunsetsu) -> bool {
    let [verb] = clause.content(tokens) else {
        return false;
    };
    let [you, ni] = clause.function(tokens) else {
        return false;
    };
    verb.is(pos::VERB)
        && semantic_class::has_base(&verb.lemma, SemClass::AttributedMannerVerb)
        && you.is_surface(pos::ADJECTIVAL_NOUN_AUX_STEM, "よう")
        && ni.is_da_aux()
}

fn is_existence_predicate(pred: &Token) -> bool {
    (pred.is(pos::VERB) && semantic_class::has_untagged(&pred.lemma, SemClass::ExistenceVerbAruIru))
        || pred.is_nonexistence_adjective()
}

fn closes_with_you_ni(function: &[Token]) -> bool {
    let is_you = |token: &Token| token.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様");
    match function {
        [you, ni, to] => is_you(you) && ni.is_ni_case_or_copula() && to.is_quote_particle(),
        [you, ni] => is_you(you) && ni.is_ni_case_or_copula(),
        [you] => is_you(you),
        _ => false,
    }
}

fn is_existence_you_ni_clause(tokens: &[Token], clause: &Bunsetsu) -> bool {
    matches!(clause.content(tokens), [pred] if is_existence_predicate(pred))
        && closes_with_you_ni(clause.function(tokens))
}

fn frame_head_index(segment: &Bunsetsu) -> Option<usize> {
    segment
        .construction
        .as_ref()
        .filter(|record| record.op == ConstructionOp::FrameHead)
        .map(|record| record.tail.start)
}

struct GaNoLayout<'a> {
    next: &'a Bunsetsu,
    after: Option<&'a Bunsetsu>,
    frame_head: Option<usize>,
    you_ni_clause: bool,
}

fn is_no_phrase_touching(tokens: &[Token], head: &Bunsetsu, next: &Bunsetsu) -> bool {
    head.kind == BunsetsuKind::Nominal
        && matches!(head.function(tokens), [no] if no.is_no_case_particle())
        && head.span.end == next.span.start
}

impl<'a> GaNoLayout<'a> {
    fn of(tokens: &'a [Token], segments: &'a [Bunsetsu], index: usize) -> Option<Self> {
        let head = &segments[index];
        let next = segments.get(index + 1)?;
        let frame_head = frame_head_index(next);
        let quoted_at = crate::transfer::context::bracketed_adnominal_head(tokens, segments, index + 1);
        let head_at = match frame_head {
            Some(_) => index + 2,
            None => attributive_run_end(tokens, segments, index + 2),
        };
        let after_at = quoted_at.unwrap_or(head_at);
        let after = segments.get(after_at);
        let manner_clause = is_attributed_manner_clause(tokens, next);
        let existence_clause = is_existence_you_ni_clause(tokens, next);
        let nominal_head = frame_head.is_some() || after.is_some_and(Bunsetsu::heads_noun);
        let unframed_run_broken = frame_head.is_none()
            && !existence_clause
            && (after.is_none() || !is_contiguous_run(&segments[index + 1..=after_at]));
        let accepted = is_no_phrase_touching(tokens, head, next)
            && !unframed_run_broken
            && (nominal_head || manner_clause || existence_clause);
        let you_ni_clause = manner_clause || existence_clause;
        accepted.then_some(Self { next, after, frame_head, you_ni_clause })
    }

    fn modified_noun(&self, tokens: &'a [Token]) -> Option<&'a Token> {
        match self.frame_head {
            Some(head_at) => tokens.get(head_at),
            None => self.after?.content(tokens).last(),
        }
    }

    fn clause_last(&self, tokens: &'a [Token]) -> Option<&'a Token> {
        match self.frame_head {
            Some(head_at) => head_at.checked_sub(1).and_then(|before| tokens.get(before)),
            None => span_tokens(tokens, &self.next.span).last(),
        }
    }
}

fn pred_reads_subject(content: &[Token], noun: &Token) -> bool {
    let mut predicate_tokens = content.iter().skip_while(|token| token.is(pos::PREFIX));
    let Some(pred) = predicate_tokens.next() else {
        return false;
    };
    let single = predicate_tokens.next().is_none();
    let lemma = pred.lemma_untagged();
    if is_existence_predicate(pred) {
        return true;
    }
    if pred.is(pos::ADJECTIVE)
        && single
        && semantic_class::has(lemma, SemClass::DegreeAdjectiveLemma)
    {
        return (noun.is(pos::NOUN_COMMON) || noun.is(pos::SUFFIX_NOMINAL))
            && !is_dative_personal(noun);
    }
    if pred.is(pos::ADJECTIVE) && single && is_attribute_noun(noun) {
        return true;
    }
    if pred.is(pos::VERB)
        && (semantic_class::has(lemma, SemClass::SymmetricRelation)
            || (is_animate_noun(noun)
                && semantic_class::has(lemma, SemClass::ProgressivePresentState)))
    {
        return false;
    }
    if pred.is(pos::VERB) && lemma == DEKIRU_LEMMA && noun.is(pos::SURU_CAPABLE) {
        return true;
    }
    if pred.is(pos::VERB) && names_organisation(noun) && !is_animate_noun(noun) {
        return !semantic_class::has(lemma, SemClass::AttendedPlaceVerb);
    }
    let acting_name =
        is_unlisted_name(noun) && transitivity_of_verb(pred.lemma_base()) == Some(Transitivity::Transitive);
    if pred.is(pos::VERB) && (noun.is(pos::NOUN_NUMERAL) || is_animate_noun(noun) || acting_name) {
        return true;
    }
    if pred.is(pos::VERB) {
        let perceived = semantic_class::has(lemma, SemClass::PerceptionVisibleVerb);
        let inanimate = lemma != DEKIRU_LEMMA && is_inanimate_clause_subject(noun, perceived);
        return is_dative_personal(noun) || inanimate;
    }
    is_dative_personal(noun)
        && pred.is(pos::ADJECTIVAL_NOUN)
        && semantic_class::has(lemma, SemClass::LikeDislikeAdjective)
}

fn light_verb_action(content: &[Token]) -> Option<&Token> {
    let bare = content.iter().position(|token| !token.is(pos::PREFIX))?;
    match &content[bare..] {
        [action, verb]
            if action.is(pos::SURU_CAPABLE)
                && verb.is(pos::VERB)
                && matches!(verb.lemma.as_ref(), "為る" | DEKIRU_LEMMA) =>
        {
            Some(action)
        }
        _ => None,
    }
}

fn is_animate_noun(noun: &Token) -> bool {
    is_dative_personal(noun)
        || crate::noun_class::token_noun_classes(noun).iter().any(|class| class.is_animate())
}

fn is_unlisted_name(noun: &Token) -> bool {
    noun.is(pos::NOUN)
        && noun.lemma.as_ref() == noun.surface.as_ref()
        && crate::noun_class::token_noun_classes(noun).is_empty()
        && noun.surface.chars().all(|letter| ('\u{30A1}'..='\u{30FC}').contains(&letter))
}

fn names_organisation(noun: &Token) -> bool {
    crate::noun_class::token_noun_classes(noun)
        .iter()
        .any(|class| matches!(class, NounClass::Group | NounClass::Org))
}

pub fn ga_no_subject_role(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let Some(layout) = GaNoLayout::of(tokens, segments, index) else {
        return false;
    };
    let Some(clause_last) = layout.clause_last(tokens) else {
        return false;
    };
    if !clause_last.form.is(JaForm::Adnominal) && !layout.you_ni_clause {
        return false;
    }
    let Some(noun) = segments[index].content(tokens).last() else {
        return false;
    };
    if noun.is(pos::NOUN_PROPER_PLACE) || noun.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) || is_measured_extent(tokens, &segments[index]) {
        return false;
    }
    let content = layout.next.content(tokens);
    if owns_the_act(noun, content, layout.next.function(tokens)) {
        return true;
    }
    if let Some(action) = light_verb_action(content) {
        let passive = layout.next.function(tokens).iter().any(Token::has_passive_lemma);
        let subject_before = index
            .checked_sub(1)
            .is_some_and(|before| ends_with_subject_particle(tokens, &segments[before]));
        let modified = layout.modified_noun(tokens);
        let located = semantic_class::has(action.lemma_untagged(), SemClass::LocatedStateAction);
        let potential = content.last().is_some_and(|verb| verb.lemma.as_ref() == DEKIRU_LEMMA);
        let inanimate_argument = is_inanimate_clause_subject(noun, false) && (located || potential);
        let undergoes = is_animate_noun(noun) && modified.is_some_and(names_event_frame);
        let subject_filled = subject_before && modified.is_some_and(Token::is_formal_noun);
        return !subject_filled
            && (inanimate_argument
                || ((!passive || undergoes) && light_verb_reads_subject(noun, action, modified)));
    }
    pred_reads_subject(content, noun) || is_held_inside(content, layout.next.function(tokens))
}

fn owns_the_act(noun: &Token, content: &[Token], function: &[Token]) -> bool {
    is_in_class_by_any_spelling(noun, SemClass::ReflexivePronoun)
        && content.iter().any(|token| token.is(pos::VERB))
        && !function.iter().any(Token::has_passive_lemma)
}

fn is_held_inside(content: &[Token], function: &[Token]) -> bool {
    let continues = match function {
        [teru, ..] if teru.is_lemma(pos::AUX_VERB, "てる") => true,
        [te, iru, ..] => te.is(pos::CONJUNCTIVE_PARTICLE) && iru.is_lemma(pos::VERB, "居る"),
        _ => false,
    };
    continues && matches!(content, [verb] if verb.is_lemma(pos::VERB, "入る"))
}

fn is_measured_extent(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let Some(extent) = segment.content.end.checked_sub(1) else {
        return false;
    };
    tokens[extent].lemma.as_ref() == "程度"
        && extent.checked_sub(1).is_some_and(|before| {
            let measure = &tokens[before];
            measure.is(pos::NOUN_NUMERAL)
                || measure.is(pos::SUFFIX_NOMINAL_COUNTER)
                || measure.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
                || measure.surface.as_ref() == "%"
        })
}

fn ends_with_subject_particle(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment
        .function(tokens)
        .last()
        .is_some_and(|token| token.is_surface(pos::CASE_PARTICLE, "が"))
}

fn names_event_frame(modified: &Token) -> bool {
    modified.is_formal_noun()
        || crate::noun_class::token_noun_classes(modified).contains(&NounClass::Time)
}

fn light_verb_reads_subject(noun: &Token, action: &Token, modified: Option<&Token>) -> bool {
    let quality = semantic_class::has(action.lemma_untagged(), SemClass::QualityAction);
    let modified_is_formal = modified.is_some_and(Token::is_formal_noun);
    let modified_is_animate = modified.is_some_and(is_animate_noun);
    let transitivity = transitivity_of_verb(action.lemma_base());
    if is_animate_noun(noun) || names_organisation(noun) || is_unlisted_name(noun) {
        let belongs_to_noun =
            quality || (modified_is_animate && transitivity == Some(Transitivity::Intransitive));
        return modified_is_formal || !belongs_to_noun;
    }
    if transitivity == Some(Transitivity::Transitive) {
        return acts_as_agent(noun)
            && !semantic_class::has(action.lemma_untagged(), SemClass::MindfulAct);
    }
    is_inanimate_clause_subject(noun, false) && (modified_is_formal || modified_is_animate)
}

fn acts_as_agent(noun: &Token) -> bool {
    crate::noun_class::token_noun_classes(noun)
        .iter()
        .any(|class| matches!(class, NounClass::Place | NounClass::Device | NounClass::Vehicle))
}

fn is_inanimate_clause_subject(noun: &Token, perceived: bool) -> bool {
    (noun.is(pos::NOUN_COMMON) || noun.is(pos::SUFFIX_NOMINAL))
        && (perceived || !is_clause_place_head(noun))
}

fn is_attribute_noun(noun: &Token) -> bool {
    semantic_class::has_base(&noun.lemma, SemClass::GaSubjectAttributeNoun)
        || semantic_class::has_sym(noun.surface.sym(), SemClass::GaSubjectAttributeNoun)
}

fn is_skill_or_subject_modifier(modifier: &Token) -> bool {
    matches!(
        crate::noun_class::token_noun_classes(modifier).first(),
        Some(
            crate::noun_class::NounClass::Medium
                | crate::noun_class::NounClass::Ability
                | crate::noun_class::NounClass::Activity
        )
    )
}

fn is_setting_modifier(modifier: &Token) -> bool {
    matches!(
        crate::noun_class::token_noun_classes(modifier).first(),
        Some(
            crate::noun_class::NounClass::Place
                | crate::noun_class::NounClass::Time
                | crate::noun_class::NounClass::Org
                | crate::noun_class::NounClass::Group
        )
    )
}

fn has_clock_time(content: &[Token]) -> bool {
    content.windows(2).any(|pair| {
        pair[0].is(pos::NOUN_NUMERAL)
            && pair[1].is(pos::NOUN_COMMON_COUNTER_CAPABLE)
            && semantic_class::has_sym(pair[1].lemma.sym(), SemClass::ClockUnitLemma)
    })
}

fn is_verbal_kata_compound(content: &[Token]) -> bool {
    matches!(
        content,
        [.., verb, kata] if verb.is(pos::VERB)
            && kata.is_lemma_untagged(pos::SUFFIX_NOMINAL, "方")
            && matches!(kata.surface.as_ref(), "方" | "かた")
    )
}

const GENITIVE_PAIR_COND_COUNT: usize = EnumKind::GenitivePairCond.variant_count();
const GENITIVE_DROP_COND_COUNT: usize = EnumKind::GenitiveDropCond.variant_count();
const KOTO_HEAD_COND_COUNT: usize = EnumKind::KotoHeadCond.variant_count();
const KOTO_ROLE_COND_COUNT: usize = EnumKind::KotoRoleCond.variant_count();

const LIVING_KIND_DIVISIONS: [&str; 2] = ["1.54", "1.55"];

pub fn head_restates_kind(
    modifier: &Token,
    modifier_korean: &str,
    head: &Token,
    head_korean: &str,
) -> bool {
    let restates = modifier_korean
        .strip_suffix(head_korean)
        .is_some_and(|rest| !rest.trim_end().is_empty());
    let shares_division = |division: &&str| {
        let listed = |token| {
            crate::noun_facet::token_wlsp_codes(token, 0).any(|code| code.starts_with(*division))
        };
        listed(head) && listed(modifier)
    };
    restates && LIVING_KIND_DIVISIONS.iter().any(shares_division)
}

#[derive(Clone, Copy)]
struct GenitiveSpan<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    index: usize,
}

impl<'a> GenitiveSpan<'a> {
    fn head(&self) -> Option<&'a Bunsetsu> {
        self.segments.get(self.index)
    }

    fn next(&self) -> Option<&'a Bunsetsu> {
        self.segments.get(self.index + 1)
    }

    fn token_before_modifier(&self) -> Option<&'a Token> {
        let modifier_start = self.head()?.content.start;
        modifier_start.checked_sub(1).map(|at| &self.tokens[at])
    }

    fn head_content(&self) -> &'a [Token] {
        match self.head() {
            Some(head) => head.content(self.tokens),
            None => &[],
        }
    }

    fn next_content(&self) -> &'a [Token] {
        match self.next() {
            Some(next) => next.content(self.tokens),
            None => &[],
        }
    }

    fn modifier(&self) -> Option<&'a Token> {
        self.head_content().last()
    }

    fn next_first(&self) -> Option<&'a Token> {
        self.next_content().first()
    }

    fn next_last(&self) -> Option<&'a Token> {
        self.next_content().last()
    }
}

fn is_nominal_pair(span: GenitiveSpan) -> bool {
    let (Some(head), Some(next)) = (span.head(), span.next()) else {
        return false;
    };
    head.kind == BunsetsuKind::Nominal
        && next.heads_noun()
        && matches!(head.function(span.tokens), [no] if no.is_no_case_particle())
        && head.span.end == next.span.start
        && span.modifier().is_some()
        && span.next_first().is_some()
}

fn first_class(token: &Token) -> Option<NounClass> {
    crate::noun_class::token_noun_classes(token).first().copied()
}

fn is_person_modifier(token: &Token) -> bool {
    token.is(pos::NOUN_PROPER_PERSON)
        || (token.is(pos::PRONOUN) && first_class(token).is_none_or(NounClass::is_animate))
}

fn is_personal_modifier(token: &Token) -> bool {
    first_class(token) == Some(NounClass::Person)
        || is_dative_personal(token)
        || is_personal_pronoun(token)
}

pub fn is_place_pronoun(token: &Token) -> bool {
    token.is(pos::PRONOUN) && first_class(token) == Some(NounClass::Place)
}

fn is_nani_ka(content: &[Token]) -> bool {
    let [nani, ka] = content else {
        return false;
    };
    nani.is_lemma(pos::PRONOUN, "何") && ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か")
}

fn is_argument_function(function: &[Token]) -> bool {
    function.first().is_some_and(|token| {
        token.is(pos::CASE_PARTICLE) || token.is(pos::BINDING_PARTICLE) || token.is(pos::ADVERBIAL_PARTICLE)
    })
}

fn ends_sentence_from(tokens: &[Token], segments: &[Bunsetsu]) -> bool {
    segments
        .iter()
        .filter(|segment| !segment.span.is_empty())
        .all(|segment| tokens[segment.span.start].is(pos::PERIOD))
}

fn is_kamo(ka: &Token, mo: &Token) -> bool {
    ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") && mo.is_surface(pos::BINDING_PARTICLE, "も")
}

fn is_predicate_function(span: GenitiveSpan) -> bool {
    let Some(next) = span.next() else {
        return false;
    };
    match next.function(span.tokens) {
        [] => ends_sentence_from(span.tokens, span.segments.get(span.index + 2..).unwrap_or(&[])),
        [ka, mo, ..] if is_kamo(ka, mo) => true,
        [first, ..] => first.is(pos::AUX_VERB) || first.is(pos::FINAL_PARTICLE),
    }
}

fn is_unit_after_digits(tokens: &[Token], head: &Bunsetsu) -> bool {
    let content = head.content(tokens);
    content.last().is_some_and(is_latin_letter_token)
        && head.span.start.checked_sub(1).is_some_and(|at| is_arabic_digit_token(&tokens[at]))
}

struct GenitiveLexeme<'a> {
    token: Option<&'a Token>,
    read_classes: fn(&Token) -> semantic_class::ClassSet,
    classes: OnceCell<semantic_class::ClassSet>,
}

impl<'a> GenitiveLexeme<'a> {
    fn new(token: Option<&'a Token>, read_classes: fn(&Token) -> semantic_class::ClassSet) -> Self {
        Self { token, read_classes, classes: OnceCell::new() }
    }

    fn input(&self) -> LexemeInput<'_> {
        LexemeInput { lemma: self.token.map(|token| token.lemma.as_str()), classes: self }
    }
}

impl LexemeClasses for GenitiveLexeme<'_> {
    fn has(&self, class: SemClass) -> bool {
        let classes = self.classes.get_or_init(|| {
            self.token.map_or_else(semantic_class::ClassSet::default, self.read_classes)
        });
        classes.contains(class)
    }
}

struct GenitivePairSite<'a> {
    span: GenitiveSpan<'a>,
    known: [Cell<Option<bool>>; GENITIVE_PAIR_COND_COUNT],
}

impl<'a> GenitivePairSite<'a> {
    fn new(span: GenitiveSpan<'a>) -> Self {
        Self { span, known: cond_slots() }
    }
}

impl MemoSite for GenitivePairSite<'_> {
    type Cond = GenitivePairCond;

    fn slots(&self) -> &[Cell<Option<bool>>] {
        &self.known
    }

    fn judge(&self, cond: GenitivePairCond) -> bool {
        let span = self.span;
        let tokens = span.tokens;
        let modifier = span.modifier();
        let first = span.next_first();
        match cond {
            GenitivePairCond::NominalPair => is_nominal_pair(span),
            GenitivePairCond::NextHouOrKata => {
                span.next().is_some_and(|next| is_hou_noun_bunsetsu(tokens, next))
            }
            GenitivePairCond::HeadNumeral => span.head_content().iter().any(|token| token.is(pos::NOUN_NUMERAL)),
            GenitivePairCond::ModifierCounter => {
                modifier.is_some_and(|token| token.is(pos::NOUN_COMMON_COUNTER_CAPABLE))
            }
            GenitivePairCond::ClockTimeHead => has_clock_time(span.head_content()),
            GenitivePairCond::ModifierSuffixCounter => {
                modifier.is_some_and(|token| token.is(pos::SUFFIX_NOMINAL_COUNTER))
            }
            GenitivePairCond::UnitAfterDigits => span.head().is_some_and(|head| is_unit_after_digits(tokens, head)),
            GenitivePairCond::ModifierPerson => modifier.is_some_and(is_person_modifier),
            GenitivePairCond::ModifierPlacePronoun => modifier.is_some_and(is_place_pronoun),
            GenitivePairCond::NextNoun => first.is_some_and(|token| token.is(pos::NOUN)),
            GenitivePairCond::NextVerbalKata => is_verbal_kata_compound(span.next_content()),
            GenitivePairCond::NextClockTime => has_clock_time(span.next_content()),
            GenitivePairCond::NextNounLike => first.is_some_and(|token| {
                token.is(pos::NOUN_COMMON)
                    || token.is(pos::NOUN_PROPER)
                    || token.is(pos::PRONOUN)
                    || token.is(pos::PREFIX)
            }),
            GenitivePairCond::NextNumeral => first.is_some_and(|token| token.is(pos::NOUN_NUMERAL)),
            GenitivePairCond::NextPronoun => first.is_some_and(|token| token.is(pos::PRONOUN)),
            GenitivePairCond::ModifierFirstTime => {
                modifier.is_some_and(|token| first_class(token) == Some(NounClass::Time))
            }
            GenitivePairCond::NextDativePersonal => first.is_some_and(is_dative_personal),
            GenitivePairCond::ModifierSkillOrSubject => modifier.is_some_and(is_skill_or_subject_modifier),
            GenitivePairCond::ModifierSetting => modifier.is_some_and(is_setting_modifier),
            GenitivePairCond::ModifierNoun => modifier.is_some_and(|token| token.is(pos::NOUN)),
            GenitivePairCond::NextTabiNi => span.next().is_some_and(|next| is_tabi_ni(tokens, next)),
        }
    }
}

struct GenitiveDropSite<'a> {
    span: GenitiveSpan<'a>,
    known: [Cell<Option<bool>>; GENITIVE_DROP_COND_COUNT],
}

impl<'a> GenitiveDropSite<'a> {
    fn new(span: GenitiveSpan<'a>) -> Self {
        Self { span, known: cond_slots() }
    }

    fn mark(&self) -> Option<GenitiveMark> {
        self.span.head()?.function(self.span.tokens).first()?.mark.genitive
    }
}

impl MemoSite for GenitiveDropSite<'_> {
    type Cond = GenitiveDropCond;

    fn slots(&self) -> &[Cell<Option<bool>>] {
        &self.known
    }

    fn judge(&self, cond: GenitiveDropCond) -> bool {
        let span = self.span;
        let tokens = span.tokens;
        let modifier = span.modifier();
        let first = span.next_first();
        match cond {
            GenitiveDropCond::Candidate => genitive_pair(span) == GenitivePair::Candidate,
            GenitiveDropCond::NextTabiNi => span.next().is_some_and(|next| is_tabi_ni(tokens, next)),
            GenitiveDropCond::NextSingleNoun => matches!(span.next_content(), [token] if token.is(pos::NOUN)),
            GenitiveDropCond::NextFunctionDeNiWa => span.next().is_some_and(|next| {
                matches!(
                    next.function(tokens),
                    [particle] if semantic_class::has_sym(
                        particle.surface_sym(),
                        SemClass::NroleDeNiWaSurface,
                    )
                )
            }),
            GenitiveDropCond::NextFunctionDe => span.next().is_some_and(|next| {
                matches!(next.function(tokens), [de, ..] if de.is_surface(pos::CASE_PARTICLE, "で"))
            }),
            GenitiveDropCond::NextSameNoun => matches!(
                (span.head_content(), span.next_content()),
                ([modifier], [next]) if modifier.is(pos::NOUN) && modifier.lemma == next.lemma
            ),
            GenitiveDropCond::NextNoun => first.is_some_and(|token| token.is(pos::NOUN)),
            GenitiveDropCond::NextAdverbial => first.is_some_and(|token| token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)),
            GenitiveDropCond::NextVerbalKata => is_verbal_kata_compound(span.next_content()),
            GenitiveDropCond::ModifierPersonal => modifier.is_some_and(is_personal_modifier),
            GenitiveDropCond::ModifierNoun => modifier.is_some_and(|token| token.is(pos::NOUN)),
            GenitiveDropCond::ModifierDemonstrative => span.token_before_modifier().is_some_and(|token| {
                semantic_class::has_sym(token.surface.sym(), SemClass::SonnaFamilyAdnominal)
            }),
            GenitiveDropCond::ModifierFirstTimeOrBody => modifier.is_some_and(|token| {
                matches!(first_class(token), Some(NounClass::Time | NounClass::Body))
            }),
            GenitiveDropCond::HeadLastFirstEvent => {
                span.next_last().is_some_and(|token| first_class(token) == Some(NounClass::Event))
            }
            GenitiveDropCond::ModifierFirstPlace => {
                modifier.is_some_and(|token| first_class(token) == Some(NounClass::Place))
            }
            GenitiveDropCond::HeadLastFirstPlace => {
                span.next_last().is_some_and(|token| first_class(token) == Some(NounClass::Place))
            }
            GenitiveDropCond::ModifierPronoun => modifier.is_some_and(|token| token.is(pos::PRONOUN)),
            GenitiveDropCond::ModifierPlacePronoun => modifier.is_some_and(is_place_pronoun),
            GenitiveDropCond::NextClockTime => has_clock_time(span.next_content()),
            GenitiveDropCond::ModifierClockTime => has_clock_time(span.head_content()),
            GenitiveDropCond::MarkKeep => self.mark() == Some(GenitiveMark::Keep),
            GenitiveDropCond::MarkDrop => self.mark() == Some(GenitiveMark::Drop),
            GenitiveDropCond::ModifierNani => is_nani_ka(span.head_content()),
            GenitiveDropCond::NextFormalHead => {
                first.is_some_and(|token| token.is_formal_noun() || token.is_nominalizer_noun())
            }
            GenitiveDropCond::NextSpatialHead => first.is_some_and(|token| {
                token.is(pos::NOUN)
                    && (semantic_class::has_sym(token.surface.sym(), SemClass::SpatialAdverbialNoun)
                        || semantic_class::has_base(&token.lemma, SemClass::SpatialAdverbialNoun))
            }),
            GenitiveDropCond::NextArgumentFunction => {
                span.next().is_some_and(|next| is_argument_function(next.function(tokens)))
            }
            GenitiveDropCond::NextPredicateFunction => is_predicate_function(span),
        }
    }
}

fn genitive_pair(span: GenitiveSpan) -> GenitivePair {
    let site = GenitivePairSite::new(span);
    let modifier = GenitiveLexeme::new(span.modifier(), |token| semantic_class::classes(token.lemma_base()));
    let next = GenitiveLexeme::new(span.next_first(), |token| semantic_class::classes_sym(token.lemma.sym()));
    case_frame::lookup_genitive_pair(modifier.input(), next.input(), |cond| site.holds(cond))
}

fn genitive_drop(span: GenitiveSpan) -> GenitiveDrop {
    let site = GenitiveDropSite::new(span);
    let modifier = GenitiveLexeme::new(span.modifier(), |token| semantic_class::classes(token.lemma_base()));
    let next = GenitiveLexeme::new(span.next_first(), |token| semantic_class::classes_sym(token.lemma.sym()));
    case_frame::lookup_genitive_drop(modifier.input(), next.input(), |cond| site.holds(cond))
}

pub fn genitive_pair_candidate(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    genitive_pair(GenitiveSpan { tokens, segments, index }) == GenitivePair::Candidate
}

#[derive(Default)]
pub struct GenitiveDrops {
    cells: OnceLock<Vec<OnceLock<GenitiveDrop>>>,
}

impl GenitiveDrops {
    fn at(&self, tokens: &[Token], segments: &[Bunsetsu], index: usize) -> GenitiveDrop {
        let compute = || genitive_drop(GenitiveSpan { tokens, segments, index });
        if effects::case_frame_log_open() || pattern_trace::enabled() {
            return compute();
        }
        let cells = self.cells.get_or_init(|| segments.iter().map(|_| OnceLock::new()).collect());
        match cells.get(index) {
            Some(cell) => *cell.get_or_init(compute),
            None => compute(),
        }
    }

    pub fn drops_role(&self, tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
        self.at(tokens, segments, index) == GenitiveDrop::Drop
    }

    pub fn determiner(
        &self,
        tokens: &[Token],
        segments: &[Bunsetsu],
        index: usize,
    ) -> Option<&'static str> {
        match self.at(tokens, segments, index) {
            GenitiveDrop::NaniAru => Some("어떤"),
            GenitiveDrop::NaniMusun => Some("무슨"),
            GenitiveDrop::Drop | GenitiveDrop::Keep | GenitiveDrop::ModelKeep | GenitiveDrop::SpokenDrop => None,
        }
    }

    pub fn modifies_thing_noun(
        &self,
        tokens: &[Token],
        segments: &[Bunsetsu],
        index: usize,
    ) -> bool {
        let span = GenitiveSpan { tokens, segments, index };
        is_nominal_pair(span)
            && self.at(tokens, segments, index) != GenitiveDrop::SpokenDrop
            && span.next_first().is_some_and(|head| {
                !head.is_formal_noun()
                    && !head.is_nominalizer_noun()
                    && !head.is(pos::NOUN_NUMERAL)
            })
    }

    pub fn quality_adnominal(
        &self,
        tokens: &[Token],
        segments: &[Bunsetsu],
        index: usize,
    ) -> Option<&'static str> {
        let span = GenitiveSpan { tokens, segments, index };
        if !is_nominal_pair(span) || self.at(tokens, segments, index) == GenitiveDrop::SpokenDrop {
            return None;
        }
        let head = span.next_first()?;
        if head.is_formal_noun() || head.is_nominalizer_noun() {
            return None;
        }
        let [quality] = span.head_content() else {
            return None;
        };
        crate::adnominal_noun::adnominal_form(quality.lemma_base())
    }

    pub fn drops_when_spoken(&self, tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
        self.at(tokens, segments, index) == GenitiveDrop::SpokenDrop
    }

    pub fn kept_by_model(&self, tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
        self.at(tokens, segments, index) == GenitiveDrop::ModelKeep
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KotoRole {
    pub kind: KotoHead,
    pub form: KotoOutcome,
    pub koto_end: usize,
    pub cause: bool,
}

fn joined_has(content: &[Token], class: SemClass) -> bool {
    match content {
        [only] => semantic_class::has_text(&only.surface, class),
        _ => semantic_class::has(&joined_surface(content), class),
    }
}

pub fn koto_is_person(content: &[Token]) -> bool {
    let Some(last) = content.last() else {
        return false;
    };
    if last.is_shop_host_honorific() {
        return false;
    }
    let lone_suffix = content.len() == 1 && last.is(pos::SUFFIX);
    if joined_has(content, SemClass::DattePerson)
        || (!lone_suffix && joined_has(content, SemClass::Person))
    {
        return true;
    }
    let is_person_word = |token: &Token| {
        token.is(pos::NOUN_PROPER_PERSON)
            || (token.is(pos::PRONOUN)
                && (semantic_class::has_sym(token.surface.sym(), SemClass::PersonPronoun)
                    || semantic_class::has_base(&token.lemma, SemClass::PersonPronoun)))
    };
    if last.is(pos::SUFFIX) {
        if semantic_class::has_sym(last.surface.sym(), SemClass::KotoPersonSuffix) {
            return true;
        }
        if last.surface.as_ref() == "殿" {
            return content.len() >= 2 && {
                let titled = &content[content.len() - 2];
                is_person_word(titled)
                    || crate::noun_class::token_noun_classes(titled).first() == Some(&NounClass::Person)
            };
        }
        return semantic_class::has_sym(last.surface.sym(), SemClass::PluralSuffixTachi)
            && content.len() >= 2
            && is_person_word(&content[content.len() - 2]);
    }
    let named_person = last.is(pos::NOUN)
        && semantic_class::has_sym(last.surface.sym(), SemClass::Person)
        && content.iter().rev().nth(1).is_some_and(is_person_word);
    named_person || is_person_word(last)
}

fn koto_tail_is_person(content: &[Token]) -> bool {
    content.last().is_some_and(|last| {
        (has_person_tail_evidence(last) && (!last.is(pos::SUFFIX) || content.len() >= 2))
            || is_uncounted_person_suffix(content)
    })
}

fn is_in_class_by_any_spelling(token: &Token, class: SemClass) -> bool {
    semantic_class::has_sym(token.surface.sym(), class) || semantic_class::has_base(&token.lemma, class)
}

fn is_lone_person_noun(content: &[Token]) -> bool {
    matches!(content, [only] if only.is(pos::NOUN_COMMON)
        && !semantic_class::has_sym(only.surface.sym(), SemClass::ThingOrPerson)
        && is_in_class_by_any_spelling(only, SemClass::Person))
}

pub fn koto_content_is_person(content: &[Token]) -> bool {
    if koto_is_person(content) || koto_tail_is_person(content) || is_lone_person_noun(content) {
        return true;
    }
    content.last().is_some_and(|last| is_in_class_by_any_spelling(last, SemClass::Reciprocal))
        || content
            .last()
            .is_some_and(|last| {
                last.is(pos::NOUN) && semantic_class::has_sym(last.surface.sym(), SemClass::PersonFinalNoun)
            })
}

fn subject_content_is_person(content: &[Token]) -> bool {
    koto_content_is_person(content)
        || content
            .last()
            .is_some_and(|last| {
                semantic_class::has_sym(last.surface.sym(), SemClass::PersonPronoun)
                    || last.mark.hou() == HouSense::Person
            })
}

const TALK_VERB_SCAN_SEGMENTS: usize = 4;
const TALKED_KOTO_MARKERS: [&str; 5] = ["を", "は", "も", "が", "なら"];

struct KotoHeadSite<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    index: usize,
    head: &'a Bunsetsu,
    known: [Cell<Option<bool>>; KOTO_HEAD_COND_COUNT],
}

impl<'a> KotoHeadSite<'a> {
    fn new(tokens: &'a [Token], segments: &'a [Bunsetsu], index: usize) -> Self {
        Self { tokens, segments, index, head: &segments[index], known: cond_slots() }
    }

    fn koto_asked(&self) -> bool {
        let Some(koto) = self.segments.get(self.index + 1) else {
            return false;
        };
        let asks = match koto.function(self.tokens) {
            [only] => matches!(only.surface.as_ref(), "か" | "かしら"),
            [ka, tail] => {
                ka.surface.as_ref() == "か" && matches!(tail.surface.as_ref(), "な" | "かしら")
            }
            _ => false,
        };
        asks && self
            .segments
            .get(self.index + 2)
            .and_then(|next| next.content(self.tokens).first())
            .is_some_and(Token::is_question_mark)
    }

    fn koto_marked(&self, particles: &[&str]) -> bool {
        self.segments.get(self.index + 1).is_some_and(|koto| {
            matches!(koto.function(self.tokens), [marker]
                if particles.contains(&marker.surface.as_ref()))
        })
    }

    fn reflexive_content(&self) -> bool {
        self.head
            .content(self.tokens)
            .last()
            .is_some_and(|last| is_in_class_by_any_spelling(last, SemClass::ReflexivePronoun))
    }

    fn verb_after_koto(&self) -> Option<&Token> {
        skip_koto_pauses(self.tokens, self.segments, self.index + 2)
            .and_then(|segment| segment.content(self.tokens).first())
    }

    fn talk_follows(&self) -> bool {
        self.segments
            .get(self.index + 2..)
            .into_iter()
            .flatten()
            .filter(|segment| segment.kind != BunsetsuKind::Symbol || !self.is_pause(segment))
            .take(TALK_VERB_SCAN_SEGMENTS)
            .find(|segment| !self.stands_before_talk_verb(segment))
            .and_then(|segment| segment.content(self.tokens).first())
            .is_some_and(|verb| {
                verb.is(pos::VERB) && semantic_class::has_base(&verb.lemma, SemClass::KotoTalkVerb)
            })
    }

    fn is_pause(&self, segment: &Bunsetsu) -> bool {
        koto_pause_symbol(self.tokens, segment)
            || self.tokens[segment.span.start..segment.span.end].iter().all(|token| token.is(pos::COMMA))
    }

    fn stands_before_talk_verb(&self, segment: &Bunsetsu) -> bool {
        match segment.kind {
            BunsetsuKind::Predicate | BunsetsuKind::Symbol => false,
            BunsetsuKind::Nominal => {
                !segment.content(self.tokens).last().is_some_and(|last| last.is(pos::ADJECTIVAL_NOUN))
                    && segment
                        .function(self.tokens)
                        .iter()
                        .all(|token| token.is(pos::PARTICLE) && token.surface.as_ref() != "を")
            }
            _ => true,
        }
    }

    fn suru_follows(&self) -> bool {
        self.verb_after_koto().is_some_and(|verb| verb.is(pos::VERB) && verb.lemma.as_ref() == "為る")
    }

    fn koto_is_bare(&self) -> bool {
        self.segments.get(self.index + 1).is_some_and(|koto| koto.function(self.tokens).is_empty())
    }
}

fn names_a_referent(token: &Token) -> bool {
    !token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        && !semantic_class::has_sym(token.lemma.sym(), SemClass::RemotePastTime)
        && !semantic_class::has_sym(token.lemma.sym(), SemClass::YoriTimeReferenceNoun)
}

impl MemoSite for KotoHeadSite<'_> {
    type Cond = KotoHeadCond;

    fn slots(&self) -> &[Cell<Option<bool>>] {
        &self.known
    }

    fn judge(&self, cond: KotoHeadCond) -> bool {
        let content = self.head.content(self.tokens);
        let function = self.head.function(self.tokens);
        match cond {
            KotoHeadCond::ParticleNo => matches!(function, [no] if no.is_no_case_particle()),
            KotoHeadCond::ItsumoContent => joined_surface(content) == "いつも",
            KotoHeadCond::TameHead => is_tame_head(self.tokens, self.head),
            KotoHeadCond::NaniContent => tame_head_is_nani(self.tokens, self.head),
            KotoHeadCond::NoParticle => function.is_empty(),
            KotoHeadCond::PersonContent => koto_content_is_person(content),
            KotoHeadCond::TalkedPersonObject => {
                (self.koto_marked(&TALKED_KOTO_MARKERS) || self.koto_is_bare())
                    && self.talk_follows()
                    && (koto_content_is_person(content) || self.reflexive_content())
            }
            KotoHeadCond::DoneObject => {
                (self.koto_marked(&["を"]) || self.koto_is_bare()) && self.suru_follows()
            }
            KotoHeadCond::ReflexiveObject => {
                self.koto_marked(&["を", "が", "も"]) && self.reflexive_content()
            }
            KotoHeadCond::LastNounOrPlace => {
                content.last().is_some_and(|last| last.is(pos::NOUN_COMMON) || last.is(pos::NOUN_PROPER_PLACE))
            }
            KotoHeadCond::MeaningAsked => {
                self.koto_asked() && content.last().is_some_and(names_a_referent)
            }
        }
    }
}

fn koto_head(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> KotoHead {
    let site = KotoHeadSite::new(tokens, segments, index);
    case_frame::lookup_koto_head(|cond| site.holds(cond))
}

pub fn koto_emotion_follows(tokens: &[Token], after: Option<&Bunsetsu>) -> bool {
    after
        .and_then(|segment| segment.content(tokens).first())
        .is_some_and(|first| {
            semantic_class::has_sym(first.lemma.sym(), SemClass::EmotionCognitionLemma)
        })
}

fn koto_is_governed(tokens: &[Token], segments: &[Bunsetsu], from: usize) -> bool {
    let ahead = segments.get(from..).unwrap_or_default();
    let Some(at) = ahead.iter().position(|segment| segment.kind == BunsetsuKind::Predicate) else {
        return false;
    };
    let reaches_predicate = ahead[..at].iter().all(|segment| match segment.kind {
        BunsetsuKind::Symbol => {
            tokens[segment.span.start..segment.span.end].iter().all(|token| token.is(pos::COMMA))
        }
        BunsetsuKind::Adverbial => true,
        _ => false,
    });
    let content = ahead[at].content(tokens);
    let talks = content
        .first()
        .is_some_and(|verb| semantic_class::has_base(&verb.lemma, SemClass::KotoTalkVerb));
    let passive = ahead[at].function(tokens).iter().any(Token::is_passive_aux);
    let transitivity = sahen_host_transitivity(content)
        .or_else(|| content.last().and_then(|verb| transitivity_of_verb(verb.lemma_base())));
    let recalls_none = super::predicate_chain::te_aux::denies_recall(content, ahead[at].function(tokens));
    reaches_predicate
        && !talks
        && !passive
        && !recalls_none
        && transitivity == Some(Transitivity::Transitive)
}

pub fn koto_pause_symbol(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Symbol
        && tokens[segment.span.start..segment.span.end].iter().all(|token| {
            token.is(pos::SUPPLEMENTARY_SYMBOL)
                && semantic_class::has_sym(token.surface.sym(), SemClass::DashAndStutterMark)
        })
}

pub fn skip_koto_pauses<'a>(
    tokens: &[Token],
    segments: &'a [Bunsetsu],
    from: usize,
) -> Option<&'a Bunsetsu> {
    segments[from.min(segments.len())..]
        .iter()
        .find(|segment| !koto_pause_symbol(tokens, segment))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SonnaKotoRole {
    pub topic: bool,
}

pub fn sonna_koto_role(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
) -> Option<SonnaKotoRole> {
    let koto_index = index;
    let koto = segments.get(koto_index)?;
    let sonna = segments.get(koto_index.checked_sub(1)?)?;
    let nai = segments.get(koto_index + 1)?;
    let [sonna_token] = &tokens[sonna.span.start..sonna.span.end] else {
        return None;
    };
    if !sonna_token.is(pos::ADNOMINAL)
        || !semantic_class::has_sym(sonna_token.surface.sym(), SemClass::SonnaFamilyAdnominal)
    {
        return None;
    }
    if koto.kind != BunsetsuKind::Nominal
        || koto.merged_from.is_some()
        || nai.kind != BunsetsuKind::Predicate
        || nai.merged_from.is_some()
    {
        return None;
    }
    let [koto_token] = koto.content(tokens) else {
        return None;
    };
    let topic = match koto.function(tokens) {
        [] => false,
        [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は") => true,
        _ => return None,
    };
    let [nai_token] = nai.content(tokens) else {
        return None;
    };
    if !koto_token.is_koto_noun()
        || !nai_token.is_lemma_untagged(pos::ADJECTIVE, "無い")
        || !(nai_token.form.is(JaForm::Terminal)
            || nai_token.form.is(JaForm::Adnominal)
            || nai_token.form == CForm::CONTINUATIVE_SOKUONBIN)
    {
        return None;
    }
    Some(SonnaKotoRole { topic })
}

pub fn until_koto_role(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
) -> Option<KotoRole> {
    let previous = segments.get(index.checked_sub(1)?)?;
    let koto = segments.get(index)?;
    if previous.kind != BunsetsuKind::Predicate
        || koto.kind != BunsetsuKind::Nominal
        || koto.merged_from.is_some()
    {
        return None;
    }
    let [.., until, no] = previous.function(tokens) else {
        return None;
    };
    if !until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで") || !no.is_no_case_particle() {
        return None;
    }
    let [word] = koto.content(tokens) else {
        return None;
    };
    word.is_koto_noun().then_some(KotoRole {
        kind: KotoHead::Thing,
        form: KotoOutcome::Word,
        koto_end: koto.span.end,
        cause: false,
    })
}

struct KotoRoleSite<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    index: usize,
    koto: &'a Bunsetsu,
    known: [Cell<Option<bool>>; KOTO_ROLE_COND_COUNT],
}

impl MemoSite for KotoRoleSite<'_> {
    type Cond = KotoRoleCond;

    fn slots(&self) -> &[Cell<Option<bool>>] {
        &self.known
    }

    fn judge(&self, cond: KotoRoleCond) -> bool {
        let tokens = self.tokens;
        let function = self.koto.function(tokens);
        match cond {
            KotoRoleCond::FinalPosition => koto_final_position(tokens, self.segments, self.index),
            KotoRoleCond::GaEmotion => {
                koto_emotion_follows(tokens, skip_koto_pauses(tokens, self.segments, self.index + 2))
            }
            KotoRoleCond::Governed => koto_is_governed(tokens, self.segments, self.index + 2),
            KotoRoleCond::NoFunction => function.is_empty(),
            KotoRoleCond::FunctionWo => matches!(function, [wo] if wo.is_surface(pos::CASE_PARTICLE, "を")),
            KotoRoleCond::FunctionGa => matches!(function, [ga] if ga.is_surface(pos::CASE_PARTICLE, "が")),
            KotoRoleCond::FunctionHa => matches!(function, [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は")),
            KotoRoleCond::FunctionMo => matches!(function, [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も")),
            KotoRoleCond::FunctionPredicative => {
                matches!(function, [first, ..] if first.is(pos::AUX_VERB) || first.is(pos::FINAL_PARTICLE))
            }
        }
    }
}

fn koto_final_position(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let after = segments.get(index + 2);
    let is_comma = |next: &Bunsetsu| {
        next.kind == BunsetsuKind::Symbol
            && next.span.end - next.span.start == 1
            && tokens[next.span.start].is(pos::COMMA)
    };
    let copula_after_comma = after.is_some_and(is_comma)
        && segments
            .get(index + 3)
            .is_some_and(|next| tokens[next.span.start].is(pos::AUX_VERB));
    let pause_follow = skip_koto_pauses(tokens, segments, index + 2);
    let paused_predicate = after.is_some_and(|next| koto_pause_symbol(tokens, next))
        && pause_follow.is_some_and(|next| {
            let first = &tokens[next.span.start];
            next.kind != BunsetsuKind::Symbol
                && (first.is(pos::VERB)
                    || first.is(pos::ADJECTIVE)
                    || first.is(pos::NOUN)
                    || first.is(pos::ADJECTIVAL_NOUN)
                    || first.is(pos::ADVERB)
                    || first.is(pos::PRONOUN)
                    || first.is(pos::ADNOMINAL)
                    || first.is(pos::PREFIX))
        });
    let dangling_ellipsis = after.is_some_and(|next| koto_pause_symbol(tokens, next))
        && segments[index + 2..]
            .iter()
            .take_while(|segment| koto_pause_symbol(tokens, segment))
            .any(|segment| {
                tokens[segment.span.start..segment.span.end]
                    .iter()
                    .any(|token| semantic_class::has_sym(token.surface.sym(), SemClass::EllipsisDashMark))
            })
        && pause_follow.is_none_or(|next| {
            next.kind == BunsetsuKind::Symbol
                || tokens[next.span.start].is(pos::INTERJECTION)
                || tokens[next.span.start].is(pos::CONJUNCTION)
        });
    !paused_predicate
        && !dangling_ellipsis
        && (copula_after_comma
            || after.is_none_or(|next| next.kind == BunsetsuKind::Symbol && !is_comma(next)))
}

pub fn koto_role(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
) -> Option<KotoRole> {
    let head = segments.get(index)?;
    let koto = segments.get(index + 1)?;
    if head.kind != BunsetsuKind::Nominal
        || koto.kind != BunsetsuKind::Nominal
        || koto.merged_from.is_some()
    {
        return None;
    }
    let [word] = koto.content(tokens) else {
        return None;
    };
    if !word.is_koto_noun() {
        return None;
    }
    let kind = koto_head(tokens, segments, index);
    let site = KotoRoleSite { tokens, segments, index, koto, known: cond_slots() };
    let form = case_frame::lookup_koto_role(kind, |cond| site.holds(cond));
    if form == KotoOutcome::Reject {
        return None;
    }
    let cause = kind == KotoHead::Person && koto_is_cause_copula(tokens, koto);
    Some(KotoRole { kind, form, koto_end: koto.span.end, cause })
}

pub fn apply_koto_head(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
    role: KotoRole,
) -> bool {
    detach_compound_genitive(tokens, bunsetsu, chain);
    if chain.tail != NominalTail::None
        || chain.particles != [ParticleKind::Genitive]
        || chain.words.iter().any(|word| word.unknown)
    {
        return false;
    }
    if role.kind == KotoHead::Talked && bunsetsu.content(tokens).last().is_some_and(|last| last.is(pos::PRONOUN)) {
        return true;
    }
    if let Some(word) = case_frame::lookup_koto_word(KotoWordSlot::Head, role.kind) {
        chain.words = vec![NominalWord::plain(word.text, word.rule)];
    }
    chain.particles = koto_absorbed_particle(role.form).map_or_else(Vec::new, |particle| vec![particle]);
    true
}

pub fn koto_absorbed_particle(form: KotoOutcome) -> Option<ParticleKind> {
    match form {
        KotoOutcome::AbsorbObject => Some(ParticleKind::Object),
        KotoOutcome::AbsorbSubject => Some(ParticleKind::Subject),
        KotoOutcome::AbsorbTopic => Some(ParticleKind::Topic),
        KotoOutcome::AbsorbAdditive => Some(ParticleKind::Additive),
        KotoOutcome::Reject | KotoOutcome::Word => None,
    }
}

pub fn koto_is_cause_copula(tokens: &[Token], koto: &Bunsetsu) -> bool {
    matches!(
        koto.function(tokens),
        [copula, kara, ..]
            if copula.is_da_or_desu_aux()
                && kara.is(pos::PARTICLE)
                && kara.surface.as_ref() == "から"
    )
}

pub fn apply_koto(chain: &mut NominalChainMatch, role: KotoRole) {
    let [chain_word] = chain.words.as_mut_slice() else {
        return;
    };
    let Some(word) = case_frame::lookup_koto_word(KotoWordSlot::Koto, role.kind) else {
        return;
    };
    chain_word.set_text(word.text);
}

pub fn sonna_koto_word(role: SonnaKotoRole) -> Option<KotoWord> {
    let slot = if role.topic { KotoWordSlot::SonnaTopic } else { KotoWordSlot::SonnaPlain };
    case_frame::lookup_koto_word(slot, KotoHead::NotHead)
}
