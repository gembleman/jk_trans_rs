use super::parallel;
use super::{
    Analysis, Bound, Combo, Compiled, Origin, Outcome, Polarity, Rule, SlotMap, Unreal, anchor_conflict, diag,
    with_text_unverifiable,
};
use crate::diag::{Diagnostic, ProofStatus, Severity};
use crate::ir_dump;
use crate::rewrite_ir::{QuantIR, RewriteIR};

const REALIZABLE_TRIES: usize = 30;
const ACT_REFERENCE_MARKERS: [&str; 5] = ["slot", "Left", "Right", "token", "last"];
const LONGEST_TIE_SHADOW: &str = "longest-tie-shadow";

struct Extent {
    min: usize,
    max: Option<usize>,
}

impl Extent {
    fn of(row: &Rule) -> Self {
        let mut extent = Extent { min: 0, max: Some(0) };
        for slot in row.slots {
            match slot.quant {
                QuantIR::One => {
                    extent.min += 1;
                    extent.max = extent.max.map(|max| max + 1);
                }
                QuantIR::Opt => extent.max = extent.max.map(|max| max + 1),
                QuantIR::GreedyBounded(limit) | QuantIR::LazyBounded(limit) => extent.max = extent.max.map(|max| max + usize::from(limit)),
                QuantIR::Greedy | QuantIR::Lazy => extent.max = None,
            }
        }
        extent
    }

    fn longer_than(&self, other: &Extent) -> bool {
        other.max.is_some_and(|max| self.min > max)
    }

    fn fixed(&self) -> bool {
        self.max == Some(self.min)
    }
}

struct ActLine {
    slot: usize,
    action: String,
}

impl ActLine {
    fn refers_to_slots(&self) -> bool {
        ACT_REFERENCE_MARKERS.iter().any(|marker| self.action.contains(marker))
    }

    fn same_effect(&self, other: &ActLine) -> bool {
        self.action == other.action && (self.slot == other.slot || !self.refers_to_slots())
    }
}

fn act_lines(view: &RewriteIR) -> Vec<Vec<ActLine>> {
    let mut rules: Vec<Vec<ActLine>> = Vec::new();
    for line in ir_dump::rewrite(view).lines() {
        if line.starts_with("rule ") {
            rules.push(Vec::new());
        } else if let Some(rest) = line.strip_prefix("  act ") {
            let Some((slot, action)) = rest.split_once(' ') else { continue };
            let Ok(slot) = slot.parse() else { continue };
            if let Some(current) = rules.last_mut() {
                current.push(ActLine { slot, action: action.to_string() });
            }
        }
    }
    rules
}

fn same_action(earlier: &[ActLine], later: &[ActLine]) -> bool {
    earlier.len() == later.len() && earlier.iter().zip(later).all(|(left, right)| left.same_effect(right))
}

enum Inclusion {
    Yes,
    No,
    Unknown,
}

enum Found {
    Model,
    Nothing,
    Unverifiable,
    Limit,
}

fn find_realizable(base: &Combo, texted: bool) -> Found {
    let mut combo = base.clone();
    combo.link_ni();
    for _ in 0..REALIZABLE_TRIES {
        match combo.solve() {
            Outcome::Limit => return Found::Limit,
            Outcome::Absent => return Found::Nothing,
            Outcome::Found(model) => match with_text_unverifiable(model.unrealizable(), texted) {
                Ok(()) => return Found::Model,
                Err(Unreal::Unverifiable(_)) => return Found::Unverifiable,
                Err(Unreal::Combination(lits)) => combo.block(&model, lits),
            },
        }
    }
    Found::Limit
}

fn refuted(inner: &Compiled, outer: &Compiled, texted: bool) -> Inclusion {
    let mut refute = Combo::default();
    refute.add(inner, None, Polarity::Holds, Bound::Lower);
    refute.add(outer, None, Polarity::Negated, Bound::Upper);
    match find_realizable(&refute, texted) {
        Found::Model => Inclusion::No,
        Found::Unverifiable | Found::Limit | Found::Nothing => Inclusion::Unknown,
    }
}

fn included(inner: &Compiled, outer: &Compiled, texted: bool) -> Inclusion {
    let mut proof = Combo::default();
    proof.add(inner, None, Polarity::Holds, Bound::Upper);
    proof.add(outer, None, Polarity::Negated, Bound::Lower);
    let exact = inner.exact() && outer.exact();
    match find_realizable(&proof, texted) {
        Found::Nothing => Inclusion::Yes,
        Found::Limit => Inclusion::Unknown,
        Found::Model if exact => Inclusion::No,
        Found::Unverifiable if exact => Inclusion::Unknown,
        Found::Model | Found::Unverifiable => refuted(inner, outer, texted),
    }
}

type RowSlot = (usize, usize);

#[derive(Clone, Copy)]
pub(super) enum Overlap {
    Found,
    Limit,
}

enum Contradiction {
    EqualSets,
    LaterSubset,
}

impl std::fmt::Display for Contradiction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Contradiction::EqualSets => "equal_sets",
            Contradiction::LaterSubset => "later_subset",
        })
    }
}

struct Context<'a, 'v> {
    analysis: &'a Analysis<'v>,
    rows: &'a [Rule<'v>],
    compiled: &'a SlotMap<'v>,
    slots: &'a [Vec<usize>],
    acts: Vec<Vec<ActLine>>,
}

impl<'v> Context<'_, 'v> {
    fn overlap(&self, earlier: RowSlot, later: RowSlot) -> Option<Overlap> {
        if anchor_conflict(&self.rows[later.0], later.1, &self.rows[earlier.0], earlier.1) {
            return None;
        }
        self.analysis.acts_overlap(later, earlier)
    }

    fn first_overlap(&self, earlier: usize, later: usize) -> Option<(RowSlot, RowSlot, Overlap)> {
        for &a in &self.slots[later] {
            for &b in &self.slots[earlier] {
                if let Some(found) = self.overlap((earlier, b), (later, a)) {
                    return Some(((earlier, b), (later, a), found));
                }
            }
        }
        None
    }

    fn contradiction(&self, earlier: RowSlot, later: RowSlot) -> Option<Contradiction> {
        if same_action(&self.acts[earlier.0], &self.acts[later.0]) {
            return None;
        }
        let (early_len, late_len) = (Extent::of(&self.rows[earlier.0]), Extent::of(&self.rows[later.0]));
        if early_len.longer_than(&late_len) || late_len.longer_than(&early_len) {
            return None;
        }
        if !(early_len.fixed() && late_len.fixed()) {
            return None;
        }
        let texted = self.rows[earlier.0].rule.texts.len > 0 || self.rows[later.0].rule.texts.len > 0;
        let (early, late) = (&self.compiled[&earlier], &self.compiled[&later]);
        match (included(early, late, texted), included(late, early, texted)) {
            (Inclusion::Yes, Inclusion::Yes) => Some(Contradiction::EqualSets),
            (Inclusion::No | Inclusion::Unknown, Inclusion::Yes) => Some(Contradiction::LaterSubset),
            _ => None,
        }
    }
}

pub(super) fn band_groups(rows: &[Rule]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        match groups.iter_mut().find(|group| rows[group[0]].band == row.band) {
            Some(group) => group.push(index),
            None => groups.push(vec![index]),
        }
    }
    groups
}

pub(super) fn longest_beaters(rows: &[Rule], group: &[usize], target: usize) -> Vec<usize> {
    let target_extent = Extent::of(&rows[target]);
    group
        .iter()
        .copied()
        .filter(|&rival| {
            let rival_extent = Extent::of(&rows[rival]);
            rival_extent.longer_than(&target_extent) || (rival < target && target_extent.max == Some(rival_extent.min))
        })
        .collect()
}

pub(super) fn longest_conflicts(analysis: &Analysis, view: &RewriteIR, origin: &Origin) -> Vec<(usize, Diagnostic)> {
    let rows = &analysis.rows;
    let context = Context { analysis, rows, compiled: &analysis.compiled, slots: &analysis.slots, acts: act_lines(view) };
    let pairs: Vec<(&[usize], usize)> = analysis
        .groups
        .iter()
        .filter(|group| origin.is_longest(rows[group[0]].band))
        .flat_map(|group| (0..group.len()).map(move |position| (group.as_slice(), position)))
        .collect();
    let found = parallel::map_in_order(&pairs, |&(group, position)| {
        let later = group[position];
        let mut found = Vec::new();
        for &earlier in &group[..position] {
            if analysis.contradictory(earlier) || analysis.contradictory(later) || context.slots[earlier].is_empty() || context.slots[later].is_empty() {
                continue;
            }
            let Some((early_at, late_at, Overlap::Found)) = context.first_overlap(earlier, later) else { continue };
            let Some(contradiction) = context.contradiction(early_at, late_at) else { continue };
            let place = &origin.rows[earlier];
            let message = format!(
                "earlier rule {}({}:{}) that can have the same length in the `select longest` band shadows this rule: at equal length file order wins, and this rule is a subset of the earlier rule ({})",
                rows[earlier].id, place.file, place.whole.line, contradiction
            );
            let mut diagnostic = diag(LONGEST_TIE_SHADOW, Severity::Error, ProofStatus::AssumesContract, &rows[later], message);
            diagnostic.primary_span = Some(origin.span_of(later, &origin.rows[later].whole, None, 0, ""));
            diagnostic.related_spans = vec![origin.span_of(earlier, &origin.rows[earlier].whole, None, 0, "earlier rule")];
            found.push((later, diagnostic));
        }
        found
    });
    found.into_iter().flatten().collect()
}
