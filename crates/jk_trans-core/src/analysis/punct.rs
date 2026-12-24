use super::char_view::CharView;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::ja_form::JaForm;
use crate::transfer::context::punct::{COMMA_MARKS, TERMINAL_MARK_CHARS, is_comma_surface};
use std::borrow::Cow;

use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::rewrite::RewriteLog;
use crate::token::Token;
use crate::data_table::{self, DataTable, Row};
use crate::table_schema::PUNCT_SHIFT_TAIL;

use super::{analysis_or_known, is_hiragana, is_kana, is_kanji, youon_constraints};

const TOPIC_TAIL_BLOCKING_NEXT: &str = "ゃゅょっゎャュョッ";
const TOPIC_TAIL_BLOCKING_AFTER_COMMA: &str = "ぁぃぅぇぉゃゅょっゎァィゥェォャュョッ";
const SMALL_KANA_AND_LONG_MARK: &str = "ぁぃぅぇぉっゃゅょァィゥェォッャュョー";

fn is_shift_mark(c: char) -> bool {
    matches!(c, '、' | ',' | '…' | '‥' | '―' | '─' | '.' | '・')
}

fn is_shift_stretch(c: char) -> bool {
    matches!(c, 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ー')
}

pub struct ShiftTailRow {
    tail: &'static str,
    open: bool,
}

pub static PUNCT_SHIFT_TAILS: DataTable<Vec<ShiftTailRow>> =
    DataTable::new(load_shift_tails);

fn load_shift_tails() -> Result<Vec<ShiftTailRow>, String> {
    data_table::load_rows(&PUNCT_SHIFT_TAIL)?.iter().map(shift_tail_row).collect()
}

fn shift_tail_row(row: &Row<'static>) -> Result<ShiftTailRow, String> {
    let open = data_table::flag_cell(row, 1)?;
    Ok(ShiftTailRow { tail: row.cell(0), open })
}

pub struct PunctShiftSpan {
    marks_start: usize,
    tail_start: usize,
    tail_end: usize,
    drop: bool,
    needs_next: bool,
}

struct ShiftTail {
    tail: &'static str,
    tail_end: usize,
    needs_next: bool,
}

fn match_shift_tail(text: &str, tail_start: usize) -> Option<ShiftTail> {
    let rest = &text[tail_start..];
    let row = PUNCT_SHIFT_TAILS
        .get()
        .iter()
        .filter(|row| rest.starts_with(row.tail))
        .max_by_key(|row| row.tail.len())?;
    let (tail, open) = (row.tail, row.open);
    let mut tail_end = tail_start + tail.len();
    tail_end += text[tail_end..].chars().take_while(|&c| is_shift_stretch(c)).map(char::len_utf8).sum::<usize>();
    let mut after_tail = text[tail_end..].chars();
    if matches!(after_tail.next(), Some('っ' | 'ッ')) && after_tail.next().is_none_or(|c| !is_hiragana(c)) {
        tail_end += 'っ'.len_utf8();
    }
    let mut needs_next = false;
    let boundary = match text[tail_end..].chars().next() {
        None => true,
        Some('〜' | '~') => false,
        Some(c) if is_hiragana(c) => {
            if open && !semantic_class::starts_with_class(rest, SemClass::OpenStopPrefix) {
                true
            } else if semantic_class::has(tail, SemClass::LocusParticleTail) && tail_end == tail_start + tail.len() {
                needs_next = true;
                true
            } else {
                false
            }
        }
        Some(c) => !c.is_ascii_alphanumeric(),
    };
    boundary.then_some(ShiftTail { tail, tail_end, needs_next })
}

pub fn begins_with_shift_tail(rest: &str) -> bool {
    match_shift_tail(rest, 0).is_some_and(|matched| !matched.needs_next)
}

pub fn punct_shift_spans(text: &str) -> Vec<PunctShiftSpan> {
    let japanese = |c: char| {
        matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}' | 'ー' | '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々')
    };
    let view = CharView::new(text);
    let mut spans = Vec::new();
    let mut index = 1;
    while index < view.len() {
        let first = view.expect_char_at(index);
        let marks_start = view.byte_at(index);
        if !is_shift_mark(first) || !japanese(view.expect_char_at(index - 1)) {
            index += 1;
            continue;
        }
        let run_end = view.run_end(index, is_shift_mark);
        let tail_start = view.byte_at(run_end);
        let marks = &text[marks_start..tail_start];
        let lone = run_end - index == 1 && matches!(first, '.' | '・');
        let (Some(matched), false) = (match_shift_tail(text, tail_start), lone) else {
            index = run_end.max(index + 1);
            continue;
        };
        index = run_end;
        let ShiftTail { tail, tail_end, needs_next } = matched;
        let next = text[tail_end..].chars().next();
        let single_comma = is_comma_surface(marks);
        let drop = single_comma
            && next.is_some_and(|c| is_shift_mark(c) || TERMINAL_MARK_CHARS.contains(c))
            || (single_comma && tail == "だけで" && next.is_some_and(is_hiragana));
        let drop = drop || (marks.starts_with('…') && next == Some('…') && tail.chars().count() >= 2);
        spans.push(PunctShiftSpan { marks_start, tail_start, tail_end, drop, needs_next });
        while index < view.len() && view.byte_at(index) < tail_end {
            index += 1;
        }
    }
    spans
}

pub fn shift_punct_after_tail<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let mut spans = punct_shift_spans(&text);
    if spans.is_empty() {
        return Ok((text, known));
    }
    let costed = analysis_or_known(analyzer, &text, known)?;
    let document = &costed.document;
    spans.retain(|&PunctShiftSpan { marks_start, tail_start, tail_end, needs_next, .. }| {
        if needs_next {
            let next_ok = !text[tail_end..].starts_with('よ')
                && document.tokens.iter().any(|normalized| {
                    normalized.source_range.start == tail_end
                        && (normalized.token.is(pos::VERB) || normalized.token.is(pos::ADJECTIVE))
                });
            if !next_ok {
                return false;
            }
        }
        let host = document.tokens.iter().rev().find(|normalized| normalized.source_range.end == marks_start);
        let raw_tail = &text[tail_start..tail_end];
        let tail = raw_tail.trim_end_matches(['ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ', 'ー', 'っ', 'ッ']);
        let after = &text[tail_end..];
        host.is_some_and(|host| punct_shift_host_ok(&host.token, tail, tail.len() != raw_tail.len(), after))
    });
    if spans.is_empty() {
        return Ok((text, Some(costed)));
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for span in spans {
        if span.marks_start < last {
            continue;
        }
        result.push_str(&text[last..span.marks_start]);
        let start = result.len();
        let ShiftedTail { tail_end, drop } = push_shifted_tail(&text, &span, &mut result);
        if !drop {
            result.push_str(&text[span.marks_start..span.tail_start]);
        }
        log.record("punct-shift", start, start + (tail_end - span.marks_start), result.len() - start);
        last = tail_end;
    }
    result.push_str(&text[last..]);
    Ok((Cow::Owned(result), None))
}

struct ShiftedTail {
    tail_end: usize,
    drop: bool,
}

fn push_shifted_tail(text: &str, span: &PunctShiftSpan, result: &mut String) -> ShiftedTail {
    let raw_tail = &text[span.tail_start..span.tail_end];
    if raw_tail.trim_end_matches(is_shift_stretch) != "かも" {
        result.push_str(raw_tail);
        return ShiftedTail { tail_end: span.tail_end, drop: span.drop };
    }
    result.push_str("かも");
    merge_kamo_tail(text, span, result)
}

fn merge_kamo_tail(text: &str, span: &PunctShiftSpan, result: &mut String) -> ShiftedTail {
    let after = &text[span.tail_end..];
    let skipped = after.trim_start_matches(|c: char| c == ' ' || c == '　' || is_shift_mark(c));
    let marks2 = &after[..after.len() - skipped.len()];
    if !(skipped.starts_with("しれ") || skipped.starts_with("知れ")) {
        return ShiftedTail { tail_end: span.tail_end, drop: span.drop };
    }
    let word_len: usize = skipped
        .char_indices()
        .skip(1)
        .find(|&(_, c)| !(is_hiragana(c) || c == 'ー'))
        .map_or(skipped.len(), |(at, _)| at);
    result.push_str(&skipped[..word_len]);
    let marks2_marks: String = marks2.chars().filter(|c| !c.is_whitespace()).collect();
    let punct_follows = skipped[word_len..]
        .chars()
        .next()
        .is_some_and(|c| is_shift_mark(c) || matches!(c, '。' | '!' | '?'));
    let marks = &text[span.marks_start..span.tail_start];
    let kept_marks = if punct_follows {
        ""
    } else if !marks2_marks.is_empty() {
        marks2_marks.as_str()
    } else if !span.drop && !is_comma_surface(marks) {
        marks
    } else {
        ""
    };
    result.push_str(kept_marks);
    ShiftedTail { tail_end: span.tail_end + marks2.len() + word_len, drop: true }
}

fn punct_shift_host_ok(host: &Token, tail: &str, stretched: bool, after: &str) -> bool {
    if topic_tail_runs_into_small_kana(tail, stretched, after) || (tail == "だけで" && after.starts_with('は')) {
        return false;
    }
    if host.is(pos::VERB) || host.is(pos::ADJECTIVE) || host.is(pos::AUX_VERB) {
        return predicate_host_takes_tail(host, tail);
    }
    if host.is_te_de() && semantic_class::has(tail, SemClass::TaraTanoTail) {
        return true;
    }
    if host.is(pos::NOUN) || host.is(pos::PRONOUN) || host.is(pos::ADJECTIVAL_NOUN) || host.is(pos::SUFFIX_NOMINAL) {
        return nominal_host_takes_tail(host, tail, stretched, after);
    }
    function_word_host_takes_tail(host, tail, after)
}

fn topic_tail_runs_into_small_kana(tail: &str, stretched: bool, after: &str) -> bool {
    if !semantic_class::has(tail, SemClass::TopicCaseParticleTail) {
        return false;
    }
    let mut rest = after.chars();
    let Some(first) = rest.next() else { return false };
    TOPIC_TAIL_BLOCKING_NEXT.contains(first)
        || (stretched
            && COMMA_MARKS.contains(&first)
            && rest.next().is_some_and(|c| TOPIC_TAIL_BLOCKING_AFTER_COMMA.contains(c)))
}

fn predicate_host_takes_tail(host: &Token, tail: &str) -> bool {
    tail != "へ"
        && (!semantic_class::has(tail, SemClass::TeTaraTanoTail) || host.form.is(JaForm::Continuative))
}

fn nominal_host_takes_tail(host: &Token, tail: &str, stretched: bool, after: &str) -> bool {
    if semantic_class::has(tail, SemClass::NounHostTail) {
        return true;
    }
    if stretched {
        return false;
    }
    match tail {
        _ if semantic_class::has(tail, SemClass::ParticleTailWithHe) => {
            !semantic_class::starts_with_class(after, SemClass::NaruStopPrefix)
        }
        "か" => !hiragana_follows(after) && !host.is(pos::NOUN_NUMERAL) && is_all_kana_or_kanji(&host.surface),
        _ if semantic_class::has(tail, SemClass::GaKedoTail) => is_kanji_or_long_plain_kana(&host.surface),
        _ => false,
    }
}

fn function_word_host_takes_tail(host: &Token, tail: &str, after: &str) -> bool {
    let bare_ka = tail == "か" && !hiragana_follows(after);
    if (host.is(pos::NOMINALIZING_PARTICLE) || host.is(pos::FINAL_PARTICLE)) && host.surface.as_ref() == "の" {
        return semantic_class::has(tail, SemClass::KanaKaTail) || bare_ka;
    }
    if host.is(pos::ADVERB) && host.surface.as_ref() == "そっ" {
        return bare_ka;
    }
    if host.is(pos::ADVERB) && host.is_deictic_adverb_surface() {
        return semantic_class::has(tail, SemClass::QuestionKaTail)
            || (bare_ka && semantic_class::has_sym(host.surface.sym(), SemClass::SouDouAdverbSurface));
    }
    false
}

fn hiragana_follows(after: &str) -> bool {
    after.chars().next().is_some_and(is_hiragana)
}

fn is_all_kana_or_kanji(surface: &str) -> bool {
    surface.chars().all(|c| is_kana(c) || is_kanji(c) || c == 'ー')
}

fn is_kanji_or_long_plain_kana(surface: &str) -> bool {
    surface.chars().any(is_kanji)
        || (surface.chars().count() >= 3 && !surface.chars().any(|c| SMALL_KANA_AND_LONG_MARK.contains(c)))
}

fn emphatic_nado_spans(text: &str) -> Vec<(usize, usize, usize)> {
    let mut spans = Vec::new();
    for (at, _) in text.match_indices("など") {
        let head = &text[..at];
        let mut chars = head.chars().rev();
        let (prefix_len, ok) = match (chars.next(), chars.next()) {
            (Some('て' | 'で'), Some(before)) => (3, before != ' ' && !"、。,.!?…」』)".contains(before)),
            (Some('り'), Some('た' | 'だ')) => (6, true),
            _ => (0, false),
        };
        if !ok {
            continue;
        }
        let end = at + "など".len();
        if text[end..].chars().next().is_none_or(|c| !"いおなせしやあらはん".contains(c)) {
            continue;
        }
        spans.push((at - prefix_len, at, end));
    }
    spans
}

pub fn drop_emphatic_nado<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    if !text.contains("など") {
        return Ok((text, None));
    }
    let mut spans = emphatic_nado_spans(&text);
    if spans.is_empty() {
        return Ok((text, None));
    }
    let costed = analyzer.analyze_costed_with_constraints(&text, &youon_constraints(&text))?;
    let document = &costed.document;
    spans.retain(|&(_, nado_start, nado_end)| {
        let tokens = &document.tokens;
        tokens.iter().enumerate().any(|(index, normalized)| {
            normalized.source_range == (nado_start..nado_end)
                && normalized.token.is_lemma(pos::ADVERBIAL_PARTICLE, "など")
                && index > 0
                && tokens[index - 1].touches(normalized)
                && {
                    let previous = &tokens[index - 1].token;
                    previous.is_te_de() || (previous.is(pos::PARTICLE) && semantic_class::has_sym(previous.surface.sym(), SemClass::TariDariSurface))
                }
        })
    });
    if spans.is_empty() {
        return Ok((text, Some(costed)));
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for (before_start, nado_start, nado_end) in spans {
        if before_start < last {
            continue;
        }
        result.push_str(&text[last..nado_start]);
        let start = result.len() - (nado_start - before_start);
        log.record("emph-nado", start, start + (nado_end - before_start), nado_start - before_start);
        last = nado_end;
    }
    result.push_str(&text[last..]);
    Ok((Cow::Owned(result), None))
}
