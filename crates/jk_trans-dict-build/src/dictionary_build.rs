use std::borrow::Cow;

use jk_trans_lexicon::dictionary::{Dictionary, DictionaryError, TekiBaseRows};
use jk_trans_lexicon::ko_gloss::GlossCache;
use jk_trans_collocation_rows::{COLLOCATION_ROWS, DERIVED_COLLOCATION_ROWS};
use jk_trans_text::fast_hash::HashSet;
use jk_trans_text::table_schema;

const TEKI_OPEN_SOURCE: &str = "open";
const DEFINITION_GLOSS_LAYER: &str = "data/extended.tsv";
const TEKI_ATTESTED_STANDARD_SOURCE: &str = "std";
const TEKI_ATTESTED_BASIC_SOURCE: &str = "basic";

pub struct WordSource {
    pub path: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OriginTracking {
    Off,
    On,
}

pub struct BuiltDictionary {
    pub dictionary: Dictionary,
    pub unanalyzed_glosses: Vec<String>,
}

pub type DefinitionGlosses = HashSet<(Box<str>, Box<str>)>;

pub fn full_from_tsv(
    sources: &[WordSource],
    definitions: &DefinitionGlosses,
    gloss_cache: &GlossCache<'_>,
    sino_verbal_nouns: HashSet<Box<str>>,
    teki_bases: TekiBaseRows,
    teki_hangul: HashSet<Box<str>>,
    tracking: OriginTracking,
) -> Result<BuiltDictionary, String> {
    let mut dictionary = Dictionary::new();
    if tracking == OriginTracking::On {
        dictionary.track_row_origins();
    }
    for WordSource { path, text } in sources {
        dictionary.begin_origin_file(path);
        let kept = if path == DEFINITION_GLOSS_LAYER {
            without_rows(text, definitions)
        } else {
            Cow::Borrowed(text.as_str())
        };
        dictionary.load_tsv_no_compact(&kept).map_err(|error| load_error(path, error))?;
    }
    dictionary.finish_bulk_load(
        DERIVED_COLLOCATION_ROWS,
        COLLOCATION_ROWS,
        sino_verbal_nouns,
        teki_bases,
        teki_hangul,
    )?;
    let unanalyzed_glosses = dictionary.attach_gloss_analysis(gloss_cache);
    Ok(BuiltDictionary { dictionary, unanalyzed_glosses })
}

fn without_rows<'a>(text: &'a str, skipped: &DefinitionGlosses) -> Cow<'a, str> {
    if skipped.is_empty() {
        return Cow::Borrowed(text);
    }
    let is_skipped = |line: &str| {
        let mut cells = line.split('\t');
        let head = cells.next().unwrap_or_default();
        let gloss = cells.nth(1).unwrap_or_default();
        skipped.contains(&(head.into(), gloss.into()))
    };
    let mut kept = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if is_skipped(line.trim_end_matches(['\r', '\n'])) {
            kept.push('\n');
        } else {
            kept.push_str(line);
        }
    }
    Cow::Owned(kept)
}

pub fn definition_glosses(text: &str) -> Result<DefinitionGlosses, String> {
    let rows = table_schema::DEFINITION_GLOSSES.rows(text)?;
    Ok(rows.iter().map(|row| (row.cell(0).into(), row.cell(1).into())).collect())
}

fn load_error(path: &str, error: DictionaryError) -> String {
    match error {
        DictionaryError::Io(error) => format!("{path}: {error}"),
        DictionaryError::Format { line, message } => format!("{path}:{line}: {message}"),
    }
}

pub fn sino_verbal_nouns(text: &str) -> Result<HashSet<Box<str>>, String> {
    let rows = table_schema::SINO_VERBAL_NOUNS.rows(text)?;
    Ok(rows.iter().map(|row| row.cell(0).into()).collect())
}

pub fn teki_bases(text: &str) -> Result<TekiBaseRows, String> {
    let mut bases = TekiBaseRows::default();
    for row in table_schema::TEKI_BASES.rows(text)? {
        let hanja: Box<str> = row.cell(0).into();
        if bases.hangul_by_hanja.insert(hanja.clone(), row.cell(1).into()).is_some() {
            return Err(row.cell_error(0, "the same Chinese character stem is in two rows"));
        }
        match row.cell(2) {
            TEKI_OPEN_SOURCE => {
                bases.open_hanja.insert(hanja);
            }
            TEKI_ATTESTED_STANDARD_SOURCE | TEKI_ATTESTED_BASIC_SOURCE => {}
            _ => return Err(row.cell_error(2, "src must be std, basic or open")),
        }
    }
    Ok(bases)
}

pub fn teki_hangul(text: &str) -> Result<HashSet<Box<str>>, String> {
    let rows = table_schema::TEKI_HANGUL.rows(text)?;
    Ok(rows.iter().map(|row| row.cell(0).into()).collect())
}
