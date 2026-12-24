use super::pieces::{before_outside, gap, head_name, space, spaced_name, up_to, word};
use super::{BLOCK_OPEN, CLASS_WORD, LIST_WORD, RawItem, block_head};
use crate::grammar_base::Parsed;
use crate::syntax::column;
use crate::unified::error::{Result, Span, UnifiedError};
use crate::unified::hir::*;
use crate::unified::lexer::{ListFault, first_word, name_list};
use crate::unified::pattern::parse_pattern;
use jk_trans_rules_ir::value_text::outside_quotes;
use winnow::combinator::{alt, eof, opt, peek, preceded, terminated};
use winnow::prelude::*;
use winnow::token::{rest, take_till, take_until};

const SELECT_KEYWORD: &str = "select";
const SENSE_CLASS_KEYWORD: &str = "sense";
const ARROW: &str = "=>";
const TYPE_ARROW: &str = "->";
const COMMENT_MARK: char = '#';
const CLASS_NO_PARENT_MESSAGE: &str = "no parent class name after `:`";
const CLASS_FORM_MESSAGE: &str = "class name [: parent, …] [sense] = word…";
const MAP_FORM_MESSAGE: &str = "must have the form `map name : KeyType -> ValueType { … }`";

struct NameListHead<'a> {
    keyword: &'a str,
    names: &'a str,
    select: Option<&'a str>,
}

fn select_mark(i: &mut &str) -> Parsed<()> {
    (space, SELECT_KEYWORD, peek(alt((space.void(), eof.void())))).void().parse_next(i)
}

fn name_list_head<'a>(rewrite: bool) -> impl FnMut(&mut &'a str) -> Parsed<NameListHead<'a>> {
    move |i| {
        let keyword = preceded(gap, word).parse_next(i)?;
        gap.parse_next(i)?;
        let names = if rewrite && keyword != "rust" {
            up_to(select_mark).parse_next(i)?
        } else {
            rest.parse_next(i)?
        };
        let select = opt(preceded((space, SELECT_KEYWORD), rest.map(str::trim))).parse_next(i)?;
        Ok(NameListHead { keyword, names: names.trim_end(), select })
    }
}

pub(super) fn parse_name_list(item: &RawItem, rewrite: bool) -> Result<NameList> {
    let raw = item.raw[0].as_str();
    let Ok(head) = name_list_head(rewrite).parse(raw.trim_end()) else {
        return item.fail_head(format!("unreadable name line: {}", raw.trim()));
    };
    let NameListHead { keyword, names, select } = head;
    let word = |piece: &str| Word { text: piece.to_string(), column: column(raw, piece) };
    if let Some(extra) = item.raw.get(1) {
        let indent = extra.len() - extra.trim_start().len();
        let span = Span { line: item.numbers[1], column: indent, len: first_word(extra).len().max(1) };
        let message = format!("a `{keyword}` line cannot have continuation lines (write names on one line): `{}`", first_word(extra));
        return Err(UnifiedError::at(span, message));
    }
    let empty_name = format!("a `{keyword}` line has an empty name (separate names with `,` and leave none empty)");
    let fail = |at: &str, message: String| {
        let span = Span { line: item.line, column: column(raw, at), len: at.len().max(1) };
        UnifiedError::at(span, message)
    };
    let listed = name_list(names).map_err(|fault| match fault {
        ListFault::EmptyPart(comma) => fail(comma, empty_name.clone()),
        ListFault::Repeated(_) | ListFault::Stray(_) => fail(fault.at(), fault.message()),
    })?;
    if listed.is_empty() {
        return Err(fail(names, empty_name));
    }
    let names = listed.into_iter().map(word).collect();
    Ok(NameList { line: item.line, keyword: word(keyword), names, select: select.map(word) })
}

struct NameValue<'a> {
    name: &'a str,
    value: &'a str,
}

struct NameValueHead<'a> {
    name: &'a str,
    value: Option<&'a str>,
    unread: &'a str,
}

fn name_value_head<'a>(
    keyword: &'static str,
) -> impl FnMut(&mut &'a str) -> Parsed<NameValueHead<'a>> {
    move |i| {
        preceded((gap, keyword), (spaced_name, opt(preceded('=', rest.map(str::trim))), rest))
            .map(|(name, value, unread)| NameValueHead { name, value, unread })
            .parse_next(i)
    }
}

fn name_and_value<'a>(item: &'a RawItem, keyword: &'static str) -> Result<NameValue<'a>> {
    let form = || format!("must have the form `{keyword} name = value`");
    let Ok(head) = name_value_head(keyword).parse(&item.head) else {
        return item.fail(item.head_word(), form());
    };
    let name = head.name;
    let Some(value) = head.value else {
        return item.fail(if head.unread.is_empty() { name } else { head.unread }, form());
    };
    if name.is_empty() {
        return item.fail(item.head_word(), format!("`{keyword}` has no name"));
    }
    item.require_declaration_name(name)?;
    Ok(NameValue { name, value })
}

fn reject_trailing_comment(item: &RawItem, values: &str) -> Result<()> {
    let comment = outside_quotes(values).find(|&(at, c)| {
        c == COMMENT_MARK && values[..at].chars().next_back().is_none_or(char::is_whitespace)
    });
    match comment {
        Some((at, _)) => Err(item.error_at(&values[at..], super::TRAILING_COMMENT_MESSAGE)),
        None => Ok(()),
    }
}

pub(super) fn parse_list(item: &RawItem) -> Result<ListDecl> {
    let NameValue { name, value } = name_and_value(item, LIST_WORD)?;
    reject_trailing_comment(item, value)?;
    Ok(ListDecl {
        head: item.head_span(),
        line: item.line,
        at: item.span_of(name),
        name: name.to_string(),
        values: item.source_text(value),
        span: item.span(),
        name_span: item.file_range(name),
        values_span: item.file_range(value),
    })
}

pub(super) fn parse_cond(item: &RawItem) -> Result<CondDecl> {
    let NameValue { name, value } = name_and_value(item, "cond")?;
    let test_span = item.file_range(value);
    let (span, name_span) = (item.span(), item.file_range(name));
    let (head, line, name, test) = (item.head_span(), item.line, name.to_string(), item.source_text(value));
    Ok(CondDecl { head, line, name, test, span, name_span, test_span })
}

pub(super) fn parse_pat(item: &RawItem) -> Result<PatDecl> {
    let NameValue { name, value } = name_and_value(item, "pat")?;
    let items = parse_pattern(value, &item.site(value))?;
    let name_span = item.file_range(name);
    Ok(PatDecl { head: item.head_span(), line: item.line, name: name.to_string(), items, span: item.span(), name_span })
}

struct ParentsPart<'a> {
    colon: &'a str,
    list: &'a str,
}

struct ClassHeader<'a> {
    name: &'a str,
    parents: Option<ParentsPart<'a>>,
    unread: &'a str,
    sense: bool,
}

struct ClassHead<'a> {
    header: ClassHeader<'a>,
    members: &'a str,
}

fn sense_mark(i: &mut &str) -> Parsed<()> {
    (space, SENSE_CLASS_KEYWORD, eof).void().parse_next(i)
}

fn class_parents_part<'a>(i: &mut &'a str) -> Parsed<ParentsPart<'a>> {
    preceded(gap, (":", up_to(sense_mark)))
        .map(|(colon, list): (&str, &str)| ParentsPart { colon, list: list.trim_end() })
        .parse_next(i)
}

fn class_header<'a>(i: &mut &'a str) -> Parsed<ClassHeader<'a>> {
    (head_name, opt(class_parents_part), up_to(sense_mark), opt(sense_mark))
        .map(|(name, parents, unread, sense)| {
            ClassHeader { name, parents, unread: unread.trim(), sense: sense.is_some() }
        })
        .parse_next(i)
}

fn class_head<'a>(i: &mut &'a str) -> Parsed<ClassHead<'a>> {
    let header = take_till(0.., '=').map(str::trim_end).and_then(class_header);
    preceded((gap, CLASS_WORD, gap), (terminated(header, '='), rest))
        .map(|(header, members)| ClassHead { header, members })
        .parse_next(i)
}

fn class_parents<'a>(item: &RawItem, header: &ClassHeader<'a>) -> Result<Vec<&'a str>> {
    if !header.unread.is_empty() {
        let message = format!("unreadable text in the class head: `{}` ({CLASS_FORM_MESSAGE})", header.unread);
        return item.fail(header.unread, message);
    }
    let Some(part) = &header.parents else {
        return Ok(Vec::new());
    };
    let parents = item.listed(name_list(part.list))?;
    if parents.is_empty() {
        return item.fail(part.colon, CLASS_NO_PARENT_MESSAGE);
    }
    Ok(parents)
}

pub(super) fn parse_class(item: &RawItem) -> Result<ClassDecl> {
    let Ok(ClassHead { header, members }) = class_head.parse(&item.head) else {
        return item.fail_head(format!("must have the form `{CLASS_FORM_MESSAGE}`"));
    };
    let parents = class_parents(item, &header)?;
    reject_trailing_comment(item, members)?;
    let (name, sense) = (header.name, header.sense);
    let at = item.span_of(name);
    let parents_at = parents.iter().map(|parent| item.span_of(parent)).collect();
    let parents = parents.into_iter().map(str::to_string).collect();
    let members = item.source_text(members);
    Ok(ClassDecl { head: item.head_span(), line: item.line, at, parents_at, name: name.to_string(), parents, members, sense })
}

struct MapHead<'a> {
    name: &'a str,
    types: Option<&'a str>,
    unread: &'a str,
}

fn map_head<'a>(i: &mut &'a str) -> Parsed<MapHead<'a>> {
    preceded((gap, "map"), (spaced_name, opt(preceded(':', rest)), rest))
        .map(|(name, types, unread)| MapHead { name, types, unread })
        .parse_next(i)
}

fn map_types<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    (terminated(take_until(0.., TYPE_ARROW), TYPE_ARROW), rest)
        .map(|(key, value): (&str, &str)| (key.trim(), value.trim()))
        .parse_next(i)
}

fn map_entry<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    (terminated(before_outside(ARROW), ARROW), rest)
        .map(|(keys, value): (&str, &str)| (keys.trim(), value.trim()))
        .parse_next(i)
}

pub(super) fn parse_map(item: &RawItem) -> Result<MapDecl> {
    let Ok(head) = map_head.parse(block_head(item)) else {
        return item.fail_head(MAP_FORM_MESSAGE);
    };
    let name = head.name;
    let Some(types) = head.types else {
        return item.fail(if head.unread.is_empty() { name } else { head.unread }, MAP_FORM_MESSAGE);
    };
    let Ok((key_type, value_type)) = map_types.parse(types) else {
        return item.fail(types.trim(), "`map` has no `KeyType -> ValueType`");
    };
    if !item.head.ends_with(BLOCK_OPEN) {
        return item.fail(value_type.lines().next().unwrap_or(value_type), MAP_FORM_MESSAGE);
    }
    let mut entries = Vec::new();
    let mut keys_at = Vec::new();
    let mut values_at = Vec::new();
    for line in &item.body {
        let Ok((keys, value)) = map_entry.parse(&line.text) else {
            return Err(UnifiedError::at(line.span(), "a map item has the form `key | key => value`"));
        };
        keys_at.push(line.span_of(keys));
        values_at.push(line.span_of(value));
        entries.push((keys.to_string(), value.to_string()));
    }
    Ok(MapDecl {
        head: item.head_span(),
        line: item.line,
        at: item.span_of(name),
        keys_at,
        values_at,
        key_type_at: item.span_of(key_type),
        value_type_at: item.span_of(value_type),
        name: name.to_string(),
        key_type: key_type.to_string(),
        value_type: value_type.to_string(),
        entries,
    })
}

fn fork_head<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    preceded((gap, "fork"), terminated(spaced_name, eof)).parse_next(i)
}

fn fork_entry<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    (terminated(take_till(0.., ':'), ':'), rest)
        .map(|(key, value): (&str, &str)| (key.trim(), value.trim()))
        .parse_next(i)
}

pub(super) fn parse_fork(item: &RawItem) -> Result<ForkDecl> {
    let name = fork_head.parse(block_head(item)).ok();
    let Some(name) = name.filter(|name| !name.is_empty() && item.head.ends_with(BLOCK_OPEN)) else {
        return item.fail_head("must have the form `fork name { cell: value … }`");
    };
    let mut fields = Vec::new();
    for line in &item.body {
        let Ok((key, value)) = fork_entry.parse(&line.text) else {
            return Err(UnifiedError::at(line.span(), "a fork item has the form `cell: value`"));
        };
        let (key_at, value_at) = (line.span_of(key), line.span_of(value));
        fields.push(ForkField { key: key.to_string(), value: value.to_string(), key_at, value_at });
    }
    Ok(ForkDecl { head: item.head_span(), line: item.line, at: item.span_of(name), name: name.to_string(), fields })
}
