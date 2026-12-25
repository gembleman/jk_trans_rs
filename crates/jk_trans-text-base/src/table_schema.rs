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

pub struct ModelSchema {
    pub table: TableSchema,
    pub announces_override: bool,
}

impl std::ops::Deref for ModelSchema {
    type Target = TableSchema;

    fn deref(&self) -> &TableSchema {
        &self.table
    }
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
