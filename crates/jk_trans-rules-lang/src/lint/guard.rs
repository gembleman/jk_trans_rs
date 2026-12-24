use super::{Bound, Cell, Combo, Compiled, Polarity, Rule, diag};
use crate::diag::{Diagnostic, ProofStatus, Severity};
use crate::rewrite_ir::{GuardIR, RewriteIR, SliceId, SlotActionIR, TermIR};

const UNREACHABLE: &str = "guard-unreachable";
const SHADOWED: &str = "guard-shadowed";
const ALWAYS: &str = "guard-always";

struct Held {
    terms: SliceId<TermIR>,
    negated: bool,
}

fn never_together(view: &RewriteIR<'_>, held: &[Held]) -> bool {
    let mut combo = Combo::default();
    for part in held {
        let mut compiled = Compiled::new(view);
        let formula = compiled.alts(view.slice(part.terms), 0);
        compiled.push(formula, Cell::Slot(0), None);
        let polarity = if part.negated { Polarity::Negated } else { Polarity::Holds };
        combo.add(&compiled, None, polarity, Bound::Upper);
    }
    combo.solve().is_absent()
}

fn chain<'v>(view: &'v RewriteIR<'v>, head: &'v SlotActionIR) -> Vec<&'v SlotActionIR> {
    std::iter::once(head).chain(view.slice(head.later)).collect()
}

fn case_diagnostic(row: &Rule, slot_terms: SliceId<TermIR>, guard: Held, earlier: &[Held]) -> Option<Diagnostic> {
    let view = row.view;
    let slot = Held { terms: slot_terms, negated: false };
    let positive = || Held { terms: guard.terms, negated: false };
    if never_together(view, &[Held { terms: slot.terms, negated: false }, positive()]) {
        let message = "`if` condition does not overlap the slot condition, so this line is unused".to_string();
        return Some(diag(UNREACHABLE, Severity::Error, ProofStatus::Proven, row, message));
    }
    let mut shadow = vec![Held { terms: slot.terms, negated: false }, positive()];
    shadow.extend(earlier.iter().map(|held| Held { terms: held.terms, negated: true }));
    if !earlier.is_empty() && never_together(view, &shadow) {
        let message = "`if` condition is shadowed by the `if` condition of an earlier line, so this line is unused".to_string();
        return Some(diag(SHADOWED, Severity::Warning, ProofStatus::Proven, row, message));
    }
    if never_together(view, &[slot, Held { terms: guard.terms, negated: true }]) {
        let message = "`if` condition is always true within the slot condition, same as no condition".to_string();
        return Some(diag(ALWAYS, Severity::Warning, ProofStatus::Proven, row, message));
    }
    None
}

fn rule_diagnostics(row: &Rule) -> Vec<Diagnostic> {
    let mut found = Vec::new();
    for head in row.actions.iter().flatten() {
        let mut earlier: Vec<(usize, Held)> = Vec::new();
        for case in chain(row.view, head) {
            let Some(GuardIR::Cond { slot, terms }) = case.guard else { continue };
            let local = (slot.0 - row.rule.slots.start) as usize;
            let Some(source) = row.slots.get(local) else { continue };
            let before: Vec<Held> = earlier
                .iter()
                .filter(|(seen, _)| *seen == local)
                .map(|(_, held)| Held { terms: held.terms, negated: false })
                .collect();
            found.extend(case_diagnostic(row, source.terms, Held { terms, negated: false }, &before));
            earlier.push((local, Held { terms, negated: false }));
        }
    }
    found
}

pub fn diagnostics<'v>(view: &'v RewriteIR<'v>) -> Vec<Diagnostic> {
    view.rules.iter().map(|rule| Rule::new(view, rule)).flat_map(|row| rule_diagnostics(&row)).collect()
}
