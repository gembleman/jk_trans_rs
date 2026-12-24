use crate::diag::{Diagnostic, IdColumns};
use crate::generate_parse::{TableInput, build_table};
use crate::rust_text::RustSplit;
use crate::sources::{SourceGraph, SourceTree, load_graph};
use crate::syntax::{SyntaxError, SyntaxErrors};
use crate::unified::lower_generate_source;
use crate::{generate_emit, generate_lint};
use jk_trans_rules_ir::generate_ir::{
    ArgValue, BridgeArg, Context, Leave, MAX_CALL_ARGS, Origin, Outcome, Row, Table, TableCall, TextExpr,
};
use jk_trans_rules_ir::class_ir::ClassProgram;
use jk_trans_rules_ir::generate_schema::{Bridge, ParamKind};
use jk_trans_rules_ir::reader::Reader;
use jk_trans_rules_ir::store::Store;
use std::collections::{HashMap, HashSet};

const CALL_KEYWORD_WIDTH: usize = 4;

pub struct Program<'a> {
    pub root: String,
    tables: Vec<Table<'a>>,
    pub texts: Vec<(String, String)>,
    id_columns: IdColumns,
}

fn duplicate_error(ids: &IdColumns, kind: &str, name: &str, first: Origin, again: Origin) -> SyntaxError {
    let message = format!("{kind} `{name}` already exists at {}:{}", first.file, first.line);
    SyntaxError::new(again.file, again.line as usize, ids.span(again, name.len()), message)
}

fn table_error(ids: &IdColumns, table: &Table, message: String) -> SyntaxError {
    let origin = table.origin;
    SyntaxError::new(origin.file, origin.line as usize, ids.span(origin, table.name.len()), message)
}

fn check_generated_names(ids: &IdColumns, tables: &[Table]) -> Result<(), SyntaxError> {
    let mut names = generate_emit::skeleton_names();
    for table in tables.iter().filter(|table| table.entry) {
        generate_emit::claim_entry_names(&mut names, table)
            .map_err(|message| table_error(ids, table, message))?;
    }
    Ok(())
}

fn check_unique(ids: &IdColumns, tables: &[Table]) -> Result<(), SyntaxError> {
    let mut table_names: HashMap<&str, Origin> = HashMap::new();
    let mut row_ids: HashMap<&str, Origin> = HashMap::new();
    for table in tables {
        if let Some(first) = table_names.insert(table.name, table.origin) {
            return Err(duplicate_error(ids, "table", table.name, first, table.origin));
        }
        for row in table.rows {
            if let Some(first) = row_ids.insert(row.id, row.origin) {
                return Err(duplicate_error(ids, "row ID", row.id, first, row.origin));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CallForm {
    Direct,
    Delegate,
}

#[derive(Clone, Copy)]
enum RustEntry {
    LeadFinal,
    LeadBody,
    FocusAfter,
    FinalText,
    HeadCopula,
    CopulaSpecial,
    CopulaNegativeCore,
    CopulaNegativeWrap,
    NotThatBody,
    LeadRelation,
    NounClauseTail,
    CopulaNegativeDeclarative,
    CopulaNegativeGeneral,
}

impl RustEntry {
    fn table(self) -> &'static str {
        match self {
            RustEntry::LeadFinal => "lead_final",
            RustEntry::LeadBody => "lead_body",
            RustEntry::FocusAfter => "focus_after",
            RustEntry::FinalText => "final_text",
            RustEntry::HeadCopula => "head_copula",
            RustEntry::CopulaSpecial => "copula_special",
            RustEntry::CopulaNegativeCore => "copula_negative_core",
            RustEntry::CopulaNegativeWrap => "copula_negative_wrap",
            RustEntry::NotThatBody => "not_that_body",
            RustEntry::LeadRelation => "lead_relation",
            RustEntry::NounClauseTail => "noun_clause_tail",
            RustEntry::CopulaNegativeDeclarative => "copula_negative_declarative",
            RustEntry::CopulaNegativeGeneral => "copula_negative_general",
        }
    }
}

#[derive(Clone, Copy)]
struct RustEdge {
    entry: RustEntry,
    frames: Option<usize>,
}

fn bridge_entries(function: Bridge) -> &'static [RustEdge] {
    match function {
        Bridge::HeadTail => &[
            RustEdge { entry: RustEntry::FocusAfter, frames: None },
            RustEdge { entry: RustEntry::FinalText, frames: None },
            RustEdge { entry: RustEntry::HeadCopula, frames: Some(2) },
        ],
        Bridge::LeadAtTense => &[
            RustEdge { entry: RustEntry::LeadFinal, frames: Some(2) },
            RustEdge { entry: RustEntry::LeadBody, frames: Some(2) },
        ],
        Bridge::HostedCopulaNegative => &[
            RustEdge { entry: RustEntry::CopulaNegativeCore, frames: Some(2) },
            RustEdge { entry: RustEntry::CopulaNegativeWrap, frames: None },
        ],
        Bridge::HostedCopulaPositive => &[
            RustEdge { entry: RustEntry::CopulaSpecial, frames: Some(2) },
            RustEdge { entry: RustEntry::LeadFinal, frames: Some(2) },
            RustEdge { entry: RustEntry::LeadBody, frames: Some(2) },
            RustEdge { entry: RustEntry::FocusAfter, frames: None },
        ],
        Bridge::NotThat => &[RustEdge { entry: RustEntry::NotThatBody, frames: Some(1) }],
        Bridge::SequenceThen => &[RustEdge { entry: RustEntry::LeadRelation, frames: None }],
        Bridge::AppendTail => &[RustEdge { entry: RustEntry::FocusAfter, frames: None }],
        Bridge::NegatedCopulaAssembly => &[
            RustEdge { entry: RustEntry::LeadFinal, frames: Some(2) },
            RustEdge { entry: RustEntry::LeadBody, frames: Some(2) },
            RustEdge { entry: RustEntry::FocusAfter, frames: None },
        ],
        Bridge::NounClauseOrHeadTail => &[
            RustEdge { entry: RustEntry::NounClauseTail, frames: Some(2) },
            RustEdge { entry: RustEntry::FocusAfter, frames: None },
            RustEdge { entry: RustEntry::FinalText, frames: None },
            RustEdge { entry: RustEntry::HeadCopula, frames: Some(2) },
        ],
        Bridge::NegativeNounClause => &[
            RustEdge { entry: RustEntry::NounClauseTail, frames: Some(1) },
            RustEdge { entry: RustEntry::CopulaNegativeDeclarative, frames: None },
            RustEdge { entry: RustEntry::CopulaNegativeGeneral, frames: Some(2) },
        ],
    }
}

enum Reached<'a> {
    Call(&'a TableCall<'a>, CallForm),
    Rust { entry: RustEntry, leaves_tail: bool },
}

fn collect_call<'a>(call: &'a TableCall<'a>, form: CallForm, out: &mut Vec<Reached<'a>>) {
    out.push(Reached::Call(call, form));
    for arg in call.args {
        if let ArgValue::Text(text) = &arg.value {
            collect_reached(text, out);
        }
    }
}

fn collect_reached<'a>(expr: &TextExpr<'a>, out: &mut Vec<Reached<'a>>) {
    match expr {
        TextExpr::Call(call) => collect_call(call, CallForm::Direct, out),
        TextExpr::Concat(parts) => parts.iter().for_each(|part| collect_reached(part, out)),
        TextExpr::ReplaceEnd { text, .. }
        | TextExpr::Josa { base: text, .. }
        | TextExpr::JosaRo(text) => collect_reached(text, out),
        TextExpr::If(branch) => {
            collect_reached(&branch.then, out);
            collect_reached(&branch.otherwise, out);
        }
        TextExpr::Literal(_)
        | TextExpr::Space
        | TextExpr::FixedText(_)
        | TextExpr::TextParam(_)
        | TextExpr::WordTail { .. }
        | TextExpr::Op { .. }
        | TextExpr::DeclarativePlainText(_)
        | TextExpr::Adnominal { .. }
        | TextExpr::QuotativeDeclarativePlain(_)
        | TextExpr::EmbeddedQuestion { .. } => {}
    }
}

fn collect_outcome_reached<'a>(outcome: &Outcome<'a>, out: &mut Vec<Reached<'a>>) {
    match outcome {
        Outcome::Emit { text, .. } | Outcome::Text(text) => collect_reached(text, out),
        Outcome::Select(arms) => arms.iter().for_each(|arm| collect_reached(&arm.text, out)),
        Outcome::Bridge { function, args } => {
            out.extend(bridge_entries(*function).iter().map(|edge| Reached::Rust {
                entry: edge.entry,
                leaves_tail: edge.frames.is_some_and(|index| matches!(args[index], BridgeArg::Frames(Leave::Tail))),
            }));
            for arg in *args {
                if let BridgeArg::Text(text) = arg {
                    collect_reached(text, out);
                }
            }
        }
        Outcome::Delegate(call) => collect_call(call, CallForm::Delegate, out),
        Outcome::Fail => {}
    }
}

fn row_reached<'a>(row: &Row<'a>) -> Vec<Reached<'a>> {
    let mut reached = Vec::new();
    collect_outcome_reached(&row.outcome, &mut reached);
    reached
}

fn row_calls<'a>(row: &Row<'a>) -> Vec<(&'a TableCall<'a>, CallForm)> {
    row_reached(row)
        .into_iter()
        .filter_map(|reached| match reached {
            Reached::Call(call, form) => Some((call, form)),
            Reached::Rust { .. } => None,
        })
        .collect()
}

fn calls_of<'a>(table: &Table<'a>) -> Vec<(&'a TableCall<'a>, CallForm)> {
    table.rows.iter().flat_map(row_calls).collect()
}

fn row_consumes_prefix(row: &Row) -> bool {
    row.frames.as_ref().is_some_and(|pattern| {
        pattern.alts.iter().all(|alt| alt.tail.is_some() && !alt.elems.is_empty())
    })
}

fn passes_tail(call: &TableCall) -> bool {
    call.args.iter().any(|arg| matches!(arg.value, ArgValue::Tail))
}

struct CallEdge<'a> {
    callee: &'a str,
    origin: Origin<'a>,
    shrinks: bool,
}

fn edges_of<'a>(table: &Table<'a>) -> Vec<CallEdge<'a>> {
    let mut edges = Vec::new();
    for row in table.rows {
        let consumes = row_consumes_prefix(row);
        edges.extend(row_reached(row).into_iter().map(|reached| match reached {
            Reached::Call(call, _) => {
                CallEdge { callee: call.table, origin: call.origin, shrinks: consumes && passes_tail(call) }
            }
            Reached::Rust { entry, leaves_tail } => {
                CallEdge { callee: entry.table(), origin: row.origin, shrinks: consumes && leaves_tail }
            }
        }));
    }
    edges
}

fn edge_error(origin: Origin, message: String) -> SyntaxError {
    SyntaxError::new(origin.file, origin.line as usize, (origin.column as usize - 1, CALL_KEYWORD_WIDTH), message)
}

fn call_error(call: &TableCall, message: String) -> SyntaxError {
    edge_error(call.origin, message)
}

fn arg_fits(value: &ArgValue, wanted: ParamKind, caller: &Table) -> bool {
    match (value, wanted) {
        (ArgValue::Frame(_), ParamKind::Frame) => true,
        (ArgValue::Payload { kind, .. }, ParamKind::Enum(wanted)) => *kind == wanted,
        (ArgValue::Tail, ParamKind::Frames) => true,
        (ArgValue::Param(index), wanted) => {
            caller.params.get(*index as usize).is_some_and(|param| param.kind == wanted)
        }
        (ArgValue::Bool(_), ParamKind::Bool) => true,
        (ArgValue::Text(_), ParamKind::Text) => true,
        (ArgValue::Enum(value), ParamKind::Enum(kind)) => value.kind == kind,
        _ => false,
    }
}

fn check_call(caller: &Table, callee: &Table, call: &TableCall, form: CallForm) -> Result<(), SyntaxError> {
    if callee.name == caller.name {
        return Err(call_error(call, format!("table `{}` calls itself", caller.name)));
    }
    if caller.context == Context::Ending && callee.context == Context::Predicate {
        return Err(call_error(call, "an ending table cannot call a predicate table (it can read typed)".to_string()));
    }
    match (callee.context, form) {
        (Context::Predicate, CallForm::Direct) => {
            let message = format!("predicate table `{}` cannot be called inside text (delegate with the row result call)", callee.name);
            return Err(call_error(call, message));
        }
        (Context::Ending, CallForm::Delegate) => {
            return Err(call_error(call, format!("ending table `{}` cannot be delegated to by a row result (Lead tables only)", callee.name)));
        }
        _ => {}
    }
    if form == CallForm::Delegate && caller.context == Context::Ending {
        return Err(call_error(call, "an ending table cannot delegate a Lead".to_string()));
    }
    if callee.params.len() > MAX_CALL_ARGS {
        return Err(call_error(call, format!("table `{}` has more than {MAX_CALL_ARGS} arguments", callee.name)));
    }
    let names_match = call.args.len() == callee.params.len()
        && call.args.iter().zip(callee.params).all(|(arg, param)| arg.param == param.name);
    if !names_match {
        let wanted: Vec<&str> = callee.params.iter().map(|param| param.name).collect();
        let message = format!("a `{}` call must give all arguments in the order {}", callee.name, wanted.join(", "));
        return Err(call_error(call, message));
    }
    for (arg, param) in call.args.iter().zip(callee.params) {
        if !arg_fits(&arg.value, param.kind, caller) {
            let message = format!("`{}`: argument `{}` is {}", callee.name, param.name, param.kind.name());
            return Err(call_error(call, message));
        }
    }
    Ok(())
}

fn check_calls(tables: &[Table]) -> Result<(), SyntaxError> {
    for caller in tables {
        for (call, form) in calls_of(caller) {
            let Some(callee) = tables.iter().find(|table| table.name == call.table) else {
                return Err(call_error(call, format!("unknown table `{}`", call.table)));
            };
            check_call(caller, callee, call, form)?;
        }
    }
    Ok(())
}

fn table_named<'t, 'a>(tables: &'t [Table<'a>], name: &str) -> Option<&'t Table<'a>> {
    tables.iter().find(|candidate| candidate.name == name)
}

struct UnshrinkingWalk<'t> {
    table: &'t Table<'t>,
    calls: std::vec::IntoIter<CallEdge<'t>>,
}

impl<'t> UnshrinkingWalk<'t> {
    fn entering(table: &'t Table<'t>) -> Self {
        let unshrinking: Vec<CallEdge<'t>> =
            edges_of(table).into_iter().filter(|edge| !edge.shrinks).collect();
        UnshrinkingWalk { table, calls: unshrinking.into_iter() }
    }
}

fn check_no_unshrinking_cycles<'t>(tables: &'t [Table<'t>]) -> Result<(), SyntaxError> {
    let mut finished: HashSet<&str> = HashSet::new();
    for root in tables {
        if finished.contains(root.name) {
            continue;
        }
        let mut path = vec![UnshrinkingWalk::entering(root)];
        while let Some(walk) = path.last_mut() {
            let Some(edge) = walk.calls.next() else {
                finished.insert(walk.table.name);
                path.pop();
                continue;
            };
            let Some(callee) = table_named(tables, edge.callee) else { continue };
            if finished.contains(callee.name) {
                continue;
            }
            if let Some(start) = path.iter().position(|visit| visit.table.name == callee.name) {
                let mut cycle: Vec<&str> = path[start..].iter().map(|visit| visit.table.name).collect();
                cycle.push(callee.name);
                let message = format!("table calls form a cycle: {}", cycle.join(" → "));
                return Err(edge_error(edge.origin, message));
            }
            path.push(UnshrinkingWalk::entering(callee));
        }
    }
    Ok(())
}

fn reaches<'a>(tables: &[Table<'a>], from: &Table<'a>, target: &Table<'a>) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut pending = vec![from];
    while let Some(table) = pending.pop() {
        for callee in edges_of(table).iter().filter_map(|edge| table_named(tables, edge.callee)) {
            if callee.name == target.name {
                return true;
            }
            if seen.insert(callee.name) {
                pending.push(callee);
            }
        }
    }
    false
}

fn frames_param_count(table: &Table) -> usize {
    table.params.iter().filter(|param| param.kind == ParamKind::Frames).count()
}

fn check_cyclic_tables_have_one_frames_param(ids: &IdColumns, tables: &[Table]) -> Result<(), SyntaxError> {
    for table in tables {
        if frames_param_count(table) != 1 && reaches(tables, table, table) {
            let message = format!("table `{}` in a cycle must have exactly one Frames argument (to measure the shrinking size by one)", table.name);
            return Err(table_error(ids, table, message));
        }
    }
    Ok(())
}

fn check_rust_entries_named(tables: &[Table]) -> Result<(), SyntaxError> {
    for table in tables {
        for edge in edges_of(table) {
            if table_named(tables, edge.callee).is_none() {
                return Err(edge_error(edge.origin, format!("table `{}` that Rust re-enters does not exist", edge.callee)));
            }
        }
    }
    Ok(())
}

fn check_call_cycles(ids: &IdColumns, tables: &[Table]) -> Result<(), SyntaxError> {
    check_rust_entries_named(tables)?;
    check_no_unshrinking_cycles(tables)?;
    check_cyclic_tables_have_one_frames_param(ids, tables)
}

struct Loader<'r, 's> {
    id_columns: IdColumns,
    classes: &'r ClassProgram,
    store: Store<'s>,
    tables: Vec<Table<'s>>,
    texts: Vec<(String, String)>,
    errors: SyntaxErrors,
}

impl Loader<'_, '_> {
    fn add(&mut self, graph: &SourceGraph, node: u32) {
        let added = self.add_file(graph, node);
        self.errors.collect(added);
        for child in graph.children_of(node) {
            self.add(graph, child.node);
        }
    }

    fn record_id_columns(&mut self, file: &str, input: &TableInput) {
        self.id_columns.record(file, input.line, input.name_column);
        for row in &input.rows {
            self.id_columns.record(file, row.line, row.id_column);
        }
    }

    fn add_file(&mut self, graph: &SourceGraph, node: u32) -> Result<(), SyntaxErrors> {
        let source = graph.node(node);
        let inputs = lower_generate_source(source)?;
        let first_table_line = inputs.first().map(|input| input.line);
        let mut tables = Vec::new();
        let mut row_errors = Vec::new();
        for input in inputs {
            self.record_id_columns(&source.label, &input);
            match build_table(self.store, &source.label, &input, self.classes) {
                Ok(table) => tables.push(table),
                Err(found) => row_errors.extend(found),
            }
        }
        SyntaxErrors(row_errors).into_result()?;
        if let Some(first_table_line) = first_table_line {
            reject_late_mod(graph, node, first_table_line)?;
        }
        self.tables.extend(tables);
        self.texts.push((source.label.clone(), source.text.to_string()));
        Ok(())
    }
}

fn reject_late_mod(graph: &SourceGraph, node: u32, first_table_line: usize) -> Result<(), SyntaxError> {
    let Some(late) = graph.children_of(node).find(|child| (child.site.line as usize) > first_table_line)
    else {
        return Ok(());
    };
    let site = late.site;
    Err(SyntaxError::new(
        &graph.node(node).label,
        site.line as usize,
        (site.column as usize - 1, site.width as usize),
        "put `mod` before `table`",
    ))
}

impl<'a> Program<'a> {
    pub fn tables(&self) -> Vec<Table<'a>> {
        self.tables.clone()
    }

    pub fn row_count(&self) -> usize {
        self.tables().iter().map(|table| table.rows.len()).sum()
    }

    pub fn sources(&self) -> Vec<(&str, &str)> {
        self.texts.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect()
    }

    pub fn lint(&self) -> Vec<Diagnostic> {
        generate_lint::lint(&self.tables(), &self.id_columns)
    }

    pub fn rust_source(&self) -> RustSplit {
        generate_emit::rust_source(&self.tables())
    }
}

pub fn load<'a>(
    store: Store<'a>,
    reader: Reader,
    tree: &SourceTree<'_>,
    classes: &ClassProgram,
) -> Result<Program<'a>, SyntaxErrors> {
    let graph = load_graph(reader, tree)?;
    let root = graph.node(0).label.clone();
    let mut loader = Loader {
        id_columns: IdColumns::default(),
        classes,
        store,
        tables: Vec::new(),
        texts: Vec::new(),
        errors: SyntaxErrors::default(),
    };
    loader.add(&graph, 0);
    loader.errors.into_result()?;
    check_unique(&loader.id_columns, &loader.tables)?;
    check_generated_names(&loader.id_columns, &loader.tables)?;
    check_calls(&loader.tables)?;
    check_call_cycles(&loader.id_columns, &loader.tables)?;
    Ok(Program { root, tables: loader.tables, texts: loader.texts, id_columns: loader.id_columns })
}
