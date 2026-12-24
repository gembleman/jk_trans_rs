use jk_trans_rules_ir::key_mode::KeyMode;
use jk_trans_rules_ir::lexicon_table::LexiconTable;
use jk_trans_rules_ir::table_ir::{CellShape, ColumnIR, ColumnRole, TableIR};

use super::{LEXICON_ROOT, table_error};
use crate::diag::{Diagnostic, IdColumns};
use crate::syntax::SyntaxError;
use crate::table_rules::TableProgram;

pub(super) const fn key(name: &'static str, mode: KeyMode) -> ColumnIR<'static> {
    ColumnIR { name, role: ColumnRole::Key, shape: CellShape::TextKey(mode) }
}

pub(super) const fn choose(name: &'static str, shape: CellShape) -> ColumnIR<'static> {
    ColumnIR { name, role: ColumnRole::Choose, shape }
}

fn signature(column: &ColumnIR) -> String {
    format!("{} {}: {:?}", column.role.keyword(), column.name, column.shape)
}

fn declared_signatures(table: &TableIR) -> String {
    let signatures: Vec<String> = table.columns.iter().map(signature).collect();
    signatures.join(", ")
}

fn resolve<const N: usize>(
    ids: &IdColumns,
    table: &TableIR,
    wanted: [ColumnIR<'static>; N],
) -> Result<[usize; N], Diagnostic> {
    let fail = |detail: String| {
        let message = format!("{detail} of table {} (declared: {})", table.id, declared_signatures(table));
        table_error(ids, table, message)
    };
    let mut slots = [0; N];
    for (slot, column) in slots.iter_mut().zip(wanted) {
        let Some(index) = table.columns.iter().position(|declared| declared.name == column.name) else {
            let missing = format!("column {} is missing. columns needed to bake are {}", column.name, signature(&column));
            return Err(fail(missing));
        };
        let declared = &table.columns[index];
        if declared.role != column.role || declared.shape != column.shape {
            return Err(fail(format!("column {} must be {}", column.name, signature(&column))));
        }
        *slot = index;
    }
    if table.columns.len() != N {
        return Err(fail(format!("there are {} columns. baking reads {N} columns", table.columns.len())));
    }
    Ok(slots)
}

pub(super) fn bind<'s, const N: usize>(
    program: &TableProgram<'s>,
    table: LexiconTable,
    wanted: [ColumnIR<'static>; N],
) -> Result<(TableIR<'s>, [usize; N]), Vec<Diagnostic>> {
    let name = table.name();
    let found = program.tables.iter().find(|declared| declared.id == name).copied();
    let missing = || SyntaxError::file_wide(LEXICON_ROOT, format!("table {name} is missing"));
    let bound = found.ok_or_else(|| vec![Diagnostic::from(missing())])?;
    let slots = resolve(&program.id_columns, &bound, wanted).map_err(|error| vec![error])?;
    Ok((bound, slots))
}
