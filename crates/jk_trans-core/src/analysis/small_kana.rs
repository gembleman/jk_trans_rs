use std::borrow::Cow;

use crate::kana::is_kana_digraph;
use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::rewrite::{RewriteLog, Splice};
use crate::token::pos;
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};
use jk_trans_text::kana_char::is_long_mark;

use super::kyukana::is_cheaper;
use super::line_analyzer::{LineAnalyzer, Trial};
use super::{analysis_or_known, hiragana_vowel, small_vowel_without_wa};

const SMALL_KANA_KIND: &str = "small-kana";
const MIN_STEM_CHARS: usize = 2;
const EMPHATIC_SOKUON: char = 'ッ';
const IMPERATIVE_VOWEL: char = 'え';

#[derive(Clone, Copy)]
struct Restoration {
    previous: char,
    small: char,
    full: char,
}

fn ends_inflection(vowel: char) -> bool {
    matches!(vowel, 'い' | 'う' | 'お' | IMPERATIVE_VOWEL)
}

fn colloquial_restoration_at(text: &str, at: usize) -> Option<Restoration> {
    let small = text[at..].chars().next()?;
    let full = small_vowel_without_wa(small).filter(|&vowel| ends_inflection(vowel))?;
    let previous = text[..at].chars().next_back()?;
    let previous_vowel = hiragana_vowel(previous)?;
    let previous_is_plain = small_vowel_without_wa(previous).is_none() && previous != 'っ';
    (previous_is_plain && previous_vowel != full).then_some(Restoration { previous, small, full })
}

fn follows_predicate(document: &NormalizedDocument, found: &NormalizedToken) -> bool {
    document.tokens.iter().any(|before| {
        before.source_range.end == found.source_range.start
            && before.token.is(pos::VERB | pos::ADJECTIVE | pos::AUX_VERB)
    })
}

fn is_known_predicate(found: &NormalizedToken) -> bool {
    !found.token.kana.is_empty() && found.token.is(pos::VERB | pos::ADJECTIVE | pos::AUX_VERB)
}

fn stem_chars_before(text: &str, found: &NormalizedToken, at: usize) -> usize {
    text[found.source_range.start..at].chars().count()
}

fn is_emphasis_mark(character: char) -> bool {
    character == EMPHATIC_SOKUON || is_long_mark(character)
}

fn reads_as_its_lemma(found: &NormalizedToken) -> bool {
    let unemphasized = found.token.kana.chars().filter(|&character| !is_emphasis_mark(character));
    !found.token.form.is_dictionary_form() || unemphasized.eq(found.token.lemma_kana.chars())
}

fn ending_fits_token(found: &NormalizedToken, restoration: Restoration) -> bool {
    restoration.full != IMPERATIVE_VOWEL || found.token.is(pos::AUX_VERB)
}

fn lies_in_particle(document: &NormalizedDocument, at: usize) -> bool {
    document.tokens.iter().any(|found| {
        found.source_range.start < at
            && found.source_range.contains(&at)
            && found.token.is(pos::PARTICLE)
    })
}

fn previous_kana_in_interjection(document: &NormalizedDocument, at: usize) -> bool {
    document.tokens.iter().any(|found| {
        found.source_range.start < at
            && found.source_range.end >= at
            && found.token.is(pos::INTERJECTION)
    })
}

fn is_own_function_word_before(document: &NormalizedDocument, previous: char, at: usize) -> bool {
    document.tokens.iter().any(|before| {
        before.source_range.end == at
            && before.source_range.len() == previous.len_utf8()
            && before.token.is(pos::PARTICLE | pos::AUX_VERB)
    })
}

fn splits_digraph(
    document: &NormalizedDocument,
    restoration: Restoration,
    at: usize,
    stem_chars: usize,
) -> bool {
    let Restoration { previous, small, .. } = restoration;
    let joined_to_previous = stem_chars > 0 || !is_own_function_word_before(document, previous, at);
    is_kana_digraph(previous, small) && joined_to_previous
}

fn has_own_stem(document: &NormalizedDocument, found: &NormalizedToken, stem_chars: usize) -> bool {
    stem_chars == 0 || stem_chars >= MIN_STEM_CHARS || follows_predicate(document, found)
}

fn restores_predicate(
    document: &NormalizedDocument,
    text: &str,
    restoration: Restoration,
    at: usize,
) -> bool {
    let covering = document.tokens.iter().find(|found| found.source_range.contains(&at));
    covering.is_some_and(|found| {
        let stem_chars = stem_chars_before(text, found, at);
        is_known_predicate(found)
            && reads_as_its_lemma(found)
            && ending_fits_token(found, restoration)
            && has_own_stem(document, found, stem_chars)
            && !splits_digraph(document, restoration, at, stem_chars)
    })
}

pub fn restore_small_vowels<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let sites: Vec<usize> = text
        .char_indices()
        .map(|(at, _)| at)
        .filter(|&at| colloquial_restoration_at(&text, at).is_some())
        .collect();
    if sites.is_empty() {
        return Ok((text, known));
    }
    let mut text = text;
    let mut current = analysis_or_known(analyzer, &text, known)?;
    for at in sites {
        let censored = log.pinned_ranges().any(|range| range.contains(&at));
        let Some(restoration) = colloquial_restoration_at(&text, at) else {
            continue;
        };
        let swallows_interjection = previous_kana_in_interjection(&current.document, at);
        if censored || lies_in_particle(&current.document, at) || swallows_interjection {
            continue;
        }
        let replacement = restoration.full.to_string();
        let end = at + restoration.small.len_utf8();
        let splice = Splice { start: at, end, with: &replacement };
        let trial = LineAnalyzer::new(analyzer).candidate(&text, &[splice])?;
        let Trial { text: candidate, costed } = trial;
        let confirmed = restores_predicate(&costed.document, &candidate, restoration, at);
        if confirmed && is_cheaper(&costed, &current) {
            log.record(SMALL_KANA_KIND, at, end, restoration.full.len_utf8());
            text = Cow::Owned(candidate);
            current = costed;
        }
    }
    Ok((text, Some(current)))
}
