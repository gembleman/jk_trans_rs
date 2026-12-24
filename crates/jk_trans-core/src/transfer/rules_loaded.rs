use std::panic::Location;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use jk_trans_rules_ir::bindings::Bindings;
use jk_trans_rules_ir::chain_ir::fixed::ChainGroup;
use jk_trans_rules_ir::chain_ops::Decl;
use jk_trans_rules_ir::class_ir::ClassTable;
use jk_trans_rules_ir::fact_ir::{FactDef, ScanDef};
use jk_trans_rules_ir::generate_ir::fixed::{Table, TableCall};
use jk_trans_rules_ir::lexicon_rules::CollocationRow;
use jk_trans_rules_ir::table_index_ir::fixed::TableIndexIR;
use jk_trans_rules_ir::table_ir::fixed::TableIR;
use jk_trans_rules_ir::text_ir::fixed::TextTableIR;

use super::chain_tail::Endings;
use super::rewrite_ir_static;
use super::rewrite_syntax::Stage;
use super::rewrite_table::guards;
use super::rewrite_table::table::Table as RewriteTable;
use super::rewrite_syntax::band_order::{AnalysisRust, Band, BranchRust, GrammarRust, LexicalRust, Step};
use super::table_eval::resolved::ResolvedTable;
use crate::dictionary::Dictionary;
use crate::fast_hash::HashMap;
use crate::rules_data::baked_rules_data;
use crate::semantic_class::ClassTables;
use crate::transfer::RewriteTokGuard;
use crate::symbols::LoadedSymbols;
use crate::rewrite_ir::{CommonView, RewriteIR, StageKind};

const RULES_DIR_VARIABLE: &str = "JK_TRANS_RULES_DIR";
const LOADED_CALL_CHECKED: &str = "loaded generate calls name a loaded table, checked when the rules are read";
const NO_LOADER: &str = "cannot read the rule folder because no loader is registered (the executable must register it at startup)";

pub struct LoadedStage<R: 'static> {
    pub view: &'static RewriteIR<'static>,
    pub plan: &'static [Step<R, usize>],
    pub bands: &'static [Band],
}

pub struct LoadedRules {
    pub common: &'static CommonView<'static>,
    pub lexical: LoadedStage<LexicalRust>,
    pub analysis: LoadedStage<AnalysisRust>,
    pub grammar: LoadedStage<GrammarRust>,
    pub branch: LoadedStage<BranchRust>,
    pub lookup: &'static [TableIR],
    pub lookup_indexes: &'static [TableIndexIR],
    pub text: &'static [TextTableIR],
    pub generate: &'static [Table],
    pub generate_index: HashMap<&'static str, usize>,
    pub chain: LoadedChain,
    pub context: LoadedContext,
    pub collocations: LoadedCollocations,
}

pub struct LoadedContext {
    pub facts: &'static [FactDef<'static>],
    pub scans: &'static [ScanDef<'static>],
}

pub struct LoadedChain {
    pub groups: &'static [ChainGroup],
    pub ops: &'static [Decl<'static>],
}

pub struct LoadedCollocations {
    pub derived: Vec<CollocationRow<'static>>,
    pub hand: Vec<CollocationRow<'static>>,
}

pub struct Installed {
    pub rules: LoadedRules,
    pub symbols: LoadedSymbols,
    pub resolved: Vec<ResolvedTable>,
    pub rewrite: [RewriteTable; STAGE_COUNT],
    pub endings: Endings,
}

struct Baked {
    frozen_at: &'static Location<'static>,
    resolved: Box<[OnceLock<Option<ResolvedTable>>]>,
    rewrite: [OnceLock<Result<RewriteTable, String>>; STAGE_COUNT],
    endings: OnceLock<Result<Endings, String>>,
}

#[allow(clippy::large_enum_variant)]
enum Generation {
    Compiled(Baked),
    Loaded(Installed),
}

struct Active {
    classes: ClassTables,
    generation: Generation,
}

static ACTIVE: OnceLock<Active> = OnceLock::new();
static INSTALLING: Mutex<()> = Mutex::new(());
static CANDIDATE_ATTEMPTED: AtomicBool = AtomicBool::new(false);

const ALREADY_DECIDED: &str = "already in use, so it cannot be replaced with loaded rules (rules are read only once, before translation)";
const FROZEN_AT: &str = "where the built-in rules were first read";
pub const STAGE_COUNT: usize = 4;

impl Baked {
    fn freezing_at(location: &'static Location<'static>) -> Baked {
        Baked {
            frozen_at: location,
            resolved: baked_rules_data().lookup_indexes.iter().map(|_| OnceLock::new()).collect(),
            rewrite: std::array::from_fn(|_| OnceLock::new()),
            endings: OnceLock::new(),
        }
    }
}

impl Active {
    fn compiled(location: &'static Location<'static>) -> Active {
        Active { classes: ClassTables::compiled(), generation: Generation::Compiled(Baked::freezing_at(location)) }
    }

    fn loaded(classes: ClassTables, installed: Installed) -> Active {
        Active { classes, generation: Generation::Loaded(installed) }
    }

    fn installed(&self) -> Option<&Installed> {
        match &self.generation {
            Generation::Loaded(installed) => Some(installed),
            Generation::Compiled(_) => None,
        }
    }

    fn rules(&self) -> Option<&LoadedRules> {
        self.installed().map(|installed| &installed.rules)
    }

    fn lookup(&self) -> (&'static [TableIR], &'static [TableIndexIR]) {
        match self.rules() {
            Some(loaded) => (loaded.lookup, loaded.lookup_indexes),
            None => (baked_rules_data().lookup_tables, baked_rules_data().lookup_indexes),
        }
    }

    fn decided_message(&self) -> String {
        match &self.generation {
            Generation::Loaded(_) => format!("{ALREADY_DECIDED}: loaded rules"),
            Generation::Compiled(baked) => format!("{ALREADY_DECIDED}: {FROZEN_AT}: {}", baked.frozen_at),
        }
    }
}

#[inline]
#[track_caller]
fn active() -> &'static Active {
    match ACTIVE.get() {
        Some(active) => active,
        None => freeze(),
    }
}

#[cold]
#[inline(never)]
#[track_caller]
fn freeze() -> &'static Active {
    let location = Location::caller();
    ACTIVE.get_or_init(|| Active::compiled(location))
}

fn decided() -> Option<&'static Active> {
    ACTIVE.get()
}

fn stage_index(stage: Stage) -> usize {
    match stage {
        Stage::Lexical => 0,
        Stage::Analysis => 1,
        Stage::Grammar => 2,
        Stage::Branch => 3,
    }
}

fn baked_bands(stage: Stage) -> &'static [Band] {
    let data = baked_rules_data();
    match stage {
        Stage::Lexical => data.lexical_bands,
        Stage::Analysis => data.analysis_bands,
        Stage::Grammar => data.grammar_bands,
        Stage::Branch => data.branch_bands,
    }
}

fn table_position(table: &TableIR, tables: &[TableIR]) -> Option<usize> {
    let range = tables.as_ptr_range();
    let at = std::ptr::from_ref(table);
    range.contains(&at).then(|| (at as usize - range.start as usize) / std::mem::size_of::<TableIR>())
}

#[track_caller]
pub fn stage_view(stage: StageKind) -> &'static RewriteIR<'static> {
    match active().rules() {
        None => rewrite_ir_static::baked_stage_view(stage),
        Some(loaded) => match stage {
            StageKind::Lexical => loaded.lexical.view,
            StageKind::Analysis => loaded.analysis.view,
            StageKind::Grammar => loaded.grammar.view,
            StageKind::Branch => loaded.branch.view,
        },
    }
}

#[track_caller]
pub fn read_stage_once<R>(
    stage: StageKind,
    read: impl FnOnce(&'static str, &RewriteIR<'_>) -> R,
) -> R {
    if active().rules().is_none() {
        return rewrite_ir_static::with_released_baked_stage(stage, read);
    }
    let view = stage_view(stage);
    read(view.pool, view)
}

#[track_caller]
pub fn common_view() -> &'static CommonView<'static> {
    active().rules().map_or_else(rewrite_ir_static::baked_common_view, |loaded| loaded.common)
}

#[track_caller]
pub fn lexical_plan() -> &'static [Step<LexicalRust, usize>] {
    active().rules().map_or_else(|| baked_rules_data().lexical_plan, |loaded| loaded.lexical.plan)
}

#[track_caller]
pub fn analysis_plan() -> &'static [Step<AnalysisRust, usize>] {
    active().rules().map_or_else(|| baked_rules_data().analysis_plan, |loaded| loaded.analysis.plan)
}

#[track_caller]
pub fn grammar_plan() -> &'static [Step<GrammarRust, usize>] {
    active().rules().map_or_else(|| baked_rules_data().grammar_plan, |loaded| loaded.grammar.plan)
}

#[track_caller]
pub fn branch_plan() -> &'static [Step<BranchRust, usize>] {
    active().rules().map_or_else(|| baked_rules_data().branch_plan, |loaded| loaded.branch.plan)
}

#[track_caller]
pub fn bands(stage: Stage) -> &'static [Band] {
    match active().rules() {
        None => baked_bands(stage),
        Some(loaded) => match stage {
            Stage::Lexical => loaded.lexical.bands,
            Stage::Analysis => loaded.analysis.bands,
            Stage::Grammar => loaded.grammar.bands,
            Stage::Branch => loaded.branch.bands,
        },
    }
}

#[track_caller]
pub fn lookup_tables() -> &'static [TableIR] {
    active().lookup().0
}

#[track_caller]
pub fn text_tables() -> &'static [TextTableIR] {
    active().rules().map_or_else(|| baked_rules_data().text_tables, |loaded| loaded.text)
}

#[track_caller]
pub fn generate_tables() -> &'static [Table] {
    active().rules().map_or_else(|| baked_rules_data().generate_tables, |loaded| loaded.generate)
}

#[track_caller]
pub fn chain_groups() -> &'static [ChainGroup] {
    active().rules().map_or_else(|| baked_rules_data().rule_groups, |loaded| loaded.chain.groups)
}

#[track_caller]
pub fn chain_ops() -> &'static [Decl<'static>] {
    active().rules().map_or_else(|| baked_rules_data().chain_ops, |loaded| loaded.chain.ops)
}

#[track_caller]
pub fn context_facts() -> &'static [FactDef<'static>] {
    active().rules().map_or_else(|| baked_rules_data().context_facts, |loaded| loaded.context.facts)
}

#[track_caller]
pub fn context_scans() -> &'static [ScanDef<'static>] {
    active().rules().map_or_else(|| baked_rules_data().context_scans, |loaded| loaded.context.scans)
}

#[track_caller]
pub fn generate_callee(call: &TableCall) -> &'static Table {
    match active().rules() {
        None => &baked_rules_data().generate_tables[call.index],
        Some(loaded) => {
            let index = loaded.generate_index.get(call.table).unwrap_or_else(|| unreachable!("{LOADED_CALL_CHECKED}"));
            &loaded.generate[*index]
        }
    }
}

#[track_caller]
pub(crate) fn loaded_symbols() -> Option<&'static LoadedSymbols> {
    active().installed().map(|installed| &installed.symbols)
}

#[track_caller]
pub(crate) fn class_tables() -> &'static ClassTables {
    &active().classes
}

#[track_caller]
pub(crate) fn resolved_table(
    table: &TableIR,
    resolve: impl FnOnce(&'static TableIndexIR) -> Option<ResolvedTable>,
) -> Option<&'static ResolvedTable> {
    let active = active();
    let (tables, indexes) = active.lookup();
    let position = table_position(table, tables)?;
    match &active.generation {
        Generation::Loaded(installed) => Some(&installed.resolved[position]),
        Generation::Compiled(baked) => baked.resolved[position].get_or_init(|| resolve(&indexes[position])).as_ref(),
    }
}

#[track_caller]
pub(crate) fn rewrite_table(
    stage: Stage,
    compile: impl FnOnce() -> Result<RewriteTable, String>,
) -> Result<&'static RewriteTable, &'static String> {
    match &active().generation {
        Generation::Loaded(installed) => Ok(&installed.rewrite[stage_index(stage)]),
        Generation::Compiled(baked) => baked.rewrite[stage_index(stage)].get_or_init(compile).as_ref(),
    }
}

#[track_caller]
pub(crate) fn endings(
    compile: impl FnOnce() -> Result<Endings, String>,
) -> Result<&'static Endings, &'static String> {
    match &active().generation {
        Generation::Loaded(installed) => Ok(&installed.endings),
        Generation::Compiled(baked) => baked.endings.get_or_init(compile).as_ref(),
    }
}

pub type RulesLoader = fn(&Path) -> Result<(), String>;

static LOADER: OnceLock<RulesLoader> = OnceLock::new();

pub fn register_loader(loader: RulesLoader) {
    LOADER.get_or_init(|| loader);
}

pub fn load_from_env() -> Result<(), String> {
    match crate::runtime_env::rules_dir() {
        Some(root) => load_from_dir(&root).map_err(|message| named_by_variable(&root, &message)),
        None => check_baked(),
    }
}

fn check_baked() -> Result<(), String> {
    baked_rules_data();
    super::table_eval::check_resolved()?;
    guards::check_compiled_table_guards()?;
    super::rewrite_table::table::check_tables()
}

pub fn load_from_dir(root: &Path) -> Result<(), String> {
    LOADER.get().map_or_else(|| Err(NO_LOADER.to_owned()), |load| load(root))
}

fn named_by_variable(root: &Path, message: &str) -> String {
    format!("{RULES_DIR_VARIABLE}={}: {message}", root.display())
}

fn ensure_installable() -> Result<(), String> {
    decided().map_or(Ok(()), |active| Err(active.decided_message()))
}

fn ensure_first_candidate() -> Result<(), String> {
    if CANDIDATE_ATTEMPTED.swap(true, Ordering::AcqRel) {
        return Err("a rule candidate is read only once per process (the candidate memory of the earlier attempt is not freed)".to_owned());
    }
    Ok(())
}

pub fn install(build: impl FnOnce() -> Result<(ClassTable, Installed), String>) -> Result<(), String> {
    let _installing = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);
    baked_rules_data();
    ensure_installable()?;
    ensure_first_candidate()?;
    let (table, installed) = build()?;
    ensure_installable()?;
    let classes = ClassTables::loaded(table, |id| installed.symbols.text_of(id));
    ACTIVE
        .set(Active::loaded(classes, installed))
        .map_err(|_rejected| decided().map_or_else(|| ALREADY_DECIDED.to_owned(), Active::decided_message))
}

pub fn compiled_guard_bindings() -> Bindings {
    Bindings::of_guards(RewriteTokGuard::NAMES)
}

#[track_caller]
pub fn reload_collocations(dictionary: &mut Dictionary) -> Result<(), String> {
    match active().rules() {
        Some(loaded) => replace_collocations_with(loaded, dictionary),
        None => Ok(()),
    }
}

fn replace_collocations_with(loaded: &LoadedRules, dictionary: &mut Dictionary) -> Result<(), String> {
    dictionary.replace_collocations(&loaded.collocations.derived, &loaded.collocations.hand)
}
