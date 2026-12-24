use super::*;
use crate::ja_form::CForm;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::token_memo::TokenMemo;

type FirstSlotGuard = Vec<Vec<Cond>>;

const WORD_BITS: usize = 64;
const DENSE_CAP: usize = 512;

fn reads_pos(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Field(Key::Text(Col::Pos | Col::ConjType), _)
            | Kind::Contains(Col::Pos | Col::ConjType, _) | Kind::Form(_)
    )
}

fn reads_text(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Field(Key::Text(Col::Surface | Col::Lemma | Col::LemmaBase), _) | Kind::Lemma(_)
            | Kind::Contains(Col::Surface | Col::Lemma | Col::LemmaBase, _)
            | Kind::Class { key: Col::Surface | Col::Lemma | Col::LemmaBase, .. }
    )
}

fn text_guard(slots: &[Slot]) -> Option<FirstSlotGuard> {
    let reads_any_text = slots.first()
        .is_some_and(|slot| slot.alts.iter().flatten().any(|cond| reads_text(&cond.kind)));
    if !reads_any_text {
        return None;
    }
    first_slot_guard(slots, |kind| reads_pos(kind) || reads_text(kind))
}

fn first_slot_guard(slots: &[Slot], reads: impl Fn(&Kind) -> bool) -> Option<FirstSlotGuard> {
    let slot = slots.first().filter(|slot| slot.quant == Quant::One)?;
    let mut guard = Vec::new();
    for alt in &slot.alts {
        let atoms: Vec<Cond> = alt.iter().filter(|cond| reads(&cond.kind)).cloned().collect();
        if atoms.is_empty() {
            return None;
        }
        guard.push(atoms);
    }
    (!guard.is_empty()).then_some(guard)
}

fn text_part(atoms: &[Cond]) -> Option<FirstSlotGuard> {
    let text: Vec<Cond> = atoms.iter().filter(|cond| reads_text(&cond.kind)).cloned().collect();
    (!text.is_empty()).then(|| vec![text])
}

fn guard_passes(guard: Option<&FirstSlotGuard>, token: &Token) -> bool {
    guard.is_none_or(|guard| alts_token_hit(guard, token))
}

pub struct ScanEntry {
    pub row: u16,
    pub pos_guard: Option<FirstSlotGuard>,
    text_guard: Option<FirstSlotGuard>,
}

impl ScanEntry {
    fn new(row_no: u16, row: &Row) -> Self {
        Self {
            row: row_no,
            pos_guard: first_slot_guard(&row.slots, reads_pos),
            text_guard: text_guard(&row.slots),
        }
    }

    fn admits(&self, token: &Token) -> bool {
        guard_passes(self.pos_guard.as_ref(), token) && guard_passes(self.text_guard.as_ref(), token)
    }
}

type AltBits = OnceLock<Box<[u64]>>;

struct AltPlan {
    entry: usize,
    pos: Vec<Cond>,
    ctype: Vec<Cond>,
    form: Vec<Cond>,
    text: Option<FirstSlotGuard>,
}

impl AltPlan {
    fn always(entry: usize) -> Self {
        Self { entry, pos: Vec::new(), ctype: Vec::new(), form: Vec::new(), text: None }
    }

    fn of_atoms(entry: usize, atoms: &[Cond]) -> Self {
        let mut plan = Self::always(entry);
        for cond in atoms {
            let list = match &cond.kind {
                Kind::Field(Key::Text(Col::Pos), _) | Kind::Contains(Col::Pos, _) => &mut plan.pos,
                Kind::Field(Key::Text(Col::ConjType), _) | Kind::Contains(Col::ConjType, _) => {
                    &mut plan.ctype
                }
                Kind::Form(_) => &mut plan.form,
                _ => unreachable!("the first slot part-of-speech gate holds only part-of-speech, conjugation type and conjugated form conditions"),
            };
            list.push(cond.clone());
        }
        plan
    }
}

fn alt_plans(entries: &[ScanEntry]) -> Box<[AltPlan]> {
    let mut plans = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        match &entry.pos_guard {
            None => plans.push(AltPlan { text: entry.text_guard.clone(), ..AltPlan::always(at) }),
            Some(guard) => plans.extend(guard.iter().enumerate().map(|(alt, atoms)| {
                let text = entry.text_guard.as_ref().and_then(|guard| text_part(&guard[alt]));
                AltPlan { text, ..AltPlan::of_atoms(at, atoms) }
            })),
        }
    }
    plans.into_boxed_slice()
}

fn dense_slots(count: usize) -> Box<[AltBits]> {
    (0..count).map(|_| OnceLock::new()).collect()
}

#[derive(Clone, Copy)]
pub struct RowVisit {
    pub row: u16,
    pub slot: u8,
}

pub type TokenRows = Rc<[RowVisit]>;

static NEXT_INDEX_ID: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static NO_ROWS: TokenRows = Rc::from(Vec::<RowVisit>::new());
    static ROW_SCRATCH: RefCell<Vec<RowVisit>> = const { RefCell::new(Vec::new()) };
    static ROW_MEMOS: RefCell<Vec<Option<TokenMemo<TokenRows>>>> = const { RefCell::new(Vec::new()) };
}

pub struct ScanIndex {
    id: usize,
    entries: Box<[ScanEntry]>,
    alts: Box<[AltPlan]>,
    words: usize,
    pos_bits: Box<[AltBits]>,
    ctype_bits: Box<[AltBits]>,
    form_bits: Box<[AltBits]>,
}

impl ScanIndex {
    pub fn build(rows: &[Row], scan: &[u16]) -> Self {
        let entries: Box<[ScanEntry]> =
            scan.iter().map(|&row_no| ScanEntry::new(row_no, &rows[usize::from(row_no)])).collect();
        let alts = alt_plans(&entries);
        let sized = |count: usize| dense_slots(if alts.is_empty() { 0 } else { count });
        Self {
            id: NEXT_INDEX_ID.fetch_add(1, Ordering::Relaxed),
            words: alts.len().div_ceil(WORD_BITS),
            pos_bits: sized(DENSE_CAP),
            ctype_bits: sized(DENSE_CAP),
            form_bits: sized(CForm::DENSE_COUNT),
            entries,
            alts,
        }
    }

    pub fn entries(&self) -> &[ScanEntry] {
        &self.entries
    }

    fn alt_bits(&self, token: &Token, pick: fn(&AltPlan) -> &[Cond]) -> Box<[u64]> {
        let mut bits = vec![0u64; self.words];
        for (at, alt) in self.alts.iter().enumerate() {
            if pick(alt).iter().all(|cond| cond.hit_token(token)) {
                bits[at / WORD_BITS] |= 1u64 << (at % WORD_BITS);
            }
        }
        bits.into_boxed_slice()
    }

    fn visit_every_entry(&self, token: &Token, mut visit: impl FnMut(u16)) {
        for entry in self.entries.iter().filter(|entry| entry.admits(token)) {
            visit(entry.row);
        }
    }

    pub fn memoized_rows(&self, token: &Token, collect: impl FnOnce(&mut Vec<RowVisit>)) -> TokenRows {
        let slot = TokenMemo::<TokenRows>::slot_of(token);
        let found = ROW_MEMOS.with_borrow(|memos| {
            memos.get(self.id).and_then(Option::as_ref).and_then(|memo| memo.lookup(slot, token))
        });
        if let Some(found) = found {
            return found;
        }
        let mut scratch = ROW_SCRATCH.with_borrow_mut(std::mem::take);
        scratch.clear();
        collect(&mut scratch);
        let rows = if scratch.is_empty() { NO_ROWS.with(Rc::clone) } else { Rc::from(&scratch[..]) };
        ROW_SCRATCH.with_borrow_mut(|kept| *kept = scratch);
        ROW_MEMOS.with_borrow_mut(|memos| {
            if memos.len() <= self.id {
                memos.resize_with(self.id + 1, || None);
            }
            memos[self.id].get_or_insert_with(TokenMemo::new).store(slot, token, rows.clone());
        });
        rows
    }

    pub fn walk_candidates(&self, token: &Token, mut visit: impl FnMut(u16)) {
        if self.entries.is_empty() {
            return;
        }
        let (pos, ctype, form) = (
            self.pos_bits.get(usize::from(token.pos.dense_id())),
            self.ctype_bits.get(usize::from(token.conjugation_type.dense_id())),
            self.form_bits.get(usize::from(token.form.dense_id())),
        );
        let (Some(pos), Some(ctype), Some(form)) = (pos, ctype, form) else {
            return self.visit_every_entry(token, visit);
        };
        let pos = pos.get_or_init(|| self.alt_bits(token, |alt| &alt.pos));
        let ctype = ctype.get_or_init(|| self.alt_bits(token, |alt| &alt.ctype));
        let form = form.get_or_init(|| self.alt_bits(token, |alt| &alt.form));
        let whole_guard = vacant_probe::armed();
        let mut visited_entry = usize::MAX;
        for word in 0..self.words {
            let mut pending = pos[word] & ctype[word] & form[word];
            while pending != 0 {
                let alt = &self.alts[word * WORD_BITS + pending.trailing_zeros() as usize];
                pending &= pending - 1;
                if alt.entry == visited_entry {
                    continue;
                }
                let entry = &self.entries[alt.entry];
                let residual = if whole_guard { &entry.text_guard } else { &alt.text };
                if guard_passes(residual.as_ref(), token) {
                    visited_entry = alt.entry;
                    visit(entry.row);
                }
            }
        }
    }
}
