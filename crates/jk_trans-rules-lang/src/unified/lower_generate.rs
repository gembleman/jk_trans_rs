use crate::census;
use super::error::{Result, Span, UnifiedError, not_lowered};
use super::lower_common::SourceMap;
use super::file_entries::{SourceLines, reject_stable_module};
use super::hir::{
    Arm, Clause, Column, File, PatBody, PatItem, Quant, RuleDecl, ShapeDecl, ShapeRef, SpanText, TableDecl, TableItem,
};
use super::admit::Admitted;
use super::admit_generate::{GenerateItem, admit_generate};
use crate::generate_parse::{FrameInput, LineStarts, RowId, RowInput, TableInput, name_list};
use jk_trans_rules_ir::generate_ir::{Context, Returns};
use jk_trans_rules_ir::generate_schema::{BOOL_TYPE, EnumKind, FRAME_TYPE, FRAMES_TYPE, ParamKind, TEXT_TYPE};
use std::rc::Rc;

const GAPS_ON_GENERATE_MESSAGE: &str = "`gaps` is used only in a lookup table head (not in a generate table head)";
const MARKS_ON_GENERATE_MESSAGE: &str = "`marks` is used only in a lookup table head (not in a generate table head)";
const SELECT_ON_GENERATE_MESSAGE: &str = "`select policy` is used only in a lookup table head (a generate table takes the first match in row order)";
const FRAME_ITEM_SUFFIX_MESSAGE: &str = "a generate pattern item cannot use a repeat (`?`·`*`·`+`) or `{action}` (an item is read once)";
const PARAM_SUFFIX_MESSAGE: &str = "a generate table argument cannot use a role or `after` (only `name: type` is read)";

fn arm_clause(map: &SourceMap, arm: &Arm, group: Span) -> Result<Clause> {
    if let (None, [item]) = (&arm.label, arm.items.as_slice())
        && let PatItem { name: None, anchor: false, body: PatBody::Test(test), action: None, .. } = item
        && item.quant == Quant::ONE
    {
        return Ok(Clause { text: test.clone(), origin: item.body_origin.clone() });
    }
    let at = arm.items.first().map_or(group, |item| map.item_span(item));
    Err(not_lowered(at, "a generate group arm that is not a single `[…]` item"))
}

fn frame_inputs(map: &SourceMap, rule: &RuleDecl) -> Result<Vec<FrameInput>> {
    let mut frames = Vec::new();
    for item in &rule.pattern {
        let at = map.item_span(item);
        if item.quant != Quant::ONE || item.action.is_some() {
            return Err(UnifiedError::at(at, FRAME_ITEM_SUFFIX_MESSAGE));
        }
        match (&item.name, &item.body) {
            (None, PatBody::Head { head, body }) if !item.anchor => {
                let alts = vec![Clause { text: body.clone(), origin: item.body_origin.clone() }];
                frames.push(FrameInput { param: head.clone(), alts });
            }
            (None, PatBody::HeadGroup { head, arms }) if !item.anchor => {
                let alts = arms.iter().map(|arm| arm_clause(map, arm, at)).collect::<Result<Vec<_>>>()?;
                if alts.len() < 2 {
                    return Err(UnifiedError::at(at, "parentheses are used only when there are two or more alternatives joined with `|`"));
                }
                frames.push(FrameInput { param: head.clone(), alts });
            }
            _ => return Err(not_lowered(at, "a generate pattern item that is not `target[…]`")),
        }
    }
    Ok(frames)
}

fn row_id(rule: &RuleDecl) -> Result<RowId> {
    RowId::parse(&rule.name).map_err(|message| UnifiedError::at(rule.at, message))
}

fn param_kind(at: Span, type_name: &str) -> Result<ParamKind> {
    ParamKind::from_name(type_name).ok_or_else(|| {
        let known = name_list(EnumKind::ALL.iter().map(|kind| kind.name()));
        UnifiedError::at(
            at,
            format!("unknown argument type `{type_name}`; allowed types: {FRAMES_TYPE}, {FRAME_TYPE}, {BOOL_TYPE}, {TEXT_TYPE}, {known}"),
        )
    })
}

fn table_kind(at: Span, keyword: &str) -> Result<Context> {
    Context::ALL.into_iter().find(|context| context.keyword() == keyword).ok_or_else(|| {
        let known = name_list(Context::ALL.iter().map(|context| context.keyword()));
        UnifiedError::at(at, format!("unknown table kind `{keyword}`; allowed kinds: {known}"))
    })
}

fn param_of(map: &SourceMap, column: &Column) -> Result<(String, ParamKind)> {
    if column.role.is_some() || column.after.is_some() {
        return Err(UnifiedError::at(map.span(&column.name.span), format!("`{}`: {PARAM_SUFFIX_MESSAGE}", column.name.text)));
    }
    Ok((column.name.text.clone(), param_kind(map.span(&column.ty.span), &column.ty.text)?))
}

fn declared_shape(
    map: &SourceMap,
    kind: Context,
    shape: &ShapeDecl,
    result: &SpanText,
) -> Result<(Vec<(String, ParamKind)>, Returns)> {
    let params = shape.columns.iter().map(|column| param_of(map, column)).collect::<Result<Vec<_>>>()?;
    let wanted = kind.returns();
    let written = &result.text;
    let result = Returns::ALL.into_iter().find(|returns| returns.keyword() == written).ok_or_else(|| {
        UnifiedError::at(
            map.span(&result.span),
            format!("the return type of a {} table is {} (now `{written}`)", kind.keyword(), wanted.keyword()),
        )
    })?;
    Ok((params, result))
}

fn row_input(map: &SourceMap, rule: &RuleDecl, source: &SourceLines) -> Result<RowInput> {
    if rule.require.is_some() || !rule.attrs.is_empty() {
        return Err(not_lowered(rule.head, "require·ops of a generate rule"));
    }
    let id = row_id(rule)?;
    let _reading = census::reading("generate", "");
    Ok(RowInput {
        id,
        line: rule.line,
        column: source.column_of(rule.line),
        id_column: rule.at.column,
        frames: frame_inputs(map, rule)?,
        guard: rule.guard.clone(),
        clauses: rule.actions.clone(),
    })
}

fn lookup_only_head_flags(table: &TableDecl) -> Vec<UnifiedError> {
    let flags = [
        (table.flags.gaps, GAPS_ON_GENERATE_MESSAGE),
        (table.flags.marks, MARKS_ON_GENERATE_MESSAGE),
        (table.flags.select, SELECT_ON_GENERATE_MESSAGE),
    ];
    flags.into_iter().filter_map(|(at, message)| Some(UnifiedError::at(at?, message))).collect()
}

fn table_input(
    map: &SourceMap,
    table: &TableDecl,
    source: &SourceLines,
    starts: &Rc<LineStarts>,
) -> std::result::Result<TableInput, Vec<UnifiedError>> {
    let ShapeRef::Inline { head, shape } = &table.shape else {
        return Err(vec![not_lowered(table.shape_at, "named shape of a generate table")]);
    };
    let Some(result) = &shape.result else {
        return Err(vec![UnifiedError::at(table.shape_at, "a generate table has no `-> result type`")]);
    };
    let kind = match table_kind(table.shape_at, head) {
        Ok(kind) => kind,
        Err(error) => return Err(vec![error]),
    };
    let mut errors = lookup_only_head_flags(table);
    let mut rows = Vec::new();
    for item in &table.items {
        match item {
            TableItem::Rule(rule) => match row_input(map, rule, source) {
                Ok(row) => rows.push(row),
                Err(error) => errors.push(error),
            },
            TableItem::Row(row) => errors.push(not_lowered(map.line_span(row.line), "row of a generate table")),
            TableItem::Group(group) => errors.push(not_lowered(map.line_span(group.line), "group of a generate table")),
        }
    }
    let (params, result) = match declared_shape(map, kind, shape, result) {
        Ok(declared) => declared,
        Err(error) => {
            errors.push(error);
            return Err(errors);
        }
    };
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(TableInput {
        name: table.name.clone(),
        line: table.line,
        column: source.column_of(table.line),
        name_column: map.position(table.name_span.start).1,
        kind,
        params,
        result,
        entry: table.flags.entry.is_some(),
        starts: Rc::clone(starts),
        rows,
    })
}

pub fn lower_generate_file(source: &str, file: &File) -> std::result::Result<Vec<TableInput>, Vec<UnifiedError>> {
    let lines = SourceLines::new(source);
    let map = SourceMap::new(source);
    let starts = LineStarts::of(source);
    let Admitted { items, mut errors } = admit_generate(file);
    let mut entries = Vec::new();
    for item in items {
        match item {
            GenerateItem::Table(table) => match table_input(&map, table, &lines, &starts) {
                Ok(input) => entries.push(input),
                Err(mut found) => errors.append(&mut found),
            },
            GenerateItem::Module(decl) => errors.extend(reject_stable_module(decl).err()),
        }
    }
    if errors.is_empty() { Ok(entries) } else { Err(errors) }
}
