use jk_trans_text::kana_char::is_kana_or_long_vowel_mark;
use std::borrow::Cow;
use std::ops::Range;

use crate::kana::{kana_to_hiragana, transliterate_name};
use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::rewrite::{RewriteLog, Splice};
use crate::token::pos;
use crate::transfer::normalize::NormalizedToken;

use super::line_analyzer::{LineAnalyzer, Trial};
use super::is_kanji;

const READING_PAREN_KIND: &str = "reading-paren";
const READING_SEPARATORS: [char; 2] = [' ', '・'];
const SHARED_READING_CHARS: usize = 2;
const NATIVE_GOSHU: &str = "和";

struct ReadingParen {
    span: Range<usize>,
    inner: Range<usize>,
    reading: String,
    brackets: Option<[Range<usize>; 2]>,
}

fn ruby_brackets(text: &str, paren: &Range<usize>) -> Option<[Range<usize>; 2]> {
    let before = text[..paren.start].trim_end_matches(is_kanji);
    let open = before.chars().next_back().filter(|&c| c == '[')?;
    let close = text[paren.end..].chars().next().filter(|&c| c == ']')?;
    Some([before.len() - open.len_utf8()..before.len(), paren.end..paren.end + close.len_utf8()])
}

fn is_reading_char(character: char) -> bool {
    is_kana_or_long_vowel_mark(character) || READING_SEPARATORS.contains(&character)
}

fn reading_parens(text: &str) -> Vec<ReadingParen> {
    let mut found: Vec<ReadingParen> = Vec::new();
    for (start, character) in text.char_indices() {
        let inside_found = found.last().is_some_and(|paren| start < paren.span.end);
        let host = text[..start].strip_suffix(' ').unwrap_or(&text[..start]);
        if !inside_found && character == '(' && host.ends_with(is_kanji) {
            let inner_start = start + character.len_utf8();
            let inner = &text[inner_start..];
            let inner_len = inner.find(|c: char| !is_reading_char(c)).unwrap_or(inner.len());
            let closed = text[inner_start + inner_len..].chars().next().filter(|&c| c == ')');
            let written = inner[..inner_len].trim_matches(READING_SEPARATORS);
            if let Some(close) = closed.filter(|_| !written.is_empty()) {
                let span = host.len()..inner_start + inner_len + close.len_utf8();
                found.push(ReadingParen {
                    brackets: ruby_brackets(text, &span),
                    span,
                    inner: inner_start..inner_start + inner_len,
                    reading: kana_to_hiragana(&written.replace(READING_SEPARATORS, "")),
                });
            }
        }
    }
    found
}

fn straddling_head_reading(token: &NormalizedToken, text: &str, at: usize) -> Option<String> {
    let tail = kana_to_hiragana(&text[at..token.source_range.end]);
    let reading = kana_to_hiragana(&token.token.kana);
    let tail_is_kana = tail.chars().all(|c| matches!(c, 'ぁ'..='ゖ'));
    let head = reading.strip_suffix(tail.as_str())?;
    (tail_is_kana && !head.is_empty()).then(|| head.to_string())
}

fn reading_before(tokens: &[NormalizedToken], text: &str, at: usize, reading: &str) -> bool {
    let mut collected = String::new();
    for token in tokens.iter().rev().filter(|token| token.source_range.start < at) {
        let piece = if token.source_range.end > at {
            straddling_head_reading(token, text, at)
        } else {
            Some(kana_to_hiragana(&token.token.kana)).filter(|piece| !piece.is_empty())
        };
        let Some(piece) = piece else { return false };
        collected.insert_str(0, &piece);
        if collected == reading {
            return true;
        }
        if collected.len() > reading.len() {
            return false;
        }
    }
    false
}

fn shared_chars(left: impl Iterator<Item = char>, right: impl Iterator<Item = char>) -> usize {
    left.zip(right).take_while(|(a, b)| a == b).count()
}

fn kanji_run_readings(tokens: &[NormalizedToken], text: &str, at: usize) -> Vec<String> {
    let run_start = text[..at]
        .trim_end_matches(|c: char| is_kanji(c) || READING_SEPARATORS.contains(&c))
        .len();
    tokens
        .iter()
        .filter(|token| token.source_range.start >= run_start && token.source_range.start < at)
        .filter_map(|token| {
            if token.source_range.end > at {
                straddling_head_reading(token, text, at)
            } else {
                Some(kana_to_hiragana(&token.token.kana))
            }
        })
        .collect()
}

fn says_more_than_host(run_readings: &[String], reading: &str) -> bool {
    (0..run_readings.len()).any(|from| {
        let host = run_readings[from..].concat();
        host.chars().count() >= SHARED_READING_CHARS
            && reading.strip_prefix(host.as_str()).is_some_and(|rest| !rest.is_empty())
    })
}

fn sounds_like_run(run_readings: &[String], reading: &str) -> bool {
    if says_more_than_host(run_readings, reading) {
        return false;
    }
    let run_reading = run_readings.concat();
    let ahead = shared_chars(run_reading.chars(), reading.chars());
    let behind = shared_chars(run_reading.chars().rev(), reading.chars().rev());
    ahead.max(behind) >= SHARED_READING_CHARS
}

fn cut_spans(parens: &[ReadingParen], unwrapped: &[bool]) -> Vec<Range<usize>> {
    let mut cuts = Vec::with_capacity(parens.len());
    for (paren, unwrap) in parens.iter().zip(unwrapped) {
        match &paren.brackets {
            Some([open, close]) if *unwrap => {
                cuts.extend([open.clone(), paren.span.clone(), close.clone()]);
            }
            _ => cuts.push(paren.span.clone()),
        }
    }
    cuts
}

struct StrippedAnalysis {
    stripped: String,
    costed: CostedDocument,
}

#[derive(Clone, Copy, PartialEq)]
enum ReadingMatch {
    Same,
    Alike,
    Other,
}

fn reading_matches(
    analyzer: &MecabAnalyzer,
    text: &str,
    parens: &[ReadingParen],
    unwrapped: &[bool],
) -> Result<(Vec<ReadingMatch>, StrippedAnalysis), MecabError> {
    let cuts = cut_spans(parens, unwrapped);
    let splices: Vec<Splice<'_>> =
        cuts.iter().map(|cut| Splice { start: cut.start, end: cut.end, with: "" }).collect();
    let Trial { text: stripped, costed } = LineAnalyzer::new(analyzer).candidate(text, &splices)?;
    let matched = parens
        .iter()
        .map(|paren| {
            let removed: usize = cuts.iter().filter(|cut| cut.end <= paren.span.start).map(|cut| cut.len()).sum();
            let at = paren.span.start - removed;
            let tokens = &costed.document.tokens;
            if reading_before(tokens, &stripped, at, &paren.reading) {
                ReadingMatch::Same
            } else if sounds_like_run(&kanji_run_readings(tokens, &stripped, at), &paren.reading) {
                ReadingMatch::Alike
            } else {
                ReadingMatch::Other
            }
        })
        .collect();
    Ok((matched, StrippedAnalysis { stripped, costed }))
}

#[derive(Clone, Copy, PartialEq)]
enum ParenFate {
    Keep,
    SpellReading,
    DropParen,
    DropWithBrackets,
}

fn paren_fates(
    analyzer: &MecabAnalyzer,
    text: &str,
    parens: &[ReadingParen],
) -> Result<(Vec<ParenFate>, Vec<StrippedAnalysis>), MecabError> {
    let kept = vec![false; parens.len()];
    let (matched, first) = reading_matches(analyzer, text, parens, &kept)?;
    let candidates: Vec<bool> =
        parens.iter().zip(&matched).map(|(paren, matched)| paren.brackets.is_some() && *matched != ReadingMatch::Same).collect();
    let (rematched, analyses) = if candidates.contains(&true) {
        let (rematched, second) = reading_matches(analyzer, text, parens, &candidates)?;
        (rematched, vec![first, second])
    } else {
        (vec![ReadingMatch::Other; parens.len()], vec![first])
    };
    let fates = (0..parens.len())
        .map(|index| match (matched[index], candidates[index], rematched[index]) {
            (ReadingMatch::Same, _, _) => ParenFate::DropParen,
            (_, true, ReadingMatch::Same) => ParenFate::DropWithBrackets,
            (ReadingMatch::Alike, _, _) => ParenFate::SpellReading,
            _ => ParenFate::Keep,
        })
        .collect();
    Ok((fates, analyses))
}

fn is_native_word(analyzer: &MecabAnalyzer, inner: &str) -> Result<bool, MecabError> {
    let document = analyzer.analyze_document_with_constraints(inner, &[])?;
    let [prefixes @ .., word] = document.tokens.as_slice() else { return Ok(false) };
    let word = &word.token;
    Ok(prefixes.iter().all(|prefix| prefix.token.is(pos::PREFIX))
        && (word.is(pos::NOUN_COMMON) || word.is(pos::PRONOUN))
        && word.goshu == NATIVE_GOSHU)
}

fn spelled_reading(inner: &str) -> Option<String> {
    if kana_to_hiragana(inner) != inner {
        return None;
    }
    let mut spelled = String::new();
    for part in inner.split_inclusive(READING_SEPARATORS) {
        let kana = part.trim_end_matches(READING_SEPARATORS);
        if !kana.is_empty() {
            spelled.push_str(&transliterate_name(kana, "")?);
        }
        spelled.push_str(&part[kana.len()..]);
    }
    Some(spelled)
}

pub fn drop_reading_parens<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    if !text.contains('(') {
        return Ok((text, None));
    }
    let parens = reading_parens(&text);
    if parens.is_empty() {
        return Ok((text, None));
    }
    let (fates, analyses) = paren_fates(analyzer, &text, &parens)?;
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (paren, _) in parens.iter().zip(&fates).filter(|(_, fate)| **fate == ParenFate::SpellReading) {
        let inner = &text[paren.inner.clone()];
        let Some(spelled) = spelled_reading(inner) else { continue };
        if !is_native_word(analyzer, inner)? {
            edits.push((paren.inner.clone(), spelled));
        }
    }
    let (dropped, unwrapped): (Vec<ReadingParen>, Vec<bool>) = parens
        .into_iter()
        .zip(fates)
        .filter(|(_, fate)| matches!(fate, ParenFate::DropParen | ParenFate::DropWithBrackets))
        .map(|(paren, fate)| (paren, fate == ParenFate::DropWithBrackets))
        .unzip();
    edits.extend(cut_spans(&dropped, &unwrapped).into_iter().map(|cut| (cut, String::new())));
    if edits.is_empty() {
        return Ok((text, None));
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for (range, spelled) in edits {
        result.push_str(&text[last..range.start]);
        log.record(READING_PAREN_KIND, result.len(), result.len() + range.len(), spelled.len());
        result.push_str(&spelled);
        last = range.end;
    }
    result.push_str(&text[last..]);
    let analysis_of_result =
        analyses.into_iter().find(|analysis| analysis.stripped == result).map(|analysis| analysis.costed);
    Ok((Cow::Owned(result), analysis_of_result))
}
