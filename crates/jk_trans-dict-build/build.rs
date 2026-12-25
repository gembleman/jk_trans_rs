use std::path::{Path, PathBuf};

use jk_trans_rules_ir::reader::Reader;
use jk_trans_rules_ir::skeleton_files::SkeletonFile;
use jk_trans_text::source_hash::{SourceHasher, hash_input};
use jk_trans_text::table_schema;

fn table_inputs() -> [&'static str; 8] {
    [
        table_schema::WLSP_CATEGORY.file,
        table_schema::WLSP_NOUN.file,
        table_schema::NOUN_FACET_RANGES.file,
        table_schema::SINO_HEADWORD.file,
        table_schema::TE_AUX_STEM.file,
        table_schema::KYUJITAI.file,
        table_schema::KYUJITAI_FOLD.file,
        table_schema::KYUJITAI_KEEP.file,
    ]
}

const LAYER_BUILDER_SOURCES: [&str; 20] = [
    "Cargo.lock",
    "crates/jk_trans-collocation-rows/Cargo.toml",
    "crates/jk_trans-collocation-rows/src",
    "crates/jk_trans-data/src/runtime_files.in",
    "crates/jk_trans-dict-build/Cargo.toml",
    "crates/jk_trans-dict-build/build.rs",
    "crates/jk_trans-dict-build/src",
    "crates/jk_trans-lexicon/Cargo.toml",
    "crates/jk_trans-lexicon/build.rs",
    "crates/jk_trans-lexicon/src",
    "crates/jk_trans-rules-ir/Cargo.toml",
    "crates/jk_trans-rules-ir/src",
    "crates/jk_trans-text/Cargo.toml",
    "crates/jk_trans-text/src",
    "crates/jk_trans-text-base/Cargo.toml",
    "crates/jk_trans-text-base/src",
    table_schema::HADA_CONTRACTION.file,
    table_schema::KOREAN_PREDICATE_POS.file,
    table_schema::ADVERB_VERB.file,
    table_schema::GLOSS_MORPHS.file,
];
const JA_FORM_TABLE: &str = "data/ja_form.tsv";

fn emit_layer_builder_hash(root: &Path) {
    let mut inputs: Vec<PathBuf> = LAYER_BUILDER_SOURCES
        .into_iter()
        .chain(table_inputs())
        .chain([JA_FORM_TABLE])
        .chain(Reader::Lexicon.generation_inputs())
        .map(PathBuf::from)
        .collect();
    inputs.extend([SkeletonFile::Lexicon, SkeletonFile::Collocations].map(|file| file.tree_path().into()));
    let mut hasher = SourceHasher::new();
    for input in &inputs {
        println!("cargo:rerun-if-changed={}", root.join(input).display());
        hash_input(&mut hasher, root, input);
    }
    println!("cargo:rustc-env=JK_TRANS_LAYER_BUILDER_HASH={:016x}", hasher.finish());
}

fn main() {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    emit_layer_builder_hash(&Path::new(&manifest).join("../.."));
}
