use crate::ja_form::{CForm, JaForm};
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};
use crate::transfer::grammar::is_interrogative_word;
use crate::transfer::normalize::NormalizedToken;

struct SpacedText<'a> {
    tokens: &'a [NormalizedToken],
    source: &'a str,
}

impl<'a> SpacedText<'a> {
    fn token(&self, at: usize) -> Option<&'a Token> {
        self.tokens.get(at).map(|normalized| &normalized.token)
    }

    fn space_before(&self, at: usize) -> bool {
        let previous = at.checked_sub(1).and_then(|previous| self.tokens.get(previous));
        let Some((previous, next)) = previous.zip(self.tokens.get(at)) else {
            return false;
        };
        self.source
            .get(previous.source_range.end..next.source_range.start)
            .is_some_and(|gap| !gap.is_empty() && gap.chars().all(char::is_whitespace))
    }

    fn ends_clause(&self, at: usize) -> bool {
        let Some((token, next)) = self.token(at).zip(self.token(at + 1)) else {
            return false;
        };
        let terminal = token.form.is_plain(JaForm::Terminal);
        let urging = token.form.is(JaForm::Volitional) || token.form.is(JaForm::Imperative);
        token.is_predicate_word()
            && (terminal || urging || token.form.is_plain(JaForm::Adnominal))
            && self.space_before(at + 1)
            && !leans_on_previous(next)
            && (terminal || (urging && !next.is_formal_noun()) || self.never_modified(at))
    }

    fn never_modified(&self, at: usize) -> bool {
        let start = at + 1;
        let Some(next) = self.token(start) else {
            return false;
        };
        next.is(pos::INTERJECTION | pos::CONJUNCTION)
            || points_or_asks(next)
            || (!next.is_formal_noun() && self.is_polite(at))
            || self.speaker_phrase_opens(start)
            || self.label_opens(start)
            || self.adverb_opens_clause(start)
    }

    fn is_polite(&self, at: usize) -> bool {
        (0..=at)
            .rev()
            .take_while(|&index| !self.space_before(index + 1) || index == at)
            .map(|index| &self.tokens[index].token)
            .take_while(|token| token.is_predicate_word() || token.is(pos::CONJUNCTIVE_PARTICLE))
            .any(|token| token.is_masu() || token.is_lemma(pos::AUX_VERB, "です"))
    }

    fn speaker_phrase_opens(&self, start: usize) -> bool {
        if !self.token(start).is_some_and(|next| next.is(pos::PRONOUN)) {
            return false;
        }
        let mut at = start + 1;
        while self.token(at).is_some_and(|token| token.is(pos::SUFFIX)) {
            at += 1;
        }
        if !self.token(at).is_some_and(|token| token.is(pos::PARTICLE) && token.surface.as_ref() != "の") {
            return false;
        }
        while self.token(at).is_some_and(|token| token.is(pos::PARTICLE)) {
            at += 1;
        }
        self.token(at).is_some_and(|token| !is_mark(token))
    }

    fn label_opens(&self, start: usize) -> bool {
        let noun_run = pos::NOUN | pos::PREFIX | pos::SUFFIX | pos::PRONOUN | pos::ADJECTIVAL_NOUN;
        let end = (start..self.tokens.len())
            .find(|&at| !self.tokens[at].token.is(noun_run))
            .unwrap_or(self.tokens.len());
        end > start && self.token(end).is_some_and(|mark| matches!(mark.surface.as_ref(), ":" | "："))
    }

    fn adverb_opens_clause(&self, start: usize) -> bool {
        let Some(next) = self.token(start) else {
            return false;
        };
        let adverb = next.is(pos::ADVERB)
            && !self.token(start + 1).is_some_and(|noun| noun.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE));
        adverb && !self.clause_modifies(start)
    }

    fn clause_modifies(&self, start: usize) -> bool {
        for at in start + 1..self.tokens.len() {
            let (before, here) = (&self.tokens[at - 1].token, &self.tokens[at].token);
            if is_mark(here) {
                return false;
            }
            let spaced = self.space_before(at);
            let attributive = before.form.is(JaForm::Terminal)
                || before.form.is(JaForm::Adnominal)
                || (!spaced && before.is(pos::VERB) && before.form.is(JaForm::Continuative));
            if attributive && before.is_predicate_word() && here.is(pos::NOUN | pos::PRONOUN | pos::PREFIX) {
                return true;
            }
            if spaced {
                return false;
            }
        }
        false
    }
}

fn is_mark(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL | pos::SYMBOL)
}

fn leans_on_previous(next: &Token) -> bool {
    is_mark(next)
        || next.is(pos::PARTICLE | pos::AUX_VERB | pos::SUFFIX | pos::AUX_STEM | pos::ADJECTIVE_NON_INDEPENDENT)
}

fn points_or_asks(next: &Token) -> bool {
    next.is(pos::PRONOUN)
        && (semantic_class::has_any(next.lemma_base(), &[SemClass::DemonstrativePronounLemma])
            || is_interrogative_word(next))
}

pub(crate) fn mark(tokens: &mut [NormalizedToken], source: &str) {
    let text = SpacedText { tokens, source };
    let ends: Vec<usize> = (0..text.tokens.len()).filter(|&at| text.ends_clause(at)).collect();
    for at in ends {
        let token = &mut tokens[at].token;
        token.mark.ends_before_space = true;
        if token.form.is_plain(JaForm::Adnominal) {
            token.form = CForm { function: JaForm::Terminal, ..token.form };
        }
    }
}
