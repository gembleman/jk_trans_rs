use std::collections::HashSet;
use std::ops::Range;

use super::error::Span;
use crate::repeated_values::repeated_message;
use jk_trans_rules_ir::value_text::{Chunk, QUOTE, chunks, outside_quotes};

const OPENERS: [char; 3] = ['(', '[', '{'];
const CLOSERS: [char; 3] = [')', ']', '}'];
pub const STRAY_CLOSER_MESSAGE: &str = "closing bracket without a matching opening bracket (to use it as a character, put it in double quotes)";
const COMMENT_MARK: char = '#';
const EMPTY_PART_MESSAGE: &str = "empty item around `,` (commas are used only between items)";

#[derive(Debug, Clone)]
pub struct SrcLine {
    pub no: usize,
    pub indent: usize,
    pub at: usize,
    pub text: String,
    pub raw: String,
}

impl SrcLine {
    pub fn span(&self) -> Span {
        self.span_of(&self.text)
    }

    pub fn span_of(&self, part: &str) -> Span {
        let at = (part.as_ptr() as usize).saturating_sub(self.text.as_ptr() as usize);
        let indent = self.raw.len() - self.raw.trim_start().len();
        Span { line: self.no, column: indent + at, len: part.len().max(1) }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LineStart {
    pub head_at: usize,
    pub file_at: usize,
}

pub(super) fn is_comment(text: &str) -> bool {
    match text.strip_prefix(COMMENT_MARK) {
        None => false,
        Some(rest) => rest.is_empty() || rest.starts_with(COMMENT_MARK) || rest.starts_with(char::is_whitespace),
    }
}

pub fn split_lines(source: &str) -> Vec<SrcLine> {
    let mut lines = Vec::new();
    let mut line_at = 0;
    for (index, segment) in source.split_inclusive('\n').enumerate() {
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        let raw = line.strip_suffix('\r').unwrap_or(line);
        let text = raw.trim();
        let at = line_at + (raw.len() - raw.trim_start().len());
        line_at += segment.len();
        if text.is_empty() || is_comment(text) {
            continue;
        }
        let indent = raw.chars().take_while(|c| *c == ' ' || *c == '\t').count();
        let raw = raw.trim_end().to_string();
        lines.push(SrcLine { no: index + 1, indent, at, text: text.to_string(), raw });
    }
    lines
}

pub fn first_word(text: &str) -> &str {
    text.split_whitespace().next().unwrap_or(&text[text.len()..])
}

#[derive(Clone, Copy)]
pub struct StrayCloser {
    pub at: usize,
}

impl StrayCloser {
    pub fn bracket<'a>(&self, text: &'a str) -> &'a str {
        &text[self.at..self.at + 1]
    }
}

pub fn top_mask(text: &str) -> Result<Vec<bool>, StrayCloser> {
    let mut mask = vec![false; text.len()];
    let mut awaited = Vec::new();
    for (index, c) in outside_quotes(text) {
        if let Some(kind) = OPENERS.iter().position(|&opener| opener == c) {
            awaited.push(CLOSERS[kind]);
        } else if CLOSERS.contains(&c) {
            if awaited.pop() != Some(c) {
                return Err(StrayCloser { at: index });
            }
        } else if awaited.is_empty() {
            mask[index..index + c.len_utf8()].fill(true);
        }
    }
    Ok(mask)
}

pub fn top_ranges(
    text: &str,
    separator_len: impl Fn(&str) -> Option<usize>,
) -> Result<Vec<Range<usize>>, StrayCloser> {
    let mask = top_mask(text)?;
    let mut parts = Vec::new();
    let mut start = 0;
    for (index, _) in text.char_indices() {
        if index < start || !mask[index] {
            continue;
        }
        if let Some(len) = separator_len(&text[index..]) {
            parts.push(start..index);
            start = index + len;
        }
    }
    parts.push(start..text.len());
    Ok(parts)
}

pub fn before_collapse(original: &str, collapsed: &str, part: Range<usize>) -> Option<Range<usize>> {
    let letters = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
    let (before, within) = (letters(&collapsed[..part.start]), letters(&collapsed[part]));
    let mut places = original.char_indices().filter(|(_, c)| !c.is_whitespace());
    let (start, first) = places.nth(before)?;
    let last = within.checked_sub(2).and_then(|skipped| places.nth(skipped));
    let (at, c) = last.unwrap_or((start, first));
    (within > 0).then(|| start..at + c.len_utf8())
}

pub fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for (index, chunk) in chunks(text) {
        let len = match chunk {
            Chunk::Bare(c) if c.is_whitespace() => {
                space = !out.is_empty();
                continue;
            }
            Chunk::Bare(c) => c.len_utf8(),
            Chunk::Quoted { len, .. } => len,
        };
        if space {
            out.push(' ');
            space = false;
        }
        out.push_str(&text[index..index + len]);
    }
    out
}

pub fn find_top_from(text: &str, mask: &[bool], needle: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while at <= text.len() {
        let found = text[at..].find(needle)?;
        let start = at + found;
        if mask[start..start + needle.len()].iter().all(|top| *top) {
            return Some(start);
        }
        at = start + needle.len();
    }
    None
}

pub fn find_top(text: &str, mask: &[bool], needle: &str) -> Option<usize> {
    find_top_from(text, mask, needle, 0)
}

pub fn find_top_word(text: &str, mask: &[bool], word: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(start) = find_top_from(text, mask, word, from) {
        let before_ok = text[..start].chars().next_back().is_none_or(char::is_whitespace);
        let after_ok = text[start + word.len()..].chars().next().is_none_or(char::is_whitespace);
        if before_ok && after_ok {
            return Some(start);
        }
        from = start + word.len();
    }
    None
}

pub fn split_top<'a>(text: &'a str, separators: &[char]) -> Result<Vec<&'a str>, StrayCloser> {
    let separator_len = |tail: &str| tail.chars().next().filter(|c| separators.contains(c)).map(char::len_utf8);
    Ok(top_ranges(text, separator_len)?.into_iter().map(|part| &text[part]).collect())
}

pub enum ListFault<'a> {
    EmptyPart(&'a str),
    Repeated(&'a str),
    Stray(&'a str),
}

impl<'a> ListFault<'a> {
    pub fn at(&self) -> &'a str {
        match *self {
            ListFault::EmptyPart(at) | ListFault::Repeated(at) | ListFault::Stray(at) => at,
        }
    }

    pub fn message(&self) -> String {
        match self {
            ListFault::EmptyPart(_) => EMPTY_PART_MESSAGE.to_owned(),
            ListFault::Repeated(part) => repeated_message(part),
            ListFault::Stray(_) => STRAY_CLOSER_MESSAGE.to_owned(),
        }
    }
}

pub fn comma_parts(text: &str) -> Result<Vec<&str>, ListFault<'_>> {
    let parts = split_top(text, &[',']).map_err(|stray| ListFault::Stray(stray.bracket(text)))?;
    let empty = parts.iter().position(|part| part.trim().is_empty()).filter(|_| parts.len() > 1);
    if let Some(empty) = empty {
        let start = parts[empty].as_ptr() as usize - text.as_ptr() as usize;
        let comma = if empty + 1 < parts.len() { start + parts[empty].len() } else { start - 1 };
        return Err(ListFault::EmptyPart(&text[comma..comma + 1]));
    }
    Ok(parts.into_iter().map(str::trim).filter(|part| !part.is_empty()).collect())
}

fn distinct_parts(parts: Vec<&str>) -> Result<Vec<&str>, ListFault<'_>> {
    let mut seen = HashSet::new();
    match parts.iter().find(|part| !seen.insert(**part)) {
        Some(part) => Err(ListFault::Repeated(part)),
        None => Ok(parts),
    }
}

pub fn name_list(text: &str) -> Result<Vec<&str>, ListFault<'_>> {
    distinct_parts(comma_parts(text)?)
}

pub fn word_list(text: &str) -> Result<Vec<&str>, ListFault<'_>> {
    distinct_parts(comma_parts(text)?.into_iter().flat_map(str::split_whitespace).collect())
}

pub fn split_top_str<'a>(text: &'a str, needle: &str) -> Result<Vec<&'a str>, StrayCloser> {
    let separator_len = |tail: &str| tail.starts_with(needle).then_some(needle.len());
    Ok(top_ranges(text, separator_len)?.into_iter().map(|part| &text[part]).collect())
}

pub fn matching_close(text: &str, open_at: usize) -> Option<usize> {
    let open = text[open_at..].chars().next()?;
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    let mut depth = 0usize;
    for (offset, c) in outside_quotes(&text[open_at..]) {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(open_at + offset);
            }
        }
    }
    None
}

pub fn delta(text: &str, opens: &[char], closes: &[char]) -> i32 {
    let mut total = 0i32;
    for (_, c) in outside_quotes(text) {
        if opens.contains(&c) {
            total += 1;
        } else if closes.contains(&c) {
            total -= 1;
        }
    }
    total
}

pub fn brace_delta(text: &str) -> i32 {
    delta(text, &['{'], &['}'])
}

#[derive(Default)]
pub struct RunningDepth {
    read: usize,
    seen: usize,
    pub paren: i32,
    pub brace: i32,
}

impl RunningDepth {
    pub fn read_on(&mut self, text: &str) {
        let inside_quote = self.read < self.seen;
        let still_inside = inside_quote && !text[self.seen..].contains(QUOTE);
        self.seen = text.len();
        if still_inside {
            return;
        }
        let from = self.read;
        self.read = text.len();
        for (at, chunk) in chunks(&text[from..]) {
            match chunk {
                Chunk::Bare('(' | '[') => self.paren += 1,
                Chunk::Bare(')' | ']') => self.paren -= 1,
                Chunk::Bare('{') => self.brace += 1,
                Chunk::Bare('}') => self.brace -= 1,
                Chunk::Quoted { closed: false, .. } => self.read = from + at,
                Chunk::Bare(_) | Chunk::Quoted { .. } => {}
            }
        }
    }
}
