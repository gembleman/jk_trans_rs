use std::ops::Range;

use jk_trans_rules_ir::char_class::is_kanji;
use jk_trans_text::kana_char::is_katakana_spelling;

use super::hiragana_vowel;
use crate::Token;
use crate::dictionary::Dictionary;
use crate::kana::kana_to_hiragana;
use crate::proper_noun::{
    NameClass, NameClasses, ProperNounEntry, ProperNounTable, ReadingKind, TableReading,
    is_table_surface,
};
use crate::semantic_class::{self, SemClass};
use crate::token::{Pos, TableName, TokenMark, pos};
use crate::transfer::grammar::nominal_chain::{is_chinese_surname_kanji_run, is_name_honorific};
use crate::transfer::normalize::NormalizedToken;

const MAX_SIDE_TOKENS: usize = 3;
const MAX_SPAN_CHARS: usize = 16;
const SINGLE_CHAR_SPAN: usize = 1;
const SINGLE_CHAR_ANCHOR: usize = 1;
const SEED_MIN_CHARS: usize = 3;
const SEED_CONTEXT_CHARS: usize = 2;
const AGREEING_COST: usize = 0;
const CHINESE_NAME_CHARS: std::ops::RangeInclusive<usize> = 2..=4;
const NAME_GOSHU: &str = "固";
const PERSON_POS: &str = "名詞-固有名詞-人名-一般";
const PLACE_POS: &str = "名詞-固有名詞-地名-一般";
const GENERAL_POS: &str = "名詞-固有名詞-一般";
const LONG_MARK: char = 'ー';

type Controls<'a> = &'a [(Range<usize>, &'static str)];

#[derive(Clone, Copy, Eq, PartialEq)]
enum NameKind {
    Person,
    Place,
    General,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum PersonEvidence {
    NameTokens,
    HonorificAfter,
}

impl NameKind {
    fn of(classes: NameClasses, span: &[NormalizedToken], evidence: PersonEvidence) -> Self {
        let has_person_anchor = evidence == PersonEvidence::HonorificAfter
            || span.iter().any(|item| item.token.is(pos::NOUN_PROPER_PERSON));
        if has_person_anchor && classes.has(NameClass::Person) {
            Self::Person
        } else if classes.has(NameClass::Place) {
            Self::Place
        } else {
            Self::General
        }
    }

    fn pos(self) -> &'static str {
        match self {
            Self::Person => PERSON_POS,
            Self::Place => PLACE_POS,
            Self::General => GENERAL_POS,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum LookupKey {
    Raw,
    Folded,
}

struct Candidate {
    range: Range<usize>,
    chars: usize,
    classes: NameClasses,
    replacement: Option<NameReplacement>,
}

struct NameReplacement {
    range: Range<usize>,
    token: NormalizedToken,
}

fn spelling_fold(character: char) -> char {
    match character {
        'づ' => 'ず',
        'ぢ' => 'じ',
        'を' => 'お',
        other => other,
    }
}

fn extends_vowel(previous: char, current: char) -> bool {
    matches!(
        (previous, current),
        ('あ', 'あ') | ('い', 'い') | ('う', 'う') | ('え', 'え' | 'い') | ('お', 'お' | 'う')
    )
}

fn reading_key(reading: &str) -> Vec<char> {
    let mut key = Vec::with_capacity(reading.len());
    let mut vowel = None;
    for character in kana_to_hiragana(reading).chars() {
        let spelled = spelling_fold(character);
        let is_long = character == LONG_MARK
            || vowel.is_some_and(|previous| extends_vowel(previous, spelled));
        key.push(if is_long { LONG_MARK } else { spelled });
        if !is_long {
            vowel = hiragana_vowel(spelled);
        }
    }
    key
}

fn starts_at(key: &[char], at: usize, token: &[char]) -> bool {
    key.get(at..).is_some_and(|rest| rest.starts_with(token))
}

fn ends_at(key: &[char], end: usize, token: &[char]) -> Option<usize> {
    let begin = end.checked_sub(token.len())?;
    (key.get(begin..end)? == token).then_some(begin)
}

struct Alignment {
    tokens: Range<usize>,
    reading: Range<usize>,
}

impl Alignment {
    fn of(token_keys: &[Vec<char>], reading: &[char]) -> Self {
        let mut start = 0;
        let leading = token_keys
            .iter()
            .take_while(|token| {
                let is_match = !token.is_empty() && starts_at(reading, start, token);
                if is_match {
                    start += token.len();
                }
                is_match
            })
            .count();
        let mut end = reading.len();
        let rest = token_keys.get(leading..).unwrap_or_default();
        let trailing = rest
            .iter()
            .rev()
            .take_while(|token| {
                let begin = ends_at(reading, end, token).filter(|&begin| begin >= start);
                if let Some(begin) = begin.filter(|_| !token.is_empty()) {
                    end = begin;
                    return true;
                }
                false
            })
            .count();
        Self { tokens: leading..token_keys.len() - trailing, reading: start..end }
    }

    fn agrees(&self) -> bool {
        self.tokens.is_empty() && self.reading.is_empty()
    }

    fn lone_mismatch(&self) -> Option<usize> {
        (self.tokens.len() == 1 && !self.reading.is_empty()).then_some(self.tokens.start)
    }

    fn is_matched(&self, index: usize) -> bool {
        !self.tokens.contains(&index)
    }

    fn mismatch_cost(&self) -> usize {
        if self.agrees() { AGREEING_COST } else { self.tokens.len().max(1) }
    }
}

enum Fit {
    Agrees,
    Respell { token: usize, reading: String },
    Merge { tokens: Range<usize>, reading: String },
}

struct ReadingFit {
    cost: usize,
    fit: Fit,
    misreads_suffix: bool,
}

fn keys_len(keys: &[Vec<char>]) -> usize {
    keys.iter().map(Vec::len).sum()
}

struct SpanReadings<'a> {
    span: &'a [NormalizedToken],
    token_keys: Vec<Vec<char>>,
    has_unit_words: bool,
}

impl<'a> SpanReadings<'a> {
    fn new(span: &'a [NormalizedToken], classes: NameClasses) -> Self {
        let token_keys = span.iter().map(|item| reading_key(&item.token.kana)).collect();
        Self { span, token_keys, has_unit_words: classes.has_place_or_org() }
    }

    fn is_unit_word(&self, index: usize) -> bool {
        self.span.get(index).is_some_and(|item| {
            let token = &item.token;
            !token.is(pos::NOUN_PROPER) && (token.is(pos::SUFFIX) || self.has_unit_words)
        })
    }

    fn merge_extent(
        &self,
        alignment: &Alignment,
        key_length: usize,
        apart: &[bool],
    ) -> (Range<usize>, Range<usize>) {
        if alignment.tokens.is_empty() && !alignment.agrees() {
            return (0..self.span.len(), 0..key_length);
        }
        let first = apart.iter().position(|&standing| !standing).unwrap_or(apart.len());
        let end = apart.iter().rposition(|&standing| !standing).map_or(first, |index| index + 1);
        let before = keys_len(self.token_keys.get(..first).unwrap_or_default());
        let after = keys_len(self.token_keys.get(end..).unwrap_or_default());
        (first..end, before..key_length.saturating_sub(after))
    }

    fn misreads_suffix(&self, alignment: &Alignment) -> bool {
        alignment.tokens.clone().any(|index| self.is_suffix_after_place(index))
    }

    fn is_suffix_after_place(&self, index: usize) -> bool {
        let token_at = |at: usize| self.span.get(at).map(|item| &item.token);
        let is_place = |token: &Token| token.is(pos::NOUN_PROPER_PLACE);
        token_at(index).is_some_and(|token| token.is(pos::SUFFIX))
            && index.checked_sub(1).and_then(token_at).is_some_and(is_place)
    }

    fn fit_to(&self, reading: &str) -> ReadingFit {
        let key = reading_key(reading);
        let alignment = Alignment::of(&self.token_keys, &key);
        let apart: Vec<bool> = (0..self.span.len())
            .map(|index| self.is_unit_word(index) && alignment.is_matched(index))
            .collect();
        let is_forced = self
            .span
            .iter()
            .zip(&apart)
            .any(|(item, &standing)| !item.token.is(pos::NOUN_PROPER) && !standing);
        let cost = alignment.mismatch_cost();
        let misreads_suffix = self.misreads_suffix(&alignment);
        let reading_fit = |fit| ReadingFit { cost, fit, misreads_suffix };
        if !is_forced && alignment.agrees() {
            return reading_fit(Fit::Agrees);
        }
        let chars: Vec<char> = reading.chars().collect();
        let piece = |range: Range<usize>| -> String {
            chars.get(range).unwrap_or_default().iter().collect()
        };
        if !is_forced && let Some(token) = alignment.lone_mismatch() {
            return reading_fit(Fit::Respell { token, reading: piece(alignment.reading.clone()) });
        }
        let (tokens, covered) = self.merge_extent(&alignment, key.len(), &apart);
        reading_fit(Fit::Merge { tokens, reading: piece(covered) })
    }
}

enum Choice {
    Leave,
    Translit { kind: NameKind, fit: Fit },
    Kanon { kind: NameKind, reading: String },
}

fn is_person_name_honorific(token: &Token) -> bool {
    is_name_honorific(token)
        && !semantic_class::has_sym(token.surface.sym(), SemClass::TitleClanHonorific)
}

fn person_honorific_refuses(classes: NameClasses, person_honorific: bool) -> bool {
    person_honorific && !classes.has(NameClass::Person)
}

fn is_proper_name_only(classes: NameClasses) -> bool {
    classes.has_proper_name() && !classes.has(NameClass::Other)
}

impl Choice {
    fn era_reading(span: &[NormalizedToken], entry: &ProperNounEntry<'_>) -> Option<Self> {
        let is_era_kanon = |reading: &TableReading<'_>| {
            matches!(reading.kind, ReadingKind::Kanon(_)) && reading.classes.has(NameClass::Era)
        };
        let reading = entry.readings().find(is_era_kanon)?;
        let kind = NameKind::of(reading.classes, span, PersonEvidence::NameTokens);
        Some(Self::Kanon { kind, reading: reading.text.to_owned() })
    }

    fn of(
        span: &[NormalizedToken],
        entry: &ProperNounEntry<'_>,
        person_honorific: bool,
        era_context: bool,
        evidence: PersonEvidence,
    ) -> Option<Self> {
        if let Some(era) = era_context.then(|| Self::era_reading(span, entry)).flatten() {
            return Some(era);
        }
        let readings = SpanReadings::new(span, entry.classes());
        let all_kanon = entry.all_kanon();
        let mut best: Option<(usize, Self)> = None;
        for reading in entry.readings() {
            let ReadingFit { cost, fit, misreads_suffix } = readings.fit_to(reading.text);
            let agrees = cost == AGREEING_COST;
            let kind = NameKind::of(reading.classes, span, evidence);
            let refused = person_honorific_refuses(reading.classes, person_honorific);
            let trusted = !misreads_suffix && (reading.is_japanese || agrees);
            let takes_kanon = agrees || all_kanon;
            let choice = match reading.kind {
                ReadingKind::Translit if trusted => Self::Translit { kind, fit },
                ReadingKind::Kanon(_) if takes_kanon && !refused => {
                    Self::Kanon { kind, reading: reading.text.to_owned() }
                }
                ReadingKind::Kanon(_)
                    if takes_kanon && refused && trusted && reading.source_person =>
                {
                    Self::Translit { kind: NameKind::Person, fit }
                }
                ReadingKind::Leave if agrees => Self::Leave,
                _ => continue,
            };
            if best.as_ref().is_none_or(|(known, _)| cost < *known) {
                best = Some((cost, choice));
            }
            if agrees {
                break;
            }
        }
        best.map(|(_, choice)| choice)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Tier {
    AnchoredKanon,
    SeededKanon,
    Mixed,
}

impl Tier {
    fn of(entry: &ProperNounEntry<'_>, anchored: bool) -> Self {
        match (entry.all_kanon(), anchored) {
            (true, true) => Self::AnchoredKanon,
            (true, false) => Self::SeededKanon,
            (false, _) => Self::Mixed,
        }
    }
}

fn is_role_noun_tail(token: &Token) -> bool {
    token.is(pos::SUFFIX)
        || semantic_class::has_sym(token.surface.sym(), SemClass::NonNameBeforeHonorific)
}

fn reads_as_its_words(span: &[NormalizedToken], reading: &str) -> bool {
    let holds_long_word = span.iter().any(|item| item.token.surface.chars().count() > 1);
    let holds_proper_noun = span.iter().any(|item| item.token.is(pos::NOUN_PROPER));
    let spelled: String = span.iter().map(|item| item.token.lemma_kana.as_ref()).collect();
    holds_long_word && !holds_proper_noun && reading_key(&spelled) == reading_key(reading)
}

struct NameSearch<'a> {
    tokens: &'a [NormalizedToken],
    dictionary: &'a Dictionary,
    table: &'a ProperNounTable,
    controls: Controls<'a>,
}

fn is_chinese_name_path(surface: &str, chars: usize) -> bool {
    CHINESE_NAME_CHARS.contains(&chars) && is_chinese_surname_kanji_run(surface)
}

fn ranges_overlap(left: &Range<usize>, right: &Range<usize>) -> bool {
    left.start < right.end && right.start < left.end
}

fn heard_reading(source: &[NormalizedToken], reading: &str) -> String {
    let spelled: String = source.iter().map(|item| item.token.kana.as_ref()).collect();
    let is_heard = source.iter().all(|item| !item.token.pron.is_empty());
    if spelled == reading && is_heard {
        source.iter().map(|item| item.token.pron.as_ref()).collect()
    } else {
        String::new()
    }
}

fn name_token(
    surface: &str,
    kind: NameKind,
    reading: &str,
    table: TableName,
    source: &[NormalizedToken],
    key: LookupKey,
) -> Token {
    let lemma = if kind == NameKind::Person { reading } else { surface };
    let mut token = Token::new(surface, kind.pos(), lemma);
    token.kana = reading.into();
    token.lemma_kana = reading.into();
    token.pron = heard_reading(source, reading).into();
    token.goshu = NAME_GOSHU;
    token.orth_base = surface.into();
    token.mark.table_name = table;
    let raw: String = source.iter().map(|item| item.token.mecab_key()).collect();
    token.mecab_surface = (key == LookupKey::Raw && raw != surface).then(|| raw.into());
    token
}

fn replacement_for(
    range: &Range<usize>,
    span: &[NormalizedToken],
    choice: Choice,
    key: LookupKey,
) -> Option<NameReplacement> {
    match choice {
        Choice::Leave => None,
        Choice::Kanon { kind, reading } => {
            merge_replacement(range, span, 0..span.len(), kind, &reading, TableName::Kanon, key)
        }
        Choice::Translit { kind, fit } => match fit {
            Fit::Agrees => {
                let [only] = span else {
                    return None;
                };
                let token = retagged(only, kind)?;
                Some(NameReplacement { range: range.clone(), token })
            }
            Fit::Respell { token, reading } => {
                let item = span.get(token)?;
                let at = range.start + token;
                let source = std::slice::from_ref(item);
                let token = name_token(
                    &item.token.surface,
                    kind,
                    &reading,
                    TableName::Translit,
                    source,
                    key,
                );
                let token = NormalizedToken { token, source_range: item.source_range.clone() };
                Some(NameReplacement { range: at..at + 1, token })
            }
            Fit::Merge { tokens, reading } => {
                merge_replacement(range, span, tokens, kind, &reading, TableName::Translit, key)
            }
        },
    }
}

fn merge_replacement(
    range: &Range<usize>,
    span: &[NormalizedToken],
    tokens: Range<usize>,
    kind: NameKind,
    reading: &str,
    table: TableName,
    key: LookupKey,
) -> Option<NameReplacement> {
    let covered = span.get(tokens.clone())?;
    let surface: String = covered.iter().map(|item| item.token.surface.as_ref()).collect();
    let source_range = covered.first()?.source_range.start..covered.last()?.source_range.end;
    let token = name_token(&surface, kind, reading, table, covered, key);
    let token = NormalizedToken { token, source_range };
    let at = range.start + tokens.start..range.start + tokens.end;
    Some(NameReplacement { range: at, token })
}

fn is_titled_kana_name(span: &[NormalizedToken]) -> bool {
    let Some((title, name)) = span.split_last() else { return false };
    let mut letters = title.token.surface.chars();
    matches!((letters.next(), letters.next()), (Some(only), None) if is_kanji(only))
        && (title.token.is(pos::NOUN_COMMON) || title.token.is(pos::SUFFIX))
        && name.iter().any(|item| item.token.is(pos::NOUN_PROPER_PERSON))
        && name.iter().all(|item| is_katakana_spelling(&item.token.surface))
}

fn retagged(item: &NormalizedToken, kind: NameKind) -> Option<NormalizedToken> {
    let leaves_person = item.token.is(pos::NOUN_PROPER_PERSON) && kind != NameKind::Person;
    leaves_person.then(|| {
        let mut token = item.token.clone();
        token.pos = Pos::of(kind.pos());
        token.mark.table_name = TableName::Translit;
        NormalizedToken { token, source_range: item.source_range.clone() }
    })
}

impl NameSearch<'_> {
    fn eligible(&self, index: usize) -> Option<&Token> {
        let item = self.tokens.get(index)?;
        let is_plain = item.token.mark == TokenMark::default();
        let in_control =
            self.controls.iter().any(|(range, _)| ranges_overlap(range, &item.source_range));
        (is_plain && !in_control).then_some(&item.token)
    }

    fn is_anchor(&self, index: usize) -> bool {
        self.eligible(index).is_some_and(|token| token.is(pos::NOUN_PROPER))
    }

    fn is_extension(&self, index: usize) -> bool {
        self.eligible(index).is_some_and(|token| {
            let is_name_part = (token.is(pos::NOUN) && !token.is(pos::NOUN_NUMERAL))
                || token.is(pos::SUFFIX)
                || token.is(pos::PREFIX);
            is_name_part && !is_name_honorific(token)
        })
    }

    fn touches(&self, left: usize, right: usize) -> bool {
        match (self.tokens.get(left), self.tokens.get(right)) {
            (Some(before), Some(after)) => before.touches(after),
            _ => false,
        }
    }

    fn is_followed_by(&self, range: &Range<usize>, is_honorific: fn(&Token) -> bool) -> bool {
        let next = range.end;
        self.touches(next - 1, next)
            && self.tokens.get(next).is_some_and(|item| is_honorific(&item.token))
    }

    fn is_followed_by_honorific(&self, range: &Range<usize>) -> bool {
        self.is_followed_by(range, is_name_honorific)
    }

    fn is_followed_by_person_honorific(&self, range: &Range<usize>) -> bool {
        self.is_followed_by(range, is_person_name_honorific)
    }

    fn is_lemma_in(&self, index: usize, class: SemClass) -> bool {
        self.tokens
            .get(index)
            .is_some_and(|item| semantic_class::has_exact_lemma(&item.token, class))
    }

    fn numeral_run_end(&self, start: usize) -> usize {
        let mut end = start;
        while self.tokens.get(end).is_some_and(|item| item.token.is(pos::NOUN_NUMERAL))
            && self.touches(end - 1, end)
        {
            end += 1;
        }
        end
    }

    fn is_year_after_numerals(&self, first: usize) -> bool {
        let counter = self.numeral_run_end(first);
        counter > first
            && self.touches(counter - 1, counter)
            && self.is_lemma_in(counter, SemClass::EraYearCounter)
    }

    fn is_followed_by_era_unit(&self, range: &Range<usize>) -> bool {
        let first = range.end;
        self.touches(first - 1, first)
            && (self.is_lemma_in(first, SemClass::EraUnit) || self.is_year_after_numerals(first))
    }

    fn is_followed_by_suffix(&self, range: &Range<usize>) -> bool {
        let next = range.end;
        self.touches(next - 1, next)
            && self.tokens.get(next).is_some_and(|item| item.token.is(pos::SUFFIX))
    }

    fn is_followed_by_suru(&self, range: &Range<usize>) -> bool {
        self.is_followed_by(range, Token::is_suru_verb)
    }

    fn is_after_prefix(&self, start: usize) -> bool {
        start.checked_sub(1).is_some_and(|before| {
            self.touches(before, start)
                && self.tokens.get(before).is_some_and(|item| item.token.is(pos::PREFIX))
        })
    }

    fn is_proper(&self, index: usize) -> bool {
        self.tokens.get(index).is_some_and(|item| item.token.is(pos::NOUN_PROPER))
    }

    fn is_proper_beside(&self, range: &Range<usize>) -> bool {
        let before = range.start.checked_sub(1).filter(|&index| self.touches(index, range.start));
        let after = Some(range.end).filter(|&index| self.touches(index - 1, index));
        [before, after].into_iter().flatten().any(|index| self.is_proper(index))
    }

    fn has_name_context(&self, range: &Range<usize>) -> bool {
        self.is_followed_by_honorific(range)
            || self.is_followed_by_suffix(range)
            || self.is_proper_beside(range)
    }

    fn anchor_chars(&self, anchors: &Range<usize>) -> usize {
        let run = self.tokens.get(anchors.clone()).unwrap_or_default();
        run.iter().map(|item| item.token.surface.chars().count()).sum()
    }

    fn anchor_run(&self, start: usize) -> Range<usize> {
        let mut end = start + 1;
        while self.is_anchor(end) && self.touches(end - 1, end) {
            end += 1;
        }
        start..end
    }

    fn reach_left(&self, start: usize, floor: usize) -> usize {
        let mut reach = start;
        while reach > floor
            && start - reach < MAX_SIDE_TOKENS
            && self.is_extension(reach - 1)
            && self.touches(reach - 1, reach)
        {
            reach -= 1;
        }
        reach
    }

    fn reach_right(&self, end: usize) -> usize {
        let mut reach = end;
        while reach - end < MAX_SIDE_TOKENS
            && self.is_extension(reach)
            && self.touches(reach - 1, reach)
        {
            reach += 1;
        }
        reach
    }

    fn kanji_run_token(&self, index: usize) -> bool {
        self.eligible(index)
            .is_some_and(|token| !token.surface.is_empty() && token.surface.chars().all(is_kanji))
    }

    fn kanji_run_end(&self, start: usize) -> usize {
        let limit = (start + MAX_SPAN_CHARS).min(self.tokens.len());
        let mut end = start + 1;
        while end < limit && self.kanji_run_token(end) && self.touches(end - 1, end) {
            end += 1;
        }
        end
    }

    fn is_after_kanji_run_token(&self, start: usize) -> bool {
        start
            .checked_sub(1)
            .is_some_and(|before| self.touches(before, start) && self.kanji_run_token(before))
    }

    fn is_whole_kanji_run(&self, range: &Range<usize>) -> bool {
        !self.is_after_kanji_run_token(range.start)
            && range.end == self.kanji_run_end(range.start)
    }

    fn is_refused(
        &self,
        range: &Range<usize>,
        span: &[NormalizedToken],
        entry: &ProperNounEntry<'_>,
        tier: Tier,
        anchors: Option<&Range<usize>>,
    ) -> bool {
        match (tier, anchors) {
            (Tier::AnchoredKanon | Tier::SeededKanon, _) => false,
            (Tier::Mixed, None) => true,
            (Tier::Mixed, Some(anchors)) => {
                let is_widened = span.iter().any(|item| !item.token.is(pos::NOUN_PROPER));
                let lacks_name_context = is_widened
                    && self.anchor_chars(anchors) == SINGLE_CHAR_ANCHOR
                    && !self.has_name_context(range);
                (is_widened && !entry.classes().has_proper_name()) || lacks_name_context
            }
        }
    }

    fn table_entry(
        &self,
        span: &[NormalizedToken],
        surface: &str,
    ) -> Option<(ProperNounEntry<'_>, LookupKey)> {
        let is_person = span.iter().any(|item| item.token.is(pos::NOUN_PROPER_PERSON));
        let person_raw = is_person.then(|| {
            span.iter().map(|item| item.token.mecab_key()).collect::<String>()
        });
        if let Some(raw) = person_raw {
            if let Some(entry) = self.table.get(&raw) {
                return Some((entry, LookupKey::Raw));
            }
            if raw == surface {
                return None;
            }
        }
        self.table.get(surface).map(|entry| (entry, LookupKey::Folded))
    }

    fn dictionary_holds_span(&self, span: &[NormalizedToken], surface: &str) -> bool {
        self.dictionary.has_compound_key(surface) && !self.is_name_row_unreached(span, surface)
    }

    fn is_name_row_unreached(&self, span: &[NormalizedToken], surface: &str) -> bool {
        span.first().is_some_and(|head| {
            self.dictionary.is_name_key_unreached_from_head(surface, &head.token.pos)
        })
    }

    fn candidate(&self, range: Range<usize>, anchors: Option<&Range<usize>>) -> Option<Candidate> {
        let span = self.tokens.get(range.clone())?;
        let surface: String = span.iter().map(|item| item.token.surface.as_ref()).collect();
        let chars = surface.chars().count();
        if chars > MAX_SPAN_CHARS || !is_table_surface(&surface) {
            return None;
        }
        let (entry, key) = self.table_entry(span, &surface)?;
        let tier = Tier::of(&entry, anchors.is_some());
        let era_context = anchors.is_some()
            && entry.classes().has(NameClass::Era)
            && self.is_followed_by_era_unit(&range);
        let refused = self.is_refused(&range, span, &entry, tier, anchors);
        if refused && !self.dictionary.counts_hits() {
            return None;
        }
        let phrase_gate = !era_context
            && tier != Tier::AnchoredKanon
            && self.dictionary_holds_span(span, &surface);
        if phrase_gate || refused {
            return None;
        }
        let person_honorific = self.is_followed_by_person_honorific(&range);
        let choice =
            Choice::of(span, &entry, person_honorific, era_context, PersonEvidence::NameTokens);
        let is_kanon = matches!(choice, Some(Choice::Kanon { .. }));
        let splits_title = !is_kanon && is_titled_kana_name(span);
        if splits_title || (is_chinese_name_path(&surface, chars) && !is_kanon) {
            return None;
        }
        let has_empty_kana = span.iter().any(|item| item.token.kana.is_empty());
        let leaves_alone = (has_empty_kana && !is_kanon)
            || (chars == SINGLE_CHAR_SPAN && !self.is_followed_by_honorific(&range));
        let replacement = if leaves_alone {
            None
        } else {
            choice.and_then(|choice| replacement_for(&range, span, choice, key))
        };
        Some(Candidate { range, chars, classes: entry.classes(), replacement })
    }

    fn best_candidate(&self, anchors: &Range<usize>, floor: usize) -> Option<Candidate> {
        let first = self.reach_left(anchors.start, floor);
        let last = self.reach_right(anchors.end);
        (first..=anchors.start)
            .flat_map(|start| (anchors.end..=last).map(move |end| start..end))
            .filter_map(|range| self.candidate(range, Some(anchors)))
            .max_by_key(|candidate| candidate.chars)
    }

    fn is_bare_seed_decidable(&self, candidate: &Candidate) -> bool {
        is_proper_name_only(candidate.classes)
            && self.is_whole_kanji_run(&candidate.range)
            && !self.is_after_prefix(candidate.range.start)
            && !self.is_followed_by_suru(&candidate.range)
    }

    fn is_seed_accepted(&self, candidate: &Candidate) -> bool {
        candidate.chars >= SEED_MIN_CHARS
            || (candidate.chars == SEED_CONTEXT_CHARS
                && (self.has_name_context(&candidate.range)
                    || self.is_bare_seed_decidable(candidate)))
    }

    fn starts_kanon_token(&self, token: &Token) -> bool {
        let person_raw = token.is(pos::NOUN_PROPER_PERSON).then(|| token.mecab_key());
        person_raw.into_iter().chain([token.surface.as_str()]).any(|text| {
            text.chars().next().is_some_and(|first| self.table.starts_kanon(first))
        })
    }

    fn seed(&self, start: usize) -> Option<Candidate> {
        let token = &self.tokens.get(start)?.token;
        if !self.starts_kanon_token(token) || !self.kanji_run_token(start) {
            return None;
        }
        let lone_is_rejected = token.surface.chars().count() < SEED_CONTEXT_CHARS
            && !self.dictionary.counts_hits();
        let shortest_end = start + 1 + usize::from(lone_is_rejected);
        (shortest_end..=self.kanji_run_end(start)).rev().find_map(|end| {
            let candidate = self.candidate(start..end, None)?;
            (candidate.replacement.is_some() && self.is_seed_accepted(&candidate))
                .then_some(candidate)
        })
    }

    fn follows_surname(&self, start: usize) -> bool {
        start.checked_sub(1).is_some_and(|before| {
            self.tokens[before].token.is(pos::NOUN_PROPER_PERSON_SURNAME)
        })
    }

    fn honorific_run_end(&self, start: usize) -> Option<usize> {
        let inside_longer_run =
            self.is_after_kanji_run_token(start) && !self.follows_surname(start);
        if !self.kanji_run_token(start) || inside_longer_run || self.is_after_prefix(start) {
            return None;
        }
        (start + 2..=self.kanji_run_end(start))
            .find(|&end| self.is_followed_by_honorific(&(start..end)))
    }

    fn is_role_compound(&self, span: &[NormalizedToken]) -> bool {
        let Some((tail, head)) = span.split_last() else {
            return false;
        };
        let head: String = head.iter().map(|item| item.token.surface.as_ref()).collect();
        semantic_class::has_sym(tail.token.surface.sym(), SemClass::Person)
            && head.chars().count() > 1
            && self.dictionary.has_word(&head)
    }

    fn honorific_candidate(&self, start: usize) -> Option<Candidate> {
        let range = start..self.honorific_run_end(start)?;
        let span = self.tokens.get(range.clone())?;
        if is_role_noun_tail(&span.last()?.token) || self.is_role_compound(span) {
            return None;
        }
        let surface: String = span.iter().map(|item| item.token.surface.as_ref()).collect();
        let chars = surface.chars().count();
        let is_cut_at_particle = span.first()?.token.is(pos::PARTICLE);
        if chars > MAX_SPAN_CHARS
            || is_chinese_name_path(&surface, chars)
            || (!is_cut_at_particle && self.dictionary_holds_span(span, &surface))
        {
            return None;
        }
        let (entry, key) = self.table_entry(span, &surface)?;
        let classes = entry.classes();
        if !classes.has(NameClass::Person) {
            return None;
        }
        let choice = Choice::of(span, &entry, true, false, PersonEvidence::HonorificAfter)?;
        let replacement = replacement_for(&range, span, choice, key)?;
        if reads_as_its_words(span, &replacement.token.token.kana) {
            return None;
        }
        Some(Candidate { range, chars, classes, replacement: Some(replacement) })
    }

    fn replacements(&self) -> Vec<NameReplacement> {
        let mut replacements = Vec::new();
        let mut floor = 0;
        let mut index = 0;
        while index < self.tokens.len() {
            let anchors = self.is_anchor(index).then(|| self.anchor_run(index));
            let anchored = anchors.as_ref().and_then(|run| self.best_candidate(run, floor));
            let found = longer_candidate(anchored, self.seed(index));
            let Some(candidate) = longer_candidate(found, self.honorific_candidate(index)) else {
                index = anchors.map_or(index + 1, |run| run.end);
                continue;
            };
            floor = candidate.range.end;
            index = floor;
            replacements.extend(candidate.replacement);
        }
        replacements
    }
}

fn longer_candidate(anchored: Option<Candidate>, seeded: Option<Candidate>) -> Option<Candidate> {
    match (anchored, seeded) {
        (Some(anchored), Some(seeded)) if seeded.chars > anchored.chars => Some(seeded),
        (anchored, seeded) => anchored.or(seeded),
    }
}

fn apply(tokens: Vec<NormalizedToken>, replacements: Vec<NameReplacement>) -> Vec<NormalizedToken> {
    let mut result = Vec::with_capacity(tokens.len());
    let mut pending = replacements.into_iter().peekable();
    let mut consumed_until = 0;
    for (index, item) in tokens.into_iter().enumerate() {
        if let Some(replacement) = pending.next_if(|replacement| replacement.range.start == index) {
            consumed_until = replacement.range.end;
            result.push(replacement.token);
        }
        if index >= consumed_until {
            result.push(item);
        }
    }
    result
}

pub fn merge_proper_nouns(
    tokens: Vec<NormalizedToken>,
    dictionary: &Dictionary,
    controls: Controls<'_>,
) -> Vec<NormalizedToken> {
    let Some(table) = dictionary.proper_nouns() else {
        return tokens;
    };
    let replacements = NameSearch { tokens: &tokens, dictionary, table, controls }.replacements();
    if replacements.is_empty() {
        return tokens;
    }
    apply(tokens, replacements)
}
