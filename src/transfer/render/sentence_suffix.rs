use crate::token::pos;
use super::*;

const SENTENCE_SUFFIX_WORDS: usize = 6;
const ROUND_BRACKETS: [char; 4] = ['(', '（', ')', '）'];

fn ends_with_n_desu(reversed: &[&Token]) -> bool {
    matches!(reversed, [copula, nominalizer, ..]
        if nominalizer.is_surface(pos::NOMINALIZING_PARTICLE, "ん") && copula.is_desu_aux())
}

fn ends_with_nominalized_negative_copula(reversed: &[&Token]) -> bool {
    let Some(nominalizer) = reversed.iter().position(|word| word.is_lemma(pos::NOMINALIZING_PARTICLE, "の")) else {
        return false;
    };
    let after = &reversed[..nominalizer];
    let (copula, rest) = match after {
        [.., topic, copula] if topic.is_lemma(pos::BINDING_PARTICLE, "は") => (copula, &after[..after.len() - 2]),
        [.., copula] => (copula, &after[..after.len() - 1]),
        [] => return false,
    };
    copula.is_da_aux()
        && copula.opens_negated_copula()
        && matches!(rest, [negation, polite, exist]
            if exist.is_lemma(pos::VERB, "有る")
                && polite.is_masu()
                && negation.is_surface(pos::AUX_VERB, "ん"))
}

struct SentenceSuffixState<'a> {
    reversed_words: Vec<&'a Token>,
    asked: bool,
    has_word: bool,
    elongated: bool,
    ends_bare: bool,
}

impl<'a> SentenceSuffixState<'a> {
    fn prepend(&mut self, token: &'a Token) {
        if token.surface.chars().any(|character| SENTENCE_END_MARKS.contains(&character)) {
            self.reversed_words.clear();
            self.asked = false;
            self.has_word = false;
            self.elongated = false;
            self.ends_bare = true;
            return;
        }
        let symbol = token.is(pos::SUPPLEMENTARY_SYMBOL);
        let elongation = is_dialogue_elongation(token);
        self.elongated |= elongation;
        if symbol {
            if self.has_word && token.surface.chars().any(is_closing_quote_or_bracket) {
                self.ends_bare = false;
            }
        } else if !elongation {
            if !self.has_word {
                self.ends_bare = token.is(pos::AUX_VERB) || token.is_lemma(pos::FINAL_PARTICLE, "か");
            }
            self.has_word = true;
        }
        if token.is_lemma(pos::FINAL_PARTICLE, "か") {
            self.asked = true;
        } else if !symbol && !elongation && self.reversed_words.len() < SENTENCE_SUFFIX_WORDS {
            self.reversed_words.push(token);
        }
    }

    fn ends_with_n_desu(&self) -> bool {
        let words = &self.reversed_words;
        ends_with_n_desu(words) || (self.asked && ends_with_nominalized_negative_copula(words))
    }
}

fn round_bracket_states(tokens: &[Token]) -> Vec<bool> {
    let mut inside = false;
    let state_after = |token: &Token| {
        match token.surface.chars().rfind(|mark| ROUND_BRACKETS.contains(mark)) {
            Some('(' | '（') => inside = true,
            Some(_) => inside = false,
            None => {}
        }
        inside
    };
    tokens.iter().map(state_after).collect()
}

pub(in crate::transfer) struct SentenceSuffixFacts {
    pub(super) bare_from_cut: Vec<bool>,
    pub(super) n_desu_from_token: Vec<bool>,
    pub(super) in_round_brackets: Vec<bool>,
    pub(in crate::transfer) unadorned_from_cut: Vec<bool>,
}

impl SentenceSuffixFacts {
    pub(in crate::transfer) fn new<'a>(tokens: &'a [Token], origins: Origins<'a>) -> Self {
        let mut facts = Self {
            bare_from_cut: vec![true; tokens.len() + 1],
            n_desu_from_token: vec![false; tokens.len()],
            in_round_brackets: round_bracket_states(tokens),
            unadorned_from_cut: vec![true; tokens.len() + 1],
        };
        let mut suffix = SentenceSuffixState {
            reversed_words: Vec::with_capacity(SENTENCE_SUFFIX_WORDS),
            asked: false,
            has_word: false,
            elongated: false,
            ends_bare: true,
        };
        for cut in (0..=tokens.len()).rev() {
            if let Some(token) = tokens.get(cut) {
                suffix.prepend(token);
                facts.n_desu_from_token[cut] = suffix.ends_with_n_desu();
            }
            for event in origins.events_at(cut).iter().rev().filter_map(|&id| origins.event(id)) {
                suffix.prepend(&event.token);
            }
            facts.bare_from_cut[cut] = suffix.ends_bare;
            facts.unadorned_from_cut[cut] = !suffix.has_word && !suffix.elongated;
        }
        facts
    }
}
