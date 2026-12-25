use crate::ja_form::{CForm, JaForm};
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};
use crate::transfer::grammar::is_interrogative_word;
use crate::transfer::normalize::NormalizedToken;

const SPEECH_VERB_REACH: usize = 3;
const QUOTING_OPENERS: [char; 6] = ['「', '『', '“', '〈', '《', '【'];

fn modifies_as_it_stands(tokens: &[NormalizedToken], at: usize) -> bool {
    let token = &tokens[at].token;
    let ends_alike = token.is(pos::VERB | pos::VERB_NON_INDEPENDENT | pos::ADJECTIVE)
        || token.is_lemma(pos::AUX_VERB, "ない");
    let speaks = tokens[at.saturating_sub(SPEECH_VERB_REACH)..=at].iter().any(|near| {
        near.token.is(pos::VERB)
            && semantic_class::has_sym(near.token.lemma.sym(), SemClass::QuoteVerbSay)
    });
    token.form.is_plain(JaForm::Terminal) && ends_alike && !speaks
}

fn is_noun_phrase_part(token: &Token) -> bool {
    token.is(pos::NOUN
        | pos::PRONOUN
        | pos::PREFIX
        | pos::SUFFIX
        | pos::ADNOMINAL
        | pos::ADJECTIVE
        | pos::ADJECTIVAL_NOUN)
        || token.is_no_case_particle()
        || token.is_na_surface_copula()
}

fn names_thing(quoted: &[NormalizedToken]) -> bool {
    let words: Vec<&Token> = quoted.iter().map(|normalized| &normalized.token).collect();
    let phrase = match words.as_slice() {
        [head @ .., word, ka]
            if ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") && is_interrogative_word(word) =>
        {
            return head.iter().all(|token| is_noun_phrase_part(token));
        }
        phrase => phrase,
    };
    phrase.last().is_some_and(|head| head.is(pos::NOUN | pos::PRONOUN | pos::SUFFIX))
        && phrase.iter().all(|token| is_noun_phrase_part(token))
}

fn opens_noun_phrase(tokens: &[NormalizedToken], at: usize) -> bool {
    if !tokens.get(at).is_some_and(|next| next.token.surface.starts_with(QUOTING_OPENERS)) {
        return false;
    }
    let inside = &tokens[at + 1..];
    let closer = inside.iter().position(|next| next.token.is(pos::BRACKET_CLOSE));
    closer.is_some_and(|closer| names_thing(&inside[..closer]))
}

pub(crate) fn mark(tokens: &mut [NormalizedToken], source: &str) {
    let modifying: Vec<usize> = (1..tokens.len())
        .filter(|&next| {
            let (before, after) = (&tokens[next - 1], &tokens[next]);
            source.get(before.source_range.end..after.source_range.start) == Some("")
                && modifies_as_it_stands(tokens, next - 1)
                && opens_noun_phrase(tokens, next)
        })
        .map(|next| next - 1)
        .collect();
    for at in modifying {
        let token = &mut tokens[at].token;
        token.form = CForm { function: JaForm::Adnominal, ..token.form };
    }
}
