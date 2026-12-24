use crate::table_rules::{FIXED_TAIL_CATEGORY_COLUMN, FIXED_TAIL_FORM_COLUMN};
use jk_trans_rules_ir::chain_ir::{Family, FamilyRow};
use jk_trans_rules_ir::generate_schema::{EnumKind, EnumValue};
use jk_trans_rules_ir::table_ir::{CellIR, CellShape, RowIR, TableIR};

fn enum_kind(table: &TableIR, column: usize) -> Option<EnumKind> {
    match table.columns.get(column)?.shape {
        CellShape::Enum(kind) => Some(kind),
        _ => None,
    }
}

fn admits(row: &RowIR, column: usize, value: EnumValue) -> bool {
    match row.cells.get(column) {
        Some(CellIR::Enum(values)) => values.contains(&value),
        _ => false,
    }
}

fn row_forms(row: &RowIR) -> Vec<&'static str> {
    match row.cells.get(FIXED_TAIL_FORM_COLUMN) {
        Some(CellIR::Enum(values)) => values.iter().map(|value| value.name()).collect(),
        _ => Vec::new(),
    }
}

fn forms_of_category(table: &TableIR, category: EnumValue) -> String {
    let forms: Vec<&str> = table
        .rows
        .iter()
        .filter(|row| admits(row, FIXED_TAIL_CATEGORY_COLUMN, category))
        .flat_map(row_forms)
        .collect();
    if forms.is_empty() { "none".to_owned() } else { forms.join(" ") }
}

fn family_table<'t, 'a>(tables: &'t [TableIR<'a>], table_id: &str) -> Result<&'t TableIR<'a>, String> {
    let table = tables.iter().find(|table| table.id == table_id).ok_or_else(|| format!("no table `{table_id}`"))?;
    if !table.is_fixed_tail() {
        return Err(format!("the result type of table `{table_id}` is not FixedTail"));
    }
    Ok(table)
}

fn check_columns(table: &TableIR, category: EnumValue, form: EnumValue) -> Result<(), String> {
    let found = (enum_kind(table, FIXED_TAIL_CATEGORY_COLUMN), enum_kind(table, FIXED_TAIL_FORM_COLUMN));
    if found == (Some(category.kind), Some(form.kind)) {
        return Ok(());
    }
    Err(format!("the columns of table `{}` are not {} {}", table.id, category.kind.name(), form.kind.name()))
}

pub fn resolve<F: Family>(tables: &[TableIR], category: EnumValue, form: EnumValue) -> Result<FamilyRow<F>, String> {
    let table = family_table(tables, F::FAMILY.table_id())?;
    check_columns(table, category, form)?;
    let (category_name, form_name) = (category.name(), form.name());
    let found = table
        .rows
        .iter()
        .position(|row| admits(row, FIXED_TAIL_CATEGORY_COLUMN, category) && admits(row, FIXED_TAIL_FORM_COLUMN, form));
    found.map(FamilyRow::new).ok_or_else(|| {
        let known = forms_of_category(table, category);
        format!("table {} has no row `{category_name} ; {form_name}` (rows of {category_name}: {known})", table.id)
    })
}
