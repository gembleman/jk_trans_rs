use std::ops::RangeInclusive;

use super::{KanaChar, coda_jong, normalize_kana_text, transliterate_step};
use crate::data_table::DataTable;
use crate::hangul::{Syllable, cho, jong, last_syllable, replace_last, set_last_jong};
use crate::transfer::table_eval::{self, handle::Row};
use crate::transfer::table_eval::static_tables::{KANA_LOAN_GLOSS_REF, KanaLoanGlossRow};
use jk_trans_rules_ir::generate_schema::GlossKind;

const PLACEMENT_EPENTHETIC: &str = "epenthetic";
const PLACEMENT_NASAL: &str = "nasal";
const PLACEMENT_ADJUSTED: &str = "adjusted";
const POSITION_FINAL: &str = "final";
const POSITION_ANY: &str = "any";
const POSITION_THREE: &str = "three";
const PAIR_LETTERS: usize = 2;
const TRIPLE_LETTERS: usize = 3;
const CHOSEONG_BASE: u32 = 0x1100;
const INITIAL_COUNT: u32 = 19;
const MAX_SKIPPED_CONSONANTS: usize = 1;
const CLUSTER_MARK: char = 'h';
const SILENT_FINAL_VOWEL: char = 'e';
const GEMINATE: char = 'っ';
const MORA_NASAL: char = 'ん';

pub struct Epenthetic {
    kana: char,
    text: &'static str,
    coda: Option<u8>,
    coda_letters: Option<&'static str>,
}

impl Epenthetic {
    fn coda_for(&self, letter: char) -> Option<u8> {
        self.coda.filter(|_| self.coda_letters.is_none_or(|letters| letters.contains(letter)))
    }

    pub fn apply(&self, coda: Option<u8>, result: &mut String) {
        if let Some(coda) = coda
            && let Some(previous) = last_syllable(result)
            && previous.jong == jong::NONE
        {
            *result = set_last_jong(result, coda);
            return;
        }
        result.push_str(self.text);
    }
}

#[derive(Clone, Copy, Default)]
pub struct Adjustment {
    coda: Option<u8>,
    shifts: Option<&'static [(u8, u8)]>,
}

impl Adjustment {
    pub fn add_coda(self, result: &mut String) {
        if let Some(coda) = self.coda
            && let Some(previous) = last_syllable(result)
            && previous.jong == jong::NONE
        {
            *result = set_last_jong(result, coda);
        }
    }

    pub fn shift_vowel(self, result: &mut String) {
        if let Some(shifts) = self.shifts
            && let Some(last) = last_syllable(result)
            && let Some(&(_, shifted)) = shifts.iter().find(|(from, _)| *from == last.jung)
        {
            *result = replace_last(result, last.with_jung(shifted));
        }
    }
}

#[derive(Clone, Copy)]
pub enum Placement {
    Unmarked,
    Epenthetic(&'static Epenthetic, Option<u8>),
    Dropped,
    NasalCoda(u8),
    Adjusted(Adjustment),
}

impl Placement {
    fn name(self) -> &'static str {
        match self {
            Placement::Epenthetic(..) => PLACEMENT_EPENTHETIC,
            Placement::NasalCoda(_) => PLACEMENT_NASAL,
            Placement::Adjusted(_) => PLACEMENT_ADJUSTED,
            Placement::Unmarked | Placement::Dropped => "",
        }
    }

    fn coda(self) -> Option<u8> {
        match self {
            Placement::Epenthetic(_, coda) => coda,
            Placement::NasalCoda(coda) => Some(coda),
            Placement::Adjusted(adjustment) => adjustment.coda,
            Placement::Unmarked | Placement::Dropped => None,
        }
    }

    pub fn overrides_rules(self) -> bool {
        matches!(self, Placement::Epenthetic(..) | Placement::NasalCoda(_) | Placement::Adjusted(_))
    }
}

pub(super) fn usable_in_short_word(
    plan: &[Placement],
    normalized: &[KanaChar],
    letters: usize,
) -> bool {
    let tables = TABLE.get();
    let last_base = normalized.iter().rposition(|kana| matches!(kana, KanaChar::Base(_)));
    plan.iter().enumerate().all(|(index, placement)| {
        let spot = ShortSpot { at_end: Some(index) == last_base, letters };
        placement.coda().is_none_or(|coda| tables.allows_short_coda(placement.name(), coda, spot))
    })
}

struct ShortSpot {
    at_end: bool,
    letters: usize,
}

struct ShortCoda {
    placement: &'static str,
    final_only: bool,
    letters: RangeInclusive<usize>,
    coda: u8,
}

struct OnsetCoda {
    initial: u8,
    letters: &'static str,
    coda: u8,
}

struct StopCoda {
    kana: char,
    letters: &'static str,
    coda: u8,
}

struct NasalLetter {
    letter: char,
    coda: u8,
}

pub struct GlossTables {
    initials: Vec<(u8, &'static str)>,
    vowels: &'static str,
    epenthetics: Vec<Epenthetic>,
    nasals: Vec<NasalLetter>,
    onset_codas: Vec<OnsetCoda>,
    stops: Vec<StopCoda>,
    sonorants: &'static str,
    agent_ends: Vec<Vec<char>>,
    vowel_shifts: Vec<(u8, u8)>,
    short_codas: Vec<ShortCoda>,
    drops_geminate: bool,
    affricates: Vec<u8>,
    affricate_vowels: Vec<(u8, u8)>,
}

impl GlossTables {
    fn simplify_affricates(&self, text: &str) -> String {
        let simplify = |ch: char| {
            Syllable::from_char(ch)
                .filter(|syllable| self.affricates.contains(&syllable.cho))
                .and_then(|syllable| {
                    let mut vowels = self.affricate_vowels.iter();
                    let pair = vowels.find(|(from, _)| *from == syllable.jung);
                    pair.map(|&(_, plain)| syllable.with_jung(plain).to_char())
                })
                .unwrap_or(ch)
        };
        text.chars().map(simplify).collect()
    }

    fn allows_short_coda(&self, placement: &str, coda: u8, spot: ShortSpot) -> bool {
        self.short_codas.iter().any(|row| {
            row.placement == placement
                && row.coda == coda
                && (spot.at_end || !row.final_only)
                && row.letters.contains(&spot.letters)
        })
    }

    fn onset_coda(&self, initial: u8, letter: char) -> Option<u8> {
        let matches = |row: &&OnsetCoda| row.initial == initial && row.letters.contains(letter);
        self.onset_codas.iter().find(matches).map(|row| row.coda)
    }

    fn stop_coda(&self, kana: char, letter: char) -> Option<u8> {
        let matches = |row: &&StopCoda| row.kana == kana && row.letters.contains(letter);
        self.stops.iter().find(matches).map(|row| row.coda)
    }

    fn is_agent_ending(&self, letters: &[char]) -> bool {
        self.agent_ends.iter().any(|ending| letters.ends_with(ending))
    }

    fn letters_for(&self, initial: u8) -> Option<&'static str> {
        self.initials.iter().find(|(cho, _)| *cho == initial).map(|(_, letters)| *letters)
    }

    fn epenthetic_for(&self, kana: char) -> Option<&Epenthetic> {
        self.epenthetics.iter().find(|row| row.kana == kana)
    }

    fn nasal_letters(&self) -> String {
        self.nasals.iter().map(|nasal| nasal.letter).collect()
    }

    fn nasal_coda(&self, letter: char) -> Option<u8> {
        self.nasals.iter().find(|nasal| nasal.letter == letter).map(|nasal| nasal.coda)
    }

    fn is_vowel(&self, letter: char) -> bool {
        self.vowels.contains(letter)
    }
}

fn initial_index(key: &str) -> Option<u8> {
    let first = key.chars().next()? as u32;
    let offset = first.checked_sub(CHOSEONG_BASE)?;
    (offset < INITIAL_COUNT).then_some(offset as u8)
}

fn key_coda(key: &str) -> Option<u8> {
    let compat = match key.chars().next()? {
        '\u{11A8}' => 'ㄱ',
        '\u{11AB}' => 'ㄴ',
        '\u{11AF}' => 'ㄹ',
        '\u{11B7}' => 'ㅁ',
        '\u{11B8}' => 'ㅂ',
        '\u{11BA}' => 'ㅅ',
        '\u{11BC}' => 'ㅇ',
        _ => return None,
    };
    coda_jong(compat)
}

fn single_char(cell: &str) -> Option<char> {
    let mut chars = cell.chars();
    chars.next().filter(|_| chars.next().is_none())
}

type LoanGlossEntry = Row<KanaLoanGlossRow>;

fn row_error(row: LoanGlossEntry, message: &str) -> String {
    let origin = row.origin();
    format!("{} ({}:{}): {message}", row.id(), origin.file, origin.line)
}

fn entry_key(row: LoanGlossEntry) -> Result<&'static str, String> {
    match row.surface_keys(KanaLoanGlossRow::ENTRY) {
        [key] => Ok(*key),
        _ => Err(row_error(row, "the item column must be a single surface")),
    }
}

struct GlossRow {
    key: &'static str,
    value: &'static str,
    coda: Option<&'static str>,
    letters: Option<&'static str>,
}

fn gloss_row(row: LoanGlossEntry) -> Result<GlossRow, String> {
    let gloss = row.out();
    let key = entry_key(row)?;
    let some = |text: &'static str| (!text.is_empty()).then_some(text);
    Ok(GlossRow { key, value: gloss.value, coda: some(gloss.coda), letters: some(gloss.letters) })
}

fn parse_gloss_tables(rows: impl Iterator<Item = LoanGlossEntry>) -> Result<GlossTables, String> {
    let mut tables = GlossTables {
        initials: Vec::new(),
        vowels: "",
        epenthetics: Vec::new(),
        nasals: Vec::new(),
        onset_codas: Vec::new(),
        stops: Vec::new(),
        sonorants: "",
        agent_ends: Vec::new(),
        vowel_shifts: Vec::new(),
        short_codas: Vec::new(),
        drops_geminate: false,
        affricates: Vec::new(),
        affricate_vowels: Vec::new(),
    };
    for row in rows {
        let kind = row.enums(KanaLoanGlossRow::KIND).sole();
        let kind = kind.ok_or_else(|| row_error(row, "unknown kind"))?;
        let gloss = gloss_row(row)?;
        let key = gloss.key;
        match kind {
            GlossKind::Initial => {
                let initial = initial_index(key).ok_or_else(|| row_error(row, "not an initial consonant jamo"))?;
                tables.initials.push((initial, gloss.value));
            }
            GlossKind::Vowel => tables.vowels = key,
            GlossKind::Epenthetic => tables.epenthetics.push(parse_epenthetic(row, &gloss)?),
            GlossKind::Nasal => {
                let letter = single_char(key).ok_or_else(|| row_error(row, "must be a single alphabet letter"))?;
                let coda = parse_coda(row, &gloss)?.unwrap_or(jong::N);
                tables.nasals.push(NasalLetter { letter, coda });
            }
            GlossKind::OnsetCoda => {
                let initial = initial_index(key).ok_or_else(|| row_error(row, "not an initial consonant jamo"))?;
                let coda = required_coda(row, &gloss)?;
                tables.onset_codas.push(OnsetCoda { initial, letters: gloss.value, coda });
            }
            GlossKind::Stop => {
                let kana = parse_kana_key(row, key)?;
                let coda = required_coda(row, &gloss)?;
                tables.stops.push(StopCoda { kana, letters: gloss.value, coda });
            }
            GlossKind::Sonorant => tables.sonorants = key,
            GlossKind::AgentEnd => tables.agent_ends.push(key.chars().collect()),
            GlossKind::VowelShift => tables.vowel_shifts.push(parse_vowel_shift(row, &gloss)?),
            GlossKind::ShortCodaAdjusted => tables.short_codas.push(parse_short_coda(row, &gloss, PLACEMENT_ADJUSTED)?),
            GlossKind::ShortCodaEpenthetic => {
                tables.short_codas.push(parse_short_coda(row, &gloss, PLACEMENT_EPENTHETIC)?);
            }
            GlossKind::ShortCodaNasal => tables.short_codas.push(parse_short_coda(row, &gloss, PLACEMENT_NASAL)?),
            GlossKind::DropGeminate => tables.drops_geminate = true,
            GlossKind::Affricate => {
                let initial = initial_index(key).ok_or_else(|| row_error(row, "not an initial consonant jamo"))?;
                tables.affricates.push(initial);
            }
            GlossKind::AffricateVowel => tables.affricate_vowels.push(parse_vowel_shift(row, &gloss)?),
        }
    }
    Ok(tables)
}

fn coda_of(row: LoanGlossEntry, jamo: &str) -> Result<u8, String> {
    jamo.chars().next().and_then(coda_jong).ok_or_else(|| row_error(row, "not a final consonant"))
}

fn parse_coda(row: LoanGlossEntry, gloss: &GlossRow) -> Result<Option<u8>, String> {
    gloss.coda.map(|jamo| coda_of(row, jamo)).transpose()
}

fn required_coda(row: LoanGlossEntry, gloss: &GlossRow) -> Result<u8, String> {
    parse_coda(row, gloss)?.ok_or_else(|| row_error(row, "a final consonant is required"))
}

fn parse_short_coda(
    row: LoanGlossEntry,
    gloss: &GlossRow,
    placement: &'static str,
) -> Result<ShortCoda, String> {
    let (final_only, letters) = match gloss.value {
        POSITION_FINAL => (true, PAIR_LETTERS..=usize::MAX),
        POSITION_ANY => (false, PAIR_LETTERS..=usize::MAX),
        POSITION_THREE => (false, TRIPLE_LETTERS..=usize::MAX),
        _ => return Err(row_error(row, "position must be final·any·three")),
    };
    let coda = key_coda(gloss.key).ok_or_else(|| row_error(row, "not a final consonant"))?;
    Ok(ShortCoda { placement, final_only, letters, coda })
}

fn parse_kana_key(row: LoanGlossEntry, key: &str) -> Result<char, String> {
    normalize_kana_text(key)
        .and_then(|chars| match chars.as_slice() {
            [KanaChar::Base(kana)] => Some(*kana),
            _ => None,
        })
        .ok_or_else(|| row_error(row, "must be a single kana"))
}

fn parse_vowel_shift(row: LoanGlossEntry, gloss: &GlossRow) -> Result<(u8, u8), String> {
    let jung_of = |text: &str| {
        single_char(text)
            .and_then(Syllable::from_char)
            .map(|syllable| syllable.jung)
            .ok_or_else(|| row_error(row, "must be a single Hangul character"))
    };
    Ok((jung_of(gloss.key)?, jung_of(gloss.value)?))
}

fn parse_epenthetic(row: LoanGlossEntry, gloss: &GlossRow) -> Result<Epenthetic, String> {
    let kana = parse_kana_key(row, gloss.key)?;
    Ok(Epenthetic { kana, text: gloss.value, coda: parse_coda(row, gloss)?, coda_letters: gloss.letters })
}

fn load_gloss_tables() -> Result<GlossTables, String> {
    parse_gloss_tables(table_eval::rows(KANA_LOAN_GLOSS_REF))
}

pub static TABLE: DataTable<GlossTables> = DataTable::new(load_gloss_tables);

pub fn simplify_affricates(text: &str) -> String {
    TABLE.get().simplify_affricates(text)
}

enum MoraKind {
    Silent,
    Long,
    Geminate,
    Nasal,
    Syllable { initial: u8, epenthetic: Option<&'static Epenthetic> },
}

impl MoraKind {
    fn takes_coda(&self) -> bool {
        matches!(self, MoraKind::Silent | MoraKind::Syllable { .. })
    }
}

struct Mora {
    start: usize,
    kind: MoraKind,
}

fn syllable_kind(
    tables: &'static GlossTables,
    kana: Option<char>,
    korean: &str,
) -> Option<MoraKind> {
    let initial = Syllable::from_char(korean.chars().next()?)?.cho;
    if initial == cho::NG {
        return Some(MoraKind::Silent);
    }
    let epenthetic = kana.and_then(|kana| tables.epenthetic_for(kana));
    Some(MoraKind::Syllable { initial, epenthetic })
}

fn split_morae(tables: &'static GlossTables, normalized: &[KanaChar]) -> Option<Vec<Mora>> {
    let mut morae = Vec::new();
    let mut i = 0;
    while i < normalized.len() {
        let (next, kind) = match normalized[i] {
            KanaChar::Long => (i + 1, MoraKind::Long),
            KanaChar::Base(GEMINATE) => (i + 1, MoraKind::Geminate),
            KanaChar::Base(MORA_NASAL) => (i + 1, MoraKind::Nasal),
            KanaChar::Base(base) => {
                let mut korean = String::new();
                let next = transliterate_step(normalized, i, &mut korean)?;
                let single = (next == i + 1).then_some(base);
                (next, syllable_kind(tables, single, &korean)?)
            }
        };
        morae.push(Mora { start: i, kind });
        i = next;
    }
    Some(morae)
}

fn latin_letters(gloss: &str) -> Option<Vec<char>> {
    let all_letters = !gloss.is_empty() && gloss.chars().all(|c| c.is_ascii_alphabetic());
    let acronym = gloss.chars().count() > 1 && gloss.chars().all(|c| c.is_ascii_uppercase());
    (all_letters && !acronym).then(|| gloss.to_ascii_lowercase().chars().collect())
}

struct Cursor<'a> {
    letters: &'a [char],
    tables: &'a GlossTables,
    position: usize,
}

impl Cursor<'_> {
    fn locate(&self, wanted: &str) -> Option<usize> {
        let mut skipped = 0;
        for (offset, letter) in self.letters[self.position..].iter().enumerate() {
            if wanted.contains(*letter) {
                return Some(self.position + offset);
            }
            if !self.tables.is_vowel(*letter) {
                skipped += 1;
                if skipped > MAX_SKIPPED_CONSONANTS {
                    return None;
                }
            }
        }
        None
    }

    fn consonant_end(&self, found: usize, wanted: &str) -> usize {
        match self.letters.get(found + 1) {
            Some(&next) if next == CLUSTER_MARK || wanted.contains(next) => found + 2,
            _ => found + 1,
        }
    }

    fn obstruent_follows(&self, end: usize) -> bool {
        self.letters.get(end).is_some_and(|&letter| {
            !self.tables.is_vowel(letter) && !self.tables.sonorants.contains(letter)
        })
    }

    fn vowel_follows(&self, end: usize) -> bool {
        let is_last = end + 1 == self.letters.len();
        let is_silent = |letter: char| is_last && letter == SILENT_FINAL_VOWEL;
        let is_sounded = |letter: char| self.tables.is_vowel(letter) && !is_silent(letter);
        self.letters.get(end).is_some_and(|&letter| is_sounded(letter))
    }
}

struct Alignment<'a> {
    cursor: Cursor<'a>,
    nasal_letters: String,
    plan: Vec<Placement>,
}

struct SyllableMora<'a> {
    start: usize,
    initial: u8,
    before: Option<&'a Mora>,
    short_vowel_before: bool,
}

impl Alignment<'_> {
    fn place_nasal(&mut self, start: usize) -> Option<()> {
        let found = self.cursor.locate(&self.nasal_letters)?;
        self.cursor.position = found + 1;
        let coda = self.cursor.tables.nasal_coda(self.cursor.letters[found])?;
        if coda != jong::N {
            self.plan[start] = Placement::NasalCoda(coda);
        }
        Some(())
    }

    fn place_syllable(
        &mut self,
        mora: SyllableMora<'_>,
        epenthetic: Option<&'static Epenthetic>,
    ) -> Option<bool> {
        let wanted = self.cursor.tables.letters_for(mora.initial)?;
        let found = self.cursor.locate(wanted)?;
        let end = self.cursor.consonant_end(found, wanted);
        let vowel = self.cursor.vowel_follows(end);
        self.cursor.position = if vowel { end + 1 } else { end };
        let letter = self.cursor.letters[found];
        if vowel {
            self.place_before_vowel(&mora, letter);
        } else if let Some(epenthetic) = epenthetic {
            self.place_epenthetic(&mora, epenthetic, letter, end);
        }
        Some(vowel)
    }

    fn place_before_vowel(&mut self, mora: &SyllableMora<'_>, letter: char) {
        let onset = self.cursor.tables.onset_coda(mora.initial, letter);
        let takes_coda = mora.before.is_some_and(|before| before.kind.takes_coda());
        if let (Some(coda), true) = (onset, takes_coda) {
            let adjustment = Adjustment { coda: Some(coda), shifts: None };
            self.plan[mora.start] = Placement::Adjusted(adjustment);
        }
        if self.cursor.tables.drops_geminate {
            self.drop_geminate(mora.before);
        }
    }

    fn place_epenthetic(
        &mut self,
        mora: &SyllableMora<'_>,
        epenthetic: &'static Epenthetic,
        letter: char,
        end: usize,
    ) {
        let stop = (mora.short_vowel_before && self.cursor.obstruent_follows(end))
            .then(|| self.cursor.tables.stop_coda(epenthetic.kana, letter))
            .flatten();
        let coda = epenthetic.coda_for(letter).or(stop);
        self.plan[mora.start] = Placement::Epenthetic(epenthetic, coda);
        self.drop_geminate(mora.before);
    }

    fn drop_geminate(&mut self, before: Option<&Mora>) {
        if let Some(geminate) = before.filter(|mora| matches!(mora.kind, MoraKind::Geminate)) {
            self.plan[geminate.start] = Placement::Dropped;
        }
    }
}

fn shift_agent_vowel(
    tables: &'static GlossTables,
    morae: &[Mora],
    letters: &[char],
    plan: &mut [Placement],
) {
    if let [.., agent, last] = morae
        && matches!(last.kind, MoraKind::Long)
        && matches!(agent.kind, MoraKind::Syllable { .. })
        && tables.is_agent_ending(letters)
    {
        let shifts = Some(tables.vowel_shifts.as_slice());
        let shifted = Adjustment { coda: None, shifts };
        match &mut plan[agent.start] {
            Placement::Adjusted(adjustment) => adjustment.shifts = shifts,
            slot @ Placement::Unmarked => *slot = Placement::Adjusted(shifted),
            _ => {}
        }
    }
}

fn align(
    tables: &'static GlossTables,
    normalized: &[KanaChar],
    letters: &[char],
) -> Option<Vec<Placement>> {
    let morae = split_morae(tables, normalized)?;
    let mut alignment = Alignment {
        plan: vec![Placement::Unmarked; normalized.len()],
        cursor: Cursor { letters, tables, position: 0 },
        nasal_letters: tables.nasal_letters(),
    };
    let mut vowel_before = false;
    for (index, mora) in morae.iter().enumerate() {
        let before = index.checked_sub(1).map(|previous| &morae[previous]);
        vowel_before = match &mora.kind {
            MoraKind::Silent => true,
            MoraKind::Long | MoraKind::Geminate => false,
            MoraKind::Nasal => {
                alignment.place_nasal(mora.start)?;
                false
            }
            MoraKind::Syllable { initial, epenthetic } => {
                let syllable = SyllableMora {
                    start: mora.start,
                    initial: *initial,
                    before,
                    short_vowel_before: vowel_before,
                };
                alignment.place_syllable(syllable, *epenthetic)?
            }
        };
    }
    let mut plan = alignment.plan;
    shift_agent_vowel(tables, &morae, letters, &mut plan);
    Some(plan)
}

pub(super) fn plan(normalized: &[KanaChar], gloss: &str) -> Option<Vec<Placement>> {
    let letters = latin_letters(gloss)?;
    align(TABLE.get(), normalized, &letters)
}

pub(super) fn aligns_to_word_tail(normalized: &[KanaChar], gloss: &str) -> bool {
    let Some(letters) = latin_letters(gloss) else {
        return false;
    };
    let tables = TABLE.get();
    let begins_syllable = |start: usize| {
        !tables.is_vowel(letters[start]) && tables.is_vowel(letters[start - 1])
    };
    (1..letters.len())
        .filter(|&start| begins_syllable(start))
        .any(|start| align(tables, normalized, &letters[start..]).is_some())
}
