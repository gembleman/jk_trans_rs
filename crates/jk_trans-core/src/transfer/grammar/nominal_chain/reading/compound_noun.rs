use crate::transfer::lexicon::WordRole;
use super::*;
use jk_trans_lexicon::lex_record::{GroupRef, LexRow};
use crate::transfer::bunsetsu::AcceptedPrefix;
use crate::transfer::carry_log::{self, CarryStage};
use crate::transfer::lexicon::{
    SelectionSource, log_token_span_reject, lookup_compound_entry_at, record_site_chars,
    row_reachable_len,
};
use crate::transfer::pattern_trace::{self, Outcome, Phase, Record};
use crate::transfer::rule_log::{SpanSite, SpanVeto};

const MIN_COMPOUND_TOKENS: usize = 2;
const PERSON_GLOSS_WORD: &str = "분";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LexemeCounter {
    Absent,
    Weak,
    Counted,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NumeralSpans {
    Excluded,
    Admitted { counter: LexemeCounter },
}

impl NumeralSpans {
    fn accepts(self, span: &[Token], korean: &str) -> bool {
        match self {
            NumeralSpans::Excluded => true,
            NumeralSpans::Admitted { counter } => {
                if is_counted_night_span(span) {
                    return false;
                }
                if pairs_numerals(span) {
                    return true;
                }
                !counter_refuses_value(counter, span, korean)
                    && beyond_numeral_value_accepted(span, korean)
            }
        }
    }
}

pub fn match_compound_noun(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    offset: usize,
    site: SpanSite<'_>,
) -> Option<(NominalWord, usize)> {
    let stage = CarryStage::CompoundSlot;
    match_compound_noun_carried(dictionary, content_tokens, offset, stage, None, site)
}

pub fn match_compound_noun_carried(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    offset: usize,
    stage: CarryStage,
    carried: Option<&AcceptedPrefix>,
    site: SpanSite<'_>,
) -> Option<(NominalWord, usize)> {
    longest_compound_noun(
        dictionary,
        content_tokens,
        offset,
        MIN_COMPOUND_TOKENS,
        NumeralSpans::Excluded,
        (stage, carried, site),
    )
}

pub fn match_compound_noun_beyond_numeral(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    offset: usize,
    numeral_len: usize,
    carried: Option<&AcceptedPrefix>,
    site: SpanSite<'_>,
) -> Option<(NominalWord, usize)> {
    if !starts_numeral_compound(content_tokens, offset) {
        return None;
    }
    let counter = lexeme_counter(content_tokens, offset, numeral_len);
    longest_compound_noun(
        dictionary,
        content_tokens,
        offset,
        beyond_numeral_shortest(counter, numeral_len),
        NumeralSpans::Admitted { counter },
        (CarryStage::BeyondNumeral, carried, site),
    )
}

pub fn match_compound_noun_covering_numeral(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    offset: usize,
    covered_len: usize,
    carried: Option<&AcceptedPrefix>,
    site: SpanSite<'_>,
) -> Option<(NominalWord, usize)> {
    if !starts_numeral_compound(content_tokens, offset) {
        return None;
    }
    let counter = lexeme_counter(content_tokens, offset, covered_len);
    longest_compound_noun(
        dictionary,
        content_tokens,
        offset,
        covered_len.max(MIN_COMPOUND_TOKENS),
        NumeralSpans::Admitted { counter },
        (CarryStage::CoveringNumeral, carried, site),
    )
}

fn starts_numeral_compound(tokens: &[Token], offset: usize) -> bool {
    !follows_arabic_digit(tokens, offset) && starts_numeral_key(tokens, offset)
}

pub fn numeral_span_accepted(
    tokens: &[Token],
    offset: usize,
    span_len: usize,
    korean: &str,
) -> bool {
    let span = &tokens[offset..offset + span_len];
    if !span.iter().any(|token| token.is(pos::NOUN_NUMERAL)) {
        return true;
    }
    let numeral_len = numeral_head_len(tokens, offset);
    let counter = lexeme_counter(tokens, offset, numeral_len);
    NumeralSpans::Admitted { counter }.accepts(span, korean)
}

pub fn numeral_head_len(tokens: &[Token], offset: usize) -> usize {
    if !starts_numeral_compound(tokens, offset) {
        return 0;
    }
    let prefix = usize::from(tokens.get(offset).is_some_and(is_ordinal_prefix));
    let run_start = offset + prefix;
    kanji_numeral_run(tokens, run_start)
        .map(|(_, run_len)| run_len)
        .or_else(|| kana_numeral_run_len(tokens, run_start))
        .map_or(0, |run_len| prefix + run_len)
}

fn follows_arabic_digit(tokens: &[Token], offset: usize) -> bool {
    offset.checked_sub(1).is_some_and(|previous| is_arabic_digit_token(&tokens[previous]))
}

fn longest_compound_noun(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    offset: usize,
    shortest: usize,
    numerals: NumeralSpans,
    (stage, carried, site): (CarryStage, Option<&AcceptedPrefix>, SpanSite<'_>),
) -> Option<(NominalWord, usize)> {
    let remaining = content_tokens.len() - offset;
    let mut attempt = carry_log::attempt(stage, carried, shortest..=remaining);
    let reachable = row_reachable_len(dictionary, content_tokens[offset..].iter());
    for k in (shortest..=reachable).rev() {
        let span = &content_tokens[offset..offset + k];
        if is_reserved_for_numeral_stages(content_tokens, offset, k, numerals) {
            attempt.reserved(k);
            continue;
        }
        let here = site.sub(offset, k);
        let replayed = carried.filter(|carrier| {
            usize::from(carrier.len) == k && carrier.replaces_realisation_lookup()
        });
        let found = match replayed {
            Some(carrier) => Some(dictionary.resolve(carrier.row)),
            None => attempt.lookup(k, dictionary, || {
                lookup_compound_entry_at(dictionary, span, WordRole::Open, here)
            }),
        };
        let rejection = found.and_then(|entry| compound_rejection(span, entry, numerals));
        attempt.looked(k, found.as_ref(), rejection);
        if let Some(entry) = found {
            pattern_trace::record(|record| {
                let source = if replayed.is_some() { "carried" } else { "lookup" };
                let tried = CompoundTried { stage, offset, len: k, here };
                trace_compound_span(record, tried, Some((&entry, source)), rejection);
                if let Some(carrier) = carried {
                    record.display("carrier", format_args!("{}:{}", carrier.len, carrier.row));
                }
            });
            match rejection {
                None => {
                    attempt.finish(Some((&entry, k)));
                    return Some((compound_word(entry, span), k));
                }
                Some(veto) => {
                    let located = (span, SelectionSource::of_row(entry.row));
                    log_token_span_reject(dictionary, located, veto, here)
                }
            }
        }
    }
    attempt.finish(None);
    if shortest <= remaining {
        pattern_trace::record(|record| {
            let here = site.sub(offset, remaining);
            let tried = CompoundTried { stage, offset, len: remaining, here };
            trace_compound_span(record, tried, None, None);
            record.number("min_len", shortest);
        });
    }
    None
}

#[derive(Clone, Copy)]
struct CompoundTried<'a> {
    stage: CarryStage,
    offset: usize,
    len: usize,
    here: SpanSite<'a>,
}

fn trace_compound_span(
    record: &mut Record,
    tried: CompoundTried<'_>,
    found: Option<(&EntryRef<'_>, &str)>,
    rejection: Option<SpanVeto>,
) {
    let CompoundTried { stage, offset, len, here } = tried;
    record
        .phase(Phase::Realize)
        .event("compound_span")
        .text("stage", stage.into())
        .interval("in", offset, offset + len);
    record_site_chars(record, here);
    match (found, rejection) {
        (None, _) => record.result(Outcome::Miss),
        (Some((entry, source)), None) => {
            record_compound_entry(record, entry, source);
            record.result(Outcome::Selected)
        }
        (Some((entry, source)), Some(veto)) => {
            record_compound_entry(record, entry, source);
            record.result(Outcome::Rejected).reason(veto.into())
        }
    };
}

fn record_compound_entry(record: &mut Record, entry: &EntryRef<'_>, source: &str) {
    record
        .text("source", source)
        .text("kind", if entry.phrase { "phrase" } else { "word" })
        .display("row", LexRow::of_entry(entry.row))
        .text("gloss", entry.korean);
}

fn is_reserved_for_numeral_stages(
    tokens: &[Token],
    offset: usize,
    span_len: usize,
    numerals: NumeralSpans,
) -> bool {
    let end = offset + span_len;
    let span = &tokens[offset..end];
    match numerals {
        NumeralSpans::Admitted { .. } => span.iter().any(is_arabic_digit_token),
        NumeralSpans::Excluded => {
            span.iter().any(|token| token.is(pos::NOUN_NUMERAL))
                && (span[0].is(pos::NOUN_NUMERAL)
                    || is_ordinal_prefix(&span[0])
                    || cuts_count(tokens, end))
        }
    }
}

fn cuts_count(tokens: &[Token], end: usize) -> bool {
    let Some(next) = tokens.get(end) else { return false };
    let last = &tokens[end - 1];
    let ends_in_count = end >= 2 && is_counting_unit(last) && tokens[end - 2].is(pos::NOUN_NUMERAL);
    last.is(pos::NOUN_NUMERAL) && (next.is(pos::NOUN_NUMERAL) || is_counting_unit(next))
        || ends_in_count && next.is(pos::SUFFIX_NOMINAL_GENERAL)
}

fn compound_rejection(
    span: &[Token],
    entry: EntryRef<'_>,
    numerals: NumeralSpans,
) -> Option<SpanVeto> {
    if CommonList::GreetingPhraseKorean.contains(entry.korean) {
        Some(SpanVeto::GreetingPhraseGloss)
    } else if span.last().is_some_and(semantic_class::is_juu_extent_suffix) {
        Some(SpanVeto::ExtentSuffixTail)
    } else if person_gloss_over_side_hou(span, entry.korean) {
        Some(SpanVeto::PersonGlossOverSideHou)
    } else if !numerals.accepts(span, entry.korean) {
        Some(SpanVeto::NumeralSpanRejected)
    } else {
        None
    }
}

pub fn person_gloss_over_side_hou(span: &[Token], korean: &str) -> bool {
    korean.rsplit(' ').next() == Some(PERSON_GLOSS_WORD)
        && span.len().checked_sub(1).is_some_and(|last| hou_side_evidenced(span, last))
}

fn compound_word(entry: EntryRef<'_>, span: &[Token]) -> NominalWord {
    let first = &span[0];
    let last = &span[span.len() - 1];
    let via = if entry.phrase {
        LexVia::CompoundPhrase { entry: entry.order, tokens: span.len() }
    } else {
        LexVia::Compound
    };
    let korean =
        crate::transfer::humble_pronoun::humble_korean(first, entry.korean).unwrap_or(entry.korean);
    NominalWord {
        korean: count_determiner_spaced(span, korean).unwrap_or_else(|| korean.to_owned()),
        spaced: entry.spaced,
        rule_id: "lex.compound",
        adnominal_gloss: entry.ko.adnominal,
        tight_start: is_ascii_graphic_run(&first.surface),
        tight_end: is_ascii_graphic_run(&last.surface),
        ..Default::default()
    }
    .with_source(last.lemma.clone(), via)
    .with_row(&entry, merged_run_group(entry, span))
}

fn merged_run_group(entry: EntryRef<'_>, span: &[Token]) -> Option<GroupRef> {
    (span.len() > 1).then(|| GroupRef::merged(entry.order))
}

fn beyond_numeral_value_accepted(span: &[Token], korean: &str) -> bool {
    let surface = joined_surface(span);
    !is_sino_word_reading(&surface, korean) || sino_headwords::is_attested(&surface, korean)
}

fn counter_refuses_value(counter: LexemeCounter, span: &[Token], korean: &str) -> bool {
    match counter {
        LexemeCounter::Absent => false,
        LexemeCounter::Counted => starts_with_numeral_reading(span, korean),
        LexemeCounter::Weak => {
            span.iter().any(has_unit_row)
                && starts_with_numeral_reading(span, korean)
                && !sino_headwords::is_attested(&joined_surface(span), korean)
        }
    }
}

fn beyond_numeral_shortest(counter: LexemeCounter, numeral_len: usize) -> usize {
    let longer = match counter {
        LexemeCounter::Weak => numeral_len,
        LexemeCounter::Absent | LexemeCounter::Counted => numeral_len + 1,
    };
    longer.max(MIN_COMPOUND_TOKENS)
}

fn pairs_numerals(span: &[Token]) -> bool {
    let leading_run = kanji_numeral_run(span, 0).map_or(1, |(_, run_len)| run_len);
    span[leading_run..].iter().any(is_kanji_numeral_token)
}

fn starts_with_numeral_reading(span: &[Token], korean: &str) -> bool {
    let Some((value, run_len)) = kanji_numeral_run(span, 0) else {
        return true;
    };
    let mut readings = vec![sino_numeral_reading(value), value.to_string()];
    readings.extend(native_numeral_reading(value));
    if run_len == 1
        && let Some(spelling) = sino_run_spelling(span, 0)
    {
        readings.extend(native_numeral_adnominal(spelling).map(str::to_owned));
        readings.extend(native_numeral_cardinal(spelling).map(str::to_owned));
    }
    readings.iter().any(|reading| korean.starts_with(reading.as_str()))
}

fn lexeme_counter(tokens: &[Token], offset: usize, numeral_len: usize) -> LexemeCounter {
    (offset + 1..=offset + numeral_len)
        .map(|index| counter_strength(tokens, index))
        .max()
        .unwrap_or(LexemeCounter::Absent)
}

fn counter_strength(tokens: &[Token], index: usize) -> LexemeCounter {
    let Some(token) = tokens.get(index) else {
        return LexemeCounter::Absent;
    };
    if token.is(pos::SUFFIX_NOMINAL_COUNTER)
        || is_compound_head_counter(tokens, index)
        || is_numeral_counter_lemma(counter_key(token))
    {
        LexemeCounter::Counted
    } else if token.is(pos::NOUN_COMMON_COUNTER_CAPABLE) || token.is(pos::SUFFIX_NOMINAL_GENERAL) {
        LexemeCounter::Weak
    } else {
        LexemeCounter::Absent
    }
}

fn is_numeral_counter_lemma(key: &str) -> bool {
    semantic_class::has(key, SemClass::ReadingLexCounterLemma)
        || semantic_class::has(key, SemClass::ReadingDigitCounterLemma)
        || native_numeral_counter(key).is_some()
}
