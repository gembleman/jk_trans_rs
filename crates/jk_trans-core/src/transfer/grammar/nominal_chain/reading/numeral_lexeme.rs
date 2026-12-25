use crate::transfer::lexicon::WordRole;
use jk_trans_text::kana_char::is_katakana_spelling;
use super::*;
use crate::transfer::bunsetsu::AcceptedPrefix;
use crate::transfer::carry_log::{self, CarryStage};
use crate::table_schema::APPROXIMATE_PAIR;
use super::numeral::myriad_units;
use crate::transfer::lexicon::{
    PLACEHOLDER_ZERO, is_kanji_numeral_char, is_numeral_char, kanji_place_value,
};

const THING_NOUN_LEMMA: &str = "物";
const TIMES_OR_DEGREES_COUNTER: &str = "度";
const MAX_COUNTED_TIMES: u64 = 10;
const AGE_COUNTER: &str = "歳";
const EXCESS_READING: &str = "여";
const HONORED_PERSON_UNIT: &str = "분";
const KIND_CLASSIFIER: &str = "가지";

pub struct ApproximatePair {
    first_digit: u64,
    pub(super) native: &'static str,
    sino: &'static str,
}

pub type ApproximatePairs = crate::fast_hash::HashMap<&'static str, ApproximatePair>;

pub static APPROXIMATE_PAIRS: DataTable<ApproximatePairs> = DataTable::new(load_approximate_pairs);

fn load_approximate_pairs() -> Result<ApproximatePairs, String> {
    let mut pairs = ApproximatePairs::default();
    for row in data_table::load_rows(&APPROXIMATE_PAIR)? {
        let digits: Vec<_> = row.cell(0).chars().map(kanji_digit_value).collect();
        let [Some(first), Some(_)] = digits[..] else {
            return Err(row.cell_error(0, "must be two kanji numerals"));
        };
        let pair = ApproximatePair {
            first_digit: u64::from(first),
            native: row.cell(1),
            sino: row.cell(2),
        };
        if pairs.insert(row.cell(0), pair).is_some() {
            return Err(row.cell_error(0, "an earlier row has the same pair"));
        }
    }
    Ok(pairs)
}

const PAIR_KEY_CHARS: usize = 2;
const MAX_PAIR_SPAN_TOKENS: usize = 7;
const PAIR_COMMA: char = '、';
const MYRIAD: u64 = 10_000;
const NATIVE_TENS_LIMIT: u64 = 100;

struct PairSpan {
    base: u64,
    pair: &'static ApproximatePair,
    place: Option<char>,
    len: usize,
    comma_split: bool,
}

fn split_pair_place(text: &str) -> Option<(&'static ApproximatePair, Option<char>)> {
    let key_end = text.char_indices().nth(PAIR_KEY_CHARS).map_or(text.len(), |(index, _)| index);
    let (key, rest) = text.split_at(key_end);
    let pair = APPROXIMATE_PAIRS.get().get(key)?;
    let mut rest_chars = rest.chars();
    match (rest_chars.next(), rest_chars.next()) {
        (None, _) => Some((pair, None)),
        (Some(place), None) if is_kanji_place_char(place) => Some((pair, Some(place))),
        _ => None,
    }
}

fn pair_digits_start(text: &str) -> usize {
    let Some((at, first)) = text.char_indices().find(|&(_, c)| !is_kanji_place_char(c)) else {
        return text.len();
    };
    let multiplies_place =
        text[at + first.len_utf8()..].chars().next().is_some_and(is_kanji_place_char);
    if multiplies_place {
        let place_end = at + text[at..].chars().take(PAIR_KEY_CHARS).map(char::len_utf8).sum::<usize>();
        place_end + pair_digits_start(&text[place_end..])
    } else {
        at
    }
}

fn pair_base_value(text: &str) -> Option<u64> {
    if text.is_empty() { Some(0) } else { kanji_numeral_value(text) }
}

fn approximate_pair_at(tokens: &[Token], offset: usize) -> Option<PairSpan> {
    let mut text = String::new();
    let mut found = None;
    let mut comma_split = false;
    for (index, token) in tokens[offset..].iter().take(MAX_PAIR_SPAN_TOKENS).enumerate() {
        let digits_start = pair_digits_start(&text);
        if text[digits_start..].chars().count() == 1 && token.is_surface(pos::COMMA, "、") {
            comma_split = true;
            continue;
        }
        if !token.is(pos::NOUN_NUMERAL) {
            break;
        }
        comma_split |= token.surface.contains(PAIR_COMMA);
        text.extend(token.surface.chars().filter(|&c| c != PAIR_COMMA));
        let (base, digits) = text.split_at(pair_digits_start(&text));
        if let Some((pair, place)) = split_pair_place(digits)
            && let Some(base) = pair_base_value(base)
        {
            found = Some(PairSpan { base, pair, place, len: index + 1, comma_split });
        }
    }
    found
}

fn pair_sino_reading(approximate: &PairSpan) -> Option<String> {
    let mut reading = match approximate.base {
        0 => String::new(),
        base if base % MYRIAD == 0 => format!("{} ", sino_numeral_reading(base)),
        base => sino_numeral_reading(base),
    };
    reading.push_str(approximate.pair.sino);
    if let Some(place) = approximate.place {
        let mut buffer = [0; 4];
        reading.push_str(&sino_word_syllables(place.encode_utf8(&mut buffer))?);
    }
    Some(reading)
}

fn pair_first_value(approximate: &PairSpan, counter: &Token) -> u64 {
    if counter_key(counter) == AGE_COUNTER {
        approximate.pair.first_digit
    } else {
        approximate.base + approximate.pair.first_digit
    }
}

fn pair_native_reading(approximate: &PairSpan) -> Option<String> {
    let native = approximate.pair.native;
    match approximate.base {
        _ if approximate.place.is_some() => None,
        0 => Some(native.to_owned()),
        base if base < NATIVE_TENS_LIMIT => {
            let tens = NUMERAL_VALUES.get().native_tens(base / 10);
            Some(format!("{tens}{native}"))
        }
        _ => None,
    }
}

pub struct NumeralLexeme {
    pub korean: String,
    pub len: usize,
    pub rule_id: &'static str,
    pub unknown: bool,
    pub kind: WordKind,
}

impl NumeralLexeme {
    pub(super) fn plain(korean: String, len: usize, rule_id: &'static str) -> Self {
        Self { korean, len, rule_id, unknown: false, kind: WordKind::Plain }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CounterSurface {
    Written,
    Substituted,
}

pub(super) fn arabic_digit_run(tokens: &[Token], offset: usize) -> (String, usize) {
    let mut run_end = offset;
    let mut number_text = String::new();
    loop {
        match tokens.get(run_end) {
            Some(candidate) if is_arabic_digit_token(candidate) => {
                number_text.push_str(&candidate.surface);
                run_end += 1;
            }
            Some(candidate)
                if is_number_separator_symbol(candidate)
                    && tokens
                        .get(run_end + 1)
                        .is_some_and(is_arabic_digit_token) =>
            {
                number_text.push_str(&candidate.surface);
                run_end += 1;
            }
            _ => break,
        }
    }
    (number_text, run_end - offset)
}

fn arabic_numeral_lexeme(dictionary: &Dictionary, tokens: &[Token], offset: usize) -> NumeralLexeme {
    let (number_text, run_len) = arabic_digit_run(tokens, offset);
    arabic_amount_lexeme(dictionary, tokens, offset..offset + run_len, number_text)
}

const NATIVE_COUNT_LEMMA: &str = "固有数";
const KANJI_COUNTS_FROM_ONE: &str = "一二三四五六七八九十";

fn marked_native_count_lexeme(tokens: &[Token], offset: usize) -> Option<NumeralLexeme> {
    let number = &tokens[offset];
    if number.lemma.as_ref() != NATIVE_COUNT_LEMMA || !starts_numeral_run(tokens, offset) {
        return None;
    }
    let counter = tokens.get(offset + 1).filter(|next| is_counter_pos(next))?;
    let index = number.surface.parse::<usize>().ok()?.checked_sub(1)?;
    let kanji = KANJI_COUNTS_FROM_ONE.chars().nth(index)?.to_string();
    let adnominal = native_numeral_adnominal(&kanji)?;
    let unit = match counter_key(counter) {
        NATIVE_COUNTER_TSU => OBJECT_COUNTER,
        lemma => native_numeral_counter(lemma)?,
    };
    Some(NumeralLexeme::plain(format!("{adnominal} {unit}"), 2, "lex.native_numeral"))
}

fn arabic_amount_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    number_span: std::ops::Range<usize>,
    number_text: String,
) -> NumeralLexeme {
    let mut run_end = number_span.end;
    let (korean, rule_id, unknown) = match tokens.get(run_end) {
        Some(counter) if is_counter_pos(counter) => {
            let (counter_text, unk) =
                translate_numeral_counter(dictionary, counter, tokens.get(run_end + 1));
            run_end += 1;
            (format!("{number_text}{counter_text}"), "lex.counter", unk)
        }
        _ => (number_text, "lex.number", false),
    };
    NumeralLexeme {
        korean,
        len: run_end - number_span.start,
        rule_id,
        unknown,
        kind: WordKind::Plain,
    }
}

const MIN_POSITIONAL_DIGITS: usize = 2;
const MIN_ZEROLESS_POSITIONAL_DIGITS: usize = 3;

fn positional_digit(c: char) -> Option<u32> {
    c.to_digit(10).or_else(|| kanji_digit_value(c))
}

fn positional_digit_text(token: &Token) -> Option<String> {
    if !token.is(pos::NOUN_NUMERAL) {
        return None;
    }
    token
        .surface
        .chars()
        .map(|c| positional_digit(c).and_then(|digit| char::from_digit(digit, 10)))
        .collect()
}

fn positional_digit_run(tokens: &[Token], offset: usize) -> (String, usize) {
    let mut digits = String::new();
    let mut run_end = offset;
    while let Some(text) = tokens.get(run_end).and_then(positional_digit_text) {
        digits.push_str(&text);
        run_end += 1;
    }
    (digits, run_end)
}

fn is_zero_marked(digits: &str) -> bool {
    digits.chars().count() >= MIN_POSITIONAL_DIGITS && digits.contains('0')
}

fn myriad_group(tokens: &[Token], offset: usize) -> Option<(u64, usize, GroupDigits)> {
    let (digits, run_end) = positional_digit_run(tokens, offset);
    if is_zero_marked(&digits) {
        let value = digits.parse().ok()?;
        return Some((value, run_end - offset, GroupDigits::Positional));
    }
    kanji_numeral_run(tokens, offset).map(|(value, run_len)| (value, run_len, GroupDigits::Sino))
}

pub fn kanji_number_run(tokens: &[Token], offset: usize) -> Option<(u64, usize)> {
    myriad_group(tokens, offset).map(|(value, run_len, _)| (value, run_len))
}

fn positional_numeral_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    if !starts_numeral_run(tokens, offset) {
        return None;
    }
    let (digits, run_end) = positional_digit_run(tokens, offset);
    let next = tokens.get(run_end);
    let counted_zeroless = digits.chars().count() >= MIN_ZEROLESS_POSITIONAL_DIGITS
        && next.is_some_and(is_counter_word);
    let positional = is_zero_marked(&digits) || counted_zeroless;
    let continues_numeral = next.is_some_and(|next| next.is(pos::NOUN_NUMERAL));
    let names_person = next.is_some_and(is_name_honorific);
    let is_headword = || digit_run_is_headword(dictionary, tokens, offset..run_end);
    (positional && !continues_numeral && !names_person && !is_headword()).then(|| {
        let number_text = placeholder_zero_text(&tokens[offset..run_end]).unwrap_or(digits);
        arabic_amount_lexeme(dictionary, tokens, offset..run_end, number_text)
    })
}

fn placeholder_zero_text(run: &[Token]) -> Option<String> {
    let is_placeholder = |token: &Token| token.surface.chars().all(|c| c == PLACEHOLDER_ZERO);
    let marks: usize = run.iter().map(|token| token.surface.chars().count()).sum();
    (marks >= 2 && run.iter().all(is_placeholder)).then(|| run.iter().map(|token| token.surface.as_ref()).collect())
}

fn digit_run_is_headword(
    dictionary: &Dictionary,
    tokens: &[Token],
    std::ops::Range { start, end }: std::ops::Range<usize>,
) -> bool {
    let counted_end = tokens
        .get(end)
        .filter(|next| is_counter_pos(next))
        .map_or(end, |_| end + 1);
    [end, counted_end]
        .into_iter()
        .any(|span_end| lookup_compound_entry(dictionary, &tokens[start..span_end], WordRole::Open).is_some())
}

pub(super) fn starts_numeral_run(tokens: &[Token], offset: usize) -> bool {
    offset == 0 || !tokens[offset - 1].is(pos::NOUN_NUMERAL)
}

fn is_approximate_head(key: &str) -> bool {
    reading_value(key).is_some_and(|value| value.adnominal.is_some() && value.cardinal.is_none())
}

pub(super) fn is_interrogative_numeral(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL)
        && (semantic_class::has_sym(token.lemma.sym(), SemClass::WhatCountWord)
            || is_approximate_head(token.lemma.as_ref()))
}

pub(super) fn starts_numeral_key(tokens: &[Token], offset: usize) -> bool {
    starts_numeral_run(tokens, offset) || tokens.get(offset).is_some_and(is_interrogative_numeral)
}

fn follows_wari(tokens: &[Token], offset: usize) -> bool {
    offset != 0 && tokens[offset - 1].lemma_base() == "割"
}

const MIN_KANJI_NUMERAL_RUN_TOKENS: usize = 2;

fn kanji_run_counter_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    if !starts_numeral_run(tokens, offset) || follows_wari(tokens, offset) {
        return None;
    }
    let (value, run_len) = kanji_numeral_run(tokens, offset)?;
    let counter_index = offset + run_len;
    let counter = tokens.get(counter_index).filter(|counter| is_counter_pos(counter))?;
    if let Some(counter_reading) = kanji_counter_reading(dictionary, tokens, counter_index, value) {
        let len = run_len + counter_reading.len;
        return Some(NumeralLexeme::plain(counter_reading.korean, len, counter_reading.rule_id));
    }
    if is_katakana_spelling(counter.lemma_base()) {
        let amount = arabic_myriad_text(value);
        return Some(counted_lexeme(
            dictionary,
            tokens,
            offset,
            counter_index,
            &amount,
            "lex.counter",
        ));
    }
    (run_len >= MIN_KANJI_NUMERAL_RUN_TOKENS && is_kanji_word(&counter.surface)).then(|| {
        let number = sino_numeral_reading(value);
        counted_lexeme(dictionary, tokens, offset, counter_index, &number, "lex.counter")
    })
}

fn arabic_myriad_run(tokens: &[Token], offset: usize) -> Option<(u64, usize)> {
    let mut value = 0u64;
    let mut end = offset;
    let mut smallest_unit = u64::MAX;
    while let Some((count, run_len, digits)) = myriad_group(tokens, end)
        && let Some(unit) =
            tokens.get(end + run_len).and_then(|token| arabic_amount_unit_value(token, digits))
        && unit < smallest_unit
    {
        value = value.checked_add(count.checked_mul(unit)?)?;
        smallest_unit = unit;
        end += run_len + 1;
    }
    if end == offset {
        return None;
    }
    if let Some((rest, run_len, _)) = myriad_group(tokens, end)
        && rest < smallest_unit
    {
        value = value.checked_add(rest)?;
        end += run_len;
    }
    Some((value, end - offset))
}

fn myriad_amount_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    if !starts_numeral_run(tokens, offset) {
        return None;
    }
    let (value, run_len) = arabic_myriad_run(tokens, offset)?;
    let amount = arabic_myriad_text(value);
    let counter_index = offset + run_len;
    if !tokens.get(counter_index).is_some_and(is_counter_pos) {
        return Some(NumeralLexeme::plain(amount, run_len, "lex.counter"));
    }
    Some(counted_lexeme(dictionary, tokens, offset, counter_index, &amount, "lex.counter"))
}

const COUNT_DETERMINER: &str = "몇";
pub(super) const DAY_COUNTER_READING: &str = "일";
pub(super) const DAY_COUNT_WORD: &str = "며칠";

pub(super) fn count_determiner_spaced(span: &[Token], korean: &str) -> Option<String> {
    let [numeral, counter, ..] = span else {
        return None;
    };
    if !is_interrogative_numeral(numeral) || !is_counted_after(numeral, counter) {
        return None;
    }
    let after_determiner = korean.strip_prefix(COUNT_DETERMINER)?;
    let unit = after_determiner.trim_start();
    if unit.is_empty() || unit.starts_with(COUNT_DETERMINER) {
        return None;
    }
    if let Some(after_day) = unit.strip_prefix(DAY_COUNTER_READING) {
        return Some(format!("{DAY_COUNT_WORD}{after_day}"));
    }
    (unit.len() == after_determiner.len()).then(|| format!("{COUNT_DETERMINER} {unit}"))
}

fn is_counted_after(numeral: &Token, counter: &Token) -> bool {
    is_counter_pos(counter)
        || (numeral.is_lemma(pos::NOUN_NUMERAL, "何")
            && (counter.is(pos::SUFFIX_NOMINAL_SURU_CAPABLE)
                || semantic_class::has_exact_lemma(counter, SemClass::CountedUnitNoun)))
}

fn interrogative_counter_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
    counter_surface: CounterSurface,
    carried: Option<&AcceptedPrefix>,
) -> Option<NumeralLexeme> {
    let token = &tokens[offset];
    if is_interrogative_numeral(token)
        && let Some(counter) = tokens.get(offset + 1).filter(|t| is_counted_after(token, t))
        && (token.is_lemma(pos::NOUN_NUMERAL, "何")
            || counter.lemma.as_ref() == "人"
            || !counter.is(pos::SUFFIX_NOMINAL_GENERAL))
    {
        if counter.lemma.as_ref() == "人" {
            return Some(NumeralLexeme::plain("몇 명".to_owned(), 2, "lex.counter"));
        }
        let span = &tokens[offset..offset + 2];
        if counter_surface == CounterSurface::Written {
            let found = carry_log::lookup_once(
                CarryStage::CounterSpan,
                carried,
                dictionary,
                span.len(),
                || lookup_compound_entry(dictionary, span, WordRole::Open),
            );
            if let Some(entry) = found {
                let korean = count_determiner_spaced(span, entry.korean)
                    .unwrap_or_else(|| entry.korean.to_owned());
                return Some(NumeralLexeme::plain(korean, 2, "lex.counter"));
            }
        }
        let (counter_text, unknown) = match native_numeral_counter(counter_key(counter)) {
            Some(text) => (text.to_string(), false),
            None => translate_counter(dictionary, counter),
        };
        return Some(NumeralLexeme {
            korean: format!("몇 {counter_text}"),
            len: 2,
            rule_id: "lex.counter",
            unknown,
            kind: WordKind::Plain,
        });
    }
    None
}

fn native_numeral_lexeme(tokens: &[Token], offset: usize) -> Option<NumeralLexeme> {
    let token = &tokens[offset];
    let native_match = starts_numeral_run(tokens, offset)
        .then(|| tokens.get(offset + 1))
        .flatten()
        .filter(|_| is_native_numeral_counter_at(tokens, offset + 1))
        .and_then(|counter| {
            let lemma = counter_key(counter);
            if lemma == "つ" {
                native_numeral_cardinal(token.surface.as_ref())
                    .map(|cardinal| cardinal.to_string())
            } else {
                let adnominal = native_numeral_adnominal(token.surface.as_ref())?;
                let counter_text =
                    call_counter(offset.checked_sub(1).map(|index| &tokens[index]), lemma)
                        .or_else(|| native_numeral_counter(lemma))?;
                Some(format!("{adnominal} {counter_text}"))
            }
        });
    native_match.map(|korean| NumeralLexeme::plain(korean, 2, "lex.native_numeral"))
}

fn is_native_numeral_counter_at(tokens: &[Token], counter_index: usize) -> bool {
    tokens.get(counter_index).is_some_and(|counter| {
        is_counter_pos(counter)
            && is_native_numeral_counter_lemma(counter_key(counter))
            && !is_compound_head_counter(tokens, counter_index)
    })
}

fn is_place_numeral_token(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL)
        && !token.surface.is_empty()
        && token.surface.chars().all(is_kanji_place_char)
}

fn approximate_head_reading(head: char) -> Option<String> {
    reading_value_of_char(head)?.adnominal.map(str::to_owned)
}

fn approximate_numeral_head(tokens: &[Token], offset: usize) -> Option<(String, usize)> {
    let token = tokens.get(offset)?;
    let what_count = semantic_class::has_sym(token.lemma.sym(), SemClass::WhatCountWord);
    let kana_what_count = what_count && token.surface.chars().all(crate::kana::is_kana_char);
    let written: &str = if kana_what_count { token.lemma.as_ref() } else { token.surface.as_ref() };
    let mut chars = written.chars();
    let head = chars.next().filter(|&c| !is_kanji_numeral_char(c))?;
    let places = chars.as_str();
    let counts = token.is(pos::NOUN_NUMERAL) || (places.is_empty() && what_count);
    let places_follow = tokens.get(offset + 1).is_some_and(is_place_numeral_token);
    if !counts || !places_follow || !places.chars().all(is_kanji_place_char) {
        return None;
    }
    let mut reading = approximate_head_reading(head)?;
    if !places.is_empty() {
        reading.push_str(&sino_word_syllables(places)?);
    }
    Some((reading, 1))
}

pub fn starts_approximate_numeral(tokens: &[Token], offset: usize) -> bool {
    starts_numeral_run(tokens, offset) && approximate_numeral_head(tokens, offset).is_some()
}

fn approximate_numeral_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    if !starts_numeral_run(tokens, offset) {
        return None;
    }
    let (mut number, head_len) = approximate_numeral_head(tokens, offset)?;
    let mut counter_index = offset + head_len;
    while let Some(place) = tokens.get(counter_index)
        && is_place_numeral_token(place)
    {
        number.push_str(&sino_word_syllables(&place.surface)?);
        counter_index += 1;
    }
    let run_len = counter_index - offset;
    if !tokens.get(counter_index).is_some_and(is_counter_pos) {
        return Some(NumeralLexeme::plain(number, run_len, "lex.number"));
    }
    Some(counted_lexeme(dictionary, tokens, offset, counter_index, &number, "lex.counter"))
}

fn approximate_pair_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    if !starts_numeral_run(tokens, offset) {
        return None;
    }
    let approximate = approximate_pair_at(tokens, offset)?;
    let counter_index = offset + approximate.len;
    let next = tokens.get(counter_index);
    if next.is_some_and(|token| token.is(pos::NOUN_NUMERAL)) {
        return None;
    }
    let next_counts = next.is_some_and(is_counter_pos);
    let bare_after_base = approximate.base > 0 && !next_counts && !follows_ordinal_prefix(tokens, offset);
    if approximate.comma_split
        && !bare_after_base
        && !counts_quantity(tokens, offset, counter_index)
    {
        return None;
    }
    let sino = pair_sino_reading(&approximate)?;
    let native = pair_native_reading(&approximate);
    let Some(counter) = next.filter(|token| is_counter_pos(token)) else {
        let counts_things = next.is_some_and(|token| token.is_lemma(pos::NOUN, THING_NOUN_LEMMA));
        if let Some(native) = native.as_ref().filter(|_| counts_things) {
            let text = format!("{native} {KIND_CLASSIFIER}");
            return Some(NumeralLexeme::plain(text, approximate.len + 1, "lex.native_numeral"));
        }
        let alone = native.unwrap_or(sino);
        return Some(NumeralLexeme::plain(alone, approximate.len, "lex.number"));
    };
    let following = tokens.get(counter_index + 1);
    if following.is_some_and(|token| token.surface.as_ref() == ORDINAL_ME_SURFACE) {
        return None;
    }
    let consumed = approximate.len + 1;
    if approximate.place.is_none()
        && approximate.base == 0
        && counter.lemma.as_ref() == DURATION_DAY_LEMMA
        && let Some(days) = native_day_pair(approximate.pair.first_digit)
    {
        return Some(NumeralLexeme::plain(days.to_owned(), consumed, "lex.counter"));
    }
    if let Some(native) = native
        && pair_reads_native(tokens, counter_index, pair_first_value(&approximate, counter))
    {
        let key = counter_key(counter);
        let counted_noun = token_before_numeral_run(tokens, counter_index);
        let (counter_text, unknown) =
            match call_counter(counted_noun, key).or_else(|| native_numeral_counter(key)) {
                Some(text) => (text.to_owned(), false),
                None => translate_numeral_counter(dictionary, counter, following),
            };
        let text = format!("{native} {counter_text}");
        return Some(NumeralLexeme {
            korean: text,
            len: consumed,
            rule_id: "lex.native_numeral",
            unknown,
            kind: WordKind::Plain,
        });
    }
    Some(counted_lexeme(dictionary, tokens, offset, counter_index, &sino, "lex.counter"))
}

fn follows_ordinal_prefix(tokens: &[Token], offset: usize) -> bool {
    offset.checked_sub(1).is_some_and(|at| is_ordinal_prefix(&tokens[at]))
}

fn names_label(token: &Token) -> bool {
    is_counter_pos(token)
        || semantic_class::has(counter_key(token), SemClass::ReadingLabelCounterLemma)
}

fn ordinal_list_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    if !follows_ordinal_prefix(tokens, offset) {
        return None;
    }
    let (text, run_len) = comma_numeral_text(tokens, offset);
    let values: Vec<String> = text
        .split(PAIR_COMMA)
        .map(|part| kanji_numeral_value(part).map(|value| value.to_string()))
        .collect::<Option<_>>()?;
    let counter_index = offset + run_len;
    let lists_labels = values.len() > 1 && tokens.get(counter_index).is_some_and(names_label);
    lists_labels.then(|| {
        counted_lexeme(dictionary, tokens, offset, counter_index, &values.join(", "), "lex.counter")
    })
}

fn is_excess_mark(token: &Token) -> bool {
    match token.surface.as_ref() {
        "数" => token.is(pos::NOUN_NUMERAL),
        "余" => token.is(pos::NOUN_NUMERAL) || token.is(pos::SUFFIX),
        _ => false,
    }
}

fn counted_base(tokens: &[Token], offset: usize) -> Option<(String, usize)> {
    if tokens.get(offset).is_some_and(is_arabic_digit_token) {
        let (digits, run_len) = arabic_digit_run(tokens, offset);
        return (digits.ends_with('0') && !digits.starts_with('0')).then_some((digits, run_len));
    }
    let (value, run_len) = kanji_numeral_run(tokens, offset)?;
    (value > 0 && value % 10 == 0).then(|| (sino_numeral_reading(value), run_len))
}

fn excess_numeral_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    if !starts_numeral_run(tokens, offset) {
        return None;
    }
    let (base, base_len) = counted_base(tokens, offset)?;
    let mark_index = offset + base_len;
    tokens.get(mark_index).filter(|token| is_excess_mark(token))?;
    let mut number = format!("{base}{EXCESS_READING}");
    let mut counter_index = mark_index + 1;
    while let Some(place) = tokens.get(counter_index).filter(|token| is_place_numeral_token(token)) {
        number.push_str(&sino_word_syllables(&place.surface)?);
        counter_index += 1;
    }
    let next = tokens.get(counter_index);
    if next.is_some_and(|token| token.is(pos::NOUN_NUMERAL)) {
        return None;
    }
    if !next.is_some_and(is_counter_pos) {
        return Some(NumeralLexeme::plain(number, counter_index - offset, "lex.number"));
    }
    Some(counted_lexeme(dictionary, tokens, offset, counter_index, &number, "lex.counter"))
}

fn counts_quantity(tokens: &[Token], offset: usize, counter_index: usize) -> bool {
    let ordinal = follows_ordinal_prefix(tokens, offset);
    let Some(counted) = tokens.get(counter_index) else {
        return false;
    };
    let labels = semantic_class::has(counter_key(counted), SemClass::ReadingLabelCounterLemma);
    let counts = is_counter_pos(counted) || counted.is_lemma(pos::NOUN, THING_NOUN_LEMMA);
    !ordinal && !labels && counts
}

fn pair_reads_native(tokens: &[Token], counter_index: usize, first_value: u64) -> bool {
    if counts_people(&tokens[counter_index], tokens.get(counter_index + 1)) {
        return true;
    }
    match dictionary_free_kanji_counter_reading(tokens, counter_index, first_value) {
        Some(KanjiCounterReading::Read(reading)) => reading.rule_id == "lex.native_numeral",
        Some(KanjiCounterReading::OrdinalMeUnitLookup) => false,
        None => {
            let measures_degrees = first_value > MAX_COUNTED_TIMES
                && counter_key(&tokens[counter_index]) == TIMES_OR_DEGREES_COUNTER;
            !measures_degrees && is_native_numeral_counter_at(tokens, counter_index)
        }
    }
}

fn kanji_numeral_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
    counter_surface: CounterSurface,
    carried: Option<&AcceptedPrefix>,
) -> NumeralLexeme {
    let token = &tokens[offset];
    if let Some(lexeme) = positional_numeral_lexeme(dictionary, tokens, offset) {
        return lexeme;
    }
    if starts_numeral_run(tokens, offset)
        && !follows_wari(tokens, offset)
        && let Some(lexeme) = comma_numeral_lexeme(dictionary, tokens, offset)
    {
        return lexeme;
    }
    if starts_numeral_run(tokens, offset) && is_whole_day_pair(tokens, offset) {
        return NumeralLexeme::plain("하루 종일".to_owned(), 2, "lex.counter");
    }
    if let Some(lexeme) = night_span_lexeme(tokens, offset) {
        return lexeme;
    }
    if let Some(lexeme) = kanji_run_counter_lexeme(dictionary, tokens, offset) {
        return lexeme;
    }
    if let Some(lexeme) = myriad_amount_lexeme(dictionary, tokens, offset) {
        return lexeme;
    }
    if let Some(lexeme) = sino_run_lexeme(dictionary, tokens, offset) {
        return lexeme;
    }
    let is_run_continuation = tokens
        .get(offset + 1)
        .is_some_and(|next| next.is(pos::NOUN_NUMERAL));
    if is_run_continuation {
        let word = default_word(dictionary, token);
        return NumeralLexeme {
            korean: word.korean,
            len: 1,
            rule_id: word.rule_id,
            unknown: word.unknown,
            kind: word.kind,
        };
    }
    if let Some(lexeme) =
        interrogative_counter_lexeme(dictionary, tokens, offset, counter_surface, carried)
    {
        return lexeme;
    }
    if let Some(lexeme) = native_numeral_lexeme(tokens, offset) {
        return lexeme;
    }
    with_counter_after(dictionary, tokens, offset, 1, default_word(dictionary, token))
}

fn sino_run_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    if !starts_numeral_run(tokens, offset) || follows_wari(tokens, offset) {
        return None;
    }
    let (value, run_len) = kanji_numeral_run(tokens, offset)?;
    let run_continues = tokens
        .get(offset + run_len)
        .is_some_and(|next| next.is(pos::NOUN_NUMERAL));
    if run_len < MIN_KANJI_NUMERAL_RUN_TOKENS || run_continues {
        return None;
    }
    let number = NominalWord::plain(sino_numeral_reading(value), "lex.number");
    Some(with_counter_after(dictionary, tokens, offset, run_len, number))
}

fn with_counter_after(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
    numeral_len: usize,
    mut word: NominalWord,
) -> NumeralLexeme {
    let counter_index = offset + numeral_len;
    let mut consumed = numeral_len;
    if tokens.get(counter_index).is_some_and(is_counter_pos) {
        let (suffix, unknown) =
            counter_unit_suffix(dictionary, tokens, offset, counter_index, &word.korean);
        word.push_text(&suffix);
        word.unknown = word.unknown || unknown;
        consumed += 1;
    }
    NumeralLexeme {
        korean: word.korean,
        len: consumed,
        rule_id: word.rule_id,
        unknown: word.unknown,
        kind: word.kind,
    }
}

pub fn match_numeral_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    match_numeral_lexeme_carried(dictionary, tokens, offset, None)
}

pub fn match_numeral_lexeme_carried(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
    carried: Option<&AcceptedPrefix>,
) -> Option<NumeralLexeme> {
    if let Some(lexeme) = person_count_word_lexeme(tokens, offset) {
        return Some(lexeme);
    }
    let lexeme =
        numeral_lexeme_at(dictionary, tokens, offset, CounterSurface::Written, carried)?;
    if let Some(merged) = person_honorific_count(tokens, offset, &lexeme.korean, lexeme.len) {
        return Some(NumeralLexeme { korean: merged, len: lexeme.len + 1, ..lexeme });
    }
    Some(match honored_person_count(tokens, offset, &lexeme) {
        Some(korean) => NumeralLexeme { korean, ..lexeme },
        None => lexeme,
    })
}

pub fn with_ordinal_me(tokens: &[Token], offset: usize, lexeme: NumeralLexeme) -> NumeralLexeme {
    let end = offset + lexeme.len;
    let counted = !lexeme.unknown
        && !lexeme.korean.ends_with(ORDINAL_ME_KOREAN)
        && tokens.get(end - 1).is_some_and(is_counter_pos)
        && tokens
            .get(end)
            .is_some_and(|me| me.is(pos::SUFFIX) && me.surface.as_ref() == ORDINAL_ME_SURFACE);
    if !counted {
        return lexeme;
    }
    let korean = format!("{}{ORDINAL_ME_KOREAN}", lexeme.korean);
    NumeralLexeme { korean, len: lexeme.len + 1, ..lexeme }
}

fn honored_person_count(tokens: &[Token], offset: usize, lexeme: &NumeralLexeme) -> Option<String> {
    tokens.get(offset.checked_sub(1)?).filter(|prefix| prefix.is_go_prefix())?;
    tokens.get(offset).filter(|first| !first.surface.chars().any(|character| character.is_ascii_digit()))?;
    tokens.get(offset + lexeme.len - 1).filter(|token| token.lemma_base() == "人")?;
    let numeral = lexeme.korean.strip_suffix(PERSON_COUNTER_UNIT)?;
    Some(format!("{numeral}{HONORED_PERSON_UNIT}"))
}

fn person_honorific_at(tokens: &[Token], index: usize) -> Option<&'static str> {
    let suffix = tokens.get(index).filter(|token| token.is(pos::SUFFIX))?;
    reading_value(suffix.lemma_base())?.person_honorific
}

const PERSON_COUNT_WORD_TOKENS: usize = 2;

fn person_count_word_numeral(token: &Token) -> Option<&'static str> {
    if !token.is(pos::NOUN) {
        return None;
    }
    let mut characters = token.lemma_base_untagged().chars();
    let (numeral, counter) = (characters.next()?, characters.next()?);
    let counts_people =
        reading_value_of_char(counter)?.native_counter == Some(PERSON_COUNTER_UNIT);
    if characters.next().is_some() || !counts_people {
        return None;
    }
    reading_value_of_char(numeral)?.adnominal
}

fn person_count_word(tokens: &[Token], offset: usize) -> Option<(&'static str, &'static str)> {
    let numeral = person_count_word_numeral(tokens.get(offset)?)?;
    Some((numeral, person_honorific_at(tokens, offset + 1)?))
}

pub fn starts_person_count_word(tokens: &[Token], offset: usize) -> bool {
    person_count_word(tokens, offset).is_some()
}

fn person_count_word_lexeme(tokens: &[Token], offset: usize) -> Option<NumeralLexeme> {
    let (numeral, honorific) = person_count_word(tokens, offset)?;
    Some(NumeralLexeme::plain(
        format!("{numeral} {honorific}"),
        PERSON_COUNT_WORD_TOKENS,
        "lex.counter",
    ))
}

fn person_honorific_count(
    tokens: &[Token],
    offset: usize,
    korean: &str,
    consumed: usize,
) -> Option<String> {
    let counter = tokens
        .get((offset + consumed).checked_sub(1)?)
        .filter(|token| is_counter_pos(token) && is_person_counter(token))?;
    let honorific = person_honorific_at(tokens, offset + consumed)?;
    let key = counter_key(counter);
    let numeral = [native_numeral_counter(key), counter_table(key)]
        .into_iter()
        .flatten()
        .find_map(|unit| korean.strip_suffix(unit))?;
    Some(format!("{numeral}{honorific}"))
}

fn numeral_run(tokens: &[Token], offset: usize) -> &[Token] {
    let len = tokens[offset..].iter().take_while(|token| token.is(pos::NOUN_NUMERAL)).count();
    &tokens[offset..offset + len]
}

fn is_real_digit(c: char) -> bool {
    c.is_ascii_digit() || kanji_digit_value(c).is_some_and(|digit| digit != 0)
}

fn placeholder_run_char(c: char) -> Option<String> {
    if c == PLACEHOLDER_ZERO {
        return Some(c.to_string());
    }
    myriad_units()
        .iter()
        .find(|unit| Some(unit.value) == kanji_place_value(c))
        .map(|unit| unit.korean.to_owned())
}

fn placeholder_myriad_run(tokens: &[Token], offset: usize) -> Option<(String, usize)> {
    let run = numeral_run(tokens, offset);
    let chars: Vec<char> = run.iter().flat_map(|token| token.surface.chars()).collect();
    let has_unit = chars.iter().any(|&c| kanji_place_value(c).is_some());
    if !has_unit
        || !chars.contains(&PLACEHOLDER_ZERO)
        || !chars.iter().all(|&c| is_numeral_char(c))
        || chars.iter().any(|&c| is_real_digit(c))
    {
        return None;
    }
    let text = chars.into_iter().map(placeholder_run_char).collect::<Option<String>>()?;
    Some((text, run.len()))
}

fn placeholder_myriad_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    let (amount, run_len) = placeholder_myriad_run(tokens, offset)?;
    let counter_index = offset + run_len;
    if !tokens.get(counter_index).is_some_and(is_counter_pos) {
        return Some(NumeralLexeme::plain(amount, run_len, "lex.counter"));
    }
    Some(counted_lexeme(dictionary, tokens, offset, counter_index, &amount, "lex.counter"))
}

fn numeral_run_has_placeholder_zero(tokens: &[Token], offset: usize) -> bool {
    numeral_run(tokens, offset).iter().any(|token| token.surface.contains(PLACEHOLDER_ZERO))
}

pub(super) fn numeral_lexeme_at(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
    counter_surface: CounterSurface,
    carried: Option<&AcceptedPrefix>,
) -> Option<NumeralLexeme> {
    let token = tokens.get(offset)?;

    if starts_numeral_run(tokens, offset)
        && let Some(lexeme) = placeholder_myriad_lexeme(dictionary, tokens, offset)
    {
        return Some(lexeme);
    }
    if let Some(lexeme) = ordinal_list_lexeme(dictionary, tokens, offset)
        .or_else(|| excess_numeral_lexeme(dictionary, tokens, offset))
    {
        return Some(lexeme);
    }
    if is_arabic_digit_token(token) && !numeral_run_has_placeholder_zero(tokens, offset) {
        return Some(
            night_span_lexeme(tokens, offset)
                .or_else(|| marked_native_count_lexeme(tokens, offset))
                .unwrap_or_else(|| arabic_numeral_lexeme(dictionary, tokens, offset)),
        );
    }
    if let Some(lexeme) = approximate_numeral_lexeme(dictionary, tokens, offset) {
        return Some(lexeme);
    }
    if let Some(lexeme) = approximate_pair_lexeme(dictionary, tokens, offset) {
        return Some(lexeme);
    }
    if token.is(pos::NOUN_NUMERAL) {
        return Some(kanji_numeral_lexeme(dictionary, tokens, offset, counter_surface, carried));
    }
    None
}

pub(super) fn is_counted_night_span(span: &[Token]) -> bool {
    night_span_head_text(span, 0).is_some_and(|(_, run_len)| {
        run_len + 1 == span.len() && is_night_noun(&span[run_len])
    })
}
