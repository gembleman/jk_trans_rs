use super::pieces::{TopMask, before_top, gap, space, spaced_name, word};
use super::rules::parse_rule;
use super::{BLOCK_OPEN, RawItem, Reader, after_word, block_head, is_block_head};
use crate::cst::is_row_id;
use crate::grammar_base::Parsed;
use crate::unified::error::Result;
use crate::unified::hir::*;
use crate::unified::lexer::first_word;
use crate::unified::table_stmt_parse;
use jk_trans_rules_ir::reader::Phase;
use winnow::combinator::{eof, opt, preceded, terminated};
use winnow::prelude::*;
use winnow::token::{rest, take_till};

const ARROW: &str = "=>";
const SELECT_KEYWORD: &str = "select";
const PART_KEYWORD: &str = "part";
const LOG_KEYWORD: &str = "log";
const GATE_KEYWORD: &str = "gate";
const TABLE_EMPTY_BODY_MESSAGE: &str = "empty table body";
const TEXT_TABLE_HEAD_MESSAGE: &str =
    "a text table head is `table <name> select first log <kind> gate \"text\"… {` or `table <name> part select first {`";
const TEXT_ROW_HEAD_MESSAGE: &str = "a text table takes only `row <id>: pattern => result` lines";

pub(super) fn parse_table(item: &RawItem, phase: Phase) -> Result<TableDecl> {
    let head = table_stmt_parse::table_head(item, after_word(block_head(item), "table"), phase)?;
    if item.body.is_empty() {
        return item.fail_head(TABLE_EMPTY_BODY_MESSAGE);
    }
    let mut items = Vec::new();
    let mut reader = Reader::new(item.body.clone());
    while !reader.done() {
        items.push(parse_table_item(reader.read()?)?);
    }
    Ok(TableDecl {
        head: item.head_span(),
        line: item.line,
        name: head.name,
        name_span: head.name_span,
        shape_at: head.shape_at,
        shape: head.shape,
        flags: head.flags,
        policy: head.policy,
        items,
    })
}

struct TextTableHead<'a> {
    name: &'a str,
    part: bool,
    select: &'a str,
    log: &'a str,
    gate: &'a str,
}

fn keyed_word<'a>(keyword: &'static str) -> impl FnMut(&mut &'a str) -> Parsed<&'a str> {
    move |i| preceded((gap, keyword, space), terminated(word, gap)).parse_next(i)
}

fn text_table_head<'a>(i: &mut &'a str) -> Parsed<TextTableHead<'a>> {
    let name = preceded((gap, "table"), spaced_name).parse_next(i)?;
    let part = opt((PART_KEYWORD, space)).parse_next(i)?.is_some();
    let select = keyed_word(SELECT_KEYWORD).parse_next(i)?;
    let (log, gate) = if part {
        eof.parse_next(i)?;
        (&select[select.len()..], &select[select.len()..])
    } else {
        let log = keyed_word(LOG_KEYWORD).parse_next(i)?;
        let gate = preceded((GATE_KEYWORD, space), rest.map(str::trim)).parse_next(i)?;
        (log, gate)
    };
    Ok(TextTableHead { name, part, select, log, gate })
}

pub(super) fn parse_text_table(item: &RawItem) -> Result<TextTableDecl> {
    let Ok(head) = text_table_head.parse(block_head(item)) else {
        return Err(item.head_error(TEXT_TABLE_HEAD_MESSAGE));
    };
    let TextTableHead { name, part, select, log, gate } = head;
    item.require_declaration_name(name)?;
    let mut rows = Vec::new();
    let mut reader = Reader::new(item.body.clone());
    while !reader.done() {
        rows.push(parse_text_row(&reader.read()?)?);
    }
    let (name_span, select_span) = (item.file_range(name), item.file_range(select));
    let log_span = item.file_range(log);
    Ok(TextTableDecl {
        head: item.head_span(),
        line: item.line,
        name: name.to_string(),
        name_span,
        part,
        select: select.to_string(),
        select_span,
        log: log.to_string(),
        log_span,
        gate: item.source_text(gate),
        rows,
    })
}

fn text_row_head<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    let id = terminated(take_till(0.., ':'), (':', space));
    preceded((gap, "row", gap), (id.map(str::trim), rest)).parse_next(i)
}

fn text_row_body<'a>(top: &TopMask<'a>) -> impl FnMut(&mut &'a str) -> Parsed<(&'a str, &'a str)> {
    move |i| (terminated(before_top(top, ARROW), ARROW), rest)
        .map(|(pattern, result): (&str, &str)| (pattern.trim(), result.trim()))
        .parse_next(i)
}

fn parse_text_row(item: &RawItem) -> Result<TextRowDecl> {
    if first_word(&item.head) != "row" {
        return item.fail_head(TEXT_ROW_HEAD_MESSAGE);
    }
    let Some((id, tail)) = text_row_head.parse(&item.head).ok().filter(|(id, _)| is_row_id(id)) else {
        return item.fail_head(TEXT_ROW_HEAD_MESSAGE);
    };
    let top = item.top_mask(tail)?;
    let Ok((pattern, result)) = text_row_body(&top).parse(tail) else {
        return item.fail(tail, "a text row has no `=> result` (write `\"`·`(`·`)`·`{`·`}`·`[`·`]`·space inside `[...]` as `\\u{..}`)");
    };
    Ok(TextRowDecl {
        line: item.line,
        id: id.to_string(),
        id_span: item.file_range(id),
        pattern: item.source_text(pattern),
        result: item.source_text(result),
    })
}

fn parse_table_item(item: RawItem) -> Result<TableItem> {
    match first_word(&item.head) {
        "row" => {
            table_stmt_parse::row(&item, after_word(&item.head, "row")).map(TableItem::Row)
        }
        "rule" if is_block_head(&item.head) => Err(item.rule_block_error()),
        "rule" => parse_rule(&item, false).map(TableItem::Rule),
        "group" => parse_group(&item).map(TableItem::Group),
        other => item.fail(item.head_word(), format!("`{other}` cannot be placed inside a table")),
    }
}

fn parse_group(item: &RawItem) -> Result<GroupDecl> {
    let rest = after_word(block_head(item), "group");
    let closed = item.head.ends_with(BLOCK_OPEN);
    let head = table_stmt_parse::group_head(item, rest, closed)?;
    let mut rows = Vec::new();
    let mut reader = Reader::new(item.body.clone());
    while !reader.done() {
        let inner = reader.read()?;
        match first_word(&inner.head) {
            "row" => rows.push(table_stmt_parse::row(&inner, after_word(&inner.head, "row"))?),
            "group" => return inner.fail(inner.head_word(), "a group cannot be used inside a group"),
            other => return inner.fail(inner.head_word(), format!("only row is used inside a group: `{other}`")),
        }
    }
    Ok(GroupDecl { line: item.line, id: head.id, alternatives: head.alternatives, rows })
}
