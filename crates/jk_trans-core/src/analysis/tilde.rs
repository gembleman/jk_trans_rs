use jk_trans_text::letters;
use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use jk_trans_text::kana_char::is_long_mark;
use jk_trans_text::kanji_char::is_unified_kanji;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use std::borrow::Cow;

use crate::dictionary::Dictionary;
use crate::mecab::{BoundaryKind, CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError};
use crate::rewrite::{RewriteLog, Splice};
use crate::token::Token;
use crate::data_table::{self, DataTable, Row};
use crate::table_schema::{INNER_TILDE_WORD, TSU_TILDE_WORD};
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};
use crate::transfer::context::punct::TILDE_MARKS;
use crate::transfer::is_punctuation;

use super::char_view::CharView;
use super::line_analyzer::LineAnalyzer;
use super::{is_kana, youon_constraints};

pub struct InnerTildeWord {
    head: &'static str,
    tail: &'static str,
    honorific: bool,
    kana_follow: bool,
}

pub static INNER_TILDE_WORDS: DataTable<Vec<InnerTildeWord>> =
    DataTable::new(load_inner_tilde_words);

fn load_inner_tilde_words() -> Result<Vec<InnerTildeWord>, String> {
    data_table::load_rows(&INNER_TILDE_WORD)?.iter().map(inner_tilde_word).collect()
}

fn inner_tilde_word(row: &Row<'static>) -> Result<InnerTildeWord, String> {
    let honorific = data_table::flag_cell(row, 2)?;
    let kana_follow = data_table::flag_cell(row, 3)?;
    Ok(InnerTildeWord { head: row.cell(0), tail: row.cell(1), honorific, kana_follow })
}

struct TildeWordHit<'a> {
    head: &'a str,
    tildes: &'a str,
    tail: &'a str,
    trailing: &'a str,
    joiner: &'a str,
}

impl TildeWordHit<'_> {
    fn old_len(&self) -> usize {
        self.head.len() + self.tildes.len() + self.tail.len() + self.trailing.len()
    }
}

fn is_wave_tilde(character: char) -> bool {
    matches!(character, '〜' | '~')
}

fn split_tilde_run(after_head: &str) -> Option<(&str, &str)> {
    let tildes = after_head.len() - after_head.trim_start_matches(is_wave_tilde).len();
    (tildes > 0).then(|| after_head.split_at(tildes))
}

fn move_tilde_words<'a>(
    text: Cow<'a, str>,
    log: &mut RewriteLog,
    find_word: impl for<'r> Fn(&'r str, Option<char>) -> Option<TildeWordHit<'r>>,
) -> Cow<'a, str> {
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut cursor = 0usize;
    let mut changed = false;
    while cursor < text.len() {
        let rest = &text[cursor..];
        let Some(first) = rest.chars().next() else { break };
        let previous = text[..cursor].chars().next_back();
        let Some(hit) = find_word(rest, previous) else {
            cursor += first.len_utf8();
            continue;
        };
        let old_len = hit.old_len();
        result.push_str(&text[last..cursor]);
        let start = result.len();
        result.push_str(hit.head);
        result.push_str(hit.joiner);
        result.push_str(hit.tail);
        result.push_str(hit.trailing);
        result.push_str(hit.tildes);
        log.record("tilde-word", start, start + old_len, result.len() - start);
        cursor += old_len;
        last = cursor;
        changed = true;
    }
    if !changed {
        return text;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}

fn inner_tilde_hit<'r>(
    word: &InnerTildeWord,
    rest: &'r str,
    previous: Option<char>,
) -> Option<TildeWordHit<'r>> {
    let &InnerTildeWord { head, tail, honorific, kana_follow } = word;
    let after_head = rest.strip_prefix(head)?;
    let (tildes, after_tilde) = split_tilde_run(after_head)?;
    let after_tail = after_tilde.strip_prefix(tail)?;
    let small_tsu = after_tail.len() - after_tail.trim_start_matches(['っ', 'ッ']).len();
    let (trailing, after_trailing) = after_tail.split_at(small_tsu);
    let following = after_trailing.chars().next();
    let previous_is_letter = previous.is_some_and(letters::is_alphanumeric);
    let following_blocks = if honorific {
        following.is_some_and(letters::is_alphanumeric)
    } else {
        following.is_some_and(is_kana) && !kana_follow
    };
    (previous_is_letter == honorific && !following_blocks)
        .then_some(TildeWordHit { head, tildes, tail, trailing, joiner: "ー" })
}

pub fn move_inner_tilde<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains(['〜', '~']) {
        return text;
    }
    let words = INNER_TILDE_WORDS.get();
    move_tilde_words(text, log, |rest, previous| {
        words.iter().find_map(|word| inner_tilde_hit(word, rest, previous))
    })
}

pub static TSU_TILDE_WORDS: DataTable<Vec<(&'static str, &'static str)>> =
    DataTable::new(load_tsu_tilde_words);

fn load_tsu_tilde_words() -> Result<Vec<(&'static str, &'static str)>, String> {
    let rows = data_table::load_rows(&TSU_TILDE_WORD)?;
    Ok(rows.iter().map(|row| (row.cell(0), row.cell(1))).collect())
}

fn tsu_tilde_hit<'r>(&(head, tail): &(&'static str, &'static str), rest: &'r str) -> Option<TildeWordHit<'r>> {
    let after_head = rest.strip_prefix(head)?;
    let (tildes, after_tilde) = split_tilde_run(after_head)?;
    let after_tail = after_tilde.strip_prefix(tail)?;
    let mut particles = 0usize;
    let mut remaining = after_tail;
    while let Some(particle) =
        semantic_class::longest_class_prefix(remaining, SemClass::TsuTildeParticle)
    {
        particles += particle.len();
        remaining = &remaining[particle.len()..];
    }
    Some(TildeWordHit { head, tildes, tail, trailing: &after_tail[..particles], joiner: "" })
}

pub fn move_tsu_tilde<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains(['〜', '~']) || !text.contains('っ') {
        return text;
    }
    let words = TSU_TILDE_WORDS.get();
    move_tilde_words(text, log, |rest, _| words.iter().find_map(|word| tsu_tilde_hit(word, rest)))
}

const TTO_YO_BEFORE: &str = "しこみいべげせねけめれえぜじきちりびひ";
const TTO_O_ROW: &str = "こそとのぼろごぞどぽ";

struct TtoSite {
    start: usize,
    end: usize,
    elongated: bool,
}

fn host_char_from_end(host: &[char], count: usize) -> Option<char> {
    host.len().checked_sub(count).map(|at| host[at])
}

fn host_without_last(host: &[char], count: usize) -> &[char] {
    &host[..host.len().saturating_sub(count)]
}

fn scan_tto(view: &CharView, index: usize) -> Option<TtoSite> {
    if view.expect_char_at(index) != 'っ' {
        return None;
    }
    let start = view.run_start(index, is_long_mark);
    let after_tsu = view.run_end(index + 1, is_long_mark);
    if start == 0 || view.char_at(after_tsu) != Some('と') {
        return None;
    }
    Some(TtoSite { start, end: after_tsu + 1, elongated: start < index || after_tsu > index + 1 })
}

fn o_needs_u(before: char, third: Option<char>) -> bool {
    (before == 'ゃ' && third.is_some_and(|c| matches!(c, 'ち' | 'じ')))
        || (before != 'ゃ' && is_unified_kanji_or_repeat_mark(before))
}

fn yo_needs_u(host: &[char], before: char) -> bool {
    TTO_YO_BEFORE.contains(before)
        && !host_without_last(host, 1).ends_with(&['は', 'い'])
        && !host_without_last(host, 1).ends_with(&['な', 'い'])
        && !host_without_last(host, 2).ends_with(&['な', 'ん', 'ば'])
        && !host_without_last(host, 2).ends_with(&['何', 'ば'])
}

fn ko_follows_te(before: char, third: Option<char>) -> bool {
    matches!(before, 'て' | 'で' | 'と')
        || (before == 'お' && third.is_some_and(|c| matches!(c, 'て' | 'で')))
}

fn needs_u(host: &[char]) -> bool {
    let before = host_char_from_end(host, 2).unwrap_or('\0');
    let third = host_char_from_end(host, 3);
    match host_char_from_end(host, 1) {
        Some('お') => o_needs_u(before, third),
        Some('よ') => yo_needs_u(host, before),
        Some('こ') if ko_follows_te(before, third) => true,
        Some(tail) => TTO_O_ROW.contains(tail) && is_unified_kanji_or_repeat_mark(before),
        None => false,
    }
}

fn complete_after_yo(host: &[char], before: char) -> bool {
    before == 'よ' && !host.ends_with(&['は', 'い', 'よ', 'う']) && !host.ends_with(&['な', 'い', 'よ', 'う'])
}

fn complete_after_o_row(before: char, third: Option<char>) -> bool {
    let Some(third) = third else {
        return false;
    };
    (before == 'お' || TTO_O_ROW.contains(before))
        && (is_unified_kanji_or_repeat_mark(third)
            || (before == 'お' && third == 'ゃ')
            || (before == 'こ' && matches!(third, 'て' | 'で' | 'い' | 'お')))
}

fn is_complete(host: &[char], elongated: bool) -> bool {
    let before = host_char_from_end(host, 2).unwrap_or('\0');
    elongated
        && host_char_from_end(host, 1) == Some('う')
        && (complete_after_yo(host, before) || complete_after_o_row(before, host_char_from_end(host, 3)))
}

pub fn complete_volitional_tto<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains('っ') {
        return text;
    }
    let is_tilde = |character: char| TILDE_MARKS.contains(&character);
    let view = CharView::new(&text);
    let mut result = String::with_capacity(text.len() + 8);
    let mut last = 0usize;
    let mut changed = false;
    let mut index = 1usize;
    while index < view.len() {
        let Some(site) = scan_tto(&view, index) else {
            index += 1;
            continue;
        };
        let TtoSite { start, end, elongated } = site;
        index = end;
        if view.char_at(end).is_some_and(letters::is_alphanumeric) {
            continue;
        }
        let host: Vec<char> = view.chars_in(0..start).collect();
        let insert_u = needs_u(&host);
        if !insert_u && !is_complete(&host, elongated) {
            continue;
        }
        let begin = view.byte_at(start);
        let old_end = view.byte_at(end);
        result.push_str(&text[last..begin]);
        let new_start = result.len();
        if insert_u {
            result.push('う');
        }
        result.push_str("っと");
        for character in view.chars_in(start..end) {
            if is_tilde(character) {
                result.push(character);
            }
        }
        log.record("tilde-word", new_start, new_start + (old_end - begin), result.len() - new_start);
        last = old_end;
        changed = true;
    }
    if !changed {
        return text;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}

const WORD_TILDE_MAX_MOVES: usize = 8;
const WORD_TILDE_MAX_ANALYSES: usize = 48;

fn next_word_tilde_run(text: &str, from: usize) -> Option<(usize, usize)> {
    let is_plain_kana = |character: char| matches!(character, 'ぁ'..='ゖ' | 'ァ'..='ヺ');
    let is_kanji = is_unified_kanji;
    let is_tilde = |character: char| matches!(character, '〜' | '~');
    let mut index = from;
    while index < text.len() {
        let rest = &text[index..];
        let first = rest.chars().next()?;
        if !is_tilde(first)
            || !text[..index].chars().next_back().is_some_and(|previous| is_plain_kana(previous) || is_kanji(previous))
        {
            index += first.len_utf8();
            continue;
        }
        let length = rest.len() - rest.trim_start_matches(is_tilde).len();
        if rest[length..].chars().next().is_some_and(is_plain_kana) {
            return Some((index, index + length));
        }
        index += length;
    }
    None
}

pub fn move_word_tilde<'a>(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    if !text.contains(['〜', '~']) {
        return Ok((text, known));
    }
    let mut text = text;
    let mut known = known;
    let mut cursor = 0usize;
    let mut moves = 0usize;
    let mut analyses = 0usize;
    while moves < WORD_TILDE_MAX_MOVES && analyses < WORD_TILDE_MAX_ANALYSES {
        let Some((start, end)) = next_word_tilde_run(&text, cursor) else { break };
        cursor = end;
        let (Some(previous), Some(next)) =
            (text[..start].chars().next_back(), text[end..].chars().next())
        else {
            continue;
        };
        if repeats_head_after_tilde(&text, start, end) {
            continue;
        }
        let run = TildeRun { text: &text, start, end, previous, next };
        let reading = match legacy_word_tilde_reading(analyzer, dictionary, run, &mut analyses)? {
            LegacyReading::Moved(reading) => Some(reading),
            LegacyReading::Forbidden => None,
            LegacyReading::Rejected => {
                if known.is_none() {
                    analyses += 1;
                    known = Some(analyzer.analyze_costed_with_constraints(&text, &youon_constraints(&text))?);
                }
                let swallowed = known.as_ref().is_some_and(|costed| tilde_swallowed(&costed.document, start));
                if swallowed {
                    read_over_tilde(analyzer, dictionary, run, &mut analyses)?
                } else {
                    None
                }
            }
        };
        let Some(reading) = reading else { continue };
        log.record("tilde-word", start, start + reading.old_len, reading.new_len);
        cursor = reading.insert_at + (end - start);
        text = Cow::Owned(reading.text);
        known = None;
        moves += 1;
    }
    Ok((text, known))
}

#[derive(Clone, Copy)]
struct TildeRun<'a> {
    text: &'a str,
    start: usize,
    end: usize,
    previous: char,
    next: char,
}

struct TildeMove {
    text: String,
    insert_at: usize,
    old_len: usize,
    new_len: usize,
}

enum LegacyReading {
    Moved(TildeMove),
    Rejected,
    Forbidden,
}

fn tilde_swallowed(document: &NormalizedDocument, tilde_start: usize) -> bool {
    document.tokens.iter().any(|normalized| {
        normalized.source_range.start <= tilde_start
            && tilde_start < normalized.source_range.end
            && normalized.token.surface.chars().any(|character| !matches!(character, '〜' | '~'))
    })
}

fn repeats_head_after_tilde(text: &str, start: usize, end: usize) -> bool {
    let head_start = text[..start]
        .char_indices()
        .rev()
        .find(|&(_, character)| !letters::is_alphanumeric(character))
        .map_or(0, |(index, character)| index + character.len_utf8());
    let after_run_len = text[end..]
        .find(|character: char| !letters::is_alphanumeric(character))
        .unwrap_or(text.len() - end);
    text[head_start..start].ends_with(&text[end..end + after_run_len])
}

fn tail_insert_point(tokens: &[NormalizedToken], index: usize) -> usize {
    let mut last = index;
    let mut insert_at = tokens[index].source_range.end;
    while let Some(following) = tokens.get(last + 1) {
        if following.source_range.start != insert_at
            || !(following.token.is(pos::AUX_VERB) || following.token.is(pos::PARTICLE))
        {
            break;
        }
        last += 1;
        insert_at = following.source_range.end;
    }
    insert_at
}

struct OverTildeReading {
    insert_at: usize,
    old_len: usize,
    joiner: &'static str,
    covered_end: usize,
    word_range: std::ops::Range<usize>,
}

fn read_over_tilde(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    run: TildeRun<'_>,
    analyses: &mut usize,
) -> Result<Option<TildeMove>, MecabError> {
    let TildeRun { text, start, end, previous, next } = run;
    if matches!(next, 'っ' | 'ッ') && matches!(previous, 'と' | 'ト') {
        return Ok(None);
    }
    let prolonged = read_prolonged_over_tilde(analyzer, dictionary, run, true, analyses)?;
    let removed = read_prolonged_over_tilde(analyzer, dictionary, run, false, analyses)?;
    let chosen = match (prolonged, removed) {
        (Some(prolonged), Some(removed)) => {
            if removed.covered_end > prolonged.covered_end { removed } else { prolonged }
        }
        (Some(only), None) | (None, Some(only)) => only,
        (None, None) => return Ok(None),
    };
    *analyses += 1;
    let OverTildeReading { insert_at, old_len, joiner, word_range, .. } = chosen;
    let moved_len = text.len() + joiner.len();
    let mut moved_boundaries = Vec::new();
    for position in [insert_at, insert_at + (end - start)] {
        if position < moved_len {
            moved_boundaries.push(LatticeConstraint::Boundary(position, BoundaryKind::Token));
        }
    }
    let tail_end = insert_at - joiner.len() + (end - start);
    let splices = [
        Splice { start, end, with: joiner },
        Splice { start: tail_end, end: tail_end, with: &text[start..end] },
    ];
    let (moved_text, moved_document) = LineAnalyzer::new(analyzer)
        .candidate_document(text, &splices, &moved_boundaries)?;
    let word_survives = moved_document.tokens.iter().any(|normalized| {
        normalized.source_range.start == word_range.start
            && word_range.end <= normalized.source_range.end
            && normalized.source_range.end <= insert_at
    });
    let new_len = old_len + joiner.len();
    Ok(word_survives.then_some(TildeMove { text: moved_text, insert_at, old_len, new_len }))
}

fn is_listed_word_kind(token: &Token) -> bool {
    token.is(pos::INTERJECTION)
        || token.is(pos::ADVERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::PRONOUN)
}

fn is_small_kana_start(plain: &str) -> bool {
    plain.chars().next().is_some_and(|first| {
        matches!(
            first,
            'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ'
        )
    })
}

fn is_predicate_before_tilde_word(token: &Token) -> bool {
    token.is(pos::VERB) || token.is(pos::AUX_VERB) || token.is(pos::ADJECTIVE)
}

struct OverTildeFacts {
    listed_kind: bool,
    plain_noun: bool,
    starts_with_small_kana: bool,
    interjection_among_inflection: bool,
    cut_inside_word: bool,
    interjection_swallows_tail: bool,
    sound_after_lone_kana: bool,
    adverb_after_sentence_end: bool,
    adverb_before_sentence_particle: bool,
    after_prefix: bool,
    suffix: bool,
}

impl OverTildeFacts {
    fn rejects(&self) -> bool {
        !(self.listed_kind || self.plain_noun)
            || self.starts_with_small_kana
            || self.interjection_among_inflection
            || self.cut_inside_word
            || self.interjection_swallows_tail
            || self.sound_after_lone_kana
            || self.adverb_after_sentence_end
            || self.adverb_before_sentence_particle
            || self.after_prefix
            || self.suffix
    }
}

struct OverTildeWord<'a> {
    run: TildeRun<'a>,
    joiner: &'static str,
    tokens: &'a [NormalizedToken],
    index: usize,
    plain: String,
    plain_chars: usize,
    attached_before: Option<&'a NormalizedToken>,
}

impl<'a> OverTildeWord<'a> {
    fn new(
        run: TildeRun<'a>,
        joiner: &'static str,
        candidate: &'a str,
        tokens: &'a [NormalizedToken],
        index: usize,
    ) -> Self {
        let word = &tokens[index];
        let plain: String =
            candidate[word.source_range.clone()].chars().filter(|&character| character != 'ー').collect();
        let plain_chars = plain.chars().count();
        let attached_before = index
            .checked_sub(1)
            .map(|before| &tokens[before])
            .filter(|before| before.touches(word));
        Self { run, joiner, tokens, index, plain, plain_chars, attached_before }
    }

    fn word(&self) -> &'a NormalizedToken {
        &self.tokens[self.index]
    }

    fn token(&self) -> &'a Token {
        &self.word().token
    }

    fn touching_follower(&self) -> Option<&'a NormalizedToken> {
        self.tokens.get(self.index + 1).filter(|following| self.word().touches(following))
    }

    fn before_small_tsu(&self) -> bool {
        matches!(self.run.next, 'っ' | 'ッ')
    }

    fn next_end(&self) -> usize {
        self.run.start + self.joiner.len() + self.run.next.len_utf8()
    }

    fn word_ends_at_next(&self) -> bool {
        self.word().source_range.end == self.next_end()
    }

    fn plain_noun(&self) -> bool {
        let token = self.token();
        (token.is(pos::NOUN_COMMON) || token.is(pos::VERB))
            && self.plain_chars >= 3
            && !self.before_small_tsu()
    }

    fn interjection_among_inflection(&self) -> bool {
        self.token().is(pos::INTERJECTION)
            && (self.attached_before.is_some_and(|before| {
                before.token.is(pos::PARTICLE) || is_predicate_before_tilde_word(&before.token)
            }) || self.touching_follower().is_some_and(|following| following.token.is(pos::AUX_VERB)))
    }

    fn cut_inside_word(&self) -> bool {
        self.before_small_tsu()
            && self.word_ends_at_next()
            && self.touching_follower().is_some_and(|following| {
                !(following.token.is(pos::PARTICLE)
                    || following.token.is(pos::AUX_VERB)
                    || following.token.is(pos::SUPPLEMENTARY_SYMBOL))
            })
    }

    fn interjection_swallows_tail(&self) -> bool {
        self.token().is(pos::INTERJECTION)
            && !self.before_small_tsu()
            && self.word().source_range.end > self.next_end()
    }

    fn sound_after_lone_kana(&self) -> bool {
        let token = self.token();
        let after_next = &self.run.text[self.run.end + self.run.next.len_utf8()..];
        self.before_small_tsu()
            && (token.is(pos::INTERJECTION) || token.is(pos::ADVERB))
            && ((self.plain_chars <= 2
                && (self.word_ends_at_next()
                    || !after_next.chars().next().is_some_and(letters::is_alphanumeric)))
                || (token.lemma.as_str().chars().all(is_kana)
                    && token.lemma.as_str().chars().next() != self.plain.chars().next()))
    }

    fn adverb_before_sentence_particle(&self) -> bool {
        !self.before_small_tsu()
            && self.token().is(pos::ADVERB)
            && self.plain_chars == 2
            && self.word_ends_at_next()
            && self.touching_follower().is_some_and(|following| {
                following.token.is(pos::FINAL_PARTICLE) || following.token.is(pos::INTERJECTION)
            })
    }

    fn adverb_after_sentence_end(&self) -> bool {
        self.before_small_tsu()
            && self.token().is(pos::ADVERB)
            && self.attached_before.is_some_and(|before| {
                is_predicate_before_tilde_word(&before.token) || before.token.is(pos::FINAL_PARTICLE)
            })
    }

    fn facts(&self) -> OverTildeFacts {
        let token = self.token();
        OverTildeFacts {
            listed_kind: is_listed_word_kind(token),
            plain_noun: self.plain_noun(),
            starts_with_small_kana: is_small_kana_start(&self.plain),
            interjection_among_inflection: self.interjection_among_inflection(),
            cut_inside_word: self.cut_inside_word(),
            interjection_swallows_tail: self.interjection_swallows_tail(),
            sound_after_lone_kana: self.sound_after_lone_kana(),
            adverb_after_sentence_end: self.adverb_after_sentence_end(),
            adverb_before_sentence_particle: self.adverb_before_sentence_particle(),
            after_prefix: self.attached_before.is_some_and(|before| before.token.is(pos::PREFIX)),
            suffix: token.is(pos::SUFFIX),
        }
    }

    fn rejected(&self, dictionary: &Dictionary) -> bool {
        self.facts().rejects()
            || is_unlisted_kana_lump(dictionary, self.token(), &self.plain, self.plain_chars)
    }

    fn reading(&self) -> OverTildeReading {
        let TildeRun { start, end, .. } = self.run;
        let word = self.word();
        let insert_at = tail_insert_point(self.tokens, self.index);
        let old_len = (end - start) + (insert_at - start - self.joiner.len());
        let covered_to = if self.before_small_tsu() {
            word.source_range.end
        } else {
            word.source_range.end.min(self.next_end())
        };
        OverTildeReading {
            insert_at,
            old_len,
            joiner: self.joiner,
            covered_end: covered_to - self.joiner.len() + (end - start),
            word_range: word.source_range.clone(),
        }
    }
}

fn find_over_tilde_word(
    tokens: &[NormalizedToken],
    run: TildeRun<'_>,
    joiner: &str,
    prolonged: bool,
) -> Option<usize> {
    let previous_start = run.start - run.previous.len_utf8();
    let next_end = run.start + joiner.len() + run.next.len_utf8();
    let covering = tokens.iter().position(|normalized| {
        normalized.source_range.start <= previous_start && next_end <= normalized.source_range.end
    });
    let prolonged_interjection = || {
        tokens.iter().position(|normalized| {
            prolonged
                && normalized.source_range.start <= previous_start
                && normalized.source_range.end == run.start + joiner.len()
                && normalized.token.is(pos::INTERJECTION)
        })
    };
    covering.or_else(prolonged_interjection)
}

fn read_prolonged_over_tilde(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    run: TildeRun<'_>,
    prolonged: bool,
    analyses: &mut usize,
) -> Result<Option<OverTildeReading>, MecabError> {
    let TildeRun { text, start, end, .. } = run;
    let joiner = if prolonged { "ー" } else { "" };
    *analyses += 1;
    let splice = Splice { start, end, with: joiner };
    let (candidate, document) =
        LineAnalyzer::new(analyzer).candidate_document(text, &[splice], &[])?;
    let tokens = &document.tokens;
    let Some(index) = find_over_tilde_word(tokens, run, joiner, prolonged) else {
        return Ok(None);
    };
    let word = OverTildeWord::new(run, joiner, &candidate, tokens, index);
    Ok((!word.rejected(dictionary)).then(|| word.reading()))
}

#[derive(Clone, Copy)]
struct LegacyWord<'a> {
    word: &'a NormalizedToken,
    surface: &'a str,
    word_chars: usize,
    attached: Option<&'a NormalizedToken>,
}

fn legacy_context_allowed(previous: char, before_small_tsu: bool) -> bool {
    let is_plain_kana = |character: char| matches!(character, 'ぁ'..='ゖ' | 'ァ'..='ヺ');
    let small_vowels = ['ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ', 'ゎ', 'ァ', 'ィ', 'ゥ', 'ェ', 'ォ'];
    is_plain_kana(previous)
        && !(before_small_tsu && !matches!(previous, 'と' | 'ト'))
        && !small_vowels.contains(&previous)
}

fn deictic_kamo_index(tokens: &[NormalizedToken], previous_start: usize, start: usize) -> Option<usize> {
    tokens.iter().enumerate().find_map(|(i, head)| {
        (head.source_range.start <= previous_start
            && head.source_range.end == start
            && head.token.is_lemma(pos::ADVERB, "そう")
            && semantic_class::has_sym(head.token.surface.sym(), SemClass::DeicticKamoSurface)
            && tokens.get(i + 1).is_some_and(|ka| {
                ka.source_range.start == start
                    && ka.token.is_surface(pos::ADVERBIAL_PARTICLE, "か")
            })
            && tokens.get(i + 2).is_some_and(|mo| {
                mo.source_range.start == tokens[i + 1].source_range.end
                    && mo.token.is_surface(pos::BINDING_PARTICLE, "も")
            }))
        .then_some(i)
    })
}

fn aux_verb_adopted(lemma: &str, attached: Option<&NormalizedToken>) -> bool {
    let after_predicate = semantic_class::has(lemma, SemClass::AdoptedPredicateAuxLemma)
        && attached.is_some_and(|before| {
            before.token.is(pos::VERB) || before.token.is(pos::AUX_VERB) || before.token.is(pos::ADJECTIVE)
        });
    let polite_after_word = semantic_class::has(lemma, SemClass::DesuMasuLemma)
        && attached.is_some_and(|before| {
            !(is_punctuation(&before.token) || before.token.is_slot()
                || before.token.is(pos::INTERJECTION))
        });
    after_predicate || polite_after_word
}

fn nasal_adopted(adopted: bool, token: &Token, surface: &str, word_chars: usize) -> bool {
    let adopted = adopted || semantic_class::has(surface, SemClass::NanWordSurface);
    let allowed = token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || (token.is(pos::ADVERB) && word_chars >= 3)
        || (token.is(pos::AUX_VERB) && semantic_class::has(surface, SemClass::NasalNSurface))
        || semantic_class::has(surface, SemClass::NasalWordSurface);
    adopted && allowed
}

fn legacy_adopted(
    dictionary: &Dictionary,
    found: &LegacyWord<'_>,
    deictic_kamo: bool,
    before_small_tsu: bool,
    next: char,
) -> bool {
    let LegacyWord { word, surface, word_chars, attached } = *found;
    let token = &word.token;
    let mut adopted = (token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::ADVERB)
        || token.is(pos::INTERJECTION)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::NOUN_COMMON))
        && (word_chars >= 3 || semantic_class::has(surface, SemClass::TildeShortWordSurface));
    if deictic_kamo {
        adopted = true;
    }
    if before_small_tsu {
        adopted = token.is(pos::ADVERB)
            && semantic_class::has(surface, SemClass::TottemoSurface)
            && crate::transfer::lexicon::peek_content_word(dictionary, token).is_some();
    }
    if token.is(pos::AUX_VERB) && aux_verb_adopted(token.lemma.as_ref(), attached) {
        adopted = true;
    }
    if matches!(next, 'ん' | 'ン') {
        adopted = nasal_adopted(adopted, token, surface, word_chars);
    }
    adopted
}

fn read_by_legacy_path(found: &LegacyWord<'_>, candidate: &str, previous_start: usize) -> bool {
    let surface = found.surface;
    found.word.token.is(pos::PARTICLE)
        || semantic_class::has(surface, SemClass::NanteSurface)
        || surface.starts_with("にゃ")
        || surface.starts_with("ニャ")
        || (surface == "なん" && candidate[found.word.source_range.end..].starts_with("でも"))
        || candidate[..previous_start].ends_with('ー')
}

fn legacy_word_tilde_reading(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    run: TildeRun<'_>,
    analyses: &mut usize,
) -> Result<LegacyReading, MecabError> {
    let TildeRun { text, start, end, previous, next } = run;
    let before_small_tsu = matches!(next, 'っ' | 'ッ');
    if !legacy_context_allowed(previous, before_small_tsu) {
        return Ok(LegacyReading::Rejected);
    }
    let tildes = &text[start..end];
    let previous_start = start - previous.len_utf8();
    if "うんと".strip_prefix(previous).is_some_and(|rest| text[end..].starts_with(rest)) {
        return Ok(LegacyReading::Rejected);
    }
    *analyses += 1;
    let splice = Splice { start, end, with: "" };
    let (candidate, document) =
        LineAnalyzer::new(analyzer).candidate_document(text, &[splice], &[])?;
    let next_end = start + next.len_utf8();
    let tokens = &document.tokens;
    let covering = tokens.iter().position(|normalized| {
        normalized.source_range.start <= previous_start && next_end <= normalized.source_range.end
    });
    let deictic_kamo = deictic_kamo_index(tokens, previous_start, start);
    let Some(index) = covering.or(deictic_kamo) else {
        return Ok(LegacyReading::Rejected);
    };
    let word = &tokens[index];
    let surface = &candidate[word.source_range.clone()];
    let before = index.checked_sub(1).map(|before| &tokens[before]);
    let attached = before.filter(|before| before.touches(word));
    let found = LegacyWord { word, surface, word_chars: surface.chars().count(), attached };
    let adopted = legacy_adopted(dictionary, &found, deictic_kamo == Some(index), before_small_tsu, next);
    if read_by_legacy_path(&found, &candidate, previous_start) {
        return Ok(LegacyReading::Forbidden);
    }
    if adopted && is_unlisted_kana_lump(dictionary, &word.token, surface, found.word_chars) {
        return Ok(LegacyReading::Forbidden);
    }
    if !adopted {
        return Ok(LegacyReading::Rejected);
    }
    let insert_at = tail_insert_point(tokens, index);
    let mut moved = String::with_capacity(text.len());
    moved.push_str(&candidate[..insert_at]);
    moved.push_str(tildes);
    moved.push_str(&candidate[insert_at..]);
    let old_len = tildes.len() + (insert_at - start);
    Ok(LegacyReading::Moved(TildeMove { text: moved, insert_at, old_len, new_len: old_len }))
}

pub fn tilde_boundaries(
    analyzer: &MecabAnalyzer,
    text: &str,
    base: &[LatticeConstraint],
    known: Option<CostedDocument>,
) -> Result<(Vec<LatticeConstraint>, Option<CostedDocument>), MecabError> {
    if !text.contains(['〜', '~']) {
        return Ok((Vec::new(), known));
    }
    let costed = match known {
        Some(costed) => costed,
        None => analyzer.analyze_costed_with_constraints(text, base)?,
    };
    let document = &costed.document;
    let mut constraints = Vec::new();
    for normalized in &document.tokens {
        let surface = normalized.token.surface.as_ref();
        let after_small_tsu = surface.trim_end_matches(['っ', 'ッ']);
        let small_tsu_len = surface.len() - after_small_tsu.len();
        let base_surface = after_small_tsu.trim_end_matches(['〜', '~']);
        let tilde_len = after_small_tsu.len() - base_surface.len();
        if tilde_len == 0 || !base_surface.chars().next_back().is_some_and(is_kana) {
            continue;
        }
        if normalized.token.is(pos::FINAL_PARTICLE) {
            if small_tsu_len > 0 {
                continue;
            }
        } else {
            let end = normalized.source_range.end;
            let after_totte = base_surface == "も"
                && (text[..normalized.source_range.start].ends_with("とって")
                    || text[..normalized.source_range.start].ends_with("トッテ"));
            let mut following = text[end..].chars();
            let before_final_small_tsu = matches!(following.next(), Some('っ' | 'ッ'))
                && !following.next().is_some_and(letters::is_alphanumeric)
                && base_surface.chars().count() >= 2;
            if !after_totte
                && !before_final_small_tsu
                && base_surface.chars().count() < 3
                && text[end..].chars().next().is_some_and(is_kana)
                && text[end..].chars().next().is_some_and(letters::is_alphanumeric)
            {
                continue;
            }
        }
        let start = normalized.source_range.start;
        constraints.push(LatticeConstraint::Boundary(start + base_surface.len(), BoundaryKind::Token));
        if small_tsu_len > 0 {
            constraints.push(LatticeConstraint::Boundary(
                start + base_surface.len() + tilde_len,
                BoundaryKind::Token,
            ));
        }
    }
    Ok((constraints, Some(costed)))
}

fn is_unlisted_kana_lump(dictionary: &Dictionary, token: &Token, surface: &str, word_chars: usize) -> bool {
    (token.is(pos::NOUN) || token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::ADVERB)
        || token.is(pos::INTERJECTION) || token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::PRONOUN))
        && word_chars >= 6
        && surface.chars().all(|character| matches!(character, 'ぁ'..='ゖ'))
        && crate::transfer::lexicon::peek_content_word(dictionary, token).is_none()
        && dictionary.phrase(surface).is_none()
}
