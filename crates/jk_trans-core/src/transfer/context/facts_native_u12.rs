use crate::semantic_class::{self, SemClass};
use super::facts::FactData;
use super::punct::has_clause_feeling_mark;
use super::*;

pub fn invocation_windows(env: &FactData) -> bool {
    let tokens = env.tokens;
    let called = |index: usize, token: &Token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::SamaKamiSurface)
            && tokens
                .get(index + 1)
                .is_some_and(|after| after.is(pos::SUPPLEMENTARY_SYMBOL) || after.is_surface(pos::FINAL_PARTICLE, "よ"))
    };
    let formal = |token: &Token| token.has_formal_noun_lemma() || semantic_class::has_exact_lemma(token, SemClass::FinalNominalizerLemma);
    tokens.iter().enumerate().any(|(index, token)| called(index, token))
        || tokens.windows(2).any(|pair| pair[0].surface.as_ref() == "御" && pair[1].surface.as_ref() == "心")
        || tokens.windows(3).any(|triple| {
            (triple[0].is(pos::NOUN) || triple[0].is(pos::SUFFIX))
                && !formal(&triple[0])
                && triple[1].is_surface(pos::FINAL_PARTICLE, "よ")
                && triple[2].is(pos::SUPPLEMENTARY_SYMBOL)
        })
}

pub fn feeling_mark_line(env: &FactData) -> bool {
    has_clause_feeling_mark(env.tokens.iter())
}
