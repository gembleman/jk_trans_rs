use std::borrow::Cow;

use super::char_view::CharView;
use crate::data_table::{self, DataTable, Row};
use crate::rewrite::{RewriteLog, CENSOR_KIND, CENSOR_PREFIX_KIND};
use crate::table_schema::CENSOR_WORD;

pub fn is_censor_mark(character: char) -> bool {
    matches!(character, '○' | '●' | '〇' | '◯')
}

pub struct CensorPattern {
    slots: Vec<Option<char>>,
    prefix: &'static str,
    noun: &'static str,
}

pub static CENSOR_PATTERNS: DataTable<Vec<CensorPattern>> =
    DataTable::new(load_censor_patterns);

fn load_censor_patterns() -> Result<Vec<CensorPattern>, String> {
    let mut patterns: Vec<CensorPattern> = Vec::new();
    for row in data_table::load_rows(&CENSOR_WORD)? {
        patterns.extend(censor_patterns(&row)?);
    }
    patterns.sort_by_key(|pattern| std::cmp::Reverse(pattern.slots.len()));
    Ok(patterns)
}

fn censor_patterns(row: &Row<'static>) -> Result<Vec<CensorPattern>, String> {
    let word = row.cell(0);
    let noun = row.cell(1);
    let prefix = row.cell(2);
    if prefix.chars().count() >= word.chars().count() {
        return Err(row.cell_error(2, "the prefix is the whole word, so no noun is left"));
    }
    if data_table::flag_cell(row, 3)? {
        let slots = word.chars().map(|c| (c != '?').then_some(c)).collect();
        return Ok(vec![CensorPattern { slots, prefix, noun }]);
    }
    let chars: Vec<char> = word.chars().collect();
    let masked = |positions: &[usize]| {
        let slots = chars.iter().enumerate().map(|(i, &c)| (!positions.contains(&i)).then_some(c));
        CensorPattern { slots: slots.collect(), prefix, noun }
    };
    let mut patterns = Vec::new();
    let last = if chars.len() == 3 { 1 } else { chars.len() - 1 };
    for position in 1..=last {
        patterns.push(masked(&[position]));
    }
    if chars.len() >= 5 {
        for first in 1..chars.len() {
            for second in first + 2..chars.len() {
                patterns.push(masked(&[first, second]));
            }
        }
    }
    Ok(patterns)
}

pub fn restore_censored_words<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains(is_censor_mark) {
        return text;
    }
    let patterns = CENSOR_PATTERNS.get();
    let view = CharView::new(&text);
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut index = 0usize;
    while index < view.len() {
        let remaining = view.len() - index;
        let after_boku = index > 0 && view.expect_char_at(index - 1) == '勃';
        let found = patterns.iter().find(|pattern| {
            pattern.slots.len() <= remaining
                && !(after_boku && pattern.slots.len() <= 3)
                && pattern.slots.iter().zip(view.chars_from(index)).all(|(slot, c)| match slot {
                    Some(expected) => *expected == c,
                    None => is_censor_mark(c),
                })
        });
        let Some(pattern) = found else {
            index += 1;
            continue;
        };
        let prefix_chars = pattern.prefix.chars().count();
        let start_byte = view.byte_at(index);
        let noun_byte = view.byte_at(index + prefix_chars);
        let end_byte = view.byte_at(index + pattern.slots.len());
        result.push_str(&text[last..start_byte]);
        let prefix_start = result.len();
        result.push_str(pattern.prefix);
        if prefix_chars > 0 {
            log.record(
                CENSOR_PREFIX_KIND,
                prefix_start,
                prefix_start + (noun_byte - start_byte),
                pattern.prefix.len(),
            );
        }
        let noun_start = result.len();
        result.push_str(pattern.noun);
        log.record(
            CENSOR_KIND,
            noun_start,
            noun_start + (end_byte - noun_byte),
            pattern.noun.len(),
        );
        last = end_byte;
        index += pattern.slots.len();
    }
    if last == 0 && result.is_empty() {
        return text;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}
