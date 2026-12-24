use crate::fast_hash::HashSet;

use jk_trans_text::tsv_rows::{DataRow, data_rows, row_error, split_token};

const FILE_NAME: &str = "words.tsv";
const COLUMN_COUNT: usize = 7;
const COST_LIKE: &str = "like";
pub const GOSHU_BLANK: &str = "-";
const MAX_TEMPLATE_FIELDS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reference {
    Token { surfaces: Vec<String>, pos: Vec<String> },
    PosTemplate { feature_prefix: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cost {
    Fixed(i64),
    Like(i64),
}

#[derive(Debug)]
pub struct Row {
    pub surface: String,
    pub reference: Reference,
    pub lemma: String,
    pub reading: String,
    pub cost: Cost,
    pub goshu: String,
}

fn split_alternatives(text: &str) -> Vec<String> {
    text.split('|').filter(|part| !part.is_empty()).map(str::to_owned).collect()
}

fn parse_reference(cell: &str) -> Result<Reference, String> {
    if cell.contains(':') {
        let (surface_part, pos_part) = split_token(cell);
        if surface_part.split('|').any(str::is_empty) {
            return Err(format!("the surface of like is empty ({cell:?})"));
        }
        return Ok(Reference::Token {
            surfaces: split_alternatives(surface_part),
            pos: split_alternatives(pos_part),
        });
    }
    let parts: Vec<&str> = cell.split('-').collect();
    if parts.len() > MAX_TEMPLATE_FIELDS || parts.iter().any(|part| part.is_empty()) {
        return Err(format!(
            "like must be surface:pos or a part-of-speech template (e.g. 名詞-固有名詞-人名-名) ({cell:?})"
        ));
    }
    Ok(Reference::PosTemplate { feature_prefix: parts.join(",") })
}

fn parse_cost(cell: &str) -> Result<Cost, String> {
    let bad = || format!("cost must be an integer, like, like+N or like-N ({cell:?})");
    match cell.strip_prefix(COST_LIKE) {
        Some("") => Ok(Cost::Like(0)),
        Some(offset) if offset.starts_with(['+', '-']) => {
            offset.parse::<i64>().map(Cost::Like).map_err(|_| bad())
        }
        Some(_) => Err(bad()),
        None => cell.parse::<i64>().map(Cost::Fixed).map_err(|_| bad()),
    }
}

pub fn parse(text: &str) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    let mut seen: HashSet<(String, String, String)> = HashSet::default();
    for DataRow { number, text: raw } in data_rows(text) {
        let fail = |message: String| row_error(FILE_NAME, number, &message);
        let cols: Vec<&str> = raw.split('\t').collect();
        if cols.len() > COLUMN_COUNT {
            return Err(fail(format!("more than {COLUMN_COUNT} columns ({})", cols.len())));
        }
        let [surface, like, lemma, reading, cost, goshu, _note] =
            std::array::from_fn::<&str, COLUMN_COUNT, _>(|index| {
                cols.get(index).copied().unwrap_or("")
            });
        if surface.is_empty() || surface.contains('+') || surface.contains('|') {
            return Err(fail(format!("surface is empty or contains + or | ({surface:?})")));
        }
        if reading.is_empty() {
            return Err(fail("reading is empty".to_owned()));
        }
        let reference = parse_reference(like).map_err(fail)?;
        let cost = parse_cost(cost).map_err(fail)?;
        let lemma = if lemma.is_empty() { surface } else { lemma };
        if !seen.insert((surface.to_owned(), like.to_owned(), lemma.to_owned())) {
            return Err(fail(format!("a row with the same surface, like and headword already exists ({surface:?})")));
        }
        rows.push(Row {
            surface: surface.to_owned(),
            reference,
            lemma: lemma.to_owned(),
            reading: reading.to_owned(),
            cost,
            goshu: goshu.to_owned(),
        });
    }
    Ok(rows)
}
