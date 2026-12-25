use crate::Token;
use crate::ja_form::CForm;
use crate::token::{pos, verb_bases_of_renyou};
use crate::transfer::normalize::NormalizedToken;

fn repeats_as_verb(noun: &Token, particle: &Token, verb: &Token) -> bool {
    noun.is(pos::NOUN_COMMON)
        && particle.is(pos::CASE_PARTICLE)
        && particle.surface.as_ref() == "に"
        && verb.is(pos::VERB)
        && verb_bases_of_renyou(noun.surface.as_ref()).iter().any(|base| base.as_str() == verb.orth_base.as_ref())
}

fn read_as_verb(noun: &Token, verb: &Token) -> Token {
    let mut read = noun.clone();
    read.pos = verb.pos.clone();
    read.lemma = verb.lemma.clone();
    read.orth_base = verb.orth_base.clone();
    read.conjugation_type = verb.conjugation_type.clone();
    read.form = CForm::CONTINUATIVE_GENERAL;
    read
}

pub fn read_renyou_repeat(tokens: &[NormalizedToken]) -> Option<Vec<NormalizedToken>> {
    let repeats: Vec<usize> = tokens
        .windows(3)
        .enumerate()
        .filter(|(_, run)| repeats_as_verb(&run[0].token, &run[1].token, &run[2].token))
        .map(|(at, _)| at)
        .collect();
    if repeats.is_empty() {
        return None;
    }
    let mut result = tokens.to_vec();
    for at in repeats {
        result[at].token = read_as_verb(&tokens[at].token, &tokens[at + 2].token);
    }
    Some(result)
}
