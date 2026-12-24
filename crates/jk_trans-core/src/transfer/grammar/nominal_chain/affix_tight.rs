use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::{HashMap, HashSet};
use crate::table_schema::{AFFIX_ATTACH_RATE, KO_AFFIX};
use crate::token::{Token, pos};
use jk_trans_lexicon::sino_headwords;
use jk_trans_text::kana_char::{KanaScript, is_long_mark};
use super::reading::sino_word_reading;
use super::{NominalWord, is_kanji_char, is_name_honorific};
use std::borrow::Cow;
use crate::semantic_class::{self, SemClass};
use crate::transfer::lexicon::is_arabic_digit_token;

const FORM_COLUMN: usize = 0;
const KIND_COLUMN: usize = 1;
const RATE_LEMMA_COLUMN: usize = 0;
const RATE_KIND_COLUMN: usize = 1;
const RATE_HOST_COLUMN: usize = 2;
const DETERMINER_FLAG_COLUMN: usize = 2;
const NOUN_FLAG_COLUMN: usize = 4;
const RATE_PIECE_COLUMN: usize = 3;
const RATE_JOINED_COLUMN: usize = 4;
const RATE_SPACED_COLUMN: usize = 5;
const NOUN_FLAG_SET: &str = "1";
const PREFIX_KIND: &str = "prefix";
const SUFFIX_KIND: &str = "suffix";
const BOUND_SPACE: char = ' ';
const MIN_RATE_SAMPLES: u32 = 20;
const TIE_SHARE: f64 = 0.5;
const WILSON_Z_95: f64 = 1.96;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HostClass {
    Kanji,
    Numeral,
    Katakana,
    Kana,
    Latin,
}

const HOST_NAMES: [(&str, HostClass); 5] = [
    ("kanji", HostClass::Kanji),
    ("numeral", HostClass::Numeral),
    ("katakana", HostClass::Katakana),
    ("kana", HostClass::Kana),
    ("latin", HostClass::Latin),
];

fn is_katakana_or_mark(character: char) -> bool {
    KanaScript::of(character) == Some(KanaScript::Katakana) || is_long_mark(character)
}

fn is_kana_or_mark(character: char) -> bool {
    KanaScript::of(character).is_some() || is_long_mark(character)
}

impl HostClass {
    fn named(name: &str) -> Option<Self> {
        HOST_NAMES.iter().find(|(known, _)| *known == name).map(|&(_, class)| class)
    }

    fn of(token: &Token) -> Option<Self> {
        let mut letters = token.surface.chars().peekable();
        letters.peek()?;
        if token.is(pos::NOUN_NUMERAL) {
            Some(Self::Numeral)
        } else if letters.clone().all(is_kanji_char) {
            Some(Self::Kanji)
        } else if letters.clone().all(is_katakana_or_mark) {
            Some(Self::Katakana)
        } else if letters.clone().all(is_kana_or_mark) {
            Some(Self::Kana)
        } else if letters.all(|character| character.is_ascii_alphabetic()) {
            Some(Self::Latin)
        } else {
            None
        }
    }

    fn inherits_pooled_rate(self) -> bool {
        self != Self::Kana
    }
}

#[derive(Clone, Copy)]
enum Evidence {
    Share,
    Interval,
}

#[derive(Clone, Copy, Default)]
struct Rate {
    joined: u32,
    spaced: u32,
}

impl Rate {
    fn add(self, other: Rate) -> Rate {
        Rate { joined: self.joined + other.joined, spaced: self.spaced + other.spaced }
    }

    fn joined_share_interval(self, total: u32) -> (f64, f64) {
        let total = f64::from(total);
        let share = f64::from(self.joined) / total;
        let z_squared = WILSON_Z_95 * WILSON_Z_95;
        let scale = 1.0 + z_squared / total;
        let center = (share + z_squared / (2.0 * total)) / scale;
        let spread = (share * (1.0 - share) / total + z_squared / (4.0 * total * total)).sqrt();
        let half_width = WILSON_Z_95 * spread / scale;
        (center - half_width, center + half_width)
    }

    fn decision(self, evidence: Evidence) -> Option<bool> {
        let total = self.joined + self.spaced;
        if total < MIN_RATE_SAMPLES {
            return None;
        }
        match evidence {
            Evidence::Share => Some(f64::from(self.joined) / f64::from(total) >= TIE_SHARE),
            Evidence::Interval => {
                let (lower, upper) = self.joined_share_interval(total);
                if lower > TIE_SHARE {
                    Some(true)
                } else if upper < TIE_SHARE {
                    Some(false)
                } else {
                    None
                }
            }
        }
    }
}

#[derive(Default)]
struct PieceRates {
    by_host: [Rate; HOST_NAMES.len()],
}

impl PieceRates {
    fn pooled(&self) -> Rate {
        HOST_NAMES
            .iter()
            .filter(|(_, class)| class.inherits_pooled_rate())
            .fold(Rate::default(), |sum, &(_, class)| sum.add(self.by_host[class as usize]))
    }

    fn decision(&self, host: HostClass, evidence: Evidence) -> Option<bool> {
        let own = self.by_host[host as usize].decision(evidence);
        if host.inherits_pooled_rate() {
            own.or_else(|| self.pooled().decision(evidence))
        } else {
            own
        }
    }
}

#[derive(Default)]
struct KindTable {
    korean_forms: HashSet<&'static str>,
    free_nouns: HashSet<&'static str>,
    determiners: HashSet<&'static str>,
    decided: HashMap<&'static str, HashMap<&'static str, PieceRates>>,
}

impl KindTable {
    fn is_bound(&self, korean: &str) -> bool {
        self.korean_forms.contains(korean) && !self.free_nouns.contains(korean)
    }

    fn joins_by_default(&self, korean: &str) -> bool {
        self.is_bound(korean) && !self.is_determiner(korean)
    }

    fn is_determiner(&self, korean: &str) -> bool {
        self.determiners.contains(korean)
    }

    fn evidence_for(&self, korean: &str) -> Evidence {
        if self.is_determiner(korean) { Evidence::Interval } else { Evidence::Share }
    }

    fn measured_join(&self, token: &Token, host: HostClass, korean: &str) -> Option<bool> {
        let pieces = self.decided.get(token.lemma.as_ref())?;
        pieces.get(korean)?.decision(host, self.evidence_for(korean))
    }

    fn default_join(&self, host: HostClass, korean: &str) -> bool {
        host.inherits_pooled_rate() && self.joins_by_default(korean)
    }

    fn attaches(&self, token: &Token, host: HostClass, korean: &str) -> bool {
        self.measured_join(token, host, korean).unwrap_or_else(|| self.default_join(host, korean))
    }

    fn attaches_before_counted(&self, token: &Token, korean: &str) -> bool {
        self.decided
            .get(token.lemma.as_ref())
            .and_then(|pieces| pieces.get(korean)?.by_host[HostClass::Numeral as usize].decision(self.evidence_for(korean)))
            .unwrap_or(false)
    }
}

pub struct AffixTable {
    prefixes: KindTable,
    suffixes: KindTable,
}

impl AffixTable {
    fn kind_mut(&mut self, row: &Row<'static>, column: usize) -> Result<&mut KindTable, String> {
        match row.cell(column) {
            PREFIX_KIND => Ok(&mut self.prefixes),
            SUFFIX_KIND => Ok(&mut self.suffixes),
            _ => Err(row.cell_error(column, "affix kind is not prefix·suffix")),
        }
    }
}

fn count_at(row: &Row<'static>, column: usize) -> Result<u32, String> {
    let parsed = row.cell(column).parse();
    parsed.map_err(|_| row.cell_error(column, "sample count is not an integer"))
}

fn rate_at(row: &Row<'static>) -> Result<Rate, String> {
    let joined = count_at(row, RATE_JOINED_COLUMN)?;
    Ok(Rate { joined, spaced: count_at(row, RATE_SPACED_COLUMN)? })
}

fn load_table() -> Result<AffixTable, String> {
    let mut table = AffixTable { prefixes: KindTable::default(), suffixes: KindTable::default() };
    for row in &data_table::load_rows(&KO_AFFIX)? {
        let kind = table.kind_mut(row, KIND_COLUMN)?;
        kind.korean_forms.insert(row.cell(FORM_COLUMN));
        if row.cell(NOUN_FLAG_COLUMN) == NOUN_FLAG_SET {
            kind.free_nouns.insert(row.cell(FORM_COLUMN));
        }
        if row.cell(DETERMINER_FLAG_COLUMN) == NOUN_FLAG_SET {
            kind.determiners.insert(row.cell(FORM_COLUMN));
        }
    }
    for row in &data_table::load_rows(&AFFIX_ATTACH_RATE)? {
        let host = HostClass::named(row.cell(RATE_HOST_COLUMN))
            .ok_or_else(|| row.cell_error(RATE_HOST_COLUMN, "unknown affix neighbour kind"))?;
        let rate = rate_at(row)?;
        let kind = table.kind_mut(row, RATE_KIND_COLUMN)?;
        let pieces = kind.decided.entry(row.cell(RATE_LEMMA_COLUMN)).or_default();
        let rates = pieces.entry(row.cell(RATE_PIECE_COLUMN)).or_default();
        let counted = &mut rates.by_host[host as usize];
        *counted = counted.add(rate);
    }
    Ok(table)
}

pub static TABLE: DataTable<AffixTable> = DataTable::new(load_table);

pub fn is_bound_suffix_form(korean: &str) -> bool {
    TABLE.get().suffixes.is_bound(korean)
}

pub struct SingleTokenWord<'a> {
    pub word_index: usize,
    pub token: &'a Token,
    pub own_korean: String,
    pub previous: Option<&'a Token>,
    pub next: Option<&'a Token>,
    pub after_next: Option<&'a Token>,
}

impl SingleTokenWord<'_> {
    fn spoken_korean(&self) -> Cow<'_, str> {
        if self.own_korean == self.token.surface.as_str() {
            sino_word_reading(&self.own_korean).map_or(Cow::Borrowed(self.own_korean.as_str()), Cow::Owned)
        } else {
            Cow::Borrowed(&self.own_korean)
        }
    }
}

fn is_kanji_token(token: &Token) -> bool {
    let surface = token.surface.as_ref();
    !surface.is_empty() && surface.chars().all(is_kanji_char)
}

fn counts_units(token: &Token) -> bool {
    token.is(pos::COUNTER | pos::SYMBOL_CHARACTER)
}

fn attachable_host(neighbor: Option<&Token>) -> Option<HostClass> {
    let token = neighbor?;
    if token.is(pos::PRONOUN) || token.is(pos::NOUN_PROPER_PERSON) {
        return None;
    }
    HostClass::of(token)
}

fn is_bound_text(word: &NominalWord) -> bool {
    !word.korean.is_empty() && !word.korean.starts_with(BOUND_SPACE)
}

fn joined_piece<'a>(word: &'a NominalWord, own_korean: &str) -> &'a str {
    let Some(appended) = word.korean.strip_prefix(own_korean) else { return &word.korean };
    let joined_len = appended.find(char::is_whitespace).unwrap_or(appended.len());
    &word.korean[..own_korean.len() + joined_len]
}

fn is_unit_after_digits(single: &SingleTokenWord<'_>) -> bool {
    single.previous.is_some_and(is_arabic_digit_token)
        && semantic_class::has_exact_lemma(single.token, SemClass::DigitAttachedNoun)
}

fn grew_into_headword(word: &NominalWord, single: &SingleTokenWord<'_>) -> bool {
    let piece = joined_piece(word, &single.own_korean);
    let Some(next) = single.next else { return false };
    if piece.len() <= single.own_korean.len() {
        return false;
    }
    let surface = format!("{}{}", single.token.surface.as_str(), next.surface.as_str());
    sino_headwords::is_attested(&surface, piece)
}

pub fn tighten_digit_units(words: &mut [NominalWord], singles: &[SingleTokenWord<'_>]) {
    for single in singles.iter().filter(|single| single.word_index > 0 && is_unit_after_digits(single)) {
        words[single.word_index].tight_start = true;
    }
}

pub fn tighten_affixes(words: &mut [NominalWord], singles: &[SingleTokenWord<'_>]) {
    let table = TABLE.get();
    for single in singles {
        let index = single.word_index;
        let token = single.token;
        if !is_kanji_token(token)
            || !is_bound_text(&words[index])
            || is_name_honorific(token)
            || grew_into_headword(&words[index], single)
        {
            continue;
        }
        let korean = &*single.spoken_korean();
        let follows_host = attachable_host(single.previous)
            .is_some_and(|host| table.suffixes.attaches(token, host, korean));
        let precedes_host = attachable_host(single.next).is_some_and(|host| match host {
            HostClass::Numeral if single.after_next.is_some_and(counts_units) => table.prefixes.attaches_before_counted(token, korean),
            _ => table.prefixes.attaches(token, host, korean),
        });
        if token.is(pos::SUFFIX)
            && index > 0
            && follows_host
            && is_bound_text(&words[index - 1])
        {
            words[index - 1].tight_end = true;
            words[index].tight_start = true;
        }
        if token.is(pos::PREFIX)
            && index + 1 < words.len()
            && precedes_host
            && is_bound_text(&words[index + 1])
        {
            words[index].tight_end = true;
            words[index + 1].tight_start = true;
        }
    }
}

pub fn tighten_prefix_run<'a>(
    words: &mut [NominalWord],
    prefixes: &'a [Token],
    base: Option<&'a Token>,
) {
    if words.len() != prefixes.len() + 1 {
        return;
    }
    let singles: Vec<SingleTokenWord<'a>> = prefixes
        .iter()
        .enumerate()
        .map(|(index, token)| SingleTokenWord {
            word_index: index,
            token,
            own_korean: words[index].korean.clone(),
            previous: index.checked_sub(1).map(|before| &prefixes[before]),
            next: prefixes.iter().chain(base).nth(index + 1),
            after_next: prefixes.iter().chain(base).nth(index + 2),
        })
        .collect();
    tighten_affixes(words, &singles);
}
