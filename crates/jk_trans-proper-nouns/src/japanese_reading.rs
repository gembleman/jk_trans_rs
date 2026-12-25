use std::collections::{HashMap, HashSet};

use jk_trans_rules_ir::char_class::{is_kana, is_kanji};
use jk_trans_text_base::kana_char::hiragana_to_katakana;

use crate::proper_noun::table_reading;

const LONG_MARK: char = 'ー';
const REPEAT_MARK: char = '々';
const MAX_COMPOUND_CHARS: usize = 6;
const MAX_LEARNED_KANA: usize = 4;
const LEARNING_ROUNDS: usize = 2;

type Kana = Vec<char>;

fn is_kanji_like(character: char) -> bool {
    is_kanji(character) || matches!(character, 'ヶ' | 'ヵ')
}

fn is_vowel_kana(character: char) -> bool {
    matches!(character, 'ア' | 'イ' | 'ウ' | 'エ' | 'オ')
}

fn katakana_key(character: char) -> char {
    let katakana = hiragana_to_katakana(character);
    match katakana {
        'ヅ' => 'ズ',
        'ヂ' => 'ジ',
        'ヲ' => 'オ',
        'ヶ' => 'ケ',
        'ヵ' => 'カ',
        other => other,
    }
}

fn kana_of(text: &str) -> Kana {
    text.chars().map(katakana_key).collect()
}

fn is_same_kana(spelled: char, heard: char) -> bool {
    spelled == heard
        || (spelled == LONG_MARK && is_vowel_kana(heard))
        || (heard == LONG_MARK && is_vowel_kana(spelled))
}

fn piece_end(reading: &[char], start: usize, piece: &[char]) -> Option<usize> {
    let end = start.checked_add(piece.len())?;
    let window = reading.get(start..end)?;
    let is_match = window.iter().zip(piece).all(|(&heard, &spelled)| is_same_kana(spelled, heard));
    is_match.then_some(end)
}

fn positions_from(start: usize, reading_length: usize) -> Vec<bool> {
    let mut positions = vec![false; reading_length + 1];
    if let Some(slot) = positions.get_mut(start) {
        *slot = true;
    }
    positions
}

fn reaches_end(positions: &[bool]) -> bool {
    positions.last().copied().unwrap_or(false)
}

fn reachable(positions: &[bool]) -> impl Iterator<Item = usize> + '_ {
    positions.iter().enumerate().filter(|&(_, &is_reachable)| is_reachable).map(|(at, _)| at)
}

fn mark_piece_ends(reading: &[char], starts: &[bool], piece: &[char], ends: &mut [bool]) {
    for start in reachable(starts) {
        let Some(end) = piece_end(reading, start, piece) else {
            continue;
        };
        if let Some(slot) = ends.get_mut(end) {
            *slot = true;
        }
    }
}

pub struct KanjiReadings {
    by_kanji: HashMap<char, HashSet<Kana>>,
    compounds: Vec<(Vec<char>, Kana)>,
}

impl Default for KanjiReadings {
    fn default() -> Self {
        Self::new()
    }
}

impl KanjiReadings {
    pub fn new() -> Self {
        let mut by_kanji: HashMap<char, HashSet<Kana>> = HashMap::new();
        for letter in ['ヶ', 'ヵ'] {
            by_kanji.entry(letter).or_default().insert(vec![katakana_key(letter)]);
        }
        Self { by_kanji, compounds: Vec::new() }
    }

    pub fn add_word(&mut self, surface: &str, pronunciation: &str) {
        let characters: Vec<char> = surface.chars().collect();
        if !characters.iter().all(|&character| is_kanji_like(character)) {
            return;
        }
        let Some(reading) = table_reading(pronunciation) else {
            return;
        };
        let reading = kana_of(&reading);
        let first = characters.first().copied();
        let is_compound = (2..=MAX_COMPOUND_CHARS).contains(&characters.len());
        match first {
            Some(kanji) if characters.len() == 1 && kanji != REPEAT_MARK => {
                self.by_kanji.entry(kanji).or_default().insert(reading);
            }
            _ if is_compound => self.compounds.push((characters, reading)),
            _ => {}
        }
    }

    pub fn learn_from_compounds(&mut self) {
        for _ in 0..LEARNING_ROUNDS {
            let learned: Vec<(char, Kana)> = self
                .compounds
                .iter()
                .flat_map(|(characters, reading)| self.learned_from(characters, reading))
                .collect();
            for (kanji, piece) in learned {
                self.by_kanji.entry(kanji).or_default().insert(piece);
            }
        }
        self.compounds = Vec::new();
    }

    pub fn confirms(&self, surface: &str, reading: &str) -> bool {
        let characters: Vec<char> = surface.chars().collect();
        let reading = kana_of(reading);
        let start = positions_from(0, reading.len());
        reaches_end(&self.reach(&characters, None, &reading, start))
    }

    fn step(
        &self,
        character: char,
        previous: Option<char>,
        reading: &[char],
        starts: &[bool],
    ) -> Vec<bool> {
        let mut ends = vec![false; starts.len()];
        let unit = if character == REPEAT_MARK { previous } else { Some(character) };
        let Some(unit) = unit else {
            return ends;
        };
        if is_kanji_like(unit) {
            for piece in self.by_kanji.get(&unit).into_iter().flatten() {
                mark_piece_ends(reading, starts, piece, &mut ends);
            }
        } else if is_kana(unit) || unit == LONG_MARK {
            mark_piece_ends(reading, starts, &[katakana_key(unit)], &mut ends);
        }
        ends
    }

    fn reach(
        &self,
        characters: &[char],
        previous: Option<char>,
        reading: &[char],
        start: Vec<bool>,
    ) -> Vec<bool> {
        let mut positions = start;
        let mut previous = previous;
        for &character in characters {
            positions = self.step(character, previous, reading, &positions);
            if character != REPEAT_MARK {
                previous = Some(character);
            }
            if !positions.contains(&true) {
                break;
            }
        }
        positions
    }

    fn sole_piece(&self, characters: &[char], index: usize, reading: &[char]) -> Option<Kana> {
        let unknown = *characters.get(index)?;
        let first = positions_from(0, reading.len());
        let before = self.reach(characters.get(..index)?, None, reading, first);
        let after = characters.get(index + 1..)?;
        let mut spans = Vec::new();
        for start in reachable(&before) {
            let longest = (start + MAX_LEARNED_KANA).min(reading.len());
            for end in start + 1..=longest {
                let from_end = positions_from(end, reading.len());
                let rest = self.reach(after, Some(unknown), reading, from_end);
                if reaches_end(&rest) {
                    spans.push(start..end);
                }
            }
        }
        let [only] = spans.as_slice() else {
            return None;
        };
        reading.get(only.clone()).map(<[char]>::to_vec)
    }

    fn learned_from(&self, characters: &[char], reading: &[char]) -> Vec<(char, Kana)> {
        let unknowns = characters
            .iter()
            .enumerate()
            .filter(|&(_, &character)| character != REPEAT_MARK && is_kanji_like(character));
        unknowns
            .filter_map(|(index, &kanji)| {
                let piece = self.sole_piece(characters, index, reading)?;
                let is_known =
                    self.by_kanji.get(&kanji).is_some_and(|known| known.contains(&piece));
                (!is_known).then_some((kanji, piece))
            })
            .collect()
    }
}
