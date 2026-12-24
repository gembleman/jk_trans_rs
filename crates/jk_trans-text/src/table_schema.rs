use crate::data_source::file;

const CELL_SEPARATOR: char = '\t';

pub struct TableSchema {
    pub file: &'static str,
    pub columns: &'static [&'static str],
    pub required: usize,
    pub blank: Option<&'static str>,
    pub may_be_empty: &'static [usize],
    pub token_keys: &'static [&'static str],
}

const MAX_COLUMNS: usize = 12;
const CELL_BOUNDS: usize = MAX_COLUMNS + 2;

struct CellStarts {
    starts: [u32; CELL_BOUNDS],
    count: usize,
}

impl CellStarts {
    fn new() -> Self {
        CellStarts { starts: [0; CELL_BOUNDS], count: 1 }
    }

    fn separate(&mut self, at: usize) {
        self.set_start(self.count, at + CELL_SEPARATOR.len_utf8());
        self.count += 1;
    }

    fn close(&mut self, line_len: usize) {
        self.set_start(self.count, line_len + CELL_SEPARATOR.len_utf8());
    }

    fn set_start(&mut self, index: usize, at: usize) {
        if let Some(start) = self.starts.get_mut(index) {
            *start = at as u32;
        }
    }

    fn first_empty(&self, allowed: &[usize]) -> Option<usize> {
        let bounds = self.starts[..=self.count].windows(2);
        let empty = |pair: &[u32]| pair[1] - pair[0] == CELL_SEPARATOR.len_utf8() as u32;
        let mut cells = bounds.enumerate();
        cells.find(|(index, pair)| empty(pair) && !allowed.contains(index)).map(|(index, _)| index)
    }

    fn range(&self, index: usize) -> Option<std::ops::Range<usize>> {
        let end_of = |next: u32| next as usize - CELL_SEPARATOR.len_utf8();
        (index < self.count).then(|| self.starts[index] as usize..end_of(self.starts[index + 1]))
    }
}

const WORD_BYTES: usize = 8;
const CONTROL_BOUND: u8 = b'\r' + 1;
const LOW_SEVEN_BITS: u64 = u64::from_ne_bytes([0x7F; WORD_BYTES]);
const CONTROL_CARRY: u64 = u64::from_ne_bytes([0x80 - CONTROL_BOUND; WORD_BYTES]);

struct ControlBytes<'a> {
    words: std::slice::Iter<'a, [u8; WORD_BYTES]>,
    tail: &'a [u8],
    base: usize,
    marks: u64,
}

impl<'a> ControlBytes<'a> {
    fn of(bytes: &'a [u8]) -> Self {
        let (words, tail) = bytes.as_chunks();
        ControlBytes { words: words.iter(), tail, base: 0_usize.wrapping_sub(WORD_BYTES), marks: 0 }
    }

    fn next_word(&mut self) -> Option<[u8; WORD_BYTES]> {
        if let Some(word) = self.words.next() {
            return Some(*word);
        }
        if self.tail.is_empty() {
            return None;
        }
        let mut word = [u8::MAX; WORD_BYTES];
        word[..self.tail.len()].copy_from_slice(std::mem::take(&mut self.tail));
        Some(word)
    }
}

impl Iterator for ControlBytes<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        while self.marks == 0 {
            let word = u64::from_le_bytes(self.next_word()?);
            self.marks = !(((word & LOW_SEVEN_BITS) + CONTROL_CARRY) | word) & !LOW_SEVEN_BITS;
            self.base = self.base.wrapping_add(WORD_BYTES);
        }
        let at = self.base + (self.marks.trailing_zeros() / u8::BITS) as usize;
        self.marks &= self.marks - 1;
        Some(at)
    }
}

struct SplitLine<'a> {
    number: usize,
    line: &'a str,
    cells: CellStarts,
}

struct SplitLines<'a> {
    text: &'a str,
    controls: ControlBytes<'a>,
    start: usize,
    number: usize,
}

impl<'a> SplitLines<'a> {
    fn of(text: &'a str) -> Self {
        SplitLines { text, controls: ControlBytes::of(text.as_bytes()), start: 0, number: 0 }
    }
}

impl<'a> Iterator for SplitLines<'a> {
    type Item = SplitLine<'a>;

    fn next(&mut self) -> Option<SplitLine<'a>> {
        let start = self.start;
        if start >= self.text.len() {
            return None;
        }
        let mut cells = CellStarts::new();
        let end = loop {
            let Some(at) = self.controls.next() else {
                break self.text.len();
            };
            match self.text.as_bytes()[at] {
                b'\n' => break at,
                b'\t' => cells.separate(at - start),
                _ => {}
            }
        };
        self.start = end + 1;
        self.number += 1;
        let line = self.text[start..end].trim_end_matches('\r');
        cells.close(line.len());
        Some(SplitLine { number: self.number, line, cells })
    }
}

pub struct Row<'a> {
    pub file: &'static str,
    pub number: usize,
    pub line: &'a str,
    cells: CellStarts,
    columns: &'static [&'static str],
    blank: Option<&'static str>,
}

fn cell_column(line: &str, index: usize) -> usize {
    let cells = line.split(CELL_SEPARATOR).take(index);
    let before: usize = cells.map(|cell| cell.len() + CELL_SEPARATOR.len_utf8()).sum();
    before.min(line.len()) + 1
}

impl<'a> Row<'a> {
    fn get(&self, index: usize) -> Option<&'a str> {
        self.cells.range(index).map(|range| &self.line[range])
    }

    pub fn cell(&self, index: usize) -> &'a str {
        self.get(index).unwrap_or_else(|| panic!("{}", self.cell_error(index, "missing cell")))
    }

    pub fn optional(&self, index: usize) -> Option<&'a str> {
        self.get(index).filter(|cell| Some(*cell) != self.blank)
    }

    fn cell_column(&self, index: usize) -> usize {
        self.cells.range(index).map_or(self.line.len(), |range| range.start) + 1
    }

    pub fn error(&self, reason: &str) -> String {
        format!("{}:{}:1 {reason}: {:?}", self.file, self.number, self.line)
    }

    pub fn cell_error(&self, index: usize, reason: &str) -> String {
        let name = self.columns.get(index).copied().unwrap_or("?");
        let column = self.cell_column(index);
        format!("{}:{}:{column} ({name}) {reason}: {:?}", self.file, self.number, self.line)
    }
}

impl TableSchema {
    pub fn text(&self) -> &'static str {
        crate::data_source::selected_table_text(self.file)
    }

    pub fn rows<'a>(&self, text: &'a str) -> Result<Vec<Row<'a>>, String> {
        let mut rows = Vec::with_capacity(line_bound(text));
        for row in self.read_rows(text)? {
            rows.push(row?);
        }
        Ok(rows)
    }

    pub fn read_rows<'a>(
        &self,
        text: &'a str,
    ) -> Result<impl Iterator<Item = Result<Row<'a>, String>>, String> {
        assert!(self.columns.len() <= MAX_COLUMNS, "{}: more than {MAX_COLUMNS} columns", self.file);
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut lines = SplitLines::of(text)
            .filter(|split| !split.line.is_empty() && !split.line.starts_with('#'));
        let Some(SplitLine { number: header_number, line: header, .. }) = lines.next() else {
            return Err(format!("{}:1:1 no column name header line", self.file));
        };
        let expected = self.columns.join("\t");
        if header != expected {
            let cells = header.split(CELL_SEPARATOR);
            let same = cells.zip(self.columns).take_while(|(cell, name)| cell == *name).count();
            return Err(format!(
                "{}:{}:{} column name header line must be {expected:?}: {header:?}",
                self.file,
                header_number,
                cell_column(header, same)
            ));
        }
        Ok(lines.map(|split| self.row(split)))
    }

    fn row<'a>(&self, split: SplitLine<'a>) -> Result<Row<'a>, String> {
        let SplitLine { number, line, cells } = split;
        let count = cells.count;
        let row =
            Row { file: self.file, number, line, cells, columns: self.columns, blank: self.blank };
        if count < self.required || count > self.columns.len() {
            let wanted = if self.required == self.columns.len() {
                format!("{}", self.required)
            } else {
                format!("{}~{}", self.required, self.columns.len())
            };
            let column = if count > self.columns.len() {
                row.cell_column(self.columns.len())
            } else {
                line.len() + 1
            };
            return Err(format!(
                "{}:{number}:{column} expected {wanted} columns (got {count}): {line:?}",
                self.file
            ));
        }
        match row.cells.first_empty(self.may_be_empty) {
            Some(index) => Err(row.cell_error(index, "empty cell")),
            None => Ok(row),
        }
    }
}

pub fn line_bound(text: &str) -> usize {
    let newlines = |chunk: &[u8]| chunk.iter().map(|&byte| u8::from(byte == b'\n')).sum::<u8>();
    let chunks = text.as_bytes().chunks(usize::from(u8::MAX));
    chunks.map(|chunk| usize::from(newlines(chunk))).sum::<usize>() + 1
}

pub static GLOSS_MORPHS: TableSchema = TableSchema {
    file: file::GLOSS_MORPHS,
    columns: &["gloss", "morphs"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static SINO_VERBAL_NOUNS: TableSchema = TableSchema {
    file: file::SINO_VERBAL_NOUNS,
    columns: &["noun"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static SINO_HEADWORD: TableSchema = TableSchema {
    file: file::SINO_HEADWORD,
    columns: &["surface", "headword"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["surface"],
};

pub static TEKI_BASES: TableSchema = TableSchema {
    file: file::TEKI_BASES,
    columns: &["hanja", "hangul", "src"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["hanja"],
};

pub static TEKI_HANGUL: TableSchema = TableSchema {
    file: file::TEKI_HANGUL,
    columns: &["hangul", "src"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static LEDGER_EXCLUDE: TableSchema = TableSchema {
    file: file::LEDGER_EXCLUDE,
    columns: &["category", "value", "note"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["value"],
};

pub static JA_FORM: TableSchema = TableSchema {
    file: file::JA_FORM,
    columns: &["form", "function", "source", "variant", "nature", "fused"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static UNIDIC_HEAD_INVENTORY: TableSchema = TableSchema {
    file: file::UNIDIC_HEAD_INVENTORY,
    columns: &["kind", "key"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static DICTIONARY_SOURCES: TableSchema = TableSchema {
    file: file::DICTIONARY_SOURCES,
    columns: &["file"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub const NOUN_CLASS_TAGS: [&str; 29] = [
    "place", "vehicle", "container", "tool", "body", "material", "medium", "ability", "event",
    "activity", "cause", "emotion", "time", "person", "group", "org", "setting", "manner",
    "quantity", "abstract", "formal", "adverbial", "other",
    "animal", "weather", "device", "food", "garment", "footwear",
];

pub const NOUN_CLASS_KEY_PREFIX: char = '@';

const NOUN_CLASS_NOTE_COLUMN: usize = 3;

pub static NOUN_CLASS: TableSchema = TableSchema {
    file: file::NOUN_CLASS,
    columns: &["lemma", "pos", "classes", "note"],
    required: 4,
    blank: None,
    may_be_empty: &[NOUN_CLASS_NOTE_COLUMN],
    token_keys: &["lemma"],
};

const WLSP_CATEGORY_CODE_COLUMN: usize = 0;

pub static WLSP_CATEGORY: TableSchema = TableSchema {
    file: file::WLSP_CATEGORY,
    columns: &["code", "name"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

fn wlsp_category_codes() -> &'static [&'static str] {
    wlsp_categories_result().as_ref().unwrap_or_else(|error| panic!("{error}"))
}

fn wlsp_categories_result() -> &'static Result<Vec<&'static str>, String> {
    static CODES: std::sync::OnceLock<Result<Vec<&'static str>, String>> =
        std::sync::OnceLock::new();
    CODES.get_or_init(load_wlsp_categories)
}

fn load_wlsp_categories() -> Result<Vec<&'static str>, String> {
    let rows = WLSP_CATEGORY.rows(WLSP_CATEGORY.text())?;
    Ok(rows.iter().map(|row| row.cell(WLSP_CATEGORY_CODE_COLUMN)).collect())
}

const WLSP_NOUN_CODES_COLUMN: usize = 2;
const WLSP_CODE_SEPARATOR: char = '.';
const WLSP_CATEGORY_PARTS: usize = 2;
const WLSP_PARAGRAPH_PARTS: usize = 3;

fn wlsp_paragraph_codes() -> &'static std::collections::HashSet<&'static str> {
    wlsp_paragraphs_result().as_ref().unwrap_or_else(|error| panic!("{error}"))
}

fn wlsp_paragraphs_result() -> &'static Result<std::collections::HashSet<&'static str>, String> {
    static CODES: std::sync::OnceLock<Result<std::collections::HashSet<&'static str>, String>> =
        std::sync::OnceLock::new();
    CODES.get_or_init(load_wlsp_paragraphs)
}

pub fn check_wlsp_paragraphs() -> Result<(), String> {
    wlsp_paragraphs_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

fn load_wlsp_paragraphs() -> Result<std::collections::HashSet<&'static str>, String> {
    let mut codes = std::collections::HashSet::new();
    for row in WLSP_NOUN.read_rows(WLSP_NOUN.text())? {
        for code in row?.cell(WLSP_NOUN_CODES_COLUMN).split_whitespace() {
            codes.insert(code);
            let separators = code.match_indices(WLSP_CODE_SEPARATOR).skip(WLSP_PARAGRAPH_PARTS - 1);
            codes.extend(separators.map(|(end, _)| &code[..end]));
        }
    }
    Ok(codes)
}

pub fn is_wlsp_category(code: &str) -> bool {
    wlsp_category_codes().contains(&code)
}

pub fn is_wlsp_code(code: &str) -> bool {
    if is_wlsp_category(code) {
        return true;
    }
    let category_end = code.match_indices(WLSP_CODE_SEPARATOR).nth(WLSP_CATEGORY_PARTS - 1);
    category_end.is_some_and(|(end, _)| {
        is_wlsp_category(&code[..end]) && wlsp_paragraph_codes().contains(code)
    })
}

pub fn is_noun_facet_name(name: &str) -> bool {
    noun_facet_names_result().as_ref().unwrap_or_else(|error| panic!("{error}")).contains(&name)
}

fn noun_facet_names_result() -> &'static Result<Vec<&'static str>, String> {
    static NAMES: std::sync::OnceLock<Result<Vec<&'static str>, String>> =
        std::sync::OnceLock::new();
    NAMES.get_or_init(load_noun_facet_names)
}

fn load_noun_facet_names() -> Result<Vec<&'static str>, String> {
    let rows = NOUN_FACET_RANGES.rows(NOUN_FACET_RANGES.text())?;
    Ok(rows.iter().map(|row| row.cell(NOUN_FACET_NAME_COLUMN)).collect())
}

pub fn check_wlsp_and_facet_tables() -> Result<(), String> {
    wlsp_categories_result().as_ref().map(|_| ()).map_err(Clone::clone)?;
    noun_facet_names_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

const NOUN_FACET_NAME_COLUMN: usize = 0;
const NOUN_FACET_EXCLUDE_COLUMN: usize = 2;

pub static NOUN_FACET_RANGES: TableSchema = TableSchema {
    file: file::NOUN_FACET_RANGES,
    columns: &["facet", "prefix", "exclude"],
    required: 3,
    blank: None,
    may_be_empty: &[NOUN_FACET_EXCLUDE_COLUMN],
    token_keys: &[],
};

pub static WLSP_NOUN: TableSchema = TableSchema {
    file: file::WLSP_NOUN,
    columns: &["lemma", "reading", "codes"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static TIME_E_RATE: TableSchema = TableSchema {
    file: file::TIME_E_RATE,
    columns: &["korean", "e_rate", "n", "topic_rate", "topic_n", "also_rate", "also_n"],
    required: 7,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static TIME_E_RATE_JA: TableSchema = TableSchema {
    file: file::TIME_E_RATE_JA,
    columns: &["ja_lemma", "context", "n", "e_rate"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static KO_AFFIX: TableSchema = TableSchema {
    file: file::KO_AFFIX,
    columns: &["form", "kind", "also_det", "also_bound", "also_noun"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static AFFIX_ATTACH_RATE: TableSchema = TableSchema {
    file: file::AFFIX_ATTACH_RATE,
    columns: &["ja_lemma", "kind", "host", "ko_piece", "joined", "spaced", "rate"],
    required: 7,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static VERB_TRANSITIVITY: TableSchema = TableSchema {
    file: file::VERB_TRANSITIVITY,
    columns: &["ja_lemma", "transitivity"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static SURU_NOUNS: TableSchema = TableSchema {
    file: file::SURU_NOUNS,
    columns: &["ja_noun"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_noun"],
};

pub static SAHEN_PASSIVE_FORMS: TableSchema = TableSchema {
    file: file::SAHEN_PASSIVE_FORMS,
    columns: &[
        "host",
        "form",
        "source",
        "suffix_form",
        "lines",
        "corpus_form",
        "form_count",
        "human_count",
        "machine_count",
        "focus_lines",
        "focus_form",
        "focus_count",
    ],
    required: 12,
    blank: None,
    may_be_empty: &[],
    token_keys: &["host"],
};

pub static ADNOMINAL_NOUNS: TableSchema = TableSchema {
    file: file::ADNOMINAL_NOUNS,
    columns: &["noun", "adnominal", "adnominal_lines", "genitive_lines", "bare_lines", "lines"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["noun"],
};

pub static HEAD_NOUN_TENSE: TableSchema = TableSchema {
    file: file::HEAD_NOUN_TENSE,
    columns: &["noun", "gloss", "prosp_human", "neun_human", "prosp_machine", "neun_machine"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["noun"],
};

pub static LASTING_STATE_STEMS: TableSchema = TableSchema {
    file: file::LASTING_STATE_STEMS,
    columns: &["stem", "lasting", "recalled"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PLAIN_YOU_NA_NOUNS: TableSchema = TableSchema {
    file: file::PLAIN_YOU_NA_NOUNS,
    columns: &["noun", "plain", "lines"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["noun"],
};

pub static SAHEN_ACTIVE_FORMS: TableSchema = TableSchema {
    file: file::SAHEN_ACTIVE_FORMS,
    columns: &[
        "noun",
        "gloss",
        "frame",
        "predicate",
        "doeda",
        "hada",
        "predicate_lines",
        "lines",
    ],
    required: 8,
    blank: None,
    may_be_empty: &[],
    token_keys: &["noun"],
};

pub static TEIRU_ASPECT: TableSchema = TableSchema {
    file: file::TEIRU_ASPECT,
    columns: &["ja_lemma", "progressive", "resultative", "other", "n", "result_rate"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static TEIRU_ASPECT_PASSIVE: TableSchema = TableSchema {
    file: file::TEIRU_ASPECT_PASSIVE,
    columns: &["ja_lemma", "progressive", "resultative", "other", "n", "result_rate"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static TEIRU_ASPECT_PAST: TableSchema = TableSchema {
    file: file::TEIRU_ASPECT_PAST,
    columns: &["ja_lemma", "progressive", "resultative", "other", "n", "result_rate"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static TEIRU_ASPECT_JUDGED: TableSchema = TableSchema {
    file: file::TEIRU_ASPECT_JUDGED,
    columns: &["key", "aspect", "judged", "ko_form", "note"],
    required: 5,
    blank: None,
    may_be_empty: &[3, 4],
    token_keys: &["key"],
};

pub static TEIRU_PRESENT: TableSchema = TableSchema {
    file: file::TEIRU_PRESENT,
    columns: &["key", "ko_stem", "note"],
    required: 3,
    blank: None,
    may_be_empty: &[2],
    token_keys: &["key"],
};

pub static TEIRU_PRESENT_DOMINANT: TableSchema = TableSchema {
    file: file::TEIRU_PRESENT_DOMINANT,
    columns: &["key", "verdict", "progressive", "stative"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["key"],
};

pub static TAME_CAUSE_VERB: TableSchema = TableSchema {
    file: file::TAME_CAUSE_VERB,
    columns: &["lemma", "cause", "purpose"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static QUOTED_CLAUSE_VERB: TableSchema = TableSchema {
    file: file::QUOTED_CLAUSE_VERB,
    columns: &["lemma", "quoted", "conditional"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static ADNOMINAL_STATE: TableSchema = TableSchema {
    file: file::ADNOMINAL_STATE,
    columns: &[
        "lemma",
        "voice",
        "n_judged",
        "past",
        "present",
        "wilson_low",
        "share_past",
        "top_heads",
    ],
    required: 8,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static KATAKANA_FRAGMENTS: TableSchema = TableSchema {
    file: file::KATAKANA_FRAGMENTS,
    columns: &["piece", "pos", "solo", "split"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["piece"],
};

pub static KATAKANA_SPELLINGS: TableSchema = TableSchema {
    file: file::KATAKANA_SPELLINGS,
    columns: &["spelling", "korean", "use", "share", "lines"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &["spelling"],
};

pub static KANA_NAMES: TableSchema = TableSchema {
    file: file::KANA_NAMES,
    columns: &["name", "share", "lines", "honorifics", "refused"],
    required: 5,
    blank: None,
    may_be_empty: &[3, 4],
    token_keys: &["name"],
};

pub static KANJI_NAMES: TableSchema = TableSchema {
    file: file::KANJI_NAMES,
    columns: &["spelling", "korean", "titled", "bare", "share", "lines"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["spelling"],
};

pub static KOREAN_NAMES: TableSchema = TableSchema {
    file: file::KOREAN_NAMES,
    columns: &["name", "korean", "share", "lines"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["name"],
};

pub static KATAKANA_WORDS: TableSchema = TableSchema {
    file: file::KATAKANA_WORDS,
    columns: &["spelling", "word", "hits", "lines"],
    required: 4,
    blank: Some("-"),
    may_be_empty: &[],
    token_keys: &["spelling", "word"],
};

pub const KANA_READING_OUTPUT_COLUMN: usize = 8;

pub static KANA_READING: TableSchema = TableSchema {
    file: file::KANA_READING,
    columns: &[
        "level",
        "prev2",
        "prev1",
        "mora",
        "next1",
        "next2",
        "prev_vowel",
        "next_cons",
        "output",
        "support",
        "precision",
    ],
    required: 11,
    blank: None,
    may_be_empty: &[KANA_READING_OUTPUT_COLUMN],
    token_keys: &[],
};

pub static KANA_MORA_CLASS: TableSchema = TableSchema {
    file: file::KANA_MORA_CLASS,
    columns: &["kana", "consonant", "vowel", "attached_vowel"],
    required: 4,
    blank: Some("-"),
    may_be_empty: &[],
    token_keys: &[],
};

pub static SOUND_WORD: TableSchema = TableSchema {
    file: file::SOUND_WORD,
    columns: &["kana", "bare", "stem", "closed", "lead", "trail"],
    required: 6,
    blank: Some("-"),
    may_be_empty: &[],
    token_keys: &[],
};

pub static KANA_LITERAL: TableSchema = TableSchema {
    file: file::KANA_LITERAL,
    columns: &["kind", "key", "value"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

const HADA_PREDICATES_HANJA_COLUMN: usize = 3;

pub static HADA_PREDICATES: TableSchema = TableSchema {
    file: file::HADA_PREDICATES,
    columns: &["noun", "pos", "src", "hanja"],
    required: 4,
    blank: None,
    may_be_empty: &[HADA_PREDICATES_HANJA_COLUMN],
    token_keys: &["hanja"],
};

pub static NOMINAL_PREDICATES: TableSchema = TableSchema {
    file: file::NOMINAL_PREDICATES,
    columns: &["nominal", "predicate", "pos"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static HADA_CONTRACTION: TableSchema = TableSchema {
    file: file::HADA_CONTRACTION,
    columns: &["root", "aux", "form", "full", "short"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static NEGATION_POTENTIAL: TableSchema = TableSchema {
    file: file::NEGATION_POTENTIAL,
    columns: &["lemma", "tense", "human_mot", "human_anh", "machine_mot", "machine_anh"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static NEGATION_SITE: TableSchema = TableSchema {
    file: file::NEGATION_SITE,
    columns: &["verb", "light", "noun_syllables", "side", "n_before", "n_inside", "n_long"],
    required: 7,
    blank: None,
    may_be_empty: &[0, 1, 2],
    token_keys: &[],
};

const KOREAN_PREDICATE_POS_VERB_SOURCE_COLUMN: usize = 3;

pub static KOREAN_PREDICATE_POS: TableSchema = TableSchema {
    file: file::KOREAN_PREDICATE_POS,
    columns: &["lemma", "pos", "adjective_src", "verb_src"],
    required: 4,
    blank: None,
    may_be_empty: &[KOREAN_PREDICATE_POS_VERB_SOURCE_COLUMN],
    token_keys: &[],
};

pub static ADVERB_VERB: TableSchema = TableSchema {
    file: file::ADVERB_VERB,
    columns: &["ja_lemma", "gloss", "verb", "n_verb", "n_total", "naru", "n_naru", "n_pairs"],
    required: 8,
    blank: None,
    may_be_empty: &[5, 6, 7],
    token_keys: &["ja_lemma"],
};

pub static GENITIVE_REFUSING_NOUN: TableSchema = TableSchema {
    file: file::GENITIVE_REFUSING_NOUN,
    columns: &["noun", "next"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static COMPOUND_V2_FORM: TableSchema = TableSchema {
    file: file::COMPOUND_V2_FORM,
    columns: &["v2", "v1", "guard", "path", "layer", "op", "arg", "text"],
    required: 8,
    blank: None,
    may_be_empty: &[6, 7],
    token_keys: &["v2", "v1"],
};

pub static HONORIFIC_COPULA_NOUN: TableSchema = TableSchema {
    file: file::HONORIFIC_COPULA_NOUN,
    columns: &["lemma", "korean", "kind", "verb", "aspect"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma", "verb"],
};

pub static PERSON_HONORIFIC: TableSchema = TableSchema {
    file: file::PERSON_HONORIFIC,
    columns: &["host", "form", "classified", "bare", "nim", "bun", "ssi"],
    required: 7,
    blank: None,
    may_be_empty: &[],
    token_keys: &["host"],
};

pub static PERSON_HOST_SUFFIX: TableSchema = TableSchema {
    file: file::PERSON_HOST_SUFFIX,
    columns: &["suffix", "entries", "person"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["suffix"],
};

pub static POLITE_ENDING: TableSchema = TableSchema {
    file: file::POLITE_ENDING,
    columns: &["ending", "style", "hapsyo", "haeyo"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static DEMONSTRATIVE_FORM: TableSchema = TableSchema {
    file: file::DEMONSTRATIVE_FORM,
    columns: &["kind", "iu_korean", "you_adnominal", "you_adverbial"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static DEMONSTRATIVE_KEY: TableSchema = TableSchema {
    file: file::DEMONSTRATIVE_KEY,
    columns: &["key_kind", "key", "lemma", "kind"],
    required: 4,
    blank: None,
    may_be_empty: &[2],
    token_keys: &["key", "lemma"],
};

pub const DEFAULT_SURFACE: &str = "*";

pub static COPULA_RESIDUE_TAIL: TableSchema = TableSchema {
    file: file::COPULA_RESIDUE_TAIL,
    columns: &[
        "kind",
        "surface",
        "korean",
        "korean_no_coda",
        "standalone",
        "question",
        "connective",
    ],
    required: 7,
    blank: None,
    may_be_empty: &[3, 4],
    token_keys: &["surface"],
};

pub static DANO_PARTICLE: TableSchema = TableSchema {
    file: file::DANO_PARTICLE,
    columns: &["particle", "pos", "head", "tail", "suffix"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &["particle"],
};

pub static NA_NO_CLAUSE_PARTICLE: TableSchema = TableSchema {
    file: file::NA_NO_CLAUSE_PARTICLE,
    columns: &["surface", "particle"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["surface"],
};

pub static IDIOM_VALUE: TableSchema = TableSchema {
    file: file::IDIOM_VALUE,
    columns: &["idiom", "key_kind", "key", "korean", "korean_alt"],
    required: 5,
    blank: None,
    may_be_empty: &[4],
    token_keys: &["key"],
};

pub static ACTIVE_PASSIVE_VERBS: TableSchema = TableSchema {
    file: file::ACTIVE_PASSIVE_VERBS,
    columns: &["verb", "active_sites", "mechanical_sites", "passive_sites"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["verb"],
};

pub static LEXICAL_PASSIVE: TableSchema = TableSchema {
    file: file::LEXICAL_PASSIVE,
    columns: &["active", "passive", "passive_lines", "mechanical_lines"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static SPOKEN_GLOSS: TableSchema = TableSchema {
    file: file::SPOKEN_GLOSS,
    columns: &[
        "word",
        "pos_prefix",
        "written",
        "spoken",
        "register",
        "modifier",
        "after",
        "head",
    ],
    required: 8,
    blank: None,
    may_be_empty: &[],
    token_keys: &["word", "after"],
};

pub static UNIDIC_VERBS: TableSchema = TableSchema {
    file: file::UNIDIC_VERBS,
    columns: &["ja_verb"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_verb"],
};

pub static RULE_LEMMA_READINGS: TableSchema = TableSchema {
    file: file::RULE_LEMMA_READINGS,
    columns: &["lemma", "readings"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

const VERB_GOVERNMENT_SLOTS_COLUMN: usize = 2;
const VERB_GOVERNMENT_SENSES_COLUMN: usize = 4;
const VERB_GOVERNMENT_NI_COLUMN: usize = 5;

pub static VERB_GOVERNMENT: TableSchema = TableSchema {
    file: file::VERB_GOVERNMENT,
    columns: &["head", "base", "senses", "union", "source"],
    required: 5,
    blank: None,
    may_be_empty: &[1, 2, 3],
    token_keys: &[],
};

pub static VERB_GOVERNMENT_JA: TableSchema = TableSchema {
    file: file::VERB_GOVERNMENT_JA,
    columns: &["ja_lemma", "head", "slots", "source", "senses", "ni"],
    required: 6,
    blank: None,
    may_be_empty: &[
        VERB_GOVERNMENT_SLOTS_COLUMN,
        VERB_GOVERNMENT_SENSES_COLUMN,
        VERB_GOVERNMENT_NI_COLUMN,
    ],
    token_keys: &["ja_lemma"],
};

pub static COMPOUND_MOTION: TableSchema = TableSchema {
    file: file::COMPOUND_MOTION,
    columns: &["aux", "key_kind", "key", "surface", "korean"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &["aux", "key", "surface"],
};

pub static TE_AUX_SIMPLE: TableSchema = TableSchema {
    file: file::TE_AUX_SIMPLE,
    columns: &["lemma", "kind", "op"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static TE_IKU_DEPARTING: TableSchema = TableSchema {
    file: file::TE_IKU_DEPARTING,
    columns: &["host", "go", "da", "past_da", "ae", "tail"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["host"],
};

pub static NEGATIVE_ABILITY: TableSchema = TableSchema {
    file: file::NEGATIVE_ABILITY,
    columns: &["host", "next", "denial", "mot", "su"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static TE_MOTION_LINK: TableSchema = TableSchema {
    file: file::TE_MOTION_LINK,
    columns: &["host", "stem", "motion", "tense", "go", "ae"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["host", "motion"],
};

pub static NA_ADNOMINAL: TableSchema = TableSchema {
    file: file::NA_ADNOMINAL,
    columns: &["word", "scope", "over", "form"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PARTICLE_OMISSION_WORD: TableSchema = TableSchema {
    file: file::PARTICLE_OMISSION_WORD,
    columns: &["side", "word", "class"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PARTICLE_OMISSION_RULE: TableSchema = TableSchema {
    file: file::PARTICLE_OMISSION_RULE,
    columns: &["family", "noun_class", "next_class", "decision"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static TE_AUX_STEM: TableSchema = TableSchema {
    file: file::TE_AUX_STEM,
    columns: &["kind", "stem"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PUNCT_SHIFT_TAIL: TableSchema = TableSchema {
    file: file::PUNCT_SHIFT_TAIL,
    columns: &["tail", "open"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["tail"],
};

pub static SURU_PASSIVE: TableSchema = TableSchema {
    file: file::SURU_PASSIVE,
    columns: &[
        "frame",
        "key_kind",
        "key",
        "stem",
        "previous",
        "attach",
        "drop_previous",
        "honorific",
    ],
    required: 8,
    blank: None,
    may_be_empty: &[4],
    token_keys: &["key"],
};

pub static READING_VALUE: TableSchema = TableSchema {
    file: file::READING_VALUE,
    columns: &[
        "ja",
        "counter",
        "native_counter",
        "adnominal",
        "cardinal",
        "name_hanja",
        "word_hanja",
        "honorific",
        "person_honorific",
    ],
    required: 8,
    blank: None,
    may_be_empty: &[1, 2, 3, 4, 5, 6, 7, 8],
    token_keys: &["ja"],
};

pub static NUMERAL_VALUE: TableSchema = TableSchema {
    file: file::NUMERAL_VALUE,
    columns: &[
        "value",
        "sino",
        "native",
        "native_bare",
        "ordinal_adnominal",
        "day_count",
        "day_ordinal",
        "month_name",
        "month_bound",
    ],
    required: 9,
    blank: None,
    may_be_empty: &[1, 2, 3, 4, 5, 6, 7, 8],
    token_keys: &[],
};

pub static MYRIAD_UNIT: TableSchema = TableSchema {
    file: file::MYRIAD_UNIT,
    columns: &["value", "korean", "reads_bare_one", "writes_arabic_amount"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static HANJA_VARIANTS: TableSchema = TableSchema {
    file: file::HANJA_VARIANTS,
    columns: &["hanja", "reading"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["hanja"],
};

pub static APPROXIMATE_PAIR: TableSchema = TableSchema {
    file: file::APPROXIMATE_PAIR,
    columns: &["pair", "native", "sino"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["pair"],
};

pub static PLACE_PRONOUN: TableSchema = TableSchema {
    file: file::PLACE_PRONOUN,
    columns: &["lemma", "surface", "korean", "series"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma", "surface"],
};

pub static INNER_TILDE_WORD: TableSchema = TableSchema {
    file: file::INNER_TILDE_WORD,
    columns: &["head", "tail", "honorific", "kana_follow"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["head", "tail"],
};

pub static TSU_TILDE_WORD: TableSchema = TableSchema {
    file: file::TSU_TILDE_WORD,
    columns: &["head", "tail"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["head", "tail"],
};

pub static CENSOR_WORD: TableSchema = TableSchema {
    file: file::CENSOR_WORD,
    columns: &["word", "restored", "prefix", "blurred"],
    required: 4,
    blank: None,
    may_be_empty: &[2],
    token_keys: &["word"],
};

pub static BRACKET_MIMETIC: TableSchema = TableSchema {
    file: file::BRACKET_MIMETIC,
    columns: &["key", "korean"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static HAZU_TEO_CONTRACTION: TableSchema = TableSchema {
    file: file::HAZU_TEO_CONTRACTION,
    columns: &["from", "to"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static QUOTE_HEAD: TableSchema = TableSchema {
    file: file::QUOTE_HEAD,
    columns: &["head", "korean"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["head"],
};

pub static HOU_PERSON_MARK: TableSchema = TableSchema {
    file: file::HOU_PERSON_MARK,
    columns: &["kind", "text"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["text"],
};

pub const fn linear_model_schema(file: &'static str) -> TableSchema {
    TableSchema {
        file,
        columns: &["model", "class", "key", "weight"],
        required: 4,
        blank: None,
        may_be_empty: &[],
        token_keys: &[],
    }
}

pub static HOU_PERSON_WEIGHTS: TableSchema = linear_model_schema(file::HOU_PERSON_WEIGHTS);

pub static TEIRU_ASPECT_WEIGHTS: TableSchema = linear_model_schema(file::TEIRU_ASPECT_WEIGHTS);

pub static TE_LINK_WEIGHTS: TableSchema = linear_model_schema(file::TE_LINK_WEIGHTS);
pub static RARERU_WEIGHTS: TableSchema = linear_model_schema(file::RARERU_WEIGHTS);

pub static COMMA_MODIFIER_WEIGHTS: TableSchema =
    linear_model_schema(file::COMMA_MODIFIER_WEIGHTS);
pub static DE_ROLE_WEIGHTS: TableSchema = linear_model_schema(file::DE_ROLE_WEIGHTS);
pub static TATTE_READING_WEIGHTS: TableSchema = linear_model_schema(file::TATTE_READING_WEIGHTS);
pub static TO_ROLE_WEIGHTS: TableSchema = linear_model_schema(file::TO_ROLE_WEIGHTS);

pub static GENITIVE_WEIGHTS: TableSchema = linear_model_schema(file::GENITIVE_WEIGHTS);

pub static KARA_INTENT_WEIGHTS: TableSchema = linear_model_schema(file::KARA_INTENT_WEIGHTS);
pub static PARTICLE_OMISSION_WEIGHTS: TableSchema =
    linear_model_schema(file::PARTICLE_OMISSION_WEIGHTS);

pub static TEIRU_PRESENT_WEIGHTS: TableSchema = linear_model_schema(file::TEIRU_PRESENT_WEIGHTS);

pub static TEIRU_PAST_WEIGHTS: TableSchema = linear_model_schema(file::TEIRU_PAST_WEIGHTS);

pub static VERB_SENSE_WEIGHTS: TableSchema = linear_model_schema(file::VERB_SENSE_WEIGHTS);

pub static VERB_SENSE_CLASSES: TableSchema = TableSchema {
    file: file::VERB_SENSE_CLASSES,
    columns: &["lemma", "class", "key", "korean", "default", "pos"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static VERB_SENSE_READING: TableSchema = TableSchema {
    file: file::VERB_SENSE_READING,
    columns: &["lemma", "written", "allowed"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma", "written"],
};

pub static HUMBLE_OFFER_STEM: TableSchema = TableSchema {
    file: file::HUMBLE_OFFER_STEM,
    columns: &["lemma", "ko_stem"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static LEXICAL_NEGATION: TableSchema = TableSchema {
    file: file::LEXICAL_NEGATION,
    columns: &["lemma", "input_kind", "ko_stem", "output_kind"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static KYUJITAI: TableSchema = TableSchema {
    file: file::KYUJITAI,
    columns: &["kyujitai", "shinjitai", "input"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["shinjitai"],
};

pub static KYUJITAI_FOLD: TableSchema = TableSchema {
    file: file::KYUJITAI_FOLD,
    columns: &["surface"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static KYUJITAI_KEEP: TableSchema = TableSchema {
    file: file::KYUJITAI_KEEP,
    columns: &["surface"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};
