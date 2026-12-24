use std::borrow::Cow;
use std::ops::Range;
use unicode_normalization::char::canonical_combining_class;
use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfkc_quick};

use crate::kana_char::{is_kana_or_long_vowel_mark, is_katakana_char};
use crate::kanji_char::is_ideograph_or_repeat_mark;
use crate::kyujitai;
use crate::rewrite::{RUBY_READING_KIND, RewriteLog};

const RUBY_OPEN: char = '《';
const RUBY_CLOSE: char = '》';
const RUBY_BASE_BAR: char = '|';
const HYPHEN: char = '-';
const DRAWN_MARK: char = 'ー';
const ARROW_HEAD: char = '>';
const NAME_DOT: char = '・';
const WORD_NEVER_STARTS_WITH: &str = "ンッァィゥェォャュョ";
const PARTICLE_AFTER_NOUN: &str = "をにはがのでともやへ";
const SMALL_HIRAGANA: &str = "ぁぃぅぇぉゃゅょ";
const TITLE_AFTER_NAME: &str = "君様氏";
const LONGEST_SENTENCE_TAIL: usize = 2;

fn is_protected(character: char) -> bool {
    matches!(
        character,
        '\u{2025}' | '\u{2026}'
        | '\u{00B2}' | '\u{00B3}' | '\u{00B9}'
        | '\u{2070}'
            ..='\u{209F}'
        | '①'..='⑳'
        | '℃' | '℉'
        | '㎟' | '㎠' | '㎡' | '㎢' | '㎣' | '㎤' | '㎥' | '㎦'
    )
}

pub fn normalize_input<'a>(line: &'a str, log: &mut RewriteLog) -> Cow<'a, str> {
    let compatible = normalize_nfkc(line, Some(&mut *log));
    let unvaried = drop_ideograph_selectors(compatible, log);
    let unread = drop_ruby_readings(unvaried, log);
    let quoted = corner_quotes(unread, log);
    let drawn = hyphen_long_marks(quoted, log);
    let base = kyujitai::modernize(drawn, Some(&mut *log));
    if base.contains("な~い") || base.contains("な〜い") {
        return Cow::Owned(move_tilde_after_nai(&base, log));
    }
    base
}

fn is_variation_selector(character: char) -> bool {
    matches!(character, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

fn drop_ideograph_selectors<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains(is_variation_selector) {
        return text;
    }
    let mut after_ideograph = false;
    let mut selectors = Vec::new();
    for (at, character) in text.char_indices() {
        if after_ideograph && is_variation_selector(character) {
            selectors.push(at..at + character.len_utf8());
        } else {
            after_ideograph = is_ideograph_or_repeat_mark(character);
        }
    }
    delete_spans(text, &selectors, "variation-selector", log)
}

fn ruby_reading_spans(text: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    for (open, _) in text.match_indices(RUBY_OPEN) {
        let Some(body) = text[open..].strip_prefix(RUBY_OPEN) else { continue };
        let Some(length) = body.find(RUBY_CLOSE) else { break };
        let reading = &body[..length];
        let is_reading_letter = |c: char| matches!(c, 'ぁ'..='ゖ' | 'ー');
        let head = &text[..open];
        if reading.is_empty()
            || !reading.chars().all(is_reading_letter)
            || !head.ends_with(is_ideograph_or_repeat_mark)
        {
            continue;
        }
        let before_base = head.trim_end_matches(|c| {
            is_ideograph_or_repeat_mark(c) || is_kana_or_long_vowel_mark(c)
        });
        if let Some(unbarred) = before_base.strip_suffix(RUBY_BASE_BAR) {
            spans.push(unbarred.len()..before_base.len());
        }
        spans.push(open..open + RUBY_OPEN.len_utf8() + length + RUBY_CLOSE.len_utf8());
    }
    spans
}

fn drop_ruby_readings<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains(RUBY_OPEN) {
        return text;
    }
    let spans = ruby_reading_spans(&text);
    delete_spans(text, &spans, RUBY_READING_KIND, log)
}

fn delete_spans<'a>(
    text: Cow<'a, str>,
    spans: &[Range<usize>],
    kind: &'static str,
    log: &mut RewriteLog,
) -> Cow<'a, str> {
    if spans.is_empty() {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    let mut copied = 0;
    for span in spans {
        result.push_str(&text[copied..span.start]);
        log.record(kind, result.len(), result.len() + span.len(), 0);
        copied = span.end;
    }
    result.push_str(&text[copied..]);
    Cow::Owned(result)
}

fn corner_quote(character: char) -> Option<char> {
    match character {
        '“' | '〝' => Some('「'),
        '”' | '〟' => Some('」'),
        _ => None,
    }
}

fn corner_quotes<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains(|character| corner_quote(character).is_some()) {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    for character in text.chars() {
        let corner = corner_quote(character);
        if let Some(corner) = corner {
            log.record("corner-quote", result.len(), result.len() + character.len_utf8(), corner.len_utf8());
        }
        result.push(corner.unwrap_or(character));
    }
    Cow::Owned(result)
}

fn joins_katakana_words(before: &str, after: &str) -> bool {
    let left = before.trim_end_matches(is_katakana_char);
    let right = after.trim_start_matches(is_katakana_char);
    let is_letter = before[left.len()..].chars().count() == 1
        || after[..after.len() - right.len()].chars().count() == 1;
    let is_name = left.ends_with(NAME_DOT) || right.starts_with(NAME_DOT);
    is_name || !(is_letter || after.starts_with(|c| WORD_NEVER_STARTS_WITH.contains(c)))
}

fn ends_with_sentence_tail(after: &str) -> bool {
    let rest = after.trim_start_matches(is_kana_or_long_vowel_mark);
    after[..after.len() - rest.len()].chars().count() <= LONGEST_SENTENCE_TAIL
        && !rest.starts_with(char::is_alphanumeric)
}

fn holds_opening_hyphen(before: &str) -> bool {
    before.match_indices(HYPHEN).any(|(at, _)| {
        !before[..at].ends_with(|c: char| c.is_alphanumeric() || c == DRAWN_MARK || c == HYPHEN)
    })
}

fn is_open_syllable(before: &str) -> bool {
    let mut letters = before.chars().rev();
    letters.next().is_some_and(|last| {
        SMALL_HIRAGANA.contains(last)
            || !is_katakana_char(last)
                && !PARTICLE_AFTER_NOUN.contains(last)
                && !letters.next().is_some_and(char::is_alphanumeric)
    })
}

fn draws_after_kana(before: &str, after: &str) -> bool {
    let Some(last) = before.chars().next_back().filter(|&c| is_kana_or_long_vowel_mark(c)) else {
        return false;
    };
    if last == DRAWN_MARK || holds_opening_hyphen(before) {
        return false;
    }
    let Some(next) = after.trim_start().chars().next() else {
        return true;
    };
    if after.starts_with(char::is_whitespace) && next.is_alphanumeric() {
        return false;
    }
    if next.is_alphabetic() && !next.is_ascii() && is_open_syllable(before) {
        return true;
    }
    if is_katakana_char(last) && TITLE_AFTER_NAME.contains(next) {
        return true;
    }
    if !is_kana_or_long_vowel_mark(next) {
        return !next.is_alphanumeric() && next != ARROW_HEAD;
    }
    match (is_katakana_char(last), is_katakana_char(next)) {
        (true, true) => !joins_katakana_words(before, after),
        (true, false) => PARTICLE_AFTER_NOUN.contains(next),
        (false, true) => false,
        (false, false) => ends_with_sentence_tail(after),
    }
}

fn hyphen_long_marks<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains(HYPHEN) {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    let mut rest = text.as_ref();
    while let Some(at) = rest.find(HYPHEN) {
        result.push_str(&rest[..at]);
        let after = rest[at..].trim_start_matches(HYPHEN);
        let count = rest.len() - at - after.len();
        if count == 1 && draws_after_kana(&result, after) {
            let start = result.len();
            log.record("hyphen-long", start, start + HYPHEN.len_utf8(), DRAWN_MARK.len_utf8());
            result.push(DRAWN_MARK);
        } else {
            result.push_str(&rest[at..at + count]);
        }
        rest = after;
    }
    result.push_str(rest);
    Cow::Owned(result)
}

pub fn normalize_key(text: &str) -> Cow<'_, str> {
    kyujitai::fold_key(normalize_nfkc(text, None))
}

pub fn normalize_input_key(text: &str) -> Cow<'_, str> {
    kyujitai::modernize(normalize_nfkc(text, None), None)
}

pub fn analysis_key_view(text: &str) -> Cow<'_, str> {
    kyujitai::fold_key(Cow::Borrowed(text))
}

pub fn is_kyujitai_folded(text: &str) -> bool {
    let compatible = normalize_nfkc(text, None);
    matches!(kyujitai::fold_key(Cow::Borrowed(&*compatible)), Cow::Owned(_))
}

fn move_tilde_after_nai(text: &str, log: &mut RewriteLog) -> String {
    let mut result = String::with_capacity(text.len());
    let mut previous: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        result.push(character);
        let before = previous.replace(character);
        if character != 'な' || !before.is_some_and(|p| matches!(p, 'ぁ'..='ゖ')) {
            continue;
        }
        let Some(&tilde) = chars.peek() else { continue };
        if !matches!(tilde, '~' | '〜') {
            continue;
        }
        let mut lookahead = chars.clone();
        lookahead.next();
        if lookahead.peek() == Some(&'い') {
            let width = tilde.len_utf8() + 'い'.len_utf8();
            let start = result.len();
            log.record("tilde", start, start + width, width);
            chars.next();
            chars.next();
            result.push('い');
            result.push(tilde);
            previous = Some(tilde);
        }
    }
    result
}

fn is_surely_nfkc(character: char) -> bool {
    matches!(
        character,
        '\0'..='\u{7f}'
        | '\u{3001}'..='\u{3002}'
        | '\u{300c}'..='\u{300f}'
        | '\u{3041}'..='\u{3096}'
        | '\u{30a1}'..='\u{30fa}'
        | '\u{30fc}'..='\u{30fe}'
        | '\u{4e00}'..='\u{9fff}'
    )
}

fn is_stable_starter(character: char) -> bool {
    is_surely_nfkc(character)
        || (canonical_combining_class(character) == 0
            && is_nfkc_quick(std::iter::once(character)) == IsNormalized::Yes)
}

fn plain_prefix_len(rest: &str) -> usize {
    let Some(at) = rest.find(|character| !is_surely_nfkc(character)) else { return rest.len() };
    if at == 0 || rest[at..].chars().next().is_some_and(is_stable_starter) {
        return at;
    }
    rest[..at].char_indices().next_back().map_or(0, |(index, _)| index)
}

fn cluster_len(rest: &str) -> usize {
    rest.char_indices()
        .skip(1)
        .find(|&(_, character)| is_stable_starter(character))
        .map_or(rest.len(), |(index, _)| index)
}

type ChangedRun = Option<ChangedSpan>;

struct ChangedSpan {
    input: Range<usize>,
    output_start: usize,
}

fn flush_run(
    run: &mut ChangedRun,
    segment: &str,
    result: &str,
    log: &mut Option<&mut RewriteLog>,
) {
    let (Some(ChangedSpan { input, output_start: start }), Some(log)) = (run.take(), log.as_deref_mut()) else {
        return;
    };
    let (input, output) = (&segment[input], &result[start..]);
    let prefix: usize = input
        .chars()
        .zip(output.chars())
        .take_while(|(before, after)| before == after)
        .map(|(character, _)| character.len_utf8())
        .sum();
    let suffix: usize = input[prefix..]
        .chars()
        .rev()
        .zip(output[prefix..].chars().rev())
        .take_while(|(before, after)| before == after)
        .map(|(character, _)| character.len_utf8())
        .sum();
    let start = start + prefix;
    log.record(
        "nfkc",
        start,
        start + input.len() - prefix - suffix,
        output.len() - prefix - suffix,
    );
}

fn push_nfkc_segment(result: &mut String, segment: &str, log: &mut Option<&mut RewriteLog>) {
    let mut run: ChangedRun = None;
    let mut start = 0usize;
    while start < segment.len() {
        let rest = &segment[start..];
        let plain = plain_prefix_len(rest);
        if plain > 0 {
            flush_run(&mut run, segment, result, log);
            result.push_str(&rest[..plain]);
            start += plain;
            continue;
        }
        let cluster = &rest[..cluster_len(rest)];
        start += cluster.len();
        let end = start;
        let before = result.len();
        if is_nfkc_quick(cluster.chars()) != IsNormalized::Yes {
            result.extend(cluster.nfkc());
            if &result[before..] != cluster {
                let (input_start, output_start) = match &run {
                    Some(span) => (span.input.start, span.output_start),
                    None => (end - cluster.len(), before),
                };
                run = Some(ChangedSpan { input: input_start..end, output_start });
                continue;
            }
            result.truncate(before);
        }
        flush_run(&mut run, segment, result, log);
        result.push_str(cluster);
    }
    flush_run(&mut run, segment, result, log);
}

fn normalize_nfkc<'a>(line: &'a str, mut log: Option<&mut RewriteLog>) -> Cow<'a, str> {
    let is_quick_from = |at: usize| is_nfkc_quick(line[at..].chars()) == IsNormalized::Yes;
    if line.find(|character| !is_surely_nfkc(character)).is_none_or(is_quick_from) {
        return Cow::Borrowed(line);
    }
    let mut result = String::with_capacity(line.len());
    let mut segment_start = 0usize;
    let mut in_protected = false;
    for (index, character) in line.char_indices() {
        let protected = is_protected(character);
        if index == 0 {
            in_protected = protected;
            continue;
        }
        if protected != in_protected {
            let segment = &line[segment_start..index];
            if in_protected {
                result.push_str(segment);
            } else {
                push_nfkc_segment(&mut result, segment, &mut log);
            }
            segment_start = index;
            in_protected = protected;
        }
    }
    let tail = &line[segment_start..];
    if in_protected {
        result.push_str(tail);
    } else {
        push_nfkc_segment(&mut result, tail, &mut log);
    }
    Cow::Owned(result)
}
