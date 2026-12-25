use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::convert::Infallible;
use std::path::Path;

use crate::baked_inputs::baked_bindings;
use crate::diag;
use jk_trans_rules_ir::reader::{Reader, rewrite_readers};
use jk_trans_rules_ir::skeleton_files::{SkeletonFile, hash_line, skeleton_signature, split_hash_line};
use jk_trans_rules_ir::store::{Bump, Store};
use jk_trans_rules_ir::chain_ir::ChainGroup;
use jk_trans_rules_ir::class_ir::{ClassProgram, MapProgram};
use jk_trans_rules_ir::fact_ir::{FactDef, FactTable};
use jk_trans_rules_ir::table_index_ir::TableIndexIR;
use jk_trans_rules_ir::table_ir::TableIR;
use jk_trans_rules_ir::wire::{self, Positions, Wire, WireWriter};
use jk_trans_rules_ir::{generate_ir, rewrite_ir, rewrite_syntax};
use jk_trans_text::data_source::embedded_text;
use jk_trans_text::symbol_table;
use jk_trans_text::table_schema;

use crate::lexicon_rules::{self, LexiconSources};
use crate::rust_text::RustSplit;
use crate::session::CompileSession;
use crate::table_index::{table_index_of, table_index_plan};
use crate::source_store::PathKind;
use crate::text_emit;
use crate::unified::names::camel_case;
use crate::unified::{Declarations, load_declarations};
use crate::head_inventory::{
    CONJUGATION_FORM_KIND, DICTIONARY_SOURCE, GODAN_PAIR_MAP, HEAD_MAPS, HeadInventory, KANA_CONJ_TYPE_MAP, KeySet,
    UNIDIC_HEAD_INVENTORY,
};
use crate::required_checks::{
    LoweredRules, StageRules, lowered_symbols, required_checks, rules_bindings,
};
use crate::sources::SourceTree;
use crate::syntax::{SyntaxError, SyntaxErrors};
use crate::unified::fact_emit::{emit_context_facts, lower_context_facts};
use crate::unified::guard_emit::generate_nominal_guards;
use crate::{
    chain_rules, class_emit, cst, emit, frontend, generate_rules, table_emit, table_rules, text_rules, uses,
};

type ReadFile<'a> = &'a dyn Fn(&str) -> Result<String, String>;

pub fn reader(root: &Path) -> impl Fn(&str) -> Result<String, String> + '_ {
    CompileSession::reader(root)
}

struct Common {
    ir: frontend::CommonIR,
    registry: uses::Registry,
}

fn check_common(root: &Path, classes: &ClassProgram) -> Result<Common, String> {
    let shown = |error: SyntaxError| diag::report(root, vec![error]);
    let loaded = cst::load_modules(Reader::Common, &SourceTree::at(root));
    let modules = loaded.map_err(|errors| diag::report(root, errors.0))?;
    let resolved = frontend::resolve_common_modules(&modules, classes);
    let ir = resolved.map_err(|errors| diag::report(root, errors))?;
    let registry = frontend::registry_of(&modules);
    frontend::check_uses(&modules, &registry).map_err(shown)?;
    Ok(Common { ir, registry })
}

fn plan_source(kind: rewrite_syntax::Stage, plan: &rewrite_syntax::band_order::StagePlan) -> (String, String) {
    use rewrite_syntax::band_order::Step;
    let enum_name = kind.rust_enum_name();
    let prefix = kind.name().to_ascii_uppercase();
    let mut next_band = 0;
    let mut steps = String::new();
    for step in &plan.steps {
        match step {
            Step::Band(_) | Step::Stable(_) => {
                let variant = if matches!(step, Step::Stable(_)) { "Stable" } else { "Band" };
                steps.push_str(&format!("Step::{variant}({next_band}), "));
                next_band += 1;
            }
            Step::Rust(name) => steps.push_str(&format!("Step::Rust({enum_name}::{name}), ")),
        }
    }
    let plan_static = format!("pub(crate) static {prefix}_PLAN: &[Step<{enum_name}, usize>] = &[{steps}];\n");
    let bands: Vec<String> = plan
        .bands()
        .iter()
        .map(|band| format!("Band {{ name: {:?}, selection: Selection::{:?} }}", band.name, band.selection))
        .collect();
    (plan_static, format!("pub(crate) static {prefix}_BANDS: &[Band] = &[{}];\n", bands.join(", ")))
}

const GUARD_ENUM: &str = "RewriteTokGuard";

fn guards_source(guards: &[String], table_guards: &[String]) -> String {
    let variants: String = guards.iter().map(|name| format!("    {},\n", camel_case(name))).collect();
    let names: Vec<String> = guards.iter().map(|name| format!("{name:?}")).collect();
    let table_names: Vec<String> = table_guards.iter().map(|name| format!("{name:?}")).collect();
    let arms: String = guards.iter().map(|name| format!("            {name:?} => Some({GUARD_ENUM}::{}),\n", camel_case(name))).collect();
    format!(
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub(super) enum {GUARD_ENUM} {{\n{variants}}}\n\n\
         impl {GUARD_ENUM} {{\n    pub(super) const NAMES: &'static [&'static str] = &[{}];\n\n\
         \x20   pub(super) const TABLE_NAMES: &'static [&'static str] = &[{}];\n\n\
         \x20   pub(super) fn from_name(name: &str) -> Option<{GUARD_ENUM}> {{\n        match name {{\n{arms}            _ => None,\n        }}\n    }}\n}}\n",
        names.join(", "),
        table_names.join(", ")
    )
}

fn common_list_words(common: &Common) -> std::collections::BTreeSet<String> {
    let view = common.ir.ir.view();
    let lists = common.ir.decls.iter().filter_map(|decl| match decl.body {
        rewrite_ir::CommonBody::List { words } => Some(view.slice(words)),
        _ => None,
    });
    lists.flatten().map(|word| view.text(*word).to_owned()).collect()
}

fn load_table_program<'b>(
    bump: &'b Bump,
    tree: &SourceTree<'_>,
    common: &'b Common,
) -> Result<table_rules::TableProgram<'b>, SyntaxErrors> {
    let lists = frontend::to_lists(&common.ir);
    table_rules::load(Store::new(bump), Reader::Tables, tree, &lists, &common.registry)
}

const JA_HEAD_RULES: &str = "data/rules/maps/ja_head.rules";

fn lexicon_sources(root: &Path, classes: &ClassProgram) -> Result<LexiconSources, String> {
    let found = lexicon_rules::checked_source(&SourceTree::at(root), classes);
    found.map_err(|errors| diag::report(root, errors))
}

struct SymbolSources {
    symbols: String,
    classes: RustSplit,
    maps: RustSplit,
}

fn verb_sense_keys(root: &Path) -> Result<Vec<String>, String> {
    let text = reader(root)(table_schema::VERB_SENSE_CLASSES.file)?;
    let rows = table_schema::VERB_SENSE_CLASSES.rows(&text)?;
    let keys = rows.iter().map(|row| row.cell(2)).filter(|key| *key != "-");
    Ok(keys.map(str::to_owned).collect())
}

fn generate_symbols(
    common: &Common,
    declarations: &Declarations,
    tables: &table_rules::TableProgram<'_>,
    mut symbols: BTreeSet<String>,
    sense_keys: Vec<String>,
) -> SymbolSources {
    symbols.extend(common_list_words(common));
    crate::table_index::register_table_literals(&tables.tables, &mut |text| {
        symbols.insert(text.to_owned());
    });
    class_emit::register_words(&declarations.classes, &declarations.maps, &mut |text| {
        symbols.insert(text.to_owned());
    });
    symbols.extend(sense_keys);
    let texts: Vec<&str> = symbols.iter().map(String::as_str).collect();
    table_emit::install_emitted_symbols(&texts);
    let slots = symbol_table::build_slots(&texts);
    let classes = class_emit::compile_classes(&declarations.classes, &texts);
    let maps = class_emit::compile_maps(&declarations.maps, &texts);
    SymbolSources {
        symbols: format!("pub(crate) const SYMBOL_TEXTS: &[&str] = &{texts:?};\npub(crate) const SYMBOL_SLOTS: &[u32] = &{slots:?};\n"),
        classes: class_emit::class_table_source(&classes),
        maps: class_emit::maps_rust_source(&maps),
    }
}

struct PlannedStage {
    kind: rewrite_syntax::Stage,
    path: &'static str,
    plan: rewrite_syntax::band_order::StagePlan,
}

type StageIrResult = Result<(&'static str, rewrite_ir::OwnedRewriteIR), String>;

fn rewrite_stages(root: &Path, common: &Common) -> Result<(Vec<PlannedStage>, Vec<StageIrResult>), String> {
    let mut planned = Vec::new();
    let mut irs = Vec::new();
    let tree = SourceTree::at(root);
    let shown = |error: SyntaxError| diag::report(root, vec![error]);
    for (kind, rewrite_reader) in rewrite_readers() {
        let path = rewrite_reader.root();
        let modules = cst::load_modules(rewrite_reader, &tree).map_err(|errors| diag::report(root, errors.0))?;
        let walked = crate::rewrite_walk::walk_modules(&modules).map_err(|failure| {
            shown(frontend::rewrite_walk_error(path, kind, *failure, &common.ir))
        })?;
        let plan = frontend::stage_plan(path, kind, &walked).map_err(shown)?;
        irs.push(frontend::resolve_rewrite(path, kind, &walked, &common.ir).map_err(shown).and_then(|ir| {
            frontend::check_uses(&modules, &common.registry).map_err(shown)?;
            Ok((kind.name(), ir))
        }));
        planned.push(PlannedStage { kind, path, plan });
    }
    Ok((planned, irs))
}

fn plan_sources(stages: &[PlannedStage], table_guards: &[String]) -> (String, String) {
    let mut plan_statics = String::new();
    let mut band_statics = String::new();
    let mut guards: Vec<String> = Vec::new();
    for stage in stages {
        guards.extend(stage.plan.guards.iter().cloned());
        let (plan_static, bands_static) = plan_source(stage.kind, &stage.plan);
        plan_statics.push_str(&plan_static);
        band_statics.push_str(&bands_static);
    }
    let undeclared = table_guards.iter().filter(|name| !guards.contains(name)).cloned().collect::<Vec<_>>();
    guards.extend(undeclared);
    (guards_source(&guards, table_guards), format!("{plan_statics}{band_statics}"))
}

type StageIrs = Vec<(&'static str, rewrite_ir::OwnedRewriteIR)>;

struct RewriteOutputs {
    files: Vec<emit::EmittedFile>,
    summary: String,
}

fn rewrite_outputs(common: &Common, irs: &StageIrs) -> Result<RewriteOutputs, String> {
    let (decls, spans) = common.ir.decl_table();
    let common_view = rewrite_ir::CommonView { ir: common.ir.ir.view(), decls: &decls, spans: &spans };
    let [lexical, analysis, grammar, branch] = &irs[..] else { unreachable!("there are four tables") };
    let stages = [(lexical.0, lexical.1.view()), (analysis.0, analysis.1.view()), (grammar.0, grammar.1.view()), (branch.0, branch.1.view())];
    let (files, stats) = emit::emit(stages, common_view)?;
    let mut summary = String::new();
    for module in &stats {
        let elements: usize = module.arenas.iter().map(|(_, count)| count).sum();
        summary.push_str(&format!("{} pool_bytes={} elements={elements}\n", module.module, module.pool_bytes));
        for (name, count) in &module.arenas {
            summary.push_str(&format!("  {name}={count}\n"));
        }
    }
    summary.push_str(&format!("bin_bytes={}\n", files.iter().map(|file| file.bytes.len()).sum::<usize>()));
    Ok(RewriteOutputs { files, summary })
}

struct ChainLowering<'s> {
    program: chain_rules::Program<'s>,
    ops: String,
}

fn lower_chain<'s>(
    read: ReadFile<'_>,
    common: &'s Common,
    context_facts: &[FactDef<'_>],
    tables: &[TableIR<'_>],
    order: &[chain_rules::OrderRow],
    store: Store<'s>,
) -> Result<ChainLowering<'s>, String> {
    let (program, ops) = generate_chain_rules(read, order, context_facts, tables, common, store)?;
    Ok(ChainLowering { program, ops })
}

fn chain_order_text(read: ReadFile<'_>) -> Result<String, String> {
    const PATH: &str = Reader::ChainOrder.root();
    read(PATH).map_err(|reason| format!("{PATH}: {reason}"))
}

fn parse_chain_order<'t>(read: ReadFile<'_>, text: &'t str) -> Result<Vec<chain_rules::OrderRow<'t>>, String> {
    chain_rules::parse_order(Reader::ChainOrder.root(), text).map_err(|error| diag::report_reading(read, vec![error]))
}

fn chain_groups_source(order: &[chain_rules::OrderRow]) -> String {
    let mut group_table = String::from("&[\n");
    for row in order {
        group_table.push_str(&format!("    (\"{}\", \"{}\"),\n", row.id, row.class));
    }
    group_table.push_str("]\n");
    group_table
}

fn chain_matcher_entries(order: &[chain_rules::OrderRow], program: &chain_rules::Program) -> Result<String, String> {
    let mut entries = String::from("&[\n");
    for row in order {
        let (index, group) = program
            .groups
            .iter()
            .enumerate()
            .find(|(_, group)| group.id == row.id)
            .ok_or_else(|| format!("{}: id {} has no group", Reader::ChainOrder.root(), row.id))?;
        entries.push_str(&format!("    (\"{}\", {index}),\n", group.function));
    }
    entries.push_str("]\n");
    Ok(entries)
}

fn generate_chain_rules<'s>(
    read: ReadFile<'_>,
    order: &[chain_rules::OrderRow],
    context_facts: &[FactDef<'_>],
    tables: &[TableIR<'_>],
    common: &'s Common,
    store: Store<'s>,
) -> Result<(chain_rules::Program<'s>, String), String> {
    const PATH: &str = Reader::Chain.root();
    let source = read(PATH).map_err(|reason| format!("{PATH}: {reason}"))?;
    let text = &source;
    let view = uses::FileView { file: PATH, text, module: None };
    let shown = |error: SyntaxError| diag::report_reading(read, vec![error]);
    uses::check(&[view], &common.registry).map_err(shown)?;
    let lists = frontend::to_lists(&common.ir);
    let loaded = chain_rules::load(PATH, text, order, &lists, context_facts, tables, store);
    let program = loaded.map_err(|errors| diag::report_reading(read, errors.0))?;
    let table = crate::chain_emit::ops_source(&program.ops);
    Ok((program, table))
}

fn generate_program<'b>(
    bump: &'b Bump,
    tree: &SourceTree<'_>,
    classes: &ClassProgram,
) -> Result<generate_rules::Program<'b>, SyntaxErrors> {
    generate_rules::load(Store::new(bump), Reader::Generate, tree, classes)
}

fn context_fact_table<'b>(bump: &'b Bump, root: &Path, common: &'b Common) -> Result<FactTable<'b>, String> {
    let lists = frontend::to_lists(&common.ir);
    let lowered = lower_context_facts(Store::new(bump), &SourceTree::at(root), &lists);
    lowered.map_err(|errors| diag::report(root, errors))
}

fn nominal_guard_table(root: &Path, classes: &ClassProgram) -> Result<String, String> {
    generate_nominal_guards(&SourceTree::at(root), classes).map_err(|errors| diag::report(root, errors))
}

pub fn with_table_irs<R>(root: &Path, visit: impl FnOnce(&[TableIR<'_>]) -> R) -> Result<R, String> {
    let shown = |error: &dyn std::fmt::Display| format!("{}: {error}", root.display());
    CompileSession::scope(|| {
        let _tree = CompileSession::store().enter_rules_tree(root);
        let tree = SourceTree::at(root);
        let declared = load_declarations(&tree);
        let declarations = declared.map_err(|errors| shown(&diag::report(root, errors)))?;
        let modules = cst::load_modules(Reader::Common, &tree).map_err(|errors| shown(&diag::report(root, errors.0)))?;
        let resolved = frontend::resolve_common_modules(&modules, &declarations.classes);
        let ir = resolved.map_err(|errors| shown(&diag::report(root, errors)))?;
        let registry = frontend::registry_of(&modules);
        let common = Common { ir, registry };
        let bump = Bump::new();
        let lists = frontend::to_lists(&common.ir);
        let loaded = table_rules::load(Store::new(&bump), Reader::Tables, &tree, &lists, &common.registry);
        let program = loaded.map_err(|errors| shown(&diag::report(root, errors.0)))?;
        Ok(visit(&program.tables))
    })
}

pub const LOOKUP_FILE: &str = "lookup_tables.bin";
pub const TEXT_IR_FILE: &str = "text_ir.rs";

pub const CHAIN_IR_FILE: &str = "chain_ir.bin";

pub const GENERATE_FILE: &str = "generate_ir.bin";

pub const CONTEXT_FILE: &str = "context_facts.bin";

pub const CHAIN_OPS_FILE: &str = "chain_ops.rs";

pub const CHAIN_MATCHERS_FILE: &str = "chain_matchers.rs";

pub const CHAIN_GROUPS_FILE: &str = "chain_groups.rs";

fn text_program<'b>(
    bump: &'b Bump,
    tree: &SourceTree<'_>,
) -> Result<text_rules::TextProgram<'b>, SyntaxErrors> {
    text_rules::load(Store::new(bump), Reader::Text, tree)
}

pub const LOOKUP_TABLES: &[&table_schema::TableSchema] = &[
    &table_schema::GLOSS_MORPHS,
    &table_schema::LEDGER_EXCLUDE,
    &table_schema::VERB_GOVERNMENT,
    &table_schema::VERB_GOVERNMENT_JA,
    &table_schema::NOUN_CLASS,
    &table_schema::KATAKANA_FRAGMENTS,
    &table_schema::KANA_NAMES,
    &table_schema::KANJI_NAMES,
    &table_schema::KANJI_NAME_UNITS,
    &table_schema::KATAKANA_SPELLINGS,
    &table_schema::KATAKANA_WORDS,
    &table_schema::KATAKANA_OWN_HEADWORD,
    &table_schema::KOREAN_NAMES,
    &table_schema::TIME_E_RATE,
    &table_schema::TIME_E_RATE_JA,
    &table_schema::KO_AFFIX,
    &table_schema::AFFIX_ATTACH_RATE,
    &table_schema::TEIRU_ASPECT,
    &table_schema::TEIRU_ASPECT_PASSIVE,
    &table_schema::TEIRU_ASPECT_PAST,
    &table_schema::TEIRU_ASPECT_JUDGED,
    &table_schema::VERB_TRANSITIVITY,
    &table_schema::HADA_PREDICATES,
    &table_schema::NOMINAL_PREDICATES,
];

fn lookup_table_errors() -> Vec<String> {
    LOOKUP_TABLES.iter().filter_map(|schema| schema.rows(embedded_text(schema.file)).err()).collect()
}

pub const DICTIONARY_DIR_VARIABLE: &str = "JK_TRANS_MECAB_DICT";
pub const DICTIONARY_ID_FILES: [&str; 2] = ["left-id.def", "right-id.def"];
pub fn dictionary_id_dir(root: &Path) -> Result<Option<std::path::PathBuf>, String> {
    let Some(configured) = std::env::var_os(DICTIONARY_DIR_VARIABLE) else { return Ok(None) };
    let dir = root.join(configured);
    let store = CompileSession::store();
    let mut complete = true;
    for file in DICTIONARY_ID_FILES {
        let path = dir.join(file);
        complete &= store.kind_of(&path)? == PathKind::File;
    }
    Ok(complete.then_some(dir))
}

const CONNECTION_ID_FEATURES: usize = 4;
const CONJUGATION_TYPE_FEATURE: usize = 4;
const CONJUGATION_FORM_FEATURE: usize = 5;
const HEAD_KINDS: [&str; 2] = ["ctype", "pos"];

fn dictionary_head_keys(dir: &Path) -> Result<std::collections::BTreeSet<String>, String> {
    let mut keys = std::collections::BTreeSet::new();
    for file in DICTIONARY_ID_FILES {
        let path = dir.join(file);
        let read = CompileSession::store().read_file(&path);
        let text = read.map_err(|error| format!("{}: {error}", path.display()))?;
        for line in text.lines() {
            let features: Vec<&str> =
                line.split_once(' ').map_or("", |(_, rest)| rest).split(',').collect();
            if features.len() <= CONJUGATION_TYPE_FEATURE || features[0] == "BOS/EOS" {
                continue;
            }
            let conjugation_type = features[CONJUGATION_TYPE_FEATURE];
            if conjugation_type != "*" {
                keys.insert(format!("ctype {conjugation_type}"));
            }
            let pos: Vec<&str> =
                features[..CONNECTION_ID_FEATURES].iter().copied().filter(|f| *f != "*").collect();
            keys.insert(format!("pos {}", pos.join("-")));
            if let Some(form) = features.get(CONJUGATION_FORM_FEATURE) {
                keys.insert(format!("{CONJUGATION_FORM_KIND} {form}"));
            }
        }
    }
    Ok(keys)
}

impl HeadInventory {
    fn of_kinds(&self, kinds: &[&str]) -> KeySet {
        let belongs = |key: &&String| kinds.iter().any(|kind| key.starts_with(&format!("{kind} ")));
        self.keys.iter().filter(belongs).cloned().collect()
    }
}

fn coverage_errors(file: &str, table: &KeySet, expected: &KeySet) -> Vec<String> {
    let names = |keys: Vec<&String>| keys.iter().map(|key| key.as_str()).collect::<Vec<_>>().join("·");
    let mut errors = Vec::new();
    let missing = expected.difference(table).collect::<Vec<_>>();
    if !missing.is_empty() {
        errors.push(format!("{file} has missing rows: {}", names(missing)));
    }
    let unknown = table.difference(expected).collect::<Vec<_>>();
    if !unknown.is_empty() {
        errors.push(format!("{file} has keys that are not in the list: {}", names(unknown)));
    }
    errors
}

fn ja_form_errors(inventory: &HeadInventory) -> Vec<String> {
    let rows = match table_schema::JA_FORM.rows(embedded_text(table_schema::JA_FORM.file)) {
        Ok(rows) => rows,
        Err(error) => return vec![error.to_string()],
    };
    let table: KeySet = rows
        .iter()
        .filter(|row| row.cell(2) == DICTIONARY_SOURCE)
        .map(|row| format!("{CONJUGATION_FORM_KIND} {}", row.cell(0)))
        .collect();
    let mut errors = coverage_errors(
        table_schema::JA_FORM.file,
        &table,
        &inventory.of_kinds(&[CONJUGATION_FORM_KIND]),
    );
    errors.extend(ja_form_pair_errors(&rows));
    errors
}

fn ja_form_pair_errors(rows: &[table_schema::Row]) -> Vec<String> {
    let mut pairs = std::collections::BTreeSet::new();
    rows.iter()
        .filter(|row| !pairs.insert((row.cell(1), row.cell(3))))
        .map(|row| {
            format!("{}: duplicate (function, variant): {} {}", table_schema::JA_FORM.file, row.cell(1), row.cell(3))
        })
        .collect()
}

fn named_map<'m>(maps: &'m MapProgram, name: &str) -> Result<&'m jk_trans_rules_ir::class_ir::MapDef, String> {
    maps.map_named(name).ok_or_else(|| format!("{} has no map {name}", Reader::Maps.root()))
}

fn head_map_keys(maps: &MapProgram) -> (KeySet, Vec<String>) {
    let mut keys = KeySet::new();
    let mut errors = Vec::new();
    for (kind, name) in HEAD_MAPS {
        match named_map(maps, name) {
            Ok(map) => keys.extend(map.entries.iter().map(|(key, _)| format!("{kind} {key}"))),
            Err(error) => errors.push(error),
        }
    }
    (keys, errors)
}

fn ja_head_errors(root: &Path, inventory: &HeadInventory, maps: &MapProgram) -> Vec<String> {
    let (table, mut errors) = head_map_keys(maps);
    errors.extend(coverage_errors(
        JA_HEAD_RULES,
        &table,
        &inventory.of_kinds(&HEAD_KINDS),
    ));
    errors.extend(ja_form_errors(inventory));
    errors.extend([GODAN_PAIR_MAP, KANA_CONJ_TYPE_MAP].into_iter().filter_map(|name| named_map(maps, name).err()));
    match dictionary_id_dir(root) {
        Ok(Some(dir)) => errors.extend(dictionary_coverage_errors(&dir, inventory)),
        Ok(None) => {}
        Err(error) => errors.push(error),
    }
    errors
}

fn dictionary_coverage_errors(dir: &Path, inventory: &HeadInventory) -> Vec<String> {
    let names =
        |keys: Vec<&String>| keys.iter().map(|key| key.as_str()).collect::<Vec<_>>().join("·");
    let dictionary = match dictionary_head_keys(dir) {
        Ok(keys) => keys,
        Err(error) => return vec![error],
    };
    let mut errors = Vec::new();
    let only_dictionary = dictionary.difference(&inventory.keys).collect::<Vec<_>>();
    if !only_dictionary.is_empty() {
        errors.push(format!("values only in the dictionary (add them to the list): {}", names(only_dictionary)));
    }
    let only_inventory = inventory.keys.difference(&dictionary).collect::<Vec<_>>();
    if !only_inventory.is_empty() {
        errors.push(format!("in the list but not in the dictionary: {}", names(only_inventory)));
    }
    errors
}

pub struct Findings {
    pub errors: Vec<String>,
    emission: Option<Emission>,
}

struct DataChecks {
    errors: Vec<String>,
    symbols: BTreeSet<String>,
    lexicon: LexiconSources,
}

struct Emission {
    symbols: SymbolSources,
    table_skeleton: String,
    lookup_body: Vec<u8>,
    chain_body: Vec<u8>,
    generate_body: Vec<u8>,
    context_body: Vec<u8>,
    rule_bindings_source: String,
    bindings_source: String,
    rewrite: RewriteOutputs,
    chain_matchers: String,
    text_handles: String,
    lexicon: LexiconSources,
}

fn data_build_checks(
    root: &Path,
    declarations: &Declarations,
    rules: &LoweredRules<'_>,
    common: &rewrite_ir::RewriteIR<'_>,
) -> DataChecks {
    let inventory = match HeadInventory::load() {
        Ok(inventory) => inventory,
        Err(error) => {
            let (symbols, lexicon) = Default::default();
            return DataChecks { errors: vec![error], symbols, lexicon };
        }
    };
    let mut errors = lookup_table_errors();
    errors.extend(ja_head_errors(root, &inventory, &declarations.maps));
    let lexicon = lexicon_sources(root, &declarations.classes)
        .map_err(|report| errors.push(report))
        .unwrap_or_default();
    errors.extend(required_checks(rules));
    DataChecks { errors, symbols: lowered_symbols(rules, common), lexicon }
}

pub const RULES_BUILD_SOURCES: &[&str] = &[
    "Cargo.lock",
    "crates/jk_trans-rules-ir/Cargo.toml",
    "crates/jk_trans-rules-ir/src",
    "crates/jk_trans-rules-lang/Cargo.toml",
    "crates/jk_trans-rules-lang/src",
    "crates/jk_trans-rules-wire-derive/Cargo.toml",
    "crates/jk_trans-rules-wire-derive/src",
    "crates/jk_trans-text/Cargo.toml",
    "crates/jk_trans-text/src",
    "crates/jk_trans-text-base/Cargo.toml",
    "crates/jk_trans-text-base/src",
];

pub fn rerun_paths() -> Vec<&'static str> {
    let mut paths = vec![
        "data/rewrite",
        "data/rules",
        Reader::Generate.root(),
        Reader::Generate.directory(),
        Reader::Tables.root(),
        Reader::Tables.directory(),
    ];
    paths.extend(LOOKUP_TABLES.iter().map(|schema| schema.file));
    paths.extend([
        UNIDIC_HEAD_INVENTORY.file,
        table_schema::JA_FORM.file,
        table_schema::VERB_SENSE_CLASSES.file,
        table_schema::WLSP_CATEGORY.file,
        table_schema::WLSP_NOUN.file,
        table_schema::NOUN_FACET_RANGES.file,
        table_schema::KYUJITAI.file,
        table_schema::KYUJITAI_FOLD.file,
        table_schema::KYUJITAI_KEEP.file,
    ]);
    paths
}

pub type SkeletonFiles = Vec<(&'static str, String)>;

struct Emitted {
    skeleton: SkeletonFiles,
    data: Vec<(&'static str, String)>,
    wire_files: [(&'static str, Vec<u8>); 4],
}

pub struct Compiled<'a> {
    root: &'a Path,
    declarations: &'a Declarations,
    common: &'a Common,
    planned: &'a [PlannedStage],
    context: &'a FactTable<'a>,
    nominal_guards: &'a str,
    tables: &'a table_rules::TableProgram<'a>,
    chain_order: &'a [chain_rules::OrderRow<'a>],
    chain: &'a ChainLowering<'a>,
    stage_irs: &'a StageIrs,
    generate: &'a generate_rules::Program<'a>,
    text: &'a text_rules::TextProgram<'a>,
    findings: OnceCell<Findings>,
    emitted: OnceCell<Emitted>,
}

pub struct Checked<'c> {
    compiled: &'c Compiled<'c>,
    emission: &'c Emission,
}

fn lookup_body(tables: &[TableIR<'_>], positions: Positions) -> Vec<u8> {
    let bump = Bump::new();
    let store = Store::new(&bump);
    let indexes: Vec<TableIndexIR<'_>> =
        tables.iter().map(|table| table_index_of(store, &table_index_plan(table))).collect();
    let mut out = WireWriter::new(&table_emit::emitted_symbol_of, positions);
    tables.put(&mut out);
    indexes.as_slice().put(&mut out);
    out.finish()
}

fn chain_body(groups: &[ChainGroup<'_>]) -> Vec<u8> {
    let mut out = WireWriter::new(&table_emit::emitted_symbol_of, Positions::Kept);
    groups.put(&mut out);
    out.finish()
}

fn generate_body(tables: &[generate_ir::Table<'_>], positions: Positions) -> Vec<u8> {
    let names: Vec<&str> = tables.iter().map(|table| table.name).collect();
    let mut out = WireWriter::new(&table_emit::emitted_symbol_of, positions).with_table_names(&names);
    tables.put(&mut out);
    out.finish()
}

fn context_body(table: &FactTable<'_>) -> Vec<u8> {
    let mut out = WireWriter::new(&table_emit::emitted_symbol_of, Positions::Kept);
    table.facts.as_slice().put(&mut out);
    table.scans.as_slice().put(&mut out);
    out.finish()
}

fn unsigned(text: &str) -> &[u8] {
    split_hash_line(text).map_or(text, |(body, _)| body).as_bytes()
}

fn write_output(out_dir: &Path, name: &str, contents: impl AsRef<[u8]>) {
    std::fs::write(out_dir.join(name), contents).unwrap_or_else(|error| panic!("{name} can be written: {error}"));
}

pub fn with_compiled<R>(
    read: &dyn Fn(&str) -> Result<String, String>,
    root: &Path,
    run: impl FnOnce(&Compiled<'_>) -> R,
) -> Result<R, String> {
    CompileSession::scope(|| {
        let _tree = CompileSession::store().enter_rules_tree(root);
        let tree = SourceTree::at(root);
        let declarations = load_declarations(&tree).map_err(|errors| diag::report(root, errors))?;
        let common = check_common(root, &declarations.classes)?;
        let (planned, stage_ir_results) = rewrite_stages(root, &common)?;
        let context_bump = Bump::new();
        let context = context_fact_table(&context_bump, root, &common)?;
        let nominal_guards = nominal_guard_table(root, &declarations.classes)?;
        let table_bump = Bump::new();
        let tables = load_table_program(&table_bump, &tree, &common).map_err(|errors| diag::report(root, errors.0))?;
        let chain_order_text = chain_order_text(read)?;
        let chain_order = parse_chain_order(read, &chain_order_text)?;
        let chain_bump = Bump::new();
        let chain = lower_chain(
            read,
            &common,
            &context.facts,
            &tables.tables,
            &chain_order,
            Store::new(&chain_bump),
        )?;
        let stage_irs = stage_ir_results.into_iter().collect::<Result<StageIrs, String>>()?;
        let generate_bump = Bump::new();
        let generate = generate_program(&generate_bump, &tree, &declarations.classes).map_err(|errors| diag::report(root, errors.0))?;
        let text_bump = Bump::new();
        let text = text_program(&text_bump, &tree).map_err(|errors| diag::report(root, errors.0))?;
        let compiled = Compiled {
            root,
            declarations: &declarations,
            common: &common,
            planned: &planned,
            context: &context,
            nominal_guards: &nominal_guards,
            tables: &tables,
            chain_order: &chain_order,
            chain: &chain,
            stage_irs: &stage_irs,
            generate: &generate,
            text: &text,
            findings: OnceCell::new(),
            emitted: OnceCell::new(),
        };
        Ok(run(&compiled))
    })
}

impl Checked<'_> {
    pub fn skeleton(&self) -> SkeletonFiles {
        self.compiled.emitted(self.emission).skeleton.clone()
    }

    pub fn semantic_outputs(&self) -> Vec<(&'static str, Vec<u8>)> {
        let emitted = self.compiled.emitted(self.emission);
        let bindings_file = SkeletonFile::Bindings.file_name();
        let texts = emitted.skeleton.iter().chain(&emitted.data).filter(|(name, _)| *name != bindings_file);
        let mut outputs: Vec<(&'static str, Vec<u8>)> = texts
            .map(|(name, text)| (*name, unsigned(text).to_vec()))
            .collect();
        let common = self.compiled.common;
        let mut view = common.ir.ir.view();
        view.origins = &[];
        let mut bytes = Vec::new();
        view.put_arenas(&mut bytes);
        for decl in common.ir.decl_table().0 {
            bytes.extend(format!("{:?} {:?} {:?}\n", decl.kind, decl.name, decl.body).into_bytes());
        }
        outputs.push(("common", bytes));
        outputs.push((LOOKUP_FILE, lookup_body(&self.compiled.tables.tables, Positions::Blank)));
        outputs.push((CHAIN_IR_FILE, self.emission.chain_body.clone()));
        outputs.push((GENERATE_FILE, generate_body(&self.compiled.generate.tables(), Positions::Blank)));
        outputs.push((CONTEXT_FILE, self.emission.context_body.clone()));
        outputs.push((bindings_file, self.emission.rule_bindings_source.clone().into_bytes()));
        outputs
    }

    pub fn write_data(&self, out_dir: &Path) {
        let rewrite = &self.emission.rewrite;
        for file in &rewrite.files {
            std::fs::write(out_dir.join(&file.name), &file.bytes).expect("rewrite ir bytes can be written");
        }
        write_output(out_dir, "rewrite_ir.stats", &rewrite.summary);
        let emitted = self.compiled.emitted(self.emission);
        for (name, contents) in &emitted.data {
            write_output(out_dir, name, contents);
        }
        for (name, contents) in &emitted.wire_files {
            write_output(out_dir, name, contents);
        }
    }
}

impl Compiled<'_> {
    pub fn lowered(&self) -> LoweredRules<'_> {
        let stage = |kind: rewrite_syntax::Stage| {
            let index = self.planned.iter().position(|stage| stage.kind == kind).expect("rewrite_stages plans every stage");
            let (name, ir) = &self.stage_irs[index];
            assert_eq!(*name, kind.name(), "rewrite_stages lowers the stages in plan order");
            StageRules { path: self.planned[index].path, ir: ir.view(), plan: &self.planned[index].plan }
        };
        LoweredRules {
            classes: &self.declarations.classes,
            context: self.context,
            lexical: stage(rewrite_syntax::Stage::Lexical),
            analysis: stage(rewrite_syntax::Stage::Analysis),
            grammar: stage(rewrite_syntax::Stage::Grammar),
            branch: stage(rewrite_syntax::Stage::Branch),
            tables: self.tables,
            chain: &self.chain.program,
            chain_order: self.chain_order,
            generate: self.generate,
            text: self.text,
        }
    }

    pub fn findings(&self) -> &Findings {
        self.findings.get_or_init(|| {
            let DataChecks { mut errors, symbols, lexicon } =
                data_build_checks(self.root, self.declarations, &self.lowered(), &self.common.ir.ir.view());
            let emission = errors.is_empty().then(|| self.prepare(symbols, lexicon));
            let emission = emission.and_then(|prepared| prepared.map_err(|error| errors.push(error)).ok());
            Findings { errors, emission }
        })
    }

    pub fn check(&self) -> Result<Checked<'_>, Vec<String>> {
        let findings = self.findings();
        match &findings.emission {
            Some(emission) => Ok(Checked { compiled: self, emission }),
            None => Err(findings.errors.clone()),
        }
    }

    fn prepare(
        &self,
        symbols: BTreeSet<String>,
        lexicon: LexiconSources,
    ) -> Result<Emission, String> {
        let sense_keys = verb_sense_keys(self.root)?;
        let symbols = generate_symbols(self.common, self.declarations, self.tables, symbols, sense_keys);
        let table_skeleton = self.tables.rust_source()?;
        let lookup_body = lookup_body(&self.tables.tables, Positions::Kept);
        let chain_body = chain_body(&self.chain.program.groups);
        let generate_body = generate_body(&self.generate.tables(), Positions::Kept);
        let context_body = context_body(self.context);
        let rules = rules_bindings(
            &self.declarations.classes,
            self.tables,
            &self.chain.program,
            self.context,
            self.text,
            self.generate,
        );
        let rule_bindings_source = rules.rust_source();
        let bindings_source = rules.with_lines_of(baked_bindings(self.root)?).rust_source();
        let rewrite = rewrite_outputs(self.common, self.stage_irs)?;
        let chain_matchers = chain_matcher_entries(self.chain_order, &self.chain.program)?;
        let text_handles = text_emit::handle_source(&self.text.tables)?;
        Ok(Emission {
            symbols,
            table_skeleton,
            lookup_body,
            chain_body,
            generate_body,
            context_body,
            rule_bindings_source,
            bindings_source,
            rewrite,
            chain_matchers,
            text_handles,
            lexicon,
        })
    }

    fn emitted(&self, emission: &Emission) -> &Emitted {
        self.emitted.get_or_init(|| self.emit_outputs(emission))
    }

    fn emit_outputs(&self, emission: &Emission) -> Emitted {
        let (guards, band_plan_source) = plan_sources(self.planned, &self.tables.guards);
        let generate_skeleton = self.generate.rust_source();
        let symbol_sources = &emission.symbols;
        let table_skeleton = &emission.table_skeleton;
        let context_facts = emit_context_facts(self.context);
        let nominal_guards = self.nominal_guards.to_owned();
        let bindings_source = emission.bindings_source.clone();
        let skeleton_text = |file: SkeletonFile| match file {
            SkeletonFile::Classes => &symbol_sources.classes.skeleton,
            SkeletonFile::Maps => &symbol_sources.maps.skeleton,
            SkeletonFile::GenerateIr => &generate_skeleton,
            SkeletonFile::TableIr => table_skeleton,
            SkeletonFile::TextTables => &emission.text_handles,
            SkeletonFile::ContextFacts => &context_facts.skeleton,
            SkeletonFile::NominalGuards => &nominal_guards,
            SkeletonFile::RewriteGuards => &guards,
            SkeletonFile::Bindings => &bindings_source,
            SkeletonFile::Lexicon => &emission.lexicon.lexicon,
            SkeletonFile::Collocations => &emission.lexicon.collocations,
        };
        let Ok(signature) = skeleton_signature(|file| Ok::<_, Infallible>(skeleton_text(file)));
        let signature_line = hash_line(signature);
        let skeleton = vec![
            (SkeletonFile::GenerateIr.file_name(), generate_skeleton),
            (SkeletonFile::TableIr.file_name(), table_skeleton.clone()),
            (SkeletonFile::TextTables.file_name(), emission.text_handles.clone()),
            (SkeletonFile::RewriteGuards.file_name(), guards),
            (SkeletonFile::NominalGuards.file_name(), nominal_guards),
            (SkeletonFile::ContextFacts.file_name(), context_facts.skeleton),
            (SkeletonFile::Maps.file_name(), symbol_sources.maps.skeleton.clone()),
            (SkeletonFile::Bindings.file_name(), bindings_source),
            (SkeletonFile::Lexicon.file_name(), emission.lexicon.lexicon.clone()),
            (SkeletonFile::Collocations.file_name(), emission.lexicon.collocations.clone()),
            (
                SkeletonFile::Classes.file_name(),
                format!("{}{signature_line}", symbol_sources.classes.skeleton),
            ),
        ];
        let data = vec![
            ("symbols.rs", symbol_sources.symbols.clone()),
            ("classes_data.rs", format!("{}{signature_line}", symbol_sources.classes.data)),
            ("maps_data.rs", symbol_sources.maps.data.clone()),
            ("forks.rs", class_emit::forks_rust_source(&self.declarations.forks)),
            ("context_facts_data.rs", context_facts.data),
            ("band_plan.rs", band_plan_source),
            (CHAIN_OPS_FILE, self.chain.ops.clone()),
            (CHAIN_MATCHERS_FILE, emission.chain_matchers.clone()),
            (CHAIN_GROUPS_FILE, chain_groups_source(self.chain_order)),
            (TEXT_IR_FILE, self.text.rust_source()),
        ];
        let sealed = |name, body: &[u8]| (name, wire::seal(signature, body));
        let wire_files = [
            sealed(LOOKUP_FILE, &emission.lookup_body),
            sealed(CHAIN_IR_FILE, &emission.chain_body),
            sealed(GENERATE_FILE, &emission.generate_body),
            sealed(CONTEXT_FILE, &emission.context_body),
        ];
        Emitted { skeleton, data, wire_files }
    }
}
