use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use jk_trans_text::kana_char::is_katakana_spelling;
use super::*;
use std::ops::RangeBounds;

pub(super) const DURATION_DAY_LEMMA: &str = "日-期間";
pub(super) const ORDINAL_PERSON_NOUN_LEMMA: &str = "人-序数";
pub(super) const ORDINAL_ME_SURFACE: &str = "目";

pub fn is_counter_pos(token: &Token) -> bool {
    token.is(pos::SUFFIX_NOMINAL_COUNTER)
        || token.is(pos::SUFFIX_NOMINAL_GENERAL)
        || token.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
}

fn is_counter_row_tagged(counter: &Token) -> bool {
    let tagged = counter.lemma.as_str();
    tagged != counter.lemma_base() && reading_value(tagged).is_some()
}

pub fn counter_table(key: &str) -> Option<&'static str> {
    reading_value(key)?.counter
}

fn counter_unit(token: &Token) -> Option<&'static str> {
    if is_counter_row_tagged(token) {
        return counter_table(token.lemma.as_str());
    }
    counter_table(token.surface.as_ref())
        .or_else(|| counter_table(token.lemma_base()))
        .or_else(|| counter_table(token.lemma.as_ref()))
}

pub fn kanji_counter_unit(token: &Token) -> Option<String> {
    if !is_kanji_word(&token.surface) {
        return None;
    }
    native_numeral_counter(counter_key(token))
        .or_else(|| native_numeral_counter(token.lemma.as_ref()))
        .map(str::to_owned)
        .or_else(|| sino_counter_reading(token))
}

pub fn translate_counter(dictionary: &Dictionary, token: &Token) -> (String, bool) {
    if let Some(translated) = counter_unit(token) {
        (translated.to_string(), false)
    } else if let Some(korean) = kanji_counter_unit(token) {
        (korean, false)
    } else if let Some(entry) = realize_content_word(dictionary, token) {
        (entry.korean.to_owned(), false)
    } else if let Some(korean) = sino_fallback_reading(token) {
        (korean, false)
    } else {
        (token.surface.to_string(), true)
    }
}

pub fn hou_counted_numeral(
    dictionary: &Dictionary,
    tokens: &[Token],
    first: usize,
    unit: usize,
    hou: &Token,
) -> Option<String> {
    let counter_at = unit.checked_sub(first)?;
    let mut window = tokens.get(first..=unit + 1)?.to_vec();
    window[counter_at] = Token { pos: crate::pos!("名詞-普通名詞-助数詞可能"), ..hou.clone() };
    let run_start = numeral_run_start(&window, counter_at);
    let lexeme = numeral_lexeme_at(dictionary, &window, run_start, CounterSurface::Substituted, None)?;
    (run_start + lexeme.len == counter_at + 1 && !lexeme.unknown).then_some(lexeme.korean)
}

fn joins_numeral_run(tokens: &[Token], at: usize) -> bool {
    let is_digit_group_separator = is_number_separator_symbol(&tokens[at])
        && at.checked_sub(1).is_some_and(|before| is_arabic_digit_token(&tokens[before]))
        && tokens.get(at + 1).is_some_and(is_arabic_digit_token);
    tokens[at].is(pos::NOUN_NUMERAL) || is_digit_group_separator
}

pub fn numeral_run_start(tokens: &[Token], counter: usize) -> usize {
    (0..counter)
        .rev()
        .take_while(|&at| joins_numeral_run(tokens, at))
        .last()
        .unwrap_or(counter)
}

pub(super) fn is_kanji_word(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_unified_kanji_or_repeat_mark)
}

fn sino_counter_reading(token: &Token) -> Option<String> {
    let key = token.lemma_base();
    if is_kanji_word(key) && !is_sino_reading_excluded(key, SinoExcludeScope::Fallback) {
        sino_word_syllables(key)
    } else {
        None
    }
}

pub(super) fn translate_numeral_counter(
    dictionary: &Dictionary,
    counter: &Token,
    following: Option<&Token>,
) -> (String, bool) {
    if counts_people(counter, following) {
        (PERSON_COUNTER_UNIT.to_string(), false)
    } else if following.is_some_and(is_ordinal_me)
        && semantic_class::has(counter_key(counter), SemClass::ReadingNativeOrdinalLemma)
    {
        (ORDINAL_UNIT.to_string(), false)
    } else {
        translate_counter(dictionary, counter)
    }
}

pub(super) const PERSON_COUNTER_UNIT: &str = "명";
const ORDINAL_UNIT: &str = "번";
const PERSON_COMPOUND_UNIT: &str = "인";

pub fn is_ordinal_me(token: &Token) -> bool {
    token.surface.as_ref() == ORDINAL_ME_SURFACE
}

pub(super) fn is_person_counter(counter: &Token) -> bool {
    native_numeral_counter(counter_key(counter)) == Some(PERSON_COUNTER_UNIT)
}

pub(super) fn counts_people(counter: &Token, following: Option<&Token>) -> bool {
    counter.lemma_base() == "人" && !binds_person_compound(following)
}

fn writes_person_compound_in_digits(following: Option<&Token>) -> bool {
    following.is_some_and(|next| {
        crate::transfer::rewrite_table::CommonList::PersonCountDigitSuffixes
            .contains_exact(&next.surface)
    })
}

fn binds_person_compound(following: Option<&Token>) -> bool {
    following.is_some_and(|next| {
        next.is(pos::NOUN_NUMERAL)
            || crate::transfer::rewrite_table::CommonList::PersonCounterCompoundSuffixes
                .contains_exact(&next.surface)
    })
}

pub(super) fn is_counter_word(token: &Token) -> bool {
    token.is(pos::SUFFIX_NOMINAL_COUNTER) || token.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
}

pub fn is_counting_unit(token: &Token) -> bool {
    is_counter_word(token) || (token.is(pos::SUFFIX_NOMINAL_GENERAL) && has_unit_row(token))
}

pub fn is_unit_after_value(token: &Token) -> bool {
    is_counting_unit(token) || (token.is(pos::NOUN_COMMON) && has_unit_row(token))
}

pub fn is_tomo_suffix(token: &Token) -> bool {
    token.is_lemma(pos::SUFFIX_NOMINAL_ADVERBIAL_CAPABLE, "共")
}

pub fn is_quantity_tomo_head(head: &[Token]) -> bool {
    let counted = matches!(
        head,
        [.., number, unit] if number.is(pos::NOUN_NUMERAL) && is_counting_unit(unit)
    );
    let named = head.last().is_some_and(|last| {
        is_futari_token(last) || semantic_class::has_exact_lemma(last, SemClass::BothWord)
    });
    counted || named
}

pub fn ends_quantity_tomo(content: &[Token]) -> bool {
    matches!(content, [head @ .., tomo] if is_tomo_suffix(tomo) && is_quantity_tomo_head(head))
}

pub(super) fn has_unit_row(counter: &Token) -> bool {
    [counter.lemma.as_ref(), counter.lemma_base_untagged(), counter.lemma_untagged()]
        .into_iter()
        .filter_map(reading_value)
        .any(|value| value.counter.is_some() || value.native_counter.is_some())
}

fn is_spaced_unit(counter: &Token) -> bool {
    is_counter_word(counter)
        || has_unit_row(counter)
        || is_katakana_spelling(counter.lemma_base())
        || is_name_honorific(counter)
}

fn is_compound_content_noun(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON)
        && !token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !token.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
}

fn forms_sino_headword(number: &str, unit: &str, span: &[Token]) -> bool {
    sino_headwords::is_attested(&joined_surface(span), &format!("{number}{unit}"))
}

fn heads_sino_compound(
    number: &str,
    unit: &str,
    span: &[Token],
    following: Option<&Token>,
) -> bool {
    following.is_some_and(is_compound_content_noun) && forms_sino_headword(number, unit, span)
}

pub fn rowless_counter_forms_headword(
    counter: &Token,
    number: &str,
    unit: &str,
    span: &[Token],
) -> bool {
    is_counter_word(counter) && !has_unit_row(counter) && forms_sino_headword(number, unit, span)
}

fn counter_binds_following(counter: &Token, following: Option<&Token>) -> bool {
    if is_person_counter(counter) {
        binds_person_compound(following)
    } else {
        following.is_some_and(|next| next.is(pos::SUFFIX_NOMINAL))
    }
}

pub(super) fn unit_separator(
    number: &str,
    unit: &str,
    span: &[Token],
    following: Option<&Token>,
) -> &'static str {
    let after_arabic_digit = number.ends_with(|c: char| c.is_ascii_digit());
    let joins_counter = span.last().is_some_and(|counter| {
        !is_spaced_unit(counter)
            || counter_binds_following(counter, following)
            || heads_sino_compound(number, unit, span, following)
            || rowless_counter_forms_headword(counter, number, unit, span)
    });
    let after_runtime_value = span.iter().any(|token| token.mark.placeholder);
    if after_arabic_digit || after_runtime_value || joins_counter {
        ""
    } else {
        " "
    }
}

pub(super) fn counter_unit_suffix(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
    counter_index: usize,
    number: &str,
) -> (String, bool) {
    let following = tokens.get(counter_index + 1);
    let (counter_text, unknown) =
        translate_numeral_counter(dictionary, &tokens[counter_index], following);
    let span = &tokens[offset..=counter_index];
    let separator = unit_separator(number, &counter_text, span, following);
    (format!("{separator}{counter_text}"), unknown)
}

pub(super) fn counted_lexeme(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
    counter_index: usize,
    number: &str,
    rule_id: &'static str,
) -> NumeralLexeme {
    let (suffix, unknown) = counter_unit_suffix(dictionary, tokens, offset, counter_index, number);
    NumeralLexeme {
        korean: format!("{number}{suffix}"),
        len: counter_index + 1 - offset,
        rule_id,
        unknown,
        kind: WordKind::Plain,
    }
}

pub struct CounterReading {
    pub korean: String,
    pub len: usize,
    pub rule_id: &'static str,
}

impl CounterReading {
    pub(super) fn new(korean: String, len: usize, rule_id: &'static str) -> Self {
        Self { korean, len, rule_id }
    }
}

pub enum KanjiCounterReading {
    Read(CounterReading),
    OrdinalMeUnitLookup,
}

pub fn kanji_counter_reading(
    dictionary: &Dictionary,
    tokens: &[Token],
    counter_index: usize,
    value: u64,
) -> Option<CounterReading> {
    match dictionary_free_kanji_counter_reading(tokens, counter_index, value)? {
        KanjiCounterReading::Read(reading) => Some(reading),
        KanjiCounterReading::OrdinalMeUnitLookup => {
            let counter = tokens.get(counter_index)?;
            let ordinal_me = tokens.get(counter_index + 1);
            let (unit, unknown) = translate_numeral_counter(dictionary, counter, ordinal_me);
            (!unknown).then(|| {
                CounterReading::new(arabic_ordinal_text(value, &unit, counter), 2, "lex.counter")
            })
        }
    }
}

pub fn dictionary_free_kanji_counter_reading(
    tokens: &[Token],
    counter_index: usize,
    value: u64,
) -> Option<KanjiCounterReading> {
    let counter = tokens.get(counter_index)?;
    let key = counter_key(counter);
    let followed_by_ordinal_me = tokens
        .get(counter_index + 1)
        .is_some_and(|next| next.surface.as_ref() == ORDINAL_ME_SURFACE);
    if is_compound_head_counter(tokens, counter_index) {
        return None;
    }
    if followed_by_ordinal_me
        && let Some(reading) = ordinal_me_reading(counter, key, value)
    {
        return Some(KanjiCounterReading::Read(reading));
    }
    let reading = match key {
        "泊" if !followed_by_ordinal_me => Some(stay_nights_reading(tokens, counter_index, value)),
        DAY_COUNTER_LEMMA if value == 1 && !followed_by_ordinal_me => {
            Some(CounterReading::new(ONE_DAY_COUNT.to_string(), 1, "lex.counter"))
        }
        DAY_COUNTER_LEMMA
            if counter.lemma.as_ref() == DURATION_DAY_LEMMA && native_day_count(value).is_some() =>
        {
            Some(CounterReading::new(native_day_count(value)?.to_string(), 1, "lex.counter"))
        }
        "時" if value <= 24 => {
            let unit = counter_table(key)?;
            let text = format!("{} {unit}", native_numeral_reading(value)?);
            Some(CounterReading::new(text, 1, "lex.native_numeral"))
        }
        "時間" => Some(CounterReading::new(
            format!("{} {}", native_numeral_reading(value)?, counter_table(key)?),
            1,
            "lex.native_numeral",
        )),
        "度" if value <= 10 => Some(CounterReading::new(
            format!("{} {}", native_numeral_reading(value)?, native_numeral_counter(key)?),
            1,
            "lex.native_numeral",
        )),
        "番目" => Some(CounterReading::new(
            format!("{} 번째", native_ordinal_adnominal(value)?),
            1,
            "lex.native_numeral",
        )),
        "歳" if value > 10 => {
            let unit = counter_table(key)?;
            let text = format!("{} {unit}", sino_numeral_reading(value));
            Some(CounterReading::new(text, 1, "lex.counter"))
        }
        "度" | "歳" => None,
        "人" if writes_person_compound_in_digits(tokens.get(counter_index + 1)) => {
            Some(CounterReading::new(format!("{value}{PERSON_COMPOUND_UNIT}"), 1, "lex.counter"))
        }
        _ if native_numeral_counter(key).is_some() => {
            let text = call_counter(token_before_numeral_run(tokens, counter_index), key)
                .or_else(|| native_numeral_counter(key))?;
            let text = format!("{} {text}", native_counted_numeral(value)?);
            Some(CounterReading::new(text, 1, "lex.native_numeral"))
        }
        "週間" => Some(CounterReading::new(duration_week_text(value), 1, "lex.counter")),
        "日間" => Some(CounterReading::new(duration_day_text(value)?, 1, "lex.counter")),
        "月" if kana_numeral_before(tokens, counter_index) => {
            Some(CounterReading::new(native_month_count(value)?, 1, "lex.native_numeral"))
        }
        "月" if (1..=12).contains(&value) => {
            Some(month_date_reading(tokens, counter_index, value))
        }
        "階" => Some(CounterReading::new(
            format!("{value}{}", counter_table(key)?),
            1,
            "lex.counter",
        )),
        _ if writes_arabic_count(tokens, counter_index) => {
            let text = arabic_counter_text(value, counter_table(key)?, counter);
            Some(CounterReading::new(text, 1, "lex.counter"))
        }
        _ if followed_by_ordinal_me => return Some(KanjiCounterReading::OrdinalMeUnitLookup),
        _ => lex_counter_reading(key, value),
    };
    reading.map(KanjiCounterReading::Read)
}

fn ordinal_me_reading(
    counter: &Token,
    key: &str,
    value: u64,
) -> Option<CounterReading> {
    let mut text = ordinal_counter_reading(counter, key, value)?;
    if counter.lemma.as_ref() == ORDINAL_PERSON_NOUN_LEMMA {
        text.push_str(" 사람");
    }
    Some(CounterReading::new(text, 2, "lex.native_numeral"))
}

pub fn ordinal_after_dai(tokens: &[Token], offset: usize) -> Option<(String, usize)> {
    let prefix = tokens.get(offset)?;
    if !prefix.is(pos::PREFIX) || prefix.surface.as_ref() != "第" {
        return None;
    }
    let (value, run_len) = kanji_numeral_run(tokens, offset + 1)?;
    let counter_index = offset + 1 + run_len;
    let counter = tokens.get(counter_index).filter(|token| is_counter_pos(token))?;
    let ordinal_me = tokens.get(counter_index + 1)?;
    if ordinal_me.surface.as_ref() != ORDINAL_ME_SURFACE {
        return None;
    }
    let text = ordinal_counter_reading(counter, counter.lemma_base(), value)?;
    Some((text, counter_index + 2 - offset))
}

const MAX_DAY_OF_MONTH: u64 = 31;

fn following_day_run(
    tokens: &[Token],
    counter_index: usize,
    days: impl RangeBounds<u64>,
) -> Option<(String, usize)> {
    let (day, run_len) = kanji_numeral_run(tokens, counter_index + 1)?;
    let counted = days.contains(&day)
        && tokens.get(counter_index + 1 + run_len).is_some_and(is_day_counter);
    counted.then(|| (format!(" {}{DAY_COUNTER_READING}", sino_numeral_reading(day)), run_len + 1))
}

fn stay_nights_reading(
    tokens: &[Token],
    counter_index: usize,
    value: u64,
) -> CounterReading {
    let mut text = format!("{}박", sino_numeral_reading(value));
    let mut consumed = 1;
    if let Some((days, run_len)) = following_day_run(tokens, counter_index, ..) {
        text.push_str(&days);
        consumed += run_len;
    }
    CounterReading::new(text, consumed, "lex.counter")
}

fn month_date_reading(
    tokens: &[Token],
    counter_index: usize,
    value: u64,
) -> CounterReading {
    let mut text = month_reading(value);
    let mut consumed = 1;
    match tokens.get(counter_index + 1) {
        Some(next) if next.surface.as_ref() == "一日" => {
            text.push_str(" 일일");
            consumed += 1;
        }
        Some(next) if next.is(pos::NOUN_NUMERAL) => {
            if let Some((days, run_len)) =
                following_day_run(tokens, counter_index, 1..=MAX_DAY_OF_MONTH)
            {
                text.push_str(&days);
                consumed += run_len;
            }
        }
        _ => {}
    }
    CounterReading::new(text, consumed, "lex.counter")
}

fn duration_week_text(value: u64) -> String {
    if value == 1 {
        "일주일".to_string()
    } else {
        format!("{} 주일", sino_numeral_reading(value))
    }
}

fn duration_day_text(value: u64) -> Option<String> {
    Some(match value {
        1 => "하루 동안".to_string(),
        2..=10 => format!("{}간", native_day_count(value)?),
        _ => format!("{} 일간", sino_numeral_reading(value)),
    })
}

pub(super) fn writes_arabic_count(tokens: &[Token], counter_index: usize) -> bool {
    let key = counter_key(&tokens[counter_index]);
    let bun_before_no = key == "分"
        && tokens
            .get(counter_index + 1)
            .is_some_and(|next| next.is(pos::PARTICLE) && next.surface.as_ref() == "の");
    semantic_class::has(key, SemClass::ReadingDigitCounterLemma) && !bun_before_no
}

pub(super) fn lex_counter_reading(key: &str, value: u64) -> Option<CounterReading> {
    if !semantic_class::has(key, SemClass::ReadingLexCounterLemma) {
        return None;
    }
    let text = counter_table(key)?;
    let korean = format!("{} {text}", sino_numeral_reading(value));
    Some(CounterReading::new(korean, 1, "lex.counter"))
}

pub(super) fn counter_key(counter: &Token) -> &str {
    if is_counter_row_tagged(counter) {
        return counter.lemma.as_str();
    }
    let lemma = counter.lemma_base();
    let surface: &str = counter.surface.as_ref();
    let tsu_written_otherwise = lemma == NATIVE_COUNTER_TSU && surface != NATIVE_COUNTER_TSU;
    if tsu_written_otherwise || reads_apart_from_lemma(surface, lemma) {
        surface
    } else {
        lemma
    }
}

fn reads_apart_from_lemma(surface: &str, lemma: &str) -> bool {
    let counter_text = |key: &str| reading_value(key).and_then(|value| value.counter);
    matches!((counter_text(surface), counter_text(lemma)), (Some(own), Some(base)) if own != base)
}

fn month_reading(value: u64) -> String {
    match NUMERAL_VALUES.get().month_name(value) {
        Some(name) => name.to_string(),
        None => format!("{}월", sino_numeral_reading(value)),
    }
}

const NATIVE_MONTH_UNIT: &str = "달";

fn native_month_count(value: u64) -> Option<String> {
    let numeral = match NUMERAL_VALUES.get().month_bound(value) {
        Some(bound) => bound.to_string(),
        None => native_counted_numeral(value)?,
    };
    Some(format!("{numeral} {NATIVE_MONTH_UNIT}"))
}

pub(super) fn token_before_numeral_run(tokens: &[Token], counter_index: usize) -> Option<&Token> {
    let run_start = (0..counter_index)
        .rev()
        .take_while(|&index| tokens[index].is(pos::NOUN_NUMERAL))
        .last()
        .unwrap_or(counter_index);
    run_start.checked_sub(1).map(|index| &tokens[index])
}

pub(super) fn call_counter(
    counted_noun: Option<&Token>,
    counter_lemma: &str,
) -> Option<&'static str> {
    (counter_lemma == "本"
        && counted_noun
            .is_some_and(|noun| semantic_class::has_sym(noun.lemma.sym(), SemClass::CallCountedNoun)))
    .then_some("통")
}

pub fn native_numeral_counter(lemma: &str) -> Option<&'static str> {
    reading_value(lemma)?.native_counter
}

pub fn is_native_numeral_counter_lemma(lemma: &str) -> bool {
    native_numeral_counter(lemma).is_some() || lemma == "つ"
}
