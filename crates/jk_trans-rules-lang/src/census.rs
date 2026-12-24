use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Mutex;

use jk_trans_rules_ir::census_switch::enabled;

pub mod limits;

const NO_READER: &str = "";
const OUTSIDE_READER: &str = "(none)";
const CELL: &str = "cell";
const MULTI_LINE: &str = "multi_line";
pub const ACT_PREFIX: &str = "act_";
pub const ACT_ORIGIN: &str = "act_origin";
pub const ACT_BUILD: &str = "act_build";
pub const ACT_NAMES: &str = "act_names";
pub const ACT_PLAN: &str = "act_plan";
pub const ACT_CELL: &str = "act_cell";
pub const ACT_READ: &str = "act_read";

pub const TEXT_COND_HEIGHT: &str = "R5-3.text_cond_height";
pub const TEXT_COND_NODES: &str = "R5-3.text_cond_nodes";
pub const TEXT_COND_LOOKS: &str = "R5-3.text_cond_looks";
pub const TEXT_ROW_LOOKS: &str = "R5-3.text_row_looks";
pub const TEXT_RESULT_TARGET_REFS: &str = "R5-4.text_result_target_refs";
pub const TEXT_RESULT_PARTS: &str = "R5-4.text_result_parts";
pub const CLASS_LIST_DEPTH: &str = "R5-5.class_list_depth";
pub const CLASS_LIST_WORDS: &str = "R5-5.class_list_words";
pub const CLASS_MEMBERS: &str = "R5-5.class_members_before_dedup";
pub const MAP_ENTRIES: &str = "R5-5.map_entries_before_dedup";
pub const REWRITE_PATTERN_DEPTH: &str = "R5-6.rewrite_pattern_depth";
pub const REWRITE_TREE_LEVELS: &str = "R5-6.rewrite_tree_levels";
pub const REWRITE_TREE_REPEATS: &str = "R5-6.rewrite_tree_repeats";
pub const FRAMES_GENERATE_MATCH: &str = "R4-8.frames_generate_match";
pub const FRAMES_GENERATE_STARTS: &str = "R4-8.frames_generate_starts";
pub const FRAMES_TABLE_CELL: &str = "R4-8.frames_table_cell";
pub const FRAMES_TABLE_CLOSE: &str = "R4-8.frames_table_close";
pub const RUN_CHOICE_DEPTH: &str = "M2.run_choice_depth";
pub const RUN_VARIANTS: &str = "M2.run_variants";
pub const RUN_STEPS: &str = "M2.run_steps_expanded";

pub const LIMIT_ORDER: [&str; 20] = [
    TEXT_COND_HEIGHT,
    TEXT_COND_NODES,
    TEXT_COND_LOOKS,
    TEXT_ROW_LOOKS,
    TEXT_RESULT_TARGET_REFS,
    TEXT_RESULT_PARTS,
    CLASS_LIST_DEPTH,
    CLASS_LIST_WORDS,
    CLASS_MEMBERS,
    MAP_ENTRIES,
    REWRITE_PATTERN_DEPTH,
    REWRITE_TREE_LEVELS,
    REWRITE_TREE_REPEATS,
    FRAMES_GENERATE_MATCH,
    FRAMES_GENERATE_STARTS,
    FRAMES_TABLE_CELL,
    FRAMES_TABLE_CLOSE,
    RUN_CHOICE_DEPTH,
    RUN_VARIANTS,
    RUN_STEPS,
];

static COUNTS: Mutex<BTreeMap<(String, &'static str, &'static str), usize>> = Mutex::new(BTreeMap::new());
static LIMITS: Mutex<BTreeMap<&'static str, Observed>> = Mutex::new(BTreeMap::new());

pub struct Observed {
    pub value: usize,
    pub at: String,
    pub observations: usize,
}

thread_local! {
    static READER: Cell<&'static str> = const { Cell::new(NO_READER) };
    static SOURCE: RefCell<String> = const { RefCell::new(String::new()) };
}

pub fn take() -> Vec<(String, &'static str, &'static str, usize)> {
    let counts = std::mem::take(&mut *COUNTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    counts.into_iter().map(|((source, reader, form), count)| (source, reader, form, count)).collect()
}

pub fn limit(name: &'static str, value: usize, at: impl FnOnce() -> String) {
    if !enabled() {
        return;
    }
    let mut limits = LIMITS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match limits.get_mut(name) {
        Some(seen) => {
            seen.observations += 1;
            if value > seen.value {
                seen.value = value;
                seen.at = at();
            }
        }
        None => {
            limits.insert(name, Observed { value, at: at(), observations: 1 });
        }
    }
}

pub fn take_limits() -> BTreeMap<&'static str, Observed> {
    std::mem::take(&mut *LIMITS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

fn add(reader: &'static str, form: &'static str) {
    add_amount(reader, form, 1);
}

fn add_amount(reader: &'static str, form: &'static str, count: usize) {
    let source = SOURCE.with(|source| source.borrow().clone());
    *COUNTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).entry((source, reader, form)).or_default() += count;
}

pub struct Source {
    previous: Option<String>,
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.take() {
            SOURCE.with(|source| *source.borrow_mut() = previous);
        }
    }
}

pub fn source(file: &str) -> Source {
    if !enabled() {
        return Source { previous: None };
    }
    let previous = SOURCE.with(|source| std::mem::replace(&mut *source.borrow_mut(), file.replace('\\', "/").trim_start_matches("./").to_string()));
    Source { previous: Some(previous) }
}

pub struct Reading {
    owns: bool,
}

impl Drop for Reading {
    fn drop(&mut self) {
        if self.owns {
            READER.with(|reader| reader.set(NO_READER));
        }
    }
}

fn start(reader: &'static str) -> Reading {
    if !enabled() || READER.with(Cell::get) != NO_READER {
        return Reading { owns: false };
    }
    READER.with(|current| current.set(reader));
    Reading { owns: true }
}

pub fn reading(reader: &'static str, text: &str) -> Reading {
    let reading = start(reader);
    if reading.owns {
        add(reader, CELL);
        if text.contains('\n') {
            add(reader, MULTI_LINE);
        }
    }
    reading
}

pub fn continuing(reader: &'static str) -> Reading {
    start(reader)
}

pub fn form(form: &'static str) {
    if enabled() {
        let reader = READER.with(Cell::get);
        add(if reader == NO_READER { OUTSIDE_READER } else { reader }, form);
    }
}

pub fn act(reader: &'static str, form: &'static str) {
    if enabled() {
        add(reader, form);
    }
}

pub fn amount(reader: &'static str, form: &'static str, count: usize) {
    if enabled() {
        add_amount(reader, form, count);
    }
}

pub fn act_cell(reader: &'static str, text: &str) {
    if enabled() {
        add(reader, CELL);
        if text.contains('\n') {
            add(reader, MULTI_LINE);
        }
    }
}

#[derive(Default)]
pub struct CellClaim(Cell<bool>);

impl CellClaim {
    pub fn first(&self) -> bool {
        !self.0.replace(true)
    }
}

pub struct Origin {
    cell: &'static str,
    multi_line: &'static str,
    backslash_quote: &'static str,
}

pub const INLINE_ORIGIN: Origin = Origin { cell: "inline", multi_line: "inline_multi_line", backslash_quote: "inline_backslash_quote" };
pub const CLAUSE_ORIGIN: Origin = Origin { cell: "clause", multi_line: "clause_multi_line", backslash_quote: "clause_backslash_quote" };

pub fn origin(origin: &Origin, text: &str) {
    if enabled() {
        add(ACT_ORIGIN, origin.cell);
        if text.contains('\n') {
            add(ACT_ORIGIN, origin.multi_line);
        }
        if text.contains("\\\"") {
            add(ACT_ORIGIN, origin.backslash_quote);
        }
    }
}
