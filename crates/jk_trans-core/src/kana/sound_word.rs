use jk_trans_text::kana_char::{hiragana_vowel, is_small_vowel, katakana_to_hiragana};

use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::HashMap;
use crate::hangul::{Syllable, jong, last_syllable, plain_series_initial, set_last_jong};
use crate::table_schema::SOUND_WORD;

const KEY_COLUMN: usize = 0;
const BARE_COLUMN: usize = 1;
const STEM_COLUMN: usize = 2;
const CLOSED_COLUMN: usize = 3;
const LEAD_COLUMN: usize = 4;
const TRAIL_COLUMN: usize = 5;
const LONG_MARK: char = 'ー';
const CUT_MARK: char = 'っ';
const NASAL: char = 'ん';
const NASAL_DRAWL: char = 'ぅ';
const BREATH_KANA: char = 'ふ';
const OPEN_VOWEL: char = 'あ';
const GLIDE_VOWEL: char = 'う';
const PACED_MARK: char = '、';
const MAX_DRAWL: usize = 3;
const MIN_CRY_KEY_CHARS: usize = 3;

struct SoundRow {
    bare: Option<&'static str>,
    stem: Option<&'static str>,
    closed: Option<&'static str>,
    lead: Option<&'static str>,
    trail: Option<&'static str>,
}

struct SoundRows {
    by_key: HashMap<&'static str, SoundRow>,
    longest_key: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UnitSound {
    Nasal,
    Glide,
    Breath,
    Listed,
}

impl UnitSound {
    fn of(key: &[char]) -> Self {
        let Some((&tail, before)) = key.split_last() else {
            return Self::Listed;
        };
        if key.iter().all(|&c| c == NASAL) {
            Self::Nasal
        } else if key.iter().all(|&c| full_size_vowel(c) == GLIDE_VOWEL) {
            Self::Glide
        } else if tail == BREATH_KANA && before.iter().all(|&c| full_size_vowel(c) == OPEN_VOWEL) {
            Self::Breath
        } else {
            Self::Listed
        }
    }
}

struct SoundUnit<'a> {
    row: &'a SoundRow,
    sound: UnitSound,
    vowel: Option<char>,
    sounds_as_written: bool,
    drawl: usize,
    closed: bool,
    cry: bool,
}

fn load_rows() -> Result<SoundRows, String> {
    let mut rows = SoundRows { by_key: HashMap::default(), longest_key: 0 };
    for row in data_table::load_rows(&SOUND_WORD)? {
        insert_row(&mut rows, &row)?;
    }
    Ok(rows)
}

fn insert_row(rows: &mut SoundRows, row: &Row<'static>) -> Result<(), String> {
    let key = row.cell(KEY_COLUMN);
    let sound = SoundRow {
        bare: row.optional(BARE_COLUMN),
        stem: row.optional(STEM_COLUMN),
        closed: row.optional(CLOSED_COLUMN),
        lead: row.optional(LEAD_COLUMN),
        trail: row.optional(TRAIL_COLUMN),
    };
    rows.longest_key = rows.longest_key.max(key.chars().count());
    match rows.by_key.insert(key, sound) {
        None => Ok(()),
        Some(_) => Err(row.cell_error(KEY_COLUMN, "an earlier row has the same key")),
    }
}

fn first_initial(korean: &str) -> Option<u8> {
    let first = korean.chars().next().and_then(Syllable::from_char)?;
    Some(plain_series_initial(first).cho)
}

impl SoundRow {
    fn sounds_as(&self, written: &[char]) -> bool {
        let read = super::transliterate_kana(&String::from_iter(written));
        let spelled = self.stem.and_then(first_initial);
        spelled.is_some() && spelled == read.as_deref().and_then(first_initial)
    }
}

static SOUND_TABLE: DataTable<SoundRows> = DataTable::new(load_rows);

fn normalized_kana(phrase: &str) -> Option<Vec<char>> {
    let mut kana = Vec::new();
    for character in phrase.chars().map(katakana_to_hiragana) {
        if !matches!(character, 'ぁ'..='ゖ' | LONG_MARK) {
            return None;
        }
        if character != LONG_MARK || kana.last() != Some(&LONG_MARK) {
            kana.push(character);
        }
    }
    Some(kana)
}

impl SoundRows {
    fn key_at(&self, kana: &[char], at: usize, shortest: usize) -> Option<(&SoundRow, usize)> {
        let longest = self.longest_key.min(kana.len() - at);
        (shortest..=longest).rev().find_map(|len| {
            let written = &kana[at..at + len];
            let exact: String = written.iter().collect();
            let row = self.by_key.get(exact.as_str()).or_else(|| {
                let drawn_vowels = written.iter().copied().all(is_vowel_kana);
                let full_size: String = written.iter().copied().map(full_size_vowel).collect();
                self.by_key.get(full_size.as_str()).filter(|_| drawn_vowels)
            });
            row.map(|row| (row, len))
        })
    }

    fn opens_new_sound(&self, kana: &[char], at: usize, tail: char) -> bool {
        self.key_at(kana, at, 2)
            .is_some_and(|(_, len)| !kana[at + 1..at + len].iter().all(|&next| draws(tail, next)))
    }

    fn units(&self, kana: &[char]) -> Option<Vec<SoundUnit<'_>>> {
        let mut units = Vec::new();
        let mut at = 0;
        while at < kana.len() {
            let (row, len) = self.key_at(kana, at, 1)?;
            let tail = kana[at + len - 1];
            let sound = UnitSound::of(&kana[at..at + len]);
            let sounds_as_written = row.sounds_as(&kana[at..at + len]);
            let vowel = hiragana_vowel(full_size_vowel(tail));
            let cry = len >= MIN_CRY_KEY_CHARS
                && kana[at..at + len].iter().all(|&c| full_size_vowel(c) == full_size_vowel(tail));
            let mut drawn = tail;
            at += len;
            let (drawl, closed) = (0, false);
            let mut unit = SoundUnit { row, sound, vowel, sounds_as_written, drawl, closed, cry };
            while let Some(&next) = kana.get(at) {
                if next == CUT_MARK {
                    unit.closed = true;
                } else if !unit.closed
                    && (draws(tail, next) || draws(drawn, next))
                    && !self.opens_new_sound(kana, at, tail)
                {
                    unit.drawl += 1;
                    if next != LONG_MARK {
                        drawn = next;
                    }
                } else {
                    break;
                }
                at += 1;
            }
            units.push(unit);
        }
        Some(units)
    }
}

fn full_size_vowel(character: char) -> char {
    hiragana_vowel(character).filter(|_| is_small_vowel(character)).unwrap_or(character)
}

pub fn is_vowel_kana(character: char) -> bool {
    let full_size = full_size_vowel(character);
    hiragana_vowel(full_size) == Some(full_size)
}

fn draws(last: char, next: char) -> bool {
    let vowel = hiragana_vowel(last);
    next == LONG_MARK
        || next == last
        || vowel == Some(next)
        || (is_small_vowel(next) && vowel == hiragana_vowel(next))
        || (last == NASAL && next == NASAL_DRAWL)
}

impl SoundUnit<'_> {
    fn spelled_alone(&self) -> Option<String> {
        if self.drawl == 0 && !self.closed {
            return self.row.bare.map(str::to_owned);
        }
        self.spelled()
    }

    fn spelled(&self) -> Option<String> {
        let stem = self.row.stem?;
        let drawl = if self.cry { self.drawl } else { self.drawl.min(MAX_DRAWL) };
        let closing = self.row.closed.filter(|_| self.closed);
        let trail = self.row.trail.filter(|_| drawl > 0);
        let head = if trail.is_none() { closing.unwrap_or(stem) } else { stem };
        let mut korean = self.row.lead.map_or_else(String::new, |lead| lead.repeat(drawl));
        korean.push_str(head);
        let Some(trail) = trail else {
            return Some(korean);
        };
        korean.push_str(&trail.repeat(drawl));
        let coda = closing.and_then(last_syllable).map_or(jong::NONE, |syllable| syllable.jong);
        Some(if coda == jong::NONE { korean } else { set_last_jong(&korean, coda) })
    }
}

fn join_units(units: &[SoundUnit]) -> Option<String> {
    let mut korean = String::new();
    let mut before = None;
    for (at, unit) in units.iter().enumerate() {
        let drawn = unit.drawl > 0 || unit.closed;
        let after_open = before == Some(OPEN_VOWEL);
        let open_syllable = last_syllable(&korean).is_some_and(|last| last.jong == jong::NONE);
        match unit.sound {
            UnitSound::Nasal if before.is_some() && open_syllable => {
                korean = set_last_jong(&korean, jong::NG);
            }
            UnitSound::Glide if after_open => {
                let glide = String::from(GLIDE_VOWEL).repeat(1 + unit.drawl.min(MAX_DRAWL));
                korean.push_str(&super::transliterate_kana(&glide)?);
            }
            UnitSound::Breath if after_open && !drawn && at + 1 == units.len() => {
                let breath = String::from_iter([OPEN_VOWEL, BREATH_KANA]);
                korean.push_str(&super::transliterate_kana(&breath)?);
            }
            _ => korean.push_str(&unit.spelled()?),
        }
        before = unit.vowel.filter(|_| unit.sounds_as_written && !unit.closed);
    }
    Some(korean)
}

const CRY_END: char = '!';
const MAX_CRY_HEAD_CHARS: usize = 4;
const MAX_EI_HEAD_CHARS: usize = 2;
const MIN_BARE_EI_DRAWL: usize = 3;
const MIN_HEADLESS_DRAWL: usize = 2;
const E_ROW: char = 'え';
const MIN_SURPRISE_DRAWL: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CryShape {
    Ya,
    Ei,
    Drawn,
}

pub struct DrawnCry {
    pub shape: CryShape,
    pub head: String,
    pub opening: String,
    pub drawl: usize,
    pub nasal: bool,
    pub strong: bool,
    pub korean: String,
}

fn trailing_count(kana: &[char], belongs: impl Fn(char) -> bool) -> usize {
    kana.iter().rev().take_while(|&&c| belongs(c)).count()
}

fn draws_row(vowel: char, next: char) -> bool {
    next == LONG_MARK || full_size_vowel(next) == vowel
}

fn cry_shape(body: &[char]) -> Option<(CryShape, usize)> {
    let (&last, before) = body.split_last()?;
    if last == 'い' {
        let drawl = trailing_count(before, |c| draws_row('え', c));
        let head = &before[..before.len() - drawl];
        let bare = head.is_empty() && drawl >= MIN_BARE_EI_DRAWL;
        let led = head.len() <= MAX_EI_HEAD_CHARS
            && drawl > 0
            && head.last().is_some_and(|&c| hiragana_vowel(c) == Some('え'));
        if bare || led {
            return Some((CryShape::Ei, drawl));
        }
    }
    let drawl = trailing_count(body, |c| draws_row('あ', c));
    let head = &body[..body.len() - drawl];
    let ya_head = (2..=MAX_CRY_HEAD_CHARS).contains(&head.len())
        && (head.ends_with(&['や']) || head.ends_with(&['り', 'ゃ']));
    if ya_head {
        return Some((CryShape::Ya, drawl));
    }
    let tail = body.iter().rev().copied().find(|&c| c != LONG_MARK)?;
    let vowel = hiragana_vowel(full_size_vowel(tail))?;
    let row = trailing_count(body, |c| draws_row(vowel, c));
    let drawn_from = body[..body.len() - row].last();
    let stretched = drawn_from.is_some_and(|&c| hiragana_vowel(full_size_vowel(c)) == Some(vowel));
    let drawl = if stretched { row } else { row.saturating_sub(1) };
    let marked = body[body.len() - drawl..].iter().any(|&c| is_drawn_mark(c));
    let drawn = drawl >= MIN_HEADLESS_DRAWL || drawl > 0 && marked;
    (drawn && drawl < body.len()).then_some((CryShape::Drawn, drawl))
}

fn is_drawn_mark(character: char) -> bool {
    character == LONG_MARK || full_size_vowel(character) != character
}

fn drawn_out(kana: &[char], drawl: usize) -> String {
    let end = kana.len() - drawl + drawl.min(MAX_DRAWL);
    let mut vowel = None;
    let mut previous = None;
    kana[..end]
        .iter()
        .map(|&character| {
            let full = match character {
                LONG_MARK => vowel.unwrap_or(LONG_MARK),
                other => full_size_vowel(other),
            };
            let glides = character != LONG_MARK
                && full != character
                && previous != Some(BREATH_KANA)
                && vowel != hiragana_vowel(full);
            previous = Some(character);
            vowel = hiragana_vowel(full).or(vowel);
            if glides { character } else { full }
        })
        .collect()
}

fn closer_count(kana: &[char]) -> usize {
    trailing_count(kana, |c| c == CUT_MARK || c == NASAL)
}

pub fn drawn_cry(phrase: &str) -> Option<DrawnCry> {
    let kana = normalized_kana(phrase)?;
    let (body, closers) = kana.split_at(kana.len() - closer_count(&kana));
    let (shape, drawl) = cry_shape(body)?;
    let cut = closers.contains(&CUT_MARK);
    let nasal = closers.contains(&NASAL);
    let tail_from = body.len() - usize::from(shape == CryShape::Ei);
    let marked = body[..tail_from].iter().any(|&c| is_drawn_mark(c));
    let strong = cut || drawl >= MIN_HEADLESS_DRAWL || marked;
    if drawl == 0 && !cut {
        return None;
    }
    let head_end = tail_from - drawl;
    let head = body[..head_end].iter().collect();
    let opening = body[..body.len().min(head_end + 1)].iter().collect();
    let mut spelled = drawn_out(&body[..tail_from], drawl);
    if shape == CryShape::Ei {
        spelled.push('い');
    }
    if cut || shape == CryShape::Ei {
        spelled.push(CUT_MARK);
    }
    let mut korean = super::transliterate_kana(&spelled)?;
    if nasal {
        korean = set_last_jong(&korean, jong::NG);
    }
    Some(DrawnCry { shape, head, opening, drawl, nasal, strong, korean })
}

pub fn surprised_shout(phrase: &str) -> Option<String> {
    let kana = normalized_kana(phrase)?;
    let (body, closers) = kana.split_at(kana.len() - trailing_count(&kana, |c| c == CUT_MARK));
    let drawl = trailing_count(body, |c| draws_row(E_ROW, c));
    let opens_row = body.get(body.len() - drawl).is_some_and(|&c| c != LONG_MARK);
    let vowels = body.iter().all(|&c| c == LONG_MARK || is_vowel_kana(c));
    if drawl < MIN_SURPRISE_DRAWL || !opens_row || !vowels {
        return None;
    }
    let mut spelled = drawn_out(body, drawl);
    if !closers.is_empty() {
        spelled.push(CUT_MARK);
    }
    super::transliterate_kana(&spelled)
}

pub fn is_exclaiming(surface: &str) -> bool {
    surface.contains(CRY_END) || surface.contains('！')
}

pub fn is_questioning(surface: &str) -> bool {
    surface.contains('?') || surface.contains('？')
}

pub fn drawls_on(host: &str, tail: &str) -> bool {
    let sounded = host.chars().rev().map(katakana_to_hiragana);
    let last = sounded.skip_while(|&c| c == CUT_MARK || c == LONG_MARK).next();
    let Some(vowel) = last.and_then(|c| hiragana_vowel(full_size_vowel(c))) else {
        return false;
    };
    let mut drawn = tail.chars().map(katakana_to_hiragana).filter(|&c| c != CUT_MARK).peekable();
    drawn.peek().is_some() && drawn.all(|c| draws_row(vowel, c))
}

pub fn paced_sound(phrase: &str) -> Option<String> {
    let mut key: String = normalized_kana(phrase)?.into_iter().collect();
    key.push(PACED_MARK);
    SOUND_TABLE.get().by_key.get(key.as_str())?.bare.map(str::to_owned)
}

pub fn spell_sound_phrase(phrase: &str) -> Option<String> {
    let kana = normalized_kana(phrase)?;
    let units = SOUND_TABLE.get().units(&kana)?;
    match units.as_slice() {
        [] => None,
        [only] => only.spelled_alone(),
        several if several.iter().any(|unit| unit.cry) => None,
        several => join_units(several),
    }
}
