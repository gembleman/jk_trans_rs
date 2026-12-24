use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Polarity {
    Holds,
    Negated,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Bound {
    Upper,
    Lower,
}

impl Bound {
    pub(super) fn lower_when(lower: bool) -> Bound {
        if lower { Bound::Lower } else { Bound::Upper }
    }
}

#[derive(Default, Clone)]
pub(super) struct Combo<'v> {
    pub(super) atoms: Vec<RawAtom<'v>>,
    pub(super) roots: Vec<F>,
}

impl<'v> Combo<'v> {
    pub(super) fn add(&mut self, c: &Compiled<'v>, only: Option<&[usize]>, polarity: Polarity, bound: Bound) {
        let negate = polarity == Polarity::Negated;
        let off = self.atoms.len();
        self.atoms.extend(c.atoms.iter().cloned());
        if bound == Bound::Lower && c.star {
            let f = c.lo.as_ref().map(|f| rebase(f, off));
            self.roots.push(match (f, negate) {
                (Some(f), false) => f,
                (Some(f), true) => F::Not(Box::new(f)),
                (None, false) => F::Not(Box::new(F::T)),
                (None, true) => F::T,
            });
            return;
        }
        let parts: Vec<F> = (0..c.pieces.len())
            .filter(|index| only.is_none_or(|set| set.contains(index)))
            .map(|index| {
                let piece = &c.pieces[index].f;
                if negate { rebase(&widen_dict(piece, &c.atoms, true), off) } else { rebase(piece, off) }
            })
            .collect();
        self.roots.push(if negate { F::Not(Box::new(F::And(parts))) } else { F::And(parts) });
    }

    pub(super) fn solve(&self) -> Outcome<'v> {
        solve(&self.atoms, &self.roots)
    }

    pub(super) fn link_ni(&mut self) {
        let mut seen: BTreeSet<i32> = BTreeSet::new();
        let positions: Vec<i32> = self.atoms.iter().filter(|atom| atom.field == Column::Cell(Field::Ni)).map(|atom| atom.pos).collect();
        for pos in positions {
            if !seen.insert(pos) {
                continue;
            }
            let at = |field: Field, pats: &[(&str, bool)]| RawAtom {
                pos,
                field: Column::Cell(field),
                pats: pats.iter().map(|(t, p)| (t.to_string(), *p)).collect(),
                test: None,
            };
            let base = self.atoms.len();
            self.atoms.extend([
                at(Field::Presence, &[]),
                at(Field::Ni, &[]),
                at(Field::Surface, &[("に", false)]),
                at(Field::Pos, &[("助詞-格助詞", true)]),
                at(Field::Pos, &[("助動詞", true)]),
                at(Field::Lemma, &[("だ", false)]),
            ]);
            let [present, is, s_ni, p_case, p_aux, l_da] = [0, 1, 2, 3, 4, 5].map(|k| F::A(base + k));
            let calc = F::And(vec![s_ni, F::Or(vec![p_case, F::And(vec![p_aux, l_da])])]);
            let equal = F::Or(vec![F::And(vec![is.clone(), calc.clone()]), F::And(vec![F::Not(Box::new(is)), F::Not(Box::new(calc))])]);
            self.roots.push(F::Or(vec![F::Not(Box::new(present)), equal]));
        }
    }

    pub(super) fn block(&mut self, model: &Model<'v>, lits: Vec<(i32, usize, bool)>) {
        let mut parts = Vec::new();
        for (pos, k, value) in lits {
            self.atoms.push(RawAtom { pos, field: Column::Named, pats: vec![(model.universe.dict_names[k].clone(), false)].into(), test: model.universe.dict_tests[k] });
            let atom = F::A(self.atoms.len() - 1);
            parts.push(if value { atom } else { F::Not(Box::new(atom)) });
        }
        self.roots.push(F::Not(Box::new(F::And(parts))));
    }

    fn block_presence(&mut self, lits: Vec<(i32, bool)>) {
        let mut parts = Vec::new();
        for (pos, present) in lits {
            self.atoms.push(RawAtom { pos, field: PRESENCE, pats: Arc::default(), test: None });
            let atom = F::A(self.atoms.len() - 1);
            parts.push(if present { atom } else { F::Not(Box::new(atom)) });
        }
        self.roots.push(F::Not(Box::new(F::And(parts))));
    }

    pub(super) fn solve_confirmed(&self, replayer: &dyn replay::Replayer, target: &replay::Target) -> Confirmed<'v> {
        let mut search = Confirmation::start(self, replayer, target);
        for _ in 0..CONFIRM_TRIES {
            if let Some(verdict) = search.step() {
                return verdict;
            }
        }
        search.exhausted()
    }
}

const CONFIRM_TRIES: usize = 60;
const REPLAYED_MODELS: usize = 6;
const TEXT_REPLAYED_MODELS: usize = 12;
const NO_CONCRETE_EXAMPLE: &str = "contains(~), end($) or class(:) condition (no concrete example found)";

struct Replays {
    stats: replay::Stats,
    models: usize,
    kind: &'static str,
}

impl Replays {
    fn record(&mut self, why: &'static str, stats: &replay::Stats) {
        self.stats.add(stats);
        self.models += 1;
        self.kind = why;
    }

    fn unresolved<'v>(&self, note: &str) -> Confirmed<'v> {
        let key = format!("counterexample not confirmed: {}", self.kind);
        Confirmed::Unresolved { detail: format!("{key} ({}, {} models{note})", self.stats.describe(), self.models), key }
    }
}

struct Confirmation<'a, 't, 'v> {
    replayer: &'a dyn replay::Replayer,
    target: &'a replay::Target<'t>,
    combo: Combo<'v>,
    blocked: bool,
    replays: Replays,
}

impl<'a, 't, 'v> Confirmation<'a, 't, 'v> {
    fn start(source: &Combo<'v>, replayer: &'a dyn replay::Replayer, target: &'a replay::Target<'t>) -> Self {
        let mut combo = source.clone();
        combo.link_ni();
        let replays = Replays { stats: replay::Stats::default(), models: 0, kind: ELONGATION_UNVERIFIABLE };
        Confirmation { replayer, target, combo, blocked: false, replays }
    }

    fn texted(&self) -> bool {
        self.target.texts.is_some()
    }

    fn step(&mut self) -> Option<Confirmed<'v>> {
        match self.combo.solve() {
            Outcome::Limit => Some(Confirmed::Limit),
            Outcome::Absent => Some(self.no_more_models()),
            Outcome::Found(model) => self.judge(model),
        }
    }

    fn no_more_models(&self) -> Confirmed<'v> {
        if self.replays.models > 0 {
            return self.replays.unresolved(", no other model after blocking that value");
        }
        Confirmed::Unknown(if self.blocked { NO_CONCRETE_EXAMPLE } else { "no model" }.to_string())
    }

    fn exhausted(&self) -> Confirmed<'v> {
        if self.replays.models > 0 {
            return self.replays.unresolved("");
        }
        Confirmed::Unknown(NO_CONCRETE_EXAMPLE.to_string())
    }

    fn judge(&mut self, model: Model<'v>) -> Option<Confirmed<'v>> {
        match with_text_unverifiable(model.unrealizable(), self.texted()) {
            Ok(()) => Some(Confirmed::Model(model)),
            Err(Unreal::Unverifiable(why @ (ELONGATION_UNVERIFIABLE | LOOKUP_UNVERIFIABLE | TEXT_UNVERIFIABLE))) => {
                self.replay_model(&model, why)
            }
            Err(Unreal::Unverifiable(why)) => Some(Confirmed::Unknown(why.to_string())),
            Err(Unreal::Combination(lits)) => {
                self.blocked = true;
                self.combo.block(&model, lits);
                None
            }
        }
    }

    fn replay_model(&mut self, model: &Model<'v>, why: &'static str) -> Option<Confirmed<'v>> {
        match self.replayer.confirm(model, self.target) {
            replay::Replayed::Found(witness) => Some(Confirmed::Replayed(witness)),
            replay::Replayed::Off(off) => Some(off_verdict(why, &off)),
            replay::Replayed::Tried(stats) => {
                self.replays.record(why, &stats);
                self.block_replayed(model)
            }
        }
    }

    fn block_replayed(&mut self, model: &Model<'v>) -> Option<Confirmed<'v>> {
        let texted = self.texted();
        let lits = model.replayed_literals();
        let shape = if texted { model.presence_literals() } else { Vec::new() };
        let cap = if texted { TEXT_REPLAYED_MODELS } else { REPLAYED_MODELS };
        if self.replays.models >= cap || (lits.is_empty() && shape.is_empty()) {
            return Some(self.replays.unresolved(""));
        }
        if shape.is_empty() {
            self.combo.block(model, lits);
        } else {
            self.combo.block_presence(shape);
        }
        None
    }
}

fn off_verdict<'v>(why: &str, off: &str) -> Confirmed<'v> {
    if why == LOOKUP_UNVERIFIABLE {
        return Confirmed::Unknown(why.to_string());
    }
    let key = format!("counterexample not confirmed: {why}: {off}");
    Confirmed::Unresolved { detail: key.clone(), key }
}
