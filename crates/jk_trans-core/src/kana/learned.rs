use std::collections::BTreeMap;
use std::ops::Range;

use unicode_normalization::UnicodeNormalization;

use super::{normalize_kana_text, transliterate_step};
use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::HashMap;
use crate::table_schema::{KANA_MORA_CLASS, KANA_READING, KANA_READING_OUTPUT_COLUMN};

const WORD_PART_SEPARATOR: char = '・';
const SOKUON: &str = "ッ";
const MORAIC_NASAL: &str = "ン";
const LONG_MARK: &str = "ー";
const BEFORE_WORD: &str = "^";
const AFTER_WORD: &str = "$";
const NOT_WORD_START: &str = "!^";
const UNKNOWN_CLASS: &str = "?";
const NOT_A_KEY: &str = "*";
const KEY_SEPARATOR: char = '\t';

const LEVEL_COLUMN: usize = 0;
const FIRST_KEY_COLUMN: usize = 1;
const KEY_COLUMN_COUNT: usize = 7;
const PREV1_KEY: usize = 1;

type Context<'a> = [&'a str; KEY_COLUMN_COUNT];

struct MoraClass {
    consonant: &'static str,
    vowel: &'static str,
    attached_vowel: Option<&'static str>,
}

struct Level {
    keyed: [bool; KEY_COLUMN_COUNT],
    has_word_start_wildcard: bool,
    outputs: HashMap<String, &'static str>,
}

pub struct KanaReader {
    classes: HashMap<char, MoraClass>,
    levels: Vec<Level>,
}

fn push_key(key: &mut String, cell: &str) {
    key.push_str(cell);
    key.push(KEY_SEPARATOR);
}

impl Level {
    fn new(keyed: [bool; KEY_COLUMN_COUNT]) -> Self {
        Self { keyed, has_word_start_wildcard: false, outputs: HashMap::default() }
    }

    fn insert(&mut self, row: &Row<'static>) -> Result<(), String> {
        let mut key = String::new();
        for (column, keyed) in (FIRST_KEY_COLUMN..).zip(self.keyed) {
            if keyed {
                push_key(&mut key, row.cell(column));
            }
        }
        let prev1 = row.cell(FIRST_KEY_COLUMN + PREV1_KEY);
        self.has_word_start_wildcard |= self.keyed[PREV1_KEY] && prev1 == NOT_WORD_START;
        match self.outputs.insert(key, row.cell(KANA_READING_OUTPUT_COLUMN)) {
            None => Ok(()),
            Some(_) => Err(row.cell_error(LEVEL_COLUMN, "an earlier row has the same key at the same level")),
        }
    }

    fn fill_key(&self, context: &Context<'_>, key: &mut String) {
        key.clear();
        for (cell, keyed) in context.iter().zip(self.keyed) {
            if keyed {
                push_key(key, cell);
            }
        }
    }

    fn output(&self, context: &Context<'_>, key: &mut String) -> Option<&'static str> {
        self.fill_key(context, key);
        if let Some(output) = self.outputs.get(key.as_str()) {
            return Some(*output);
        }
        if !self.has_word_start_wildcard || context[PREV1_KEY] == BEFORE_WORD {
            return None;
        }
        let mut wildcarded = *context;
        wildcarded[PREV1_KEY] = NOT_WORD_START;
        self.fill_key(&wildcarded, key);
        self.outputs.get(key.as_str()).copied()
    }
}

fn is_standalone_mora(mora: &str) -> bool {
    matches!(mora, SOKUON | MORAIC_NASAL | LONG_MARK)
}

fn is_marker(mora: &str) -> bool {
    is_standalone_mora(mora) || mora == BEFORE_WORD || mora == AFTER_WORD
}

impl KanaReader {
    fn attaches_to(&self, ch: char, previous: &str) -> bool {
        let is_small = self.classes.get(&ch).is_some_and(|class| class.attached_vowel.is_some());
        is_small && !is_standalone_mora(previous)
    }

    fn split_morae<'a>(&self, part: &'a str) -> Vec<&'a str> {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for (start, ch) in part.char_indices() {
            let end = start + ch.len_utf8();
            let attached = ranges
                .last_mut()
                .filter(|last| self.attaches_to(ch, &part[last.start..last.end]));
            match attached {
                Some(last) => last.end = end,
                None => ranges.push(start..end),
            }
        }
        ranges.into_iter().map(|range| &part[range]).collect()
    }

    fn vowel_class<'a>(&self, mora: &'a str) -> &'a str {
        if is_marker(mora) {
            return mora;
        }
        let mut chars = mora.chars();
        let first = chars.next();
        let attached = chars.next().and_then(|ch| self.classes.get(&ch));
        if let Some(vowel) = attached.and_then(|class| class.attached_vowel) {
            return vowel;
        }
        first.and_then(|ch| self.classes.get(&ch)).map_or(UNKNOWN_CLASS, |class| class.vowel)
    }

    fn consonant_class<'a>(&self, mora: &'a str) -> &'a str {
        if is_marker(mora) {
            return mora;
        }
        let base = mora.chars().next().and_then(|ch| self.classes.get(&ch));
        base.map_or(UNKNOWN_CLASS, |class| class.consonant)
    }

    fn context<'a>(&self, morae: &[&'a str], index: usize) -> Context<'a> {
        let before = |distance: usize| {
            index.checked_sub(distance).map_or(BEFORE_WORD, |earlier| morae[earlier])
        };
        let after = |distance: usize| morae.get(index + distance).copied().unwrap_or(AFTER_WORD);
        let previous = before(1);
        let next = after(1);
        [
            before(2),
            previous,
            morae[index],
            next,
            after(2),
            self.vowel_class(previous),
            self.consonant_class(next),
        ]
    }

    fn read_part(&self, part: &str) -> Option<String> {
        let morae = self.split_morae(part);
        let mut reading = String::new();
        let mut key = String::new();
        for (index, mora) in morae.iter().enumerate() {
            let context = self.context(&morae, index);
            match self.levels.iter().find_map(|level| level.output(&context, &mut key)) {
                Some(jamo) => reading.push_str(jamo),
                None => append_literal(&mut reading, mora)?,
            }
        }
        Some(reading)
    }

    fn read(&self, text: &str) -> Option<String> {
        let mut reading = String::new();
        for part in text.split(WORD_PART_SEPARATOR) {
            reading.push_str(&self.read_part(part)?);
        }
        Some(reading.nfc().collect())
    }
}

fn append_literal(reading: &mut String, mora: &str) -> Option<()> {
    let kana = normalize_kana_text(mora)?;
    let mut composed: String = reading.nfc().collect();
    let mut index = 0;
    while index < kana.len() {
        index = transliterate_step(&kana, index, &mut composed)?;
    }
    *reading = composed.nfd().collect();
    Some(())
}

fn load_classes() -> Result<HashMap<char, MoraClass>, String> {
    let mut classes = HashMap::default();
    for row in data_table::load_rows(&KANA_MORA_CLASS)? {
        let mut chars = row.cell(0).chars();
        let (Some(kana), None) = (chars.next(), chars.next()) else {
            return Err(row.cell_error(0, "must be a single kana"));
        };
        let class = MoraClass {
            consonant: row.cell(1),
            vowel: row.cell(2),
            attached_vowel: row.optional(3),
        };
        if classes.insert(kana, class).is_some() {
            return Err(row.cell_error(0, "an earlier row has the same kana"));
        }
    }
    Ok(classes)
}

fn load_levels() -> Result<Vec<Level>, String> {
    let mut levels: BTreeMap<usize, Level> = BTreeMap::new();
    for row in data_table::load_rows(&KANA_READING)? {
        let number: usize = row
            .cell(LEVEL_COLUMN)
            .parse()
            .map_err(|_| row.cell_error(LEVEL_COLUMN, "level must be a number"))?;
        let keyed = std::array::from_fn(|key| row.cell(FIRST_KEY_COLUMN + key) != NOT_A_KEY);
        let level = levels.entry(number).or_insert_with(|| Level::new(keyed));
        if level.keyed != keyed {
            return Err(row.cell_error(LEVEL_COLUMN, "key columns changed within the same level"));
        }
        level.insert(&row)?;
    }
    Ok(levels.into_values().rev().collect())
}

fn load_table() -> Result<KanaReader, String> {
    Ok(KanaReader { classes: load_classes()?, levels: load_levels()? })
}

pub static TABLE: DataTable<KanaReader> = DataTable::new(load_table);

pub fn read_katakana_word(text: &str) -> Option<String> {
    TABLE.get().read(text)
}
