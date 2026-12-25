use crate::transfer::lexicon::WordRole;
use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use jk_trans_text::kana_char::{is_katakana_char, is_katakana_spelling};
use jk_trans_text::kanji_char::is_unified_kanji;
use super::*;
use std::borrow::Cow;
use crate::document_names::{NameSighting, SightingKind};
use crate::kanji_names::{listed_form, name_without_title, reads_otherwise_before, reference_name};
use crate::kanji_names::{reading_by_units, NAME_JOINING_KANA};
use crate::katakana_spellings::name_only_form;
use crate::noun_class::{noun_classes, NounClass};
use crate::token::PosClass;
use crate::table_schema::HANJA_VARIANTS;
use crate::transfer::context::punct::is_comma_surface;

pub fn is_wago_name_candidate(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON)
        && token.goshu == "和"
        && is_fallback_kanji_run(&token.surface, 1..=4)
        && !is_sino_reading_excluded(&token.surface, SinoExcludeScope::WagoName)
}

pub fn wago_name_reading(token: &Token) -> Option<String> {
    if !is_wago_name_candidate(token) {
        return None;
    }
    let kana = token.kana.as_ref();
    if !is_katakana_spelling(kana) {
        return None;
    }
    crate::kana::transliterate_name(kana, &token.pron)
}

pub fn is_name_honorific(token: &Token) -> bool {
    (token.is(pos::SUFFIX) || token.is(pos::NOUN))
        && semantic_class::has_sym(token.surface.sym(), SemClass::NameHonorificSuffix)
}

pub fn name_signal_after_bunsetsu(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    if bunsetsu.function.start < bunsetsu.function.end {
        return is_name_honorific(&tokens[bunsetsu.function.start]);
    }
    let Some(next) = tokens.get(bunsetsu.content.end) else {
        return false;
    };
    is_punctuation(next)
        && semantic_class::has_sym(next.surface.sym(), SemClass::ClauseEndMark)
        && (bunsetsu.content.start == 0 || is_punctuation(&tokens[bunsetsu.content.start - 1]))
}

pub fn is_hall_name(tokens: &[Token]) -> bool {
    let joined = joined_surface(tokens);
    semantic_class::ends_with_class(&joined, SemClass::HallName)
}

pub fn is_kin_suffix(token: &Token) -> bool {
    token.is(pos::NOUN) && semantic_class::has_sym(token.surface.sym(), SemClass::SiblingNoun)
}

pub fn is_name_chunk_member(token: &Token) -> bool {
    (token.is(pos::NOUN_COMMON) || token.is(pos::NOUN_PROPER_GENERAL) || token.is(pos::PREFIX))
        && token.surface.as_ref() != "御"
        && !is_kin_suffix(token)
        && token.surface.chars().count() == 1
        && token.surface.chars().all(is_unified_kanji)
}

pub(super) const NATIVE_GOSHU: &str = "和";

fn may_be_name_chunk_member(token: &Token) -> bool {
    is_name_chunk_member(token)
        || (!token.is(pos::NOUN_PROPER_PERSON) && is_fallback_kanji_run(&token.surface, 1..=4))
}

fn may_open_name_chunk(tokens: &[Token], offset: usize) -> bool {
    let Some([first, second]) = tokens.get(offset..offset + 2) else {
        return false;
    };
    may_be_name_chunk_member(first)
        && may_be_name_chunk_member(second)
        && (first.surface.chars().count() == 1 || second.surface.chars().count() == 1)
        && !(offset > 0 && is_name_chunk_member(&tokens[offset - 1]))
}

pub fn sino_name_chunk_at(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<(String, usize)> {
    let observed = crate::transfer::rule_log::enabled()
        || crate::transfer::pattern_trace::enabled();
    if !observed && !may_open_name_chunk(tokens, offset) {
        return None;
    }
    let unread = |t: &Token| {
        !t.is(pos::NOUN_PROPER_PERSON)
            && sino_fallback_reading(t).is_some()
            && peek_content_word(dictionary, t).is_none()
    };
    let candidate = |t: &Token| unread(t) || is_name_chunk_member(t);
    if offset > 0 && candidate(&tokens[offset - 1]) {
        return None;
    }
    let mut end = offset;
    let mut surface = String::new();
    let mut has_unread = false;
    let mut long_tokens = 0;
    while let Some(token) = tokens.get(end)
        && candidate(token)
    {
        has_unread |= unread(token);
        long_tokens += usize::from(token.surface.chars().count() > 1);
        surface.push_str(&token.surface);
        end += 1;
    }
    let (stem, tail) = split_honorific_tail(&surface, HimeTail::Keep).unwrap_or((&surface, ""));
    let count = stem.chars().count();
    if end - offset < 2
        || !has_unread
        || long_tokens > 1
        || !(if tail.is_empty() { 2..=4 } else { 1..=4 }).contains(&count)
        || tokens.get(end).is_some_and(|next| !is_name_honorific(next) && !is_kin_suffix(next))
    {
        return None;
    }
    sino_word_reading(stem).map(|korean| (format!("{korean}{tail}"), end - offset))
}

const COMPOUND_CHUNK_CHARS: RangeInclusive<usize> = 2..=4;

fn is_compound_chunk_member(token: &Token) -> bool {
    (token.is(pos::NOUN_COMMON)
        || token.is(pos::NOUN_PROPER_GENERAL)
        || token.is(pos::SUFFIX_NOMINAL_GENERAL))
        && !token.is(pos::NOUN_NUMERAL)
        && !is_kin_suffix(token)
        && !is_name_honorific(token)
        && !token.surface.starts_with('何')
        && token.surface.chars().count() == 1
        && token.surface.chars().all(is_unified_kanji)
        && !is_sino_reading_excluded(&token.surface, SinoExcludeScope::Fallback)
}

fn is_marked_run(span: &[Token]) -> bool {
    span.first().is_some_and(|first| first.is(pos::SUFFIX))
        || span.iter().any(is_adverbial_or_counter_member)
}

fn repeats_one_kanji(span: &[Token]) -> bool {
    span.iter().all(|token| token.surface == span[0].surface)
}

fn stands_between_non_kanji(tokens: &[Token], offset: usize, end: usize) -> bool {
    let is_kanji = |c: Option<char>| c.is_some_and(is_unified_kanji_or_repeat_mark);
    let previous = offset.checked_sub(1).and_then(|index| tokens[index].surface.chars().last());
    let next = tokens.get(end).and_then(|token| token.surface.chars().next());
    !is_kanji(previous) && !is_kanji(next)
}

fn is_adverbial_or_counter_member(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        || token.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
        || token.is(pos::SUFFIX_NOMINAL_COUNTER)
}

const LONG_CHUNK_MIN_TOKENS: usize = 3;

fn is_short_native_ended_run(span: &[Token]) -> bool {
    span.len() < LONG_CHUNK_MIN_TOKENS
        && span.last().is_some_and(|last| last.goshu == NATIVE_GOSHU)
}

fn follows_numeral(tokens: &[Token], offset: usize) -> bool {
    offset.checked_sub(1).is_some_and(|previous| {
        tokens[previous].is(pos::NOUN_NUMERAL) || is_arabic_digit_token(&tokens[previous])
    })
}

fn is_sino_gloss_stem(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON)
        && !token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !token.is(pos::NOUN_NUMERAL)
        && token.goshu == "漢"
        && token.surface.chars().count() >= 2
        && token.surface.chars().all(is_unified_kanji)
        && !token.surface.starts_with('何')
        && !is_sino_reading_excluded(&token.surface, SinoExcludeScope::Fallback)
}

fn sino_gloss_tail_chunk_at(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<(String, usize)> {
    let stem_token = &tokens[offset];
    let tail_token = tokens.get(offset + 1)?;
    if !is_sino_gloss_stem(stem_token)
        || !is_compound_chunk_member(tail_token)
        || tail_token.goshu == NATIVE_GOSHU
        || tokens.get(offset + 2).is_some_and(|next| next.surface.chars().all(is_unified_kanji_or_repeat_mark))
        || follows_numeral(tokens, offset)
    {
        return None;
    }
    let span = &tokens[offset..offset + 2];
    if lookup_compound_entry(dictionary, span, WordRole::Open).is_some() {
        return None;
    }
    let stem = default_word(dictionary, stem_token);
    if stem.unknown || stem.korean.contains(' ') {
        return None;
    }
    let stem_korean = match context_gloss_holding_next(dictionary, stem_token, tail_token) {
        Some(holder) => match sino_present_gloss(dictionary, stem_token) {
            Some(present) => present,
            None => return Some((holder.to_owned(), 2)),
        },
        None => stem.korean,
    };
    let syllables = sino_word_syllables(&tail_token.surface)?;
    let gloss_is_sino = peek_content_word(dictionary, tail_token)
        .is_none_or(|entry| entry.korean == syllables);
    if !gloss_is_sino {
        return None;
    }
    let suffix = spaced_bound_suffix(tail_token, &stem_token.surface)
        .or_else(|| sino_suffix_text(tail_token, &stem_korean));
    let tail = match suffix {
        Some(text) => text.to_owned(),
        None => syllables,
    };
    Some((format!("{stem_korean}{tail}"), 2))
}

const HOMOPHONE_CANDIDATE_LIMIT: usize = 4000;
const COMMON_NOUN_POS: &str = "名詞-普通名詞-一般";

type HanjaByReading = crate::fast_hash::HashMap<String, Vec<char>>;

fn hanja_by_reading(word_initial: bool) -> &'static HanjaByReading {
    static RAW: std::sync::OnceLock<HanjaByReading> = std::sync::OnceLock::new();
    static INITIAL: std::sync::OnceLock<HanjaByReading> = std::sync::OnceLock::new();
    let cell = if word_initial { &INITIAL } else { &RAW };
    cell.get_or_init(|| {
        let mut index = HanjaByReading::default();
        for (&hanja, reading) in hanja_reading_table() {
            let key = if word_initial {
                initial_sound_law(reading).unwrap_or_else(|| (*reading).to_owned())
            } else {
                (*reading).to_owned()
            };
            index.entry(key).or_default().push(hanja);
        }
        index
    })
}

fn hanjas_of_syllable(word_initial: bool, syllable: char) -> Option<&'static Vec<char>> {
    let mut buffer = [0u8; 4];
    hanja_by_reading(word_initial).get(&*syllable.encode_utf8(&mut buffer))
}

fn homophone_candidates_fit(korean: &str) -> bool {
    let mut count = 1usize;
    for (position, syllable) in korean.chars().enumerate() {
        let Some(hanjas) = hanjas_of_syllable(position == 0, syllable) else {
            return false;
        };
        if count * hanjas.len() > HOMOPHONE_CANDIDATE_LIMIT {
            return false;
        }
        count *= hanjas.len();
    }
    true
}

fn any_homophone_in_dictionary(
    dictionary: &Dictionary,
    surface: &str,
    korean: &str,
    remaining: std::str::Chars<'_>,
    position: usize,
    candidate: &mut String,
) -> bool {
    let mut rest = remaining;
    let Some(syllable) = rest.next() else {
        return candidate.as_str() != surface
            && dictionary.may_hold_word(candidate)
            && dictionary
                .lookup(candidate, COMMON_NOUN_POS)
                .is_some_and(|entry| entry.korean == korean);
    };
    let Some(hanjas) = hanjas_of_syllable(position == 0, syllable) else {
        return false;
    };
    let kept = candidate.len();
    for &hanja in hanjas {
        candidate.push(hanja);
        if (rest.as_str().is_empty() || dictionary.may_start_long_word(candidate))
            && any_homophone_in_dictionary(
                dictionary,
                surface,
                korean,
                rest.clone(),
                position + 1,
                candidate,
            )
        {
            return true;
        }
        candidate.truncate(kept);
    }
    false
}

fn is_homophone_of_dictionary_word(dictionary: &Dictionary, surface: &str, korean: &str) -> bool {
    homophone_candidates_fit(korean)
        && any_homophone_in_dictionary(
            dictionary,
            surface,
            korean,
            korean.chars(),
            0,
            &mut String::new(),
        )
}

const COINED_HEAD_MAX_CHARS: usize = 2;

fn surface_has_noun_class(token: &Token, wanted: &[NounClass]) -> bool {
    let classes = noun_classes(&token.surface, COMMON_NOUN_POS);
    classes.iter().any(|class| wanted.contains(class))
}

fn is_coined_term_head(token: &Token) -> bool {
    let count = token.surface.chars().count();
    token.is(pos::NOUN_PROPER_PERSON)
        && count <= COINED_HEAD_MAX_CHARS
        && (count == 1 || !token.is(pos::NOUN_PROPER_PERSON_SURNAME))
        && token.surface.chars().all(is_unified_kanji)
}

fn is_coined_term_suffix(token: &Token) -> bool {
    token.is(pos::SUFFIX_NOMINAL_GENERAL)
        || token.is(pos::SUFFIX_NOMINAL_COUNTER)
        || (surface_has_noun_class(token, &[NounClass::Material])
            && !surface_has_noun_class(token, &[NounClass::Place]))
}

fn is_coined_term_piece(token: &Token) -> bool {
    (is_coined_term_suffix(token)
        || token.is(pos::NOUN_COMMON)
        || token.is(pos::NOUN_PROPER_GENERAL))
        && !token.is(pos::NOUN_NUMERAL)
        && !is_kin_suffix(token)
        && !is_name_honorific(token)
        && token.surface.chars().count() == 1
        && token.surface.chars().all(is_unified_kanji)
}

fn ends_coined_term(head: &Token, tail: &Token) -> bool {
    let names_a_person = surface_has_noun_class(tail, &[NounClass::Person, NounClass::Group])
        || (head.surface.chars().count() == 1
            && semantic_class::has_sym(tail.surface.sym(), SemClass::PersonSuffix));
    !names_a_person
        && (surface_has_noun_class(tail, &[NounClass::Material, NounClass::Place])
            || sino_suffix_text(tail, "").is_some())
}

fn coined_term_chunk_at(tokens: &[Token], offset: usize) -> Option<(String, usize)> {
    let head = tokens.get(offset).filter(|token| is_coined_term_head(token))?;
    if offset > 0 && tokens[offset - 1].is(pos::NOUN_PROPER_PERSON) {
        return None;
    }
    let run = tokens[offset + 1..].iter().take_while(|token| is_coined_term_piece(token)).count();
    let end = offset + 1 + run;
    if run == 0
        || !is_coined_term_suffix(&tokens[offset + 1])
        || !ends_coined_term(head, &tokens[end - 1])
        || tokens.get(end).is_some_and(|next| {
            is_name_honorific(next) || is_kin_suffix(next) || next.is(pos::NOUN_PROPER_PERSON)
        })
    {
        return None;
    }
    let korean = sino_word_reading(&joined_surface(&tokens[offset..end]))?;
    Some((korean, end - offset))
}

pub fn sino_compound_chunk_at(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<(String, usize)> {
    if let Some(chunk) = coined_term_chunk_at(tokens, offset) {
        return Some(chunk);
    }
    let (korean, consumed) = sino_compound_chunk_raw(dictionary, tokens, offset)?;
    let surface = joined_surface(&tokens[offset..offset + consumed]);
    if is_homophone_of_dictionary_word(dictionary, &surface, &korean) {
        return None;
    }
    Some((korean, consumed))
}

fn sino_compound_chunk_raw(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<(String, usize)> {
    if follows_numeral(tokens, offset) {
        return None;
    }
    if let Some(chunk) = sino_gloss_tail_chunk_at(dictionary, tokens, offset) {
        return Some(chunk);
    }
    let run = tokens[offset..].iter().take_while(|t| is_compound_chunk_member(t)).count();
    let span = &tokens[offset..offset + run];
    if !COMPOUND_CHUNK_CHARS.contains(&run)
        || is_short_native_ended_run(span)
        || (is_marked_run(span)
            && (run < LONG_CHUNK_MIN_TOKENS
                || repeats_one_kanji(span)
                || !stands_between_non_kanji(tokens, offset, offset + run)))
    {
        return None;
    }
    let has_inner_entry = (1..run - 1).any(|start| {
        (start + 2..=run)
            .any(|end| lookup_compound_entry(dictionary, &span[start..end], WordRole::Open).is_some())
    });
    if has_inner_entry {
        return None;
    }
    let (stem_tokens, last) = span.split_at(run - 1);
    let stem = joined_surface(stem_tokens);
    let stem_reading = sino_word_reading(&stem)?;
    let suffix = spaced_bound_suffix(&last[0], &stem)
        .or_else(|| sino_suffix_text(&last[0], &stem_reading));
    let tail = match suffix {
        Some(text) => text.to_owned(),
        None => sino_word_syllables(&last[0].surface)?,
    };
    Some((format!("{stem_reading}{tail}"), run))
}

fn is_given_name_piece(token: &Token) -> bool {
    token.is(pos::NOUN_PROPER_PERSON) && !token.is(pos::NOUN_PROPER_PERSON_SURNAME)
}

fn chinese_split_given(tokens: &[Token], offset: usize) -> Option<&[Token]> {
    let surname = tokens.get(offset)?;
    let symbol = surname.surface.sym();
    let following = &tokens[offset + 1..];
    let given_len = if semantic_class::has_sym(symbol, SemClass::ChineseDoubleSurname)
        && surname.is(pos::NOUN)
    {
        following.iter().take(1).take_while(|token| token.is(pos::NOUN)).count()
    } else if semantic_class::has_sym(symbol, SemClass::ChineseExclusiveSurname)
        && surname.is(pos::NOUN_PROPER_PERSON_SURNAME)
    {
        following.iter().take_while(|token| is_given_name_piece(token)).count()
    } else {
        0
    };
    let given = &following[..given_len];
    let kanji_count: usize = given.iter().map(|token| token.surface.chars().count()).sum();
    let is_kanji_given = given
        .iter()
        .all(|token| !token.is(pos::NOUN_NUMERAL) && token.surface.chars().all(is_unified_kanji));
    ((1..=2).contains(&kanji_count) && is_kanji_given).then_some(given)
}

pub fn chinese_split_name(tokens: &[Token], offset: usize) -> Option<(String, usize)> {
    let given = chinese_split_given(tokens, offset)?;
    let full = format!("{}{}", tokens[offset].surface, joined_surface(given));
    sino_name_reading(&full).map(|korean| (korean, 1 + given.len()))
}

const KOREAN_GIVEN_KANJI: usize = 2;

fn is_korean_given_piece(token: &Token) -> bool {
    let is_single_noun = token.surface.chars().count() == 1
        && (token.is(pos::NOUN) || token.is(pos::SUFFIX))
        && !token.is(pos::NOUN_NUMERAL)
        && !is_name_honorific(token);
    (is_single_noun || is_given_name_piece(token))
        && token.surface.chars().all(is_unified_kanji)
        && !is_sino_reading_excluded(&token.surface, SinoExcludeScope::Fallback)
}

fn is_japanese_given_name(token: &Token) -> bool {
    let tail = token.surface.char_indices().next_back().filter(|&(at, _)| at > 0);
    is_given_name_piece(token)
        && tail.is_some_and(|(at, _)| semantic_class::has(&token.surface[at..], SemClass::JapaneseGivenTail))
}

pub fn korean_split_name(tokens: &[Token], offset: usize) -> Option<(String, usize)> {
    let surname = tokens.get(offset)?;
    if !surname.is(pos::NOUN_PROPER_PERSON_SURNAME)
        || !semantic_class::has_sym(surname.surface.sym(), SemClass::KoreanSurname)
    {
        return None;
    }
    let following = &tokens[offset + 1..];
    let given = &following[..following.iter().take_while(|token| is_korean_given_piece(token)).count()];
    let end = offset + 1 + given.len();
    let full = joined_surface(&tokens[offset..end]);
    let called = tokens.get(end).is_some_and(calls_a_person);
    if given.iter().any(is_japanese_given_name)
        || full.chars().count() != 1 + KOREAN_GIVEN_KANJI
        || !(called || stands_between_non_kanji(tokens, offset, end))
    {
        return None;
    }
    let is_person = called
        || given.iter().any(is_given_name_piece)
        || !given.iter().any(|token| token.is(pos::SUFFIX));
    let korean = if is_person {
        format!("{}{}", korean_surname_reading(&surname.surface)?, korean_given_reading(&joined_surface(given))?)
    } else {
        sino_name_reading(&full)?
    };
    Some((korean, end - offset))
}

fn calls_a_person(token: &Token) -> bool {
    is_name_honorific(token)
        || token.is(pos::NOUN)
            && [SemClass::NameTitle, SemClass::RoleTitle]
                .into_iter()
                .any(|class| semantic_class::has_sym(token.surface.sym(), class))
}

fn korean_surname_reading(surname: &str) -> Option<String> {
    let as_surname = hanja_variant_readings(surname.chars().next()?).first();
    as_surname.map(|reading| reading.to_string()).or_else(|| sino_name_reading(surname))
}

fn korean_given_reading(given: &str) -> Option<String> {
    let mut reading = String::new();
    for syllable in sino_name_reading(given)?.chars() {
        push_word_syllable(&mut reading, syllable.encode_utf8(&mut [0; 4]));
    }
    Some(reading)
}

pub fn is_suffix_name_before_honorific(name: &str, honorific: &Token) -> bool {
    is_name_honorific(honorific) && reference_name(name, &honorific.surface).is_some()
}

const NOT_UNLISTED_NAME_CLASSES: [SemClass; 3] =
    [SemClass::Person, SemClass::PersonPronoun, SemClass::NonNameBeforeHonorific];

fn is_go_prefix_lemma_base(token: &Token) -> bool {
    token.is(pos::PREFIX) && token.lemma_base() == "御"
}

fn is_non_name_word(word: &str) -> bool {
    semantic_class::has_any(word, &NOT_UNLISTED_NAME_CLASSES)
}

fn is_adverbial_or_adjectival_noun(token: &Token) -> bool {
    token.is(pos::ADVERBIAL_OR_ADJECTIVAL_CAPABLE)
}

fn is_unlisted_name_candidate(token: &Token) -> bool {
    token.is(pos::NOUN)
        && !token.is(pos::NOUN_PROPER_PERSON)
        && !is_adverbial_or_adjectival_noun(token)
        && !is_non_name_word(token.surface.as_ref())
        && !is_non_name_word(token.lemma_base())
        && token.goshu != "外"
}

pub fn is_katakana_numeral_name(tokens: &[Token], offset: usize) -> bool {
    let previous = offset.checked_sub(1).map(|index| &tokens[index]);
    is_katakana_spelling(tokens[offset].surface.as_ref())
        && tokens.get(offset + 1).is_some_and(is_name_reading_suffix)
        && !previous.is_some_and(|token| token.is(pos::NOUN))
        && unlisted_name_reading(&tokens[offset..=offset], previous).is_some()
}

fn unlisted_name_token_reading(token: &Token) -> Option<String> {
    let surface = token.surface.as_ref();
    if is_katakana_spelling(surface) {
        return unknown_kana_reading(token, KanaSpelling::PersonName);
    }
    if is_hiragana_text(surface) {
        return crate::kana::transliterate_name(surface, &token.pron);
    }
    let kana = standard_name_kana(token);
    if token.is(pos::NOUN_NUMERAL) || !is_katakana_spelling(kana) {
        return None;
    }
    crate::kana::transliterate_name(kana, &token.pron)
}

fn standard_name_kana(token: &Token) -> &str {
    if token.surface.chars().count() == 1 && is_katakana_spelling(token.lemma_kana.as_ref()) {
        token.lemma_kana.as_ref()
    } else {
        token.kana.as_ref()
    }
}

fn is_plain_hiragana_cell(span: &[Token], suffix: &Token) -> bool {
    semantic_class::has_any_sym(suffix.surface.sym(), &[SemClass::PlainHonorific])
        && span.iter().all(|token| is_hiragana_text(token.surface.as_ref()))
}

fn is_name_reading_suffix(token: &Token) -> bool {
    is_name_honorific(token)
        && !semantic_class::has_any_sym(token.surface.sym(), &[SemClass::FormalHonorific])
}

fn unlisted_name_reading(tokens: &[Token], previous: Option<&Token>) -> Option<String> {
    if previous.is_some_and(is_go_prefix_lemma_base)
        || !tokens.iter().all(is_unlisted_name_candidate)
        || tokens.iter().all(|token| token.is(pos::NOUN_PROPER))
        || is_non_name_word(&joined_surface(tokens))
    {
        return None;
    }
    tokens.iter().map(unlisted_name_token_reading).collect()
}

const FUSED_SAMA: &str = "さま";
const CLAN_HOUSE: &str = "家門";
pub const NAME_RUN_MAX_TOKENS: usize = 4;
const UNIT_NAME_MIN_TOKENS: usize = 2;

pub struct CalledName<'t> {
    pub spelling: Cow<'t, str>,
    pub korean: Cow<'static, str>,
    pub consumed: usize,
    pub has_fused_title: bool,
    pub is_unit_reading: bool,
}

fn follows_honorific_prefix(tokens: &[Token], offset: usize) -> bool {
    offset
        .checked_sub(1)
        .is_some_and(|index| semantic_class::has_sym(tokens[index].surface.sym(), SemClass::HonorificPrefixSurface))
}

fn fused_title_name(token: &Token) -> Option<CalledName<'_>> {
    let spelling = token.surface.strip_suffix(FUSED_SAMA)?;
    let korean = reference_name(spelling, FUSED_SAMA)?;
    Some(CalledName {
        spelling: spelling.into(),
        korean: korean.into(),
        consumed: 1,
        has_fused_title: true,
        is_unit_reading: false,
    })
}

fn names_the_bearer(next: &Token) -> bool {
    is_name_honorific(next) || next.surface.as_ref() == CLAN_HOUSE
}

fn is_prefixed_person_word(tokens: &[Token]) -> bool {
    matches!(tokens, [prefix, person, ..] if prefix.is(pos::PREFIX) && is_non_name_word(person.lemma_base()))
}

pub fn suffix_name_at<'t>(
    dictionary: &Dictionary,
    tokens: &'t [Token],
    offset: usize,
) -> Option<CalledName<'t>> {
    if follows_non_name_noun(tokens, offset)
        || follows_honorific_prefix(tokens, offset)
        || is_prefixed_person_word(&tokens[offset..])
    {
        return None;
    }
    fused_title_name(tokens.get(offset)?).or_else(|| {
        (1..=NAME_RUN_MAX_TOKENS).find_map(|consumed| {
            let honorific = tokens.get(offset + consumed).filter(|next| names_the_bearer(next))?;
            let spelling = joined_surface(&tokens[offset..offset + consumed]);
            let korean = reference_name(&spelling, &honorific.surface)?;
            let is_one_word = dictionary.has_compound_key(&format!("{spelling}{}", honorific.surface));
            (!is_one_word).then_some(CalledName {
                spelling,
                korean: korean.into(),
                consumed,
                has_fused_title: false,
                is_unit_reading: false,
            })
        })
        .or_else(|| unit_read_name_at(dictionary, tokens, offset))
    })
}

fn is_unit_name_char(character: char) -> bool {
    is_unified_kanji_or_repeat_mark(character) || character == NAME_JOINING_KANA
}

fn is_unit_name_piece(token: &Token) -> bool {
    let mut characters = token.surface.chars();
    characters.next().is_some_and(is_unit_name_char)
        && characters.next().is_none()
        && !token.is(pos::NOUN_PROPER_PERSON)
}

fn counts_something(pieces: &[Token]) -> bool {
    pieces.windows(2).any(|pair| {
        pair[0].is(pos::NOUN_NUMERAL) && (pair[1].is(pos::SUFFIX) || is_counter_word(&pair[1]))
    })
}

fn is_unit_name_honorific(token: &Token) -> bool {
    (token.is(pos::SUFFIX) || token.is(pos::NOUN))
        && semantic_class::has_sym(token.surface.sym(), SemClass::UnitNameHonorific)
}

fn closes_kin_or_title_word(pieces: &[Token]) -> bool {
    let is_title = |token: &Token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::NameHonorificSuffix)
    };
    pieces.iter().skip(1).any(is_title)
        || pieces.last().is_some_and(|token| {
            semantic_class::has_any_sym(
                token.surface.sym(),
                &[SemClass::SiblingNoun, SemClass::KinEndingNoun],
            )
        })
}

fn unit_read_name_at<'t>(
    dictionary: &Dictionary,
    tokens: &'t [Token],
    offset: usize,
) -> Option<CalledName<'t>> {
    let previous = offset.checked_sub(1).map(|index| &tokens[index]);
    let continues_run = previous
        .and_then(|token| token.surface.chars().next_back())
        .is_some_and(is_unit_name_char);
    if continues_run {
        return None;
    }
    let consumed = (UNIT_NAME_MIN_TOKENS..=NAME_RUN_MAX_TOKENS)
        .find(|&count| tokens.get(offset + count).is_some_and(is_unit_name_honorific))?;
    let pieces = &tokens[offset..offset + consumed];
    let could_be_name = pieces.iter().all(is_unit_name_piece)
        && !counts_something(pieces)
        && !closes_kin_or_title_word(pieces);
    if !could_be_name {
        return None;
    }
    let spelling = joined_surface(pieces);
    let honorific = &tokens[offset + consumed].surface;
    let is_word = is_non_name_word(&spelling)
        || dictionary.has_compound_key(&spelling)
        || dictionary.has_compound_key(&format!("{spelling}{honorific}"));
    if is_word {
        return None;
    }
    if let Some(known) = dictionary.lookup_gap(&spelling, &pieces[pieces.len() - 1].pos) {
        let korean = known.korean.to_owned().into();
        return Some(CalledName { spelling, korean, consumed, has_fused_title: false, is_unit_reading: false });
    }
    let korean = reading_by_units(&spelling)?.into();
    Some(CalledName { spelling, korean, consumed, has_fused_title: false, is_unit_reading: true })
}

const LETTER_NAME_MIN_CHARS: usize = 2;

pub fn is_letter_name_piece(token: &Token) -> bool {
    let is_listed_person = token.is(pos::NOUN_PROPER_PERSON) && token.surface.chars().count() > 1;
    (token.is(pos::NOUN) || token.is(pos::PREFIX) || token.is(pos::SUFFIX))
        && !token.is(pos::NOUN_PROPER_PLACE)
        && !is_listed_person
        && token.surface.chars().all(is_unified_kanji_or_repeat_mark)
}

fn is_unlisted_letter(dictionary: &Dictionary, token: &Token) -> bool {
    match token.surface.chars().count() {
        1 => token.is(pos::NOUN),
        _ => !dictionary.has_word(&token.surface),
    }
}

fn spells_no_word(dictionary: &Dictionary, pieces: &[Token]) -> bool {
    let is_number = pieces.iter().all(|token| token.is(pos::NOUN_NUMERAL));
    if is_number || counts_something(pieces) || !pieces.iter().all(is_letter_name_piece) {
        return false;
    }
    let spelling = joined_surface(pieces);
    let Some(last) = pieces.last() else { return false };
    spelling.chars().count() >= LETTER_NAME_MIN_CHARS
        && !is_non_name_word(&spelling)
        && !dictionary.has_compound_key(&spelling)
        && dictionary.lookup_gap(&spelling, &last.pos).is_none()
        && pieces.iter().any(|token| is_unlisted_letter(dictionary, token))
}

pub fn names_a_body(dictionary: &Dictionary, pieces: &[Token]) -> bool {
    let holds_word = pieces
        .iter()
        .any(|token| token.surface.chars().count() > 1 && dictionary.has_word(&token.surface));
    let holds_name_letter = || {
        pieces
            .iter()
            .any(|token| token.is(pos::NOUN_PROPER) && is_unlisted_letter(dictionary, token))
    };
    spells_no_word(dictionary, pieces) && (!holds_word || holds_name_letter())
}

fn is_dictionary_common_noun(dictionary: &Dictionary, token: &Token) -> bool {
    token.is(pos::NOUN_COMMON) && peek_content_word(dictionary, token).is_some()
}

const CONTENT_WORD_CLASSES: PosClass = pos::NOUN_COMMON
    .union(pos::VERB)
    .union(pos::ADJECTIVE)
    .union(pos::ADJECTIVAL_NOUN)
    .union(pos::ADVERB);

fn is_dictionary_content_word(dictionary: &Dictionary, token: &Token) -> bool {
    token.is(CONTENT_WORD_CLASSES) && peek_content_word(dictionary, token).is_some()
}

fn is_common_word_pieces<'t>(
    dictionary: &Dictionary,
    pieces: impl Iterator<Item = &'t Token> + Clone,
) -> bool {
    pieces.clone().all(|token| is_dictionary_content_word(dictionary, token))
        && pieces.clone().any(|token| token.surface.chars().count() >= 2)
}

const COMPOUND_PIECE_MIN_CHARS: usize = 3;

pub fn is_word_compound_pieces<'t>(
    dictionary: &Dictionary,
    mut pieces: impl Iterator<Item = &'t Token>,
) -> bool {
    pieces.all(|token| {
        token.surface.chars().count() >= COMPOUND_PIECE_MIN_CHARS
            && is_dictionary_content_word(dictionary, token)
    })
}

fn is_common_word_span(dictionary: &Dictionary, span: &[Token], suffix: &Token) -> bool {
    match span {
        [token] => {
            is_dictionary_common_noun(dictionary, token)
                && (semantic_class::has_any_sym(suffix.surface.sym(), &[SemClass::TitleHonorific])
                    || (token.surface.chars().count() >= 3 && !is_katakana_spelling(token.surface.as_ref())))
        }
        _ => is_common_word_pieces(dictionary, span.iter()),
    }
}

pub fn unlisted_suffix_name_at(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<(String, usize)> {
    let previous = offset.checked_sub(1).map(|index| &tokens[index]);
    if follows_non_name_noun(tokens, offset) {
        return None;
    }
    (1..=3).find_map(|k| {
        let next = tokens.get(offset + k)?;
        if !is_name_reading_suffix(next) {
            return None;
        }
        let span = tokens.get(offset..offset + k)?;
        if is_plain_hiragana_cell(span, next) || is_common_word_span(dictionary, span, next) {
            return None;
        }
        let name = unlisted_name_reading(span, previous)?;
        Some((name, k))
    })
}

fn is_split_name_piece(token: &Token) -> bool {
    !token.is(pos::NOUN_NUMERAL) && token.surface.chars().all(is_unified_kanji_or_repeat_mark)
}

pub fn listed_split_name_at(tokens: &[Token], offset: usize) -> Option<(&'static str, usize)> {
    if follows_non_name_noun(tokens, offset) {
        return None;
    }
    let pieces = tokens[offset..].iter().take(NAME_RUN_MAX_TOKENS).take_while(|token| is_split_name_piece(token)).count();
    (2..=pieces)
        .rev()
        .filter(|consumed| !continues_noun_compound(tokens.get(offset + consumed)))
        .find_map(|consumed| {
            name_without_title(&joined_surface(&tokens[offset..offset + consumed])).map(|korean| (korean, consumed))
        })
}

pub fn listed_name_ends_before(tokens: &[Token], end: usize, chosen: &str) -> bool {
    (1..=NAME_RUN_MAX_TOKENS.min(end)).any(|consumed| {
        let offset = end - consumed;
        let pieces = &tokens[offset..end];
        !follows_non_name_noun(tokens, offset) && is_listed_as_name(pieces, chosen)
    })
}

fn is_listed_as_name(pieces: &[Token], chosen: &str) -> bool {
    if pieces.iter().any(|token| token.is(pos::NOUN_PROPER_PLACE))
        || (pieces.len() > 1 && !pieces.iter().all(is_split_name_piece))
    {
        return false;
    }
    let spelling = joined_surface(pieces);
    name_without_title(&spelling).is_some() || listed_form(&spelling) == Some(chosen)
}

fn follows_non_name_noun(tokens: &[Token], offset: usize) -> bool {
    offset
        .checked_sub(1)
        .map(|index| &tokens[index])
        .is_some_and(|token| token.is(pos::NOUN) && !token.is(pos::NOUN_PROPER_PERSON_SURNAME))
}

fn continues_noun_compound(next: Option<&Token>) -> bool {
    next.is_some_and(|token| token.is(pos::NOUN) || token.is(pos::SUFFIX) || token.is(pos::PREFIX))
}

fn honorific_forms_word(dictionary: &Dictionary, tokens: &[Token], honorific_at: usize) -> bool {
    let Some(next) = tokens.get(honorific_at + 1) else { return false };
    let joined = format!("{}{}", tokens[honorific_at].surface, next.surface);
    dictionary.has_word(&joined)
}

fn is_person_path_token(dictionary: &Dictionary, token: &Token) -> bool {
    token.is(pos::NOUN_PROPER_PERSON)
        && token.surface.chars().any(is_unified_kanji)
        && peek_content_word(dictionary, token).is_none()
}

fn person_token_sighting(dictionary: &Dictionary, token: &Token) -> Option<NameSighting> {
    if !is_person_path_token(dictionary, token) {
        return None;
    }
    let surface = token.surface.to_string();
    let sino_gap = || {
        lookup_gap_word(dictionary, token)
            .filter(|entry| is_sino_name_gap(token, entry.korean))
            .map(|entry| entry.korean.to_owned())
    };
    let named = kanon_reading(dictionary, token)
        .or_else(sino_gap)
        .or_else(|| kanji_person_name_reading(token));
    let (reading, kind) = match named {
        Some(reading) => (reading, SightingKind::PersonToken),
        None => (String::new(), SightingKind::UnreadPersonToken),
    };
    Some(NameSighting { surface, reading, kind })
}

fn honorific_table_name_sightings<'t>(
    dictionary: &'t Dictionary,
    tokens: &'t [Token],
) -> impl Iterator<Item = NameSighting> + 't {
    tokens
        .windows(2)
        .filter(|pair| {
            pair[0].mark.table_name == TableName::Translit
                && pair[0].is(pos::NOUN_PROPER_PERSON)
                && is_name_honorific(&pair[1])
        })
        .filter_map(|pair| {
            let row = peek_content_word(dictionary, &pair[0]).map(|entry| entry.korean.to_owned());
            let reading = row.or_else(|| kanji_person_name_reading(&pair[0]))?;
            let surface = pair[0].surface.to_string();
            Some(NameSighting { surface, reading, kind: SightingKind::Honorific })
        })
}

const LONGEST_SPLIT_SPELLING: usize = 3;

fn ends_in_katakana(token: &Token) -> bool {
    token.surface.chars().next_back().is_some_and(is_katakana_char)
}

fn starts_in_katakana(token: &Token) -> bool {
    token.surface.chars().next().is_some_and(is_katakana_char)
}

fn is_katakana_noun(token: &Token) -> bool {
    token.is(pos::NOUN) && is_katakana_spelling(&token.surface)
}

pub fn whole_katakana_word(tokens: &[Token], offset: usize) -> Option<&[Token]> {
    let rest = &tokens[offset..];
    let pieces = rest.iter().take_while(|token| is_katakana_noun(token)).count();
    let continues_word = offset.checked_sub(1).is_some_and(|at| ends_in_katakana(&tokens[at]));
    let continued = rest.get(pieces).is_some_and(starts_in_katakana);
    let is_whole = (1..=LONGEST_SPLIT_SPELLING).contains(&pieces) && !continues_word && !continued;
    is_whole.then(|| &rest[..pieces])
}

pub fn ends_like_name(tokens: &[Token], end: usize) -> bool {
    let next = tokens.get(end);
    next.is_some_and(is_name_honorific) || !continues_noun_compound(next)
}

fn name_spelling_sighting(tokens: &[Token], offset: usize) -> Option<NameSighting> {
    let word = whole_katakana_word(tokens, offset)?;
    let surface = joined_surface(word).into_owned();
    let reading = name_only_form(&surface)?.to_owned();
    let is_called = tokens.get(offset + word.len()).is_some_and(is_name_honorific);
    let kind = if is_called { SightingKind::CalledSpelling } else { SightingKind::BareSpelling };
    Some(NameSighting { surface, reading, kind })
}

fn reference_sighting(name: &CalledName<'_>) -> NameSighting {
    NameSighting {
        surface: name.spelling.to_string(),
        reading: name.korean.to_string(),
        kind: SightingKind::ReferenceName,
    }
}

fn bare_reference_sighting(token: &Token) -> Option<NameSighting> {
    let reading = listed_form(&token.surface)?.to_owned();
    Some(NameSighting { surface: token.surface.to_string(), reading, kind: SightingKind::BareReferenceName })
}

const REPEATED_RUN_MAX_TOKENS: usize = 3;
const REPEATED_NAME_MIN_STRAY_LETTERS: usize = 2;

fn stands_at_name_place(tokens: &[Token], start: usize, next: &Token) -> bool {
    if is_comma_surface(&next.surface) {
        return start.checked_sub(1).is_none_or(|before| tokens[before].is(pos::SUPPLEMENTARY_SYMBOL));
    }
    next.is_to_case_particle()
        || next.is(pos::PARTICLE) && semantic_class::has_sym(next.surface.sym(), SemClass::HaGaWoMoSurface)
}

fn is_repeatable_name(dictionary: &Dictionary, pieces: &[Token]) -> bool {
    let stray_letters = pieces
        .iter()
        .filter(|token| token.surface.chars().count() == 1 && is_unlisted_letter(dictionary, token))
        .count();
    names_a_body(dictionary, pieces)
        || stray_letters >= REPEATED_NAME_MIN_STRAY_LETTERS && spells_no_word(dictionary, pieces)
}

fn repeated_run_sighting(dictionary: &Dictionary, tokens: &[Token], end: usize) -> Option<NameSighting> {
    let next = &tokens[end];
    let before = tokens[..end].iter().rev().take(REPEATED_RUN_MAX_TOKENS);
    let start = end - before.take_while(|token| is_letter_name_piece(token)).count();
    let continues_run = start
        .checked_sub(1)
        .and_then(|previous| tokens[previous].surface.chars().next_back())
        .is_some_and(|last| is_unit_name_char(last) || is_katakana_spelling(last.encode_utf8(&mut [0; 4])));
    let is_placed = start < end && !continues_run && stands_at_name_place(tokens, start, next);
    if !is_placed || !is_repeatable_name(dictionary, &tokens[start..end]) {
        return None;
    }
    let surface = joined_surface(&tokens[start..end]).into_owned();
    let reading = listed_form(&surface)
        .map(str::to_owned)
        .or_else(|| reading_by_units(&surface))
        .or_else(|| sino_name_reading(&surface))?;
    Some(NameSighting { surface, reading, kind: SightingKind::RepeatedRun })
}

pub fn name_sightings(dictionary: &Dictionary, tokens: &[Token]) -> Vec<NameSighting> {
    let mut sightings: Vec<NameSighting> =
        tokens.iter().filter_map(|token| person_token_sighting(dictionary, token)).collect();
    sightings.extend(honorific_table_name_sightings(dictionary, tokens));
    sightings.extend((0..tokens.len()).filter_map(|offset| name_spelling_sighting(tokens, offset)));
    sightings.extend((1..tokens.len()).filter_map(|end| repeated_run_sighting(dictionary, tokens, end)));
    for offset in 0..tokens.len() {
        let called = suffix_name_at(dictionary, tokens, offset);
        if let Some(name) = called.as_ref().filter(|name| name.has_fused_title) {
            sightings.push(reference_sighting(name));
            continue;
        }
        let listed = called.map(|name| {
            let kind = if name.is_unit_reading {
                SightingKind::Honorific
            } else {
                SightingKind::ReferenceName
            };
            ((name.korean.into_owned(), name.consumed), kind)
        });
        let unlisted = || {
            unlisted_suffix_name_at(dictionary, tokens, offset).map(|name| (name, SightingKind::Honorific))
        };
        if listed.is_none() && let Some(bare) = bare_reference_sighting(&tokens[offset]) {
            sightings.push(bare);
        }
        let Some(((reading, consumed), kind)) = listed.or_else(unlisted) else { continue };
        let honorific_at = offset + consumed;
        let followed_by_honorific = tokens.get(honorific_at).is_some_and(is_name_honorific);
        if followed_by_honorific && !honorific_forms_word(dictionary, tokens, honorific_at) {
            let surface = joined_surface(&tokens[offset..offset + consumed]).into_owned();
            sightings.push(NameSighting { surface, reading, kind });
        }
    }
    sightings
}

pub fn document_name_at(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<(String, usize)> {
    let names = dictionary.document_names()?;
    let previous = offset.checked_sub(1).map(|index| &tokens[index]);
    if follows_non_name_noun(tokens, offset) || previous.is_some_and(is_go_prefix_lemma_base) {
        return None;
    }
    (1..=3).rev().find_map(|k| {
        let span = tokens.get(offset..offset + k)?;
        let is_unowned_noun =
            |token: &Token| token.is(pos::NOUN) && !is_person_path_token(dictionary, token);
        if !span.iter().all(is_unowned_noun) {
            return None;
        }
        let spelling = joined_surface(span);
        let reading = names.reading(&spelling)?;
        let next = tokens.get(offset + k);
        if next.is_some_and(|title| reads_otherwise_before(&spelling, &title.surface)) {
            return None;
        }
        let honorific_follows = next.is_some_and(is_name_reading_suffix)
            && !honorific_forms_word(dictionary, tokens, offset + k);
        (honorific_follows || !continues_noun_compound(next)).then(|| (reading.to_owned(), k))
    })
}

pub fn is_chinese_surname_kanji_run(surface: &str) -> bool {
    surface.chars().all(is_unified_kanji)
        && semantic_class::starts_with_class(surface, SemClass::ChineseSurname)
}

pub fn chinese_name_sino(token: &Token) -> Option<String> {
    let count = token.surface.chars().count();
    if token.is(pos::NOUN_PROPER_PERSON_GENERAL)
        && (2..=3).contains(&count)
        && is_chinese_surname_kanji_run(token.surface.as_ref())
    {
        return sino_name_reading(&token.surface);
    }
    None
}

pub fn hanja_reading_table() -> &'static crate::fast_hash::HashMap<char, &'static str> {
    static TABLE: std::sync::OnceLock<crate::fast_hash::HashMap<char, &'static str>> =
        std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        crate::dictionary::hanja_readings(jk_trans_text::data_source::selected_table_text(
            jk_trans_text::data_source::file::HANJA,
        ))
    })
}

pub type HanjaVariantReadings = crate::fast_hash::HashMap<char, Vec<&'static str>>;

pub static HANJA_VARIANT_READINGS: DataTable<HanjaVariantReadings> =
    DataTable::new(load_hanja_variant_readings);

fn load_hanja_variant_readings() -> Result<HanjaVariantReadings, String> {
    let mut variants = HanjaVariantReadings::default();
    for row in data_table::load_rows(&HANJA_VARIANTS)? {
        let mut characters = row.cell(0).chars();
        let (Some(hanja), None) = (characters.next(), characters.next()) else {
            return Err(row.cell_error(0, "must be a single kanji"));
        };
        let reading = row.cell(1);
        let mut syllables = reading.chars();
        let is_syllable = matches!(
            (syllables.next().and_then(crate::hangul::Syllable::from_char), syllables.next()),
            (Some(_), None)
        );
        if !is_syllable {
            return Err(row.cell_error(1, "must be a single Hangul syllable"));
        }
        let readings = variants.entry(hanja).or_default();
        if readings.contains(&reading) {
            return Err(row.cell_error(1, "an earlier row has the same reading"));
        }
        readings.push(reading);
    }
    Ok(variants)
}

pub(super) fn hanja_variant_readings(c: char) -> &'static [&'static str] {
    match HANJA_VARIANT_READINGS.get().get(&c) {
        Some(readings) => readings,
        None => &[],
    }
}

pub(super) fn is_sino_name_gap(token: &Token, gap_korean: &str) -> bool {
    token.is(pos::NOUN_PROPER_PERSON_GENERAL)
        && is_sino_word_reading(token.surface.as_ref(), gap_korean)
}

fn person_name_span_readings(span: &[Token]) -> Option<Vec<String>> {
    let mut readings = Vec::new();
    let mut offset = 0;
    while offset < span.len() {
        let (reading, consumed) = match chinese_split_name(span, offset) {
            Some(split) => split,
            None => (kanji_person_name_reading(&span[offset])?, 1),
        };
        readings.push(reading);
        offset += consumed;
    }
    (!readings.is_empty()).then_some(readings)
}

pub fn is_person_name_span_misread(span: &[Token], gap_korean: &str) -> bool {
    let Some(readings) = person_name_span_readings(span) else { return false };
    let spelled: String = gap_korean.split_whitespace().collect();
    let token_starts: Vec<usize> = readings
        .iter()
        .scan(0, |next_start, reading| {
            let start = *next_start;
            *next_start += reading.chars().count();
            Some(start)
        })
        .collect();
    let folded = |text: &str| crate::hangul::name_convention_fold(text, &token_starts);
    folded(&spelled) != folded(&readings.concat())
        && !is_sino_word_reading(&joined_surface(span), &spelled)
}

pub fn kanji_person_name_reading(token: &Token) -> Option<String> {
    if !token.is(pos::NOUN_PROPER_PERSON) {
        return None;
    }
    if !token.surface.chars().any(is_unified_kanji) {
        return None;
    }
    let lemma = token.lemma_base();
    if !is_katakana_spelling(lemma) {
        return None;
    }
    if let Some(sino) = chinese_name_sino(token) {
        return Some(sino);
    }
    crate::kana::transliterate_name(lemma, &token.pron)
}

fn person_name_span<'a>(
    dictionary: &Dictionary,
    tokens: &'a [Token],
    offset: usize,
) -> Option<&'a [Token]> {
    let is_not_person = |token: &Token| !token.is(pos::NOUN_PROPER_PERSON);
    let start = tokens[..offset].iter().rposition(is_not_person).map_or(0, |index| index + 1);
    let run_len = tokens[offset..].iter().position(is_not_person).unwrap_or(tokens.len() - offset);
    let end = offset + run_len;
    let before = start.checked_sub(1).and_then(|index| tokens.get(index));
    let noun_before = before.is_some_and(|token| token.is(pos::NOUN));
    (tokens.get(end).is_some_and(is_name_honorific)
        && !honorific_forms_word(dictionary, tokens, end)
        && !noun_before)
        .then(|| &tokens[start..end])
}

fn has_gloss_row(dictionary: &Dictionary, piece: &Token) -> bool {
    if piece.mark.table_name == TableName::Kanon || has_person_name_row(dictionary, piece) {
        return false;
    }
    let Some(reading) = kanji_person_name_reading(piece) else { return false };
    peek_content_word(dictionary, piece).is_some_and(|entry| {
        entry.korean != reading && !is_sino_word_reading(piece.surface.as_ref(), entry.korean)
    })
}

fn span_reads_as_name(dictionary: &Dictionary, span: &[Token]) -> bool {
    match span {
        [single] => !single.is(pos::NOUN_PROPER_PERSON_GENERAL),
        pieces => pieces.iter().any(|piece| has_gloss_row(dictionary, piece)),
    }
}

pub fn contextual_person_name_reading(
    dictionary: &Dictionary,
    tokens: &[Token],
    offset: usize,
) -> Option<String> {
    let token = &tokens[offset];
    if !token.is(pos::NOUN_PROPER_PERSON)
        || token.mark.table_name == TableName::Kanon
        || !person_name_span(dictionary, tokens, offset)
            .is_some_and(|span| span_reads_as_name(dictionary, span))
        || has_person_name_row(dictionary, token)
    {
        return None;
    }
    let reading = kanji_person_name_reading(token)?;
    let dictionary_agrees =
        peek_content_word(dictionary, token).is_some_and(|entry| entry.korean == reading);
    (!dictionary_agrees).then_some(reading)
}
