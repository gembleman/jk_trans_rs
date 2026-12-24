use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};
use crate::transfer::surface_marks::{is_closing_bracket_punct, is_opening_punctuation};
use crate::verb_government::{self, SlotSet};

use super::headword_government_key_of;
use super::nominal_chain::{is_dative_personal, is_personal_pronoun};

const FINDING_PARTICLE: &str = "が";
const SAHEN_LEMMA: &str = "為る";
const SAYING_LEMMA: &str = "言う";

pub fn knower_of_koto<'t>(token: impl Fn(usize) -> Option<&'t Token>, koto: usize) -> Option<usize> {
    let known = token(koto)?.lemma_base() == "事"
        && token(koto + 1)?.is_surface(pos::CASE_PARTICLE, FINDING_PARTICLE)
        && is_found_out(token(koto + 2)?);
    if !known {
        return None;
    }
    let knower = outside_quotes(&token, koto).into_iter().find(|&at| stands_as_knower(&token, at))?;
    let named = is_first_person_topic(&token, knower) || !inner_predicate_takes_person(&token, knower, koto);
    named.then_some(knower)
}

fn is_found_out(verb: &Token) -> bool {
    semantic_class::has(verb.lemma_base(), SemClass::UnderstandKnowVerb)
        && semantic_class::has(verb.lemma_base(), SemClass::GaPotentialVerb)
}

fn outside_quotes<'t>(token: &impl Fn(usize) -> Option<&'t Token>, koto: usize) -> Vec<usize> {
    let mut depth = 0_i32;
    let mut found = Vec::new();
    for at in (0..koto).rev() {
        let Some(word) = token(at).filter(|word| !word.is_sentence_break_mark()) else { break };
        if is_closing_bracket_punct(&word.surface) {
            depth += 1;
        } else if is_opening_punctuation(&word.surface) {
            depth -= 1;
        } else if depth == 0 {
            found.push(at);
        }
        if depth < 0 {
            break;
        }
    }
    found
}

fn stands_as_knower<'t>(token: &impl Fn(usize) -> Option<&'t Token>, at: usize) -> bool {
    is_first_person_topic(token, at)
        || token(at).is_some_and(|person| is_personal_pronoun(person) || is_dative_personal(person))
            && token(at + 1).is_some_and(|mark| mark.is_surface(pos::CASE_PARTICLE, "に"))
            && token(at + 2).is_some_and(is_topic_or_also)
}

fn is_first_person_topic<'t>(token: &impl Fn(usize) -> Option<&'t Token>, at: usize) -> bool {
    token(at).is_some_and(Token::is_first_person_pronoun) && token(at + 1).is_some_and(is_topic_or_also)
}

fn is_topic_or_also(particle: &Token) -> bool {
    particle.is(pos::PARTICLE) && matches!(particle.surface.as_ref(), "は" | "も")
}

fn inner_predicate_takes_person<'t>(
    token: &impl Fn(usize) -> Option<&'t Token>,
    knower: usize,
    koto: usize,
) -> bool {
    let predicate = (knower + 1..koto).rev().find(|&at| {
        token(at).is_some_and(|word| {
            word.is(pos::NOUN)
                || word.is(pos::ADJECTIVE)
                || word.is(pos::ADJECTIVAL_NOUN)
                || word.is(pos::VERB) && word.lemma_base() != SAYING_LEMMA && !follows_te(token, at)
        })
    });
    let Some(at) = predicate else { return true };
    let Some(word) = token(at) else { return true };
    let sahen_noun = (word.lemma_base() == SAHEN_LEMMA)
        .then(|| at.checked_sub(1).and_then(token))
        .flatten()
        .filter(|noun| noun.is(pos::NOUN_COMMON_SURU_CAPABLE));
    let key = headword_government_key_of(sahen_noun.unwrap_or(word), sahen_noun.is_some());
    semantic_class::has(word.lemma_base(), SemClass::PersonHoldingPredicate)
        || word.is(pos::VERB) && verb_government::any_frame_has(key, SlotSet::DAT) == Some(true)
}

fn follows_te<'t>(token: &impl Fn(usize) -> Option<&'t Token>, at: usize) -> bool {
    at.checked_sub(1)
        .and_then(token)
        .is_some_and(|before| before.is(pos::CONJUNCTIVE_PARTICLE) && matches!(before.surface.as_ref(), "て" | "で"))
}
