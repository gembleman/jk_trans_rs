use std::borrow::Cow;

use super::char_view::CharView;
use super::elongation::{MAX_REJOINED_SITES, PROLONGED_SOUND_MARK, vowel_letter};
use super::line_analyzer::{LineAnalyzer, Trial};
use super::{analysis_or_known, is_hiragana};
use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::rewrite::{RewriteLog, Splice};
use crate::token::{Token, pos};
use crate::transfer::normalize::NormalizedDocument;

const ELONGATION_KIND: &str = "elongation";
const SOKUON: char = 'っ';
const LISTING_PARTICLES: [char; 6] = ['の', 'に', 'を', 'は', 'が', 'と'];
const CALLING_PARTICLES: [char; 5] = ['や', 'よ', 'な', 'ね', 'ぞ'];

fn is_hyphen(character: char) -> bool {
    matches!(character, '-' | '\u{2010}' | '\u{2212}' | '―' | '—')
}

fn is_dash(character: char) -> bool {
    matches!(character, '―' | '—')
}

fn is_drawable(base: char) -> bool {
    CALLING_PARTICLES.contains(&base) || vowel_letter(base).is_some()
}

fn closes_phrase(character: char) -> bool {
    matches!(character, '!' | '?' | '。' | '、' | '…' | '」' | '』' | ')' | '♪' | '♡' | '♥')
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum HyphenPlace {
    PhraseEnd,
    BetweenKana,
    SpelledOut,
}

struct HyphenSite {
    base_start: usize,
    start: usize,
    end: usize,
    place: HyphenPlace,
}

impl HyphenSite {
    fn at(view: &CharView, at: usize) -> Option<Self> {
        let base_index = at.checked_sub(1)?;
        let base = view.expect_char_at(base_index);
        if !is_hiragana(base) || base == SOKUON {
            return None;
        }
        let place = match view.char_at(at + 1) {
            Some('、' | '。') if LISTING_PARTICLES.contains(&base) => return None,
            None | Some('」' | '』') if is_dash(view.expect_char_at(at)) && !is_drawable(base) => return None,
            None => HyphenPlace::PhraseEnd,
            Some(following) if closes_phrase(following) => HyphenPlace::PhraseEnd,
            Some(following) if is_hiragana(following) && spells_out_kana(view, at) => {
                HyphenPlace::SpelledOut
            }
            Some(following) if calls_at_phrase_end(view, at + 1, following) => HyphenPlace::PhraseEnd,
            Some(following) if is_hiragana(following) => HyphenPlace::BetweenKana,
            Some(_) => return None,
        };
        Some(Self {
            base_start: view.byte_at(base_index),
            start: view.byte_at(at),
            end: view.byte_at(at + 1),
            place,
        })
    }

    fn joined_word<'d>(&self, document: &'d NormalizedDocument, mark: &str) -> Option<&'d Token> {
        let following = self.start + mark.len();
        document
            .tokens
            .iter()
            .find(|found| {
                found.source_range.start <= self.base_start && found.source_range.end > following
            })
            .map(|found| &found.token)
    }
}

fn spells_out_kana(view: &CharView, at: usize) -> bool {
    let hyphen_then_kana = |hyphen: Option<usize>, kana: Option<usize>| {
        hyphen.and_then(|index| view.char_at(index)).is_some_and(is_hyphen)
            && kana.and_then(|index| view.char_at(index)).is_some_and(is_hiragana)
    };
    hyphen_then_kana(Some(at + 2), Some(at + 3)) || hyphen_then_kana(at.checked_sub(2), at.checked_sub(3))
}

fn calls_at_phrase_end(view: &CharView, at: usize, particle: char) -> bool {
    CALLING_PARTICLES.contains(&particle) && view.char_at(at + 1).is_none_or(closes_phrase)
}

fn joins_code_or_dash(view: &CharView, at: usize) -> bool {
    let before = at.checked_sub(1).map(|before| view.expect_char_at(before));
    let after = view.char_at(at + 1);
    let is_code = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    (is_code(before) && is_code(after))
        || before.is_some_and(is_hyphen)
        || after.is_some_and(is_hyphen)
}

fn hyphen_sites(text: &str) -> Option<Vec<HyphenSite>> {
    if !text.contains(is_hyphen) {
        return None;
    }
    let view = CharView::new(text);
    (0..view.len())
        .filter(|&at| is_hyphen(view.expect_char_at(at)) && !joins_code_or_dash(&view, at))
        .map(|at| HyphenSite::at(&view, at))
        .collect()
}

pub fn read_hyphen_as_length<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    let Some(sites) = hyphen_sites(&text) else {
        return text;
    };
    let mut result = String::with_capacity(text.len() + sites.len() * 2);
    let mut last = 0;
    for site in sites.iter().filter(|site| site.place != HyphenPlace::BetweenKana) {
        result.push_str(&text[last..site.start]);
        let from = result.len();
        if site.place == HyphenPlace::PhraseEnd {
            result.push(PROLONGED_SOUND_MARK);
        }
        let old_end = from + site.end - site.start;
        log.record(ELONGATION_KIND, from, old_end, result.len() - from);
        last = site.end;
    }
    if last == 0 {
        return text;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}

pub fn join_hyphened_words<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let sites = hyphen_sites(&text).unwrap_or_default();
    if sites.is_empty() {
        return Ok((text, known));
    }
    let mut text = text;
    let mut current = analysis_or_known(analyzer, &text, known)?;
    let between = sites.iter().rev().filter(|site| site.place == HyphenPlace::BetweenKana);
    for site in between.take(MAX_REJOINED_SITES) {
        let marks: &[&str] = if text[site.end..].starts_with(SOKUON) { &["ー"] } else { &["ー", ""] };
        for &mark in marks {
            let splice = Splice { start: site.start, end: site.end, with: mark };
            let Trial { text: candidate, costed } =
                LineAnalyzer::new(analyzer).candidate(&text, &[splice])?;
            let joined = site
                .joined_word(&costed.document, mark)
                .is_some_and(|word| !word.is(pos::PARTICLE) && (!mark.is_empty() || !word.is(pos::NOUN)));
            if !joined {
                continue;
            }
            let kept = site.start - site.base_start + mark.len();
            log.record(ELONGATION_KIND, site.base_start, site.end, kept);
            text = Cow::Owned(candidate);
            current = costed;
            break;
        }
    }
    Ok((text, Some(current)))
}
