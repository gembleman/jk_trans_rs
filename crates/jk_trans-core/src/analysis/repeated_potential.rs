use crate::token::{Token, pos};
use crate::transfer::normalize::NormalizedToken;

pub fn mark(tokens: &mut [NormalizedToken]) {
    for at in 0..tokens.len() {
        let [verb, ni, again, after @ ..] = &tokens[at..] else { return };
        if !is_denied_potential_repeat(&verb.token, &ni.token, &again.token, after) {
            continue;
        }
        let (lemma, orth_base) = (verb.token.lemma.clone(), verb.token.orth_base.clone());
        let again = &mut tokens[at + 2].token;
        again.lemma = lemma;
        again.orth_base = orth_base;
        again.mark.repeated_potential = true;
    }
}

fn is_denied_potential_repeat(
    verb: &Token,
    ni: &Token,
    again: &Token,
    after: &[NormalizedToken],
) -> bool {
    if !(verb.is(pos::VERB)
        && verb.form.is_dictionary_form()
        && (ni.is_surface(pos::CASE_PARTICLE, "に") || ni.is_surface(pos::CONJUNCTIVE_PARTICLE, "に"))
        && again.is(pos::VERB))
    {
        return false;
    }
    let mut after = after.iter().map(|normalized| &normalized.token);
    let potential = again.is_potential_of_godan(verb)
        || (again.lemma == verb.lemma
            && after.next().is_some_and(|aux| aux.is_lemma(pos::AUX_VERB, "られる")));
    potential
        && after
            .find(|token| !token.is_masu())
            .is_some_and(|token| token.is_nai() || token.is_lemma(pos::AUX_VERB, "ず"))
}
