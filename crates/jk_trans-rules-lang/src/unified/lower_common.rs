use super::error::{Result, Span, UnifiedError, not_lowered};
use super::file_entries::reject_stable_module;
use super::hir::{BoundError, Clause, CondDecl, File, ListDecl, PatBody, PatDecl, PatItem};
use super::lexer::is_comment;
use super::admit::Admitted;
use super::admit_common::{CommonItem, admit_common};
use crate::rewrite_syntax::Quant as SlotQuant;
use crate::format::lower_list;
use jk_trans_rules_ir::value_text::{split_outside_quotes, written_value};
use crate::rule_literals::{unnormalized_error, unnormalized_headword_detail};
use crate::syntax::CommonKind;
use std::ops::Range;

const COMMENT_MARK: char = '#';
const LIST_SEPARATOR: &str = "|";

pub(crate) struct CellInput {
    pub text: String,
    pub shown: String,
    pub line: usize,
    pub column: usize,
    pub start: usize,
    pub end: usize,
}

pub(crate) struct SlotInput {
    pub cell: CellInput,
    pub quant: SlotQuant,
}

pub(crate) enum CommonBodyInput {
    Cell(CellInput),
    Slots(Vec<SlotInput>),
}

pub(crate) struct CommonDeclInput {
    pub kind: CommonKind,
    pub name: String,
    pub line: usize,
    pub span: (usize, usize),
    pub name_span: (usize, usize),
    pub name_at: (usize, usize),
    pub body: CommonBodyInput,
}

pub(crate) enum CommonEntry {
    Module,
    Decl(CommonDeclInput),
}

pub(crate) struct StageSite {
    pub name: String,
    pub line: usize,
    pub column: usize,
    pub len: usize,
}

pub(crate) struct CommonFile {
    pub stage: StageSite,
    pub entries: Vec<CommonEntry>,
}

pub(super) struct SourceMap<'s> {
    pub(super) text: &'s str,
    starts: Vec<usize>,
}

impl<'s> SourceMap<'s> {
    pub(super) fn new(text: &'s str) -> Self {
        let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        SourceMap { text, starts }
    }

    pub(super) fn end_line(&self) -> usize {
        self.starts.len() + 1
    }

    pub(super) fn line_start(&self, line: usize) -> usize {
        self.starts.get(line.wrapping_sub(1)).copied().unwrap_or(self.text.len())
    }

    pub(super) fn line_text(&self, line: usize) -> &'s str {
        let start = self.line_start(line);
        let next = self.starts.get(line).copied().unwrap_or(self.text.len());
        self.text[start..next].trim_end()
    }

    pub(super) fn line_end(&self, line: usize) -> usize {
        self.line_start(line) + self.line_text(line).len()
    }

    pub(super) fn indent_of(&self, line: usize) -> usize {
        let text = self.line_text(line);
        text.len() - text.trim_start().len()
    }

    pub(super) fn position(&self, offset: usize) -> (usize, usize) {
        let line = self.starts.partition_point(|&start| start <= offset).max(1);
        (line, offset - self.starts[line - 1])
    }

    pub(super) fn span(&self, range: &Range<usize>) -> Span {
        let (line, column) = self.position(range.start);
        Span { line, column, len: range.len().max(1) }
    }

    pub(super) fn line_span(&self, line: usize) -> Span {
        let column = self.indent_of(line);
        Span { line, column, len: self.line_text(line).len().saturating_sub(column).max(1) }
    }

    pub(super) fn item_span(&self, item: &PatItem) -> Span {
        let start = item.name_span.as_ref().map_or(item.body_span.start, |name| name.start);
        let end = item.body_span.end.max(item.quant_span.end);
        self.span(&(start..end))
    }

    pub(super) fn clause_span(&self, clause: &Clause) -> Span {
        let start = clause.origin.file_at;
        let first = clause.text.split('\n').next().unwrap_or("");
        self.span(&(start..start + first.len()))
    }

    pub(super) fn last_code_line(&self, first: usize, before: usize) -> usize {
        (first + 1..before)
            .rev()
            .find(|&line| {
                let text = self.line_text(line).trim_start();
                !text.is_empty() && !text.starts_with(COMMENT_MARK)
            })
            .unwrap_or(first)
    }
}

fn cell_at(map: &SourceMap, text: String, range: (usize, usize)) -> CellInput {
    let (start, end) = range;
    let (line, column) = map.position(start);
    CellInput { shown: map.text[start..end].to_string(), text, line, column, start, end }
}

pub(super) fn bound_error(map: &SourceMap, bound: BoundError, span: &Range<usize>) -> UnifiedError {
    UnifiedError::at(map.span(span), bound.message())
}

fn pair(range: &Range<usize>) -> (usize, usize) {
    (range.start, range.end)
}

fn value_cell(map: &SourceMap, decl: &ListDecl) -> CellInput {
    cell_at(map, decl.values.flattened(), pair(&decl.values_span))
}

fn blanked_comment_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if is_comment(line.trim_start()) {
            let blanked = line.chars().map(|c| if c == '\n' || c == '\r' { c.to_string() } else { " ".repeat(c.len_utf8()) });
            out.extend(blanked);
        } else {
            out.push_str(line);
        }
    }
    out
}

fn test_cell(map: &SourceMap, decl: &CondDecl) -> CellInput {
    cell_at(map, blanked_comment_lines(&map.text[decl.test_span.clone()]), pair(&decl.test_span))
}

fn slot_cell(map: &SourceMap, decl: &PatDecl, item: &PatItem) -> Result<SlotInput> {
    match (&item.name, item.anchor, &item.body, &item.action) {
        (None, false, PatBody::Test(_), None) => {}
        (None, false, PatBody::Bare(word), None) if word.starts_with('%') => {}
        _ => return Err(not_lowered(map.span(&item.body_span), &format!("name·anchor·group item of pat {}", decl.name))),
    }
    let quant = item.quant.slot_quant().map_err(|bound| bound_error(map, bound, &item.quant_span))?;
    let cond = &map.text[item.body_span.clone()];
    Ok(SlotInput { cell: cell_at(map, cond.to_string(), pair(&item.body_span)), quant })
}

fn unnormalized_list_value(decl: &ListDecl) -> Option<UnifiedError> {
    let mut values = split_outside_quotes(&decl.values.text, LIST_SEPARATOR).map(str::trim);
    let (value, detail) = values.find_map(|value| {
        let written = unnormalized_headword_detail(value);
        let detail = written.or_else(|| unnormalized_headword_detail(&written_value(value).ok()?.text));
        detail.map(|detail| (value, detail))
    })?;
    let message = format!("list {}: {}", decl.name, unnormalized_error(&detail));
    Some(UnifiedError::at(decl.values.span(value), message))
}

fn list_shape_fault(decl: &ListDecl) -> Option<UnifiedError> {
    let error = lower_list(&decl.values.text).err()?;
    let message = format!("list {}: {}", decl.name, error.message);
    Some(UnifiedError::at(decl.values.span_at(error.start, error.len), message))
}

fn declared(
    map: &SourceMap,
    kind: CommonKind,
    name: &str,
    line: usize,
    (span, name_span): (&Range<usize>, &Range<usize>),
    body: CommonBodyInput,
) -> CommonEntry {
    CommonEntry::Decl(CommonDeclInput {
        kind,
        name: name.to_string(),
        line,
        span: pair(span),
        name_span: pair(name_span),
        name_at: map.position(name_span.start),
        body,
    })
}

fn pattern_entry(map: &SourceMap, decl: &PatDecl) -> Result<CommonEntry> {
    let slots = decl.items.iter().map(|item| slot_cell(map, decl, item));
    let slots = slots.collect::<Result<Vec<_>>>()?;
    let spans = (&decl.span, &decl.name_span);
    Ok(declared(map, CommonKind::Pattern, &decl.name, decl.line, spans, CommonBodyInput::Slots(slots)))
}

pub(super) fn stage_site(map: &SourceMap, file: &File) -> StageSite {
    let line = file.header.line;
    let text = map.line_text(line);
    let name = file.header.phase.name();
    let after_word = map.indent_of(line) + text.split_whitespace().next().map_or(0, str::len);
    let column = text[after_word..].find(name).map_or(after_word, |offset| after_word + offset);
    StageSite { name: name.to_string(), line, column, len: name.len() }
}

pub(crate) fn lower_common_file(
    source: &str,
    file: &File,
) -> std::result::Result<CommonFile, Vec<UnifiedError>> {
    let map = SourceMap::new(source);
    let Admitted { items, mut errors } = admit_common(file);
    let mut entries = Vec::new();
    for item in items {
        match item {
            CommonItem::Module(decl) => match reject_stable_module(decl) {
                Ok(()) => entries.extend(decl.names.iter().map(|_| CommonEntry::Module)),
                Err(error) => errors.push(error),
            },
            CommonItem::List(decl) => {
                errors.extend(unnormalized_list_value(decl));
                errors.extend(list_shape_fault(decl));
                let body = CommonBodyInput::Cell(value_cell(&map, decl));
                let spans = (&decl.span, &decl.name_span);
                entries.push(declared(&map, CommonKind::List, &decl.name, decl.line, spans, body));
            }
            CommonItem::Cond(decl) => {
                let body = CommonBodyInput::Cell(test_cell(&map, decl));
                let spans = (&decl.span, &decl.name_span);
                entries.push(declared(&map, CommonKind::Cond, &decl.name, decl.line, spans, body));
            }
            CommonItem::Pat(decl) => match pattern_entry(&map, decl) {
                Ok(entry) => entries.push(entry),
                Err(error) => errors.push(error),
            },
        }
    }
    if errors.is_empty() { Ok(CommonFile { stage: stage_site(&map, file), entries }) } else { Err(errors) }
}
