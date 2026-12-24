use crate::kana::is_small_kana_char;
use std::borrow::Cow;

use super::{is_hiragana, is_kana};
use jk_trans_text::kana_char::{KanaScript, katakana_to_hiragana};
use crate::rewrite::{RewriteLog, SPELLED_KIND};

const MIDDLE_DOT: char = '・';
const MAX_UNIT_MODIFIERS: usize = 2;
const MAX_FINAL_CHARS: usize = 4;
const MIN_DOTS: usize = 2;
const MIN_ROW_LISTING_UNITS: usize = 4;
const KANA_ROWS: [&str; 10] = [
    "あいうえお",
    "かきくけこ",
    "さしすせそ",
    "たちつてと",
    "なにぬねの",
    "はひふへほ",
    "まみむめも",
    "やゆよ",
    "らりるれろ",
    "わをん",
];

fn is_spelling_kana(character: char) -> bool {
    is_kana(character) || character == 'ー'
}

fn continues_word(before: char, character: char) -> bool {
    let katakana = matches!(KanaScript::of(character), Some(KanaScript::Katakana));
    is_spelling_kana(before) && !(is_hiragana(before) && katakana)
}

struct KanaRun<'a> {
    text: &'a str,
    end: usize,
}

impl KanaRun<'_> {
    fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    fn is_syllable_unit(&self) -> bool {
        let mut chars = self.text.chars();
        let base_ok = chars.next().is_some_and(|base| is_kana(base) && !is_small_kana_char(base));
        base_ok && chars.clone().count() <= MAX_UNIT_MODIFIERS && chars.all(is_small_kana_char)
    }

    fn row_of_base(&self) -> Option<usize> {
        let base = self.text.chars().next()?;
        KANA_ROWS.iter().position(|row| row.contains(katakana_to_hiragana(base)))
    }
}

fn kana_run_at(text: &str, start: usize) -> Option<KanaRun<'_>> {
    let mut previous: Option<char> = None;
    let length: usize = text[start..]
        .chars()
        .take_while(|&character| {
            let continues = is_spelling_kana(character)
                && !previous.is_some_and(|before| !continues_word(before, character));
            previous = Some(character);
            continues
        })
        .map(char::len_utf8)
        .sum();
    (length > 0).then(|| KanaRun { text: &text[start..start + length], end: start + length })
}

fn chain_from<'a>(text: &'a str, start: usize, runs: &mut Vec<KanaRun<'a>>) {
    runs.clear();
    let mut at = start;
    while let Some(run) = kana_run_at(text, at) {
        at = run.end;
        runs.push(run);
        if !text[at..].starts_with(MIDDLE_DOT) {
            break;
        }
        at += MIDDLE_DOT.len_utf8();
    }
}

fn spelled_end(runs: &[KanaRun]) -> Option<usize> {
    let units = runs.iter().take_while(|run| run.is_syllable_unit()).count();
    let included = match runs.get(units) {
        Some(last) if units + 1 == runs.len() && last.char_count() <= MAX_FINAL_CHARS => units + 1,
        _ => units,
    };
    let first_row = runs.first().and_then(KanaRun::row_of_base);
    let single_row_listing = included >= MIN_ROW_LISTING_UNITS
        && first_row.is_some()
        && runs[..included].iter().all(|run| run.row_of_base() == first_row);
    if single_row_listing {
        return None;
    }
    (included > MIN_DOTS).then(|| runs[included - 1].end)
}

pub fn spelled_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    if !text.contains(MIDDLE_DOT) {
        return spans;
    }
    let mut runs = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let Some(character) = text[at..].chars().next() else { break };
        let starts_chain = is_spelling_kana(character)
            && !text[..at]
                .chars()
                .next_back()
                .is_some_and(|before| continues_word(before, character) || before == MIDDLE_DOT);
        if !starts_chain {
            at += character.len_utf8();
            continue;
        }
        chain_from(text, at, &mut runs);
        let chain_end = runs.last().map_or(at + character.len_utf8(), |run| run.end);
        if let Some(end) = spelled_end(&runs) {
            spans.push((at, end));
        }
        at = chain_end;
    }
    spans
}

pub fn join_spelled<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    let spans = spelled_spans(&text);
    if spans.is_empty() {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for (start, end) in spans {
        result.push_str(&text[last..start]);
        let from = result.len();
        result.extend(text[start..end].chars().filter(|&character| character != MIDDLE_DOT));
        log.record(SPELLED_KIND, from, from + (end - start), result.len() - from);
        last = end;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}
