use super::{Cell, Origin, Rule, diag};
use crate::diag::{Diagnostic, ProofStatus, Severity};
use crate::rewrite_ir::{CondIR, CondRange, PredicateIR, RewriteIR, TermIR, TextKey};

const GENERAL_VARIANT: &str = "一般";
const CODE: &str = "general-form";
fn general_spelling<'v>(view: &'v RewriteIR<'v>, cond: &CondIR) -> Option<&'v str> {
    match cond.pred {
        PredicateIR::Compare { key: TextKey::Form, values } => {
            view.slice(values).iter().map(|pat| view.text(pat.text)).find(|text| text.ends_with(GENERAL_VARIANT))
        }
        PredicateIR::Contains { key: TextKey::Form, needles } => {
            view.slice(needles).iter().map(|&needle| view.text(needle)).find(|text| text.contains(GENERAL_VARIANT))
        }
        _ => None,
    }
}

fn warning(row: &Rule, origin: &Origin, index: usize, cell: Cell, place: Option<CondRange>, spelling: &str) -> Option<Diagnostic> {
    let (span, written) = origin.locate(index, cell, place, "variant spelling condition");
    if !written.contains(spelling) {
        return None;
    }
    let message = format!("condition uses the inflection variant spelling `{spelling}`: write it with a category prefix and fk (e.g. f=終止形 !fk=fused)");
    let mut found = diag(CODE, Severity::Warning, ProofStatus::Proven, row, message);
    found.primary_span = Some(span);
    Some(found)
}

fn alt_warnings(row: &Rule, origin: &Origin, index: usize, cell: Cell, alts: &[TermIR]) -> Vec<Diagnostic> {
    let view = row.view;
    let mut found = Vec::new();
    for term in alts {
        for cond in view.slice(term.conds).iter() {
            if let Some(spelling) = general_spelling(view, cond) {
                found.extend(warning(row, origin, index, cell, Some(cond.range), spelling));
            }
        }
    }
    found
}

fn reject_warnings(row: &Rule, origin: &Origin, index: usize) -> Vec<Diagnostic> {
    let view = row.view;
    let mut found = Vec::new();
    for (reject_index, reject) in view.slice(row.rule.rejects).iter().enumerate() {
        for atom in view.slice(reject.atoms) {
            let spellings = view.slice(atom.conds).iter().filter_map(|cond| general_spelling(view, cond));
            found.extend(spellings.filter_map(|spelling| warning(row, origin, index, Cell::Not(reject_index), None, spelling)));
        }
    }
    found
}

fn row_warnings(row: &Rule, origin: &Origin, index: usize) -> Vec<Diagnostic> {
    let view = row.view;
    let mut found = Vec::new();
    for (slot, item) in row.slots.iter().enumerate() {
        found.extend(alt_warnings(row, origin, index, Cell::Slot(slot), view.slice(item.terms)));
    }
    found.extend(alt_warnings(row, origin, index, Cell::Left, view.slice(row.rule.left)));
    found.extend(alt_warnings(row, origin, index, Cell::Right, view.slice(row.rule.right)));
    found.extend(reject_warnings(row, origin, index));
    found
}

pub fn diagnostics<'v>(view: &'v RewriteIR<'v>, origin: &Origin) -> Vec<Diagnostic> {
    let rows = view.rules.iter().map(|rule| Rule::new(view, rule));
    rows.enumerate().flat_map(|(index, row)| row_warnings(&row, origin, index)).collect()
}
