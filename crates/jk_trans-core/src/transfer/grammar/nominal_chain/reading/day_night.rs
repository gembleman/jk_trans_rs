use super::*;

pub(super) fn is_whole_day_pair(tokens: &[Token], offset: usize) -> bool {
    tokens[offset].surface.as_ref() == "一"
        && tokens.get(offset + 1).is_some_and(|next| next.surface.as_ref() == "日中")
}

pub(super) const DAY_COUNTER_LEMMA: &str = "日";
const MERGED_ONE_NIGHT_LEMMA: &str = "一晩";
pub(super) const ONE_DAY_COUNT: &str = "하루";
const DAY_AND_NIGHT: &str = "밤낮";
const MIN_COUNTED_NIGHTS: u64 = 2;
const NIGHT_NOUN_READING: &str = "밤";

pub fn is_night_noun(token: &Token) -> bool {
    (token.is(pos::NOUN) || token.is(pos::SUFFIX))
        && semantic_class::has_base(&token.lemma, SemClass::NightNounLemma)
}

struct SpanCount {
    value: u64,
    arabic_digits: Option<String>,
}

fn span_count_at(tokens: &[Token], offset: usize) -> Option<(SpanCount, usize)> {
    if tokens.get(offset).is_some_and(is_arabic_digit_token) {
        let (digits, run_len) = arabic_digit_run(tokens, offset);
        let value = digits.parse().ok()?;
        return Some((SpanCount { value, arabic_digits: Some(digits) }, run_len));
    }
    let (value, run_len) = kanji_numeral_run(tokens, offset)?;
    Some((SpanCount { value, arabic_digits: None }, run_len))
}

pub(super) fn is_day_counter(token: &Token) -> bool {
    is_counter_pos(token) && token.lemma_base() == DAY_COUNTER_LEMMA
}

fn follows_day_counter_or_ordinal_prefix(tokens: &[Token], offset: usize) -> bool {
    offset.checked_sub(1).is_some_and(|before| {
        is_day_counter(&tokens[before]) || is_ordinal_prefix(&tokens[before])
    })
}

fn is_merged_one_night(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) && token.lemma_base() == MERGED_ONE_NIGHT_LEMMA
}

fn is_counted_night(token: &Token, count: &SpanCount) -> bool {
    is_night_noun(token)
        && (day_count_text(count.value).is_some()
            || !semantic_class::has_base(&token.lemma, SemClass::NativeCountNightLemma))
}

fn night_count_at(
    tokens: &[Token],
    offset: usize,
    accepts: impl Fn(&Token, &SpanCount) -> bool,
) -> Option<(SpanCount, usize)> {
    if tokens.get(offset).is_some_and(is_merged_one_night) {
        return Some((SpanCount { value: 1, arabic_digits: None }, 1));
    }
    let (count, run_len) = span_count_at(tokens, offset)?;
    tokens.get(offset + run_len).filter(|night| accepts(night, &count))?;
    Some((count, run_len + 1))
}

fn day_count_text(value: u64) -> Option<&'static str> {
    if value == 1 { Some(ONE_DAY_COUNT) } else { native_day_count(value) }
}

fn day_span_text(count: &SpanCount, day: &Token) -> Option<String> {
    let unit = counter_table(DAY_COUNTER_LEMMA)?;
    if let Some(digits) = &count.arabic_digits {
        return Some(format!("{digits}{unit}"));
    }
    day_count_text(count.value)
        .map(str::to_owned)
        .or_else(|| Some(arabic_counter_text(count.value, unit, day)))
}

fn day_night_idiom_lexeme(tokens: &[Token], offset: usize) -> Option<NumeralLexeme> {
    if !starts_numeral_run(tokens, offset) {
        return None;
    }
    let (days, day_run_len) = span_count_at(tokens, offset)?;
    let day_index = offset + day_run_len;
    let day = tokens.get(day_index).filter(|token| is_day_counter(token))?;
    let (nights, night_len) = night_count_at(tokens, day_index + 1, is_counted_night)?;
    if days.value == 0 || days.value != nights.value {
        return None;
    }
    let text = format!("{} {DAY_AND_NIGHT}", day_span_text(&days, day)?);
    Some(NumeralLexeme::plain(text, day_run_len + 1 + night_len, "lex.counter"))
}

fn night_count_lexeme(tokens: &[Token], offset: usize) -> Option<NumeralLexeme> {
    if !starts_numeral_run(tokens, offset)
        || follows_day_counter_or_ordinal_prefix(tokens, offset)
    {
        return None;
    }
    if let Some(ordinal) = counted_night_ordinal_lexeme(tokens, offset) {
        return Some(ordinal);
    }
    let (days, run_len) = night_span_head_text(tokens, offset)?;
    tokens.get(offset + run_len).filter(|token| is_night_noun(token))?;
    let ordinal_follows = tokens
        .get(offset + run_len + 1)
        .is_some_and(|next| next.surface.as_ref() == ORDINAL_ME_SURFACE);
    if ordinal_follows {
        return None;
    }
    let text = format!("{days} {NIGHT_NOUN_READING}");
    Some(NumeralLexeme::plain(text, run_len + 1, "lex.counter"))
}

fn counted_night_ordinal_lexeme(tokens: &[Token], offset: usize) -> Option<NumeralLexeme> {
    let (count, night_len) = night_count_at(tokens, offset, |night, _| is_night_noun(night))?;
    tokens.get(offset + night_len).filter(|token| token.surface.as_ref() == ORDINAL_ME_SURFACE)?;
    let night = &tokens[offset + night_len - 1];
    let text = counted_night_ordinal_text(&count, night);
    Some(NumeralLexeme::plain(text, night_len + 1, "lex.counter"))
}

fn counted_night_ordinal_text(count: &SpanCount, night: &Token) -> String {
    let ordinal = match (&count.arabic_digits, native_day_ordinal(count.value)) {
        (None, Some(ordinal)) => ordinal.to_owned(),
        (Some(digits), _) => format!("{digits}일째"),
        (None, None) => arabic_ordinal_text(count.value, "일", night),
    };
    format!("{ordinal} {NIGHT_NOUN_READING}")
}

pub(super) fn night_span_head_text(tokens: &[Token], offset: usize) -> Option<(String, usize)> {
    if tokens.get(offset).is_some_and(is_interrogative_numeral) {
        return Some((DAY_COUNT_WORD.to_owned(), 1));
    }
    let (count, run_len) = span_count_at(tokens, offset)?;
    if count.value < MIN_COUNTED_NIGHTS {
        return None;
    }
    let night = tokens.get(offset + run_len).filter(|night| is_counted_night(night, &count))?;
    Some((day_span_text(&count, night)?, run_len))
}

pub(super) fn night_span_lexeme(tokens: &[Token], offset: usize) -> Option<NumeralLexeme> {
    day_night_idiom_lexeme(tokens, offset).or_else(|| night_count_lexeme(tokens, offset))
}

pub fn counted_night_ends_at(tokens: &[Token], night_index: usize) -> bool {
    let numeral_start = (0..night_index)
        .rev()
        .take_while(|&index| tokens[index].is(pos::NOUN_NUMERAL))
        .last();
    is_night_noun(&tokens[night_index])
        && numeral_start.is_some_and(|start| {
            night_span_head_text(tokens, start)
                .is_some_and(|(_, run_len)| start + run_len == night_index)
        })
}
