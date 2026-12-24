use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tri {
    True,
    False,
    Unknown,
}

const NODE_LIMIT: usize = 40_000;
pub(super) const LEXICAL_STAGE: &str = "lexical";
pub(super) const SEARCH_LIMIT: &str = "search limit";

pub(super) struct SearchLimit;

pub(super) enum Outcome<'v> {
    Found(Model<'v>),
    Absent,
    Limit,
}

impl Outcome<'_> {
    pub(super) fn is_absent(&self) -> bool {
        matches!(self, Outcome::Absent)
    }
}

pub(super) fn search_limit_unknown() -> (String, String) {
    (SEARCH_LIMIT.to_string(), SEARCH_LIMIT.to_string())
}

pub(super) type Picks = Option<usize>;

pub(super) struct Search {
    pub(super) lo: i32,
    pub(super) hi: i32,
    nf: usize,
    pub(super) atoms: Vec<(usize, Bits)>,
    pub(super) nodes: usize,
    trail: Vec<(usize, Bits)>,
}

impl Search {
    fn idx(&self, pos: i32, column: Column) -> usize {
        (pos - self.lo) as usize * self.nf + column.index()
    }

    fn tri(&self, f: &F, st: &[Bits], pick: &mut Picks) -> Tri {
        let before = *pick;
        let value = self.tri_parts(f, st, pick);
        if value != Tri::Unknown {
            *pick = before;
        }
        value
    }

    fn tri_parts(&self, f: &F, st: &[Bits], pick: &mut Picks) -> Tri {
        match f {
            F::T => Tri::True,
            F::A(id) => {
                let (index, set) = &self.atoms[*id];
                let current = &st[*index];
                if current.iter().zip(set).all(|(c, s)| c & !s == 0) {
                    Tri::True
                } else if current.iter().zip(set).all(|(c, s)| c & s == 0) {
                    Tri::False
                } else {
                    pick.get_or_insert(*id);
                    Tri::Unknown
                }
            }
            F::Not(inner) => match self.tri(inner, st, pick) {
                Tri::True => Tri::False,
                Tri::False => Tri::True,
                Tri::Unknown => Tri::Unknown,
            },
            F::And(parts) => {
                let mut unknown = false;
                for part in parts {
                    match self.tri(part, st, pick) {
                        Tri::False => return Tri::False,
                        Tri::Unknown => unknown = true,
                        Tri::True => {}
                    }
                }
                if unknown { Tri::Unknown } else { Tri::True }
            }
            F::Or(parts) => {
                let mut unknown = false;
                for part in parts {
                    match self.tri(part, st, pick) {
                        Tri::True => return Tri::True,
                        Tri::Unknown => unknown = true,
                        Tri::False => {}
                    }
                }
                if unknown { Tri::Unknown } else { Tri::False }
            }
        }
    }

    fn assign(&mut self, st: &mut [Bits], index: usize, next: Bits) {
        let old = std::mem::replace(&mut st[index], next);
        self.trail.push((index, old));
    }

    fn undo(&mut self, st: &mut [Bits], mark: usize) {
        while self.trail.len() > mark {
            if let Some((index, old)) = self.trail.pop() {
                st[index] = old;
            }
        }
    }

    fn propagate(&mut self, st: &mut [Bits]) -> bool {
        let (absent, present) = (bits_one(2, 0), bits_one(2, 1));
        loop {
            let mut changed = false;
            for dir in [1i32, -1] {
                let reach = if dir == 1 { self.hi } else { -self.lo };
                for (forward, keep) in [(true, &absent), (false, &present)] {
                    let mut seen = false;
                    for step in 1..=reach {
                        let k = if forward { step } else { reach + 1 - step };
                        let index = self.idx(k * dir, PRESENCE);
                        if !seen {
                            seen = st[index] == *keep;
                        } else if st[index] != *keep {
                            let next = bits_and(&st[index], keep);
                            if bits_empty(&next) {
                                return false;
                            }
                            changed = true;
                            self.assign(st, index, next);
                        }
                    }
                }
            }
            if !changed {
                return true;
            }
        }
    }

    pub(super) fn run(&mut self, roots: &[&F], st: &mut Vec<Bits>) -> Result<bool, SearchLimit> {
        let mut pick: Picks = None;
        let mut open = Vec::with_capacity(roots.len());
        for &root in roots {
            match self.tri(root, st, &mut pick) {
                Tri::False => return Ok(false),
                Tri::Unknown => open.push(root),
                Tri::True => {}
            }
        }
        if open.is_empty() {
            return Ok(true);
        }
        self.nodes += 1;
        if self.nodes > NODE_LIMIT {
            return Err(SearchLimit);
        }
        let id = pick.expect("an undecided atom is needed to branch");
        let index = self.atoms[id].0;
        let column = Column::from_index(index % self.nf);
        for inside in [true, false] {
            let mark = self.trail.len();
            let set = &self.atoms[id].1;
            let next = if inside { bits_and(&st[index], set) } else { bits_andnot(&st[index], set) };
            if !bits_empty(&next) {
                self.assign(st, index, next);
                if (column != PRESENCE || self.propagate(st)) && self.run(&open, st)? {
                    return Ok(true);
                }
            }
            self.undo(st, mark);
        }
        Ok(false)
    }
}

type OpaqueCell<'v> = (usize, i32, Field, OpaqueTest<'v>);

fn opaque_cells<'v>(atoms: &[RawAtom<'v>], tests: &[DictTest<'v>]) -> Vec<OpaqueCell<'v>> {
    let cell = |(index, atom): (usize, &RawAtom<'v>)| match atom.field {
        Column::Dict(k) => match tests[k] {
            Some((TestField::Cell(field), test)) if field.lists_known_constants() => Some((index, atom.pos, field, test)),
            _ => None,
        },
        _ => None,
    };
    atoms.iter().enumerate().filter_map(cell).collect()
}

fn known_constants<'a>(atoms: &'a [RawAtom]) -> Vec<BTreeSet<&'a str>> {
    let mut consts = vec![BTreeSet::new(); Field::LemmaKana.index() + 1];
    for atom in atoms.iter().filter(|atom| matches!(atom.field, Column::Cell(field) if field.lists_known_constants())) {
        consts[atom.field.index()].extend(atom.pats.iter().map(|(text, _)| text.as_str()));
    }
    consts
}

fn link_exact_values<'v>(atoms: &mut Vec<RawAtom<'v>>, tests: &[DictTest<'v>]) -> Vec<F> {
    let opaque = opaque_cells(atoms, tests);
    if opaque.is_empty() {
        return Vec::new();
    }
    let consts = known_constants(atoms);
    let mut added = Vec::new();
    let mut linked = Vec::new();
    for (index, pos, field, test) in opaque {
        let (yes, no): (Vec<&str>, Vec<&str>) = consts[field.index()].iter().copied().partition(|text| eval_opaque(field, test, text));
        for (set, when_true) in [(no, true), (yes, false)] {
            if set.is_empty() {
                continue;
            }
            let pats = set.into_iter().map(|text| (text.to_string(), false)).collect();
            added.push(RawAtom { pos, field: Column::Cell(field), pats, test: None });
            let (hit, flag) = (F::A(atoms.len() + added.len() - 1), F::A(index));
            let premise = if when_true { F::Not(Box::new(flag)) } else { flag };
            linked.push(F::Or(vec![premise, F::Not(Box::new(hit))]));
        }
    }
    atoms.extend(added);
    linked
}

pub(super) fn solve<'v>(atoms: &[RawAtom<'v>], roots: &[F]) -> Outcome<'v> {
    let (mut atoms, dict_names, dict_tests) = split_dict_atoms(atoms);
    let linked = link_exact_values(&mut atoms, &dict_tests);
    let roots: Vec<&F> = roots.iter().chain(&linked).collect();
    let roots = roots.as_slice();
    let atoms = atoms.as_slice();
    let universe = universe(atoms, dict_names, dict_tests);
    let lo = atoms.iter().map(|atom| atom.pos).min().unwrap_or(0).min(0);
    let hi = atoms.iter().map(|atom| atom.pos).max().unwrap_or(0).max(0);
    let mut search = Search { lo, hi, nf: universe.classes.len(), atoms: Vec::new(), nodes: 0, trail: Vec::new() };
    search.atoms = atoms.iter().map(|atom| (search.idx(atom.pos, atom.field), atom_set(&universe, atom))).collect();
    let mut state = Vec::new();
    for _ in lo..=hi {
        state.extend(universe.classes.iter().map(|classes| bits_full(classes.len())));
    }
    let zero = search.idx(0, PRESENCE);
    state[zero] = bits_one(2, 1);
    if !search.propagate(&mut state) {
        return Outcome::Absent;
    }
    search.trail.clear();
    match search.run(roots, &mut state) {
        Ok(true) => Outcome::Found(Model { lo, hi, state, universe: Rc::new(universe) }),
        Ok(false) => Outcome::Absent,
        Err(SearchLimit) => Outcome::Limit,
    }
}
