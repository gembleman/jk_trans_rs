use crate::token::pos;
use crate::ja_form::{CForm, JaForm};
use super::*;
use crate::semantic_class::{self, SemClass};
use jk_trans_rules_ir::generate_schema::{MergeSlot, SchemaEnum};
use crate::transfer::grammar::site::SymbolFacts;
use crate::transfer::grammar::{
    ClauseSite, MoodSite, final_particle_mood, finalize_connective, mood_token_before,
};
use crate::transfer::context::is_comma_span;
use crate::transfer::grammar::nominal_chain::copula::copula_tail_connective;
use crate::transfer::grammar::nominal_chain::derived::reads_as_past_copula;
use crate::transfer::ir::{self, FrameEnding, Rel, is_connective};
use crate::transfer::surface_marks::is_conditional_end_token;
use crate::transfer::grammar::predicate_chain::pattern::match_ni_iku_kuru;

pub mod negation_conjecture;
pub mod obligation_appearance;
pub mod purpose_desiderative;

use self::{
    negation_conjecture::construction_merge_negation_conjecture,
    obligation_appearance::construction_merge_obligation_appearance,
    purpose_desiderative::construction_merge_purpose_desiderative,
};

#[derive(Clone, Copy)]
struct MergeSite<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    context: MergeContext<'a>,
    at: usize,
    first: &'a Bunsetsu,
    first_function: &'a [Token],
}

type MergeStage = fn(&MergeSite) -> Option<usize>;

pub struct FoundMerge {
    pub len: usize,
    pub construction: Option<ConstructionMatch>,
    pub frame: Option<Box<FrameMatch>>,
    pub absorbs: Option<jk_trans_rules_ir::table_ir::fixed::Absorption>,
}

impl FoundMerge {
    pub fn plain(len: usize) -> Self {
        Self { len, construction: None, frame: None, absorbs: None }
    }

    fn recorded(len: usize, construction: ConstructionMatch) -> Self {
        Self { len, construction: Some(construction), frame: None, absorbs: None }
    }

    pub fn own(len: usize, tail: NormalizedSpan, op: ConstructionOp) -> Self {
        Self::recorded(len, ConstructionMatch::own(len, tail, op))
    }
}

type ConstructionStage = fn(&MergeSite) -> Option<FoundMerge>;

fn table_stage<const SLOT: u8>(site: &MergeSite) -> Option<usize> {
    slot_stage::<SLOT>(site).map(|found| found.len)
}

fn table_found_stage<const SLOT: u8>(site: &MergeSite) -> Option<FoundMerge> {
    slot_stage::<SLOT>(site).map(|found| FoundMerge { construction: None, ..found })
}

fn first_stage_len(stages: &[MergeStage], site: &MergeSite) -> Option<usize> {
    stages.iter().find_map(|stage| stage(site))
}

fn len_only(found: Option<usize>) -> Option<FoundMerge> {
    found.map(FoundMerge::plain)
}

fn with_record(found: Option<(usize, ConstructionMatch)>) -> Option<FoundMerge> {
    found.map(|(len, matched)| FoundMerge::recorded(len, matched))
}

fn slot_stage<const SLOT: u8>(site: &MergeSite) -> Option<FoundMerge> {
    let slot = const { MergeSlot::ALL[SLOT as usize] };
    table_slot(site.tokens, site.segments, site.at, slot, site.context.words)
}

const TOKORO_PLACE_CLASSES: [SemClass; 2] = [SemClass::DeicticPlacePronounNear, SemClass::DePlace];

fn has_remote_past_before(tokens: &[Token], before: usize) -> bool {
    tokens[..before]
        .iter()
        .rev()
        .take_while(|token| !token.is(pos::PERIOD))
        .any(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::RemotePastTime))
}

fn is_progressive_aux(token: &Token) -> bool {
    token.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
        || token.is_lemma(pos::AUX_VERB, "てる")
        || (token.is_lemma(pos::VERB_NON_INDEPENDENT, "為る") && token.orth_base.as_ref() != "する")
}

fn conditional_before(tokens: &[Token], before: usize) -> bool {
    tokens[..before]
        .iter()
        .rev()
        .take_while(|token| !token.is(pos::PERIOD))
        .any(|token| is_conditional_end_token(token) || token.form.is(JaForm::Conditional))
}

fn de_gozaru_or_aru_len(function: &[Token]) -> Option<usize> {
    let terminal = |token: &Token| token.form.is_plain(JaForm::Terminal);
    match function {
        [de, goza, masu, ..]
            if de.is_de_copula()
                && goza.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る")
                && goza.surface.as_ref() == "ござい"
                && masu.is_masu()
                && terminal(masu) =>
        {
            Some(3)
        }
        [de, goza, ..]
            if de.is_de_copula()
                && goza.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る")
                && terminal(goza) =>
        {
            Some(2)
        }
        [de, aru, ..]
            if de.is_de_copula()
                && aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
                && aru.surface.as_ref() == "ある"
                && terminal(aru) =>
        {
            Some(2)
        }
        _ => None,
    }
}

fn is_polite_copula_token(token: &Token) -> bool {
    token.has_desu_lemma() || token.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る")
}

fn names_place_subject(tokens: &[Token], before: usize) -> bool {
    tokens[..before]
        .windows(2)
        .rev()
        .take_while(|pair| !pair[0].is(pos::PERIOD) && !pair[0].is(pos::COMMA))
        .any(|pair| {
            semantic_class::has_any_sym(pair[0].lemma.sym(), &TOKORO_PLACE_CLASSES)
                && (pair[1].is(pos::BINDING_PARTICLE) || pair[1].is_surface(pos::CASE_PARTICLE, "が"))
        })
}

fn tokoro_copula_split(function: &[Token]) -> Option<(&[Token], &[Token])> {
    let copula_len = match function {
        [da, ta, ..]
            if ta.is_ta_aux()
                && (da.is_da_aux() && da.form == CForm::CONTINUATIVE_SOKUONBIN
                    || da.is_desu_aux() && da.form.is_plain(JaForm::Continuative)) =>
        {
            2
        }
        [da, ..]
            if (da.is_da_aux() || da.is_desu_aux()) && da.form.is_plain(JaForm::Terminal) =>
        {
            1
        }
        [desu, te, ..]
            if desu.is_desu_aux() && desu.form.is_plain(JaForm::Continuative) && te.is_te_de() =>
        {
            1
        }
        [na, no, ..]
            if na.is_da_aux() && na.form.is_plain(JaForm::Adnominal) && no.is_explanatory_no() =>
        {
            1
        }
        _ => de_gozaru_or_aru_len(function)?,
    };
    Some(function.split_at(copula_len))
}

pub fn tokoro_tail_ending(function: &[Token], next: &ClauseSite) -> Option<FrameEnding> {
    let (_, tail) = tokoro_copula_split(function)?;
    let sentence_final = next.ends_utterance();
    let explanatory = tail.first().is_some_and(Token::is_explanatory_no);
    let after_no = &tail[usize::from(explanatory)..];
    let particles = match after_no {
        [da, rest @ ..] if explanatory && (da.is_da_aux() || da.is_desu_aux()) => rest,
        _ => after_no,
    };
    if particles.is_empty() {
        return Some(if explanatory { FrameEnding::ASSERTIVE } else { FrameEnding::DECLARATIVE });
    }
    if particles.len() == 1 && particles[0].is_te_de() {
        let sequence = if sentence_final {
            ir::relation_final(Rel::Sequence)
        } else {
            ir::relation(Rel::Sequence)
        };
        return Some(sequence);
    }
    if particles.first().is_some_and(|token| token.is(pos::CONJUNCTIVE_PARTICLE)) {
        return copula_tail_connective(particles, sentence_final, next.is_comma())
            .map(|conn| finalize_connective(conn, particles, next));
    }
    let site = MoodSite::Copula { bare: false, interrogative_head: false };
    let run_before = mood_token_before(function, function.len() - particles.len());
    let (ending, consumed) = final_particle_mood(run_before, particles, site)?;
    (consumed == particles.len()).then_some(ending)
}

pub fn is_tokoro_copula_aspect_site(
    tokens: &[Token],
    tokoro_at: usize,
    function: &[Token],
    next: &ClauseSite,
) -> bool {
    let closes = tokoro_tail_ending(function, next)
        .is_some_and(|ending| next.ends_utterance() || is_connective(ending));
    closes && !conditional_before(tokens, tokoro_at)
}

fn is_desiderative_tai(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "たい")
}

fn verb_shape(
    tokens: &[Token],
    first: &Bunsetsu,
    content: &[Token],
    function: &[Token],
) -> Option<TokoroDaShape> {
    let head = content.last()?;
    let verb_ok = semantic_class::has_text(head.lemma.text(), SemClass::TokoroNowVerb)
        || (head.lemma.as_ref() == "為る"
        && content.len() >= 2
        && content[content.len() - 2].surface.as_ref() == "出発");
    let adverb_ok = tokens[..first.span.start]
        .iter()
        .rev()
        .take_while(|token| !token.is(pos::PERIOD))
        .any(|token| {
            semantic_class::has_sym(token.surface.sym(), SemClass::TokoroNowAdverbSurface)
        })
        || tokens[..first.span.start].windows(2).rev().take(12).any(|pair| {
            pair[0].surface.as_ref() == "これ" && pair[1].surface.as_ref() == "から"
        });
    let is_ta = |ta: &Token| ta.is_ta_aux() && ta.form.is_plain(JaForm::Adnominal);
    let ok = match function {
        [] => head.form.is_plain(JaForm::Adnominal),
        [ta] => is_ta(ta) && head.lemma_untagged() != "行く",
        [te, kuru, ta] => {
            is_ta(ta) && te.is_te_de() && kuru.is_lemma(pos::VERB_NON_INDEPENDENT, "来る")
        }
        _ => false,
    };
    if !ok {
        return None;
    }
    let plain_past_statement = !function.is_empty()
        && head.lemma_untagged() != "言う"
        && !names_place_subject(tokens, first.span.end)
        && !span_tokens(tokens, &first.span).iter().any(is_progressive_aux)
        && !has_remote_past_before(tokens, first.span.start);
    if !(verb_ok || adverb_ok || plain_past_statement) {
        return None;
    }
    Some(match function {
        [] => TokoroDaShape::ImminentVerb,
        _ => TokoroDaShape::JustFinished,
    })
}

fn following_site(tokens: &[Token], following: Option<&Bunsetsu>) -> ClauseSite {
    let symbol = following.filter(|after| after.kind == BunsetsuKind::Symbol);
    let first_token =
        symbol.filter(|after| !after.span.is_empty()).map(|after| &tokens[after.span.start]);
    let opens_bracket = first_token.is_some_and(|token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::OpeningBracketMark)
    });
    ClauseSite::from_facts(
        following.map(|after| after.content_kind),
        SymbolFacts {
            is_comma: symbol.is_some_and(|after| is_comma_span(tokens, &after.span)),
            opens_bracket,
            is_event_stand_in: symbol.is_some_and(|after| after.event().is_some()),
            ..SymbolFacts::default()
        },
    )
}

pub fn tokoro_da_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let first = &segments[at];
    let content = span_tokens(tokens, &first.content);
    let head = content.last()?;
    if !head.is(pos::VERB)
        || semantic_class::has_text(head.lemma.text(), SemClass::TokoroPlaceVerb)
    {
        return None;
    }
    let function = span_tokens(tokens, &first.function);
    let shape = match function.last() {
        Some(tai) if is_desiderative_tai(tai) => {
            (!names_place_subject(tokens, first.span.end)).then_some(TokoroDaShape::Desiderative)?
        }
        _ => verb_shape(tokens, first, content, function)?,
    };
    let second = seg_at(segments, at + 1, BunsetsuKind::Nominal)?;
    let tokoro = only_token(tokens, &second.content)?;
    if !(tokoro.is(pos::NOUN) && tokoro.surface.as_ref() == "ところ") {
        return None;
    }
    let second_function = span_tokens(tokens, &second.function);
    let (copula, _) = tokoro_copula_split(second_function)?;
    let next = following_site(tokens, segments.get(at + 2));
    let ending = tokoro_tail_ending(second_function, &next)?;
    let mid_sentence_connective = shape != TokoroDaShape::ImminentVerb && is_connective(ending);
    if !(next.ends_utterance() || mid_sentence_connective) {
        return None;
    }
    let op = ConstructionOp::TokoroDa {
        shape,
        polite: second_function.iter().any(is_polite_copula_token),
        copula_past: copula.last().is_some_and(|token| token.is_ta_aux()),
        verb_rule: first.rule_id,
        tail_ending: ending,
    };
    Some(FoundMerge::own(2, NormalizedSpan::new(second.span.start, second.span.end), op))
}

pub fn is_koto_dekiru_at(tokens: &[Token], at: usize) -> bool {
    let is_case = |token: &Token, surface: &str| token.is_surface(pos::CASE_PARTICLE, surface);
    tokens.get(at).is_some_and(|koto| koto.is_koto_noun())
        && tokens.get(at + 1).is_some_and(|marker| is_case(marker, "が") || is_case(marker, "の"))
        && tokens.get(at + 2).is_some_and(|dekiru| dekiru.lemma.as_ref() == "出来る")
}

pub fn is_toiu_appositive_head(head: &Token) -> bool {
    !head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !head.is(pos::NOUN_AUX_STEM)
        && head.lemma.as_ref() != "為"
        && !semantic_class::has_sym(head.lemma.sym(), SemClass::Person)
}

pub fn is_toiu_say_verb(verb: &Token) -> bool {
    verb.is_say_verb() && !verb.is_kana_potential_of_godan()
}

pub fn predicate_toiu_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    let to_ends_first = first
        .function(tokens)
        .last()
        .is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, "と"));
    if first.rule_id != SegRule::Construction || !to_ends_first {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Predicate)?;
    let iu = only_token(tokens, &second.content)?;
    let adnominal_iu = is_toiu_say_verb(iu) && iu.form.is(JaForm::Adnominal);
    let content_noun = seg_at(segments, at + 2, BunsetsuKind::Nominal)
        .filter(|noun| !is_koto_dekiru_at(tokens, noun.content.start))
        .and_then(|noun| noun.content(tokens).first())
        .filter(|head| is_toiu_appositive_head(head));
    (adnominal_iu && second.function(tokens).is_empty() && content_noun.is_some()).then_some(2)
}

pub fn ability_tame_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    if first.rule_id != SegRule::Construction {
        return None;
    }
    if !first
        .construction
        .as_ref()
        .is_some_and(|matched| matched.koto_kind().is_some() && matched.len == 3)
    {
        return None;
    }
    let function = first.function(tokens);
    let last = function.last()?;
    let ends_stative = last.form.function.ends_clause()
        && (last.is_nai()
        || last.lemma.as_ref() == "出来る");
    if !ends_stative {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Nominal)?;
    let tail = only_token(tokens, &second.content)?;
    let is_tame = tail.is_tame_noun() && second.function(tokens).is_empty();
    let is_you_ni = tail.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様")
        && matches!(second.function(tokens), [ni] if ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI);
    (is_tame || is_you_ni).then_some(2)
}

const CONSTRUCTION_STAGES: [ConstructionStage; 11] = [
    |site| with_record(construction_merge_easy_hard(site)),
    slot_stage::<{ MergeSlot::Honorific as u8 }>,
    |site| with_record(construction_merge_koto(site)),
    |site| with_record(construction_merge_voice_ability(site)),
    |site| len_only(construction_merge_purpose_desiderative(site)),
    slot_stage::<{ MergeSlot::YamuWoEru as u8 }>,
    construction_merge_negation_conjecture,
    |site| with_record(construction_merge_kamo(site)),
    construction_merge_obligation_appearance,
    slot_stage::<{ MergeSlot::ZaruWoEru as u8 }>,
    |site| with_record(construction_merge_eru(site)),
];

pub fn copula_compound_tail_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    context: MergeContext,
) -> Option<FoundMerge> {
    let host = &segments[at];
    if host.merged_from.is_some() || !reads_as_past_copula(tokens, host) {
        return None;
    }
    table_slot(tokens, segments, at, MergeSlot::CompoundTail, context.words)
}

pub fn construction_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    context: MergeContext,
) -> Option<FoundMerge> {
    let first = &segments[at];
    let first_function = span_tokens(tokens, &first.function);
    let site = MergeSite { tokens, segments, context, at, first, first_function };
    CONSTRUCTION_STAGES.iter().find_map(|stage| stage(&site))
}

const COORDINATED_KOTO_SCAN_SEGMENTS: usize = 12;

fn is_sentence_break(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Symbol
        && span_tokens(tokens, &segment.span).iter().any(|token| token.is(pos::PERIOD))
}

fn is_topic_koto(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && only_token(tokens, &segment.content).is_some_and(|koto| koto.is_koto_noun())
        && matches!(
            segment.function(tokens),
            [marker] if marker.is_ha_or_mo()
        )
}

fn is_bare_dekiru_topic(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    koto: &Bunsetsu,
    dekiru: &Bunsetsu,
) -> bool {
    let topic_or_also = matches!(
        koto.function(tokens),
        [marker] if marker.is_ha_or_mo()
    );
    let bare_dekiru = matches!(dekiru.content(tokens), [only] if only.lemma.as_ref() == "出来る");
    let degree_word_follows = seg_at(segments, at + 3, BunsetsuKind::Nominal)
        .and_then(|next| only_token(tokens, &next.content))
        .is_some_and(|next| semantic_class::has_sym(next.surface.sym(), SemClass::SouYouSurface));
    let naku_wa_nai = dekiru.function(tokens).windows(2).any(|pair| {
        pair[0].surface.as_ref() == "なく" && pair[1].is(pos::BINDING_PARTICLE)
    }) || dekiru.function(tokens).iter().any(|token| token.is_surface(pos::FINAL_PARTICLE, "な"));
    let demonstrative_iu = segments[at]
        .content(tokens)
        .last()
        .is_some_and(|head| head.is_say_verb());
    let coordinated_koto = segments[at.saturating_sub(COORDINATED_KOTO_SCAN_SEGMENTS)..at]
        .iter()
        .rev()
        .take_while(|previous| !is_sentence_break(tokens, previous))
        .any(|previous| is_topic_koto(tokens, previous));
    topic_or_also
        && bare_dekiru
        && !degree_word_follows
        && !demonstrative_iu
        && !naku_wa_nai
        && !coordinated_koto
}

fn is_ability_subject_marker(tokens: &[Token], host: &Bunsetsu, koto: &Bunsetsu) -> bool {
    match koto.function(tokens) {
        [marker] if marker.is_surface(pos::CASE_PARTICLE, "が") => true,
        [marker] if marker.is_surface(pos::CASE_PARTICLE, "の") => {
            host.kind == BunsetsuKind::Predicate
        }
        [] => {
            host.kind == BunsetsuKind::Predicate
                && host.content(tokens).last().is_some_and(|head| head.is(pos::VERB))
        }
        _ => false,
    }
}

fn construction_merge_voice_ability(site: &MergeSite) -> Option<(usize, ConstructionMatch)> {
    let MergeSite { tokens, segments, at, first, first_function, .. } = *site;
    let [voice] = first_function else { return None };
    let is_voice = voice.is(pos::AUX_VERB)
        && voice.has_voice_lemma()
        && voice.form.is(JaForm::Adnominal);
    let second = seg_at(segments, at + 1, BunsetsuKind::Nominal)?;
    let third = seg_at(segments, at + 2, BunsetsuKind::Predicate)?;
    let is_koto = only_token(tokens, &second.content)?.is_koto_noun();
    let is_ga = is_ability_subject_marker(tokens, first, second)
        || is_bare_dekiru_topic(tokens, segments, at, second, third);
    let is_dekiru = third.content(tokens).last()?.lemma.as_ref() == "出来る";
    (is_voice && is_koto && is_ga && is_dekiru).then(|| {
        let tail = NormalizedSpan::new(second.content.start, third.content.end);
        (3, ConstructionMatch { len: 3, tail, op: ConstructionOp::Koto(KotoKind::Ability), inner: None })
    })
}

type KotoMerge = Option<(usize, ConstructionMatch)>;

fn koto_found(len: usize, kind: KotoKind, koto: &Bunsetsu, third: &Bunsetsu) -> (usize, ConstructionMatch) {
    (
        len,
        ConstructionMatch {
            len,
            tail: NormalizedSpan::new(koto.content.start, third.content.end),
            op: ConstructionOp::Koto(kind),
            inner: None,
        },
    )
}

struct KotoSite<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    at: usize,
    first: &'a Bunsetsu,
    second: &'a Bunsetsu,
    third: &'a Bunsetsu,
}

impl KotoSite<'_> {
    fn second_case_particle(&self, surface: &str) -> bool {
        let function = self.second.function(self.tokens);
        function.len() == 1 && function[0].is_surface(pos::CASE_PARTICLE, surface)
    }

    fn ability(&self) -> KotoMerge {
        let (tokens, first, second, third) = (self.tokens, self.first, self.second, self.third);
        let is_dekiru = third
            .content(tokens)
            .last()
            .is_some_and(|token| token.lemma.as_ref() == "出来る");
        let adjective_koto = first.content(tokens).last().is_some_and(|head| {
            head.is(pos::ADJECTIVE)
                && (head.form.is(JaForm::Adnominal)
                    || head.form.is(JaForm::Terminal))
        });
        let is_topic_or_also = is_bare_dekiru_topic(tokens, self.segments, self.at, second, third);
        let has_subject_marker = is_ability_subject_marker(tokens, first, second);
        ((has_subject_marker || is_topic_or_also) && is_dekiru && !adjective_koto)
            .then(|| koto_found(3, KotoKind::Ability, second, third))
    }

    fn decision(&self) -> KotoMerge {
        let (tokens, first) = (self.tokens, self.first);
        let is_suru = self
            .third
            .content(tokens)
            .first()
            .is_some_and(|token| token.lemma.as_ref() == "為る");
        let is_demonstrative_iu = first
            .content
            .start
            .checked_sub(1)
            .and_then(|index| tokens.get(index))
            .is_some_and(|token| {
                token.is(pos::ADVERB) && token.is_deictic_adverb_surface()
            })
            && first
                .content(tokens)
                .last()
                .is_some_and(|token| token.lemma.as_ref() == "言う");
        (self.second_case_particle("に")
            && is_suru
            && !is_toiu_iu_head(tokens, first)
            && !is_demonstrative_iu)
            .then(|| koto_found(3, KotoKind::Decision, self.second, self.third))
    }

    fn consequence(&self) -> KotoMerge {
        let (tokens, third) = (self.tokens, self.third);
        let is_naru = third
            .content(tokens)
            .first()
            .is_some_and(|token| token.lemma.as_ref() == "成る");
        if !(self.second_case_particle("に") && is_naru) || is_toiu_iu_head(tokens, self.first) {
            return None;
        }
        let chai_end = matches!(
            third.function(tokens),
            [.., chai] if chai.is(pos::AUX_VERB)
                && semantic_class::has_exact_lemma(chai, SemClass::ChauContracted)
                && chai.form.is_plain(JaForm::Continuative)
        );
        let nari_end = third.function.is_empty()
            && only_token(tokens, &third.content)
                .is_some_and(|nari| nari.is(pos::VERB) && nari.form.is_stem_continuative());
        if (chai_end || nari_end)
            && let Some(fourth) = seg_at(self.segments, self.at + 3, BunsetsuKind::Nominal)
            && only_token(tokens, &fourth.content)
                .is_some_and(|sou| sou.is_appearance_sou())
        {
            return Some(koto_found(4, KotoKind::Consequence, self.second, third));
        }
        Some(koto_found(3, KotoKind::Consequence, self.second, third))
    }
}

fn is_bare_or_ga_mo_wa(function: &[Token]) -> bool {
    match function {
        [particle] => {
            particle.is(pos::PARTICLE)
                && semantic_class::has_sym(particle.surface.sym(), SemClass::GaMoWaSurface)
        }
        [] => true,
        _ => false,
    }
}

fn ni_iku_host_function(function: &[Token]) -> Option<bool> {
    let len = match_ni_iku_kuru(function)?;
    match &function[len..] {
        [] => Some(false),
        rest if is_bare_past_function(rest) => Some(true),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct ExistenceHost {
    negated: bool,
    past: bool,
    light: bool,
}

impl ExistenceHost {
    fn of(
        tokens: &[Token],
        segments: &[Bunsetsu],
        at: usize,
        first: &Bunsetsu,
        first_function: &[Token],
    ) -> Option<Self> {
        let negated = is_negation_only_function(first_function);
        if negated && previous_ends_with_genitive(tokens, segments, at) {
            return None;
        }
        let ni_iku = ni_iku_host_function(first_function);
        let past = is_bare_past_function(first_function)
            || is_experience_aux_past_function(first_function)
            || is_voiced_past_function(first_function)
            || ni_iku == Some(true);
        let accepted_function = first_function.is_empty() || negated || past || ni_iku.is_some();
        let verb_host = first.content(tokens).last().is_some_and(|token| {
            (token.is(pos::VERB) || token.is(pos::SUFFIX_VERBAL))
                && !semantic_class::has_exact_lemma(token, SemClass::IuDekiruLemma)
        });
        let light = is_bare_light_verb(first.content(tokens));
        (accepted_function && verb_host).then_some(Self { negated, past, light })
    }

    fn accepts(self, existence: &Token, koto_marked: bool) -> bool {
        let is_aru = existence.is_lemma(pos::VERB, "有る");
        let is_nai = existence.is_lemma_untagged(pos::ADJECTIVE, "無い");
        let nai_closes = is_nai
            && (existence.form.is(JaForm::Terminal) || existence.form.is(JaForm::Adnominal));
        (is_aru || (!self.negated && is_nai))
            && (!self.negated || koto_marked)
            && (koto_marked || self.past || nai_closes || (self.light && is_aru))
    }
}

fn seeming_follows_existence(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    existence: &Token,
) -> bool {
    seg_at(segments, at + 3, BunsetsuKind::Nominal)
        .and_then(|fourth| only_token(tokens, &fourth.content))
        .is_some_and(|token| {
            token.is(pos::ADJECTIVAL_NOUN_AUX_STEM)
                && (semantic_class::has_exact_lemma(token, SemClass::QuoteCueResemblanceStem)
                    || (token.lemma.as_ref() == "そう-様態"
                        && existence.is_lemma_untagged(pos::ADJECTIVE, "無い")
                        && existence.form.is(JaForm::Stem)))
        })
}

fn koto_existence(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    first: &Bunsetsu,
    first_function: &[Token],
) -> KotoMerge {
    let host = ExistenceHost::of(tokens, segments, at, first, first_function)?;
    let second = seg_at(segments, at + 1, BunsetsuKind::Nominal)?;
    let second_function = second.function(tokens);
    let koto = only_token(tokens, &second.content)?;
    if !koto.is_koto_noun() || !is_bare_or_ga_mo_wa(second_function) {
        return None;
    }
    let third = seg_at(segments, at + 2, BunsetsuKind::Predicate)?;
    let existence = only_token(tokens, &third.content)?;
    if !host.accepts(existence, !second_function.is_empty()) {
        return None;
    }
    let len = if seeming_follows_existence(tokens, segments, at, existence) { 4 } else { 3 };
    Some(koto_found(len, KotoKind::Existence, second, third))
}

pub fn koto_after_merged_host_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    context: MergeContext,
) -> Option<FoundMerge> {
    let first = &segments[at];
    let first_function = span_tokens(tokens, &first.function);
    let site = MergeSite { tokens, segments, context, at, first, first_function };
    with_record(construction_merge_koto(&site))
}

fn construction_merge_koto(site: &MergeSite) -> Option<(usize, ConstructionMatch)> {
    let MergeSite { tokens, segments, at, first, first_function, .. } = *site;
    let bare_host = first_function.is_empty();
    let negated_host = is_negation_only_function(first_function);
    let guarded_negation = negated_host && previous_ends_with_genitive(tokens, segments, at);
    if (bare_host || (is_koto_aspect_host_function(first_function) && !guarded_negation))
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Nominal)
        && let Some(koto) = only_token(tokens, &second.content)
        && koto.is_koto_noun()
        && let Some(third) = seg_at(segments, at + 2, BunsetsuKind::Predicate)
    {
        let site = KotoSite { tokens, segments, at, first, second, third };
        let found = if bare_host {
            site.ability().or_else(|| site.decision()).or_else(|| site.consequence())
        } else {
            site.decision().or_else(|| site.consequence())
        };
        if found.is_some() {
            return found;
        }
    }
    koto_existence(tokens, segments, at, first, first_function)
}

fn previous_ends_with_genitive(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    at.checked_sub(1)
        .and_then(|before| seg_at(segments, before, BunsetsuKind::Nominal))
        .and_then(|before| before.function(tokens).last())
        .is_some_and(|particle| particle.is_surface(pos::CASE_PARTICLE, "の"))
}

fn polite_negative_tail(function: &[Token]) -> bool {
    let [masu, n, after_negation @ ..] = function else { return false };
    if !masu.is_masu() || !n.is_lemma(pos::AUX_VERB, "ず") {
        return false;
    }
    let after_past = match after_negation {
        [deshi, ta, rest @ ..] if deshi.is_desu_aux() && ta.is_ta_aux() => rest,
        rest => rest,
    };
    after_past.iter().all(|t| t.is(pos::FINAL_PARTICLE) || t.is(pos::CONJUNCTIVE_PARTICLE))
}

fn affirmative_aru(aru: &Token, function: &[Token]) -> bool {
    let attributive = aru.form.is(JaForm::Terminal) || aru.form.is(JaForm::Adnominal);
    let polite_follows = aru.form.is(JaForm::Continuative)
        && matches!(function, [masu, ..] if masu.is_masu() && !masu.form.is(JaForm::Irrealis));
    attributive || polite_follows
}

fn construction_merge_kamo(site: &MergeSite) -> Option<(usize, ConstructionMatch)> {
    let MergeSite { tokens, segments, at, first, first_function, .. } = *site;
    let second = seg_at(segments, at + 1, BunsetsuKind::Predicate);
    let next_shireru = second.is_some_and(|second| {
        second
            .content(tokens)
            .first()
            .is_some_and(|token| semantic_class::has_exact_lemma(token, SemClass::ShireruLemma))
    });
    if let Some(second) = second
        && kamo_merge_shape(first_function, KamoShireru::from(next_shireru)).is_some()
    {
        let tail = NormalizedSpan::new(first.function.end - 2, second.content.start + 1);
        return Some((
            2,
            ConstructionMatch { len: 2, tail, op: ConstructionOp::Kamo, inner: None },
        ));
    }

    None
}

pub fn comma_then_nominal(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    seg_at(segments, at, BunsetsuKind::Symbol)
        .is_some_and(|comma| matches!(span_tokens(tokens, &comma.span), [t] if t.is(pos::COMMA)))
        && (seg_at(segments, at + 1, BunsetsuKind::Nominal).is_some()
            || (seg_at(segments, at + 1, BunsetsuKind::Adverbial).is_some()
                && seg_at(segments, at + 2, BunsetsuKind::Predicate).is_some()
                && seg_at(segments, at + 3, BunsetsuKind::Nominal).is_some()))
}

fn construction_merge_easy_hard(site: &MergeSite) -> Option<(usize, ConstructionMatch)> {
    let MergeSite { tokens, segments, at, first, first_function, .. } = *site;
    if let Some((easy, voices)) = first_function.split_last()
        && voices.iter().all(|voice| voice.is_passive_aux())
        && easy.is(pos::SUFFIX_ADJECTIVAL)
        && easy.has_easy_hard_lemma()
        && easy.form.is_plain(JaForm::Continuative)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && second
            .content(tokens)
            .first()
            .is_some_and(|token| token.lemma.as_ref() == "成る")
    {
        let tail = NormalizedSpan::new(first.function.start + voices.len(), second.content.start + 1);
        return Some((
            2,
            ConstructionMatch { len: 2, tail, op: ConstructionOp::EasyHardNaru, inner: None },
        ));
    }

    None
}

fn construction_merge_eru(site: &MergeSite) -> Option<(usize, ConstructionMatch)> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if let Some(last) = first_function.last()
        && (last.is_passive_aux() || last.is_causative_aux())
        && last.form.is_plain(JaForm::Continuative)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && let Some(eru) = only_token(tokens, &second.content)
        && eru.is_lemma(pos::VERB, "得る")
    {
        return Some((
            2,
            ConstructionMatch {
                len: 2,
                tail: second.content.clone(),
                op: ConstructionOp::PassiveEru,
                inner: None,
            },
        ));
    }

    None
}

pub fn is_te_mo_or_tatte(function: &[Token]) -> bool {
    matches!(
        function,
        [te, mo] if te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て") && mo.is_surface(pos::BINDING_PARTICLE, "も")
    ) || matches!(function, [tatte] if tatte.is_surface(pos::CONJUNCTIVE_PARTICLE, "たって"))
}

pub fn sore_ni_shitemo_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let starts_clause = at == 0 || segments[at - 1].kind == BunsetsuKind::Symbol;
    if !starts_clause {
        return None;
    }
    let first = &segments[at];
    let sore = only_token(tokens, &first.content)?;
    if !sore.is_lemma(pos::PRONOUN, "其れ") {
        return None;
    }
    let [ni] = span_tokens(tokens, &first.function) else {
        return None;
    };
    if !ni.is_surface(pos::CASE_PARTICLE, "に") {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Predicate)?;
    let shi = only_token(tokens, &second.content)?;
    (shi.is_lemma(pos::VERB, "為る")
        && shi.form.is_plain(JaForm::Continuative)
        && matches!(second.function(tokens), [te, _] if te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て"))
        && is_te_mo_or_tatte(second.function(tokens)))
    .then_some(2)
}

pub fn is_mo_closed_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    if segment.kind != BunsetsuKind::Predicate {
        return false;
    }
    let is_terminal = |token: &Token| token.form.function.ends_clause();
    match segment.function(tokens) {
        [mo] => {
            mo.is_surface(pos::BINDING_PARTICLE, "も")
                && segment
                    .content(tokens)
                    .last()
                    .is_some_and(|head| (head.is(pos::VERB) || head.is(pos::ADJECTIVE)) && is_terminal(head))
        }
        [.., aux, mo] => mo.is_surface(pos::BINDING_PARTICLE, "も") && aux.is_mo_closing_aux(),
        [] => false,
    }
}

pub fn shika_prefix_ok(first_function: &[Token]) -> bool {
    first_function.last().is_some_and(|shika| shika.is_surface(pos::ADVERBIAL_PARTICLE, "しか"))
        && (first_function.len() == 1
            || first_function.iter().rev().nth(1).is_some_and(|prev| {
                prev.is(pos::VERB_NON_INDEPENDENT)
                    || (prev.is(pos::AUX_VERB)
                        && semantic_class::has_exact_lemma(prev, SemClass::ChauContracted))
                    || (prev.is(pos::AUX_VERB)
                        && prev.has_voice_lemma()
                        && (prev.form.is(JaForm::Terminal) || prev.form.is(JaForm::Adnominal)))
            }))
}

fn function_ends_with_trigger(
    tokens: &[Token],
    function: &NormalizedSpan,
    len: usize,
    trigger: fn(&[Token], Option<&Token>) -> Option<usize>,
) -> bool {
    let Some(start) = function.end.checked_sub(len).filter(|&start| start >= function.start) else {
        return false;
    };
    let host = start.checked_sub(1).map(|before| &tokens[before]);
    trigger(&tokens[start..function.end], host) == Some(len)
}

pub fn is_obligation_trigger(tokens: &[Token], function: &NormalizedSpan) -> bool {
    (2..=3).any(|n| function_ends_with_trigger(tokens, function, n, obligation_trigger_len))
}

pub fn is_obligation2_trigger(tokens: &[Token], function: &NormalizedSpan) -> bool {
    (1..=2).any(|n| function_ends_with_trigger(tokens, function, n, obligation2_trigger_len))
}

pub fn is_prohibition_b_trigger(first_function: &[Token]) -> bool {
    prohibition_trigger_len(first_function) == Some(first_function.len())
}

pub fn ends_with_prohibition_trigger(first_function: &[Token]) -> bool {
    let len = first_function.len();
    (1..=2).any(|n| {
        len >= n
            && prohibition_trigger_len(&first_function[len - n..]) == Some(n)
            && !(len > n
                && first_function[len - n - 1].form.is_plain(JaForm::Continuative)
                && semantic_class::has(
                    first_function[len - n - 1].lemma_untagged(),
                    SemClass::NonexistenceAdjective,
                ))
    })
}

pub fn is_cha_only_function(first_function: &[Token]) -> bool {
    matches!(first_function, [only] if only.is_te_wa_fused())
}

pub fn appearance_prefix_ok(first_function: &[Token]) -> bool {
    first_function.is_empty()
        || matches!(first_function,
            [only] if only.is(pos::AUX_VERB)
                && semantic_class::has_exact_lemma(only, SemClass::ChauContracted))
        || first_function.last().is_some_and(|token| {
            let form = token.form;
            form.is(JaForm::Continuative) || form.is(JaForm::Stem)
        })
}

pub fn ends_with_terminal_aux(first_function: &[Token]) -> bool {
    let Some(last) = first_function.last() else {
        return false;
    };
    if !(last.form.is(JaForm::Terminal) || last.form.is(JaForm::Adnominal)) {
        return false;
    }
    if last.is(pos::ADJECTIVE_NON_INDEPENDENT) && last.lemma_untagged() == "無い" {
        return true;
    }
    if !last.is(pos::AUX_VERB) {
        return false;
    }
    match last.lemma.as_ref() {
        "だ" => {
            last.surface.as_ref() == "だ"
                && first_function.len() >= 2
                && first_function[first_function.len() - 2].is(pos::NOMINALIZING_PARTICLE)
                && semantic_class::has_sym(
                    first_function[first_function.len() - 2].surface.sym(),
                    SemClass::TailNominalizer,
                )
        }
        _ => semantic_class::has_exact_lemma(last, SemClass::AuxTerminalLemma),
    }
}

pub fn is_bare_light_verb(content: &[Token]) -> bool {
    matches!(content, [verb]
        if semantic_class::has_exact_lemma(verb, SemClass::VoiceKotoGapLightVerb))
}

fn is_negation_only_function(first_function: &[Token]) -> bool {
    matches!(first_function, [only] if only.is_lemma(pos::AUX_VERB, "ない"))
}

fn is_prohibition_tail_function(first_function: &[Token]) -> bool {
    matches!(
        first_function,
        [te, wa, aux, negation]
            if te.is_te_de()
                && wa.is_lemma(pos::BINDING_PARTICLE, "は")
                && aux.is(pos::VERB_NON_INDEPENDENT)
                && negation.is_lemma(pos::AUX_VERB, "ない")
    )
}

fn is_koto_aspect_host_function(first_function: &[Token]) -> bool {
    is_negation_only_function(first_function)
        || is_prohibition_tail_function(first_function)
        || matches!(
            first_function,
            [te, aux] if te.is_te_de()
                && aux.is(pos::VERB_NON_INDEPENDENT)
                && (aux.form.is(JaForm::Adnominal) || aux.form.is(JaForm::Terminal))
        )
        || is_bare_voice_function(first_function)
}

fn is_bare_voice_function(first_function: &[Token]) -> bool {
    first_function.last().is_some_and(|last| last.form.is(JaForm::Adnominal) || last.form.is(JaForm::Terminal))
        && first_function.iter().all(|token| token.is(pos::AUX_VERB) && token.has_voice_lemma())
}

pub fn is_bare_past_function(first_function: &[Token]) -> bool {
    matches!(first_function, [only] if only.is_ta_aux())
}

fn is_voiced_past_function(first_function: &[Token]) -> bool {
    let voice_len = first_function
        .iter()
        .take_while(|token| token.is(pos::AUX_VERB) && token.has_voice_lemma())
        .count();
    let after_voice = &first_function[voice_len..];
    voice_len > 0
        && (is_bare_past_function(after_voice) || is_experience_aux_past_function(after_voice))
}

pub fn is_experience_aux_past_function(first_function: &[Token]) -> bool {
    let Some((last, aux)) = first_function.split_last() else {
        return false;
    };
    if !last.is_ta_aux() {
        return false;
    }
    match aux {
        [only] => {
            only.is(pos::AUX_VERB)
                && semantic_class::has_exact_lemma(only, SemClass::ChauTeruTokuAuxLemma)
        }
        [te, verb] => {
            te.is_te_de()
                && verb.is(pos::VERB_NON_INDEPENDENT)
                && semantic_class::has_exact_lemma(verb, SemClass::ShimauIruOkuLemma)
        }
        _ => false,
    }
}
