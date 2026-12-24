use jk_trans_rules_ir::lexicon_table::{LEXICON_CLAIMS, LexiconClaim, LexiconTable};
use jk_trans_rules_ir::table_ir::{SelectPolicy, TableIR};

use crate::diag::{Diagnostic, IdColumns};
use crate::syntax::SyntaxError;
use crate::table_rules::TableProgram;
use super::table_error;

fn claim_of(id: &str) -> Option<&'static LexiconClaim> {
    LEXICON_CLAIMS.iter().find(|claim| claim.table.name() == id)
}

fn placement_error(lexicon_root: &str, table: &TableIR<'_>) -> Option<String> {
    let Some(claim) = claim_of(table.id) else {
        let known = LexiconTable::names().join(" ");
        return Some(format!("unknown lexicon table {} (possible: {known})", table.id));
    };
    let home = claim.module_file(lexicon_root);
    (home != table.origin.file).then(|| format!("table {} must be in {home}", table.id))
}

fn policy_error(table: &TableIR<'_>) -> Option<String> {
    let first_only = table.policies == [SelectPolicy::FileOrder];
    (!first_only).then(|| format!("table {}: a lexicon table must be `select first`", table.id))
}

fn table_errors(ids: &IdColumns, lexicon_root: &str, table: &TableIR<'_>) -> Vec<Diagnostic> {
    let found = [placement_error(lexicon_root, table), policy_error(table)];
    let located = |detail: String| table_error(ids, table, detail);
    found.into_iter().flatten().map(located).collect()
}

fn missing_error(program: &TableProgram<'_>, claim: &LexiconClaim) -> Option<Diagnostic> {
    let name = claim.table.name();
    let declared = program.tables.iter().any(|table| table.id == name);
    (!declared).then(|| {
        let home = claim.module_file(&program.root);
        SyntaxError::file_wide(&home, format!("table {name} is missing")).into()
    })
}

pub fn admit(program: &TableProgram<'_>) -> Result<(), Vec<Diagnostic>> {
    let tables = program.tables.iter();
    let ids = &program.id_columns;
    let mut errors: Vec<Diagnostic> =
        tables.flat_map(|table| table_errors(ids, &program.root, table)).collect();
    errors.extend(LEXICON_CLAIMS.iter().filter_map(|claim| missing_error(program, claim)));
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}
