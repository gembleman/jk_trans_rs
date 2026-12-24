use std::collections::HashMap;

use jk_trans_rules_ir::text_ir::{
    AtomIR, AtomKindIR, CharSetIR, ElementIR, LookIR, ResultPartIR, RowIR, TableRoleIR, TextTableIR,
};
use jk_trans_text::nfkc;

use crate::diag::{Diagnostic, IdColumns, RowSite, Span};

const CALL_CYCLE_CODE: &str = "text-call-cycle";
const CALL_CYCLE_MESSAGE: &str = "consuming call `@table` is cyclic (self and mutual references are allowed only as peek calls)";
const LEFT_RECURSION_CODE: &str = "text-left-recursion";
const LEFT_RECURSION_MESSAGE: &str = "a table call returns to itself without a consuming atom (a required consuming atom must come before a recursive call)";

fn set_texts<'a>(set: &CharSetIR<'a>, found: &mut Vec<&'a str>) {
    match set {
        CharSetIR::Class(_) => {}
        CharSetIR::Chars(chars) => found.push(*chars),
        CharSetIR::Except(kept, removed) => {
            set_texts(kept, found);
            set_texts(removed, found);
        }
    }
}

fn atom_texts<'a>(atom: &AtomIR<'a>, found: &mut Vec<&'a str>) {
    match atom.kind {
        AtomKindIR::Text(text) => found.push(text),
        AtomKindIR::Set(set) => set_texts(&set, found),
        AtomKindIR::Call(_) => {}
    }
}

fn look_texts<'a>(look: &LookIR<'a>, found: &mut Vec<&'a str>) {
    match look {
        LookIR::Peek { atoms, .. } => atoms.iter().for_each(|atom| atom_texts(atom, found)),
        LookIR::Cond { cond, .. } => {
            cond.alts.iter().flat_map(|alt| alt.iter()).for_each(|inner| look_texts(inner, found));
        }
    }
}

fn row_texts<'a>(row: &RowIR<'a>) -> Vec<&'a str> {
    let mut found = Vec::new();
    for element in row.elements {
        match element {
            ElementIR::Take(atom) => atom_texts(atom, &mut found),
            ElementIR::Look(look) => look_texts(look, &mut found),
        }
    }
    for part in row.result {
        if let ResultPartIR::Text(text) = part {
            found.push(*text);
        }
    }
    found
}

fn requires_gate(atom: &AtomIR, gate: &[&str]) -> bool {
    if atom.is_optional() {
        return false;
    }
    match atom.kind {
        AtomKindIR::Text(text) => gate.iter().any(|literal| text.contains(literal)),
        AtomKindIR::Set(CharSetIR::Chars(chars)) => {
            chars.chars().all(|member| gate.iter().any(|literal| literal.chars().eq([member])))
        }
        AtomKindIR::Set(_) | AtomKindIR::Call(_) => false,
    }
}

fn consumes_gate(row: &RowIR, gate: &[&str]) -> bool {
    row.elements.iter().any(|element| match element {
        ElementIR::Take(atom) => requires_gate(atom, gate),
        ElementIR::Look(_) => false,
    })
}

fn unnormalized(texts: &[&str]) -> Vec<String> {
    texts
        .iter()
        .filter(|text| nfkc::normalize_key(text) != **text)
        .map(|text| format!("{text:?}"))
        .collect()
}

fn row_site<'a>(ids: &IdColumns, row: &RowIR<'a>) -> RowSite<'a> {
    ids.site(row.id, row.origin)
}

fn table_site<'a>(ids: &IdColumns, table: &TextTableIR<'a>) -> RowSite<'a> {
    ids.site(table.id, table.origin)
}

fn consumed_calls(row: &RowIR, target: usize) -> usize {
    row.elements
        .iter()
        .filter(|element| matches!(element, ElementIR::Take(atom) if atom.call_table() == Some(target)))
        .count()
}

fn result_reference_diagnostics(ids: &IdColumns, tables: &[TextTableIR], row: &RowIR) -> Vec<Diagnostic> {
    let site = row_site(ids, row);
    let mut diagnostics = Vec::new();
    for part in row.result {
        let ResultPartIR::Call(target) = part else { continue };
        let count = consumed_calls(row, *target);
        if count != 1 {
            let message = format!(
                "table call `@{}` pointed to by the result appears {count} times as a consuming call in the pattern (it must be exactly once)",
                tables[*target].id
            );
            diagnostics.push(Diagnostic::proven_row("text-result-ref", site, "", message));
        }
    }
    diagnostics
}

fn gate_diagnostic(ids: &IdColumns, table: &TextTableIR, row: &RowIR) -> Option<Diagnostic> {
    let TableRoleIR::Top { gate, .. } = table.role else { return None };
    if consumes_gate(row, gate) {
        return None;
    }
    let message = format!("the row does not necessarily consume the gate character ({})", gate.join("·"));
    Some(Diagnostic::proven_row("text-gate", row_site(ids, row), "", message))
}

fn row_diagnostics(ids: &IdColumns, tables: &[TextTableIR], table: &TextTableIR, row: &RowIR) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let site = row_site(ids, row);
    diagnostics.extend(gate_diagnostic(ids, table, row));
    diagnostics.extend(result_reference_diagnostics(ids, tables, row));
    let unstable = unnormalized(&row_texts(row));
    if !unstable.is_empty() {
        let message = format!("the surface character is not in NFKC normal form or is an old-form kanji, so it cannot match normalized input: {}", unstable.join(" "));
        diagnostics.push(Diagnostic::proven_row("text-nfkc", site, "", message));
    }
    diagnostics
}

fn table_diagnostics(ids: &IdColumns, table: &TextTableIR) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let site = table_site(ids, table);
    if table.rows.is_empty() {
        let message = "table without rows".to_string();
        diagnostics.push(Diagnostic::proven_row("text-empty", site, "", message));
    }
    let gate: &[&str] = match table.role {
        TableRoleIR::Top { gate, .. } => gate,
        TableRoleIR::Part => &[],
    };
    let unstable = unnormalized(gate);
    if !unstable.is_empty() {
        let message = format!("the gate character is not in NFKC normal form or is an old-form kanji: {}", unstable.join(" "));
        diagnostics.push(Diagnostic::proven_row("text-nfkc", site, "", message));
    }
    diagnostics
}

struct CallEdge {
    to: usize,
    consumed: bool,
    progressing: bool,
}

fn look_edges(look: &LookIR, progressing: bool, edges: &mut Vec<CallEdge>) {
    match look {
        LookIR::Peek { atoms, .. } => {
            let mut progressing = progressing;
            for atom in *atoms {
                if let Some(to) = atom.call_table() {
                    edges.push(CallEdge { to, consumed: false, progressing });
                }
                progressing |= !atom.is_optional();
            }
        }
        LookIR::Cond { cond, .. } => {
            for inner in cond.alts.iter().flat_map(|alt| alt.iter()) {
                look_edges(inner, progressing, edges);
            }
        }
    }
}

fn row_edges(row: &RowIR) -> Vec<CallEdge> {
    let mut edges = Vec::new();
    let mut progressing = false;
    for element in row.elements {
        match element {
            ElementIR::Take(atom) => {
                if let Some(to) = atom.call_table() {
                    edges.push(CallEdge { to, consumed: true, progressing });
                }
                progressing |= !atom.is_optional();
            }
            ElementIR::Look(look) => look_edges(look, progressing, &mut edges),
        }
    }
    edges
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Visit {
    Open,
    Done,
}

fn cycle_through(node: usize, adjacent: &[Vec<usize>], visits: &mut [Option<Visit>]) -> Option<usize> {
    match visits[node] {
        Some(Visit::Open) => return Some(node),
        Some(Visit::Done) => return None,
        None => {}
    }
    visits[node] = Some(Visit::Open);
    for next in &adjacent[node] {
        if let Some(found) = cycle_through(*next, adjacent, visits) {
            return Some(found);
        }
    }
    visits[node] = Some(Visit::Done);
    None
}

fn cycle_member(adjacent: &[Vec<usize>]) -> Option<usize> {
    let mut visits: Vec<Option<Visit>> = vec![None; adjacent.len()];
    (0..adjacent.len()).find_map(|node| cycle_through(node, adjacent, &mut visits))
}

fn call_graph(tables: &[TextTableIR], keep: impl Fn(&CallEdge) -> bool) -> Vec<Vec<usize>> {
    tables
        .iter()
        .map(|table| {
            let edges = table.rows.iter().flat_map(row_edges);
            let mut targets: Vec<usize> = edges.filter(&keep).map(|edge| edge.to).collect();
            targets.sort_unstable();
            targets.dedup();
            targets
        })
        .collect()
}

type CallCheck = (&'static str, &'static str, fn(&CallEdge) -> bool);

fn call_diagnostics(ids: &IdColumns, tables: &[TextTableIR]) -> Vec<Diagnostic> {
    let checks: [CallCheck; 2] = [
        (CALL_CYCLE_CODE, CALL_CYCLE_MESSAGE, |edge| edge.consumed),
        (LEFT_RECURSION_CODE, LEFT_RECURSION_MESSAGE, |edge| !edge.progressing),
    ];
    let mut diagnostics = Vec::new();
    for (code, message, keep) in checks {
        if let Some(index) = cycle_member(&call_graph(tables, keep)) {
            let site = table_site(ids, &tables[index]);
            let message = format!("{}: {message}", site.id);
            diagnostics.push(Diagnostic::proven_row(code, site, "", message));
        }
    }
    diagnostics
}

fn shared_id(
    site: RowSite<'_>,
    tables: &HashMap<String, (String, usize)>,
    table_ids: &IdColumns,
) -> Option<Diagnostic> {
    let (file, line) = tables.get(site.id)?;
    let message = format!("ID `{}` is also in {file}:{line}", site.id);
    let mut diagnostic = Diagnostic::proven_row("text-id", site, "", message);
    diagnostic.related_spans.push(Span {
        file: file.clone(),
        line: *line,
        column: table_ids.at_line(file, *line),
        field: String::new(),
        offset: None,
        len: site.id.len(),
        note: "the same ID is in tables".to_string(),
        file_only: false,
    });
    Some(diagnostic)
}

pub(crate) fn shared_ids(
    ids: &IdColumns,
    text: &[TextTableIR],
    tables: &HashMap<String, (String, usize)>,
    table_ids: &IdColumns,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for table in text {
        diagnostics.extend(shared_id(table_site(ids, table), tables, table_ids));
        for row in table.rows {
            diagnostics.extend(shared_id(row_site(ids, row), tables, table_ids));
        }
    }
    diagnostics
}

pub(crate) fn lint(ids: &IdColumns, tables: &[TextTableIR]) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for table in tables {
        diagnostics.extend(table_diagnostics(ids, table));
        for row in table.rows {
            diagnostics.extend(row_diagnostics(ids, tables, table, row));
        }
    }
    diagnostics.extend(call_diagnostics(ids, tables));
    diagnostics
}
