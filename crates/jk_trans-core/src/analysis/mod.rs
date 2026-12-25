use jk_trans_text::letters;
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};
use crate::transfer::lexicon::{PLACEHOLDER_ZERO, is_numeral_char};
use std::borrow::Cow;
use std::sync::Arc;

use crate::dictionary::{Dictionary, PinnedPhraseKind, PinnedPhraseTrie};
use crate::mecab::{
    BoundaryKind, CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError, RankCursor,
};
use crate::control::{ControlSpan, MaskedLine, restore_controls, VALUE_POS};
use crate::transfer::grammar::nominal_chain::reading::{is_ordinal_me, is_unit_after_value};
use crate::quote_mark::QuoteSites;
use crate::verb_sense::Sentence;
use crate::{
    comma_modifier, de_role, bracket_clause, genitive_particle, rareru_ability, space_clause_end, tatte_reading, te_link,
    teiru_aspect, to_role,
};
use crate::rewrite::{Rewrite, RewriteLog, SpanPin};
use std::ops::Range;
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};

mod benefactive_causative;
pub mod censor;
pub mod bracket_mimetic;
mod char_view;
mod closing_command;
mod fused_tail;
pub mod compound_split;
pub mod dialect;
mod doubled_mimetic;
pub mod elongation;
mod honorific_split;
mod hyphen_length;
mod inserted_mark;
pub mod kana_renyou_noun;
pub mod katakana_headword;
mod line_analyzer;
pub mod noun_excess;
pub mod renyou_repeat;
pub mod verb_excess;
pub mod korean_name;
pub mod korean_place;
pub mod kyukana;
pub mod proper_noun;
pub mod lisp_retry;
mod listed_name;
mod object_potential;
mod repeated_potential;
pub mod long_vowel;
pub mod punct;
mod quote_pair;
pub mod reading_paren;
mod separated_loanword;
mod small_kana;
mod stutter_split;
pub mod spelled;
pub mod split_sahen_noun;
pub mod stretched_numeral;
pub mod text_rules;
pub mod tilde;

pub use jk_trans_text::kana_char::hiragana_vowel;
use jk_trans_rules_ir::char_class::{is_hiragana, is_kana, is_kanji};
use jk_trans_text::kana_char::{KanaScript, is_long_mark, is_small_vowel, katakana_to_hiragana};
use crate::lemma::Lemma;
use std::cmp::Reverse;
use spelled::join_spelled;

use benefactive_causative::benefactive_causative_boundaries;
use closing_command::closing_command_readings;
use censor::restore_censored_words;
use char_view::CharView;
use dialect::{dialect_spans, restore_te_hen, rewrite_dialect, DialectReach};
use elongation::{
    drop_elongation, drop_vowel_tails, has_elongation_run, has_full_elongation, rejoin_drawn_nasals,
    restore_drawn_words, restore_stretched_adjectives, ElongationMode,
};
use honorific_split::honorific_split_boundaries;
use fused_tail::fused_tail_boundaries;
use hyphen_length::{join_hyphened_words, read_hyphen_as_length};
use stutter_split::stutter_split_boundaries;
use lisp_retry::{has_lisp_syllable, map_lisp_edits, LispMode};
pub use lisp_retry::{lisp_retry_plans, LispPlan};
use long_vowel::{
    apply_long_vowel_plan, long_vowel_run_modes, long_vowel_tail_boundaries, restore_long_vowel_words,
};
pub use long_vowel::{plan_with_mode, LongVowelChoices};
pub use punct::begins_with_shift_tail;
use punct::{drop_emphatic_nado, punct_shift_spans, shift_punct_after_tail};
use reading_paren::drop_reading_parens;
use stretched_numeral::restore_stretched_numerals;
use text_rules::TopTextTable;
use tilde::{
    complete_volitional_tto, move_inner_tilde, move_tsu_tilde, move_word_tilde, tilde_boundaries,
};

fn is_small_youon(character: char) -> bool {
    matches!(character, 'ゃ' | 'ゅ' | 'ょ' | 'ャ' | 'ュ' | 'ョ')
}

fn honorific_suffix_len(rest: &str) -> Option<usize> {
    semantic_class::longest_class_prefix(rest, SemClass::HonorificSuffix).map(str::len)
}

fn youon_constraints(text: &str) -> Vec<LatticeConstraint> {
    let mut constraints = Vec::new();
    let mut previous: Option<char> = None;
    for (index, character) in text.char_indices() {
        if is_small_youon(character) && previous.is_some_and(is_kana) {
            constraints.push(LatticeConstraint::Boundary(index, BoundaryKind::Inside));
        }
        previous = Some(character);
    }
    constraints.extend(
        conditional_contraction_ends(text).map(|end| LatticeConstraint::Boundary(end, BoundaryKind::Token)),
    );
    constraints
}

const CONTRACTED_CONDITIONAL: &str = "りゃ";
const CONTRACTED_CONDITIONAL_HOSTS: [&str; 3] = ["て", "んで", "や"];
const ASKING_WHY: &str = "なんで";
const GOOD_AFTER_CONDITIONAL: &str = "いい";

fn conditional_contraction_ends(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.match_indices(CONTRACTED_CONDITIONAL).filter_map(|(start, matched)| {
        let end = start + matched.len();
        let (before, after) = (&text[..start], &text[end..]);
        let hosted = !before.ends_with(ASKING_WHY)
            && CONTRACTED_CONDITIONAL_HOSTS.iter().any(|host| before.ends_with(host));
        let opens_word = after.starts_with(|next: char| {
            is_hiragana(next) && !is_small_youon(next) && !"ぁあぃぅぇぉっんーりるれろ".contains(next)
        });
        let judged_good = before.ends_with(is_kana) && after.starts_with(GOOD_AFTER_CONDITIONAL);
        ((hosted && opens_word) || judged_good).then_some(end)
    })
}

fn scan_pinned_phrase_occurrences(
    text: &str,
    surfaces: &PinnedPhraseTrie,
) -> Vec<(usize, usize, PinnedPhraseKind)> {
    let mut occurrences = Vec::new();
    let mut cursor = 0usize;
    while cursor < text.len() {
        let rest = &text[cursor..];
        match surfaces.longest_prefix_len(rest) {
            Some((length, kind)) => {
                occurrences.push((cursor, cursor + length, kind));
                cursor += length;
            }
            None => {
                cursor += rest.chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    occurrences
}

struct KanaNameVariant<'d> {
    start: usize,
    end: usize,
    stretch_end: usize,
    pin: &'d str,
    opens_run: bool,
    closes_run: bool,
}

impl KanaNameVariant<'_> {
    fn overlaps(&self, start: usize, end: usize) -> bool {
        self.start < end && start < self.end
    }

    fn is_bounded(&self, document: &NormalizedDocument, text: &str) -> bool {
        let opens = self.opens_run || has_particle_edge(document, |range| range.end == self.start);
        let closes = self.closes_run
            || honorific_suffix_len(&text[self.stretch_end..]).is_some()
            || has_particle_edge(document, |range| range.start == self.stretch_end);
        opens && closes
    }

    fn name_lemma(&self) -> PinnedNameLemma {
        PinnedNameLemma { span: self.start..self.end, lemma: self.pin.into() }
    }
}

struct PinnedNameLemma {
    span: Range<usize>,
    lemma: Lemma,
}

fn has_particle_edge(
    document: &NormalizedDocument,
    at_edge: impl Fn(&Range<usize>) -> bool,
) -> bool {
    document
        .tokens
        .iter()
        .any(|token| at_edge(&token.source_range) && token.token.is(pos::PARTICLE))
}

fn kana_script_runs(text: &str) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut open: Option<(usize, KanaScript)> = None;
    for (at, character) in text.char_indices() {
        let script = KanaScript::of(character);
        match open {
            Some((_, current)) if script == Some(current) => {}
            Some(_) if script.is_none() && is_long_mark(character) => {}
            Some((start, _)) => {
                runs.push(start..at);
                open = script.map(|next| (at, next));
            }
            None => open = script.map(|next| (at, next)),
        }
    }
    if let Some((start, _)) = open {
        runs.push(start..text.len());
    }
    runs
}

fn scan_kana_name_variants<'d>(
    text: &str,
    pins: &'d PinnedPhraseTrie,
    exact: &[(usize, usize, PinnedPhraseKind)],
) -> Vec<KanaNameVariant<'d>> {
    let mut variants = Vec::new();
    for run in kana_script_runs(text) {
        for (offset, character) in text[run.clone()].char_indices() {
            if is_long_mark(character) {
                continue;
            }
            let start = run.start + offset;
            pins.for_each_kana_name_end(&text[start..run.end], |name_length, length, pin| {
                let stretch_end = start + length;
                variants.push(KanaNameVariant {
                    start,
                    end: start + name_length,
                    stretch_end,
                    pin,
                    opens_run: start == run.start,
                    closes_run: stretch_end == run.end,
                });
            });
        }
    }
    variants.retain(|variant| !exact.iter().any(|&(start, end, _)| variant.overlaps(start, end)));
    variants
}

fn bounded_kana_name_variants<'d>(
    mut variants: Vec<KanaNameVariant<'d>>,
    document: &NormalizedDocument,
    text: &str,
) -> Vec<KanaNameVariant<'d>> {
    variants.sort_by_key(|variant| (variant.start, Reverse(variant.end)));
    let mut kept: Vec<KanaNameVariant<'d>> = Vec::new();
    for variant in variants {
        let is_free = kept.last().is_none_or(|last| last.end <= variant.start);
        if is_free && variant.is_bounded(document, text) {
            kept.push(variant);
        }
    }
    kept
}

fn push_pinned_span(
    constraints: &mut Vec<LatticeConstraint>,
    text: &str,
    span: Range<usize>,
    stretch_end: usize,
    kind: PinnedPhraseKind,
) {
    let suffix_length = honorific_suffix_len(&text[stretch_end..]);
    let feature = phrase_feature(kind, suffix_length.is_some());
    constraints.push(LatticeConstraint::Feature {
        start: span.start,
        end: span.end,
        feature,
    });
    if stretch_end > span.end {
        constraints.push(LatticeConstraint::Boundary(stretch_end, BoundaryKind::Token));
    }
    if let Some(suffix_length) = suffix_length {
        let boundary = stretch_end + suffix_length;
        constraints.push(LatticeConstraint::Boundary(boundary, BoundaryKind::Token));
    }
}

fn is_kanji_kana_edge(text: &str, offset: usize) -> bool {
    let before = text[..offset].chars().next_back();
    let after = text[offset..].chars().next();
    before.zip(after).is_some_and(|(before, after)| {
        is_kanji(before) && is_kana(after) || is_kana(before) && is_kanji(after)
    })
}

fn cuts_into_a_word(document: &NormalizedDocument, text: &str, span: Range<usize>) -> bool {
    let runs = kana_script_runs(text);
    let opens = is_kanji_kana_edge(text, span.start)
        || runs.iter().any(|run| run.start == span.start)
        || document.tokens.iter().any(|token| token.source_range.start == span.start);
    let closes = is_kanji_kana_edge(text, span.end)
        || runs.iter().any(|run| run.end == span.end)
        || document.tokens.iter().any(|token| token.source_range.end == span.end)
        || honorific_suffix_len(&text[span.end..]).is_some();
    !(opens && closes)
}

fn fully_inside_longer_token(
    document: &NormalizedDocument,
    occurrence_start: usize,
    occurrence_end: usize,
) -> bool {
    let count = document
        .tokens
        .partition_point(|token| token.source_range.start <= occurrence_start);
    let Some(token) = count.checked_sub(1).map(|index| &document.tokens[index]) else {
        return false;
    };
    let range = &token.source_range;
    let token_len = range.end - range.start;
    let occurrence_len = occurrence_end - occurrence_start;
    occurrence_end <= range.end && token_len > occurrence_len
}

const PHRASE_FEATURE_PERSON: &str = "名詞,固有名詞,人名,一般,*,*";
const PHRASE_FEATURE_GENERIC: &str = "名詞,固有名詞,一般,*,*,*";
const PHRASE_FEATURE_PLACE: &str = "名詞,固有名詞,地名,一般,*,*";
const COMMON_NOUN_FEATURE: &str = "名詞,普通名詞,一般,*,*,*";
const NUMERAL_NOUN_FEATURE: &str = "名詞,数詞";
const INTERJECTION_FEATURE: &str = "感動詞,一般,*,*,*,*";
const COMMON_NOUN_POS: &str = "名詞-普通名詞-一般";
const NUMERAL_NOUN_POS: &str = "名詞-数詞";

fn phrase_feature(kind: PinnedPhraseKind, honorific_follows: bool) -> &'static str {
    match kind {
        _ if honorific_follows => PHRASE_FEATURE_PERSON,
        PinnedPhraseKind::Place => PHRASE_FEATURE_PLACE,
        PinnedPhraseKind::Person => PHRASE_FEATURE_PERSON,
        PinnedPhraseKind::General => PHRASE_FEATURE_GENERIC,
    }
}

fn small_vowel_without_wa(character: char) -> Option<char> {
    if is_small_vowel(character) && character != 'ゎ' { hiragana_vowel(character) } else { None }
}

fn small_vowel_spans(text: &str) -> Vec<(usize, usize, usize)> {
    let view = CharView::new(text);
    let mut spans = Vec::new();
    let mut index = 1;
    while index < view.len() {
        let a = view.expect_char_at(index);
        let a_start = view.byte_at(index);
        let a_vowel = hiragana_vowel(a);
        if !is_hiragana(view.expect_char_at(index - 1))
            || !is_hiragana(a)
            || small_vowel_without_wa(a).is_some()
            || a_vowel.is_none()
            || a_vowel == Some('え')
        {
            index += 1;
            continue;
        }
        let end = view.run_end(index + 1, |c| small_vowel_without_wa(c).is_some());
        if end == index + 1 || end >= view.len() {
            index += 1;
            continue;
        }
        let uniform = view.chars_in(index + 1..end).all(|c| small_vowel_without_wa(c) == a_vowel);
        let b = view.expect_char_at(end);
        let b_ok = is_hiragana(b)
            && b != a
            && (b != 'っ' || view.char_at(end + 1) == Some('と'));
        if uniform && b_ok {
            spans.push((a_start, view.byte_at(index + 1), view.byte_at(end)));
        }
        index = end;
    }
    spans
}

pub fn has_particle_elongation(line: &str) -> bool {
    !particle_elongation_spans(line).is_empty()
}

fn particle_elongation_spans(text: &str) -> Vec<(usize, usize, usize)> {
    const PARTICLES: &str = "よのでとかなにがはださわぞね";
    let view = CharView::new(text);
    let mut spans = Vec::new();
    let mut index = 1;
    while index < view.len() {
        let a = view.expect_char_at(index);
        let before = view.expect_char_at(index - 1);
        let before_ok = (is_hiragana(before) && small_vowel_without_wa(before).is_none() && before != 'っ') || matches!(before, '\u{30A1}'..='\u{30FA}') || is_kanji(before);
        if !PARTICLES.contains(a) || !before_ok {
            index += 1;
            continue;
        }
        let a_ok = match a {
            'ね' => {
                matches!(before, 'に' | 'よ' | 'だ' | 'の')
                    || (before == 'す' && index >= 2 && view.expect_char_at(index - 2) == 'で')
            }
            'な' => matches!(before, 'だ' | 'か' | 'よ' | 'の' | 'た' | 'い'),
            _ => true,
        };
        let a_vowel = hiragana_vowel(a);
        let end = view.run_end(index + 1, |c| {
            matches!(c, 'ー' | '〜')
                || small_vowel_without_wa(c).is_some_and(|vowel| Some(vowel) == a_vowel)
        });
        let tail_ok = view.char_at(end).is_none_or(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '、' | '。' | '…' | '‥' | '!' | '?' | ',' | '.' | '~' | '」' | '』' | ')'
                )
        });
        if a_ok && end > index + 1 && tail_ok {
            spans.push((view.byte_at(index), view.byte_at(index + 1), view.byte_at(end)));
        }
        index = end.max(index + 1);
    }
    spans
}

pub fn has_small_vowel_elongation(line: &str) -> bool {
    !small_vowel_spans(line).is_empty()
}

fn drop_small_vowel_elongation<'a>(text: Cow<'a, str>, log: &mut RewriteLog, small: bool, particle: bool) -> Cow<'a, str> {
    let mut spans = if small { small_vowel_spans(&text) } else { Vec::new() };
    if particle {
        spans.extend(particle_elongation_spans(&text));
    }
    spans.sort_unstable();
    if spans.is_empty() {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for (a_start, small_start, small_end) in spans {
        result.push_str(&text[last..small_start]);
        let start = result.len() - (small_start - a_start);
        log.record("small-vowel", start, start + (small_end - a_start), small_start - a_start);
        last = small_end;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}

pub fn has_nai_elongation(line: &str) -> bool {
    let masked = MaskedLine::of(line);
    let view = CharView::new(&masked.text);
    (0..view.len()).any(|i| {
        if view.expect_char_at(i) != 'な' {
            return false;
        }
        let end = view.run_end(i + 1, |c| c == 'ぁ');
        end > i + 1 && view.char_at(end) == Some('い')
    })
}

pub fn count_negation_marks(text: &str) -> usize {
    text.chars().filter(|&c| matches!(c, '않' | '없' | '못')).count()
}

fn is_kata_letter(character: char) -> bool {
    matches!(character, '\u{30A1}'..='\u{30F3}')
}

fn is_kata_run_char(character: char) -> bool {
    is_kata_letter(character) || matches!(character, 'ー' | 'ヴ' | 'ヵ' | 'ヶ')
}

fn kata_particle_spans(text: &str) -> Vec<(usize, usize)> {
    let view = CharView::new(text);
    let hira_or_kanji = |c: char| is_hiragana(c) || is_kanji(c);
    let mut spans = Vec::new();
    let mut index = 0;
    while index < view.len() {
        let first = view.expect_char_at(index);
        if !is_kata_letter(first) {
            index += 1;
            continue;
        }
        let end = view.run_end(index, is_kata_run_char);
        let single = end - index == 1;
        let before = index.checked_sub(1).map(|at| view.expect_char_at(at));
        let after = view.char_at(end);
        let suru_te = single && first == 'シ' && matches!(after, Some('た' | 'て'));
        let before_ok = before.is_none_or(|c| hira_or_kanji(c) || suru_te && !letters::is_alphanumeric(c));
        let after_ok = after.is_none_or(&hira_or_kanji);
        let touches_word = before.is_some_and(&hira_or_kanji) || after.is_some_and(&hira_or_kanji);
        let pure = view.chars_in(index..end).all(is_kata_letter);
        let kanji_ok = after.is_some_and(|c| {
            is_kanji(c) || matches!(c, 'て' | 'た' | 'ち' | 'ま' | 'ら' | 'れ' | 'り' | 'る' | 'く' | 'き' | 'い' | 'し' | 'す' | 'せ' | 'な')
        }) && !(after == Some('な') && view.char_at(end + 1) == Some('ん'));
        if single && first != 'ノ' && before.is_some_and(is_kanji) && !kanji_ok {
            index = end.max(index + 1);
            continue;
        }
        if single
            && first == 'イ'
            && after.is_some_and(|c| matches!(c, 'く' | 'け' | 'か' | 'き' | 'こ' | 'っ' | 'ッ'))
        {
            index = end.max(index + 1);
            continue;
        }
        let benefactive = after == Some('て') && matches!(view.char_at(end + 1), Some('あ' | 'く' | 'ほ' | 'も' | 'や'));
        if suru_te && before == Some('で') && !benefactive {
            index = end.max(index + 1);
            continue;
        }
        if single && pure && before_ok && after_ok && touches_word {
            spans.push((view.byte_at(index), view.byte_at(end)));
        }
        index = end.max(index + 1);
    }
    spans
}

struct SpanReplacement {
    start: usize,
    end: usize,
    to: String,
    kind: &'static str,
}

fn replace_spans<'a>(text: Cow<'a, str>, spans: Vec<SpanReplacement>, log: &mut RewriteLog) -> Cow<'a, str> {
    if spans.is_empty() {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for span in spans {
        result.push_str(&text[last..span.start]);
        let from = result.len();
        result.push_str(&span.to);
        log.record(span.kind, from, from + (span.end - span.start), span.to.len());
        last = span.end;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}

fn hiragana_replacement(text: &str, start: usize, end: usize, kind: &'static str) -> SpanReplacement {
    let to = text[start..end].chars().map(katakana_to_hiragana).collect();
    SpanReplacement { start, end, to, kind }
}

fn kata_to_hiragana_particles<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    let spans = kata_particle_spans(&text)
        .into_iter()
        .map(|(start, end)| hiragana_replacement(&text, start, end, "kata-particle"))
        .collect();
    replace_spans(text, spans, log)
}

fn is_kata_tail_run(run: &str, tails: SemClass) -> bool {
    let mut rest = run;
    let mut previous = "";
    while !rest.is_empty() {
        let Some(tail) = semantic_class::longest_class_prefix(rest, tails) else {
            return false;
        };
        if tail == previous {
            return false;
        }
        previous = tail;
        rest = &rest[tail.len()..];
    }
    true
}

const KATA_OKURI_RUN_CHARS: std::ops::RangeInclusive<usize> = 2..=6;

fn kata_okuri_spans(text: &str, dictionary: Option<&Dictionary>) -> Vec<(usize, usize)> {
    let view = CharView::new(text);
    let mut spans = Vec::new();
    let mut index = 0;
    while index < view.len() {
        if !is_kata_letter(view.expect_char_at(index)) {
            index += 1;
            continue;
        }
        let end = view.run_end(index, is_kata_run_char);
        let run = view.slice(index, end);
        let pure = view.chars_in(index..end).all(is_kata_letter);
        let before = index.checked_sub(1).map(|at| view.expect_char_at(at));
        let after = view.char_at(end);
        let len = end - index;
        let after_ok = after.is_none_or(|c| !is_kanji(c));
        let accept = pure
            && match before {
                Some(b) if is_kanji(b) => {
                    is_kata_tail_run(run, SemClass::KataTailAfterKanji)
                        && (KATA_OKURI_RUN_CHARS.contains(&len)
                            || (after_ok && semantic_class::has(run, SemClass::KataParticleRun)))
                }
                Some(b) if is_hiragana(b) => is_kata_tail_run(run, SemClass::KataTailAfterHiragana),
                _ => false,
            };
        if accept && !dictionary.is_some_and(|dictionary| dictionary.has_word(run)) {
            spans.push((view.byte_at(index), view.byte_at(end)));
        }
        index = end.max(index + 1);
    }
    spans
}

fn kata_okuri_to_hiragana<'a>(text: Cow<'a, str>, dictionary: &Dictionary, log: &mut RewriteLog) -> Cow<'a, str> {
    let spans = kata_okuri_spans(&text, Some(dictionary))
        .into_iter()
        .map(|(start, end)| hiragana_replacement(&text, start, end, "kata-okurigana"))
        .collect();
    replace_spans(text, spans, log)
}

const STUTTER_FRAGMENT_MAX_CHARS: usize = 6;
const STUTTER_FRAGMENT_MIN_CHARS: usize = 2;
const STUTTER_WORD_MIN_CHARS: usize = 4;

fn big_vowel(character: char) -> char {
    match character {
        'ぁ' => 'あ',
        'ぃ' => 'い',
        'ぅ' => 'う',
        'ぇ' => 'え',
        'ぉ' => 'お',
        other => other,
    }
}

#[derive(Clone, Copy)]
enum WordCheck<'a> {
    Any,
    Dict(&'a Dictionary),
}

impl WordCheck<'_> {
    fn accepts_key_of(self, word: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Dict(dictionary) => dictionary.has_word(&crate::nfkc::analysis_key_view(word)),
        }
    }
}

struct StutterSite {
    span: Option<SpanReplacement>,
    next_index: usize,
}

fn is_stutter_small(character: char) -> bool {
    matches!(character, 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ')
}

fn is_stutter_mark(character: char) -> bool {
    matches!(character, '…' | '‥' | '、' | ',')
}

fn is_stutter_sokuon(character: char) -> bool {
    matches!(character, 'っ' | 'ッ')
}

fn is_stutter_stretch(character: char) -> bool {
    is_stutter_sokuon(character) || character == 'ー'
}

fn is_stutter_break(character: char) -> bool {
    is_stutter_mark(character) || is_stutter_sokuon(character)
}

fn is_stutter_gap(character: char) -> bool {
    is_stutter_small(character) || is_stutter_mark(character) || is_stutter_stretch(character)
}

fn is_stutter_small_or_stretch(character: char) -> bool {
    is_stutter_small(character) || is_stutter_stretch(character)
}

fn is_stutter_remainder(character: char) -> bool {
    matches!(character, 'い' | 'ぃ')
}

fn is_pause_after_small_e(character: char) -> bool {
    matches!(character, 'よ' | 'ぞ' | 'ぜ' | 'ね' | 'っ')
}

struct StutterText<'t> {
    view: CharView<'t>,
}

impl<'t> StutterText<'t> {
    fn new(text: &'t str) -> Self {
        Self { view: CharView::new(text) }
    }

    fn span(&self, start: usize, end: usize, to: String, kind: &'static str) -> SpanReplacement {
        SpanReplacement { start: self.view.byte_at(start), end: self.view.byte_at(end), to, kind }
    }

    fn small_vowel_site(&self, index: usize, words: WordCheck) -> StutterSite {
        let end = self.view.run_end(index, is_stutter_small);
        let kanji = self.view.expect_char_at(index - 1);
        let next = self.view.char_at(end);
        let span = if next == Some('う') {
            words
                .accepts_key_of(&format!("{kanji}う"))
                .then(|| self.span(index, end + 1, "う".to_owned(), "small-vowel"))
        } else if kanji == '違'
            && self.view.chars_in(index..end).all(|c| c == 'ぇ')
            && next.is_none_or(|c| !is_hiragana(c) || is_pause_after_small_e(c))
        {
            Some(self.span(index, end, "う".to_owned(), "small-vowel"))
        } else {
            None
        };
        StutterSite { span, next_index: end }
    }

    fn fragment_start(&self, index: usize) -> usize {
        let mut start = index;
        while start > 0
            && index - start < STUTTER_FRAGMENT_MAX_CHARS
            && is_hiragana(self.view.expect_char_at(start - 1))
            && !is_stutter_small(self.view.expect_char_at(start - 1))
        {
            start -= 1;
        }
        start
    }

    fn find_tail_word(
        &self,
        fragment_start: usize,
        index: usize,
        remainder: char,
        words: WordCheck,
    ) -> Option<String> {
        let tail = big_vowel(remainder).to_string();
        let WordCheck::Dict(dictionary) = words else {
            return Some(tail);
        };
        let completes_word = |start: usize| {
            if start > 0 && is_kanji(self.view.expect_char_at(start - 1)) {
                return false;
            }
            let fragment = self.view.slice(start, index);
            let word = format!("{fragment}{tail}");
            word.chars().count() >= STUTTER_WORD_MIN_CHARS
                && !dictionary.has_word(fragment)
                && dictionary.has_word(&word)
        };
        (fragment_start..=index - 2).any(completes_word).then_some(tail)
    }

    fn punct_shift_site(&self, index: usize, words: WordCheck) -> StutterSite {
        let stretch_end = self.view.run_end(index, is_stutter_small_or_stretch);
        let end = self.view.run_end(stretch_end, is_stutter_mark);
        let has_break = self.view.chars_in(index..end).any(is_stutter_break);
        let fragment_start = self.fragment_start(index);
        let remainder = self.view.char_at(end).filter(|&c| is_stutter_remainder(c));
        let shifted = remainder
            .filter(|_| has_break && index - fragment_start >= STUTTER_FRAGMENT_MIN_CHARS)
            .and_then(|remainder| {
                self.find_tail_word(fragment_start, index, remainder, words).map(|tail| (tail, end + 1))
            });
        match shifted {
            Some((tail, next_index)) => {
                let marks: String =
                    self.view.chars_in(index..end).filter(|&c| is_stutter_break(c)).collect();
                let span = self.span(index, next_index, format!("{tail}{marks}"), "punct-shift");
                StutterSite { span: Some(span), next_index }
            }
            None => StutterSite { span: None, next_index: end },
        }
    }
}

fn stutter_spans(text: &str, words: WordCheck) -> Vec<SpanReplacement> {
    let scan = StutterText::new(text);
    let mut spans = Vec::new();
    let mut index = 1;
    while index < scan.view.len() {
        let character = scan.view.expect_char_at(index);
        let previous = scan.view.expect_char_at(index - 1);
        let site = if is_stutter_small(character) && is_kanji(previous) {
            scan.small_vowel_site(index, words)
        } else if is_stutter_gap(character) && is_hiragana(previous) && !is_stutter_gap(previous) {
            scan.punct_shift_site(index, words)
        } else {
            index += 1;
            continue;
        };
        spans.extend(site.span);
        index = site.next_index;
    }
    spans
}

pub fn has_stutter_words(dictionary: &Dictionary, line: &str) -> bool {
    !stutter_spans(&analysis_input(line).text, WordCheck::Dict(dictionary)).is_empty()
}

fn normalize_stutter<'a>(text: Cow<'a, str>, dictionary: &Dictionary, log: &mut RewriteLog) -> Cow<'a, str> {
    let spans = stutter_spans(&text, WordCheck::Dict(dictionary));
    replace_spans(text, spans, log)
}

fn n_no_positions(text: &str) -> Vec<(usize, bool)> {
    let view = CharView::new(text);
    let mut positions = Vec::new();
    for index in 0..view.len() {
        if view.expect_char_at(index) != 'ん' || index == 0 {
            continue;
        }
        let at = view.byte_at(index);
        let host = view.run_start(index, |c| matches!(c, 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ'));
        if host == 0 {
            continue;
        }
        let prev = view.expect_char_at(host - 1);
        let next: String = view.chars_from(index + 1).take(2).collect();
        let tail_toko = next.starts_with("とこ") || next.starts_with('中');
        let tail_ie = next.starts_with('家');
        let tail_chi = next.starts_with('ち') && !matches!(next.chars().nth(1), Some('ゃ' | 'ゅ' | 'ょ'));
        let prev_content = is_kanji(prev) || matches!(prev, '\u{30A1}'..='\u{30F3}');
        if prev_content && (tail_toko || tail_ie || tail_chi) {
            positions.push((at, tail_chi));
        }
    }
    positions
}

fn n_to_no<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    let spans = n_no_positions(&text)
        .into_iter()
        .map(|(at, includes_chi)| {
            let (old, to) = if includes_chi { ("んち", "の家") } else { ("ん", "の") };
            SpanReplacement { start: at, end: at + old.len(), to: to.to_string(), kind: "n-no" }
        })
        .collect();
    replace_spans(text, spans, log)
}

fn layout_space_spans(text: &str) -> Vec<(usize, usize, usize)> {
    let view = CharView::new(text);
    let is_function_kana = |c: char| "てでただなにはがをのともかよねさしんじくけれらりるろまずぬべやわぞぜ".contains(c);
    let mut spans = Vec::new();
    for index in 1..view.len().saturating_sub(1) {
        let character = view.expect_char_at(index);
        if !matches!(character, ' ' | '\u{3000}') {
            continue;
        }
        let at = view.byte_at(index);
        let before_at = view.byte_at(index - 1);
        let before = view.expect_char_at(index - 1);
        let after = view.expect_char_at(index + 1);
        let before_ok = is_hiragana(before) || is_kanji(before) || matches!(before, '\u{30A1}'..='\u{30FA}' | 'ー');
        let third = view.char_at(index + 2);
        let fourth = view.char_at(index + 3);
        let final_mark = matches!(before, 'た' | 'だ' | 'よ' | 'ね' | 'わ' | 'ぞ' | 'ぜ' | 'さ' | 'の' | 'い' | 'る');
        let subject = |c: Option<char>| c.is_some_and(|c| matches!(c, '俺' | '私' | '僕' | '君' | '彼' | '我') || matches!(c, '\u{30A1}'..='\u{30FA}'));
        let conjunction = (after == 'で' && third == Some('も') && final_mark)
            || (after == 'だ' && matches!(third, Some('か' | 'っ')) && final_mark)
            || (after == 'だ' && third == Some('と') && subject(fourth))
            || (after == 'と' && before == 'だ' && subject(third));
        if before_ok && !conjunction && is_hiragana(after) && is_function_kana(after) {
            spans.push((before_at, at, at + character.len_utf8()));
        }
    }
    spans
}

fn drop_layout_spaces<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    let spans = layout_space_spans(&text);
    drop_spaces_at(text, spans, log)
}

const LIKENESS_HOST_ENDINGS: &str = "うくぐすつぬぶむるただいなの";
const LIKENESS_WORDS: [&str; 5] = ["ように", "ような", "ようだ", "ようで", "みたい"];

fn naide_space_spans(text: &str) -> Vec<(usize, usize, usize)> {
    let mut spans = Vec::new();
    for (at, character) in text.char_indices() {
        if character != ' ' {
            continue;
        }
        let rest = &text[at + 1..];
        if !text[..at].ends_with("ないで")
            || !semantic_class::starts_with_class(rest, SemClass::RequestVerbPrefix)
        {
            continue;
        }
        let before_at = at - 'で'.len_utf8();
        spans.push((before_at, at, at + 1));
    }
    spans
}

fn likeness_space_spans(text: &str) -> Vec<(usize, usize, usize)> {
    let mut spans = Vec::new();
    for (at, character) in text.char_indices() {
        if !matches!(character, ' ' | '\u{3000}') {
            continue;
        }
        let end = at + character.len_utf8();
        let Some(before) = text[..at].chars().next_back() else {
            continue;
        };
        if LIKENESS_HOST_ENDINGS.contains(before) && LIKENESS_WORDS.iter().any(|word| text[end..].starts_with(word)) {
            spans.push((at - before.len_utf8(), at, end));
        }
    }
    spans
}

fn drop_likeness_spaces<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    let spans = likeness_space_spans(&text);
    drop_spaces_at(text, spans, log)
}

fn drop_naide_spaces<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    let spans = naide_space_spans(&text);
    drop_spaces_at(text, spans, log)
}

fn drop_spaces_at<'a>(text: Cow<'a, str>, spans: Vec<(usize, usize, usize)>, log: &mut RewriteLog) -> Cow<'a, str> {
    if spans.is_empty() {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for (before_start, space_start, space_end) in spans {
        result.push_str(&text[last..space_start]);
        let start = result.len() - (space_start - before_start);
        log.record("layout-space", start, start + (space_end - before_start), space_start - before_start);
        last = space_end;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}

fn literal_n_spans(text: &str) -> Vec<(usize, usize)> {
    let japanese = |c: char| {
        matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}' | 'ー' | '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々')
    };
    let view = CharView::new(text);
    let mut spans = Vec::new();
    for index in 0..view.len() {
        if view.expect_char_at(index) != 'n' {
            continue;
        }
        let at = view.byte_at(index);
        let after = view.char_at(index + 1);
        if index == 0 {
            if after.is_some_and(|c| japanese(c) || c.is_ascii_digit()) {
                spans.push((at, at));
            }
            continue;
        }
        let before_at = view.byte_at(index - 1);
        let before = view.expect_char_at(index - 1);
        let after_ok = after.is_none_or(|c| {
            japanese(c) || c.is_ascii_digit() || c.is_ascii_uppercase() || matches!(c, '(' | '「' | '『' | '【' | '〈' | '《')
        });
        if japanese(before) && after_ok {
            spans.push((before_at, at));
        }
    }
    spans
}

fn drop_literal_n<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    let spans = literal_n_spans(&text);
    if spans.is_empty() {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for (before_start, n_start) in spans {
        result.push_str(&text[last..n_start]);
        let start = result.len() - (n_start - before_start);
        log.record("literal-n", start, start + (n_start - before_start) + 1, n_start - before_start);
        last = n_start + 1;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}

pub fn count_past_marks(text: &str) -> usize {
    text.chars()
        .filter(|&c| matches!(c, '었' | '았' | '였' | '웠' | '했' | '왔' | '갔' | '됐' | '섰' | '냈' | '봤' | '줬' | '켰' | '쳤' | '졌' | '댔'))
        .count()
}

pub fn count_japanese_chars(text: &str) -> usize {
    text.chars()
        .filter(|&c| {
            matches!(c, '\u{3041}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々')
        })
        .count()
}

pub fn analyze_constrained(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    line: &str,
) -> Result<NormalizedDocument, MecabError> {
    let rewrites = RetryRewrites {
        rank: crate::runtime_env::diag_force_rank(),
        ..RetryRewrites::default()
    };
    Ok(analyze_constrained_impl(analyzer, dictionary, line, rewrites)?.document)
}

pub fn analyze_constrained_ranked(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    line: &str,
    rank: usize,
) -> Result<CostedDocument, MecabError> {
    analyze_constrained_impl(analyzer, dictionary, line, RetryRewrites { rank, ..RetryRewrites::default() })
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RetryRewrites {
    pub small_vowel: bool,
    pub particle_elong: bool,
    pub elongation: bool,
    pub elongation_full: bool,
    pub lisp_map: bool,
    pub lisp_map_sa: bool,
    pub kata_particle: bool,
    pub n_no: bool,
    pub layout_space: bool,
    pub literal_n: bool,
    pub punct_shift: bool,
    pub dialect: bool,
    pub dialect_wide: bool,
    pub kata_okuri: bool,
    pub stutter: bool,
    pub long_vowel_plan: u64,
    pub lisp_edit_mask: u64,
    pub rank: usize,
    pub split: Option<usize>,
}

type RewriteFlag = (&'static str, fn(&str, &str) -> bool, fn(&mut RetryRewrites) -> &mut bool);

const REWRITE_FLAGS: [RewriteFlag; 15] = [
    ("small_vowel", |line, _| has_small_vowel_elongation(line), |r| &mut r.small_vowel),
    ("particle_elong", |_, n| has_particle_elongation(n), |r| &mut r.particle_elong),
    ("elongation", |_, n| has_elongation_run(n), |r| &mut r.elongation),
    ("elongation_full", |_, n| has_full_elongation(n), |r| &mut r.elongation_full),
    ("lisp_map", |_, n| has_lisp_syllable(n, LispMode::Standard), |r| &mut r.lisp_map),
    ("lisp_map_sa", |_, n| has_lisp_syllable(n, LispMode::Sa), |r| &mut r.lisp_map_sa),
    ("kata_particle", |_, n| !kata_particle_spans(n).is_empty(), |r| &mut r.kata_particle),
    ("n_no", |_, n| !n_no_positions(n).is_empty(), |r| &mut r.n_no),
    ("layout_space", |_, n| !layout_space_spans(n).is_empty(), |r| &mut r.layout_space),
    ("literal_n", |_, n| !literal_n_spans(n).is_empty(), |r| &mut r.literal_n),
    ("punct_shift", |_, n| !punct_shift_spans(n).is_empty(), |r| &mut r.punct_shift),
    ("dialect", |_, n| !dialect_spans(n, DialectReach::Narrow).is_empty(), |r| &mut r.dialect),
    ("dialect_wide", |_, n| has_wider_dialect(n), |r| &mut r.dialect_wide),
    ("kata_okuri", |_, n| !kata_okuri_spans(n, None).is_empty(), |r| &mut r.kata_okuri),
    ("stutter", |_, n| !stutter_spans(n, WordCheck::Any).is_empty(), |r| &mut r.stutter),
];

fn has_wider_dialect(normalized: &str) -> bool {
    dialect_spans(normalized, DialectReach::Wide).len()
        > dialect_spans(normalized, DialectReach::Narrow).len()
}

impl RetryRewrites {
    fn enabled_flag_names(self) -> impl Iterator<Item = &'static str> {
        REWRITE_FLAGS.iter().filter_map(move |(name, _, slot)| {
            let mut copy = self;
            (*slot(&mut copy)).then_some(*name)
        })
    }

    pub fn any(self) -> bool {
        self.long_vowel_plan != 0 || self.enabled_flag_names().next().is_some()
    }

    fn dialect_reach(self) -> DialectReach {
        if self.dialect_wide {
            DialectReach::Wide
        } else {
            DialectReach::Narrow
        }
    }

    fn elongation_mode(self) -> Option<ElongationMode> {
        let mode = if self.elongation_full { ElongationMode::Full } else { ElongationMode::Delete };
        self.elongation.then_some(mode)
    }

    fn lisp_plan(self) -> Option<LispPlan> {
        let mode = if self.lisp_map_sa { LispMode::Sa } else { LispMode::Standard };
        self.lisp_map.then_some(LispPlan { mode, edit_mask: self.lisp_edit_mask })
    }

    pub fn with_lisp_plan(self, plan: LispPlan) -> Self {
        let lisp_map_sa = plan.mode == LispMode::Sa;
        Self { lisp_map: true, lisp_map_sa, lisp_edit_mask: plan.edit_mask, ..self }
    }

    pub fn label(self) -> String {
        let mut names: Vec<String> = self.enabled_flag_names().map(str::to_owned).collect();
        if self.long_vowel_plan != 0 {
            names.push(format!("long_vowel={:o}", self.long_vowel_plan));
        }
        if self.rank > 1 {
            names.push(format!("rank{}", self.rank));
        }
        if let Some(position) = self.split {
            names.push(format!("split={position}"));
        }
        names.join("+")
    }
}

pub fn retry_candidates(line: &str) -> RetryRewrites {
    let AnalysisInput { masked_text, text, .. } = analysis_input(line);
    let mut rewrites = RetryRewrites::default();
    for (_, detect, slot) in &REWRITE_FLAGS {
        *slot(&mut rewrites) = detect(&masked_text, &text);
    }
    rewrites
}

pub fn retry_long_vowel_modes(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    line: &str,
    rewrites: RetryRewrites,
) -> Result<Vec<LongVowelChoices>, MecabError> {
    let RewrittenText { text, .. } =
        rewrite_before_long_vowel(analyzer, dictionary, line, rewrites)?;
    Ok(long_vowel_run_modes(&text))
}

pub fn analyze_constrained_retry(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    line: &str,
    rewrites: RetryRewrites,
) -> Result<CostedDocument, MecabError> {
    analyze_constrained_impl(analyzer, dictionary, line, rewrites)
}

fn analyze_constrained_impl(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    line: &str,
    rewrites: RetryRewrites,
) -> Result<CostedDocument, MecabError> {
    let PreparedAnalysis { line, text, input, controls, records, quote_sites } =
        prepare_analysis(analyzer, dictionary, line, rewrites)?;
    let CostedDocument { document, path_cost, mut events } =
        analyze_once(analyzer, &text, input, rewrites.rank)?;
    events.adopt();
    let document = finish_document(document, dictionary, line, &controls, (records, quote_sites))?;
    Ok(CostedDocument { document, path_cost, events })
}

enum RewrittenInput {
    Plain { constraints: Vec<LatticeConstraint>, known: Option<CostedDocument> },
    Phrased {
        constraints: Vec<LatticeConstraint>,
        preliminary: CostedDocument,
        adds_constraint: bool,
        name_lemmas: Vec<PinnedNameLemma>,
    },
}

impl RewrittenInput {
    fn constraints(&self) -> &[LatticeConstraint] {
        match self {
            Self::Plain { constraints, .. } | Self::Phrased { constraints, .. } => constraints,
        }
    }

}

struct PreparedAnalysis<'a> {
    line: &'a str,
    text: Cow<'a, str>,
    input: RewrittenInput,
    controls: Vec<ControlSpan>,
    records: Vec<Rewrite>,
    quote_sites: QuoteSites,
}

pub struct RankedReady<'p, 'c, 'k> {
    prepared: &'p PreparedAnalysis<'p>,
    cursor: &'c mut RankCursor<'k>,
}

pub struct RankedDocuments<'p, 'c, 'k> {
    dictionary: &'p Dictionary,
    ready: Result<RankedReady<'p, 'c, 'k>, MecabError>,
    finished: Vec<(usize, NormalizedDocument, i64)>,
}

impl RankedDocuments<'_, '_, '_> {
    pub fn document(&mut self, rank: usize) -> Result<(NormalizedDocument, i64), MecabError> {
        if crate::transfer::rule_log::enabled() || crate::transfer::pattern_trace::enabled() {
            return self.finish(rank);
        }
        if let Some((_, document, cost)) = self.finished.iter().find(|(finished, ..)| *finished == rank) {
            return Ok((document.clone(), *cost));
        }
        let (document, cost) = self.finish(rank)?;
        self.finished.push((rank, document.clone(), cost));
        Ok((document, cost))
    }

    fn finish(&mut self, rank: usize) -> Result<(NormalizedDocument, i64), MecabError> {
        let ready = self.ready.as_mut().map_err(|error| error.clone())?;
        let prepared = ready.prepared;
        let (mut document, cost) = ready.cursor.document(rank)?;
        if let RewrittenInput::Phrased { preliminary, name_lemmas, .. } = &prepared.input {
            complete_phrased(&mut document, &preliminary.document, name_lemmas);
        }
        let records = (prepared.records.clone(), prepared.quote_sites.clone());
        let document = finish_document(document, self.dictionary, prepared.line, &prepared.controls, records)?;
        Ok((document, cost))
    }
}

pub fn with_ranked_documents<T>(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    line: &str,
    base: RetryRewrites,
    max_rank: usize,
    work: impl FnOnce(&mut RankedDocuments<'_, '_, '_>) -> T,
) -> Option<T> {
    let prepared = match prepare_analysis(analyzer, dictionary, line, base) {
        Ok(prepared) => prepared,
        Err(error) => return Some(work(&mut RankedDocuments { dictionary, ready: Err(error), finished: Vec::new() })),
    };
    analyzer
        .with_nbest(&prepared.text, prepared.input.constraints(), max_rank, |cursor| {
            let ready = Ok(RankedReady { prepared: &prepared, cursor });
            work(&mut RankedDocuments { dictionary, ready, finished: Vec::new() })
        })
        .ok()
}

struct LatestAnalysis(Option<(String, CostedDocument)>);

impl LatestAnalysis {
    fn of(text: &str, analysis: Option<CostedDocument>) -> Self {
        Self(analysis.map(|costed| (text.to_string(), costed)))
    }

    fn take_for(&mut self, text: &str) -> Option<CostedDocument> {
        self.0.take().filter(|(analyzed_text, _)| analyzed_text == text).map(|(_, costed)| costed)
    }

    fn replace_if_found(&mut self, text: &str, analysis: Option<CostedDocument>) {
        if let Some(costed) = analysis {
            self.0 = Some((text.to_string(), costed));
        }
    }

    fn with_analysis<'a>(
        &mut self,
        text: Cow<'a, str>,
        step: impl FnOnce(Cow<'a, str>, Option<CostedDocument>) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError>,
    ) -> Result<Cow<'a, str>, MecabError> {
        let known = self.take_for(&text);
        let (text, analysis) = step(text, known)?;
        self.replace_if_found(&text, analysis);
        Ok(text)
    }
}

const ORDINAL_UNITS_READ_AS_WORDS: [char; 2] = ['本', '人'];

fn boundary_constraints(
    text: &str,
    log: &RewriteLog,
    controls: &[ControlSpan],
    split: Option<usize>,
) -> Vec<LatticeConstraint> {
    let pinned_edges = log.pinned_ranges().flat_map(|range| [range.start, range.end]);
    let control_edges = controls.iter().flat_map(|(range, _)| [range.start, range.end]);
    let ordinal_edges = controls.iter().filter_map(|(range, _)| ordinal_mark_edge(text, range.end));
    let censored_nouns = log.ranges_pinned_as(SpanPin::Noun).map(|range| LatticeConstraint::Feature {
        start: range.start,
        end: range.end,
        feature: COMMON_NOUN_FEATURE,
    });
    let interjections = log.ranges_pinned_as(SpanPin::Interjection).flat_map(|range| {
        text[range.clone()].split(' ').scan(range.start, |start, word| {
            let span = *start..*start + word.len();
            *start = span.end + ' '.len_utf8();
            Some(LatticeConstraint::Feature { start: span.start, end: span.end, feature: INTERJECTION_FEATURE })
        })
    });
    pinned_edges
        .chain(control_edges)
        .chain(ordinal_edges)
        .chain(quote_pair::quote_edges(text))
        .chain(split)
        .filter(|&position| position > 0 && position < text.len())
        .map(|position| LatticeConstraint::Boundary(position, BoundaryKind::Token))
        .chain(censored_nouns)
        .chain(interjections)
        .chain(placeholder_zero_constraints(text))
        .collect()
}

fn ordinal_mark_edge(text: &str, value_end: usize) -> Option<usize> {
    let after = text.get(value_end..)?.trim_start_matches(' ');
    let unit = after.strip_prefix(ORDINAL_UNITS_READ_AS_WORDS)?;
    unit.starts_with('目').then_some(text.len() - unit.len())
}

fn placeholder_zero_constraints(text: &str) -> Vec<LatticeConstraint> {
    if !text.contains(PLACEHOLDER_ZERO) {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut constraints = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let run_end = chars[index..]
            .iter()
            .position(|&(_, c)| c != PLACEHOLDER_ZERO)
            .map_or(chars.len(), |n| index + n);
        if run_end == index {
            index += 1;
            continue;
        }
        let before_is_numeral = index > 0 && is_numeral_char(chars[index - 1].1);
        let after_is_numeral = run_end < chars.len() && is_numeral_char(chars[run_end].1);
        if run_end - index >= 2 && !before_is_numeral && !after_is_numeral {
            constraints.extend(chars[index..run_end].iter().map(|&(start, c)| {
                LatticeConstraint::Feature {
                    start,
                    end: start + c.len_utf8(),
                    feature: NUMERAL_NOUN_FEATURE,
                }
            }));
        }
        index = run_end;
    }
    constraints
}

fn merge_placeholder_runs(tokens: Vec<NormalizedToken>) -> Vec<NormalizedToken> {
    if !tokens.iter().any(is_placeholder_item) {
        return tokens;
    }
    let mut merged = Vec::with_capacity(tokens.len());
    let mut index = 0;
    while index < tokens.len() {
        let run_end = tokens[index..]
            .iter()
            .position(|item| !is_placeholder_item(item))
            .map_or(tokens.len(), |n| index + n);
        if run_end == index {
            merged.push(tokens[index].clone());
            index += 1;
            continue;
        }
        let run = &tokens[index..run_end];
        if is_opaque_placeholder(run, merged.last(), &tokens[run_end..]) {
            merged.push(placeholder_token(run));
        } else {
            merged.extend_from_slice(run);
        }
        index = run_end;
    }
    merged
}

fn is_placeholder_item(item: &NormalizedToken) -> bool {
    let surface = item.token.surface.as_ref();
    !surface.is_empty() && surface.chars().all(|c| c == PLACEHOLDER_ZERO)
}

fn is_opaque_placeholder(
    run: &[NormalizedToken],
    before: Option<&NormalizedToken>,
    after: &[NormalizedToken],
) -> bool {
    let marks: usize = run.iter().map(|item| item.token.surface.chars().count()).sum();
    let before_is_numeral =
        before.and_then(|item| item.token.surface.chars().next_back()).is_some_and(is_numeral_char);
    let after_is_numeral =
        after.first().and_then(|item| item.token.surface.chars().next()).is_some_and(is_numeral_char);
    let counted = counts_something(after, is_counter_tagged);
    marks >= 2 && !before_is_numeral && !after_is_numeral && !counted
}

fn settle_runtime_values(tokens: &mut [NormalizedToken], controls: &[ControlSpan]) {
    for (range, _) in controls.iter().filter(|(_, pos)| *pos == VALUE_POS) {
        let Some(at) = tokens.iter().position(|item| item.source_range == *range) else {
            continue;
        };
        if let Some(name) = tokens[at].token.surface.strip_suffix(' ') {
            tokens[at].token = Token::new(name, VALUE_POS, name);
        }
        let after = &tokens[at + 1..];
        let adjacent = after.first().is_some_and(|next| next.source_range.start == range.end);
        let ordinal = adjacent && counts_ordinally(after);
        if ordinal || adjacent && counts_something(after, is_unit_after_value) {
            if ordinal {
                tokens[at + 2].token.pos = pos!("接尾辞-名詞的-一般");
            }
            let unit = &mut tokens[at + 1].token;
            if unit.is(pos::NOUN_COMMON) && !is_counter_tagged(unit) {
                unit.pos = pos!("接尾辞-名詞的-助数詞");
            }
            let surface = tokens[at].token.surface.clone();
            tokens[at].token = Token::new(surface.as_ref(), NUMERAL_NOUN_POS, surface.as_ref());
            tokens[at].token.mark.placeholder = true;
        }
    }
}

fn counts_ordinally(after: &[NormalizedToken]) -> bool {
    matches!(after, [unit, me, ..] if is_unit_after_value(&unit.token) && is_ordinal_me(&me.token))
}

fn is_counter_tagged(token: &Token) -> bool {
    token.is(pos::SUFFIX_NOMINAL_COUNTER) || token.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
}

fn counts_something(after: &[NormalizedToken], is_unit: fn(&Token) -> bool) -> bool {
    let forms_compound_noun = after.get(1).is_some_and(|item| item.token.is(pos::SUFFIX_NOMINAL_GENERAL));
    after.first().is_some_and(|counter| is_unit(&counter.token)) && !forms_compound_noun
}

fn placeholder_token(run: &[NormalizedToken]) -> NormalizedToken {
    let surface: String = run.iter().map(|item| item.token.surface.as_ref()).collect();
    let mut token = Token::new(&surface, COMMON_NOUN_POS, &surface);
    token.kana = surface.as_str().into();
    token.lemma_kana = surface.as_str().into();
    token.pron = surface.as_str().into();
    token.orth_base = surface.as_str().into();
    token.mark.placeholder = true;
    let source_range = run[0].source_range.start..run[run.len() - 1].source_range.end;
    NormalizedToken { token, source_range }
}

fn analysis_or_known(
    analyzer: &MecabAnalyzer,
    text: &str,
    known: Option<CostedDocument>,
) -> Result<CostedDocument, MecabError> {
    match known {
        Some(costed) => Ok(costed),
        None => analyzer.analyze_costed_with_constraints(text, &youon_constraints(text)),
    }
}

struct AnalysisInput<'a> {
    masked_text: Cow<'a, str>,
    text: Cow<'a, str>,
    log: RewriteLog,
    masked: Vec<ControlSpan>,
}

fn analysis_input(line: &str) -> AnalysisInput<'_> {
    let masked_line = MaskedLine::of(line);
    let mut log = RewriteLog::protecting(masked_line.ranges());
    let MaskedLine { text: masked_text, controls: masked } = masked_line;
    let normalized = match &masked_text {
        Cow::Borrowed(unmasked) => crate::nfkc::normalize_input(*unmasked, &mut log),
        Cow::Owned(owned) => Cow::Owned(crate::nfkc::normalize_input(owned, &mut log).into_owned()),
    };
    let text = quote_pair::pair_ascii_quotes(normalized, &mut log);
    AnalysisInput { masked_text, text, log, masked }
}

struct RewrittenText<'a> {
    text: Cow<'a, str>,
    latest: LatestAnalysis,
    log: RewriteLog,
    masked: Vec<ControlSpan>,
}

fn rewrite_before_long_vowel<'a>(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    line: &'a str,
    rewrites: RetryRewrites,
) -> Result<RewrittenText<'a>, MecabError> {
    let AnalysisInput { text, mut log, masked, .. } = analysis_input(line);
    let text = join_spelled(text, &mut log);
    let text = read_hyphen_as_length(text, &mut log);
    let text = text_rules::apply(TopTextTable::OLD_AUX, text, &mut log);
    let text = text_rules::apply(TopTextTable::KANA_SPELLING, text, &mut log);
    let text = text_rules::apply(TopTextTable::SOKUON_RUN, text, &mut log);
    let text = text_rules::apply(TopTextTable::DAKUTEN, text, &mut log);
    let text = text_rules::apply(TopTextTable::DIGIT_TIMES, text, &mut log);
    let text = move_inner_tilde(text, &mut log);
    let text = move_tsu_tilde(text, &mut log);
    let text = text_rules::apply(TopTextTable::STRETCHED_TOTTE, text, &mut log);
    let text = complete_volitional_tto(text, &mut log);
    let text = text_rules::apply(TopTextTable::OHAYO_SOKUON, text, &mut log);
    let text = text_rules::apply(TopTextTable::OHAYO_ELONG, text, &mut log);
    let text = text_rules::apply(TopTextTable::MATA_ELONG, text, &mut log);
    let text = text_rules::apply(TopTextTable::TTEBA_SMALL_A, text, &mut log);
    let text = text_rules::apply(TopTextTable::TTEBA_LONG, text, &mut log);
    let text = text_rules::apply(TopTextTable::CONDITIONAL_RYA_LONG, text, &mut log);
    let text = text_rules::apply(TopTextTable::WESTERN_NTOITE, text, &mut log);
    let text = text_rules::apply(TopTextTable::PARTICLE_SMALL_VOWEL, text, &mut log);
    let text = text_rules::apply(TopTextTable::BROKEN_OFF, text, &mut log);
    let text = restore_censored_words(text, &mut log);
    let text = text_rules::apply(TopTextTable::LISP, text, &mut log);
    let (text, analysis) = drop_emphatic_nado(analyzer, text, &mut log)?;
    let mut latest = LatestAnalysis::of(&text, analysis);
    let text = drop_naide_spaces(text, &mut log);
    let text = drop_likeness_spaces(text, &mut log);
    let (text, analysis) = drop_reading_parens(analyzer, text, &mut log)?;
    latest.replace_if_found(&text, analysis);
    let text = bracket_mimetic::gloss_mimetic_brackets(text, &mut log);
    let text = latest.with_analysis(text, |text, known| {
        restore_stretched_numerals(analyzer, text, known, &mut log)
    })?;
    let text = latest.with_analysis(text, |text, known| {
        kyukana::restore_small_tsu(analyzer, text, known, &mut log)
    })?;
    let text = latest.with_analysis(text, |text, known| {
        join_hyphened_words(analyzer, text, known, &mut log)
    })?;
    let text = latest.with_analysis(text, |text, known| {
        rejoin_drawn_nasals(analyzer, text, known, &mut log)
    })?;
    let text = latest.with_analysis(text, |text, known| {
        restore_drawn_words(analyzer, text, known, &mut log)
    })?;
    let text = latest.with_analysis(text, |text, known| {
        doubled_mimetic::join_sokuon_doubles(analyzer, text, known, &mut log)
    })?;
    let text = latest.with_analysis(text, |text, known| {
        small_kana::restore_small_vowels(analyzer, text, known, &mut log)
    })?;
    let text = latest.with_analysis(text, |text, known| {
        restore_stretched_adjectives(analyzer, text, known, &mut log)
    })?;
    let text = latest.with_analysis(text, |text, known| {
        inserted_mark::restore_inserted_marks(analyzer, text, known, &mut log)
    })?;
    let text = latest.with_analysis(text, |text, known| {
        drop_vowel_tails(analyzer, text, known, &mut log)
    })?;
    let text = if rewrites.kata_particle { kata_to_hiragana_particles(text, &mut log) } else { text };
    let text = if rewrites.kata_okuri { kata_okuri_to_hiragana(text, dictionary, &mut log) } else { text };
    let text = if rewrites.n_no { n_to_no(text, &mut log) } else { text };
    let text = if rewrites.small_vowel || rewrites.particle_elong {
        drop_small_vowel_elongation(text, &mut log, rewrites.small_vowel, rewrites.particle_elong)
    } else {
        text
    };
    let text = match rewrites.elongation_mode() {
        Some(mode) => latest.with_analysis(text, |text, known| {
            drop_elongation(analyzer, text, known, mode, &mut log)
        })?,
        None => text,
    };
    let text = if rewrites.layout_space { drop_layout_spaces(text, &mut log) } else { text };
    let text = if rewrites.stutter { normalize_stutter(text, dictionary, &mut log) } else { text };
    let text = latest.with_analysis(text, |text, known| {
        restore_te_hen(analyzer, text, known, &mut log)
    })?;
    let text = if rewrites.dialect {
        latest.with_analysis(text, |text, known| {
            rewrite_dialect(analyzer, text, rewrites.dialect_reach(), known, &mut log)
        })?
    } else {
        text
    };
    let text = if rewrites.punct_shift {
        latest.with_analysis(text, |text, known| {
            shift_punct_after_tail(analyzer, text, known, &mut log)
        })?
    } else {
        text
    };
    let text = if rewrites.literal_n { drop_literal_n(text, &mut log) } else { text };
    Ok(RewrittenText { text, latest, log, masked })
}

fn restore_masked_controls(
    text: &mut Cow<'_, str>,
    line: &str,
    masked: &[ControlSpan],
    log: &RewriteLog,
) -> Result<Vec<ControlSpan>, MecabError> {
    let restored = log
        .intact_protected()
        .and_then(|protected| restore_controls(text, line, masked, protected));
    debug_assert!(restored.is_some(), "input rewrite touched a control: {line}");
    restored.ok_or_else(|| MecabError::new(format!("input rewrite touched a control: {line}")))
}

fn prepare_analysis<'a>(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    line: &'a str,
    rewrites: RetryRewrites,
) -> Result<PreparedAnalysis<'a>, MecabError> {
    let RewrittenText { text, mut latest, mut log, masked } =
        rewrite_before_long_vowel(analyzer, dictionary, line, rewrites)?;
    let text = if rewrites.long_vowel_plan != 0 {
        apply_long_vowel_plan(text, rewrites.long_vowel_plan, &mut log)
    } else {
        text
    };
    let analysis_of_text = latest.take_for(&text);
    let (text, known) = restore_long_vowel_words(analyzer, dictionary, text, analysis_of_text, &mut log)?;
    let (text, known) = move_word_tilde(analyzer, dictionary, text, known, &mut log)?;
    let (mut text, known) = match rewrites.lisp_plan() {
        Some(plan) => map_lisp_edits(text, known, plan, &mut log),
        None => (text, known),
    };
    let controls = restore_masked_controls(&mut text, line, &masked, &log)?;
    let known = if controls.is_empty() { known } else { None };
    let censor_bounds = boundary_constraints(&text, &log, &controls, rewrites.split);
    let input = plan_rewritten(analyzer, dictionary, &text, known, censor_bounds)?;
    let (records, quote_sites) = log.into_parts();
    Ok(PreparedAnalysis { line, text, input, controls, records, quote_sites })
}

const ABSORBED_COMMA: char = '、';

fn drop_absorbed_commas(tokens: &mut [NormalizedToken]) {
    for normalized in tokens.iter_mut().filter(|normalized| normalized.token.is(pos::CASE_PARTICLE)) {
        let bare = normalized.token.surface.strip_prefix(ABSORBED_COMMA).filter(|bare| !bare.is_empty());
        if let Some(bare) = bare.map(str::to_owned) {
            normalized.token.surface = bare.as_str().into();
        }
    }
}

fn settle_linear_marks(tokens: &mut [NormalizedToken]) {
    drop_absorbed_commas(tokens);
    let aspect_sites = teiru_aspect::sites(tokens);
    let past_sites = teiru_aspect::past_sites(tokens);
    let link_sites = te_link::sites(tokens);
    let genitive_sites = genitive_particle::sites(tokens);
    let comma_sites = comma_modifier::sites(tokens);
    let de_sites = de_role::sites(tokens);
    let rareru_sites = rareru_ability::sites(tokens);
    let to_sites = to_role::sites(tokens);
    let nothing_to_mark = aspect_sites.is_empty()
        && past_sites.is_empty()
        && link_sites.is_empty()
        && genitive_sites.is_empty()
        && de_sites.is_empty()
        && comma_sites.is_empty()
        && rareru_sites.is_empty()
        && to_sites.is_empty();
    if nothing_to_mark {
        return;
    }
    let view: Vec<&Token> = tokens.iter().map(|normalized| &normalized.token).collect();
    let sentence = Sentence::new(&view);
    let reach = teiru_aspect::ScoreReach::ReadByMarks;
    let aspects = teiru_aspect::score_sites(&sentence, &view, &aspect_sites, reach);
    let completed_past = teiru_aspect::completed_past_sites(&sentence, &view, &past_sites);
    let links = te_link::score_sites(&sentence, &view, &link_sites);
    let genitives = genitive_particle::score_sites(&sentence, &view, &genitive_sites);
    let modifiers = comma_modifier::score_sites(&sentence, &view, &comma_sites);
    let roles = de_role::score_sites(&view, &de_sites);
    let readings = rareru_ability::score_sites(&sentence, &view, &rareru_sites);
    let to_roles = to_role::score_sites(&view, &to_sites);
    teiru_aspect::mark_sites(tokens, aspects);
    teiru_aspect::mark_completed_past(tokens, completed_past);
    de_role::mark_sites(tokens, roles);
    rareru_ability::mark_sites(tokens, readings);
    to_role::mark_sites(tokens, to_roles);
    te_link::mark_sites(tokens, links);
    genitive_particle::mark_sites(tokens, genitives);
    comma_modifier::mark_sites(tokens, modifiers);
}

fn finish_document(
    mut document: NormalizedDocument,
    dictionary: &Dictionary,
    line: &str,
    controls: &[ControlSpan],
    (records, quote_sites): (Vec<Rewrite>, QuoteSites),
) -> Result<NormalizedDocument, MecabError> {
    if !controls.is_empty() {
        document.collapse_controls(controls).map_err(MecabError::new)?;
        settle_runtime_values(&mut document.tokens, controls);
    }
    document.tokens = separated_loanword::join_separated_loanwords(
        std::mem::take(&mut document.tokens),
        dictionary,
    );
    document.tokens = korean_place::merge_korean_places(std::mem::take(&mut document.tokens), dictionary);
    document.tokens =
        proper_noun::merge_proper_nouns(std::mem::take(&mut document.tokens), dictionary, controls);
    document.tokens = korean_name::merge_korean_names(std::mem::take(&mut document.tokens));
    document.tokens = split_sahen_noun::rejoin(std::mem::take(&mut document.tokens), dictionary);
    katakana_headword::restore_own_headwords(&mut document.tokens);
    kana_renyou_noun::mark(&mut document.tokens);
    document.mark_control_hosts(controls);
    if !records.is_empty() {
        debug_assert!(
            crate::rewrite::punct_violations(line, &document.source, &records, &quote_sites).is_empty(),
            "input rewrite changed the punctuation count: {line}"
        );
        document.original = Some(Arc::from(line));
        document.rewrites = records;
        document.quote_sites = quote_sites;
    }
    document.tokens = merge_placeholder_runs(std::mem::take(&mut document.tokens));
    tatte_reading::settle(&mut document.tokens, &document.source);
    crate::hou_person::mark_person_hou(&mut document.tokens);
    object_potential::settle(&mut document.tokens, dictionary);
    repeated_potential::mark(&mut document.tokens);
    bracket_clause::mark(&mut document.tokens, &document.source);
    document.sense_predictions = crate::sense_choice::predict_document(&document.tokens);
    crate::gloss_choice::mark_choices(&mut document, dictionary);
    settle_linear_marks(&mut document.tokens);
    space_clause_end::mark(&mut document.tokens, &document.source);
    Ok(document)
}

fn analyze_once(
    analyzer: &MecabAnalyzer,
    text: &str,
    input: RewrittenInput,
    rank: usize,
) -> Result<CostedDocument, MecabError> {
    match input {
        RewrittenInput::Plain { constraints, known } => analyze_or_reuse(analyzer, text, &constraints, known, rank),
        RewrittenInput::Phrased { constraints, preliminary, adds_constraint, name_lemmas } => {
            if !adds_constraint && rank <= 1 {
                return Ok(preliminary);
            }
            let mut costed = analyzer.analyze_document_ranked(text, &constraints, rank.max(1))?;
            complete_phrased(&mut costed.document, &preliminary.document, &name_lemmas);
            Ok(costed)
        }
    }
}

fn plan_rewritten(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    text: &str,
    known: Option<CostedDocument>,
    extra: Vec<LatticeConstraint>,
) -> Result<RewrittenInput, MecabError> {
    let known = if extra.is_empty() { known } else { None };
    let mut youon = youon_constraints(text);
    youon.extend(extra);
    let (tilde, known) = tilde_boundaries(analyzer, text, &youon, known)?;
    let known = if tilde.is_empty() { known } else { None };
    youon.extend(tilde);
    let (tail, known) = long_vowel_tail_boundaries(analyzer, dictionary, text, &youon, known)?;
    let known = if tail.is_empty() { known } else { None };
    youon.extend(tail);
    let (honorific, known) =
        honorific_split_boundaries(analyzer, dictionary, text, &youon, known)?;
    youon.extend(honorific);
    let (stutter, known) = stutter_split_boundaries(analyzer, text, &youon, known)?;
    youon.extend(stutter);
    let (causative, known) = benefactive_causative_boundaries(analyzer, text, &youon, known)?;
    let known = if causative.is_empty() { known } else { None };
    youon.extend(causative);
    let (commands, known) = closing_command_readings(analyzer, text, &youon, known)?;
    let known = if commands.is_empty() { known } else { None };
    youon.extend(commands);
    let (fused, mut known) = fused_tail_boundaries(analyzer, text, &youon, known)?;
    youon.extend(fused);
    let surfaces = dictionary.pinned_phrases();
    if surfaces.is_empty() {
        return Ok(RewrittenInput::Plain { constraints: youon, known });
    }
    let keys = crate::nfkc::analysis_key_view(text);
    let occurrences = scan_pinned_phrase_occurrences(&keys, surfaces);
    let variants = scan_kana_name_variants(&keys, surfaces, &occurrences);
    if occurrences.is_empty() && variants.is_empty() {
        return Ok(RewrittenInput::Plain { constraints: youon, known });
    }

    let preliminary = match known.take() {
        Some(document) => document,
        None => analyzer.analyze_costed_with_constraints(text, &youon)?,
    };
    let youon_len = youon.len();
    let mut constraints = youon;
    for (start, end, kind) in occurrences {
        if fully_inside_longer_token(&preliminary.document, start, end)
            || kind == PinnedPhraseKind::Person
                && cuts_into_a_word(&preliminary.document, &keys, start..end)
        {
            continue;
        }
        push_pinned_span(&mut constraints, text, start..end, end, kind);
    }
    let mut name_lemmas = Vec::new();
    for variant in bounded_kana_name_variants(variants, &preliminary.document, text) {
        if fully_inside_longer_token(&preliminary.document, variant.start, variant.end) {
            continue;
        }
        push_pinned_span(
            &mut constraints,
            text,
            variant.start..variant.end,
            variant.stretch_end,
            PinnedPhraseKind::Person,
        );
        name_lemmas.push(variant.name_lemma());
    }
    let adds_constraint = constraints.len() != youon_len;
    Ok(RewrittenInput::Phrased { constraints, preliminary, adds_constraint, name_lemmas })
}

fn complete_phrased(
    document: &mut NormalizedDocument,
    preliminary: &NormalizedDocument,
    name_lemmas: &[PinnedNameLemma],
) {
    fill_phrase_kana(document, preliminary);
    for token in &mut document.tokens {
        if let Some(name) = name_lemmas.iter().find(|name| name.span == token.source_range) {
            token.token.lemma = name.lemma.clone();
        }
    }
}

fn fill_phrase_kana(document: &mut NormalizedDocument, preliminary: &NormalizedDocument) {
    for token in &mut document.tokens {
        if !token.token.kana.is_empty() || !token.token.is(pos::NOUN_PROPER) {
            continue;
        }
        let range = token.source_range.clone();
        let parts: Vec<&str> = preliminary
            .tokens
            .iter()
            .filter(|part| part.source_range.start >= range.start && part.source_range.end <= range.end)
            .map(|part| part.token.kana.as_ref())
            .collect();
        if !parts.is_empty() && parts.iter().all(|kana| !kana.is_empty()) {
            token.token.kana = parts.concat().into();
        }
    }
}

fn analyze_or_reuse(
    analyzer: &MecabAnalyzer,
    text: &str,
    constraints: &[LatticeConstraint],
    known: Option<CostedDocument>,
    rank: usize,
) -> Result<CostedDocument, MecabError> {
    if rank > 1 {
        return analyzer.analyze_document_ranked(text, constraints, rank);
    }
    match known {
        Some(document) => Ok(document),
        None => analyzer.analyze_costed_with_constraints(text, constraints),
    }
}
