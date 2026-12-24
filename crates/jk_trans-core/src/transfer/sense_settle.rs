use super::normalize::NormalizedDocument;
use super::token_origins::{GrammarTokens, TokenOrigin};
use crate::lemma::TailKind;
use crate::sense_choice::{SensePrediction, SenseSettlement, SenseState, Withdrawal};
use crate::token::{LexicalChoice, Token};

fn sole_owner(source: usize, origins: &[TokenOrigin]) -> Option<usize> {
    origins.iter().position(|origin| origin.sources.ranges().eq(std::iter::once(source..source + 1)))
}

fn containing_owner(source: usize, origins: &[TokenOrigin]) -> Option<usize> {
    origins.iter().position(|origin| origin.sources.ranges().any(|range| range.contains(&source)))
}

pub fn owner_of(prediction: SensePrediction, origins: &[TokenOrigin]) -> Option<usize> {
    sole_owner(prediction.token, origins).or_else(|| containing_owner(prediction.token, origins))
}

fn state_of(prediction: SensePrediction, tokens: &[Token], origins: &[TokenOrigin]) -> SenseState {
    if prediction.class.key.is_none() {
        return SenseState::Default;
    }
    let Some(at) = sole_owner(prediction.token, origins) else {
        return SenseState::LostMerge;
    };
    let token = &tokens[at];
    if !prediction.class.pos.accepts(token) || token.lemma.untagged() != prediction.class.lemma {
        SenseState::LostLemma
    } else if token.lemma.tail_kind() != TailKind::None {
        SenseState::TailRule
    } else {
        SenseState::Chosen { grammar_token: at }
    }
}

pub fn settle_senses(grammar: &mut GrammarTokens, document: &NormalizedDocument) {
    if document.sense_predictions.is_empty() {
        return;
    }
    let settlements: Vec<SenseSettlement> = {
        let view = grammar.view(document);
        let origins = view.slice(0..view.len());
        document
            .sense_predictions
            .iter()
            .map(|&prediction| SenseSettlement {
                prediction,
                state: state_of(prediction, &grammar.tokens, origins),
            })
            .collect()
    };
    for (grammar_token, key) in settlements.iter().filter_map(SenseSettlement::chosen) {
        let choice = LexicalChoice::new(key, grammar_token);
        grammar.tokens[grammar_token].lemma = key.into();
        grammar.tokens[grammar_token].mark.set_lexical_choice(Some(choice));
    }
    grammar.senses = settlements;
}

pub fn withdraw_unrealized(grammar: &mut GrammarTokens, withdrawals: &[Withdrawal]) {
    for settlement in &mut grammar.senses {
        let Some((grammar_token, _)) = settlement.chosen() else { continue };
        if let Some(withdrawal) = withdrawals.iter().find(|w| w.grammar_token == grammar_token) {
            grammar.tokens[grammar_token].lemma = settlement.prediction.class.lemma.into();
            grammar.tokens[grammar_token].mark.set_lexical_choice(None);
            settlement.state = SenseState::Withdrawn { reason: withdrawal.reason };
        }
    }
}
