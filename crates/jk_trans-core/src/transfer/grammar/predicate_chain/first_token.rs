use std::collections::hash_map::Entry;
use std::sync::OnceLock;

use jk_trans_rules_ir::chain_ir::fixed as chain;
use jk_trans_rules_ir::table_ir::fixed::{AtomIR, CondIR, Key, PatMode, TestIR, TextKey};

use super::interp::{atom_hit, context_hit, is_context_leaf};
use super::{ChainInput, ChainState};
use crate::Token;
use crate::fast_hash::HashMap;
use crate::ja_form::CForm;
use crate::transfer::chain_ir_static::RULE_GROUPS;
use crate::transfer::rewrite_table::matcher::surface_for_match;

const LEAF_WORDS: usize = 16;
const MAX_LEAVES: usize = LEAF_WORDS * 64;
const TERM_WORDS: usize = 8;
const MAX_TERMS: usize = TERM_WORDS * 64;
const MAX_CROSSED_TERMS: usize = 32;
const POS_TABLE_LEN: usize = 512;
const CONJ_TYPE_TABLE_LEN: usize = 128;
const COLUMN_COUNT: usize = 7;

#[derive(Clone, Copy)]
struct LeafMask([u64; LEAF_WORDS]);

impl LeafMask {
    const EMPTY: Self = Self([0; LEAF_WORDS]);

    fn insert(&mut self, leaf: usize) {
        self.0[leaf / 64] |= 1 << (leaf % 64);
    }

    fn contains(&self, leaf: usize) -> bool {
        (self.0[leaf / 64] >> (leaf % 64)) & 1 != 0
    }

    fn union(&mut self, other: &LeafMask) {
        for (word, other) in self.0.iter_mut().zip(&other.0) {
            *word |= *other;
        }
    }
}

#[derive(Clone, Copy)]
struct TermMask([u64; TERM_WORDS]);

#[derive(Clone, Copy)]
struct WordBits {
    word: usize,
    bits: u64,
}

struct TermChoice(Box<[WordBits]>);

struct TermFilter(Vec<TermChoice>);

impl TermFilter {
    fn of(choices: impl IntoIterator<Item = TermMask>) -> Self {
        TermFilter(choices.into_iter().map(|mask| TermChoice(mask.occupied_words())).collect())
    }

    fn passes(&self, terms: &TermMask) -> bool {
        self.0.iter().all(|choice| terms.touches(choice))
    }

    fn filters(&self) -> bool {
        !self.0.is_empty()
    }
}

impl TermMask {
    const EMPTY: Self = Self([0; TERM_WORDS]);

    fn word_of(&self, word: usize) -> WordBits {
        let word = word % TERM_WORDS;
        WordBits { word, bits: self.0[word] }
    }

    fn occupied_words(&self) -> Box<[WordBits]> {
        (0..TERM_WORDS).map(|word| self.word_of(word)).filter(|part| part.bits != 0).collect()
    }

    fn remove(&mut self, parts: &[WordBits]) {
        for part in parts {
            self.0[part.word % TERM_WORDS] &= !part.bits;
        }
    }

    fn insert(&mut self, term: usize) {
        self.0[term / 64] |= 1 << (term % 64);
    }

    fn intersect(&mut self, other: &TermMask) {
        for (word, other) in self.0.iter_mut().zip(&other.0) {
            *word &= *other;
        }
    }

    fn union(&mut self, other: &TermMask) {
        for (word, other) in self.0.iter_mut().zip(&other.0) {
            *word |= *other;
        }
    }

    fn touches(&self, choice: &TermChoice) -> bool {
        choice.0.iter().any(|part| self.0[part.word % TERM_WORDS] & part.bits != 0)
    }
}

#[derive(Clone, Copy)]
enum Column {
    Pos,
    ConjType,
    Form,
    Surface,
    Lemma,
    LemmaBase,
    Context,
}

#[derive(Clone, Copy)]
struct Literal {
    leaf: usize,
    column: Column,
    negated: bool,
}

#[derive(Clone)]
enum Guard {
    Token(Vec<Vec<Literal>>),
    All(Vec<Guard>),
    Any(Vec<Guard>),
}

#[derive(Default)]
struct Term {
    by_column: [Vec<Literal>; COLUMN_COUNT],
}

impl Term {
    fn of(literals: Vec<Literal>) -> Self {
        let mut term = Term::default();
        for literal in literals {
            term.by_column[literal.column as usize].push(literal);
        }
        term
    }
}

fn column_terms(terms: &[Term], column: Column, leaf_hit: impl Fn(usize) -> bool) -> TermMask {
    let mut mask = TermMask::EMPTY;
    for (index, term) in terms.iter().enumerate() {
        if term.by_column[column as usize].iter().all(|literal| leaf_hit(literal.leaf) != literal.negated) {
            mask.insert(index);
        }
    }
    mask
}

#[derive(Clone, Copy)]
enum AnchorSlot {
    Surface,
    LemmaEqual,
    LemmaExact,
    LemmaBase,
}

fn anchor_slot(key: TextKey, mode: PatMode) -> Option<AnchorSlot> {
    match (key, mode) {
        (_, PatMode::Prefix | PatMode::Suffix) => None,
        (TextKey::Surface, _) => Some(AnchorSlot::Surface),
        (TextKey::Lemma, PatMode::Equal) => Some(AnchorSlot::LemmaEqual),
        (TextKey::Lemma, PatMode::Exact) => Some(AnchorSlot::LemmaExact),
        (TextKey::LemmaBase, _) => Some(AnchorSlot::LemmaBase),
        (TextKey::Pos | TextKey::ConjType | TextKey::Kana | TextKey::LemmaKana | TextKey::Form, _) => None,
    }
}

fn anchor_slots(atom: &AtomIR) -> Option<Vec<(AnchorSlot, &'static str)>> {
    let TestIR::Field { key: Key::Text(key), patterns } = atom.test else {
        return None;
    };
    patterns.iter().map(|pat| anchor_slot(key, pat.mode).map(|slot| (slot, pat.text))).collect()
}

fn anchored(atom: &AtomIR, column: Column) -> Option<Column> {
    anchor_slots(atom).map(|_| column)
}

fn column_of(atom: &AtomIR) -> Option<Column> {
    match atom.test {
        TestIR::Form(_) => Some(Column::Form),
        TestIR::Field { key: Key::Text(key), .. } => match key {
            TextKey::Pos => Some(Column::Pos),
            TextKey::ConjType => Some(Column::ConjType),
            TextKey::Surface => anchored(atom, Column::Surface),
            TextKey::Lemma => anchored(atom, Column::Lemma),
            TextKey::LemmaBase => anchored(atom, Column::LemmaBase),
            TextKey::Kana | TextKey::LemmaKana | TextKey::Form => None,
        },
        _ => None,
    }
}

#[derive(Default)]
struct LeafTable {
    atoms: Vec<AtomIR>,
    ids: HashMap<String, usize>,
    context: Vec<chain::Bool>,
    context_ids: HashMap<String, usize>,
}

impl LeafTable {
    fn literal(&mut self, atom: &AtomIR) -> Option<Literal> {
        let column = column_of(atom)?;
        let base = AtomIR { negated: false, ..*atom };
        let next = self.atoms.len();
        let leaf = *self.ids.entry(format!("{:?}", base.test)).or_insert(next);
        if leaf == next {
            self.atoms.push(base);
        }
        Some(Literal { leaf, column, negated: atom.negated })
    }

    fn context_literal(&mut self, cond: &chain::Bool) -> Literal {
        let next = self.context.len();
        let leaf = *self.context_ids.entry(format!("{cond:?}")).or_insert(next);
        if leaf == next {
            self.context.push(*cond);
        }
        Literal { leaf, column: Column::Context, negated: false }
    }
}

fn all_of(guards: Vec<Guard>) -> Option<Guard> {
    (!guards.is_empty()).then_some(Guard::All(guards))
}

fn cond_guard(cond: &CondIR, table: &mut LeafTable) -> Option<Guard> {
    let terms = cond
        .terms
        .iter()
        .map(|term| {
            let literals: Vec<Literal> = term.iter().filter_map(|atom| table.literal(atom)).collect();
            (!literals.is_empty()).then_some(literals)
        })
        .collect::<Option<Vec<_>>>()?;
    (!terms.is_empty()).then_some(Guard::Token(terms))
}

fn bool_guard(cond: &chain::Bool, locals: &[&chain::Bool], table: &mut LeafTable) -> Option<Guard> {
    match cond {
        chain::Bool::Token(chain::TokenTest {
            on: chain::Subject::At(0) | chain::Subject::All(0) | chain::Subject::After(0) | chain::Subject::Before(0),
            cond,
        }) => cond_guard(cond, table),
        chain::Bool::And(items) => all_of(items.iter().filter_map(|item| bool_guard(item, locals, table)).collect()),
        chain::Bool::Or(items) => items
            .iter()
            .map(|item| bool_guard(item, locals, table))
            .collect::<Option<Vec<_>>>()
            .map(Guard::Any),
        chain::Bool::Local(slot) => locals.get(*slot).and_then(|local| bool_guard(local, locals, table)),
        context if is_context_leaf(context) => Some(Guard::Token(vec![vec![table.context_literal(context)]])),
        _ => None,
    }
}

struct GroupGuards {
    before_branches: Vec<Guard>,
    branches: Vec<Option<Guard>>,
}

fn group_guards(group: &chain::ChainGroup, table: &mut LeafTable) -> GroupGuards {
    let mut locals: Vec<&chain::Bool> = Vec::new();
    let mut guards: Vec<Guard> = Vec::new();
    for stmt in group.body.pre {
        match stmt {
            chain::Stmt::When(cond) => guards.extend(bool_guard(cond, &locals, table)),
            chain::Stmt::Let(chain::Let::Bool(cond)) => locals.push(cond),
            chain::Stmt::Bind(_) | chain::Stmt::Let(_) => {}
        }
    }
    let alternatives: Vec<Vec<&chain::Bool>> = match group.body.rest {
        chain::Rest::Cases(arms) => arms.iter().map(|arm| arm.guards.iter().collect()).collect(),
        chain::Rest::Stages(stages) => stages
            .iter()
            .map(|stage| {
                stage
                    .steps
                    .iter()
                    .filter_map(|step| if let chain::Stmt::When(cond) = step { Some(cond) } else { None })
                    .collect()
            })
            .collect(),
        chain::Rest::Direct(_) => Vec::new(),
    };
    let branches: Vec<Option<Guard>> = alternatives
        .iter()
        .map(|conds| all_of(conds.iter().filter_map(|guard| bool_guard(guard, &locals, table)).collect()))
        .collect();
    GroupGuards { before_branches: guards, branches }
}

fn cross(left: &[Vec<Literal>], right: &[Vec<Literal>]) -> Vec<Vec<Literal>> {
    left.iter()
        .flat_map(|head| right.iter().map(move |tail| head.iter().chain(tail).copied().collect()))
        .collect()
}

fn disjunction(guard: &Guard) -> Option<Vec<Vec<Literal>>> {
    let terms = match guard {
        Guard::Token(terms) => terms.clone(),
        Guard::Any(guards) => {
            let mut terms = Vec::new();
            for guard in guards {
                terms.extend(disjunction(guard)?);
                if terms.len() > MAX_CROSSED_TERMS {
                    return None;
                }
            }
            terms
        }
        Guard::All(guards) => {
            let mut terms = vec![Vec::new()];
            for guard in guards {
                terms = cross(&terms, &disjunction(guard)?);
                if terms.len() > MAX_CROSSED_TERMS {
                    return None;
                }
            }
            terms
        }
    };
    (terms.len() <= MAX_CROSSED_TERMS).then_some(terms)
}

type TermKey = Vec<(usize, u8, bool)>;

fn term_key(literals: &[Literal]) -> TermKey {
    let mut key: TermKey =
        literals.iter().map(|literal| (literal.leaf, literal.column as u8, literal.negated)).collect();
    key.sort_unstable();
    key.dedup();
    key
}

#[derive(Default)]
struct TermTable {
    terms: Vec<Term>,
    known: HashMap<TermKey, usize>,
}

impl TermTable {
    fn term(&mut self, literals: Vec<Literal>) -> Option<usize> {
        match self.known.entry(term_key(&literals)) {
            Entry::Occupied(found) => Some(*found.get()),
            Entry::Vacant(_) if self.terms.len() == MAX_TERMS => None,
            Entry::Vacant(slot) => {
                self.terms.push(Term::of(literals));
                Some(*slot.insert(self.terms.len() - 1))
            }
        }
    }

    fn mask(&mut self, guard: &Guard) -> Option<TermMask> {
        let mut mask = TermMask::EMPTY;
        if let Guard::Any(guards) = guard {
            for guard in guards {
                mask.union(&self.mask(guard)?);
            }
        } else {
            for literals in disjunction(guard)? {
                mask.insert(self.term(literals)?);
            }
        }
        Some(mask)
    }

    fn choices(&mut self, guard: &Guard) -> Vec<TermMask> {
        match (self.mask(guard), guard) {
            (Some(mask), _) => vec![mask],
            (None, Guard::All(guards)) => guards.iter().flat_map(|guard| self.choices(guard)).collect(),
            (None, _) => Vec::new(),
        }
    }

    fn filters(&mut self, group: &GroupGuards) -> GroupFilters {
        let branches: Vec<Vec<TermMask>> = group
            .branches
            .iter()
            .map(|guard| guard.as_ref().map(|guard| self.choices(guard)).unwrap_or_default())
            .collect();
        let any_branch = branches
            .iter()
            .map(|choices| choices.first())
            .try_fold(TermMask::EMPTY, |mut any, choice| {
                any.union(choice?);
                Some(any)
            })
            .filter(|_| !branches.is_empty());
        let before: Vec<TermMask> =
            group.before_branches.iter().flat_map(|guard| self.choices(guard)).collect();
        GroupFilters {
            whole: TermFilter::of(before.into_iter().chain(any_branch)),
            branches: branches.into_iter().map(TermFilter::of).collect(),
        }
    }
}

struct GroupFilters {
    whole: TermFilter,
    branches: Vec<TermFilter>,
}

type LeafMaps = HashMap<&'static str, LeafMask>;

#[derive(Default)]
struct AnchorLeaves {
    surface: LeafMaps,
    lemma_direct: LeafMaps,
    lemma_untagged: LeafMaps,
    lemma_base: LeafMaps,
}

fn note_leaf(maps: &mut LeafMaps, text: &'static str, leaf: usize) {
    maps.entry(text).or_insert(LeafMask::EMPTY).insert(leaf);
}

impl AnchorLeaves {
    fn register(&mut self, leaf: usize, atom: &AtomIR) {
        for (slot, text) in anchor_slots(atom).into_iter().flatten() {
            match slot {
                AnchorSlot::Surface => note_leaf(&mut self.surface, text, leaf),
                AnchorSlot::LemmaEqual => {
                    note_leaf(&mut self.lemma_direct, text, leaf);
                    note_leaf(&mut self.lemma_untagged, text, leaf);
                }
                AnchorSlot::LemmaExact => note_leaf(&mut self.lemma_direct, text, leaf),
                AnchorSlot::LemmaBase => note_leaf(&mut self.lemma_base, text, leaf),
            }
        }
    }
}

struct TextEntry {
    leaves: LeafMask,
    terms: TermMask,
}

struct TextTable {
    entries: HashMap<&'static str, TextEntry>,
    default: TermMask,
}

impl TextTable {
    fn build(maps: LeafMaps, terms: &[Term], column: Column) -> Self {
        let entries = maps
            .into_iter()
            .map(|(text, leaves)| {
                let hit_terms = column_terms(terms, column, |leaf| leaves.contains(leaf));
                (text, TextEntry { leaves, terms: hit_terms })
            })
            .collect();
        TextTable { entries, default: column_terms(terms, column, |_| false) }
    }

    fn terms(&self, text: &str) -> TermMask {
        self.entries.get(text).map_or(self.default, |entry| entry.terms)
    }
}

struct IdTable {
    slots: Vec<OnceLock<TermMask>>,
}

impl IdTable {
    fn new(len: usize) -> Self {
        IdTable { slots: (0..len).map(|_| OnceLock::new()).collect() }
    }

    fn terms(&self, id: u16, compute: impl FnOnce() -> TermMask) -> TermMask {
        match self.slots.get(usize::from(id)) {
            Some(slot) => *slot.get_or_init(compute),
            None => compute(),
        }
    }
}

struct GuardIndex {
    groups: Vec<GroupFilters>,
    terms: Vec<Term>,
    leaves: Vec<AtomIR>,
    context_leaves: Vec<chain::Bool>,
    context_dependents: Vec<Box<[WordBits]>>,
    pos: IdTable,
    conj_type: IdTable,
    form: IdTable,
    surface: TextTable,
    lemma_direct: TextTable,
    lemma_untagged: TextTable,
    lemma_base: TextTable,
}

impl GuardIndex {
    fn build() -> Result<Self, String> {
        let mut table = LeafTable::default();
        let guards: Vec<GroupGuards> = RULE_GROUPS.iter().map(|group| group_guards(group, &mut table)).collect();
        for (kind, count) in [("guard", table.atoms.len()), ("context", table.context.len())] {
            if count > MAX_LEAVES {
                return Err(format!("chain {kind} has {count} leaves, over the LeafMask capacity of {MAX_LEAVES}"));
            }
        }
        let mut term_table = TermTable::default();
        let groups = guards.iter().map(|group| term_table.filters(group)).collect();
        let terms = term_table.terms;
        let mut anchors = AnchorLeaves::default();
        for (leaf, atom) in table.atoms.iter().enumerate() {
            anchors.register(leaf, atom);
        }
        let mut dependents = vec![TermMask::EMPTY; table.context.len()];
        for (index, term) in terms.iter().enumerate() {
            for literal in &term.by_column[Column::Context as usize] {
                dependents[literal.leaf].insert(index);
            }
        }
        Ok(GuardIndex {
            groups,
            leaves: table.atoms,
            context_leaves: table.context,
            context_dependents: dependents.iter().map(TermMask::occupied_words).collect(),
            pos: IdTable::new(POS_TABLE_LEN),
            conj_type: IdTable::new(CONJ_TYPE_TABLE_LEN),
            form: IdTable::new(CForm::DENSE_COUNT),
            surface: TextTable::build(anchors.surface, &terms, Column::Surface),
            lemma_direct: TextTable::build(anchors.lemma_direct, &terms, Column::Lemma),
            lemma_untagged: TextTable::build(anchors.lemma_untagged, &terms, Column::Lemma),
            lemma_base: TextTable::build(anchors.lemma_base, &terms, Column::LemmaBase),
            terms,
        })
    }

    fn token_column_terms(&self, column: Column, token: &Token) -> TermMask {
        column_terms(&self.terms, column, |leaf| atom_hit(&self.leaves[leaf], token))
    }

    fn lemma_terms(&self, token: &Token) -> TermMask {
        let direct = self.lemma_direct.entries.get(token.lemma.as_str());
        let untagged_text = token.lemma_untagged();
        let untagged = (untagged_text.len() != token.lemma.as_str().len())
            .then(|| self.lemma_untagged.entries.get(untagged_text))
            .flatten();
        match (direct, untagged) {
            (None, None) => self.lemma_direct.default,
            (Some(entry), None) | (None, Some(entry)) => entry.terms,
            (Some(direct), Some(untagged)) => {
                let mut leaves = direct.leaves;
                leaves.union(&untagged.leaves);
                column_terms(&self.terms, Column::Lemma, |leaf| leaves.contains(leaf))
            }
        }
    }

    fn drop_unmet_context(
        &self,
        terms: &mut TermMask,
        token: &Token,
        state: &ChainState,
        input: &ChainInput<'_>,
    ) {
        for (cond, dependents) in self.context_leaves.iter().zip(&self.context_dependents) {
            if !context_hit(cond, state, input, token) {
                terms.remove(dependents);
            }
        }
    }

    fn token_terms(&self, token: &Token) -> TermMask {
        let mut terms = self.surface.terms(&surface_for_match(token));
        terms.intersect(&self.lemma_terms(token));
        terms.intersect(&self.lemma_base.terms(token.lemma_base()));
        terms.intersect(&self.pos.terms(token.pos.dense_id(), || self.token_column_terms(Column::Pos, token)));
        terms.intersect(&self.conj_type.terms(token.conjugation_type.dense_id(), || {
            self.token_column_terms(Column::ConjType, token)
        }));
        terms.intersect(&self.form.terms(token.form.dense_id(), || self.token_column_terms(Column::Form, token)));
        terms
    }
}

fn built_index() -> &'static Result<GuardIndex, String> {
    static INDEX: OnceLock<Result<GuardIndex, String>> = OnceLock::new();
    INDEX.get_or_init(GuardIndex::build)
}

pub fn validate() -> Result<(), String> {
    built_index().as_ref().map(|_| ()).map_err(Clone::clone)
}

fn index() -> &'static GuardIndex {
    built_index().as_ref().expect("first_token::validate runs in validate_loaded_tables before any translation")
}

#[derive(Clone, Copy)]
pub struct BranchFilter<'f> {
    terms: &'f TermMask,
    branches: &'static [TermFilter],
}

impl BranchFilter<'_> {
    pub fn may_match(&self, branch: usize) -> bool {
        self.branches.get(branch).is_none_or(|filter| filter.passes(self.terms))
    }
}

pub struct TokenFacts {
    terms: TermMask,
    index: &'static GuardIndex,
}

pub fn facts(state: &ChainState, input: &ChainInput<'_>) -> Option<TokenFacts> {
    let token = input.tokens.get(state.cursor)?;
    let index = index();
    let mut terms = index.token_terms(token);
    index.drop_unmet_context(&mut terms, token, state, input);
    Some(TokenFacts { terms, index })
}

impl TokenFacts {
    pub fn group_may_match(&self, group: usize) -> bool {
        self.index.groups[group].whole.passes(&self.terms)
    }

    pub fn branch_filter(&self, group: usize) -> BranchFilter<'_> {
        BranchFilter { terms: &self.terms, branches: &self.index.groups[group].branches }
    }

    pub fn group_has_guard(&self, group: usize) -> bool {
        self.index.groups[group].whole.filters()
    }
}
