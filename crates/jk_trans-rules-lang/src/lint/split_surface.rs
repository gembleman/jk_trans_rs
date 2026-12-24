use super::{Rule, diag, slot_key_values};
use crate::diag::{Diagnostic, ProofStatus, Severity};
use crate::rewrite_ir::{ActionIR, EditPlanIR, RewriteIR, SlotActionIR, StageKind, TextKey, TextValueIR};

const CODE: &str = "source-surface-literal";

struct Rewrite {
    last: usize,
    joined: String,
}

fn chain<'v>(view: &'v RewriteIR<'v>, head: &'v SlotActionIR) -> Vec<&'v SlotActionIR> {
    std::iter::once(head).chain(view.slice(head.later)).collect()
}

fn literal_surface(view: &RewriteIR, plan: &EditPlanIR) -> Option<String> {
    match plan.surface {
        TextValueIR::Literal(text) => Some(view.text(text).to_string()),
        _ => None,
    }
}

fn literal_concat(view: &RewriteIR, pieces: &[EditPlanIR]) -> Option<String> {
    pieces.iter().map(|piece| literal_surface(view, piece)).collect()
}

fn rewrite_of(row: &Rule, index: usize, action: ActionIR) -> Option<Rewrite> {
    let view = row.view;
    let local = |last: crate::rewrite_ir::SlotId| (last.0 - row.rule.slots.start) as usize;
    match action {
        ActionIR::Edit(id) => Some(Rewrite { last: index, joined: literal_surface(view, &view.edits[id.0 as usize])? }),
        ActionIR::Merge { last, edit, .. } => Some(Rewrite { last: local(last), joined: literal_surface(view, &view.edits[edit.0 as usize])? }),
        ActionIR::Split { last, pieces } => Some(Rewrite { last: local(last), joined: literal_concat(view, view.slice(pieces))? }),
        _ => None,
    }
}

fn fixed_surfaces(row: &Rule, first: usize, last: usize) -> Option<Vec<String>> {
    let mut joined = vec![String::new()];
    for slot in row.slots.get(first..=last)? {
        let values = slot_key_values(row.view, slot, TextKey::Surface)?;
        joined = joined.iter().flat_map(|head| values.iter().map(move |value| format!("{head}{value}"))).collect();
    }
    Some(joined)
}

fn rule_diagnostics(row: &Rule) -> Vec<Diagnostic> {
    let view = row.view;
    if row.rule.stage != StageKind::Analysis {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (index, head) in row.actions.iter().enumerate() {
        let Some(head) = head else { continue };
        for case in chain(view, head) {
            let Some(rewrite) = rewrite_of(row, index, case.action) else { continue };
            let matches = fixed_surfaces(row, index, rewrite.last)
                .is_some_and(|values| values.iter().all(|value| *value == rewrite.joined));
            if !matches {
                let message = format!("surface literal `{}` of an analysis rule is not guaranteed to equal the matched source surface: fix the target slot surface to that one value or slice the source with `$name.s[a:b]` (the lemma is `l=`)", rewrite.joined);
                found.push(diag(CODE, Severity::Error, ProofStatus::Proven, row, message));
            }
        }
    }
    found
}

pub fn diagnostics<'v>(view: &'v RewriteIR<'v>) -> Vec<Diagnostic> {
    view.rules.iter().map(|rule| Rule::new(view, rule)).flat_map(|row| rule_diagnostics(&row)).collect()
}
