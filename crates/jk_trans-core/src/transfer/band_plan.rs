use std::sync::OnceLock;

use super::rewrite_syntax::Stage;
use super::rewrite_syntax::band_order::{AnalysisRust, Band, BranchRust, GrammarRust, LexicalRust, Selection, Step};
use super::rules_loaded;

pub fn lexical_plan() -> &'static [Step<LexicalRust, usize>] {
    rules_loaded::lexical_plan()
}

static LEXICAL_RUST_STEPS: OnceLock<Box<[LexicalRust]>> = OnceLock::new();

pub fn lexical_rust_steps() -> &'static [LexicalRust] {
    LEXICAL_RUST_STEPS.get_or_init(|| {
        let plan = lexical_plan().iter();
        plan.filter_map(|step| match *step {
            Step::Rust(rust) => Some(rust),
            Step::Band(_) | Step::Stable(_) => None,
        })
        .collect()
    })
}

pub fn analysis_plan() -> &'static [Step<AnalysisRust, usize>] {
    rules_loaded::analysis_plan()
}

pub fn grammar_plan() -> &'static [Step<GrammarRust, usize>] {
    rules_loaded::grammar_plan()
}

pub fn branch_plan() -> &'static [Step<BranchRust, usize>] {
    rules_loaded::branch_plan()
}

pub fn bands(stage: Stage) -> &'static [Band] {
    rules_loaded::bands(stage)
}

pub fn band_selection(stage: Stage, band: usize) -> Selection {
    bands(stage)[band].selection
}

pub fn band_slots(stage: Stage) -> usize {
    bands(stage).len()
}

pub fn band_name(stage: Stage, index: usize) -> String {
    bands(stage).get(index).map_or_else(|| format!("#{index}"), |band| band.name.to_string())
}
