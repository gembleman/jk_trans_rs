use super::*;

pub struct Cmp {
    pub(super) left: OperandIR,
    pub(super) right: OperandIR,
    pub(super) want: bool,
}

#[derive(Clone, Copy)]
pub struct OpaqueTest<'v> {
    pub view: &'v RewriteIR<'v>,
    pub pred: PredicateIR,
}

pub type DictTest<'v> = Option<(TestField, OpaqueTest<'v>)>;

#[derive(Clone)]
pub(super) struct RawAtom<'v> {
    pub(super) pos: i32,
    pub(super) field: Column,
    pub(super) pats: Arc<[(String, bool)]>,
    pub(super) test: DictTest<'v>,
}

#[derive(Clone, Debug)]
pub(super) enum F {
    T,
    A(usize),
    Not(Box<F>),
    And(Vec<F>),
    Or(Vec<F>),
}

pub(super) fn rebase(f: &F, off: usize) -> F {
    match f {
        F::T => F::T,
        F::A(index) => F::A(index + off),
        F::Not(inner) => F::Not(Box::new(rebase(inner, off))),
        F::And(parts) => F::And(parts.iter().map(|part| rebase(part, off)).collect()),
        F::Or(parts) => F::Or(parts.iter().map(|part| rebase(part, off)).collect()),
    }
}

pub(super) type Bits = Vec<u64>;

pub(super) const PRESENCE: Column = Column::Cell(Field::Presence);

pub(super) fn bits_full(count: usize) -> Bits {
    let mut bits = vec![0u64; count.div_ceil(64)];
    (0..count).for_each(|index| bits_set(&mut bits, index));
    bits
}

pub(super) fn bits_one(count: usize, index: usize) -> Bits {
    let mut bits = vec![0u64; count.div_ceil(64)];
    bits_set(&mut bits, index);
    bits
}

pub(super) fn bits_and(a: &Bits, b: &Bits) -> Bits {
    a.iter().zip(b).map(|(x, y)| x & y).collect()
}

pub(super) fn bits_andnot(a: &Bits, b: &Bits) -> Bits {
    a.iter().zip(b).map(|(x, y)| x & !y).collect()
}

pub(super) fn bits_empty(a: &Bits) -> bool {
    a.iter().all(|word| *word == 0)
}

pub(super) fn bits_set(bits: &mut Bits, index: usize) {
    bits[index / 64] |= 1 << (index % 64);
}

pub(super) fn bits_has(a: &Bits, index: usize) -> bool {
    a.get(index / 64).is_some_and(|word| word >> (index % 64) & 1 == 1)
}

pub fn bits_members(a: &Bits) -> Vec<usize> {
    (0..a.len() * 64).filter(|i| a[i / 64] >> (i % 64) & 1 == 1).collect()
}

pub struct Universe<'v> {
    pub classes: Vec<Vec<(String, bool)>>,
    pub dict_names: Vec<String>,
    pub dict_tests: Vec<DictTest<'v>>,
}

impl Universe<'_> {
    pub(super) fn class_of(&self, field: Field, text: &str) -> Option<usize> {
        let classes = &self.classes[field.index()];
        if !field.holds_text() {
            return classes.iter().position(|(rep, exact)| !exact && text.starts_with(rep.as_str()));
        }
        let (exact, prefixes) = classes.split_at(classes.partition_point(|(_, exact)| *exact));
        if let Ok(index) = exact.binary_search_by(|(rep, _)| rep.as_str().cmp(text)) {
            return Some(index);
        }
        longest_prefix(prefixes, text).map(|index| exact.len() + index)
    }
}

fn longest_prefix(sorted: &[(String, bool)], text: &str) -> Option<usize> {
    let mut query = text;
    loop {
        let below = sorted.partition_point(|(rep, _)| rep.as_str() <= query);
        let (rep, _) = sorted[..below].last()?;
        if query.starts_with(rep.as_str()) {
            return Some(below - 1);
        }
        query = &query[..common_prefix_len(query, rep)];
    }
}

fn common_prefix_len(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(left, right)| left == right).map(|(left, _)| left.len_utf8()).sum()
}

pub type JointTests<'v> = BTreeMap<Field, Vec<(OpaqueTest<'v>, bool)>>;

pub(super) fn universe<'v>(atoms: &[RawAtom<'v>], dict_names: Vec<String>, dict_tests: Vec<DictTest<'v>>) -> Universe<'v> {
    let count = Column::COUNT_OF_CELLS + dict_names.len();
    let mut consts: Vec<BTreeSet<&str>> = vec![BTreeSet::new(); count];
    for atom in atoms {
        for (text, _) in atom.pats.iter() {
            consts[atom.field.index()].insert(text);
        }
    }
    let mut classes = Vec::with_capacity(count);
    let mut exact_consts: Vec<BTreeSet<&str>> = vec![BTreeSet::new(); count];
    for atom in atoms.iter().filter(|atom| atom.field.text_field().is_some_and(Field::lists_exact_constants)) {
        exact_consts[atom.field.index()].extend(atom.pats.iter().filter(|(_, prefix)| !*prefix).map(|(text, _)| text.as_str()));
    }
    for (index, known) in consts.iter().enumerate() {
        let mut list: Vec<(String, bool)> = Vec::new();
        match Column::from_index(index).text_field() {
            None => list = vec![(String::new(), false), (String::new(), true)],
            Some(field) => {
                if field.lists_known_constants() {
                    list.extend(known.iter().map(|text| (text.to_string(), true)));
                } else {
                    list.extend(exact_consts[index].iter().map(|text| (text.to_string(), true)));
                }
                if !known.contains("") {
                    list.push((String::new(), false));
                }
                list.extend(known.iter().map(|text| (text.to_string(), false)));
            }
        }
        classes.push(list);
    }
    Universe { classes, dict_names, dict_tests }
}

#[allow(clippy::type_complexity)]
pub(super) fn split_dict_atoms<'v>(atoms: &[RawAtom<'v>]) -> (Vec<RawAtom<'v>>, Vec<String>, Vec<DictTest<'v>>) {
    let names: BTreeSet<&str> = atoms.iter().filter(|atom| atom.field == Column::Named).map(|atom| atom.pats[0].0.as_str()).collect();
    let names: Vec<String> = names.into_iter().map(str::to_string).collect();
    let tests = names
        .iter()
        .map(|name| atoms.iter().find(|atom| atom.field == Column::Named && atom.pats[0].0 == *name).and_then(|atom| atom.test))
        .collect();
    let atoms = atoms
        .iter()
        .map(|atom| {
            if atom.field != Column::Named {
                return atom.clone();
            }
            let k = names.iter().position(|name| *name == atom.pats[0].0).expect("the name list was collected from atoms");
            RawAtom { pos: atom.pos, field: Column::Dict(k), pats: Arc::default(), test: None }
        })
        .collect();
    (atoms, names, tests)
}

pub(super) fn atom_set(universe: &Universe, atom: &RawAtom) -> Bits {
    if atom.field.text_field().is_none() {
        return bits_one(2, 1);
    }
    let classes = &universe.classes[atom.field.index()];
    let (exact, prefixes) = classes.split_at(classes.partition_point(|(_, exact)| *exact));
    let mut bits = vec![0u64; classes.len().div_ceil(64)];
    for (text, prefix) in atom.pats.iter() {
        if *prefix {
            set_extensions(&mut bits, exact, 0, text);
            set_extensions(&mut bits, prefixes, exact.len(), text);
        } else if let Ok(index) = exact.binary_search_by(|(rep, _)| rep.cmp(text)) {
            bits_set(&mut bits, index);
        }
    }
    bits
}

fn set_extensions(bits: &mut Bits, sorted: &[(String, bool)], offset: usize, head: &str) {
    let from = sorted.partition_point(|(rep, _)| rep.as_str() < head);
    let count = sorted[from..].iter().take_while(|(rep, _)| rep.starts_with(head)).count();
    (from..from + count).for_each(|index| bits_set(bits, offset + index));
}
