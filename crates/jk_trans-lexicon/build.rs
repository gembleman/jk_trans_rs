use std::collections::HashSet;
use std::path::Path;

use jk_trans_text::nfkc::normalize_key;
use jk_trans_text::{data_source, kyujitai, table_schema};

const SINO_HEADWORDS_FILE: &str = "sino_headwords.fst";
const TE_AUX_STEM_FILE: &str = "te_aux_stem.rs";
const UNNORMALIZED_SURFACE_REASON: &str =
    "this key is matched against token surfaces, so it must be in nfkc::normalize_key form (NFKC, old kanji to new)";

fn watch_build_inputs(root: &Path) {
    for file in [
        table_schema::SINO_HEADWORD.file,
        table_schema::TE_AUX_STEM.file,
        table_schema::KYUJITAI.file,
        table_schema::KYUJITAI_FOLD.file,
        table_schema::KYUJITAI_KEEP.file,
    ] {
        println!("cargo:rerun-if-changed={}", root.join(file).display());
    }
}

fn bake_sino_headwords(out_dir: &Path) {
    kyujitai::check().unwrap_or_else(|error| panic!("{error}"));
    let schema = &table_schema::SINO_HEADWORD;
    let rows = schema.rows(schema.text()).unwrap_or_else(|error| panic!("{error}"));
    let mut seen = HashSet::new();
    let mut keys = Vec::with_capacity(rows.len());
    for row in &rows {
        let (surface, headword) = (row.cell(0), row.cell(1));
        if normalize_key(surface) != surface {
            panic!("{}", row.cell_error(0, UNNORMALIZED_SURFACE_REASON));
        }
        if surface.chars().count() != headword.chars().count() {
            panic!("{}", row.cell_error(1, "must have as many syllables as the original has Chinese characters"));
        }
        if !seen.insert((surface, headword)) {
            panic!("{}", row.cell_error(1, "the same headword appears earlier"));
        }
        let key = format!("{surface}\u{0}{headword}");
        if !row.cell(2).is_empty() {
            keys.push(format!("{key}\u{0}"));
        }
        keys.push(key);
    }
    keys.sort_unstable();
    let mut builder = fst::SetBuilder::memory();
    for key in &keys {
        builder.insert(key).unwrap_or_else(|error| panic!("{error:?}"));
    }
    let bytes = builder.into_inner().unwrap_or_else(|error| panic!("{error:?}"));
    std::fs::write(out_dir.join(SINO_HEADWORDS_FILE), bytes)
        .expect("sino headword set can be written");
}

fn te_aux_stem_source() -> String {
    let schema = &table_schema::TE_AUX_STEM;
    let rows = schema.rows(schema.text()).unwrap_or_else(|error| panic!("{error}"));
    let mut seen = HashSet::new();
    let mut korean_arms = Vec::with_capacity(rows.len());
    let mut spaced_arms = Vec::with_capacity(rows.len());
    for row in &rows {
        let (kind, stem) = (row.cell(0), row.cell(1));
        if stem.trim() != stem {
            panic!("{}", row.cell_error(1, "a stem without leading or trailing space (the code decides spacing)"));
        }
        if !seen.insert(kind) {
            panic!("{}", row.cell_error(0, "the same kind appears earlier"));
        }
        korean_arms.push(format!("            Self::{kind} => {stem:?},"));
        spaced_arms.push(format!("            Self::{kind} => {:?},", format!(" {stem}")));
    }
    let method = |name: &str, arms: &[String]| {
        let signature = format!("    pub const fn {name}(self) -> &'static str {{");
        let body = arms.join("\n");
        format!("{signature}\n        match self {{\n{body}\n        }}\n    }}\n")
    };
    let korean = method("korean_stem", &korean_arms);
    let spaced = method("spaced_stem", &spaced_arms);
    format!("impl TeAuxKind {{\n{korean}\n{spaced}}}\n")
}

fn write_if_changed(path: &Path, source: &str) {
    if std::fs::read(path).is_ok_and(|old| old == source.as_bytes()) {
        return;
    }
    std::fs::write(path, source).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
}

fn main() {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let root = Path::new(&manifest).join("../..");
    data_source::install_source_tree(&root);
    watch_build_inputs(&root);
    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo");
    bake_sino_headwords(Path::new(&out_dir));
    write_if_changed(&Path::new(&out_dir).join(TE_AUX_STEM_FILE), &te_aux_stem_source());
}
