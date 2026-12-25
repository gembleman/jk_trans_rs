use crate::conjugate::Stem;
use crate::ja_form::JaForm;
use crate::token::pos;
use crate::transfer::grammar::predicate_chain::{asked_statement, fact_told_with_zo, ka_closing};
use crate::transfer::polite_ending;
use crate::transfer::sentence_seal::da_follows_casual_word;
use crate::transfer::speech::SpeechStyle;
use super::*;

const CONJECTURE_STEM_END: char = '겠';

impl PlanRenderer<'_> {
    fn node_ends_with_ka(&self) -> bool {
        ka_closing::node_ends_with_ka(self.tokens, self.node_span)
    }

    fn node_ends_with_nuance_particle(&self) -> bool {
        let (start, end) = self.node_span;
        end > start
            && end
                .checked_sub(1)
                .and_then(|index| self.tokens.get(index))
                .is_some_and(|token| token.is(pos::FINAL_PARTICLE) && token.surface.as_ref() != "か")
    }

    fn sentence_suffix_facts(&self) -> &SentenceSuffixFacts {
        self.sentence_suffix_facts.get_or_init(|| SentenceSuffixFacts::new(self.tokens, self.origins))
    }

    fn rest_of_sentence_ends_bare(&self) -> bool {
        let (_, end) = self.node_span;
        self.sentence_suffix_facts().bare_from_cut.get(end).copied().unwrap_or(true)
    }

    pub(super) fn rendered_inflection(
        &self,
        inflection: &inflection::Inflection,
        stem: Option<&Stem>,
    ) -> inflection::Inflection {
        let seal = self.sentence_seal;
        let ka_closing = seal.ka_closing.filter(|_| !stem.is_some_and(Stem::realizes_question));
        let asked = inflection::with_unmarked_ask(
            self.with_plain_da_explanation(inflection),
            seal.question_mark,
            ka_closing,
            ka_closing.is_some() && seal.volitional_ask,
            self.node_ends_with_ka(),
        );
        let marked = inflection::with_asked_by_mark(asked, seal.asks_own_clause());
        let shaped = if seal.asks_own_clause() {
            asked_statement::with_asked_statement(marked, self.tokens, self.node_span)
        } else {
            marked
        };
        let shaped = if seal.asks_own_clause() { shaped } else { self.with_told_fact(shaped, stem) };
        let bare = || ka_closing::asks_in_bare_form(self.tokens, self.node_span.0);
        inflection::with_asked_final(shaped, seal.asks_own_clause(), self.node_ends_with_ka(), bare)
    }

    fn with_told_fact(
        &self,
        inflection: inflection::Inflection,
        stem: Option<&Stem>,
    ) -> inflection::Inflection {
        let (start, end) = self.node_span;
        let node = self.tokens.get(start..end).unwrap_or(&[]);
        let ending = fact_told_with_zo(inflection.ending, node, stem.map(|stem| stem.kind));
        inflection::Inflection { ending, ..inflection }
    }

    fn with_plain_da_explanation(
        &self,
        inflection: &inflection::Inflection,
    ) -> inflection::Inflection {
        let (_, end) = self.node_span;
        let ending = match end.checked_sub(2).and_then(|from| self.tokens.get(from..end)) {
            Some([nominalizer, da]) if self.sentence_seal.plain_da_tail => {
                grammar::predicate_chain::plain_da_explanation(
                    inflection.ending,
                    nominalizer,
                    std::slice::from_ref(da),
                    inflection.polite,
                )
            }
            _ => inflection.ending,
        };
        inflection::Inflection { ending, ..inflection.clone() }
    }

    fn node_has_clipped_desu(&self) -> bool {
        let (start, end) = self.node_span;
        self.tokens.get(start..end).unwrap_or(&[]).iter().any(|token| {
            token.is(pos::AUX_VERB) && token.has_desu_lemma() && token.orth_base.starts_with(['っ', 'ッ'])
        })
    }

    fn sentence_ends_with_n_desu(&self) -> bool {
        let (start, _) = self.node_span;
        self.sentence_suffix_facts().n_desu_from_token.get(start).copied().unwrap_or(false)
    }

    fn asked_honorific_verb(&self) -> Option<&str> {
        let (start, end) = self.node_span;
        self.tokens
            .get(start..end)?
            .windows(2)
            .filter(|pair| pair[0].is(pos::VERB) && pair[1].is_lemma(pos::AUX_VERB, "ます"))
            .map(|pair| pair[0].lemma.as_ref())
            .find(|&lemma| matches!(lemma, "下さる" | "為さる"))
    }

    fn honorific_question_ending(
        &self,
        stem: &Stem,
        register: inflection::Register,
    ) -> Option<&'static str> {
        let verb = self.asked_honorific_verb()?;
        let conjectured = stem.text.ends_with(CONJECTURE_STEM_END);
        if !conjectured && verb != "下さる" {
            return None;
        }
        match (conjectured, register) {
            (true, inflection::Register::Haeyo) => Some("어요"),
            (true, inflection::Register::Hapsyo) => Some("습니까"),
            (false, inflection::Register::Haeyo) => Some("겠어요"),
            (false, inflection::Register::Hapsyo) => Some("겠습니까"),
            _ => None,
        }
    }

    fn clause_ends_with_volitional_masu(&self) -> bool {
        let (start, end) = self.node_span;
        let is_symbol = |token: &Token| token.is(pos::SUPPLEMENTARY_SYMBOL);
        self.tokens
            .get(start..end)
            .and_then(|node| node.iter().rposition(|token| !is_symbol(token)))
            .map(|last| start + last)
            .is_some_and(|last| {
                self.tokens[last].is_masu()
                    && self.tokens[last].form.is(JaForm::Volitional)
                    && self.tokens.get(last + 1).is_none_or(is_symbol)
            })
    }

    pub(super) fn polite_closing_ending(
        &self,
        stem: &Stem,
        inflection: &inflection::Inflection,
        register: inflection::Register,
    ) -> Option<&'static str> {
        use inflection::Register as R;
        if !inflection.polite
            || inflection.tense != inflection::Tense::NonPast
            || inflection.polarity != inflection::Polarity::Affirmative
        {
            return None;
        }
        match inflection.final_mood()? {
            ir::FinalMood::Question => self.honorific_question_ending(stem, register),
            ir::FinalMood::Propositive => (register == R::Haeyo
                && inflection.ending.typed.final_shade.is_none()
                && !stem.text.ends_with(CONJECTURE_STEM_END)
                && self.clause_ends_with_volitional_masu())
            .then_some("죠"),
            _ => None,
        }
    }

    fn node_ends_bare(&self) -> bool {
        self.rest_of_sentence_ends_bare()
            && !self.node_ends_with_nuance_particle()
            && !self.node_has_clipped_desu()
            && !self.sentence_ends_with_n_desu()
    }

    fn node_in_round_brackets(&self) -> bool {
        let (start, _) = self.node_span;
        self.sentence_suffix_facts().in_round_brackets.get(start).copied().unwrap_or(false)
    }

    pub(super) fn speech_style(&self) -> SpeechStyle {
        if !self.polite_sentence && self.dialogue && !self.node_in_round_brackets() {
            SpeechStyle::PlainDialogue
        } else {
            SpeechStyle::Other
        }
    }

    fn dialogue_register(&self, inflection: &inflection::Inflection) -> bool {
        let (_, end) = self.node_span;
        if da_follows_casual_word(self.tokens, end) {
            return true;
        }
        if self.sentence_seal.closes_with_bare_da {
            return self.spoken_line && inflection.ending != ir::NOUN_CLAUSE_DA;
        }
        self.dialogue || self.spoken_line
    }

    fn ending_register(&self, inflection: &inflection::Inflection) -> Option<inflection::Register> {
        let (_, end) = self.node_span;
        inflection.polite.then(|| self.tokens.get(..end).and_then(polite_ending::register_of))?
    }

    pub(super) fn register_for(&self, inflection: &inflection::Inflection) -> inflection::Register {
        inflection::choose_register(
            self.options,
            inflection,
            self.sentence_seal,
            self.node_ends_with_ka(),
            self.node_ends_bare(),
            self.dialogue_register(inflection),
            self.spoken_line,
            self.ending_register(inflection),
        )
    }

    pub(super) fn asked_in_hapsyo(
        &self,
        text: String,
        inflection: &inflection::Inflection,
        register: inflection::Register,
    ) -> String {
        inflection::hapsyo_question(text, inflection, register, self.sentence_seal.question_mark)
    }
}
