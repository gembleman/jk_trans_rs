use super::*;

const NO_RIVAL_WITNESS: &str = "no earlier rule matching the same token";

#[derive(Default)]
struct Findings {
    shadowed: Vec<(usize, Vec<(usize, usize)>)>,
    unknown: BTreeSet<(String, String)>,
    useful: Vec<Useful>,
    repeat_overlap: BTreeSet<usize>,
}

impl Findings {
    fn hit_limit(&mut self) {
        self.unknown.insert(search_limit_unknown());
    }

    fn settle_repeat_overlap(&mut self) {
        if self.repeat_overlap.is_empty() {
            return;
        }
        let before = self.useful.len();
        let overlap = &self.repeat_overlap;
        self.useful.retain(|item| item.concrete || !overlap.contains(&item.slot));
        if self.useful.len() != before {
            let why = "a repeated slot act of an earlier rule may match the same token position".to_string();
            self.unknown.insert((why.clone(), why));
        }
    }
}

struct ActCheck<'a, 'v> {
    analysis: &'a Analysis<'v>,
    replayer: &'a dyn replay::Replayer,
    row: usize,
    slot: usize,
    own: &'a Compiled<'v>,
    target: replay::Target<'a>,
}

impl<'a, 'v> ActCheck<'a, 'v> {
    fn new(analysis: &'a Analysis<'v>, replayer: &'a dyn replay::Replayer, row: usize, slot: usize) -> Self {
        let rule = &analysis.rows[row];
        let texts = (rule.rule.texts.len > 0).then(|| replay::text_seeds(rule.view, rule.rule));
        let target = replay::Target { rule: row, slot, band: rule.band, id: rule.id, texts };
        ActCheck { analysis, replayer, row, slot, own: &analysis.compiled[&(row, slot)], target }
    }

    fn run(&self, rivals: &[usize], found: &mut Findings) {
        let cands = self.rival_candidates(rivals, found);
        if cands.is_empty() {
            self.uncontested(found);
        } else {
            self.contested(&cands, found);
        }
    }

    fn rival_candidates(&self, rivals: &[usize], found: &mut Findings) -> Vec<(usize, usize)> {
        let rows = &self.analysis.rows;
        let mut cands: Vec<(usize, usize)> = Vec::new();
        for &j in rivals {
            if self.analysis.contradictory(j) {
                continue;
            }
            for (b, act) in rows[j].actions.iter().enumerate() {
                if act.is_none() || !runs(rows[j].slots[b].quant) {
                    continue;
                }
                if self.analysis.heads_meet((self.row, self.slot), (j, b)) {
                    found.repeat_overlap.insert(self.slot);
                }
            }
            for b in act_slots(&rows[j]) {
                if !anchor_conflict(&rows[self.row], self.slot, &rows[j], b) && self.analysis.acts_overlap((self.row, self.slot), (j, b)).is_some() {
                    cands.push((j, b));
                }
            }
        }
        cands
    }

    fn accept(&self, combo: &Combo<'v>, note: Option<&str>, found: &mut Findings) {
        match combo.solve_confirmed(self.replayer, &self.target) {
            Confirmed::Model(model) => {
                let witness = note.map_or_else(|| model.describe(), str::to_string);
                found.useful.push(Useful { slot: self.slot, witness, concrete: false });
            }
            Confirmed::Replayed(witness) => found.useful.push(Useful { slot: self.slot, witness, concrete: true }),
            Confirmed::Unresolved { key, detail } => {
                found.unknown.insert((key, detail));
            }
            Confirmed::Unknown(why) => {
                let why = format!("counterexample not confirmed: {why}");
                found.unknown.insert((why.clone(), why));
            }
            Confirmed::Limit => found.hit_limit(),
        }
    }

    fn accept_upper(&self, combo: &Combo<'v>, why: String, found: &mut Findings) {
        match combo.solve_confirmed(self.replayer, &self.target) {
            Confirmed::Replayed(witness) => found.useful.push(Useful { slot: self.slot, witness, concrete: true }),
            Confirmed::Unresolved { detail, .. } => {
                found.unknown.insert((why.clone(), format!("{why} ({detail})")));
            }
            _ => {
                found.unknown.insert((why.clone(), why));
            }
        }
    }

    fn own_reason(&self) -> String {
        format!("this rule: {}", self.own.reasons.join("·"))
    }

    fn uncontested(&self, found: &mut Findings) {
        let ci = self.own;
        if ci.exact() {
            if ci.atoms.iter().any(|atom| atom.field == Column::Named) {
                let mut combo = Combo::default();
                combo.add(ci, None, Polarity::Holds, Bound::Upper);
                match combo.solve() {
                    Outcome::Found(_) => self.accept(&combo, Some(NO_RIVAL_WITNESS), found),
                    Outcome::Absent => {}
                    Outcome::Limit => found.hit_limit(),
                }
            } else {
                found.useful.push(Useful { slot: self.slot, witness: NO_RIVAL_WITNESS.to_string(), concrete: false });
            }
        } else {
            let mut combo = Combo::default();
            combo.add(ci, None, Polarity::Holds, Bound::Lower);
            match combo.solve() {
                Outcome::Found(_) => self.accept(&combo, Some(NO_RIVAL_WITNESS), found),
                Outcome::Absent => {
                    let mut upper = Combo::default();
                    upper.add(ci, None, Polarity::Holds, Bound::Upper);
                    self.accept_upper(&upper, self.own_reason(), found);
                }
                Outcome::Limit => found.hit_limit(),
            }
        }
    }

    fn against(&self, set: &[&(usize, usize)], own: Bound, rivals: Bound) -> Combo<'v> {
        let mut combo = Combo::default();
        combo.add(self.own, None, Polarity::Holds, own);
        for (j, b) in set {
            combo.add(&self.analysis.compiled[&(*j, *b)], None, Polarity::Negated, rivals);
        }
        combo
    }

    fn candidate_model(&self, all: &[&(usize, usize)]) -> Combo<'v> {
        let Analysis { rows, compiled, .. } = self.analysis;
        let mut combo = Combo::default();
        combo.add(self.own, None, Polarity::Holds, Bound::Upper);
        for (j, b) in all {
            combo.add(&compiled[&(*j, *b)], None, Polarity::Negated, Bound::lower_when(rows[*j].rule.texts.len > 0));
        }
        combo
    }

    fn loose_why(&self, loose: &[&(usize, usize)]) -> (String, String) {
        let Analysis { rows, compiled, .. } = self.analysis;
        let mut why: BTreeSet<&str> = BTreeSet::new();
        let mut ids: BTreeSet<&str> = BTreeSet::new();
        for (j, b) in loose {
            why.extend(compiled[&(*j, *b)].reasons.iter().copied());
            ids.insert(rows[*j].id);
        }
        let why = why.into_iter().collect::<Vec<_>>().join("·");
        let ids: Vec<&str> = ids.into_iter().take(3).collect();
        (format!("earlier rule: {why}"), format!("earlier rules ({}…): {why}", ids.join(",")))
    }

    fn minimal_shadowers(&self, all: &[&(usize, usize)]) -> Vec<(usize, usize)> {
        let mut keep: Vec<&(usize, usize)> = all.to_vec();
        for item in all {
            let trial: Vec<&(usize, usize)> = keep.iter().copied().filter(|x| x != item).collect();
            if self.against(&trial, Bound::Upper, Bound::Lower).solve().is_absent() {
                keep = trial;
            }
        }
        keep.into_iter().copied().collect()
    }

    fn contested(&self, cands: &[(usize, usize)], found: &mut Findings) {
        let a = self.slot;
        let all: Vec<&(usize, usize)> = cands.iter().collect();
        if !self.own.exact() {
            if self.against(&all, Bound::Upper, Bound::Lower).solve().is_absent() {
                found.shadowed.push((a, self.minimal_shadowers(&all)));
                return;
            }
            let combo = self.against(&all, Bound::Lower, Bound::Upper);
            match combo.solve() {
                Outcome::Found(_) => self.accept(&combo, None, found),
                Outcome::Absent => self.accept_upper(&self.candidate_model(&all), self.own_reason(), found),
                Outcome::Limit => found.hit_limit(),
            }
            return;
        }
        let compiled = &self.analysis.compiled;
        let loose: Vec<&(usize, usize)> = all.iter().copied().filter(|(j, b)| !compiled[&(*j, *b)].exact()).collect();
        let proof = self.against(&all, Bound::Upper, Bound::Lower);
        match proof.solve() {
            Outcome::Limit => found.hit_limit(),
            Outcome::Absent => found.shadowed.push((a, self.minimal_shadowers(&all))),
            Outcome::Found(_) if loose.is_empty() => self.accept(&proof, None, found),
            Outcome::Found(_) => {
                let wide = self.against(&all, Bound::Upper, Bound::Upper);
                match wide.solve() {
                    Outcome::Found(_) => self.accept(&wide, None, found),
                    Outcome::Absent => {
                        found.unknown.insert(self.loose_why(&loose));
                    }
                    Outcome::Limit => found.hit_limit(),
                }
            }
        }
    }
}

pub(super) fn shadow_pass(
    analysis: &Analysis,
    origin: &Origin,
    show_useful: bool,
    replayer: &dyn replay::Replayer,
    out: &mut Vec<(usize, Diagnostic)>,
    summary: &mut Summary,
) {
    let rows = &analysis.rows;
    let checked: Vec<(&[usize], usize)> = analysis
        .groups
        .iter()
        .flat_map(|group| (0..group.len()).map(move |position| (group.as_slice(), position)))
        .filter(|&(group, position)| !analysis.contradictory(group[position]))
        .collect();
    let verdicts = parallel::map_in_order(&checked, |&(group, position)| {
        let i = group[position];
        let slots = act_slots(&rows[i]);
        let rivals = if origin.is_longest(rows[i].band) { order::longest_beaters(rows, group, i) } else { group[..position].to_vec() };
        let mut found = Findings::default();
        for &a in &slots {
            ActCheck::new(analysis, replayer, i, a).run(&rivals, &mut found);
        }
        found.settle_repeat_overlap();
        (i, slots, found)
    });
    for (i, slots, found) in &verdicts {
        let report = ShadowReport::new(rows, origin, *i, slots);
        emit_shadow(&report, found, show_useful, out, summary);
    }
}

#[derive(Clone, Copy)]
enum Shadowing {
    WholeRule,
    SomeActs,
}

impl Shadowing {
    fn of(slots: &[usize], shadowed: &[(usize, Vec<(usize, usize)>)]) -> Self {
        if !slots.is_empty() && shadowed.len() == slots.len() { Self::WholeRule } else { Self::SomeActs }
    }
}

struct ShadowReport<'r, 'v> {
    rows: &'r [Rule<'v>],
    origin: &'r Origin,
    index: usize,
    slots: &'r [usize],
    assumptions: Vec<String>,
}

impl<'r, 'v> ShadowReport<'r, 'v> {
    fn new(rows: &'r [Rule<'v>], origin: &'r Origin, index: usize, slots: &'r [usize]) -> Self {
        let mut assumptions: Vec<String> = ASSUMPTIONS.iter().map(|text| text.to_string()).collect();
        assumptions.push("competitors are only table rules acting on the same token position in the same band (Fail is not considered)".to_string());
        ShadowReport { rows, origin, index, slots, assumptions }
    }

    fn finding(&self, code: &'static str, severity: Severity, proof: ProofStatus, slot: usize, message: String) -> Diagnostic {
        let mut d = diag(code, severity, proof, &self.rows[self.index], message);
        d.primary_span = Some(self.origin.act_span(self.index, slot, ""));
        d.assumptions = self.assumptions.clone();
        d
    }

    fn shadow_warning(&self, shadowing: Shadowing, slot: usize, shadowers: &[(usize, usize)]) -> Diagnostic {
        let ids: BTreeSet<&str> = shadowers.iter().map(|(j, _)| self.rows[*j].id).collect();
        let list = ids.into_iter().collect::<Vec<_>>().join(", ");
        let (code, message) = match shadowing {
            Shadowing::WholeRule => ("shadowed-rule", format!("this rule is fully shadowed by the union of earlier rules {list} and is never selected (all acts including slot {slot})")),
            Shadowing::SomeActs => ("shadowed-act", format!("the act of slot {slot} is fully shadowed by the union of earlier rules {list} and is never selected")),
        };
        let mut d = self.finding(code, Severity::Warning, ProofStatus::Proven, slot, message);
        for (j, b) in shadowers {
            let span = self.origin.act_span(*j, *b, &format!("shadowing rule {} (block {} of the file)", self.rows[*j].id, *j + 1));
            if !d.related_spans.iter().any(|seen| (seen.line, seen.column) == (span.line, span.column)) {
                d.related_spans.push(span);
            }
        }
        d
    }

    fn push_shadowed(&self, shadowed: &[(usize, Vec<(usize, usize)>)], out: &mut Vec<(usize, Diagnostic)>, summary: &mut Summary) {
        let shadowing = Shadowing::of(self.slots, shadowed);
        let mut merged: Vec<(usize, usize)> = shadowed.iter().flat_map(|(_, keep)| keep.iter().copied()).collect();
        merged.sort_unstable();
        merged.dedup();
        for (slot, keep) in shadowed {
            summary.shadowed_acts += 1;
            let shadowers = match shadowing {
                Shadowing::WholeRule if *slot != self.slots[0] => continue,
                Shadowing::WholeRule => {
                    summary.shadowed_rules += 1;
                    &merged
                }
                Shadowing::SomeActs => keep,
            };
            out.push((self.index, self.shadow_warning(shadowing, *slot, shadowers)));
        }
    }

    fn push_unknown(&self, unknown: &BTreeSet<(String, String)>, out: &mut Vec<(usize, Diagnostic)>, summary: &mut Summary) {
        if unknown.is_empty() {
            return;
        }
        let reason = unknown.iter().map(|(_, detail)| detail.as_str()).collect::<Vec<_>>().join("; ");
        for (key, _) in unknown {
            *summary.unknown.entry(key.clone()).or_default() += 1;
        }
        let message = format!("could neither prove nor disprove shadowing by earlier rules ({reason})");
        let slot = self.slots.first().copied().unwrap_or(0);
        out.push((self.index, self.finding("shadow-unknown", Severity::Info, ProofStatus::Unknown(reason), slot, message)));
    }

    fn useful_input(&self, useful: &Useful) -> Diagnostic {
        let Useful { slot, witness, concrete } = useful;
        let (proof, kind) = if *concrete { (ProofStatus::ConcreteCounterexample, "concrete counterexample") } else { (ProofStatus::AbstractCounterexample, "abstract counterexample") };
        let message = format!("slot {slot}: there is input that earlier rules do not shadow ({kind}: {witness})");
        let mut d = self.finding("useful", Severity::Info, proof, *slot, message);
        if *concrete {
            d.assumptions.push(CONCRETE_SCOPE.to_string());
        }
        d
    }

    fn push_useful(&self, found: &Findings, out: &mut Vec<(usize, Diagnostic)>) {
        let unshadowed = |item: &&Useful| !found.shadowed.iter().any(|(slot, _)| *slot == item.slot);
        for item in found.useful.iter().filter(unshadowed) {
            out.push((self.index, self.useful_input(item)));
        }
    }
}

fn emit_shadow(
    report: &ShadowReport,
    found: &Findings,
    show_useful: bool,
    out: &mut Vec<(usize, Diagnostic)>,
    summary: &mut Summary,
) {
    report.push_shadowed(&found.shadowed, out, summary);
    report.push_unknown(&found.unknown, out, summary);
    if show_useful {
        report.push_useful(found, out);
    }
}
