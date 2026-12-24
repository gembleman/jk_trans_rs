use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use jk_trans_text::kana_char::is_katakana_spelling;
use jk_trans_text::hangul::is_hangul_syllable;
use super::*;
use crate::analysis::korean_place::unit_reading_override;
use crate::token::PlaceUnit;
use crate::proper_noun::ReadingKind;

pub fn name_hanja_override(c: char) -> Option<&'static str> {
    reading_value_of_char(c)?.name_hanja
}

fn word_hanja_override(c: char) -> Option<&'static str> {
    reading_value_of_char(c)?.word_hanja
}

pub fn sino_name_reading(surface: &str) -> Option<String> {
    let table = hanja_reading_table();
    let mut text = String::new();
    for c in surface.chars() {
        text.push_str(name_hanja_override(c).or_else(|| table.get(&c).copied())?);
    }
    initial_sound_law_owned(text)
}

fn initial_sound_head(text: &str) -> Option<(usize, char)> {
    let first = text.chars().next()?;
    let syllable = crate::hangul::Syllable::from_char(first)?;
    let initial = crate::hangul::initial_sound_syllable(syllable);
    Some((first.len_utf8(), initial.to_char()))
}

pub fn initial_sound_law(text: &str) -> Option<String> {
    let (head_len, head) = initial_sound_head(text)?;
    let mut law_applied = String::with_capacity(text.len() + 3);
    law_applied.push(head);
    law_applied.push_str(&text[head_len..]);
    Some(law_applied)
}

fn initial_sound_law_owned(mut text: String) -> Option<String> {
    let (head_len, head) = initial_sound_head(&text)?;
    let mut buffer = [0u8; 4];
    text.replace_range(..head_len, head.encode_utf8(&mut buffer));
    Some(text)
}

pub fn sino_word_reading(surface: &str) -> Option<String> {
    initial_sound_law_owned(sino_word_syllables(surface)?)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum SinoExcludeScope {
    Fallback,
    LastResort,
    WagoName,
    NameContext,
}

impl SinoExcludeScope {
    fn list(self) -> CommonList {
        match self {
            Self::Fallback => CommonList::SinoExcludeFallback,
            Self::LastResort => CommonList::SinoExcludeLastResort,
            Self::WagoName => CommonList::SinoExcludeWagoName,
            Self::NameContext => CommonList::SinoExcludeNameContext,
        }
    }
}

pub fn is_sino_reading_excluded(surface: &str, scope: SinoExcludeScope) -> bool {
    scope.list().contains(surface)
}

pub fn sino_name_context_reading(surface: &str, word_initial: bool) -> Option<String> {
    if !is_fallback_kanji_run(surface, 1..=4)
        || surface.starts_with('何')
        || is_sino_reading_excluded(surface, SinoExcludeScope::NameContext)
    {
        return None;
    }
    let syllables = sino_word_syllables(surface)?;
    if word_initial { initial_sound_law_owned(syllables) } else { Some(syllables) }
}

fn negating_bu_reading(next_reading: Option<&str>) -> &'static str {
    let softens = next_reading
        .and_then(|text| text.chars().next())
        .and_then(crate::hangul::Syllable::from_char)
        .is_some_and(|syllable| matches!(syllable.cho, crate::hangul::cho::D | crate::hangul::cho::J));
    if softens { "부" } else { "불" }
}

fn ends_open_or_nieun(text: &str) -> bool {
    crate::hangul::last_syllable(text)
        .is_some_and(|last| matches!(last.jong, crate::hangul::jong::NONE | crate::hangul::jong::N))
}

fn medial_rieul_law(reading: &str) -> String {
    use crate::hangul::{Syllable, cho, jong, jung};
    const CHO_RIEUL: u8 = 5;
    const JUNG_YU: u8 = 17;
    let mut characters = reading.chars();
    let law_applied = characters.next().and_then(Syllable::from_char).filter(|syllable| {
        syllable.cho == CHO_RIEUL
            && matches!(syllable.jung, jung::YEO | JUNG_YU)
            && syllable.jong == jong::L
    });
    match law_applied {
        Some(syllable) => {
            let head = Syllable::new(cho::NG, syllable.jung, syllable.jong).to_char();
            std::iter::once(head).chain(characters).collect()
        }
        None => reading.to_owned(),
    }
}

#[derive(Clone, Copy)]
enum WordReading {
    Fixed(&'static str),
    Tabled(char, &'static str),
}

impl WordReading {
    fn syllable(self) -> &'static str {
        match self {
            Self::Fixed(syllable) | Self::Tabled(_, syllable) => syllable,
        }
    }

    fn variants(self) -> &'static [&'static str] {
        match self {
            Self::Fixed(_) => &[],
            Self::Tabled(c, _) => hanja_variant_readings(c),
        }
    }

    fn candidates(self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.syllable()).chain(self.variants().iter().copied())
    }
}

fn word_char_reading(
    c: char,
    previous: Option<char>,
    next_reading: Option<&str>,
) -> Option<WordReading> {
    match c {
        '六' if previous == Some('十') => Some(WordReading::Fixed("육")),
        '不' => Some(WordReading::Fixed(negating_bu_reading(next_reading))),
        _ => word_hanja_override(c)
            .map(WordReading::Fixed)
            .or_else(|| {
                hanja_reading_table().get(&c).map(|&syllable| WordReading::Tabled(c, syllable))
            })
            .or_else(|| name_hanja_override(c).map(WordReading::Fixed)),
    }
}

fn for_each_word_reading(surface: &str, mut visit: impl FnMut(WordReading)) -> Option<()> {
    let table = hanja_reading_table();
    let mut previous: Option<char> = None;
    let mut characters = surface.chars();
    while let Some(c) = characters.next() {
        let c = if c == '々' { previous? } else { c };
        let next_reading = characters.clone().next().and_then(|next| table.get(&next).copied());
        visit(word_char_reading(c, previous, next_reading)?);
        previous = Some(c);
    }
    Some(())
}

pub(super) fn push_word_syllable(text: &mut String, syllable: &str) {
    if ends_open_or_nieun(text) {
        text.push_str(&medial_rieul_law(syllable));
    } else {
        text.push_str(syllable);
    }
}

pub fn sino_word_syllables(surface: &str) -> Option<String> {
    let mut text = String::with_capacity(surface.len());
    for_each_word_reading(surface, |reading| push_word_syllable(&mut text, reading.syllable()))?;
    Some(text)
}

pub fn sino_word_spellings(surface: &str) -> Option<Vec<String>> {
    let mut readings = Vec::new();
    for_each_word_reading(surface, |reading| readings.push(reading))?;
    let spellings = readings.into_iter().fold(vec![String::new()], |acc, reading| {
        acc.iter()
            .flat_map(|spelled| {
                reading.candidates().map(move |syllable| {
                    let mut next = spelled.clone();
                    push_word_syllable(&mut next, syllable);
                    next
                })
            })
            .collect()
    });
    Some(spellings)
}

fn spells_sino_word(readings: &[WordReading], spelled: &mut String, korean: &str) -> bool {
    let Some((reading, rest)) = readings.split_first() else {
        return spelled.as_str() == korean;
    };
    let word_initial = spelled.is_empty();
    let kept_len = spelled.len();
    reading.candidates().any(|syllable| {
        spelled.truncate(kept_len);
        if word_initial {
            let Some(law_applied) = initial_sound_law(syllable) else {
                return false;
            };
            spelled.push_str(&law_applied);
        } else {
            push_word_syllable(spelled, syllable);
        }
        korean.starts_with(spelled.as_str()) && spells_sino_word(rest, spelled, korean)
    })
}

pub fn is_sino_word_reading(surface: &str, korean: &str) -> bool {
    let mut readings = Vec::new();
    for_each_word_reading(surface, |reading| readings.push(reading)).is_some()
        && spells_sino_word(&readings, &mut String::with_capacity(korean.len()), korean)
}

fn place_unit_reading(surface: &str) -> Option<String> {
    let table = hanja_reading_table();
    let mut text = String::new();
    for c in surface.chars() {
        text.push_str(unit_reading_override(c).or_else(|| table.get(&c).copied())?);
    }
    initial_sound_law_owned(text)
}

pub(super) fn is_fallback_kanji_run(text: &str, lengths: RangeInclusive<usize>) -> bool {
    lengths.contains(&text.chars().count()) && text.chars().all(is_unified_kanji_or_repeat_mark)
}

pub fn hanja_char_syllable(c: char) -> Option<&'static str> {
    hanja_reading_table().get(&c).copied().or_else(|| name_hanja_override(c))
}

pub fn sino_fallback_reading(token: &Token) -> Option<String> {
    if !is_fallback_kanji_run(&token.surface, 1..=4)
        || !(token.is(pos::NOUN_COMMON)
            || token.is(pos::NOUN_PROPER_GENERAL)
            || (token.is(pos::NOUN_PROPER_PERSON) && token.surface.ends_with('々'))
            || token.is(pos::SUFFIX_NOMINAL_GENERAL)
            || token.mark.place_unit.is_some()
            || token.is(pos::SUFFIX_NOMINAL_COUNTER))
        || is_sino_reading_excluded(&token.surface, SinoExcludeScope::Fallback)
        || (token.surface.starts_with('何') && token.mark.place_unit.is_none())
    {
        return None;
    }
    if token.is(pos::NOUN_PROPER_PERSON)
        && let [head, '々'] = token.surface.chars().collect::<Vec<_>>()[..]
    {
        let syllable = hanja_reading_table().get(&head).copied()?;
        return initial_sound_law(&format!("{syllable}{syllable}"));
    }
    if token.mark.place_unit == Some(PlaceUnit::ReadingOverride) {
        return place_unit_reading(&token.surface);
    }
    let hime = if token.is(pos::NOUN_PROPER) { HimeTail::Split } else { HimeTail::Keep };
    if let Some((stem, tail)) = split_honorific_tail(&token.surface, hime) {
        return sino_word_reading(stem).map(|korean| format!("{korean}{tail}"));
    }
    sino_word_reading(&token.surface)
}

pub fn sino_last_resort_reading(run: &str) -> Option<String> {
    if !is_fallback_kanji_run(run, 1..=4)
        || run.starts_with('々')
        || run.starts_with('何')
    {
        return None;
    }
    if run == "様" {
        return Some("님".to_string());
    }
    if is_sino_reading_excluded(run, SinoExcludeScope::Fallback)
        || is_sino_reading_excluded(run, SinoExcludeScope::LastResort)
    {
        return None;
    }
    sino_word_reading(run)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HimeTail {
    Split,
    Keep,
}

pub fn split_honorific_tail(surface: &str, hime: HimeTail) -> Option<(&str, &'static str)> {
    surface.char_indices().skip(1).find_map(|(at, _)| {
        let (stem, tail) = surface.split_at(at);
        let korean = reading_value(tail)?.honorific?;
        (hime == HimeTail::Split || tail != "姫").then_some((stem, korean))
    })
}

pub fn iteration_plural_reading(dictionary: &Dictionary, token: &Token) -> Option<String> {
    let mut chars = token.surface.chars();
    let (head, mark) = (chars.next()?, chars.next()?);
    if mark != '々'
        || chars.next().is_some()
        || !token.is(pos::NOUN_COMMON)
        || !semantic_class::has(&head.to_string(), SemClass::ReadingIterationPluralHead)
    {
        return None;
    }
    let single = head.to_string();
    let entry = realize_content_word(
        dictionary,
        &Token::new(&single, "名詞-普通名詞-一般", &single),
    )?;
    let korean = entry.korean;
    (!entry.spaced
        && !korean.contains([' ', '_'])
        && !entry.shape.has(GlossShape::PREDICATE)
        && korean.chars().all(is_hangul_syllable))
    .then(|| format!("{korean}들"))
}

pub fn place_name_reading(token: &Token) -> Option<String> {
    if !token.is(pos::NOUN_PROPER_PLACE) || !token.surface.chars().any(is_unified_kanji_or_repeat_mark) {
        return None;
    }
    let is_chinese_place =
        token.is(pos::NOUN_PROPER_PLACE_COUNTRY) || semantic_class::has_sym(token.surface.sym(), SemClass::ChinesePlace);
    if is_chinese_place {
        return token
            .surface
            .chars()
            .all(is_unified_kanji_or_repeat_mark)
            .then(|| sino_word_reading(&token.surface))?;
    }
    let reading =
        if is_katakana_spelling(token.lemma_base()) { token.lemma_base() } else { token.kana.as_ref() };
    if token.surface.chars().count() < 2 || !is_katakana_spelling(reading) {
        return None;
    }
    crate::kana::transliterate_kana(reading)
}

pub(super) fn table_name_reading(token: &Token) -> Option<String> {
    let reading = token.kana.as_ref();
    if token.mark.table_name == TableName::None || !is_katakana_spelling(reading) {
        return None;
    }
    crate::kana::transliterate_name(reading, &token.pron)
}

pub(super) fn kanon_reading(dictionary: &Dictionary, token: &Token) -> Option<String> {
    if token.mark.table_name != TableName::Kanon {
        return None;
    }
    let table = dictionary.proper_nouns()?;
    let entry = table.get(token.mecab_key())?;
    entry.readings().find_map(|reading| match reading.kind {
        ReadingKind::Kanon(headword) if reading.text == token.kana.as_ref() => {
            Some(headword.to_owned())
        }
        _ => None,
    })
}
