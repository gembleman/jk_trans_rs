use std::collections::BTreeSet;

use jk_trans_rules_ir::bindings::Bindings;
use jk_trans_rules_ir::class_ir::ClassProgram;
use jk_trans_rules_ir::fact_ir::FactTable;
use jk_trans_rules_ir::reader::Reader;
use jk_trans_rules_ir::rewrite_ir::RewriteIR;
use jk_trans_rules_ir::rewrite_syntax::band_order::StagePlan;

use crate::chain_rules::{self, OrderRow};
use crate::diag::Diagnostic;
use crate::generate_rules;
use crate::rule_literals::{chain_symbols, rewrite_symbols, table_symbols, unnormalized_surface_cells};
use crate::table_rules::TableProgram;
use crate::text_rules::TextProgram;
use crate::unified::fact_emit::context_signature;

pub const CHECK_LIST_VERSION: u32 = 1;

pub struct StageRules<'a> {
    pub path: &'a str,
    pub ir: RewriteIR<'a>,
    pub plan: &'a StagePlan,
}

pub struct LoweredRules<'a> {
    pub classes: &'a ClassProgram,
    pub context: &'a FactTable<'a>,
    pub lexical: StageRules<'a>,
    pub analysis: StageRules<'a>,
    pub grammar: StageRules<'a>,
    pub branch: StageRules<'a>,
    pub tables: &'a TableProgram<'a>,
    pub chain: &'a chain_rules::Program<'a>,
    pub chain_order: &'a [OrderRow<'a>],
    pub generate: &'a generate_rules::Program<'a>,
    pub text: &'a TextProgram<'a>,
}

impl<'a> LoweredRules<'a> {
    fn stages(&self) -> [&StageRules<'a>; 4] {
        [&self.lexical, &self.analysis, &self.grammar, &self.branch]
    }

    pub fn bindings(&self) -> Bindings {
        rules_bindings(
            self.classes,
            self.tables,
            self.chain,
            self.context,
            self.text,
            self.generate,
        )
    }
}

pub fn rules_bindings(
    classes: &ClassProgram,
    tables: &TableProgram<'_>,
    chain: &chain_rules::Program<'_>,
    context: &FactTable<'_>,
    text: &TextProgram<'_>,
    generate: &generate_rules::Program<'_>,
) -> Bindings {
    Bindings::of_rules(
        classes,
        &tables.tables,
        &chain.groups,
        &context_signature(context),
        &text.tables,
        &generate.tables(),
    )
}

pub fn guard_owner_errors<'a>(stages: impl IntoIterator<Item = (&'a str, &'a StagePlan)>) -> Vec<String> {
    let mut seen: Vec<&str> = Vec::new();
    let mut errors = Vec::new();
    for (path, plan) in stages {
        for guard in &plan.guards {
            if seen.contains(&guard.as_str()) {
                errors.push(format!(
                    "{path}: extern guard also exists in another stage: {guard} (names must be unique across all rewrite stages)"
                ));
            }
            seen.push(guard);
        }
    }
    errors
}

fn lint_messages(diagnostics: Vec<Diagnostic>, sources: &[(&str, &str)]) -> impl Iterator<Item = String> {
    diagnostics.into_iter().map(|diagnostic| diagnostic.human(sources))
}

pub fn lowered_symbols(rules: &LoweredRules<'_>, common: &RewriteIR<'_>) -> BTreeSet<String> {
    let mut symbols = table_symbols(&rules.tables.tables);
    symbols.extend(chain_symbols(&rules.chain.groups));
    for stage in rules.stages() {
        symbols.extend(rewrite_symbols(&stage.ir));
    }
    symbols.extend(rewrite_symbols(common));
    symbols
}

pub fn report(errors: &[String]) -> Option<String> {
    (!errors.is_empty()).then(|| format!("{} rule check diagnostics:\n{}", errors.len(), errors.join("\n")))
}

pub fn required_checks(rules: &LoweredRules<'_>) -> Vec<String> {
    let mut errors = guard_owner_errors(rules.stages().map(|stage| (stage.path, stage.plan)));
    errors.extend(unnormalized_surface_cells(&rules.tables.tables));
    errors.extend(lint_messages(rules.tables.lint(), &rules.tables.sources()));
    let chain_errors = chain_rules::chain_checks(
        Reader::Chain.root(),
        Reader::ChainOrder.root(),
        rules.chain,
        rules.chain_order,
    );
    errors.extend(chain_errors.iter().map(ToString::to_string));
    errors.extend(lint_messages(rules.generate.lint(), &rules.generate.sources()));
    let text_sources: Vec<(&str, &str)> = rules.text.sources().into_iter().chain(rules.tables.sources()).collect();
    errors.extend(lint_messages(rules.text.lint_with_tables(rules.tables), &text_sources));
    errors
}
