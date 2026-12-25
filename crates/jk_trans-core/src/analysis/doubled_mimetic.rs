use std::borrow::Cow;
use std::ops::Range;

use jk_trans_text::kana_char::{hiragana_vowel, is_long_mark, katakana_to_hiragana};

use super::analysis_or_known;
use super::char_view::CharView;
use super::line_analyzer::{LineAnalyzer, Trial};
use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::rewrite::{RewriteLog, Splice};
use crate::token::pos;
use crate::transfer::normalize::NormalizedDocument;

const DOUBLED_MIMETIC_KIND: &str = "doubled-mimetic";
const UNIT_CHARS: usize = 2;
const DOUBLED_CHARS: usize = UNIT_CHARS * 2;
const SOKUON_OFFSETS: [usize; 2] = [UNIT_CHARS, 1];

struct SokuonDouble {
    whole: Range<usize>,
    sokuon: Range<usize>,
}

impl SokuonDouble {
    fn at(view: &CharView<'_>, sokuon_at: usize) -> Option<Self> {
        SOKUON_OFFSETS.iter().find_map(|&offset| {
            let first = sokuon_at.checked_sub(offset)?;
            let letters: Vec<char> = (first..=first + DOUBLED_CHARS)
                .filter(|&at| at != sokuon_at)
                .map(|at| view.char_at(at))
                .collect::<Option<_>>()?;
            let (unit, repeated) = letters.split_at(UNIT_CHARS);
            let mimetic = unit == repeated && opens_unit(unit[0]) && closes_unit(unit[1]);
            mimetic.then(|| Self {
                whole: view.byte_at(first)..view.byte_at(first + DOUBLED_CHARS + 1),
                sokuon: view.byte_at(sokuon_at)..view.byte_at(sokuon_at + 1),
            })
        })
    }

    fn is_broken_in(&self, document: &NormalizedDocument) -> bool {
        let mut touching = document.tokens.iter().filter(|found| {
            found.source_range.start < self.whole.end && self.whole.start < found.source_range.end
        });
        let read_whole = document.tokens.iter().any(|found| {
            found.source_range == self.whole
                && found.token.is(pos::ADVERB | pos::ADJECTIVAL_NOUN)
        });
        !read_whole && touching.all(|found| !found.token.is(pos::AUX_VERB))
    }

    fn reads_as_mimetic(&self, document: &NormalizedDocument) -> bool {
        let joined = self.whole.start..self.whole.end - self.sokuon.len();
        document.tokens.iter().any(|found| {
            found.source_range == joined && found.token.is(pos::ADVERB | pos::ADJECTIVAL_NOUN)
        })
    }
}

fn is_sokuon(character: char) -> bool {
    katakana_to_hiragana(character) == 'っ'
}

fn is_small_kana(character: char) -> bool {
    "ぁぃぅぇぉゃゅょゎっ".contains(katakana_to_hiragana(character))
}

fn is_vowel_letter(character: char) -> bool {
    "あいうえお".contains(katakana_to_hiragana(character))
}

fn opens_unit(character: char) -> bool {
    hiragana_vowel(katakana_to_hiragana(character)).is_some()
        && !is_small_kana(character)
        && !is_vowel_letter(character)
}

fn closes_unit(character: char) -> bool {
    !is_small_kana(character) && !is_long_mark(character) && !is_vowel_letter(character)
}

pub fn join_sokuon_doubles<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let view = CharView::new(&text);
    let found: Vec<SokuonDouble> = (0..view.len())
        .filter(|&at| view.char_at(at).is_some_and(is_sokuon))
        .filter_map(|at| SokuonDouble::at(&view, at))
        .collect();
    if found.is_empty() {
        return Ok((text, known));
    }
    let mut text = text;
    let mut current = analysis_or_known(analyzer, &text, known)?;
    let mut removed = 0;
    for double in found {
        let shift = |range: Range<usize>| range.start - removed..range.end - removed;
        let double = SokuonDouble { whole: shift(double.whole), sokuon: shift(double.sokuon) };
        let pinned = log.pinned_ranges().any(|range| range.contains(&double.sokuon.start));
        if pinned || !double.is_broken_in(&current.document) {
            continue;
        }
        let splice = Splice { start: double.sokuon.start, end: double.sokuon.end, with: "" };
        let Trial { text: candidate, costed } =
            LineAnalyzer::new(analyzer).candidate(&text, &[splice])?;
        if !double.reads_as_mimetic(&costed.document) {
            continue;
        }
        log.record(DOUBLED_MIMETIC_KIND, double.sokuon.start, double.sokuon.end, 0);
        removed += double.sokuon.len();
        text = Cow::Owned(candidate);
        current = costed;
    }
    Ok((text, Some(current)))
}
