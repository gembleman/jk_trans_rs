use std::collections::HashMap;
use std::ops::Range;

use jk_trans_rules_ir::generate_ir::Origin;
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::text_ir::{RowIR, TableRoleIR, TextTableIR};
use jk_trans_text::rewrite::{TEXT_RULE_KINDS, text_rule_kind};

use crate::diag::{Diagnostic, IdColumns};
use crate::sources::{SourceGraph, SourceTree, Step, load_graph};
use crate::syntax::{SyntaxError, SyntaxErrors, line_span};
use jk_trans_rules_ir::reader::Reader;
use crate::table_rules::TableProgram;
use crate::text_emit;
use crate::text_lint;
use crate::text_pattern::{Fault, Scope, gate_literals, parse_pattern, parse_result};
use crate::unified::hir::{CondDecl, SourceText, TextRowDecl, TextTableDecl};
use crate::unified::{TextEntry, lower_text_source};

const SELECT_FIRST: &str = "first";
const EMPTY_RESULT: &str = "empty result (to delete, `=> \"\"`)";

type Seen = HashMap<String, (String, usize)>;

pub struct TextProgram<'s> {
    pub root: String,
    pub tables: Vec<TextTableIR<'s>>,
    pub id_columns: IdColumns,
    pub texts: Vec<(String, String)>,
}

fn claim(
    seen: &mut Seen,
    columns: &mut IdColumns,
    kind: &str,
    id: &str,
    file: &SourceFile,
    at: &Range<usize>,
) -> Result<(), SyntaxError> {
    let (line, span) = line_span(&file.source, at);
    columns.record(&file.path, line, span.0);
    match seen.insert(id.to_string(), (file.path.clone(), line)) {
        Some((path, first)) => {
            let message = format!("{kind} `{id}` is already at {path}:{first}");
            Err(SyntaxError::new(&file.path, line, span, message))
        }
        None => Ok(()),
    }
}

fn error_in(file: &SourceFile, at: &Range<usize>, message: impl Into<String>) -> SyntaxError {
    let (line, span) = line_span(&file.source, at);
    SyntaxError::new(&file.path, line, span, message)
}

fn error_in_text(file: &SourceFile, text: &SourceText, range: Option<Range<usize>>, message: String) -> SyntaxError {
    let range = range.unwrap_or(0..text.text.len());
    let span = text.span_at(range.start, range.len());
    SyntaxError::new(&file.path, span.line, (span.column, span.len), message)
}

fn cond_error(file: &SourceFile, checked: &str, Fault { cond, range, message, .. }: Fault) -> SyntaxError {
    let owner = cond.as_deref().unwrap_or(checked);
    error_in_text(file, &file.conds[owner], range, message)
}

fn declared_error(file: &SourceFile, declaration: &str, text: &SourceText, fault: Fault) -> SyntaxError {
    if fault.cond.is_some() {
        return cond_error(file, declaration, fault);
    }
    error_in_text(file, text, fault.range, format!("{declaration}: {}", fault.message))
}

fn report_once(errors: &mut SyntaxErrors, error: SyntaxError) {
    if !errors.0.contains(&error) {
        errors.0.push(error);
    }
}

fn indent_of(source: &str, line: usize) -> u32 {
    source.lines().nth(line.wrapping_sub(1)).map_or(0, |raw| (raw.len() - raw.trim_start().len()) as u32)
}

struct SourceFile {
    path: String,
    source: String,
    conds: HashMap<String, SourceText>,
    cond_names: Vec<String>,
}

struct PendingTable {
    file: usize,
    decl: TextTableDecl,
}

#[derive(Default)]
struct Collector {
    files: Vec<SourceFile>,
    pending: Vec<PendingTable>,
    errors: SyntaxErrors,
}

impl Collector {
    fn declare_cond(&mut self, file: usize, decl: CondDecl) -> Result<(), SyntaxError> {
        let error = |source: &SourceFile, message: &str| {
            error_in(source, &decl.name_span, format!("{}: {message}", decl.name))
        };
        if decl.test.text.is_empty() {
            return Err(error(&self.files[file], "empty condition body"));
        }
        if self.files[file].conds.insert(decl.name.clone(), decl.test.clone()).is_some() {
            return Err(error(&self.files[file], "the condition is already in this file"));
        }
        self.files[file].cond_names.push(decl.name.clone());
        Ok(())
    }

    fn add(&mut self, graph: &SourceGraph, node: u32) {
        let source = graph.node(node);
        let entries = self.errors.collect(lower_text_source(source)).unwrap_or_default();
        let file = self.files.len();
        self.files.push(SourceFile {
            path: source.label.clone(),
            source: source.text.to_string(),
            conds: HashMap::new(),
            cond_names: Vec::new(),
        });
        for step in graph.in_declaration_order(node, entries, TextEntry::line) {
            match step {
                Step::Child(child) => self.add(graph, child),
                Step::Own(TextEntry::Table(decl)) => self.pending.push(PendingTable { file, decl }),
                Step::Own(TextEntry::Cond(decl)) => {
                    let declared = self.declare_cond(file, decl);
                    self.errors.collect(declared);
                }
            }
        }
    }
}

struct Claims {
    tables: Seen,
    rows: Seen,
    columns: IdColumns,
}

fn origin<'s>(store: Store<'s>, file: &SourceFile, line: usize) -> Origin<'s> {
    Origin { file: store.text(&file.path), line: line as u32, column: indent_of(&file.source, line) + 1 }
}

fn lower_row<'s>(
    claims: &mut Claims,
    scope: &Scope<'_, 's>,
    file: &SourceFile,
    decl: &TextRowDecl,
) -> Result<RowIR<'s>, SyntaxError> {
    let store = scope.store();
    claim(&mut claims.rows, &mut claims.columns, "row", &decl.id, file, &decl.id_span)?;
    let elements = parse_pattern(scope, &decl.pattern.text)
        .map_err(|fault| declared_error(file, &decl.id, &decl.pattern, fault))?;
    let result = parse_result(scope, &decl.result.text)
        .map_err(|fault| declared_error(file, &decl.id, &decl.result, fault))?;
    if result.is_empty() {
        let message = format!("{}: {EMPTY_RESULT}", decl.id);
        return Err(error_in_text(file, &decl.result, None, message));
    }
    Ok(RowIR {
        id: store.text(&decl.id),
        origin: origin(store, file, decl.line),
        elements: store.slice(&elements),
        result: store.slice(&result),
    })
}

fn lower_role<'s>(
    store: Store<'s>,
    file: &SourceFile,
    decl: &TextTableDecl,
) -> Result<TableRoleIR<'s>, SyntaxError> {
    if decl.part {
        return Ok(TableRoleIR::Part);
    }
    let Some(log_kind) = text_rule_kind(&decl.log) else {
        let message = format!("log `{}` is not a registered kind: {}", decl.log, TEXT_RULE_KINDS.join("·"));
        return Err(error_in(file, &decl.log_span, format!("{}: {message}", decl.name)));
    };
    let gate = gate_literals(&decl.gate.text).map_err(|fault| declared_error(file, &decl.name, &decl.gate, fault))?;
    let gate: Vec<&'s str> = gate.iter().map(|literal| store.text(literal)).collect();
    Ok(TableRoleIR::Top { log_kind, gate: store.slice(&gate) })
}

fn lower_table<'s>(
    claims: &mut Claims,
    scope: &Scope<'_, 's>,
    file: &SourceFile,
    decl: &TextTableDecl,
) -> Result<TextTableIR<'s>, SyntaxError> {
    let store = scope.store();
    let fail = |at: &Range<usize>, message: String| error_in(file, at, format!("{}: {message}", decl.name));
    claim(&mut claims.tables, &mut claims.columns, "table", &decl.name, file, &decl.name_span)?;
    if decl.select != SELECT_FIRST {
        return Err(fail(&decl.select_span, format!("select takes only `{SELECT_FIRST}`: {}", decl.select)));
    }
    let role = lower_role(store, file, decl)?;
    let mut rows = Vec::new();
    for row in &decl.rows {
        rows.push(lower_row(claims, scope, file, row)?);
    }
    Ok(TextTableIR {
        id: store.text(&decl.name),
        origin: origin(store, file, decl.line),
        role,
        rows: store.slice(&rows),
    })
}

pub fn load<'s>(
    store: Store<'s>,
    reader: Reader,
    tree: &SourceTree<'_>,
) -> Result<TextProgram<'s>, SyntaxErrors> {
    let graph = load_graph(reader, tree)?;
    let root = graph.node(0).label.clone();
    let mut collector = Collector::default();
    collector.add(&graph, 0);
    let Collector { files, pending, errors } = collector;
    errors.into_result()?;
    let mut errors = SyntaxErrors::default();
    let indices: HashMap<String, usize> =
        pending.iter().enumerate().map(|(index, table)| (table.decl.name.clone(), index)).collect();
    let mut claims =
        Claims { tables: HashMap::new(), rows: HashMap::new(), columns: IdColumns::default() };
    let scopes: Vec<Scope<'_, '_>> = files.iter().map(|file| Scope::new(store, &indices, &file.conds)).collect();
    for (file, scope) in files.iter().zip(&scopes) {
        for name in &file.cond_names {
            if let Err(fault) = scope.check_cond(name) {
                report_once(&mut errors, cond_error(file, name, fault));
            }
        }
    }
    let mut tables = Vec::new();
    for table in &pending {
        match lower_table(&mut claims, &scopes[table.file], &files[table.file], &table.decl) {
            Ok(lowered) => tables.push(lowered),
            Err(error) => report_once(&mut errors, error),
        }
    }
    errors.into_result()?;
    let texts = files.into_iter().map(|file| (file.path, file.source)).collect();
    Ok(TextProgram { root, tables, texts, id_columns: claims.columns })
}

impl TextProgram<'_> {
    pub fn sources(&self) -> Vec<(&str, &str)> {
        self.texts.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect()
    }

    pub fn lint(&self) -> Vec<Diagnostic> {
        text_lint::lint(&self.id_columns, &self.tables)
    }

    pub fn lint_with_tables(&self, tables: &TableProgram<'_>) -> Vec<Diagnostic> {
        let mut diagnostics = self.lint();
        diagnostics.extend(text_lint::shared_ids(&self.id_columns, &self.tables, &tables.id_sites, &tables.id_columns));
        diagnostics
    }

    pub fn row_count(&self) -> usize {
        self.tables.iter().map(|table| table.rows.len()).sum()
    }

    pub fn rust_source(&self) -> String {
        text_emit::rust_source(&self.tables)
    }
}
