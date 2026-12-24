use super::error::{Result, Span};
use super::hir::{Column, HeadFlags, PolicyDecl, RowDecl, ShapeDecl, ShapeRef, SpanText};
use super::lexer::{comma_parts, find_top, find_top_word, first_word, matching_close, split_top, top_mask};
use super::names::is_column_name;
use super::parser::pieces::spaced_name;
use super::parser::{RawItem, cut_word, parse_policy};
use crate::cst::is_row_id;
use jk_trans_rules_ir::generate_ir::ENTRY_KEYWORD;
use jk_trans_rules_ir::reader::Phase;
use jk_trans_rules_ir::table_ir::{ColumnRole, TableCaps};
use std::ops::Range;
use winnow::combinator::{preceded, terminated};
use winnow::error::ContextError;
use winnow::prelude::*;
use winnow::token::{literal, rest, take_till};
use winnow::ModalResult;

const SELECT_WORD: &str = "select";
const ARROW: &str = "=>";
const AFTER_CALL: &str = "after(";
const AFTER_FORM_MESSAGE: &str = "only `= after(key cell name)` is used";
const AFTER_ONCE_MESSAGE: &str = "`= after(…)` is written only once";
const SHAPE_FORM_MESSAGE: &str = "must have the form `shape name(column, …) [-> result type]`";
const SHAPE_NO_COLUMNS_MESSAGE: &str = "the shape has no `(column…)`";
const SHAPE_NO_CLOSE_MESSAGE: &str = "the shape has no closing `)`";
const SHAPE_TAIL_MESSAGE: &str = "only `-> result type` may follow the shape";
const SHAPE_RESULT_ARROW: &str = "->";
const SHAPE_RESULT_ONCE_MESSAGE: &str = "`-> result type` is written only once";
const NO_COLUMN_NAME_MESSAGE: &str = "missing column name (`[role] name: type`; a name is also required after the role word)";
const COLUMN_NAME_SHAPE_MESSAGE: &str = "a column name has the form `[a-z][a-z0-9_]*`";
const EMPTY_CELL_MESSAGE: &str = "an empty cell is not allowed (write `_` for an absent cell)";
const TABLE_HEAD_MESSAGE: &str = "must have the form `table name : shape [entry] [gaps] [marks] [select policy] { … }`";
const GAPS_MESSAGE: &str = "write `gaps` alone right after the shape: `table name : shape gaps select policy { … }`";
const MARKS_MESSAGE: &str = "write `marks` alone right after `gaps`: `table name : shape gaps marks select policy { … }`";
const ENTRY_MESSAGE: &str = "write `entry` alone right after the shape: `table name : shape entry { … }`";
const GROUP_HEAD_MESSAGE: &str = "a group head is `group <id>: column ; column … {` (id is a [A-Za-z0-9_.] word)";
const NAMED_CELL_MESSAGE: &str = "`name = value` is not allowed in a row cell (write `column ; column => result` in shape order, and `_` for an absent cell)";
pub(super) const NAMED_SHAPE_MESSAGE: &str =
    "the table head in `phase tables` is `table name : shape_name [gaps] [marks] select policy {` (columns are written in the `shape` declaration)";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ColumnList {
    Shape,
    Params,
}

pub(super) struct TableHead {
    pub name: String,
    pub name_span: Range<usize>,
    pub shape_at: Span,
    pub shape: ShapeRef,
    pub flags: HeadFlags,
    pub policy: Option<PolicyDecl>,
}

pub(super) struct GroupHead {
    pub id: SpanText,
    pub alternatives: Vec<Vec<SpanText>>,
}

struct ShapeText {
    head: String,
    columns: Vec<Column>,
    result: Option<SpanText>,
}

fn after_call<'a>(i: &mut &'a str) -> ModalResult<&'a str, ContextError> {
    preceded(literal(AFTER_CALL), terminated(take_till(0.., |c: char| c == ')'), literal(")"))).parse_next(i)
}

fn after_form(item: &RawItem, text: &str) -> Result<SpanText> {
    let mut input = text;
    let key = after_call
        .parse_next(&mut input)
        .map_err(|_| item.error_at(text, AFTER_FORM_MESSAGE))?;
    if input.trim_start().starts_with('=') {
        return item.fail(input.trim_start(), AFTER_ONCE_MESSAGE);
    }
    if !input.trim().is_empty() {
        return item.fail(input.trim(), AFTER_FORM_MESSAGE);
    }
    Ok(spanned(item, key.trim()))
}

fn column(item: &RawItem, text: &str, list: ColumnList) -> Result<Column> {
    let Some((head, tail)) = text.split_once(':') else {
        return item.fail(text, format!("a column has the form `[role] name: type`: {text}"));
    };
    let word = first_word(head);
    let after_word = head[word.len()..].trim();
    let role = ColumnRole::ALL
        .into_iter()
        .find(|role| role.keyword() == word)
        .filter(|_| list == ColumnList::Shape || !after_word.is_empty());
    let name = if role.is_some() { after_word } else { head.trim() };
    if name.is_empty() {
        let at = if role.is_some() { word } else { text };
        return item.fail(at, format!("{NO_COLUMN_NAME_MESSAGE}: {text}"));
    }
    if !is_column_name(name) {
        return item.fail(name, format!("{COLUMN_NAME_SHAPE_MESSAGE}: {name}"));
    }
    let mask = item.balanced(tail, top_mask(tail))?;
    let (ty, after) = match find_top(tail, &mask, " = ") {
        Some(at) => (tail[..at].trim(), Some(after_form(item, tail[at + 3..].trim())?)),
        None => (tail.trim(), None),
    };
    Ok(Column { role, name: spanned(item, name), ty: spanned(item, ty), after })
}

pub(super) fn columns(item: &RawItem, params: &str, list: ColumnList) -> Result<Vec<Column>> {
    item.listed(comma_parts(params))?.into_iter().map(|part| column(item, part, list)).collect()
}

fn shape_text(item: &RawItem, text: &str, list: ColumnList) -> Result<ShapeText> {
    let Some(open) = text.find('(') else {
        return item.fail(text, SHAPE_NO_COLUMNS_MESSAGE);
    };
    let Some(close) = matching_close(text, open) else {
        return item.fail(&text[open..], SHAPE_NO_CLOSE_MESSAGE);
    };
    let columns = columns(item, &text[open + 1..close], list)?;
    let tail = text[close + 1..].trim();
    let result = match tail.strip_prefix(SHAPE_RESULT_ARROW) {
        Some(result) => Some(shape_result(item, result.trim())?),
        None if tail.is_empty() => None,
        None => return item.fail(tail, format!("{SHAPE_TAIL_MESSAGE}: {tail}")),
    };
    Ok(ShapeText { head: text[..open].trim().to_string(), columns, result })
}

fn shape_result(item: &RawItem, text: &str) -> Result<SpanText> {
    if text.contains(SHAPE_RESULT_ARROW) {
        return item.fail(text, SHAPE_RESULT_ONCE_MESSAGE);
    }
    if text.contains(char::is_whitespace) {
        return item.fail(text, format!("{SHAPE_TAIL_MESSAGE}: {text}"));
    }
    Ok(spanned(item, text))
}

pub(super) fn shape_decl(item: &RawItem, rest: &str) -> Result<ShapeDecl> {
    let Some(open) = rest.find('(') else {
        return item.fail(rest, SHAPE_FORM_MESSAGE);
    };
    let name = rest[..open].trim();
    if name.is_empty() {
        return item.fail(rest, SHAPE_FORM_MESSAGE);
    }
    item.require_declaration_name(name)?;
    let parsed = shape_text(item, rest, ColumnList::Shape)?;
    let (head, line, name_span) = (item.head_span(), item.line, item.file_range(name));
    Ok(ShapeDecl { head, line, name: name.to_string(), name_span, columns: parsed.columns, result: parsed.result })
}

fn word_at<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    find_top_word(text, &top_mask(text).ok()?, word).map(|at| &text[at..at + word.len()])
}

fn cut_flag<'a>(item: &RawItem, text: &'a str, word: &str, message: &str) -> Result<(&'a str, Option<Span>)> {
    match item.balanced(text, cut_word(text, word))? {
        (before, Some("")) => Ok((before, word_at(text, word).map(|found| item.span_of(found)))),
        (_, Some(_)) => item.fail(word_at(text, word).unwrap_or(text), message),
        (before, None) => Ok((before, None)),
    }
}

fn shape_ref(item: &RawItem, shape_part: &str, phase: Phase) -> Result<ShapeRef> {
    if !shape_part.contains('(') {
        return Ok(ShapeRef::Named(shape_part.to_string()));
    }
    if phase == Phase::Tables {
        return item.fail(shape_part, NAMED_SHAPE_MESSAGE);
    }
    let parsed = shape_text(item, shape_part, ColumnList::Params)?;
    let (head, line) = (item.head_span(), item.line);
    let (name, name_span) = (String::new(), item.file_range(&shape_part[..0]));
    let shape = ShapeDecl { head, line, name, name_span, columns: parsed.columns, result: parsed.result };
    Ok(ShapeRef::Inline { head: parsed.head, shape })
}

fn table_name<'a>(i: &mut &'a str) -> ModalResult<(&'a str, &'a str), ContextError> {
    (spaced_name, preceded(':', rest)).parse_next(i)
}

fn group_line<'a>(i: &mut &'a str) -> ModalResult<(&'a str, &'a str), ContextError> {
    (terminated(take_till(0.., ':'), ':'), rest)
        .map(|(id, cells): (&str, &str)| (id.trim(), cells.trim()))
        .parse_next(i)
}

pub(super) fn table_head(item: &RawItem, rest: &str, phase: Phase) -> Result<TableHead> {
    let typed = table_name.parse(rest).ok().filter(|(name, _)| !name.is_empty());
    let Some((name, tail)) = typed else {
        return item.fail(rest, TABLE_HEAD_MESSAGE);
    };
    item.require_declaration_name(name)?;
    let (shape_part, policy_text) = item.balanced(tail, cut_word(tail, SELECT_WORD))?;
    let select = word_at(tail, SELECT_WORD).map(|found| item.span_of(found));
    let (shape_part, marks) = cut_flag(item, shape_part, TableCaps::MARKS_WORD, MARKS_MESSAGE)?;
    let (shape_part, gaps) = cut_flag(item, shape_part, TableCaps::GAPS_WORD, GAPS_MESSAGE)?;
    let (shape_part, entry) = cut_flag(item, shape_part, ENTRY_KEYWORD, ENTRY_MESSAGE)?;
    let shape_at = item.span_of(shape_part);
    let shape = shape_ref(item, shape_part, phase)?;
    let policy = policy_text.map(|text| policy_decl(item, text)).transpose()?;
    Ok(TableHead { name: name.to_string(), name_span: item.file_range(name), shape_at, shape, flags: HeadFlags { gaps, marks, entry, select }, policy })
}

fn policy_decl(item: &RawItem, text: &str) -> Result<PolicyDecl> {
    Ok(PolicyDecl { policy: parse_policy(item, text)?, text: spanned(item, text) })
}

fn wrap_starts(item: &RawItem, text: &str) -> Vec<usize> {
    text.match_indices('\n').map(|(at, _)| item.file_range(&text[at + 1..at + 1]).start).collect()
}

fn spanned(item: &RawItem, text: &str) -> SpanText {
    SpanText { text: text.to_string(), span: item.file_range(text), wrap_starts: wrap_starts(item, text) }
}

fn cell_texts<'a>(item: &RawItem, text: &'a str) -> Result<Vec<&'a str>> {
    let cells = item.balanced(text, split_top(text, &[';']))?;
    Ok(cells.into_iter().map(str::trim).collect())
}

fn spanned_cells(item: &RawItem, text: &str) -> Result<Vec<SpanText>> {
    Ok(cell_texts(item, text)?.into_iter().map(|cell| spanned(item, cell)).collect())
}

pub(super) fn group_head(item: &RawItem, rest: &str, closed: bool) -> Result<GroupHead> {
    let head = group_line.parse(rest).ok();
    let Some((id, cells)) = head.filter(|(id, cells)| closed && is_row_id(id) && !cells.is_empty()) else {
        return item.fail(rest, GROUP_HEAD_MESSAGE);
    };
    let alternatives = item.balanced(cells, split_top(cells, &['|']))?;
    let alternatives = alternatives.into_iter().map(|alt| spanned_cells(item, alt)).collect::<Result<_>>()?;
    Ok(GroupHead { id: spanned(item, id), alternatives })
}

fn is_named_cell(cell: &str) -> bool {
    let Some((name, _)) = cell.split_once(" = ") else {
        return false;
    };
    let name = name.trim();
    !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

pub(super) fn row(item: &RawItem, rest: &str) -> Result<RowDecl> {
    let (id, rest) = match rest.split_once(':') {
        Some((id, tail)) if is_row_id(id.trim()) && tail.starts_with(char::is_whitespace) => {
            (Some(spanned(item, id.trim())), tail.trim_start())
        }
        _ => (None, rest),
    };
    let mask = item.balanced(rest, top_mask(rest))?;
    let (cell_text, result) = match find_top(rest, &mask, ARROW) {
        Some(arrow) => (&rest[..arrow], Some(spanned(item, rest[arrow + ARROW.len()..].trim()))),
        None => (rest, None),
    };
    let cells = cell_texts(item, cell_text)?;
    if let Some(named) = cells.iter().find(|cell| is_named_cell(cell)) {
        return item.fail(named, format!("{NAMED_CELL_MESSAGE}: {named}"));
    }
    reject_empty_cells(item, &cells)?;
    let cells = cells.into_iter().map(|cell| spanned(item, cell)).collect();
    Ok(RowDecl { line: item.line, id, cells, result })
}

fn reject_empty_cells(item: &RawItem, cells: &[&str]) -> Result<()> {
    match cells.iter().find(|cell| cell.is_empty()) {
        Some(empty) if cells.len() > 1 => item.fail(empty, EMPTY_CELL_MESSAGE),
        _ => Ok(()),
    }
}
