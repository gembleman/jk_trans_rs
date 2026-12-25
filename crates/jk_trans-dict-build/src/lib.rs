pub mod dictionary_build;

use std::fmt::{self, Formatter};
use std::path::Path;

use dictionary_build::{BuiltDictionary, OriginTracking, WordSource};
pub use jk_trans_collocation_rows::COMPILED_COLLOCATIONS;
pub use jk_trans_lexicon::lexicon_data::COMPILED_ROWS;
use jk_trans_lexicon::ko_gloss::GlossCache;
use jk_trans_lexicon::{compound_rows, word_tsv};
use jk_trans_text::data_file::read_under;
use jk_trans_text::data_source::embedded_text;
use jk_trans_text::source_hash::{SourceHasher, hash_file};
use jk_trans_text::tsv_rows::{DataRow, data_rows};
use jk_trans_text::{nfkc, table_schema};

pub const LAYER_BUILDER_HASH: &str = env!("JK_TRANS_LAYER_BUILDER_HASH");
const WORDS_TABLES: [&str; 2] =
    ["data/dictionary/words.tsv", "data/dictionary/mimetic_words.tsv"];
const UNANALYZED_GLOSS_SAMPLE: usize = 8;

pub struct DictionaryOutput {
    pub baked: Vec<u8>,
    pub warning: String,
    pub unanalyzed_glosses: Vec<String>,
}

pub enum LayerError {
    Missing(String),
    Invalid(String),
}

impl fmt::Display for LayerError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(message) | Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

macro_rules! layer_tables {
    ($($field:ident = $table:ident,)+) => {
        struct LayerTables {
            $($field: String,)+
        }

        impl LayerTables {
            fn read(root: &Path) -> Result<Self, LayerError> {
                Ok(Self { $($field: read_required(root, table_schema::$table.file)?,)+ })
            }

            fn inputs(&self) -> impl Iterator<Item = (&str, &[u8])> {
                [$((table_schema::$table.file, self.$field.as_bytes()),)+].into_iter()
            }
        }
    };
}

include!("layer_tables.in");

pub struct LayerSources {
    list: String,
    words: Vec<WordSource>,
    tables: LayerTables,
}

impl LayerSources {
    pub fn read(root: &Path) -> Result<Self, LayerError> {
        let list = read_input(root, table_schema::DICTIONARY_SOURCES.file)?;
        let words = layer_words(root, &list)?;
        let tables = LayerTables::read(root)?;
        Ok(Self { list, words, tables })
    }

    pub fn words(&self) -> &[WordSource] {
        &self.words
    }

    pub fn inputs(&self) -> Vec<(&str, &[u8])> {
        let mut inputs = Vec::new();
        inputs.push((table_schema::DICTIONARY_SOURCES.file, self.list.as_bytes()));
        for source in &self.words {
            inputs.push((source.path.as_str(), source.text.as_bytes()));
        }
        inputs.extend(self.tables.inputs());
        inputs.push(key_folding_input());
        inputs
    }
}

pub fn key_folding_input() -> (&'static str, &'static [u8]) {
    (table_schema::KYUJITAI.file, table_schema::KYUJITAI.text().as_bytes())
}

fn read_input(root: &Path, relative: &str) -> Result<String, LayerError> {
    if !root.join(relative).is_file() {
        return Err(LayerError::Missing(format!("{relative}: file not found")));
    }
    read_under(root, relative)
        .map_err(|error| LayerError::Invalid(format!("{relative}: {error}")))
}

fn read_required(root: &Path, relative: &str) -> Result<String, LayerError> {
    read_input(root, relative).map_err(|error| LayerError::Invalid(error.to_string()))
}

fn layer_paths_in(list: &str) -> Result<Vec<&str>, String> {
    let rows = table_schema::DICTIONARY_SOURCES.rows(list)?;
    Ok(rows.iter().map(|row| row.cell(0)).collect())
}

pub fn layer_paths(root: &Path) -> Result<Vec<String>, LayerError> {
    let list = read_input(root, table_schema::DICTIONARY_SOURCES.file)?;
    let paths = layer_paths_in(&list).map_err(LayerError::Invalid)?;
    Ok(paths.into_iter().map(str::to_owned).collect())
}

fn layer_words(root: &Path, list: &str) -> Result<Vec<WordSource>, LayerError> {
    let paths = layer_paths_in(list).map_err(LayerError::Invalid)?;
    let mut words = Vec::with_capacity(paths.len());
    for path in paths {
        let text = read_required(root, path)?;
        words.push(WordSource { path: path.to_owned(), text });
    }
    Ok(words)
}

pub fn embedded_layer_files() -> Result<Vec<&'static str>, String> {
    layer_paths_in(embedded_text(table_schema::DICTIONARY_SOURCES.file))
}

pub fn generate_dictionary_sources(sources: &[WordSource]) -> String {
    let paths: Vec<&str> = sources.iter().map(|source| source.path.as_str()).collect();
    format!("pub const BUILTIN_WORD_SOURCES: &[&str] = &{paths:?};\n")
}

pub fn layer_hash(sources: &LayerSources) -> u64 {
    let mut hasher = SourceHasher::new();
    for (name, bytes) in sources.inputs() {
        hash_file(&mut hasher, name, bytes);
    }
    hasher.finish()
}

pub fn build_layers(
    sources: &LayerSources,
    tracking: OriginTracking,
) -> Result<BuiltDictionary, String> {
    check_normalized_keys(&sources.words)?;
    let tables = &sources.tables;
    let gloss_cache = GlossCache::parse(&tables.gloss)?;
    let sino_verbal_nouns = dictionary_build::sino_verbal_nouns(&tables.sino)?;
    let teki_bases = dictionary_build::teki_bases(&tables.teki)?;
    let teki_hangul = dictionary_build::teki_hangul(&tables.teki_hangul)?;
    let definitions = dictionary_build::definition_glosses(&tables.definitions)?;
    dictionary_build::full_from_tsv(
        &sources.words,
        &definitions,
        &gloss_cache,
        sino_verbal_nouns,
        teki_bases,
        teki_hangul,
        tracking,
    )
}

pub fn bake_layers(sources: &LayerSources) -> Result<DictionaryOutput, String> {
    let built = build_layers(sources, OriginTracking::Off)?;
    Ok(DictionaryOutput {
        warning: unanalyzed_gloss_warning(&built.unanalyzed_glosses),
        baked: built.dictionary.to_baked(),
        unanalyzed_glosses: built.unanalyzed_glosses,
    })
}

fn check_normalized_keys(sources: &[WordSource]) -> Result<(), String> {
    let mut bad: Vec<String> = Vec::new();
    for WordSource { path, text } in sources {
        for DataRow { number: line_number, text: line } in data_rows(text) {
            let japanese = line.split('\t').next().unwrap_or("").trim();
            let normalized = nfkc::normalize_key(japanese);
            if normalized != japanese {
                bad.push(format!("{path}:{line_number} {japanese} → {normalized}"));
            }
        }
    }
    if bad.is_empty() {
        return Ok(());
    }
    let shown: Vec<&str> = bad.iter().take(20).map(String::as_str).collect();
    Err(format!(
        "{} headwords are not normalized:\n{}\nnormalize the headwords.",
        bad.len(),
        shown.join("\n")
    ))
}

pub fn check_user_dictionary_tsv(root: &Path) {
    let read = |path: &str| read_under(root, path).unwrap_or_else(|error| panic!("{path}: {error}"));
    if let Err(message) = compound_rows::rows() {
        panic!("{message}");
    }
    for table in WORDS_TABLES {
        if let Err(message) = word_tsv::parse(&read(table)) {
            panic!("{message}");
        }
    }
}

fn unanalyzed_gloss_warning(glosses: &[String]) -> String {
    if glosses.is_empty() {
        return String::new();
    }
    let sample: Vec<&str> =
        glosses.iter().take(UNANALYZED_GLOSS_SAMPLE).map(String::as_str).collect();
    format!(
        "cargo:warning={} glosses missing from data/korean/gloss_morphs.tsv, first {}: {}\n",
        glosses.len(),
        sample.len(),
        sample.join(", ")
    )
}
