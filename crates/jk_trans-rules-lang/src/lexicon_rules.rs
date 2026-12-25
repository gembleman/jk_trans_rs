use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;

use jk_trans_rules_ir::class_ir::ClassProgram;
use jk_trans_rules_ir::key_mode::KeyMode;
use jk_trans_rules_ir::lexicon_rules::{
    GlossRole, GlossRoleRow, LexiconRules, ParadigmRow, ParadigmSupplementRow,
};
use jk_trans_rules_ir::lexicon_table::LexiconTable;
use jk_trans_rules_ir::paradigm_class::ParadigmClass;
use jk_trans_rules_ir::store::{Bump, Store};
use jk_trans_rules_ir::table_ir::{CellIR, ColumnIR, Realization, ResultIR, RowIR, TableIR};

use crate::cell_parse::Lists;
use crate::diag::IdColumns;
use crate::diag::{self, Diagnostic};
use crate::sources::SourceTree;
use crate::syntax::SyntaxError;
use crate::table_emit::bake_results;
use crate::table_rules::{self, TableProgram};
use crate::uses::Registry;
use jk_trans_rules_ir::reader::Reader;

pub use admission::admit;

const LEXICON_ROOT: &str = Reader::Lexicon.root();

pub const PARADIGM_ROWS_CONST: &str = "PARADIGM_ROWS";
pub const PARADIGM_SUPPLEMENT_ROWS_CONST: &str = "PARADIGM_SUPPLEMENT_ROWS";
pub const GLOSS_ROLE_ROWS_CONST: &str = "GLOSS_ROLE_ROWS";
pub const COLLOCATION_ROWS_CONST: &str = "COLLOCATION_ROWS";
pub const DERIVED_COLLOCATION_ROWS_CONST: &str = "DERIVED_COLLOCATION_ROWS";
pub const COMPOUND_ROWS_CONST: &str = "COMPOUND_ROWS";
pub const CLASS_COST_ROWS_CONST: &str = "CLASS_COST_ROWS";
const PARADIGM_SUPPLEMENT_COLUMNS: [ColumnIR<'static>; 2] =
    [columns::key("stem", KeyMode::LastWord), columns::key("usage", KeyMode::Whole)];
const GLOSS_ROLE_COLUMNS: [ColumnIR<'static>; 2] =
    [columns::key("form", KeyMode::Whole), columns::key("tag", KeyMode::Whole)];

pub fn is_korean_form_table(id: &str) -> bool {
    id == LexiconTable::GlossRole.name()
}

pub fn is_membership_table(id: &str) -> bool {
    use LexiconTable::{ClassCost, ParadigmLastWord, ParadigmSuffix, ParadigmWhole};
    matches!(LexiconTable::from_name(id), Some(ClassCost | ParadigmSuffix | ParadigmWhole | ParadigmLastWord))
}

fn surface(cell: CellIR<'_>) -> Result<&[&str], String> {
    match cell {
        CellIR::Surface(texts) => Ok(texts),
        _ => Err("a key cell is quoted text".to_string()),
    }
}

fn word(result: ResultIR<'_>) -> Result<&str, String> {
    match result {
        ResultIR::Realization(Realization::Word(text)) => Ok(text),
        _ => Err("result is Word(\"text\")".to_string()),
    }
}

fn table_error(ids: &IdColumns, table: &TableIR<'_>, message: String) -> Diagnostic {
    let origin = table.origin;
    SyntaxError::new(origin.file, origin.line as usize, ids.span(origin, table.id.len()), message).into()
}

fn row_error(ids: &IdColumns, table: LexiconTable, row: &RowIR<'_>, detail: &str) -> Diagnostic {
    let origin = row.origin;
    let message = format!("table {}, row {}: {detail}", table.name(), row.id);
    SyntaxError::new(origin.file, origin.line as usize, ids.span(origin, row.id.len()), message).into()
}

fn each_row<'s>(
    ids: &IdColumns,
    table: LexiconTable,
    rows: &'s [RowIR<'s>],
    mut lower_row: impl FnMut(&'s RowIR<'s>) -> Result<(), String>,
) -> Result<(), Vec<Diagnostic>> {
    let failed = |row: &'s RowIR<'s>| lower_row(row).err().map(|detail| row_error(ids, table, row, &detail));
    let errors: Vec<Diagnostic> = rows.iter().filter_map(failed).collect();
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

struct KeyClaims<'s, K> {
    first_rows: HashMap<K, &'s str>,
}

impl<'s, K: Copy + Debug + Eq + Hash> KeyClaims<'s, K> {
    fn new() -> Self {
        KeyClaims { first_rows: HashMap::new() }
    }

    fn claim(&mut self, row: &'s str, key: K) -> Result<(), String> {
        match self.first_rows.insert(key, row) {
            Some(first) => Err(format!("key duplicates an earlier row (earlier row {first}): {key:?}")),
            None => Ok(()),
        }
    }
}

fn paradigm_class(row: &RowIR<'_>) -> Result<ParadigmClass, String> {
    let name = word(row.result)?;
    ParadigmClass::from_name(name).ok_or_else(|| {
        let known = ParadigmClass::names().join(" ");
        format!("unknown paradigm class value: {name} (possible: {known})")
    })
}

fn lower_paradigm<'s>(
    program: &TableProgram<'s>,
    table: LexiconTable,
    mode: KeyMode,
    rules: &mut LexiconRules<'s>,
) -> Result<(), Vec<Diagnostic>> {
    let (bound, [stem_column]) = columns::bind(program, table, [columns::key("stem", mode)])?;
    let mut claims = KeyClaims::new();
    each_row(&program.id_columns, table, bound.rows, |row| {
        let class = paradigm_class(row)?;
        for &stem in surface(row.cells[stem_column])? {
            claims.claim(row.id, (stem, class.name()))?;
            rules.paradigm.push(ParadigmRow { stem, mode, class });
        }
        Ok(())
    })
}

fn lower_paradigm_supplements<'s>(
    program: &TableProgram<'s>,
    table: LexiconTable,
    rules: &mut LexiconRules<'s>,
) -> Result<(), Vec<Diagnostic>> {
    let (bound, [stem_column, usage_column]) = columns::bind(program, table, PARADIGM_SUPPLEMENT_COLUMNS)?;
    let mut claims = KeyClaims::new();
    each_row(&program.id_columns, table, bound.rows, |row| {
        let text = word(row.result)?;
        for &stem in surface(row.cells[stem_column])? {
            for &usage in surface(row.cells[usage_column])? {
                claims.claim(row.id, (stem, usage))?;
                rules.paradigm_supplements.push(ParadigmSupplementRow { stem, usage, text });
            }
        }
        Ok(())
    })
}

fn gloss_role(row: &RowIR<'_>) -> Result<GlossRole, String> {
    let name = word(row.result)?;
    GlossRole::from_name(name).ok_or_else(|| {
        let known = GlossRole::names().join(" ");
        format!("unknown role value: {name} (possible: {known})")
    })
}

fn lower_gloss_roles<'s>(
    program: &TableProgram<'s>,
    table: LexiconTable,
    rules: &mut LexiconRules<'s>,
) -> Result<(), Vec<Diagnostic>> {
    let (bound, [form_column, tag_column]) = columns::bind(program, table, GLOSS_ROLE_COLUMNS)?;
    let mut claims = KeyClaims::new();
    each_row(&program.id_columns, table, bound.rows, |row| {
        let role = gloss_role(row)?;
        for &form in surface(row.cells[form_column])? {
            for &tag in surface(row.cells[tag_column])? {
                claims.claim(row.id, (form, tag))?;
                rules.gloss_roles.push(GlossRoleRow { form, tag, role });
            }
        }
        Ok(())
    })
}

fn lower_table<'s>(
    program: &TableProgram<'s>,
    table: LexiconTable,
    rules: &mut LexiconRules<'s>,
) -> Result<(), Vec<Diagnostic>> {
    match table {
        LexiconTable::ParadigmSuffix => lower_paradigm(program, table, KeyMode::Suffix, rules),
        LexiconTable::ParadigmWhole => lower_paradigm(program, table, KeyMode::Whole, rules),
        LexiconTable::ParadigmLastWord => lower_paradigm(program, table, KeyMode::LastWord, rules),
        LexiconTable::ParadigmSupplement => lower_paradigm_supplements(program, table, rules),
        LexiconTable::GlossRole => lower_gloss_roles(program, table, rules),
        LexiconTable::CollocationDerived => {
            bake::lower_collocations(program, table, &mut rules.derived_collocations)
        }
        LexiconTable::Collocation => bake::lower_collocations(program, table, &mut rules.collocations),
        LexiconTable::Compound => bake::lower_compounds(program, table, rules),
        LexiconTable::ClassCost => bake::lower_class_costs(program, table, rules),
    }
}

pub fn lower<'s>(program: &TableProgram<'s>) -> Result<LexiconRules<'s>, Vec<Diagnostic>> {
    let mut rules = LexiconRules::default();
    let errors: Vec<Diagnostic> = LexiconTable::ALL
        .into_iter()
        .filter_map(|table| lower_table(program, table, &mut rules).err())
        .flatten()
        .collect();
    if errors.is_empty() { Ok(rules) } else { Err(errors) }
}

pub fn load<'s>(
    store: Store<'s>,
    tree: &SourceTree<'_>,
    classes: &ClassProgram,
) -> Result<TableProgram<'s>, Vec<Diagnostic>> {
    let lists = Lists::from_parts(HashMap::new(), HashMap::new(), HashMap::new(), classes.names());
    let loaded = table_rules::load(store, Reader::Lexicon, tree, &lists, &Registry::default());
    let program = loaded.map_err(|errors| diag::all_of(errors.0))?;
    admit(&program)?;
    Ok(program)
}

pub fn checked_source(
    tree: &SourceTree<'_>,
    classes: &ClassProgram,
) -> Result<LexiconSources, Vec<Diagnostic>> {
    let bump = Bump::new();
    let program = load(Store::new(&bump), tree, classes)?;
    lower(&program).map(|rules| LexiconSources::of(&rules))
}

fn rows_source<T>(name: &str, type_name: &str, rows: &[T], row_source: impl Fn(&T) -> String) -> String {
    let mut out = format!("pub const {name}: &[{type_name}<'static>] = &[\n");
    for row in rows {
        out.push_str(&format!("    {},\n", row_source(row)));
    }
    out.push_str("];\n");
    out
}

#[derive(Default)]
pub struct LexiconSources {
    pub lexicon: String,
    pub collocations: String,
}

impl LexiconSources {
    fn of(rules: &LexiconRules) -> Self {
        Self { lexicon: rust_source(rules), collocations: collocations_source(rules) }
    }
}

fn collocations_source(rules: &LexiconRules) -> String {
    let mut out = String::from("use jk_trans_rules_ir::lexicon_rules::CollocationRow;\n\n");
    out.push_str(&rows_source(
        DERIVED_COLLOCATION_ROWS_CONST,
        "CollocationRow",
        &rules.derived_collocations,
        bake_results::collocation_row,
    ));
    out.push('\n');
    out.push_str(&rows_source(COLLOCATION_ROWS_CONST, "CollocationRow", &rules.collocations, bake_results::collocation_row));
    out
}

fn rust_source(rules: &LexiconRules) -> String {
    let mut out = String::from(
        "use jk_trans_rules_ir::key_mode::KeyMode;\nuse jk_trans_rules_ir::lexicon_rules::{\n    ClassCostRow, CompoundRow, GlossRole, GlossRoleRow, ParadigmRow,\n    ParadigmSupplementRow,\n};\nuse jk_trans_rules_ir::paradigm_class::ParadigmClass;\n\n",
    );
    out.push_str(&rows_source(PARADIGM_ROWS_CONST, "ParadigmRow", &rules.paradigm, |row| {
        format!("ParadigmRow {{ stem: {:?}, mode: KeyMode::{:?}, class: ParadigmClass::{:?} }}", row.stem, row.mode, row.class)
    }));
    out.push('\n');
    out.push_str(&rows_source(
        PARADIGM_SUPPLEMENT_ROWS_CONST,
        "ParadigmSupplementRow",
        &rules.paradigm_supplements,
        |row| {
            format!(
                "ParadigmSupplementRow {{ stem: {:?}, usage: {:?}, text: {:?} }}",
                row.stem, row.usage, row.text
            )
        },
    ));
    out.push('\n');
    out.push_str(&rows_source(GLOSS_ROLE_ROWS_CONST, "GlossRoleRow", &rules.gloss_roles, |row| {
        format!(
            "GlossRoleRow {{ form: {:?}, tag: {:?}, role: GlossRole::{:?} }}",
            row.form, row.tag, row.role
        )
    }));
    out.push('\n');
    out.push_str(&rows_source(COMPOUND_ROWS_CONST, "CompoundRow", &rules.compounds, bake_results::compound_row));
    out.push('\n');
    out.push_str(&rows_source(CLASS_COST_ROWS_CONST, "ClassCostRow", &rules.class_costs, bake_results::class_cost_row));
    out
}

mod admission;
mod bake;
mod columns;
