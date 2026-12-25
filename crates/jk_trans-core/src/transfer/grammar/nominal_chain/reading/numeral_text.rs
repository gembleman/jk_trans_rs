use jk_trans_text::kana_char::is_katakana_spelling;
use super::*;
use crate::data_table::Row;
use crate::table_schema::READING_VALUE;
use crate::transfer::lexicon::kanji_place_value;
use super::numeral::{MyriadUnit, myriad_units};

pub type ReadingValues = crate::fast_hash::HashMap<&'static str, ReadingValue>;

pub struct ReadingValue {
    pub(super) counter: Option<&'static str>,
    pub(super) native_counter: Option<&'static str>,
    pub(super) adnominal: Option<&'static str>,
    pub(super) cardinal: Option<&'static str>,
    pub(super) name_hanja: Option<&'static str>,
    pub(super) word_hanja: Option<&'static str>,
    pub(super) honorific: Option<&'static str>,
    pub(super) person_honorific: Option<&'static str>,
}

pub static READING_VALUES: DataTable<ReadingValues> = DataTable::new(load_reading_values);

fn load_reading_values() -> Result<ReadingValues, String> {
    let mut values = ReadingValues::default();
    for row in data_table::load_rows(&READING_VALUE)? {
        if values.insert(row.cell(0), reading_value_of(&row)).is_some() {
            return Err(row.cell_error(0, "an earlier row has the same Japanese key"));
        }
    }
    Ok(values)
}

fn reading_value_of(row: &Row<'static>) -> ReadingValue {
    let cell = |index: usize| Some(row.cell(index)).filter(|text| !text.is_empty());
    ReadingValue {
        counter: cell(1),
        native_counter: cell(2),
        adnominal: cell(3),
        cardinal: cell(4),
        name_hanja: cell(5),
        word_hanja: cell(6),
        honorific: cell(7),
        person_honorific: row.optional(8).filter(|text| !text.is_empty()),
    }
}

pub(super) fn reading_value(key: &str) -> Option<&'static ReadingValue> {
    READING_VALUES.get().get(key)
}

pub(super) fn reading_value_of_char(c: char) -> Option<&'static ReadingValue> {
    let mut buffer = [0; 4];
    reading_value(c.encode_utf8(&mut buffer))
}

pub(super) const NATIVE_COUNTER_TSU: &str = "つ";
pub(super) const OBJECT_COUNTER: &str = "개";
const NATIVE_ONE_SURFACE: &str = "一";

pub fn counted_object_numeral(content: &[Token], distributive: bool) -> Option<String> {
    let [numeral, counter] = content else {
        return None;
    };
    if !numeral.is(pos::NOUN_NUMERAL)
        || counter.lemma.as_ref() != "つ"
        || (numeral.surface.as_ref() == NATIVE_ONE_SURFACE && !distributive)
    {
        return None;
    }
    let adnominal = native_numeral_adnominal(numeral.surface.as_ref())?;
    Some(format!("{adnominal} {OBJECT_COUNTER}"))
}

pub fn native_numeral_adnominal(surface: &str) -> Option<&'static str> {
    reading_value(surface)?.adnominal
}

pub fn native_numeral_cardinal(surface: &str) -> Option<&'static str> {
    reading_value(surface)?.cardinal
}

pub fn kanji_numeral_run(tokens: &[Token], offset: usize) -> Option<(u64, usize)> {
    let mut end = offset;
    let mut text = String::new();
    while let Some(spelling) = sino_run_spelling(tokens, end) {
        text.push_str(spelling);
        end += 1;
    }
    if end == offset {
        return None;
    }
    kanji_numeral_value(&text).map(|value| (value, end - offset))
}

pub(super) fn sino_run_spelling(tokens: &[Token], index: usize) -> Option<&str> {
    let token = tokens.get(index)?;
    if !token.is(pos::NOUN_NUMERAL) {
        return None;
    }
    let surface: &str = token.surface.as_ref();
    let spelling = if reads_kana_numeral_lemma(tokens, index) {
        token.lemma_base()
    } else {
        surface
    };
    spelling.chars().all(is_sino_run_char).then_some(spelling)
}

fn is_hiragana_numeral(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL) && is_hiragana_text(token.surface.as_ref())
}

fn is_native_kana_numeral(token: &Token) -> bool {
    is_hiragana_numeral(token) && token.goshu == NATIVE_GOSHU
}

fn reads_kana_numeral_lemma(tokens: &[Token], index: usize) -> bool {
    let Some(numeral) = tokens.get(index).filter(|token| is_hiragana_numeral(token)) else {
        return false;
    };
    let run = tokens.iter().skip(index).take_while(|token| is_hiragana_numeral(token));
    let Some(counter) = tokens.get(index + run.count()) else {
        return false;
    };
    let counted = is_counting_unit(counter) || counter.surface.as_ref() == ORDINAL_ME_SURFACE;
    let count_spelled_in_kana = is_hiragana_text(counter.surface.as_ref());
    counted && (numeral.goshu == NATIVE_GOSHU || count_spelled_in_kana)
}

pub(super) fn kana_numeral_run_len(tokens: &[Token], offset: usize) -> Option<usize> {
    let spelled = tokens.iter().skip(offset).take_while(|token| is_kana_numeral_spelling(token));
    let run_len = spelled.count();
    (run_len > 0).then_some(run_len)
}

fn is_kana_numeral_spelling(token: &Token) -> bool {
    let surface: &str = token.surface.as_ref();
    token.is(pos::NOUN_NUMERAL)
        && (is_hiragana_text(surface) || is_katakana_spelling(surface))
        && token.lemma_base().chars().all(is_sino_run_char)
}

pub(super) fn kana_numeral_before(tokens: &[Token], counter_index: usize) -> bool {
    counter_index
        .checked_sub(1)
        .and_then(|index| tokens.get(index))
        .is_some_and(is_native_kana_numeral)
}

pub fn kanji_numeral_value(text: &str) -> Option<u64> {
    let mut big = 0u64;
    let mut total = 0u64;
    let mut current = 0u64;
    let mut pending_digit = false;
    for c in text.chars() {
        match kanji_place_value(c) {
            Some(place) if myriad_unit(place).is_some() => {
                let section = (total + current).max(1);
                big = big.checked_add(section.checked_mul(place)?)?;
                total = 0;
                current = 0;
                pending_digit = false;
            }
            Some(place) => {
                total += if pending_digit { current } else { 1 } * place;
                current = 0;
                pending_digit = false;
            }
            None => {
                if pending_digit {
                    return None;
                }
                current = u64::from(kanji_digit_value(c).filter(|&digit| digit > 0)?);
                pending_digit = true;
            }
        }
    }
    let value = big + total + current;
    (value > 0 && value < SINO_READABLE_LIMIT).then_some(value)
}

const SINO_READABLE_LIMIT: u64 = 10_000_000_000_000_000;

fn myriad_unit(place: u64) -> Option<&'static MyriadUnit> {
    myriad_units().iter().find(|unit| unit.value == place)
}

fn char_myriad_unit(c: char) -> Option<&'static MyriadUnit> {
    kanji_place_value(c).and_then(myriad_unit)
}

fn writes_arabic_amount(c: char) -> bool {
    char_myriad_unit(c).is_some_and(|unit| unit.writes_arabic_amount)
}

fn is_sino_run_char(c: char) -> bool {
    kanji_digit_value(c).is_some_and(|digit| digit > 0)
        || (is_kanji_place_char(c) && !writes_arabic_amount(c))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GroupDigits {
    Sino,
    Positional,
}

pub(super) fn arabic_amount_unit_value(token: &Token, digits: GroupDigits) -> Option<u64> {
    let mut chars = token.surface.chars();
    let (Some(kanji), None) = (chars.next(), chars.next()) else {
        return None;
    };
    char_myriad_unit(kanji)
        .filter(|unit| unit.writes_arabic_amount || digits == GroupDigits::Positional)
        .filter(|_| token.is(pos::NOUN_NUMERAL))
        .map(|unit| unit.value)
}

pub(super) fn arabic_myriad_text(value: u64) -> String {
    let mut groups = Vec::new();
    let mut rest = value;
    for unit in myriad_units() {
        let count = rest / unit.value;
        rest %= unit.value;
        if count > 0 {
            groups.push(format!("{count}{}", unit.korean));
        }
    }
    if rest > 0 || groups.is_empty() {
        groups.push(rest.to_string());
    }
    groups.join(" ")
}

pub(super) fn comma_numeral_text(tokens: &[Token], offset: usize) -> (String, usize) {
    let mut end = offset;
    let mut text = String::new();
    while let Some(token) = tokens.get(end)
        && (is_kanji_numeral_token(token)
            || token.is_surface(pos::COMMA, "、")
            || (token.is(pos::NOUN_NUMERAL) && token.surface.contains('、')))
    {
        text.push_str(&token.surface);
        end += 1;
    }
    while end > offset && tokens[end - 1].is_surface(pos::COMMA, "、") {
        text.pop();
        end -= 1;
    }
    (text, end - offset)
}

const MIRRORED_PLACE_MAX: u64 = 100;

fn mirrored_first_value(first: &str, second: &str) -> Option<u64> {
    let group = second.trim_end_matches(|c: char| char_myriad_unit(c).is_some());
    let place = group
        .chars()
        .last()
        .filter(|_| group.chars().count() > 1)
        .and_then(kanji_place_value)
        .filter(|&place| place <= MIRRORED_PLACE_MAX)
        .unwrap_or(1);
    let value = kanji_numeral_value(first)?;
    let bare_digit = first.chars().count() == 1 && value < 10;
    Some(value * if bare_digit { place } else { 1 })
}

struct CounterPairReading {
    reading: CounterReading,
    unknown: bool,
}

fn counter_pair_reading(
    dictionary: &Dictionary,
    tokens: &[Token],
    counter_index: usize,
    values: (u64, u64),
) -> CounterPairReading {
    let (first, second) = values;
    let key = counter_key(&tokens[counter_index]);
    let reading = |value| {
        match dictionary_free_kanji_counter_reading(tokens, counter_index, value)? {
            KanjiCounterReading::Read(reading) => Some(reading),
            KanjiCounterReading::OrdinalMeUnitLookup => lex_counter_reading(key, value),
        }
    };
    let second_reading = reading(second);
    if let Some(second_part) = &second_reading
        && let Some(first_part) = reading(first)
        && let Some((second_head, second_tail)) = second_part.korean.rsplit_once(' ')
        && let Some(first_head) = first_part.korean.strip_suffix(second_tail)
    {
        let first_head = first_head.trim_end();
        let text = format!("{first_head}, {second_head} {second_tail}");
        return CounterPairReading {
            reading: CounterReading { korean: text, ..*second_part },
            unknown: false,
        };
    }
    if let Some(second_part) = second_reading
        && second_part.korean.starts_with(arabic_myriad_text(second).as_str())
    {
        let korean = format!("{}, {}", arabic_myriad_text(first), second_part.korean);
        return CounterPairReading {
            reading: CounterReading { korean, ..second_part },
            unknown: false,
        };
    }
    let numbers = if writes_arabic_count(tokens, counter_index) {
        format!("{}, {}", arabic_myriad_text(first), arabic_myriad_text(second))
    } else {
        numeral_pair_text(values)
    };
    let (suffix, unknown) =
        counter_unit_suffix(dictionary, tokens, counter_index, counter_index, &numbers);
    CounterPairReading {
        reading: CounterReading::new(format!("{numbers}{suffix}"), 1, "lex.counter"),
        unknown,
    }
}

fn numeral_pair_text((first, second): (u64, u64)) -> String {
    format!("{}, {}", sino_numeral_reading(first), sino_numeral_reading(second))
}

fn native_pair_before_night(next: Option<&Token>, first: &str, second: &str) -> Option<String> {
    next.filter(|token| is_night_noun(token))?;
    let pairs = APPROXIMATE_PAIRS.get();
    pairs.get(format!("{first}{second}").as_str()).map(|pair| pair.native.to_owned())
}

pub(super) fn comma_numeral_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<NumeralLexeme> {
    let (text, run_len) = comma_numeral_text(tokens, offset);
    let parts: Vec<&str> = text.split('、').collect();
    let counter_index = offset + run_len;
    let counter = tokens.get(counter_index).filter(|token| is_counter_pos(token));
    match (parts.as_slice(), counter) {
        ([first, second], Some(_)) => {
            let values = (mirrored_first_value(first, second)?, kanji_numeral_value(second)?);
            let pair = counter_pair_reading(dictionary, tokens, counter_index, values);
            Some(NumeralLexeme {
                korean: pair.reading.korean,
                len: run_len + pair.reading.len,
                rule_id: pair.reading.rule_id,
                unknown: pair.unknown,
                kind: WordKind::Plain,
            })
        }
        ([first, second], None) => {
            let values = (mirrored_first_value(first, second)?, kanji_numeral_value(second)?);
            let text = native_pair_before_night(tokens.get(counter_index), first, second)
                .unwrap_or_else(|| numeral_pair_text(values));
            Some(NumeralLexeme::plain(text, run_len, "lex.number"))
        }
        (_, None) if tokens[offset].surface.contains('、') => {
            let readings: Option<Vec<String>> = parts
                .iter()
                .map(|part| kanji_numeral_value(part).map(sino_numeral_reading))
                .collect();
            Some(NumeralLexeme::plain(readings?.join(", "), run_len, "lex.number"))
        }
        _ => None,
    }
}

fn sino_below_man(value: u64) -> String {
    let numerals = NUMERAL_VALUES.get();
    let mut text = String::new();
    for &(unit, name) in numerals.sino_places() {
        let digit = (value / unit) % 10;
        if digit == 0 {
            continue;
        }
        if digit > 1 {
            text.push_str(numerals.sino_digit(digit));
        }
        text.push_str(name);
    }
    text.push_str(numerals.sino_digit(value % 10));
    text
}

pub fn sino_numeral_reading(value: u64) -> String {
    let mut groups = Vec::new();
    let mut rest = value;
    for unit in myriad_units() {
        let count = rest / unit.value;
        rest %= unit.value;
        match count {
            0 => {}
            1 if unit.reads_bare_one => groups.push(unit.korean.to_string()),
            _ => groups.push(format!("{}{}", sino_below_man(count), unit.korean)),
        }
    }
    if rest > 0 || groups.is_empty() {
        groups.push(sino_below_man(rest));
    }
    groups.join(" ")
}

pub fn native_numeral_reading(value: u64) -> Option<String> {
    if !(1..=99).contains(&value) {
        return None;
    }
    let numerals = NUMERAL_VALUES.get();
    let (tens, ones) = (value / 10, value % 10);
    if ones == 0
        && let Some(bare) = numerals.native_bare(value)
    {
        return Some(bare.to_string());
    }
    Some(format!("{}{}", numerals.native_tens(tens), numerals.native_ones(ones)))
}

const NATIVE_NUMERAL_LIMIT: u64 = 100;
const NATIVE_REMAINDER_AFTER_SINO_LIMIT: u64 = 10;

pub(super) fn native_counted_numeral(value: u64) -> Option<String> {
    let native_part = value % NATIVE_NUMERAL_LIMIT;
    let sino_part = value - native_part;
    if sino_part > 0 && native_part >= NATIVE_REMAINDER_AFTER_SINO_LIMIT {
        return None;
    }
    let native = native_numeral_reading(native_part)?;
    if sino_part == 0 {
        Some(native)
    } else {
        Some(format!("{}{native}", sino_numeral_reading(sino_part)))
    }
}

pub fn native_day_count(value: u64) -> Option<&'static str> {
    NUMERAL_VALUES.get().day_count(value)
}

pub(super) fn native_day_pair(first_digit: u64) -> Option<&'static str> {
    Some(match first_digit {
        1 => "하루이틀",
        _ => return None,
    })
}

pub(super) fn native_ordinal_adnominal(value: u64) -> Option<String> {
    match NUMERAL_VALUES.get().ordinal_adnominal(value) {
        Some(word) => Some(word.to_string()),
        None => native_numeral_reading(value),
    }
}

pub(super) fn native_day_ordinal(value: u64) -> Option<&'static str> {
    NUMERAL_VALUES.get().day_ordinal(value)
}

pub(super) fn arabic_counter_text(value: u64, unit: &str, counter: &Token) -> String {
    let number = arabic_myriad_text(value);
    let separator = unit_separator(&number, unit, std::slice::from_ref(counter), None);
    format!("{number}{separator}{unit}")
}

pub(super) fn arabic_ordinal_text(value: u64, unit: &str, counter: &Token) -> String {
    format!("{}{ORDINAL_ME_KOREAN}", arabic_counter_text(value, unit, counter))
}

pub(super) const ORDINAL_ME_KOREAN: &str = "째";

pub(super) fn ordinal_counter_reading(counter: &Token, key: &str, value: u64) -> Option<String> {
    match key {
        "日" => Some(match native_day_ordinal(value) {
            Some(ordinal) => format!("{ordinal} 날"),
            None => arabic_ordinal_text(value, "일", counter),
        }),
        _ if semantic_class::has(key, SemClass::ReadingNativeOrdinalLemma) => {
            Some(match native_ordinal_adnominal(value) {
                Some(adnominal) => format!("{adnominal} 번째"),
                None => arabic_ordinal_text(value, "번", counter),
            })
        }
        _ if semantic_class::has(key, SemClass::ReadingNativeCounterGroupLemma) => {
            let unit = native_numeral_counter(key)?;
            Some(match native_numeral_reading(value) {
                Some(number) => format!("{number} {unit}째"),
                None => arabic_ordinal_text(value, unit, counter),
            })
        }
        _ => None,
    }
}

pub(super) fn is_compound_head_counter(tokens: &[Token], counter_index: usize) -> bool {
    let followed_by_noun = tokens
        .get(counter_index + 1)
        .is_some_and(|next| (next.is(pos::NOUN) || next.is(pos::SUFFIX)) && next.surface.as_ref() != ORDINAL_ME_SURFACE);
    let after_ordinal_prefix = token_before_numeral_run(tokens, counter_index)
        .is_some_and(|prefix| prefix.is(pos::PREFIX) && prefix.surface.as_ref() == "第");
    let head = tokens[counter_index].lemma_base();
    match head {
        _ if semantic_class::has(head, SemClass::ReadingCounterHeadLemma) => followed_by_noun,
        "歩" => after_ordinal_prefix,
        _ => false,
    }
}
