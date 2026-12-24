use super::error::{Result, Span, UnifiedError};
use crate::grammar_base::Parsed;
use crate::syntax::{SyntaxError, column, word_rest};
use crate::uses::{self, USE_WORD, UseDecl};
use super::chain_body::parse_chain_body;
use super::hir::*;
use super::names::is_declaration_name;
use super::lexer::{
    LineStart, ListFault, RunningDepth, STRAY_CLOSER_MESSAGE, SrcLine, StrayCloser, brace_delta,
    find_top_word, first_word, split_lines, top_mask,
};
use super::pattern::PatternSite;
use super::table_stmt_parse;
use jk_trans_rules_ir::reader::Phase;
use jk_trans_rules_ir::value_text::{outside_quotes, unclosed_quote};
use std::ops::Range;
use winnow::combinator::{delimited, eof, preceded};
use winnow::prelude::*;
use winnow::token::{rest, take_till};

mod facts;
pub(super) mod pieces;
mod rules;
mod tables;
mod values;

use pieces::TopMask;

use facts::{parse_extern, parse_fact, parse_scan};
use pieces::{gap, space, spaced_name};
pub(super) use rules::parse_policy;
use rules::{parse_guards, parse_rule};
use tables::{parse_table, parse_text_table};
use values::{parse_class, parse_cond, parse_fork, parse_list, parse_map, parse_name_list, parse_pat};

const BYTE_ORDER_MARK: char = '\u{feff}';
const BYTE_ORDER_MARK_MESSAGE: &str = "the file starts with a BOM (U+FEFF): save it without a BOM";
const BLOCK_WORDS: [&str; 8] =
    ["table", "map", "fork", "factset", "group", "rule", "rewrite", "guards"];
pub(super) const JOIN_WORD: &str = "join";
const CHAIN_BLOCK_WORD: &str = "rule";
const LIST_WORD: &str = "list";
const CLASS_WORD: &str = "class";
const VALUE_LIST_WORDS: [&str; 2] = [LIST_WORD, CLASS_WORD];
const FACTSET_RETIRED_MESSAGE: &str = "factset is retired (write a separate `fact` for each member)";
const BLOCK_OPEN: char = '{';
const BLOCK_CLOSE: &str = "}";
const BLOCK_QUOTE_MESSAGE: &str = "unclosed quote in a block head line";
const BLOCK_BRACE_MESSAGE: &str = "unbalanced `{` in a block head line (only the single opening `{` at the end of the line may remain)";
const COMMENT_MARK: char = '#';
const LATE_USE_MESSAGE: &str =
    "`use` goes only right after the `phase` line (comments may be between), before other items";
const TRAILING_COMMENT_MESSAGE: &str = "trailing comments are not used (write a comment on its own line)";
const RULE_BLOCK_MESSAGE: &str =
    "the only `{` block head is `rule <ID> {` of a chain stage (old `rule name {`·`rewrite name {` blocks are not read)";

pub(super) struct RawItem {
    pub(super) line: usize,
    head: String,
    body: Vec<SrcLine>,
    raw: Vec<String>,
    numbers: Vec<usize>,
    starts: Vec<LineStart>,
    depth: RunningDepth,
}

impl RawItem {
    fn starting(first: &SrcLine) -> Self {
        RawItem {
            line: first.no,
            head: first.text.clone(),
            body: Vec::new(),
            raw: vec![first.raw.clone()],
            numbers: vec![first.no],
            starts: vec![LineStart { head_at: 0, file_at: first.at }],
            depth: RunningDepth::default(),
        }
    }

    fn join(&mut self, next: SrcLine) {
        self.starts.push(LineStart { head_at: self.head.len() + 1, file_at: next.at });
        self.head.push('\n');
        self.head.push_str(&next.text);
        self.raw.push(next.raw);
        self.numbers.push(next.no);
    }

    fn is_open(&mut self, word: &str) -> bool {
        self.depth.read_on(&self.head);
        (!VALUE_LIST_WORDS.contains(&word) && self.depth.paren > 0) || (word == USE_WORD && self.depth.brace > 0)
    }

    fn file_offset(&self, head_offset: usize) -> usize {
        let line = self.starts.partition_point(|start| start.head_at <= head_offset);
        let start = self.starts[line.saturating_sub(1)];
        start.file_at + head_offset - start.head_at
    }

    fn head_offset(&self, part: &str) -> usize {
        let head = self.head.as_bytes().as_ptr_range();
        let inside = head.start <= part.as_ptr() && part.as_ptr().wrapping_add(part.len()) <= head.end;
        assert!(inside, "head_offset: part is not a slice of the item head");
        part.as_ptr() as usize - self.head.as_ptr() as usize
    }

    fn clause(&self, part: &str) -> Clause {
        let at = self.head_offset(part);
        let origin = TextOrigin::mapped(part, at, &|offset| self.file_offset(offset));
        Clause { text: part.to_string(), origin }
    }

    pub(super) fn file_range(&self, part: &str) -> Range<usize> {
        let at = self.head_offset(part);
        self.file_offset(at)..self.file_offset(at + part.len())
    }

    fn span(&self) -> Range<usize> {
        self.file_range(&self.head)
    }

    pub(super) fn head_span(&self) -> Span {
        let raw = &self.raw[0];
        let column = raw.len() - raw.trim_start().len();
        Span { line: self.line, column, len: raw.trim().len() }
    }

    fn head_word(&self) -> &str {
        first_word(&self.head)
    }

    pub(super) fn span_of(&self, part: &str) -> Span {
        self.span_at(self.head_offset(part), part.len())
    }

    fn span_at(&self, head_at: usize, len: usize) -> Span {
        let index = self.starts.partition_point(|start| start.head_at <= head_at).saturating_sub(1);
        let raw = &self.raw[index];
        let indent = raw.len() - raw.trim_start().len();
        Span { line: self.numbers[index], column: indent + head_at - self.starts[index].head_at, len: len.max(1) }
    }

    pub(super) fn span_of_file(&self, range: &Range<usize>) -> Span {
        let index = self.starts.partition_point(|start| start.file_at <= range.start).saturating_sub(1);
        let start = self.starts[index];
        self.span_at(start.head_at + range.start.saturating_sub(start.file_at), range.len())
    }

    pub(super) fn error_at(&self, part: &str, message: impl Into<String>) -> UnifiedError {
        UnifiedError::at(self.span_of(part), message)
    }

    pub(super) fn fail<T>(&self, part: &str, message: impl Into<String>) -> Result<T> {
        Err(self.error_at(part, message))
    }

    pub(super) fn listed<'a>(
        &self,
        parts: std::result::Result<Vec<&'a str>, ListFault<'a>>,
    ) -> Result<Vec<&'a str>> {
        parts.map_err(|fault| self.error_at(fault.at(), fault.message()))
    }

    pub(super) fn balanced<T>(&self, text: &str, cut: std::result::Result<T, StrayCloser>) -> Result<T> {
        cut.map_err(|stray| self.error_at(stray.bracket(text), STRAY_CLOSER_MESSAGE))
    }

    fn top_mask<'a>(&self, text: &'a str) -> Result<TopMask<'a>> {
        Ok(TopMask { text, mask: self.balanced(text, top_mask(text))? })
    }

    pub(super) fn require_declaration_name(&self, name: &str) -> Result<()> {
        if is_declaration_name(name) {
            return Ok(());
        }
        self.fail(name, format!("declaration name `{name}` takes only letters, digits and underscores"))
    }

    pub(super) fn head_error(&self, message: impl Into<String>) -> UnifiedError {
        UnifiedError::at(self.head_span(), message)
    }

    pub(super) fn fail_head<T>(&self, message: impl Into<String>) -> Result<T> {
        Err(self.head_error(message))
    }

    fn source_text(&self, part: &str) -> SourceText {
        let from = self.head_offset(part);
        let continuations = self.starts.iter().map(|start| start.head_at).filter(|&at| at > from && at < from + part.len());
        let lines = std::iter::once(from)
            .chain(continuations)
            .map(|head_at| {
                let span = self.span_at(head_at, 1);
                TextLine { at: head_at - from, line: span.line, column: span.column }
            })
            .collect();
        SourceText { text: part.replace('\n', " "), lines }
    }

    fn rule_block_error(&self) -> UnifiedError {
        self.error_at(self.head_word(), RULE_BLOCK_MESSAGE)
    }

    fn site(&self, part: &str) -> PartSite<'_> {
        PartSite { item: self, at: self.head_offset(part) }
    }
}

struct PartSite<'a> {
    item: &'a RawItem,
    at: usize,
}

impl PatternSite for PartSite<'_> {
    fn file_offset(&self, offset: usize) -> usize {
        self.item.file_offset(self.at + offset)
    }

    fn span(&self, offset: usize, len: usize) -> Span {
        self.item.span_at(self.at + offset, len)
    }
}

struct Reader {
    lines: Vec<SrcLine>,
    pos: usize,
}

impl Reader {
    fn new(lines: Vec<SrcLine>) -> Self {
        Reader { lines, pos: 0 }
    }

    fn done(&self) -> bool {
        self.pos >= self.lines.len()
    }

    fn last_line(&self) -> usize {
        self.lines[self.pos - 1].no
    }

    fn append(&mut self, item: &mut RawItem) {
        let next = self.lines[self.pos].clone();
        self.pos += 1;
        item.join(next);
    }

    fn read(&mut self) -> Result<RawItem> {
        let first = self.lines[self.pos].clone();
        self.pos += 1;
        let word = first_word(&first.text).to_string();
        let mut item = RawItem::starting(&first);
        while !self.done() && item.is_open(&word) {
            self.append(&mut item);
        }
        if is_block_head(&item.head) {
            check_block_head(&item.head, |at| item.span_at(at, 1))?;
            return self.read_block(item);
        }
        while !self.done() && self.lines[self.pos].indent > first.indent {
            self.append(&mut item);
        }
        Ok(item)
    }

    fn read_block(&mut self, mut item: RawItem) -> Result<RawItem> {
        let mut depth = brace_delta(&item.head);
        while depth > 0 {
            if self.done() {
                let open = item.head.rfind(BLOCK_OPEN).unwrap_or(0);
                return item.fail(&item.head[open..], "unclosed `{`");
            }
            let next = self.lines[self.pos].clone();
            self.pos += 1;
            item.raw.push(next.raw.clone());
            if is_block_head(&next.text) {
                check_block_head(&next.text, |at| next.span_of(&next.text[at..(at + 1).min(next.text.len())]))?;
            }
            depth += brace_delta(&next.text);
            if depth > 0 {
                item.body.push(next);
            } else {
                let Some(before_close) = next.text.strip_suffix(BLOCK_CLOSE) else {
                    let after = next.text.rfind('}').map_or(0, |at| at + 1);
                    let span = next.span_of(next.text[after..].trim_start());
                    return Err(UnifiedError::at(span, "no other text may follow the `}` that closes a block"));
                };
                let before_close = before_close.trim_end();
                if !before_close.is_empty() {
                    item.body.push(SrcLine { text: before_close.to_string(), ..next });
                }
            }
        }
        Ok(item)
    }
}

fn is_block_head(text: &str) -> bool {
    BLOCK_WORDS.contains(&first_word(text)) && text.ends_with(BLOCK_OPEN)
}

fn check_block_head(head: &str, span_at: impl Fn(usize) -> Span) -> Result<()> {
    if let Some(quote) = unclosed_quote(head) {
        return Err(UnifiedError::at(span_at(quote), BLOCK_QUOTE_MESSAGE));
    }
    if brace_delta(head) != 1 {
        let brace = head.rfind(BLOCK_OPEN).unwrap_or(0);
        return Err(UnifiedError::at(span_at(brace), BLOCK_BRACE_MESSAGE));
    }
    Ok(())
}

fn chain_block_head<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    let id = take_till(1.., char::is_whitespace);
    delimited((gap, CHAIN_BLOCK_WORD, space), id, (space, "{", gap, eof)).parse_next(i)
}

fn is_chain_block_head(head: &str) -> bool {
    chain_block_head.parse(head).is_ok()
}

fn parse_chain_block(
    line: usize,
    source_lines: &[&str],
    last_line: usize,
) -> Result<ChainBlockDecl> {
    let head = source_lines[line - 1];
    let head_column = head.len() - head.trim_start().len();
    let Ok(id) = chain_block_head.parse(head) else {
        let message = format!("not a head line (`phase chain` or `rule <ID> {{`): {}", head.trim());
        return Err(UnifiedError::at(Span { line, column: head_column, len: head.trim().len() }, message));
    };
    let id_column = column(head, id);
    let head_span = Span { line, column: head_column, len: head.trim().len() };
    let body = parse_chain_body(head_span, &source_lines[line..last_line])?;
    Ok(ChainBlockDecl {
        line,
        id: id.to_string(),
        head_column,
        head_len: head.trim().len(),
        id_column,
        body: body.stmts,
        close: body.close,
    })
}

fn block_head(item: &RawItem) -> &str {
    item.head.trim_end_matches(BLOCK_OPEN).trim_end()
}

fn after_word<'a>(text: &'a str, word: &str) -> &'a str {
    text.trim_start().strip_prefix(word).unwrap_or(text).trim_start()
}

pub fn reject_byte_order_mark(source: &str) -> Result<()> {
    if !source.starts_with(BYTE_ORDER_MARK) {
        return Ok(());
    }
    Err(UnifiedError::at(Span { line: 1, column: 0, len: 1 }, BYTE_ORDER_MARK_MESSAGE))
}

pub fn parse_file(source: &str) -> Result<File> {
    reject_byte_order_mark(source)?;
    let mut reader = Reader::new(split_lines(source));
    let source_lines: Vec<&str> = source.lines().collect();
    let mut header: Option<PhaseHeader> = None;
    let mut uses = Vec::new();
    let mut items = Vec::new();
    while !reader.done() {
        let raw = reader.read()?;
        let Some(phase) = header.as_ref().map(|known| known.phase) else {
            header = Some(parse_header(&raw)?);
            continue;
        };
        if first_word(&raw.head) == USE_WORD {
            uses.push(parse_use(&raw, &source_lines, items.is_empty())?);
            continue;
        }
        if phase == Phase::Chain && is_chain_block_head(&raw.head) {
            let block = parse_chain_block(raw.line, &source_lines, reader.last_line())?;
            items.push(Item::ChainBlock(block));
            continue;
        }
        items.push(parse_item(raw, phase)?);
    }
    match header {
        Some(header) => Ok(File { header, uses, items }),
        None => Err(UnifiedError::whole_file("no `phase` line")),
    }
}

fn header_line<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    preceded((gap, super::PHASE_WORD), (spaced_name, rest)).parse_next(i)
}

fn parse_header(item: &RawItem) -> Result<PhaseHeader> {
    let word = first_word(&item.head);
    if word != super::PHASE_WORD {
        return item.fail(word, "the first item of a file is the `phase` line");
    }
    let Ok((name, tail)) = header_line.parse(&item.head) else {
        return item.fail_head("must have the form `phase name`");
    };
    let Some(phase) = Phase::from_name(name) else {
        return item.fail(name, format!("unknown phase `{name}`: {}", Phase::names().join("|")));
    };
    if !tail.is_empty() {
        return item.fail(tail, format!("nothing may follow the phase line: {tail}"));
    }
    Ok(PhaseHeader { head: item.head_span(), line: item.line, name_at: item.span_of(name), phase })
}

fn use_error(error: SyntaxError) -> UnifiedError {
    match error.line {
        0 => UnifiedError::whole_file(error.message),
        line => UnifiedError::at(Span { line, column: error.column - 1, len: error.len }, error.message),
    }
}

fn parse_use(item: &RawItem, source_lines: &[&str], in_header: bool) -> Result<UseDecl> {
    reject_line_comment(item.line, &item.raw[0])?;
    if !in_header {
        return item.fail(item.head_word(), LATE_USE_MESSAGE);
    }
    let decl = uses::read_item("", source_lines, &item.numbers).map_err(use_error)?;
    reject_lines_after_use(item, decl.last_line)?;
    Ok(decl)
}

fn reject_line_comment(line: usize, raw: &str) -> Result<()> {
    let body = raw.trim_start();
    let mut outside = outside_quotes(body);
    let Some((at, _)) = outside.find(|&(_, c)| c == COMMENT_MARK) else { return Ok(()) };
    let column = raw.len() - body.len() + at;
    Err(UnifiedError::at(Span { line, column, len: 1 }, TRAILING_COMMENT_MESSAGE))
}

fn reject_lines_after_use(item: &RawItem, last_line: usize) -> Result<()> {
    let lines = item.numbers.iter().copied().zip(&item.raw);
    for (line, raw) in lines.filter(|&(line, _)| line > last_line) {
        let body = raw.trim_start();
        if body.starts_with(COMMENT_MARK) {
            continue;
        }
        reject_line_comment(line, raw)?;
        let head = word_rest(body).0;
        let message = format!("unknown top-level item: {head:?}");
        let column = raw.len() - body.len();
        return Err(UnifiedError::at(Span { line, column, len: head.len().max(1) }, message));
    }
    Ok(())
}

fn parse_item(item: RawItem, phase: Phase) -> Result<Item> {
    let rewrite = phase.rewrite_stage().is_some();
    let word = first_word(&item.head).to_string();
    match word.as_str() {
        "mod" | "stable" => parse_name_list(&item, rewrite).map(Item::Module),
        "rust" => parse_name_list(&item, rewrite).map(Item::RustStep),
        "rule" | "rewrite" if is_block_head(&item.head) => Err(item.rule_block_error()),
        LIST_WORD => parse_list(&item).map(Item::List),
        CLASS_WORD => parse_class(&item).map(Item::Class),
        "cond" => parse_cond(&item).map(Item::Cond),
        "pat" => parse_pat(&item).map(Item::Pat),
        "map" => parse_map(&item).map(Item::Map),
        "fork" => parse_fork(&item).map(Item::Fork),
        "fact" => parse_fact(&item).map(Item::Fact),
        "factset" => item.fail(item.head_word(), FACTSET_RETIRED_MESSAGE),
        "scan" => parse_scan(&item).map(Item::Scan),
        "shape" => parse_shape(&item).map(Item::Shape),
        "extern" => parse_extern(&item).map(Item::Extern),
        "rule" => parse_rule(&item, rewrite).map(Item::Rule),
        "guards" => parse_guards(&item).map(Item::Guards),
        "table" if phase == Phase::Text => parse_text_table(&item).map(Item::TextTable),
        "table" => parse_table(&item, phase).map(Item::Table),
        other => item.fail(item.head_word(), format!("unknown item `{other}`")),
    }
}

fn parse_shape(item: &RawItem) -> Result<ShapeDecl> {
    table_stmt_parse::shape_decl(item, after_word(&item.head, "shape"))
}

type CutWord<'a> = (&'a str, Option<&'a str>);

pub(super) fn cut_word<'a>(text: &'a str, word: &str) -> std::result::Result<CutWord<'a>, StrayCloser> {
    let mask = top_mask(text)?;
    Ok(match find_top_word(text, &mask, word) {
        Some(at) => (text[..at].trim(), Some(text[at + word.len()..].trim())),
        None => (text.trim(), None),
    })
}
