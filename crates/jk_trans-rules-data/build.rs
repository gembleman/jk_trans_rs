use std::io::Write;
use std::path::Path;

use jk_trans_build_support::stage_cache::{StageCache, rerun_inputs, watched_stage_source_hash};
use jk_trans_rules_lang::build_stage::{self, DICTIONARY_DIR_VARIABLE, DICTIONARY_ID_FILES, RULES_BUILD_SOURCES};
use jk_trans_rules_ir::skeleton_files::SKELETON_DIR;
use jk_trans_rules_lang::required_checks;
use jk_trans_text::data_source;

const DATA_OUTPUTS: &[&str] = &[
    "symbols.rs",
    "maps_data.rs",
    "classes_data.rs",
    "generate_ir.bin",
    "lookup_tables.bin",
    "text_ir.rs",
    "chain_ir.bin",
    "chain_ops.rs",
    "chain_matchers.rs",
    "chain_groups.rs",
    "forks.rs",
    "band_plan.rs",
    "context_facts_data.rs",
    "context_facts.bin",
    "rewrite_ir_lexical.bin",
    "rewrite_ir_analysis.bin",
    "rewrite_ir_grammar.bin",
    "rewrite_ir_branch.bin",
    "rewrite_ir_common.bin",
    "rewrite_ir.stats",
];

const SKELETON_TEMPORARY_SUFFIX: &str = ".tmp";
const SKELETON_PRESTEP_VARIABLE: &str = "JK_TRANS_SKELETON_PRESTEP";

fn rules_data_cache(root: &Path, out_dir: &Path, build_hash: u64) -> Option<StageCache> {
    let mut inputs = rerun_inputs(root, build_stage::rerun_paths());
    println!("cargo:rerun-if-env-changed={DICTIONARY_DIR_VARIABLE}");
    let configured_dir = std::env::var_os(DICTIONARY_DIR_VARIABLE).filter(|dir| !dir.is_empty());
    let dictionary_dir =
        build_stage::dictionary_id_dir(root).unwrap_or_else(|error| panic!("{error}"));
    match (dictionary_dir, configured_dir) {
        (Some(dir), _) => {
            inputs.extend(rerun_inputs(root, DICTIONARY_ID_FILES.map(|file| dir.join(file))));
        }
        (None, Some(dir)) => {
            rerun_inputs(root, [dir]);
            println!(
                "cargo:warning={DICTIONARY_DIR_VARIABLE} has no left-id.def/right-id.def; \
                 the head inventory check needs a source dictionary directory"
            );
        }
        (None, None) => {}
    }
    let cache = StageCache::new(root, out_dir, "rules-data", &inputs, &[DICTIONARY_DIR_VARIABLE], build_hash);
    if cache.is_current(out_dir, DATA_OUTPUTS) {
        return None;
    }
    cache.invalidate();
    Some(cache)
}

fn require_checked<'c>(compiled: &'c build_stage::Compiled<'_>) -> build_stage::Checked<'c> {
    let report = |errors: Vec<String>| required_checks::report(&errors).unwrap_or_default();
    compiled.check().unwrap_or_else(|errors| panic!("{}", report(errors)))
}

fn rules_data_stage(out_dir: &Path, cache: Option<StageCache>, checked: &build_stage::Checked<'_>) {
    let Some(cache) = cache else { return };
    checked.write_data(out_dir);
    cache.finish();
}

fn skeleton_stage(root: &Path, checked: &build_stage::Checked<'_>) {
    let skeleton = checked.skeleton();
    rerun_inputs(root, skeleton.iter().map(|(name, _)| format!("{SKELETON_DIR}/{name}")));
    println!("cargo:rerun-if-env-changed={SKELETON_PRESTEP_VARIABLE}");
    let changed = write_skeleton(&root.join(SKELETON_DIR), &skeleton);
    if !changed.is_empty() && std::env::var(SKELETON_PRESTEP_VARIABLE).ok().as_deref() != Some("1") {
        panic!("rules skeleton updated ({}); run the build again", changed.join(", "));
    }
}

fn write_skeleton(dir: &Path, skeleton: &[(&'static str, String)]) -> Vec<&'static str> {
    std::fs::create_dir_all(dir).unwrap_or_else(|error| panic!("{} can be created: {error}", dir.display()));
    let mut changed = Vec::new();
    for (name, text) in skeleton {
        let path = dir.join(name);
        if std::fs::read(&path).is_ok_and(|old| old == text.as_bytes()) {
            continue;
        }
        let mut temp = tempfile::Builder::new()
            .prefix(&format!("{name}."))
            .suffix(SKELETON_TEMPORARY_SUFFIX)
            .tempfile_in(dir)
            .unwrap_or_else(|error| panic!("{} can hold a temporary file: {error}", dir.display()));
        temp.write_all(text.as_bytes())
            .unwrap_or_else(|error| panic!("{} can be written: {error}", temp.path().display()));
        temp.persist(&path)
            .unwrap_or_else(|error| panic!("{} can be renamed: {}", path.display(), error.error));
        changed.push(*name);
    }
    changed
}

fn main() {
    let manifest =
        std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let root = Path::new(&manifest).join("../..");
    data_source::install_source_tree(&root);
    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo");
    let out_dir = Path::new(&out_dir);
    let sources =
        [&["crates/jk_trans-rules-data/build.rs", "crates/jk_trans-rules-data/Cargo.toml"][..], RULES_BUILD_SOURCES].concat();
    let cache = rules_data_cache(&root, out_dir, watched_stage_source_hash(&root, &sources));
    let read = build_stage::reader(&root);
    build_stage::with_compiled(&read, &root, |compiled| {
        let checked = require_checked(compiled);
        rules_data_stage(out_dir, cache, &checked);
        skeleton_stage(&root, &checked);
    })
    .unwrap_or_else(|error| panic!("{error}"));
}
