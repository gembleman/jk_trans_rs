use crate::dictionary::Dictionary;
use crate::token::{Token, e_row_end_to_u_row, pos};
use crate::transfer::grammar::predicate_chain::stem::{
    ABILITY_KOREAN, godan_potential_dictionary_override,
};
use crate::transfer::normalize::NormalizedToken;
use crate::verb_transitivity::{Transitivity, is_path_motion_verb, transitivity_of_verb};

struct TransitiveBase {
    lemma: Option<String>,
    spelling: String,
}

pub fn settle(tokens: &mut [NormalizedToken], dictionary: &Dictionary) {
    for at in 1..tokens.len() {
        let next = tokens.get(at + 1).map(|normalized| &normalized.token);
        let Some(base) = transitive_base_of_potential(&tokens[at].token, next, dictionary) else {
            continue;
        };
        if !has_object_in_clause(&tokens[..at]) {
            continue;
        }
        let verb = &mut tokens[at].token;
        if let Some(lemma) = base.lemma {
            verb.lemma = lemma.into();
        }
        verb.orth_base = base.spelling.into();
        verb.mark.object_potential = true;
    }
}

fn transitive_base_of_potential(
    verb: &Token,
    next: Option<&Token>,
    dictionary: &Dictionary,
) -> Option<TransitiveBase> {
    if next.is_some_and(Token::is_causative_aux) || verb.has_receive_benefactive_lemma() {
        return None;
    }
    let spelling = e_row_end_to_u_row(verb.orth_base.strip_suffix('る')?)?;
    let lemma = verb.godan_base_of_lexical_potential(next);
    let analyzed_as_potential = lemma.is_none() && verb.is_godan_potential_verb();
    let moves_by_itself =
        transitivity_of_verb(&verb.orth_base) == Some(Transitivity::Intransitive);
    if !(analyzed_as_potential && !has_ability_row(verb, dictionary)) && !moves_by_itself {
        return None;
    }
    let base = lemma.as_deref().unwrap_or(verb.lemma_base_untagged());
    (transitivity_of_verb(base) == Some(Transitivity::Transitive)
        && !is_path_motion_verb(&verb.orth_base))
    .then_some(TransitiveBase { lemma, spelling })
}

fn has_ability_row(verb: &Token, dictionary: &Dictionary) -> bool {
    godan_potential_dictionary_override(dictionary, verb)
        .is_some_and(|row| row.korean.contains(ABILITY_KOREAN))
}

fn has_object_in_clause(before: &[NormalizedToken]) -> bool {
    for at in (0..before.len()).rev() {
        let token = &before[at].token;
        if token.is_surface(pos::CASE_PARTICLE, "を") {
            return true;
        }
        let closes_an_adverb = token.is_surface(pos::CASE_PARTICLE, "と")
            && at.checked_sub(1).is_some_and(|word| before[word].token.is(pos::ADVERB));
        if !closes_an_adverb && !stands_between_object_and_verb(token) {
            return false;
        }
    }
    false
}

fn stands_between_object_and_verb(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::ADVERB)
        || token.is(pos::ADJECTIVAL_NOUN)
        || (token.is_da_aux() && token.surface.as_ref() == "に")
        || token.is(pos::BINDING_PARTICLE)
        || token.is(pos::ADVERBIAL_PARTICLE)
        || token.is_surface(pos::CASE_PARTICLE, "に")
        || token.is_surface(pos::CASE_PARTICLE, "で")
}
