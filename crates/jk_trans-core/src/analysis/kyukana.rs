use std::borrow::Cow;

use crate::ja_form::{CForm, JaForm};
use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::rewrite::{RewriteLog, Splice};
use crate::token::{ctype, pos, Token};
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};

use super::line_analyzer::{LineAnalyzer, Trial};
use super::analysis_or_known;

const KYUKANA_KIND: &str = "kyukana";
const LARGE_TSU: char = 'つ';
const SMALL_TSU: &str = "っ";
const QUOTATIVE_TTE: &str = "って";

fn begins_ta_or_te(character: char) -> bool {
    matches!(character, 'た' | 'て')
}

fn large_tsu_before_ta_or_te(text: &str) -> Vec<usize> {
    text.char_indices()
        .zip(text.chars().skip(1))
        .filter(|&((_, tsu), next)| tsu == LARGE_TSU && begins_ta_or_te(next))
        .map(|((at, _), _)| at)
        .collect()
}

fn is_ta_or_te_tail(token: &Token) -> bool {
    let past_auxiliary = token.is(pos::AUX_VERB) && !token.conjugation_type.is(ctype::AUX_TAI);
    (past_auxiliary || token.is(pos::PARTICLE)) && token.surface.starts_with(begins_ta_or_te)
}

fn token_starting_at(document: &NormalizedDocument, start: usize) -> Option<&Token> {
    document.tokens.iter().find(|found| found.source_range.start == start).map(|found| &found.token)
}

fn is_misread_tsu(document: &NormalizedDocument, at: usize) -> bool {
    let covering = document.tokens.iter().find(|found| found.source_range.contains(&at));
    let Some(covering) = covering else {
        return false;
    };
    if covering.token.is(pos::ADVERB) {
        return false;
    }
    let tsu_end = at + LARGE_TSU.len_utf8();
    if covering.source_range.end > tsu_end {
        return covering.token.is(pos::NOUN);
    }
    token_starting_at(document, tsu_end).is_some_and(is_ta_or_te_tail)
}

fn is_plain_terminal_predicate(token: &Token) -> bool {
    token.is(pos::VERB | pos::ADJECTIVE | pos::AUX_VERB) && token.form.is_plain(JaForm::Terminal)
}

fn is_quotative_after_predicate(document: &NormalizedDocument, tte: &NormalizedToken) -> bool {
    let after_predicate = document.tokens.iter().any(|before| {
        before.source_range.end == tte.source_range.start
            && is_plain_terminal_predicate(&before.token)
    });
    let noun_shaped = token_starting_at(document, tte.source_range.end)
        .is_some_and(|after| after.is(pos::CASE_PARTICLE | pos::BINDING_PARTICLE));
    after_predicate && !noun_shaped
}

fn sokuon_confirmed(original: &NormalizedDocument, trial: &NormalizedDocument, at: usize) -> bool {
    let sokuon_end = at + SMALL_TSU.len();
    let starts_on_original_boundary = |start: usize| token_starting_at(original, start).is_some();
    let predicate_before_tail = trial.tokens.iter().any(|found| {
        found.source_range.end == sokuon_end
            && found.token.is(pos::VERB | pos::ADJECTIVE | pos::AUX_VERB)
            && found.token.form == CForm::CONTINUATIVE_SOKUONBIN
            && starts_on_original_boundary(found.source_range.start)
            && token_starting_at(trial, sokuon_end).is_some_and(is_ta_or_te_tail)
    });
    let quotative_tte = trial.tokens.iter().any(|found| {
        let at_quotative_position = if found.source_range.start == at {
            is_quotative_after_predicate(trial, found)
        } else {
            starts_on_original_boundary(found.source_range.start)
        };
        found.source_range.contains(&at)
            && found.token.is(pos::PARTICLE | pos::CONJUNCTION)
            && found.token.surface.ends_with(QUOTATIVE_TTE)
            && at_quotative_position
    });
    predicate_before_tail || quotative_tte
}

pub(super) fn is_cheaper(trial: &CostedDocument, original: &CostedDocument) -> bool {
    matches!(
        (trial.path_cost, original.path_cost),
        (Some(trial_cost), Some(original_cost)) if trial_cost < original_cost
    )
}

pub fn restore_small_tsu<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let sites = large_tsu_before_ta_or_te(&text);
    if sites.is_empty() {
        return Ok((text, known));
    }
    let mut text = text;
    let mut current = analysis_or_known(analyzer, &text, known)?;
    for at in sites {
        let censored = log.pinned_ranges().any(|range| range.contains(&at));
        if censored || !is_misread_tsu(&current.document, at) {
            continue;
        }
        let splice = Splice { start: at, end: at + LARGE_TSU.len_utf8(), with: SMALL_TSU };
        let Trial { text: candidate, costed } =
            LineAnalyzer::new(analyzer).candidate(&text, &[splice])?;
        let confirmed = sokuon_confirmed(&current.document, &costed.document, at);
        if confirmed && is_cheaper(&costed, &current) {
            log.record(KYUKANA_KIND, at, at + LARGE_TSU.len_utf8(), SMALL_TSU.len());
            text = Cow::Owned(candidate);
            current = costed;
        }
    }
    Ok((text, Some(current)))
}
