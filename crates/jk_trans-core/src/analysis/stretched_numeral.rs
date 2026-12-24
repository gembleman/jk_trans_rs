use std::borrow::Cow;
use std::ops::Range;

use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::rewrite::{RewriteLog, Splice};
use crate::token::pos;
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};

use super::elongation::{has_stretched_run, stretched_runs, ElongationMode, StretchedRun};
use super::line_analyzer::{LineAnalyzer, Trial};
use super::{analysis_or_known, is_hiragana};

const ENUMERATION_DOT: &str = "・";

struct StretchedNumeral {
    run: StretchedRun,
    mode: ElongationMode,
}

fn is_separator(normalized: &NormalizedToken) -> bool {
    normalized.token.is(pos::COMMA)
        || normalized.token.is(pos::WHITESPACE)
        || &*normalized.token.surface == ENUMERATION_DOT
}

fn in_counting_context(tokens: &[NormalizedToken], index: usize) -> bool {
    let before = tokens[..index].iter().rev().find(|normalized| !is_separator(normalized));
    let after = tokens[index + 1..].iter().find(|normalized| !is_separator(normalized));
    before.is_some_and(|normalized| normalized.token.is(pos::NOUN_NUMERAL))
        || after.is_some_and(|normalized| {
            normalized.token.is(pos::NOUN_NUMERAL) || normalized.token.is(pos::COUNTER)
        })
}

fn respelling_mode(tokens: &[NormalizedToken], index: usize) -> ElongationMode {
    let in_particle_slot = index.checked_sub(1).is_some_and(|before| {
        let host = &tokens[before].token;
        host.is(pos::PARTICLE_NI_HOST) && !host.is(pos::NOUN_PROPER_PERSON)
    });
    let heads_noun_phrase = tokens.get(index + 1).is_some_and(|after| {
        after.token.is(pos::SUFFIX_NOMINAL) || after.token.is(pos::CASE_PARTICLE)
    });
    if in_particle_slot && !heads_noun_phrase {
        ElongationMode::Delete
    } else {
        ElongationMode::Full
    }
}

fn is_stretched_numeral(normalized: &NormalizedToken) -> bool {
    normalized.token.is(pos::NOUN_NUMERAL) && normalized.token.surface.chars().all(is_hiragana)
}

fn next_site(text: &str, document: &NormalizedDocument, cursor: usize) -> Option<StretchedNumeral> {
    let mut runs = stretched_runs(text);
    document.tokens.iter().enumerate().find_map(|(index, normalized)| {
        if !is_stretched_numeral(normalized) || in_counting_context(&document.tokens, index) {
            return None;
        }
        let range = &normalized.source_range;
        let holds_run = |run: &StretchedRun| {
            run.base_start() >= cursor && range.start <= run.base_start() && run.start() < range.end
        };
        let position = runs.iter().position(holds_run)?;
        let mode = respelling_mode(&document.tokens, index);
        Some(StretchedNumeral { run: runs.remove(position), mode })
    })
}

fn leaves_no_numeral(document: &NormalizedDocument, respelled: Range<usize>) -> bool {
    document.tokens.iter().all(|normalized| {
        let range = &normalized.source_range;
        let overlaps = range.start < respelled.end && respelled.start < range.end;
        !(overlaps && normalized.token.is(pos::NOUN_NUMERAL))
    })
}

pub fn restore_stretched_numerals<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    if !has_stretched_run(&text) {
        return Ok((text, known));
    }
    let mut text = text;
    let mut current = analysis_or_known(analyzer, &text, known)?;
    let mut cursor = 0usize;
    while let Some(StretchedNumeral { run, mode }) = next_site(&text, &current.document, cursor) {
        let respelling = run.respelling(mode);
        let respelled_end = run.start() + respelling.len();
        let splice = Splice { start: run.start(), end: run.end(), with: &respelling };
        let Trial { text: candidate, costed } =
            LineAnalyzer::new(analyzer).candidate(&text, &[splice])?;
        if leaves_no_numeral(&costed.document, run.base_start()..respelled_end) {
            run.record_respelling(respelling.len(), log);
            cursor = respelled_end;
            text = Cow::Owned(candidate);
            current = costed;
        } else {
            cursor = run.end();
        }
    }
    Ok((text, Some(current)))
}
