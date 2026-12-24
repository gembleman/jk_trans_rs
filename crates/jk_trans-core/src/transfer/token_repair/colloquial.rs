use crate::analysis::elongation::PROLONGED_SOUND_MARK;
use crate::analysis::hiragana_vowel;
use crate::kana::kana_to_hiragana;
use crate::token::{Token, pos};

const KATAKANA_RANGE: std::ops::RangeInclusive<char> = 'ァ'..='ヺ';

fn is_small_vowel(character: char) -> bool {
    matches!(character, 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ')
}

pub fn strip_elongation(surface: &str) -> Option<String> {
    if !surface.ends_with(is_small_vowel) && !surface.contains(PROLONGED_SOUND_MARK) {
        return None;
    }
    let mut kept: String = surface.chars().filter(|&c| c != PROLONGED_SOUND_MARK).collect();
    kept.truncate(kept.trim_end_matches(is_small_vowel).len());
    (!kept.is_empty()).then_some(kept)
}

pub fn elongation_base(surface: &str) -> Option<String> {
    let mut base: Option<String> = None;
    loop {
        let current = base.as_deref().unwrap_or(surface);
        let shorter = strip_elongation(current).or_else(|| strip_same_row_vowel(current));
        let Some(shorter) = shorter else { return base };
        base = Some(shorter);
    }
}

enum LemmaStretch {
    ExtraLength,
    VowelSpelling,
}

pub fn spells_lemma_stretch<'t>(token: &Token, next: impl FnOnce() -> Option<&'t Token>) -> bool {
    match lemma_stretch(token) {
        Some(LemmaStretch::ExtraLength) => true,
        Some(LemmaStretch::VowelSpelling) => ends_phrase(next()),
        None => false,
    }
}

fn ends_phrase(next: Option<&Token>) -> bool {
    next.is_none_or(|next| {
        next.is(pos::SUPPLEMENTARY_SYMBOL)
            || next.mark.elongated
            || matches!(lemma_stretch(next), Some(LemmaStretch::ExtraLength))
    })
}

fn lemma_stretch(token: &Token) -> Option<LemmaStretch> {
    let surface: &str = &token.surface;
    if !surface.ends_with(PROLONGED_SOUND_MARK)
        || token.lemma_kana.is_empty()
        || surface.chars().next().is_some_and(|first| KATAKANA_RANGE.contains(&first))
    {
        return None;
    }
    let stem = kana_to_hiragana(&elongation_base(surface)?);
    let reading = kana_to_hiragana(&token.lemma_kana);
    match reading.strip_prefix(stem.as_str()) {
        Some("") => Some(LemmaStretch::ExtraLength),
        Some(rest) if is_long_vowel_spelling(&stem, rest) => Some(LemmaStretch::VowelSpelling),
        _ => None,
    }
}

fn is_long_vowel_spelling(stem: &str, rest: &str) -> bool {
    let mut spelled = rest.chars();
    let (Some(spelled_vowel), None) = (spelled.next(), spelled.next()) else { return false };
    let row_vowel = stem.chars().next_back().and_then(hiragana_vowel);
    row_vowel.is_some_and(|row_vowel| is_long_vowel_of(row_vowel, spelled_vowel))
}

fn is_long_vowel_of(row_vowel: char, spelled_vowel: char) -> bool {
    spelled_vowel == row_vowel || matches!((row_vowel, spelled_vowel), ('お', 'う') | ('え', 'い'))
}

fn strip_same_row_vowel(surface: &str) -> Option<String> {
    let mut chars = surface.chars().rev();
    let (last, previous) = (chars.next()?, chars.next()?);
    let is_big_vowel = matches!(last, 'あ' | 'い' | 'う' | 'え' | 'お');
    let same_row = hiragana_vowel(previous) == Some(last);
    (is_big_vowel && same_row).then(|| surface[..surface.len() - last.len_utf8()].to_string())
}
