use crate::diag::{Diagnostic, IdColumns};
use crate::cond_parse::LEMMA_TAG_SEPARATOR;
use crate::generate_lint::frames_within;
use crate::lint::lemma_base_text;
use jk_trans_rules_ir::table_ir::{
    AtomIR, CellIR, CellShape, ColumnRole, CondIR, CoverForm, Key, Pat, PatMode, PositionIR, Quantifier, ResultIR, RowIR,
    SelectPolicy, TableIR, TestIR, TextKey,
};
use jk_trans_rules_ir::form_set::FormSet;
use jk_trans_text::symbol_table::untagged_of;
use std::collections::BTreeSet;
use std::cmp::Ordering;

type Term<'a> = &'a [AtomIR<'a>];

fn is_literal(mode: PatMode) -> bool {
    matches!(mode, PatMode::Equal | PatMode::Exact)
}

fn matches_tagged_forms(key: Key, pat: &Pat) -> bool {
    key == Key::Text(TextKey::Lemma) && pat.mode == PatMode::Equal && !pat.text.contains(LEMMA_TAG_SEPARATOR)
}

fn tagged_form_starts_with(headword: &str, prefix: &str) -> bool {
    prefix.strip_prefix(headword).is_some_and(|rest| rest.starts_with(LEMMA_TAG_SEPARATOR))
}

fn pat_within(key: Key, inner: &Pat, outer: &Pat) -> bool {
    match (inner.mode, outer.mode) {
        (_, PatMode::Suffix) if matches_tagged_forms(key, inner) => false,
        (mode, PatMode::Prefix) if is_literal(mode) || mode == PatMode::Prefix => inner.text.starts_with(outer.text),
        (mode, PatMode::Suffix) if is_literal(mode) || mode == PatMode::Suffix => inner.text.ends_with(outer.text),
        (inner_mode, outer_mode) => inner_mode == outer_mode && is_literal(inner_mode) && inner.text == outer.text,
    }
}

pub(crate) fn lemma_literals_meet(left: &str, right: &str) -> bool {
    left == right || untagged_of(left) == right || untagged_of(right) == left
}

fn pat_disjoint_oriented(key: Key, left: &Pat, right: &Pat) -> bool {
    match (left.mode, right.mode) {
        (PatMode::Equal, PatMode::Equal) if key == Key::Text(TextKey::Lemma) => {
            !lemma_literals_meet(left.text, right.text)
        }
        (_, PatMode::Suffix) if matches_tagged_forms(key, left) => false,
        (_, PatMode::Prefix) if matches_tagged_forms(key, left) => {
            !left.text.starts_with(right.text) && !tagged_form_starts_with(left.text, right.text)
        }
        (mode, PatMode::Prefix) if is_literal(mode) => !left.text.starts_with(right.text),
        (mode, PatMode::Suffix) if is_literal(mode) => !left.text.ends_with(right.text),
        (left_mode, right_mode) if left_mode == right_mode && is_literal(left_mode) => left.text != right.text,
        (PatMode::Prefix, PatMode::Prefix) => !left.text.starts_with(right.text) && !right.text.starts_with(left.text),
        (PatMode::Suffix, PatMode::Suffix) => !left.text.ends_with(right.text) && !right.text.ends_with(left.text),
        _ => false,
    }
}

fn pat_disjoint(key: Key, left: &Pat, right: &Pat) -> bool {
    pat_disjoint_oriented(key, left, right) || pat_disjoint_oriented(key, right, left)
}

pub(crate) fn host_order_column(table: &TableIR) -> Option<usize> {
    table.policies.iter().find_map(|policy| match policy {
        SelectPolicy::HostOrder { column } => Some(usize::from(*column)),
        _ => None,
    })
}

fn is_multi_valued(key: Key) -> bool {
    matches!(key, Key::SemClass | Key::SemClassSuffix | Key::SemClassSurface | Key::NounClass | Key::NounFacet | Key::WlspCode | Key::Extern)
}

fn atom_implies(known: &AtomIR, wanted: &AtomIR) -> bool {
    match (known.test, wanted.test, known.negated, wanted.negated) {
        (TestIR::Field { key: left, patterns: known_pats }, TestIR::Field { key: right, patterns: wanted_pats }, known_neg, wanted_neg)
            if left == right =>
        {
            match (known_neg, wanted_neg) {
                (false, false) => known_pats.iter().all(|pat| wanted_pats.iter().any(|other| pat_within(left, pat, other))),
                (true, true) => wanted_pats.iter().all(|pat| known_pats.iter().any(|other| pat_within(left, pat, other))),
                (false, true) => {
                    !is_multi_valued(left)
                        && known_pats.iter().all(|pat| wanted_pats.iter().all(|other| pat_disjoint(left, pat, other)))
                }
                (true, false) => false,
            }
        }
        (TestIR::Form(known_set), TestIR::Form(wanted_set), known_neg, wanted_neg) => match (known_neg, wanted_neg) {
            (false, false) => known_set.is_subset_of(wanted_set),
            (true, true) => wanted_set.is_subset_of(known_set),
            (false, true) => known_set.is_disjoint_from(wanted_set),
            (true, false) => false,
        },
        (TestIR::Fact(known_value), TestIR::Fact(wanted_value), known_neg, wanted_neg) => {
            known_value == wanted_value && known_neg == wanted_neg
        }
        (TestIR::Contains { key: left, texts: known_texts }, TestIR::Contains { key: right, texts: wanted_texts }, known_neg, wanted_neg)
            if left == right =>
        {
            match (known_neg, wanted_neg) {
                (false, false) => known_texts.iter().all(|text| wanted_texts.iter().any(|other| text.contains(other))),
                (true, true) => wanted_texts.iter().all(|text| known_texts.iter().any(|other| text.contains(other))),
                _ => false,
            }
        }
        (TestIR::Field { key: left, patterns }, TestIR::Contains { key: right, texts }, false, false) if left == Key::Text(right) => {
            patterns.iter().all(|pat| texts.iter().any(|text| pat.text.contains(text)))
        }
        (
            TestIR::Field { key: Key::Text(TextKey::Lemma), patterns: known_pats },
            TestIR::Field { key: Key::Text(TextKey::LemmaBase), patterns: wanted_pats },
            false,
            false,
        ) => {
            known_pats.iter().all(|pat| {
                is_literal(pat.mode) && wanted_pats.iter().any(|other| is_literal(other.mode) && other.text == lemma_base_text(pat.text))
            })
        }
        (TestIR::NoToken, TestIR::NoToken, known_neg, wanted_neg) => known_neg == wanted_neg,
        (TestIR::NoToken, _, false, true) | (_, TestIR::NoToken, false, true) => true,
        _ => false,
    }
}

pub(crate) const CONTRADICTORY_CONDITION: &str = "contradictory condition: no input matches";

fn flipped<'a>(atom: &AtomIR<'a>) -> AtomIR<'a> {
    AtomIR { negated: !atom.negated, test: atom.test }
}

fn term_implies(known: &[AtomIR], wanted: &[AtomIR]) -> bool {
    wanted.iter().all(|atom| known.iter().any(|candidate| atom_implies(candidate, atom)))
}

fn term_contradictory(term: &[AtomIR]) -> bool {
    let excluded = |index: usize, atom: &AtomIR| {
        let others = term.iter().enumerate().filter(|(other, _)| *other != index);
        others.map(|(_, other)| other).any(|other| atom_implies(atom, &flipped(other)) || atom_implies(other, &flipped(atom)))
    };
    let every_choice_excluded = term.iter().enumerate().any(|(index, atom)| match atom.test {
        TestIR::Field { key, patterns } if !atom.negated && !patterns.is_empty() => patterns.iter().all(|pat| {
            let choice = TestIR::Field { key, patterns: std::slice::from_ref(pat) };
            excluded(index, &AtomIR { negated: false, test: choice })
        }),
        _ => excluded(index, atom),
    });
    every_choice_excluded || forms_exhausted(term)
}

fn forms_exhausted(term: &[AtomIR]) -> bool {
    let mut allowed: Option<FormSet> = None;
    for atom in term {
        let TestIR::Form(set) = atom.test else { continue };
        let set = if atom.negated { set.complement() } else { set };
        allowed = Some(allowed.map_or(set, |known| known.intersection(set)));
    }
    allowed.is_some_and(FormSet::is_empty)
}

pub(crate) fn conjunction_contradictory(conds: &[CondIR]) -> bool {
    conflicting_choices(&mut Vec::new(), conds).is_some()
}

fn conflicting_choices<'a>(chosen: &mut Vec<Term<'a>>, conds: &[CondIR<'a>]) -> Option<BTreeSet<usize>> {
    let (first, rest) = conds.split_first()?;
    let depth = chosen.len();
    let mut blamed = BTreeSet::new();
    for term in terms_of(first) {
        chosen.push(term);
        let conflict = match term_contradictory(&chosen.concat()) {
            true => Some(smallest_conflict(chosen)),
            false => conflicting_choices(chosen, rest),
        };
        chosen.pop();
        let conflict = conflict?;
        if !conflict.contains(&depth) {
            return Some(conflict);
        }
        blamed.extend(conflict);
    }
    blamed.remove(&depth);
    Some(blamed)
}

fn smallest_conflict(chosen: &[Term]) -> BTreeSet<usize> {
    let mut needed: BTreeSet<usize> = (0..chosen.len()).collect();
    for at in 0..chosen.len() {
        needed.remove(&at);
        let others: Vec<Term> = needed.iter().map(|&at| chosen[at]).collect();
        if !term_contradictory(&others.concat()) {
            needed.insert(at);
        }
    }
    needed
}

pub(crate) fn terms_of<'a>(cond: &CondIR<'a>) -> Vec<Term<'a>> {
    if cond.terms.is_empty() { vec![&[][..]] } else { cond.terms.to_vec() }
}

pub(crate) fn cond_contradictory(cond: &CondIR) -> bool {
    terms_of(cond).iter().all(|term| term_contradictory(term))
}

fn cond_implies(known: &CondIR, wanted: &CondIR) -> bool {
    let wanted_terms = terms_of(wanted);
    terms_of(known)
        .iter()
        .filter(|term| !term_contradictory(term))
        .all(|term| wanted_terms.iter().any(|other| term_implies(term, other)))
}

fn cell_contradictory(cell: &CellIR) -> bool {
    match cell {
        CellIR::Sequence(positions) => positions.iter().any(|position| cond_contradictory(&position.cond)),
        CellIR::Window(steps) => steps.iter().any(|step| step.token_required() && cond_contradictory(&step.cond)),
        CellIR::Token(cond) | CellIR::Facts(cond) | CellIR::Chain(Quantifier::Any, cond) => cond_contradictory(cond),
        CellIR::Enum(values) => values.is_empty(),
        CellIR::Surface(texts) => texts.is_empty(),
        CellIR::Chain(..) | CellIR::Frames(_) | CellIR::Free => false,
    }
}

fn position_implies(known: &PositionIR, wanted: &PositionIR) -> bool {
    (known.adjacent || !wanted.adjacent) && cond_implies(&known.cond, &wanted.cond)
}

fn cell_implies(known: &CellIR, wanted: &CellIR) -> bool {
    match (known, wanted) {
        (_, CellIR::Free) => true,
        (CellIR::Surface(left), CellIR::Surface(right)) => left.iter().all(|text| right.contains(text)),
        (CellIR::Sequence(left), CellIR::Sequence(right)) => {
            left.len() >= right.len() && right.iter().zip(*left).all(|(wanted, known)| position_implies(known, wanted))
        }
        (CellIR::Token(left), CellIR::Token(right)) | (CellIR::Facts(left), CellIR::Facts(right)) => {
            cond_implies(left, right)
        }
        (CellIR::Chain(left_quantifier, left), CellIR::Chain(right_quantifier, right)) if left_quantifier == right_quantifier => {
            match left_quantifier {
                Quantifier::Any | Quantifier::All => cond_implies(left, right),
                Quantifier::NoneOf => cond_implies(right, left),
            }
        }
        (CellIR::Frames(left), CellIR::Frames(right)) => frames_within((left, true), (right, true)),
        (CellIR::Enum(left), CellIR::Enum(right)) => left.iter().all(|value| right.contains(value)),
        _ => false,
    }
}

fn tokens_consumed(row: &RowIR, column: u8) -> usize {
    match row.cells[usize::from(column)] {
        CellIR::Sequence(positions) => positions.len(),
        _ => 0,
    }
}

pub(crate) fn section_position(row: &RowIR, order: &[u8]) -> usize {
    order.iter().position(|section| Some(*section) == row.result.section()).unwrap_or(order.len())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Precedence {
    Always,
    WithinHostRank,
    Never,
}

fn precedence(table: &TableIR, earlier: &RowIR, later: &RowIR) -> Precedence {
    let mut ranked_by_host = false;
    for policy in table.policies {
        let ordering = match policy {
            SelectPolicy::LongestTokens { column } => tokens_consumed(earlier, *column).cmp(&tokens_consumed(later, *column)),
            SelectPolicy::Sections { order } => section_position(earlier, order).cmp(&section_position(later, order)),
            SelectPolicy::GroupOrder => earlier.group.cmp(&later.group),
            SelectPolicy::HostOrder { .. } => {
                ranked_by_host = true;
                continue;
            }
            SelectPolicy::FileOrder | SelectPolicy::Unique => continue,
        };
        let decided_by_group = matches!(policy, SelectPolicy::GroupOrder) && ordering == Ordering::Less;
        match ordering {
            Ordering::Equal => {}
            Ordering::Less if decided_by_group && !ranked_by_host => return Precedence::Always,
            Ordering::Less | Ordering::Greater => return Precedence::Never,
        }
    }
    if ranked_by_host { Precedence::WithinHostRank } else { Precedence::Always }
}

fn is_fallback_host(table: &TableIR, column: usize, cell: &CellIR) -> bool {
    let CellShape::Enum(kind) = table.columns[column].shape else { return false };
    let last = kind.variant_names().len() - 1;
    matches!(cell, CellIR::Enum(values) if values.iter().any(|value| usize::from(value.index) == last))
}

fn same_run(left: &CellIR, right: &CellIR) -> bool {
    match (left, right) {
        (CellIR::Sequence(left), CellIR::Sequence(right)) => left.len() == right.len(),
        (CellIR::Surface(left), CellIR::Surface(right)) => left == right,
        _ => false,
    }
}

fn derived_after(shape: CellShape) -> Option<usize> {
    match shape {
        CellShape::OptionalToken { after } | CellShape::DerivedEnum { after, .. } => Some(usize::from(after)),
        _ => None,
    }
}

fn column_implies(table: &TableIR, index: usize, known: &RowIR, wanted: &RowIR) -> bool {
    let anchored = derived_after(table.columns[index].shape)
        .is_none_or(|after| same_run(&known.cells[after], &wanted.cells[after]));
    let shape = table.columns[index].shape;
    anchored && same_whole_length(shape, &known.cells[index], &wanted.cells[index])
        && cell_implies(&known.cells[index], &wanted.cells[index])
}

fn same_whole_length(shape: CellShape, known: &CellIR, wanted: &CellIR) -> bool {
    match (shape, known, wanted) {
        (CellShape::WholeTokens, CellIR::Sequence(left), CellIR::Sequence(right)) => {
            left.len() == right.len()
        }
        _ => true,
    }
}

pub(crate) fn region_implies(table: &TableIR, known: &RowIR, wanted: &RowIR, host_fallback_covers: bool) -> bool {
    let selecting = |index: &usize| table.columns[*index].role != ColumnRole::Require;
    let host_column = host_order_column(table);
    let covered_by_fallback = |index: usize| {
        host_fallback_covers && host_column == Some(index) && is_fallback_host(table, index, &wanted.cells[index])
    };
    (0..table.columns.len())
        .filter(selecting)
        .all(|index| covered_by_fallback(index) || column_implies(table, index, known, wanted))
}

fn group_without_fallback(table: &TableIR, rows: &[RowIR]) -> bool {
    let Some(host_column) = host_order_column(table) else { return false };
    let is_key = |index: usize| matches!(table.columns[index].shape, CellShape::PrefixTokens);
    let unconditional = |row: &RowIR| {
        let selecting = |index: &usize| *index != host_column && table.columns[*index].role != ColumnRole::Require;
        let rest = (0..table.columns.len()).filter(selecting).filter(|index| !is_key(*index));
        let free = rest.into_iter().all(|index| matches!(row.cells[index], CellIR::Free));
        free && is_fallback_host(table, host_column, &row.cells[host_column])
    };
    let silent = |row: &RowIR| matches!(row.result, ResultIR::CoverForm(CoverForm::Sound));
    !rows.iter().all(silent) && !rows.iter().any(unconditional)
}

pub(crate) fn row_contradiction<'a>(table: &TableIR<'a>, row: &RowIR) -> Option<&'a str> {
    table.columns.iter().zip(row.cells).find(|(_, cell)| cell_contradictory(cell)).map(|(column, _)| column.name)
}

fn contradiction_diagnostic(ids: &IdColumns, row: &RowIR, column: &str) -> Diagnostic {
    let message = format!("contradictory row: the condition of column {column} matches no input");
    Diagnostic::proven_row("table-self-contradiction", ids.site(row.id, row.origin), column, message)
}

fn group_fallback_diagnostic(ids: &IdColumns, first: &RowIR) -> Diagnostic {
    let message = "no unconditional row in the group takes the last host candidate".to_string();
    Diagnostic::proven_row("table-group-fallback", ids.site(first.id, first.origin), "", message)
}

fn lint_table(ids: &IdColumns, table: &TableIR) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let unordered = table.policies.contains(&SelectPolicy::Unique);
    let contradictions: Vec<Option<&str>> = table.rows.iter().map(|row| row_contradiction(table, row)).collect();
    for (index, later) in table.rows.iter().enumerate() {
        if let Some(column) = contradictions[index] {
            diagnostics.push(contradiction_diagnostic(ids, later, column));
            continue;
        }
        if unordered {
            continue;
        }
        let blocker = table.rows[..index].iter().zip(&contradictions).find(|(earlier, contradiction)| {
            contradiction.is_none()
                && match precedence(table, earlier, later) {
                    Precedence::Always => region_implies(table, later, earlier, true),
                    Precedence::WithinHostRank => region_implies(table, later, earlier, false),
                    Precedence::Never => false,
                }
        });
        if let Some((earlier, _)) = blocker {
            diagnostics.push(Diagnostic::shadow_row("table-shadow", ids.site(earlier.id, earlier.origin), ids.site(later.id, later.origin)));
        }
    }
    diagnostics.extend(group_diagnostics(ids, table));
    diagnostics
}

fn group_diagnostics(ids: &IdColumns, table: &TableIR) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut start = 0;
    while start < table.rows.len() {
        let group = table.rows[start].group;
        let len = table.rows[start..].iter().take_while(|row| row.group == group).count();
        let rows = &table.rows[start..start + len];
        if group_without_fallback(table, rows) {
            diagnostics.push(group_fallback_diagnostic(ids, &rows[0]));
        }
        start += len;
    }
    diagnostics
}

pub fn lint(tables: &[TableIR], ids: &IdColumns) -> Vec<Diagnostic> {
    let tables = tables.iter().filter(|table| !crate::lexicon_rules::is_membership_table(table.id));
    tables.flat_map(|table| lint_table(ids, table)).collect()
}
