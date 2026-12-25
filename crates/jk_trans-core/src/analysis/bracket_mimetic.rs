use jk_trans_text::letters;
use std::borrow::Cow;
use std::ops::Range;

use jk_trans_text::kana_char::{hiragana_vowel, katakana_to_hiragana};

use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::rewrite::{BRACKET_GLOSS_KIND, RewriteLog};
use crate::table_schema::BRACKET_MIMETIC;

const MIN_WORD_CHARS: usize = 2;
const SOKUON: char = 'っ';
const LONG_MARK: char = 'ー';
const O_VOWEL: char = 'お';
const U_LETTER: char = 'う';
const CELL_SEPARATORS: [char; 6] = ['/', '／', '、', ',', '，', '。'];
const SOKUON_QUOTATIVE_ENDINGS: [&str; 2] = ["っと", "ッと"];
const SOUND_QUOTATIVES: [&str; 2] = ["と", "って"];

type Edit = (Range<usize>, &'static str);

pub static BRACKET_MIMETICS: DataTable<HashMap<&'static str, &'static str>> =
    DataTable::new(load_bracket_mimetics);

fn load_bracket_mimetics() -> Result<HashMap<&'static str, &'static str>, String> {
    let mut words = HashMap::default();
    for row in data_table::load_rows(&BRACKET_MIMETIC)? {
        if words.insert(row.cell(0), row.cell(1)).is_some() {
            return Err(row.cell_error(0, "an earlier row has the same mimetic key"));
        }
    }
    Ok(words)
}

pub fn gloss_mimetic_brackets<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains('(') {
        return text;
    }
    let edits = mimetic_edits(&text);
    if edits.is_empty() {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    let mut copied = 0;
    for (range, korean) in edits {
        result.push_str(&text[copied..range.start]);
        let start = result.len();
        log.record(BRACKET_GLOSS_KIND, start, start + range.len(), korean.len());
        result.push_str(korean);
        copied = range.end;
    }
    result.push_str(&text[copied..]);
    Cow::Owned(result)
}

fn mimetic_edits(text: &str) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut content_start = None;
    for (at, character) in text.char_indices().chain([(text.len(), ')')]) {
        match character {
            '(' => content_start = Some(at + character.len_utf8()),
            ')' => {
                if let Some(start) = content_start.take() {
                    edits.extend(content_edits(text, start..at));
                }
            }
            _ => {}
        }
    }
    edits
}

fn content_edits(text: &str, content: Range<usize>) -> Vec<Edit> {
    if let Some(edits) = cell_edits(text, content.clone()) {
        return edits;
    }
    let mut edits = Vec::new();
    let mut start = content.start;
    for (at, separator) in text[content.clone()].match_indices(CELL_SEPARATORS) {
        let end = content.start + at;
        let next = end + separator.len();
        if !continues_quoted_sound(&text[next..content.end]) {
            edits.extend(cell_edits(text, start..end).unwrap_or_default());
        }
        start = next;
    }
    edits.extend(cell_edits(text, start..content.end).unwrap_or_default());
    edits
}

fn continues_quoted_sound(rest: &str) -> bool {
    let rest = rest.trim_start();
    SOUND_QUOTATIVES.iter().any(|quotative| rest.starts_with(quotative))
}

fn cell_edits(text: &str, content: Range<usize>) -> Option<Vec<Edit>> {
    let mut edits = Vec::new();
    let mut word_start = None;
    let inner = text[content.clone()].char_indices().map(|(at, c)| (content.start + at, Some(c)));
    for (at, character) in inner.chain([(content.end, None)]) {
        if character.is_some_and(is_word_char) {
            word_start.get_or_insert(at);
            continue;
        }
        if character.is_some_and(letters::is_alphanumeric) {
            return None;
        }
        if let Some(start) = word_start.take() {
            edits.push((start..at, mimetic_korean(&text[start..at])?));
        }
    }
    Some(edits)
}

fn is_word_char(character: char) -> bool {
    matches!(character, 'ぁ'..='ゖ' | 'ァ'..='ヶ' | LONG_MARK)
}

pub fn is_sokuon_mimetic_adverb(word: &str) -> bool {
    if !SOKUON_QUOTATIVE_ENDINGS.iter().any(|ending| word.ends_with(ending)) {
        return false;
    }
    if word.chars().any(|character| ('ァ'..='ヺ').contains(&character)) {
        return true;
    }
    let long_stem = word
        .strip_suffix('と')
        .filter(|stem| stem.trim_end_matches(SOKUON).chars().count() >= MIN_WORD_CHARS);
    mimetic_korean(word).or_else(|| long_stem.and_then(mimetic_korean)).is_some()
}

fn mimetic_korean(word: &str) -> Option<&'static str> {
    let hiragana: String = word.chars().map(katakana_to_hiragana).collect();
    let spelling = spelling_key(&hiragana);
    if spelling.chars().count() < MIN_WORD_CHARS {
        return None;
    }
    let words = BRACKET_MIMETICS.get();
    let lengthened = length_key(spelling);
    let unlengthened = lengthened.trim_end_matches(LONG_MARK);
    [spelling, lengthened.as_str(), unlengthened]
        .into_iter()
        .filter(|key| key.chars().count() >= MIN_WORD_CHARS)
        .find_map(|key| words.get(key).copied())
}

fn spelling_key(hiragana: &str) -> &str {
    let stem = hiragana.trim_end_matches(SOKUON);
    if stem.chars().count() >= MIN_WORD_CHARS || stem.len() == hiragana.len() {
        return stem;
    }
    &hiragana[..stem.len() + SOKUON.len_utf8()]
}

fn length_key(spelling: &str) -> String {
    let mut key = String::with_capacity(spelling.len());
    let mut vowel = None;
    for character in spelling.chars() {
        if vowel.is_some_and(|vowel| lengthens(vowel, character)) {
            if !key.ends_with(LONG_MARK) {
                key.push(LONG_MARK);
            }
            continue;
        }
        key.push(character);
        vowel = hiragana_vowel(character);
    }
    key
}

fn lengthens(vowel: char, character: char) -> bool {
    let vowel_letter = matches!(character, 'ぁ'..='お') && hiragana_vowel(character) == Some(vowel);
    character == LONG_MARK || vowel_letter || (vowel == O_VOWEL && character == U_LETTER)
}
