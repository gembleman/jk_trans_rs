use jk_trans_text::kana_char::{hiragana_vowel, is_small_vowel, katakana_to_hiragana};

use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::HashMap;
use crate::hangul::{jong, last_syllable, set_last_jong};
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

struct SoundUnit<'a> {
    row: &'a SoundRow,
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
            let cry = len >= MIN_CRY_KEY_CHARS
                && kana[at..at + len].iter().all(|&c| full_size_vowel(c) == full_size_vowel(tail));
            let mut drawn = tail;
            at += len;
            let mut unit = SoundUnit { row, drawl: 0, closed: false, cry };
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

fn is_vowel_kana(character: char) -> bool {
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

const CRY_END: char = '!';
const MAX_CRY_HEAD_CHARS: usize = 4;
const MAX_EI_HEAD_CHARS: usize = 2;
const MIN_BARE_EI_DRAWL: usize = 3;
const MIN_HEADLESS_DRAWL: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CryShape {
    Ya,
    Ei,
    Drawn,
}

pub struct DrawnCry {
    pub shape: CryShape,
    pub head: String,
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
        return (bare || led).then_some((CryShape::Ei, drawl));
    }
    let drawl = trailing_count(body, |c| draws_row('あ', c));
    let head = &body[..body.len() - drawl];
    let ya_head = (2..=MAX_CRY_HEAD_CHARS).contains(&head.len())
        && (head.ends_with(&['や']) || head.ends_with(&['り', 'ゃ']));
    if ya_head {
        return Some((CryShape::Ya, drawl));
    }
    let &tail = body.last()?;
    let vowel = match tail {
        LONG_MARK => return None,
        _ => hiragana_vowel(full_size_vowel(tail))?,
    };
    let drawl = trailing_count(body, |c| draws_row(vowel, c));
    let drawn_from = body[..body.len() - drawl].last();
    let stretched = drawn_from.is_some_and(|&c| hiragana_vowel(full_size_vowel(c)) == Some(vowel));
    (stretched && drawl >= MIN_HEADLESS_DRAWL).then_some((CryShape::Drawn, drawl))
}

fn drawn_out(kana: &[char], drawl: usize) -> String {
    let end = kana.len() - drawl + drawl.min(MAX_DRAWL);
    let mut vowel = None;
    kana[..end]
        .iter()
        .map(|&character| {
            let full = match character {
                LONG_MARK => vowel.unwrap_or(LONG_MARK),
                other => full_size_vowel(other),
            };
            let glides = character != LONG_MARK
                && full != character
                && vowel != hiragana_vowel(full);
            vowel = hiragana_vowel(full).or(vowel);
            if glides { character } else { full }
        })
        .collect()
}

pub fn drawn_cry(phrase: &str) -> Option<DrawnCry> {
    let kana = normalized_kana(phrase)?;
    let cuts = trailing_count(&kana, |c| c == CUT_MARK);
    let body = &kana[..kana.len() - cuts];
    let (shape, drawl) = cry_shape(body)?;
    let tail_from = body.len() - usize::from(shape == CryShape::Ei);
    let marked = body[..tail_from].iter().any(|&c| c == LONG_MARK || full_size_vowel(c) != c);
    let strong = cuts > 0 || drawl >= MIN_HEADLESS_DRAWL || marked;
    if drawl == 0 && cuts == 0 {
        return None;
    }
    let head = body[..tail_from - drawl].iter().collect();
    let mut spelled = drawn_out(&body[..tail_from], drawl);
    if shape == CryShape::Ei {
        spelled.push('い');
    }
    if cuts > 0 || shape == CryShape::Ei {
        spelled.push(CUT_MARK);
    }
    let korean = super::transliterate_kana(&spelled)?;
    Some(DrawnCry { shape, head, strong, korean })
}

pub fn is_exclaiming(surface: &str) -> bool {
    surface.contains(CRY_END) || surface.contains('！')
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

pub fn spell_sound_phrase(phrase: &str) -> Option<String> {
    let kana = normalized_kana(phrase)?;
    let units = SOUND_TABLE.get().units(&kana)?;
    match units.as_slice() {
        [] => None,
        [only] => only.spelled_alone(),
        several if several.iter().any(|unit| unit.cry) => None,
        several => several.iter().map(SoundUnit::spelled).collect(),
    }
}
