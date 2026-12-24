use crate::symbols::symbol_of;
use crate::token::{joined_surface, pos};
use crate::transfer::context::punct::QUESTION_MARKS;
use super::*;
use crate::transfer::PoliteStyle;
use crate::transfer::table_eval::columns::RunIn;
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup};
use crate::transfer::table_eval::{self, UniqueIndex};
use crate::transfer::table_eval::static_tables::{
    FORMAL_COPULA_REF, FORMAL_PHRASE_REF, FormalCopulaRowIn, FormalPhraseRow,
};
use jk_trans_rules_ir::table_ir::fixed::Realization;
use std::sync::LazyLock;

static PHRASE_INDEX: LazyLock<UniqueIndex<FormalPhraseRow>> = LazyLock::new(|| UniqueIndex::of(FORMAL_PHRASE_REF));

fn formal_phrase_of(surface: &str) -> Option<&'static str> {
    match PHRASE_INDEX.get(surface)?.out() {
        Realization::Word(formal) => Some(formal),
        _ => None,
    }
}

fn formal_copula_of(spoken: (&str, &str)) -> Option<(&'static str, &'static str)> {
    let with_symbols = [symbol_of(spoken.0)];
    let without_symbols = [symbol_of(spoken.1)];
    let input = FormalCopulaRowIn {
        spoken_with: RunIn { tokens: &[], symbols: &with_symbols },
        spoken_without: RunIn { tokens: &[], symbols: &without_symbols },
    };
    match table_eval::select(FORMAL_COPULA_REF, &input) {
        ShapeLookup::Selected(Chosen { row, .. }) => match row.out() {
            Realization::Attached { with_coda, without_coda } => Some((with_coda, without_coda)),
            _ => None,
        },
        ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
    }
}

fn ends_with_bare_copula(span: &[Token]) -> bool {
    let without_ka = match span.split_last() {
        Some((last, rest)) if last.is_lemma(pos::FINAL_PARTICLE, "か") => rest,
        _ => span,
    };
    without_ka.last().is_some_and(|token| token.is(pos::AUX_VERB))
}

fn asks_after<'t>(mut following: impl Iterator<Item = &'t Token>) -> bool {
    following
        .find(|token| token.is_sentence_end_mark() && token.surface.contains(['?', '!', '。']))
        .is_some_and(|token| token.surface.contains(QUESTION_MARKS))
}

fn closes_sentence_bare<'t>(following: impl Iterator<Item = &'t Token>) -> bool {
    let mut last_word: Option<&Token> = None;
    for token in following {
        if token.is_sentence_end_mark() {
            break;
        }
        if !token.is(pos::SUPPLEMENTARY_SYMBOL) {
            last_word = Some(token);
        }
    }
    last_word.is_none_or(|token| token.is(pos::AUX_VERB) || token.is_lemma(pos::FINAL_PARTICLE, "か"))
}

impl TransferPlanner<'_> {
    pub(super) fn formal_dict_phrase(&self, tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
        if matches!(self.options.polite, PoliteStyle::Haeyo) {
            return None;
        }
        let phrase = bunsetsu::span_tokens(tokens, &segment.content);
        let surface = joined_surface(phrase);
        let formal = formal_phrase_of(&surface)?;
        let following = self.line.origins().tokens_from_cut(tokens, segment.content.end);
        closes_sentence_bare(following).then_some(formal)
    }

    pub(super) fn formal_comma_copula(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        spoken: (&'static str, &'static str),
    ) -> (&'static str, &'static str) {
        if matches!(self.options.polite, PoliteStyle::Haeyo) {
            return spoken;
        }
        let following = || self.line.origins().tokens_from_cut(tokens, segment.span.end);
        let bare = ends_with_bare_copula(bunsetsu::span_tokens(tokens, &segment.span))
            && closes_sentence_bare(following());
        let Some(formal) = bare.then(|| formal_copula_of(spoken)).flatten() else {
            return spoken;
        };
        match asks_after(following()) {
            true => formal_copula_of(formal).unwrap_or(formal),
            false => formal,
        }
    }
}
