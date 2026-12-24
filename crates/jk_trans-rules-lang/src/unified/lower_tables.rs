use jk_trans_rules_ir::key_mode::KeyMode;
use jk_trans_rules_ir::reader::Phase;
use jk_trans_rules_ir::table_ir::ColumnRole;

use super::error::{Result, UnifiedError, not_lowered};
use super::file_entries::reject_stable_module;
use super::hir::{
    Column, File, GroupDecl, Key, Policy, PolicyDecl, RowDecl, ShapeDecl, ShapeRef, SpanText, TableDecl,
    TableItem,
};
use super::admit::Admitted;
use super::admit_tables::{TablesItem, admit_tables};
use super::lower_common::SourceMap;
use super::lower_rewrite::check_extern_guard;
use super::table_stmt_parse::NAMED_SHAPE_MESSAGE;
use crate::table_parse::{
    BodyInput, CellInput, ColumnInput, GroupInput, PolicyInput, RowInput, SelectInput, ShapeInput, TableInput,
    WrappedLine,
};

const ENTRY_ON_LOOKUP_MESSAGE: &str = "`entry` is used only in a generate table head";
const MISSING_POLICY_MESSAGE: &str = "a table needs `select policy`";
const MISSING_RESULT_MESSAGE: &str = "a row has no ` => result`";
const EMPTY_ROW_MESSAGE: &str = "a row cell or result is empty";

pub struct GuardInput {
    pub name: String,
    pub line: usize,
    pub name_column: usize,
}

#[derive(Default)]
pub struct TableFile {
    pub guards: Vec<GuardInput>,
    pub shapes: Vec<ShapeInput>,
    pub tables: Vec<TableInput>,
}

fn legacy_type(ty: &str) -> String {
    ty.parse::<KeyMode>().map_or_else(|_| ty.to_string(), |mode| mode.name().to_string())
}

fn column_input(map: &SourceMap, column: &Column) -> ColumnInput {
    let after_key = column.after.as_ref().map(|key| cell_input(map, key));
    let shape = CellInput { text: legacy_type(&column.ty.text), ..cell_input(map, &column.ty) };
    ColumnInput {
        role: column.role.unwrap_or(ColumnRole::Choose),
        name: cell_input(map, &column.name),
        shape,
        after_key,
    }
}

fn key_policy(key: &Key) -> PolicyInput {
    match key {
        Key::Longest(slot) => PolicyInput::LongestTokens(slot.clone()),
        Key::Order => PolicyInput::GroupOrder,
        Key::Host(column) => PolicyInput::HostOrder(column.clone()),
        Key::Section(names) => PolicyInput::Sections(names.clone()),
    }
}

fn policy_inputs(policy: &Policy) -> Vec<PolicyInput> {
    match policy {
        Policy::First => vec![PolicyInput::FileOrder],
        Policy::Unique => vec![PolicyInput::Unique],
        Policy::Best(keys) => keys.iter().map(key_policy).chain([PolicyInput::FileOrder]).collect(),
    }
}

fn wrapped_lines(map: &SourceMap, cell: &SpanText) -> Vec<WrappedLine> {
    let breaks = cell.text.match_indices('\n').map(|(at, _)| at + 1);
    breaks
        .zip(&cell.wrap_starts)
        .map(|(text_at, &file_at)| {
            let (line, column) = map.position(file_at);
            WrappedLine { text_at, line, column }
        })
        .collect()
}

fn cell_input(map: &SourceMap, cell: &SpanText) -> CellInput {
    let (line, column) = map.position(cell.span.start);
    CellInput { text: cell.text.clone(), line, column, wrapped: wrapped_lines(map, cell) }
}

fn row_input(row: &RowDecl, map: &SourceMap) -> Result<RowInput> {
    let Some(id) = &row.id else {
        return Err(UnifiedError::at(map.line_span(row.line), "a row id is required (automatic ids come after L3)"));
    };
    let cells: Vec<CellInput> = row.cells.iter().map(|cell| cell_input(map, cell)).collect();
    let Some(result) = row.result.as_ref().filter(|result| !result.text.is_empty()) else {
        return Err(UnifiedError::at(map.line_span(row.line), MISSING_RESULT_MESSAGE));
    };
    if cells.iter().all(|cell| cell.text.is_empty()) && cells.len() <= 1 {
        return Err(UnifiedError::at(map.line_span(row.line), EMPTY_ROW_MESSAGE));
    }
    let id_column = map.position(id.span.start).1;
    let column = map.indent_of(row.line);
    let result = cell_input(map, result);
    Ok(RowInput { id: id.text.clone(), line: row.line, column, id_column, cells, result })
}

fn group_input(group: &GroupDecl, map: &SourceMap) -> std::result::Result<GroupInput, Vec<UnifiedError>> {
    let id_column = map.position(group.id.span.start).1;
    let alternatives: Vec<Vec<CellInput>> = group
        .alternatives
        .iter()
        .map(|cells| cells.iter().map(|cell| cell_input(map, cell)).collect())
        .collect();
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    for row in &group.rows {
        match row_input(row, map) {
            Ok(input) => rows.push(input),
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(GroupInput { id: group.id.text.clone(), line: group.line, id_column, alternatives, rows })
}

fn select_input(table: &TableDecl, map: &SourceMap) -> Result<SelectInput> {
    let Some(PolicyDecl { policy, text }) = &table.policy else {
        return Err(UnifiedError::at(table.head, MISSING_POLICY_MESSAGE));
    };
    Ok(SelectInput { text: cell_input(map, text), policies: policy_inputs(policy) })
}

fn shape_input(shape: &ShapeDecl, map: &SourceMap) -> ShapeInput {
    let columns = shape.columns.iter().map(|column| column_input(map, column)).collect();
    let result = shape.result.as_ref().map(|result| cell_input(map, result));
    let name_column = map.position(shape.name_span.start).1;
    ShapeInput { name: shape.name.clone(), line: shape.line, name_column, columns, result, used: false }
}

fn declared_shapes(items: &[TablesItem], map: &SourceMap, errors: &mut Vec<UnifiedError>) -> Vec<ShapeInput> {
    let mut shapes: Vec<ShapeInput> = Vec::new();
    for item in items {
        let TablesItem::Shape(shape) = item else { continue };
        if shapes.iter().any(|seen| seen.name == shape.name) {
            errors.push(UnifiedError::at(shape.head, format!("shape `{}` is declared twice in the same file", shape.name)));
        } else {
            shapes.push(shape_input(shape, map));
        }
    }
    shapes
}

fn table_input(table: &TableDecl, shapes: &[ShapeInput], map: &SourceMap) -> std::result::Result<TableInput, Vec<UnifiedError>> {
    if let Some(at) = table.flags.entry {
        return Err(vec![UnifiedError::at(at, ENTRY_ON_LOOKUP_MESSAGE)]);
    }
    let ShapeRef::Named(name) = &table.shape else {
        return Err(vec![UnifiedError::at(table.shape_at, NAMED_SHAPE_MESSAGE)]);
    };
    let Some(shape) = shapes.iter().position(|declared| declared.name == *name) else {
        return Err(vec![UnifiedError::at(table.shape_at, format!("no shape `{name}`"))]);
    };
    let mut errors = Vec::new();
    let select = match select_input(table, map) {
        Ok(select) => Some(select),
        Err(error) => {
            errors.push(error);
            None
        }
    };
    let mut body = Vec::new();
    for item in &table.items {
        match item {
            TableItem::Row(row) => match row_input(row, map) {
                Ok(input) => body.push(BodyInput::Row(input)),
                Err(error) => errors.push(error),
            },
            TableItem::Group(group) => match group_input(group, map) {
                Ok(input) => body.push(BodyInput::Group(input)),
                Err(mut found) => errors.append(&mut found),
            },
            TableItem::Rule(rule) => errors.push(not_lowered(rule.head, "rule inside tables")),
        }
    }
    let Some(select) = select.filter(|_| errors.is_empty()) else { return Err(errors) };
    let indent = map.indent_of(table.line);
    let name_column = map.position(table.name_span.start).1;
    let caps = table.flags.caps();
    Ok(TableInput { name: table.name.clone(), shape, line: table.line, column: indent, name_column, caps, select, body })
}

pub fn lower_tables_file(source: &str, file: &File) -> std::result::Result<TableFile, Vec<UnifiedError>> {
    let map = SourceMap::new(source);
    let Admitted { items, mut errors } = admit_tables(file);
    let shapes = declared_shapes(&items, &map, &mut errors);
    let mut lowered = TableFile { guards: Vec::new(), shapes, tables: Vec::new() };
    for item in items {
        match item {
            TablesItem::Shape(_) => {}
            TablesItem::Table(table) => match table_input(table, &lowered.shapes, &map) {
                Ok(input) => {
                    lowered.shapes[input.shape].used = true;
                    lowered.tables.push(input);
                }
                Err(mut found) => errors.append(&mut found),
            },
            TablesItem::Extern(decl) => match check_extern_guard(decl, Phase::Tables.name()) {
                Ok(()) => {
                    let (name, name_column) = (decl.name.clone(), decl.at.column);
                    lowered.guards.push(GuardInput { name, line: decl.line, name_column });
                }
                Err(error) => errors.push(error),
            },
            TablesItem::Module(decl) => errors.extend(reject_stable_module(decl).err()),
        }
    }
    if errors.is_empty() { Ok(lowered) } else { Err(errors) }
}
