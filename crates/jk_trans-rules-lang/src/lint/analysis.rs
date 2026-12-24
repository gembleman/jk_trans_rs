use super::*;

pub(super) fn act_slots(row: &Rule) -> Vec<usize> {
    row.actions.iter().enumerate().filter(|(slot, act)| act.is_some() && !runs(row.slots[*slot].quant)).map(|(slot, _)| slot).collect()
}

fn anchor_rels(row: &Rule, slot: usize) -> Option<Vec<i32>> {
    if row.slots[..slot].iter().any(|s| runs(s.quant)) {
        return None;
    }
    let skippable = row.slots[..slot].iter().filter(|s| s.quant == QuantIR::Opt).count();
    Some((0..=skippable).map(|skipped| row.anchor.slot() as i32 - (slot - skipped) as i32).collect())
}

pub(super) fn anchor_conflict(i: &Rule, a: usize, j: &Rule, b: usize) -> bool {
    let (Some(xs), Some(ys)) = (anchor_rels(i, a), anchor_rels(j, b)) else { return false };
    let (RuleAnchor::Indexed { key: i_key, values: i_values, .. }, RuleAnchor::Indexed { key: j_key, values: j_values, .. }) = (&i.anchor, &j.anchor) else { return false };
    let disjoint = !i_values.iter().any(|&a| j_values.iter().any(|&b| anchor_values_meet(*i_key, a, b)));
    i_key == j_key && disjoint && xs.len() == 1 && xs == ys
}

fn anchor_values_meet(key: AnchorField, a: &str, b: &str) -> bool {
    match key {
        AnchorField::Surface => a == b,
        AnchorField::Lemma => crate::table_lint::lemma_literals_meet(a, b),
    }
}

pub(super) fn diag(code: &'static str, severity: Severity, proof: ProofStatus, row: &Rule, message: String) -> Diagnostic {
    Diagnostic {
        code,
        severity,
        proof_status: proof,
        primary_span: None,
        related_spans: Vec::new(),
        rule_id: Some(row.id.to_string()),
        message,
        assumptions: Vec::new(),
    }
}

pub(super) const ASSUMPTIONS: [&str; 3] = [
    "value domain is the prefix-relation partition of rule constants plus the rest, a superset of actual values (allowed combinations of part of speech and inflection are unknown)",
    "lb and is=ni·ek are treated as values independent of other fields",
    "p, f and t compare list values by prefix too, and only `value$` is exact equality (rewrite_table::field_hit)",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SelfVerdict {
    Satisfiable,
    Contradictory,
    Limit,
}

pub(super) struct SelfCheck<'v> {
    pub(super) compiled: Compiled<'v>,
    pub(super) verdict: SelfVerdict,
}

pub(super) type SlotMap<'v> = BTreeMap<(usize, usize), Compiled<'v>>;

pub(super) struct Analysis<'v> {
    pub(super) rows: Vec<Rule<'v>>,
    pub(super) groups: Vec<Vec<usize>>,
    self_checks: Vec<SelfCheck<'v>>,
    pub(super) slots: Vec<Vec<usize>>,
    pub(super) compiled: SlotMap<'v>,
    pub(super) heads: SlotMap<'v>,
    pins: BTreeMap<(usize, usize), HeadPins<'v>>,
    met: std::sync::Mutex<std::collections::HashMap<(SlotAt, SlotAt), Met>>,
}

pub(super) type SlotAt = (usize, usize);

#[derive(Clone, Copy)]
enum Met {
    Apart,
    Heads,
    Acts(order::Overlap),
}

fn upper_together<'v>(map: &SlotMap<'v>, later: SlotAt, earlier: SlotAt) -> Combo<'v> {
    let mut combo = Combo::default();
    combo.add(&map[&later], None, Polarity::Holds, Bound::Upper);
    combo.add(&map[&earlier], None, Polarity::Holds, Bound::Upper);
    combo
}

struct HeadPins<'v> {
    surface: Option<BTreeSet<&'v str>>,
    lemma: Option<BTreeSet<&'v str>>,
    pos: Option<Vec<&'v str>>,
}

impl<'v> HeadPins<'v> {
    fn of(row: &Rule<'v>, slot: usize) -> Self {
        let pinned = |key: TextKey| slot_key_values(row.view, &row.slots[slot], key).map(|values| values.into_iter().collect());
        HeadPins { surface: pinned(TextKey::Surface), lemma: pinned(TextKey::Lemma), pos: pos_prefixes(row.view, &row.slots[slot]) }
    }

    fn apart(&self, other: &HeadPins<'v>) -> bool {
        let disjoint = |mine: &Option<BTreeSet<&str>>, theirs: &Option<BTreeSet<&str>>| match (mine, theirs) {
            (Some(mine), Some(theirs)) => mine.is_disjoint(theirs),
            _ => false,
        };
        let pos_apart = match (&self.pos, &other.pos) {
            (Some(mine), Some(theirs)) => !mine.iter().any(|a| theirs.iter().any(|b| a.starts_with(b) || b.starts_with(a))),
            _ => false,
        };
        disjoint(&self.surface, &other.surface) || disjoint(&self.lemma, &other.lemma) || pos_apart
    }
}

fn pos_prefixes<'v>(view: &RewriteIR<'v>, slot: &SlotIR) -> Option<Vec<&'v str>> {
    let terms = view.slice(slot.terms);
    if terms.is_empty() {
        return None;
    }
    let mut prefixes: Vec<&str> = Vec::new();
    for term in terms {
        let values = view
            .slice(term.conds)
            .iter()
            .filter_map(|cond| match cond.pred {
                PredicateIR::Compare { key: TextKey::Pos, values } if !cond.neg && view.slice(values).iter().all(|pat| pat.mode != CompareMode::Suffix) => Some(values),
                _ => None,
            })
            .min_by_key(|values| values.len)?;
        prefixes.extend(view.slice(values).iter().map(|pat| view.text(pat.text)));
    }
    Some(prefixes)
}

impl<'v> Analysis<'v> {
    pub(super) fn new(view: &'v RewriteIR<'v>) -> Self {
        let rows: Vec<Rule<'v>> = view.rules.iter().map(|rule| Rule::new(view, rule)).collect();
        let self_checks = rows.iter().map(Self::self_check).collect();
        let groups = order::band_groups(&rows);
        let slots = vec![Vec::new(); rows.len()];
        Analysis { rows, groups, self_checks, slots, compiled: SlotMap::new(), heads: SlotMap::new(), pins: BTreeMap::new(), met: Default::default() }
    }

    fn self_check(row: &Rule<'v>) -> SelfCheck<'v> {
        let compiled = compile(row, row.anchor.slot());
        let mut combo = Combo::default();
        combo.add(&compiled, None, Polarity::Holds, Bound::Upper);
        let verdict = match combo.solve() {
            Outcome::Found(_) => SelfVerdict::Satisfiable,
            Outcome::Absent => SelfVerdict::Contradictory,
            Outcome::Limit => SelfVerdict::Limit,
        };
        SelfCheck { compiled, verdict }
    }

    pub(super) fn contradictory(&self, index: usize) -> bool {
        self.self_checks[index].verdict == SelfVerdict::Contradictory
    }

    pub(super) fn heads_meet(&self, later: SlotAt, earlier: SlotAt) -> bool {
        !matches!(self.met_at_heads(later, earlier), Met::Apart)
    }

    pub(super) fn acts_overlap(&self, later: SlotAt, earlier: SlotAt) -> Option<order::Overlap> {
        match self.met_at_heads(later, earlier) {
            Met::Apart => None,
            Met::Acts(overlap) => Some(overlap),
            Met::Heads => {
                let overlap = match upper_together(&self.compiled, later, earlier).solve() {
                    Outcome::Absent => None,
                    Outcome::Limit => Some(order::Overlap::Limit),
                    Outcome::Found(_) => Some(order::Overlap::Found),
                };
                self.remembered().insert((later, earlier), overlap.map_or(Met::Apart, Met::Acts));
                overlap
            }
        }
    }

    fn remembered(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<(SlotAt, SlotAt), Met>> {
        self.met.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn met_at_heads(&self, later: SlotAt, earlier: SlotAt) -> Met {
        if matches!((self.pins.get(&later), self.pins.get(&earlier)), (Some(mine), Some(theirs)) if mine.apart(theirs)) {
            return Met::Apart;
        }
        if let Some(&met) = self.remembered().get(&(later, earlier)) {
            return met;
        }
        let met = if upper_together(&self.heads, later, earlier).solve().is_absent() { Met::Apart } else { Met::Heads };
        self.remembered().insert((later, earlier), met);
        met
    }

    pub(super) fn compete(&mut self, all_acts: bool) {
        for (index, row) in self.rows.iter().enumerate() {
            let slots = act_slots(row);
            self.slots[index] = if all_acts { slots } else { slots.into_iter().take(1).collect() };
            for &slot in &self.slots[index] {
                self.compiled.insert((index, slot), compile(row, slot));
            }
            let head_slots = (0..row.slots.len()).filter(|&slot| row.actions[slot].is_some());
            for slot in head_slots.filter(|slot| runs(row.slots[*slot].quant) || self.slots[index].contains(slot)) {
                let mut head = Compiled::new(row.view);
                push_head(&mut head, row, slot);
                self.heads.insert((index, slot), head);
                if !runs(row.slots[slot].quant) {
                    self.pins.insert((index, slot), HeadPins::of(row, slot));
                }
            }
        }
    }
}

pub fn lint(stage: &str, view: &RewriteIR, origin: &Origin, show_useful: bool, new_replayer: replay::NewReplayer) -> Report {
    let start = Instant::now();
    let all_acts = stage == LEXICAL_STAGE;
    let mut analysis = Analysis::new(view);
    if all_acts || !origin.longest_bands.is_empty() {
        analysis.compete(all_acts);
    }
    let rows = analysis.rows.as_slice();
    let mut out: Vec<(usize, Diagnostic)> = Vec::new();
    let mut summary = Summary {
        stage: stage.to_string(),
        rules: rows.len(),
        contradictions: 0,
        shadowed_rules: 0,
        shadowed_acts: 0,
        unknown: BTreeMap::new(),
        other: BTreeMap::new(),
        seconds: 0.0,
    };

    for (index, row) in rows.iter().enumerate() {
        let c = &analysis.self_checks[index].compiled;
        match analysis.self_checks[index].verdict {
            SelfVerdict::Satisfiable => continue,
            SelfVerdict::Limit => {
                let message = "self-contradiction check exceeded the search limit".to_string();
                let proof = ProofStatus::Unknown(SEARCH_LIMIT.to_string());
                out.push((index, diag("search-limit", Severity::Info, proof, row, message)));
                *summary.unknown.entry(SEARCH_LIMIT.to_string()).or_default() += 1;
                continue;
            }
            SelfVerdict::Contradictory => {}
        }
        summary.contradictions += 1;
        let mut keep: Vec<usize> = (0..c.pieces.len()).collect();
        for piece in 0..c.pieces.len() {
            let trial: Vec<usize> = keep.iter().copied().filter(|p| *p != piece).collect();
            let mut combo = Combo::default();
            combo.add(c, Some(&trial), Polarity::Holds, Bound::Upper);
            if combo.solve().is_absent() {
                keep = trial;
            }
        }
        let mut spans = Vec::new();
        let mut texts = Vec::new();
        for &piece in &keep {
            let (span, text) = origin.locate(index, c.pieces[piece].cell, c.pieces[piece].cond, "conflicting condition");
            texts.push(format!("{} `{text}`", span.field));
            spans.push(span);
        }
        let mut d = diag(
            "self-contradiction",
            Severity::Warning,
            ProofStatus::Proven,
            row,
            format!("conditions contradict each other, so no token sequence matches (minimal conflict: {})", texts.join(", ")),
        );
        let mut spans = spans.into_iter();
        d.primary_span = spans.next().map(|mut span| {
            span.note.clear();
            span
        });
        d.related_spans = spans.collect();
        d.assumptions = ASSUMPTIONS.iter().map(|text| text.to_string()).collect();
        if !c.exact() {
            d.assumptions.push(format!("empty even in the widened domain without the conditions that could not be lowered exactly ({})", c.reasons.join("·")));
        }
        out.push((index, d));
    }

    movable_reject_pass(rows, origin, &mut out, &mut summary);
    redundant_anchor_pass(rows, origin, &mut out, &mut summary);

    if all_acts {
        let ids: Vec<&str> = rows.iter().map(|row| row.id).collect();
        let replayer = new_replayer(&ids);
        shadow_pass(&analysis, origin, show_useful, replayer.as_ref(), &mut out, &mut summary);
    }

    if !origin.longest_bands.is_empty() {
        for (index, diagnostic) in order::longest_conflicts(&analysis, view, origin) {
            *summary.other.entry(diagnostic.code).or_default() += 1;
            out.push((index, diagnostic));
        }
    }

    out.sort_by_key(|(index, _)| *index);
    summary.seconds = start.elapsed().as_secs_f64();
    Report { diags: out.into_iter().map(|(_, d)| d).collect(), summary }
}
