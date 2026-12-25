use jk_trans_text::hangul::is_hangul_syllable;
use crate::dictionary::{Dictionary, EntryRef};
use crate::hangul::{jong, set_last_jong};
use crate::kana::is_kana_char;
use crate::token::intern;
use jk_trans_text::kana_char::katakana_to_hiragana;

pub const INTERJECTION_POS: &str = "感動詞-一般";

const MIN_FOLDED_RUN: usize = 1;

pub fn is_repeatable_kana(character: char) -> bool {
    is_kana_char(character) && !matches!(katakana_to_hiragana(character), 'ぁ'..='ぉ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'っ' | 'ん')
}

fn is_sokuon(character: char) -> bool {
    matches!(character, 'っ' | 'ッ')
}

pub fn is_sokuon_only(surface: &str) -> bool {
    let mut characters = surface.chars();
    characters.next().is_some_and(is_sokuon) && characters.next().is_none()
}

pub fn without_sokuon(surface: &str) -> (&str, bool) {
    match surface.strip_suffix(is_sokuon) {
        Some(body) if !body.is_empty() => (body, true),
        _ => (surface, false),
    }
}

pub fn single_kana_run(surface: &str) -> Option<char> {
    let mut characters = without_sokuon(surface).0.chars();
    let first = characters.next().filter(|&character| is_repeatable_kana(character))?;
    characters.all(|character| character == first).then_some(first)
}

struct TrailingRun<'a> {
    stem: &'a str,
    kana: char,
    length: usize,
}

fn trailing_run(surface: &str) -> Option<TrailingRun<'_>> {
    let kana = surface.chars().next_back().filter(|&character| is_repeatable_kana(character))?;
    let stem = surface.trim_end_matches(kana);
    let length = surface[stem.len()..].chars().count();
    (!stem.is_empty() && length > MIN_FOLDED_RUN).then_some(TrailingRun { stem, kana, length })
}

fn last_syllable_repeated(korean: &str, extra: usize) -> Option<&'static str> {
    let last = korean.chars().next_back().filter(|character| is_hangul_syllable(*character))?;
    let stretched = format!("{korean}{}", last.to_string().repeat(extra));
    intern(&stretched).ok()
}

pub fn stretched_entry<'d>(dictionary: &'d Dictionary, surface: &str, pos: &str) -> Option<EntryRef<'d>> {
    let (body, sokuon) = without_sokuon(surface);
    let run = trailing_run(body)?;
    if dictionary.has_exact_pos_entry(surface, pos) {
        return None;
    }
    let longest_kept = dictionary.longest_key_chars().saturating_sub(run.stem.chars().count());
    (MIN_FOLDED_RUN..run.length.min(longest_kept + 1)).rev().find_map(|kept| {
        let folded = format!("{}{}", run.stem, run.kana.to_string().repeat(kept));
        let entry = dictionary
            .has_exact_pos_entry(&folded, pos)
            .then(|| dictionary.lookup(&folded, pos))
            .flatten()?;
        let stretched = last_syllable_repeated(entry.korean, run.length - kept)?;
        let korean = if sokuon { intern(&set_last_jong(stretched, jong::S)).ok()? } else { stretched };
        Some(entry.with_korean(korean))
    })
}
