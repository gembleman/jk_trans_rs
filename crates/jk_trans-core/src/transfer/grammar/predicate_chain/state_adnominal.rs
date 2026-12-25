use super::*;
use crate::adnominal_state::{self, StateVoice};
use crate::lasting_state_stems;
use crate::noun_class::{self, NounClass};
use crate::plain_you_na_nouns;
use crate::token::CopulaForm;
use crate::transfer::ir::Retro;
use super::te_aux::UNKNOWN_STEM;

const FORMAL_HEAD_CLASSES: [SemClass; 2] = [SemClass::FormalNoun, SemClass::FormalNounLemma];

const LIKENED_THING: &str = "物";

const TIME_NOUN_CLASSES: [SemClass; 12] = [
    SemClass::TimeHeadNoun,
    SemClass::TimeUnitLemma,
    SemClass::TimeSuffixLemma,
    SemClass::TimeInterrogativeLemma,
    SemClass::FromTimeSpanLemma,
    SemClass::TimePointLemma,
    SemClass::TimeBoundaryNoun,
    SemClass::PresentStateTimeNoun,
    SemClass::DeBoundaryTimeNoun,
    SemClass::RemotePastTime,
    SemClass::YoriTimeReferenceNoun,
    SemClass::TimePeriodSuffixKanji,
];

const BLOCKING_HEAD_NOUN_CLASSES: [NounClass; 4] = [
    NounClass::Formal,
    NounClass::Activity,
    NounClass::Ability,
    NounClass::Event,
];

pub fn state_adnominal_past(
    facts: &PredicateFinish<'_>,
    stem: &Stem,
    inflection: Inflection,
) -> Inflection {
    if reads_as_state_adnominal(facts, stem, &inflection) {
        inflection.with_surface_tense(Tense::Past, true)
    } else {
        inflection
    }
}

pub fn lasting_past_adnominal(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    mut inflection: Inflection,
) -> (Stem, Inflection) {
    let recalled = inflection.tense == Tense::Past
        && inflection.polarity == Polarity::Affirmative
        && inflection.negated_op().is_none()
        && inflection.is_plain_adnominal()
        && matches!(stem.outer_op(), Some(PredOp::Progressive | PredOp::Resultative))
        && facts.ctx.adnominal_head_content_first_token.is_some_and(is_lexical_head);
    if !recalled {
        return (stem, inflection);
    }
    inflection.ending = inflection.ending.with_retro(Retro::Progressive);
    let activity = stem
        .without_outer_layer(LayerOp::Progressive)
        .filter(|inner| inner.kind == PredKind::Action && !lasting_state_stems::keeps_state(&inner.text));
    (activity.unwrap_or(stem), inflection)
}

pub fn unaware_past_adnominal(mut stem: Stem, inflection: &Inflection) -> Stem {
    if inflection.tense == Tense::Past
        && inflection.is_plain_adnominal()
        && stem.text.ends_with(UNKNOWN_STEM)
    {
        stem.kind = PredKind::Descriptive;
    }
    stem
}

pub fn plain_you_na_adnominal(facts: &PredicateFinish<'_>, stem: Stem, inflection: &Inflection) -> Stem {
    let drops_likeness = inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && inflection.is_plain_adnominal()
        && likens_ongoing_event(facts)
        && !states_likeness(facts)
        && facts
            .ctx
            .adnominal_head_content_first_token
            .is_some_and(|head| head.is(pos::NOUN) && plain_you_na_nouns::reads_plain(head.lemma_base()));
    if !drops_likeness {
        return stem;
    }
    stem.without_outer_layer_replayed(LayerOp::Appearance).unwrap_or(stem)
}

fn states_likeness(facts: &PredicateFinish<'_>) -> bool {
    let next = &facts.ctx.next;
    let thing = next.content_first_token.is_some_and(|head| head.is_lemma(pos::NOUN, LIKENED_THING));
    thing
        && match next.function_tokens {
            [] => next.next_next_kind.is_none_or(|kind| kind == BunsetsuKind::Symbol),
            [copula, rest @ ..] => {
                (copula.is_da_aux() || copula.is_copula(CopulaForm::Polite) || copula.is(pos::FINAL_PARTICLE))
                    && !rest.iter().any(|token| token.is_nai() || token.is_lemma(pos::BINDING_PARTICLE, "は"))
            }
        }
}

fn likens_ongoing_event(facts: &PredicateFinish<'_>) -> bool {
    let [hosts @ .., likeness, copula] = facts.function_tokens else {
        return false;
    };
    likeness.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様")
        && copula.is_da_aux()
        && hosts
            .last()
            .or(facts.content_tokens.last())
            .is_some_and(|host| (host.is(pos::VERB) || host.is(pos::AUX_VERB)) && !host.is_ta_aux())
}

fn is_lexical_head(head: &Token) -> bool {
    head.is(pos::NOUN) && !semantic_class::has_any(head.lemma_base(), &FORMAL_HEAD_CLASSES)
}

fn reads_as_state_adnominal(
    facts: &PredicateFinish<'_>,
    stem: &Stem,
    inflection: &Inflection,
) -> bool {
    inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && inflection.negated_op().is_none()
        && inflection.ending.same_shape(FrameEnding::ADNOMINAL)
        && stem.kind == PredKind::Action
        && facts
            .ctx
            .adnominal_head_content_first_token
            .filter(|head| is_content_head(head))
            .zip(source_voice(facts).filter(|voice| stem_voice(stem) == Some(*voice)))
            .is_some_and(|(head, voice)| {
                adnominal_state::reads_as_state(facts.content_tokens, voice, is_person_noun(head))
            })
        && stem.adnominal_supplement().is_none()
        && !has_time_noun_dependent(facts)
}

fn has_time_noun_dependent(facts: &PredicateFinish<'_>) -> bool {
    facts.ctx.prev.lazy.env_and_index().is_some_and(|(env, index)| {
        env.kakari
            .dependents(index)
            .filter_map(|dependent| env.segments.get(dependent))
            .filter_map(|segment| segment.content(env.tokens).first())
            .any(is_time_noun)
    })
}

fn is_content_head(head: &Token) -> bool {
    is_lexical_head(head)
        && !is_time_noun(head)
        && !noun_class::token_noun_classes(head)
            .iter()
            .any(|class| BLOCKING_HEAD_NOUN_CLASSES.contains(class))
}

fn is_person_noun(token: &Token) -> bool {
    noun_class::token_noun_classes(token).first() == Some(&NounClass::Person)
}

fn is_time_noun(token: &Token) -> bool {
    token.is(pos::NOUN)
        && (semantic_class::has_any(token.lemma_base(), &TIME_NOUN_CLASSES)
            || noun_class::token_noun_classes(token).contains(&NounClass::Time))
}

fn source_voice(facts: &PredicateFinish<'_>) -> Option<StateVoice> {
    let verb = facts.content_tokens.last().filter(|token| token.is(pos::VERB))?;
    let (voice, last) = match facts.function_tokens {
        [] => (StateVoice::Plain, verb),
        [aux] if aux.is_passive_aux() => (StateVoice::Passive, aux),
        [aux] if aux.is_causative_aux() => (StateVoice::Causative, aux),
        _ => return None,
    };
    last.form.is_plain(JaForm::Adnominal).then_some(voice)
}

fn stem_voice(stem: &Stem) -> Option<StateVoice> {
    match stem.layer_slice() {
        [] => Some(StateVoice::Plain),
        [layer] => match layer.op {
            LayerOp::Passive(_) | LayerOp::PassiveLexical(_) | LayerOp::PassiveDang => {
                Some(StateVoice::Passive)
            }
            LayerOp::Causative(_) | LayerOp::CausativeLexical => Some(StateVoice::Causative),
            _ => None,
        },
        _ => None,
    }
}
