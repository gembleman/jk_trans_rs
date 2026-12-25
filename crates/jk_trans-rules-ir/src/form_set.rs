use std::sync::OnceLock;

use crate::rewrite_syntax::token_cond::{Key, Kind, Pat, PatMode, TextKey, class_value_hit};

const JA_FORM_TSV: &str = include_str!("../../../data/ja_form.tsv");
const BYTE_ORDER_MARK: char = '\u{feff}';
const COMMENT_MARK: char = '#';
const CELL_SEPARATOR: char = '\t';
const EMPTY_SPELLING: &str = "";
const BIT_COUNT: usize = u64::BITS as usize;
const FUNCTION_COLUMN: usize = 1;
const NATURE_COLUMN: usize = 4;
const FUSED_COLUMN: usize = 5;
const UNCONJUGATED_FUNCTION: &str = "None";
const EMPTY_CELL: &str = "-";

const LINE_FEED: u8 = b'\n';
const CARRIAGE_RETURN: u8 = b'\r';
const COMMENT_BYTE: u8 = COMMENT_MARK as u8;

const fn is_catalog_line(text: &[u8], start: usize, end: usize) -> bool {
    let end = if end > start && text[end - 1] == CARRIAGE_RETURN { end - 1 } else { end };
    end > start && text[start] != COMMENT_BYTE
}

const fn count_catalog_rows(text: &[u8]) -> usize {
    let mut count = 0;
    let mut line_start = 0;
    let mut at = 0;
    while at <= text.len() {
        if at == text.len() || text[at] == LINE_FEED {
            if is_catalog_line(text, line_start, at) {
                count += 1;
            }
            line_start = at + 1;
        }
        at += 1;
    }
    count
}

const CATALOG_ROW_COUNT: usize = count_catalog_rows(JA_FORM_TSV.as_bytes());
const EVERY_ROW_BITS: u64 = if CATALOG_ROW_COUNT >= BIT_COUNT { u64::MAX } else { (1 << CATALOG_ROW_COUNT) - 1 };

struct CatalogRow {
    spelling: &'static str,
    function: &'static str,
    nature: Option<&'static str>,
    nature_cell: &'static str,
    fused_cell: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormRowMeaning<'a> {
    pub spelling: &'a str,
    pub function: &'a str,
    pub nature: &'a str,
    pub fused: &'a str,
}

impl CatalogRow {
    fn meaning(&self) -> FormRowMeaning<'static> {
        FormRowMeaning {
            spelling: self.spelling,
            function: self.function,
            nature: self.nature_cell,
            fused: self.fused_cell,
        }
    }
}

fn catalog_rows() -> &'static [CatalogRow] {
    static CATALOG: OnceLock<Vec<CatalogRow>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let text = JA_FORM_TSV.strip_prefix(BYTE_ORDER_MARK).unwrap_or(JA_FORM_TSV);
        let lines = text.lines().filter(|line| !line.is_empty() && !line.starts_with(COMMENT_MARK)).skip(1);
        let mut rows: Vec<CatalogRow> = lines
            .map(|line| {
                let cells: Vec<&'static str> = line.split(CELL_SEPARATOR).collect();
                let conjugated = cells[FUNCTION_COLUMN] != UNCONJUGATED_FUNCTION;
                CatalogRow {
                    spelling: cells[0],
                    function: cells[FUNCTION_COLUMN],
                    nature: conjugated.then_some(cells[NATURE_COLUMN]),
                    nature_cell: cells[NATURE_COLUMN],
                    fused_cell: cells[FUSED_COLUMN],
                }
            })
            .collect();
        rows.push(CatalogRow {
            spelling: EMPTY_SPELLING,
            function: UNCONJUGATED_FUNCTION,
            nature: None,
            nature_cell: EMPTY_CELL,
            fused_cell: EMPTY_CELL,
        });
        assert!(rows.len() <= BIT_COUNT, "data/ja_form.tsv has more forms than a FormSet holds");
        assert!(rows.len() == CATALOG_ROW_COUNT, "data/ja_form.tsv row count differs from the const count");
        rows
    })
}

fn kind_name(nature: &str) -> String {
    nature.to_ascii_lowercase()
}

pub fn is_form_kind_name(name: &str) -> bool {
    catalog_rows().iter().any(|row| row.nature.is_some_and(|nature| kind_name(nature) == name))
}

pub fn row_spelling(row: usize) -> Option<&'static str> {
    let rows = catalog_rows().len() - 1;
    (row < rows).then(|| catalog_rows()[row].spelling)
}

pub fn row_meaning(row: usize) -> Option<FormRowMeaning<'static>> {
    let rows = catalog_rows().len() - 1;
    (row < rows).then(|| catalog_rows()[row].meaning())
}

pub fn empty_index() -> usize {
    catalog_rows().len() - 1
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, crate::wire::Wire)]
pub struct FormSet(u64);

impl FormSet {
    pub const NONE: FormSet = FormSet(0);

    pub const fn from_bits(bits: u64) -> FormSet {
        assert!(bits & !EVERY_ROW_BITS == 0, "FormSet bits are outside the ja_form.tsv catalog");
        FormSet(bits)
    }

    pub const fn bits(self) -> u64 {
        self.0
    }

    pub fn matching(accepts: impl Fn(&str) -> bool) -> FormSet {
        let bits = catalog_rows().iter().enumerate().filter(|(_, row)| accepts(row.spelling)).fold(0, |bits, (index, _)| bits | 1 << index);
        FormSet(bits)
    }

    pub fn of_kinds(names: &[&str]) -> FormSet {
        let named = |nature: &str| names.contains(&kind_name(nature).as_str());
        let bits = catalog_rows()
            .iter()
            .enumerate()
            .filter(|(_, row)| row.nature.is_some_and(named))
            .fold(0, |bits, (index, _)| bits | 1 << index);
        FormSet(bits)
    }

    pub fn exact(spelling: &str) -> FormSet {
        FormSet::matching(|candidate| candidate == spelling)
    }

    pub fn prefixed(prefix: &str) -> FormSet {
        FormSet::matching(|candidate| candidate.starts_with(prefix))
    }

    pub fn of_patterns(patterns: &[Pat]) -> FormSet {
        FormSet::matching(|candidate| {
            patterns.iter().any(|pat| match pat.mode {
                PatMode::Equal | PatMode::Exact => candidate == pat.text,
                PatMode::Prefix => candidate.starts_with(pat.text),
                PatMode::Suffix => candidate.ends_with(pat.text),
            })
        })
    }

    pub fn of_condition(kind: &Kind) -> Option<FormSet> {
        match kind {
            Kind::Field(Key::Text(TextKey::Form), patterns) => Some(FormSet::of_patterns(patterns)),
            Kind::Field(Key::FormKind, patterns) => {
                let names: Vec<&str> = patterns.iter().map(|pat| pat.text).collect();
                Some(FormSet::of_kinds(&names))
            }
            Kind::Contains(TextKey::Form, texts) => {
                Some(FormSet::matching(|candidate| texts.iter().any(|text| candidate.contains(text))))
            }
            Kind::Class { key: TextKey::Form, mask, set, min, max, span } => {
                Some(FormSet::matching(|candidate| class_value_hit(candidate, *mask, set, *min, *max, *span)))
            }
            _ => None,
        }
    }

    pub const fn union(self, other: FormSet) -> FormSet {
        FormSet(self.0 | other.0)
    }

    pub const fn intersection(self, other: FormSet) -> FormSet {
        FormSet(self.0 & other.0)
    }

    pub fn complement(self) -> FormSet {
        let every_row = FormSet::matching(|_| true);
        FormSet(every_row.0 & !self.0)
    }

    pub fn of_category_kind(category: &str, kind: &str) -> FormSet {
        FormSet::prefixed(category).intersection(FormSet::of_kinds(&[kind]))
    }

    pub const fn contains_index(self, index: usize) -> bool {
        self.0 >> index & 1 == 1
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn is_subset_of(self, other: FormSet) -> bool {
        self.0 & !other.0 == 0
    }

    pub const fn is_disjoint_from(self, other: FormSet) -> bool {
        self.0 & other.0 == 0
    }

    pub fn spellings(self) -> impl Iterator<Item = &'static str> {
        catalog_rows().iter().enumerate().filter(move |(index, _)| self.contains_index(*index)).map(|(_, row)| row.spelling)
    }
}
