use super::*;

pub(super) struct Compiled<'v> {
    pub(super) view: &'v RewriteIR<'v>,
    pub(super) atoms: Vec<RawAtom<'v>>,
    pub(super) pieces: Vec<Piece>,
    pub(super) star: bool,
    pub(super) lo: Option<F>,
    pub(super) reasons: Vec<&'static str>,
    pub(super) lookups: usize,
    pub(super) flip: bool,
    pub(super) lower_build: bool,
}

impl<'v> Compiled<'v> {
    pub(super) fn new(view: &'v RewriteIR<'v>) -> Self {
        Compiled { view, atoms: Vec::new(), pieces: Vec::new(), star: false, lo: None, reasons: Vec::new(), lookups: 0, flip: false, lower_build: false }
    }

    pub(super) fn building_upper(&self) -> bool {
        self.flip == self.lower_build
    }

    pub(super) fn negated(&mut self, build: impl FnOnce(&mut Self) -> F) -> F {
        let saved = self.flip;
        self.flip = !saved;
        let f = build(self);
        self.flip = saved;
        f
    }

    pub(super) fn exact(&self) -> bool {
        self.reasons.is_empty()
    }

    pub(super) fn flag(&mut self, reason: &'static str) {
        if !self.reasons.contains(&reason) {
            self.reasons.push(reason);
        }
    }

    pub(super) fn atom(&mut self, pos: i32, field: Field, pats: Vec<(String, bool)>) -> F {
        self.atoms.push(RawAtom { pos, field: Column::Cell(field), pats: pats.into(), test: None });
        F::A(self.atoms.len() - 1)
    }

    pub(super) fn presence(&mut self, pos: i32) -> F {
        self.atom(pos, Field::Presence, Vec::new())
    }

    pub(super) fn opaque(&mut self, pos: i32, name: String, test: DictTest<'v>) -> F {
        self.atoms.push(RawAtom { pos, field: Column::Named, pats: vec![(name, false)].into(), test });
        F::A(self.atoms.len() - 1)
    }

    pub(super) fn pats(&self, field: Field, values: SliceId<CompareIR>) -> Vec<(String, bool)> {
        self.view
            .slice(values)
            .iter()
            .map(|pat| (self.view.text(pat.text).to_string(), if field.compares_by_prefix() { pat.mode != CompareMode::Exact } else { pat.mode == CompareMode::Prefix }))
            .collect()
    }

    pub(super) fn cond(&mut self, cond: &CondIR, pos: i32) -> F {
        let present = self.presence(pos);
        let view = self.view;
        let test = |field: TestField| Some((field, OpaqueTest { view, pred: cond.pred }));
        let base = match cond.pred {
            PredicateIR::MissingToken => return if cond.neg { present } else { F::Not(Box::new(present)) },
            PredicateIR::Adjacent => F::And(vec![present, self.atom(pos, Field::Adjacent, Vec::new())]),
            PredicateIR::Stretch => F::And(vec![present, self.opaque(pos, ELONGATION_ATOM.to_string(), None)]),
            PredicateIR::Vacant => {
                let whitespace = self.atom(pos, Field::Pos, vec![(VACANT_POS.to_string(), true)]);
                F::And(vec![present, whitespace, self.opaque(pos, VACANT_ATOM.to_string(), None)])
            }
            PredicateIR::Same(..) => F::And(vec![present, self.opaque(pos, format!("cmp:{}", opaque_name(view, &cond.pred)), test(TestField::Compare))]),
            PredicateIR::OriginSurface { .. } => {
                self.lookups += 1;
                return if self.building_upper() { F::T } else { F::Not(Box::new(F::T)) };
            }
            PredicateIR::Dict { exact, values } => self.lookup_atom(present, pos, if exact { "dx" } else { "d" }, values, cond.neg, test(TestField::Lookup)),
            PredicateIR::SemClass { values } => self.lookup_atom(present, pos, "sc", values, cond.neg, test(TestField::Lookup)),
            PredicateIR::SemClassSuffix { values } => {
                self.lookup_atom(present, pos, "scs", values, cond.neg, test(TestField::Lookup))
            }
            PredicateIR::SemClassSurface { values } => {
                self.lookup_atom(present, pos, "ss", values, cond.neg, test(TestField::Lookup))
            }
            PredicateIR::NounClass { values } => self.lookup_atom(present, pos, "nc", values, cond.neg, test(TestField::Lookup)),
            PredicateIR::NounFacet { values } => self.lookup_atom(present, pos, "nf", values, cond.neg, test(TestField::Lookup)),
            PredicateIR::JoinedNounFacet { values } => self.lookup_atom(present, pos, "nj", values, cond.neg, test(TestField::Lookup)),
            PredicateIR::WlspCode { values } => self.lookup_atom(present, pos, "wc", values, cond.neg, test(TestField::Lookup)),
            PredicateIR::Government { values } => self.lookup_atom(present, pos, "gov", values, cond.neg, test(TestField::Lookup)),
            PredicateIR::Extern { values } => self.lookup_atom(present, pos, "ex", values, cond.neg, test(TestField::Lookup)),
            PredicateIR::Mark { values } => self.lookup_atom(present, pos, "mk", values, cond.neg, test(TestField::Lookup)),
            PredicateIR::FormKind { values } => {
                let names: Vec<&str> = view.slice(values).iter().map(|pat| view.text(pat.text)).collect();
                let pats = FormSet::of_kinds(&names).spellings().map(|spelling| (spelling.to_string(), false)).collect();
                F::And(vec![present, self.atom(pos, Field::Form, pats)])
            }
            PredicateIR::Compare { key, values }
                if Field::from_key(key).lists_known_constants()
                    && view.slice(values).iter().any(|pat| matches!(pat.mode, CompareMode::Suffix | CompareMode::Exact)) =>
            {
                F::And(vec![present, self.opaque(pos, opaque_name(view, &cond.pred), test(TestField::Cell(Field::from_key(key))))])
            }
            PredicateIR::Compare { key, values } => {
                let field = Field::from_key(key);
                let pats = self.pats(field, values);
                F::And(vec![present, self.atom(pos, field, pats)])
            }
            PredicateIR::Ni { values } => {
                let pats = self.pats(Field::Ni, values);
                F::And(vec![present, self.atom(pos, Field::Ni, pats)])
            }
            PredicateIR::EndsKanji { values } => {
                let pats = self.pats(Field::EndsKanji, values);
                F::And(vec![present, self.atom(pos, Field::EndsKanji, pats)])
            }
            PredicateIR::Contains { key, .. } | PredicateIR::Class { key, .. } => {
                F::And(vec![present, self.opaque(pos, opaque_name(view, &cond.pred), test(TestField::Cell(Field::from_key(key))))])
            }
        };
        if cond.neg { F::Not(Box::new(base)) } else { base }
    }

    fn lookup_atom(&mut self, present: F, pos: i32, head: &str, values: SliceId<CompareIR>, neg: bool, test: DictTest<'v>) -> F {
        self.lookups += 1;
        if self.lower_build {
            let lookup_upper = self.building_upper() != neg;
            return if lookup_upper { present } else { F::Not(Box::new(F::T)) };
        }
        let texts = self.view.slice(values).iter().map(|pat| self.view.text(pat.text).to_string()).collect();
        let name = format!("{head}={}", sorted_values(texts));
        F::And(vec![present, self.opaque(pos, name, test)])
    }

    pub(super) fn group(&mut self, conds: &[CondIR], pos: i32) -> F {
        F::And(conds.iter().map(|cond| self.cond(cond, pos)).collect())
    }

    pub(super) fn alts(&mut self, alts: &[TermIR], pos: i32) -> F {
        if alts.is_empty() {
            return F::T;
        }
        F::Or(alts.iter().map(|term| self.group(self.view.slice(term.conds), pos)).collect())
    }

    pub(super) fn push(&mut self, f: F, cell: Cell, cond: Option<CondRange>) {
        self.pieces.push(Piece { f, cell, cond });
    }

    fn push_veto(&mut self, vetoed: F, index: usize) {
        self.push(F::Not(Box::new(F::And(vec![vetoed]))), Cell::Not(index), None);
    }

    fn alts_pieces(&mut self, alts: &[TermIR], pos: i32, cell: Cell, need_present: bool) {
        if alts.len() == 1 {
            if need_present {
                let present = self.presence(pos);
                self.push(present, cell, None);
            }
            for cond in self.view.slice(alts[0].conds).iter() {
                let f = self.cond(cond, pos);
                self.push(f, cell, Some(cond.range));
            }
        } else if alts.is_empty() && need_present {
            let present = self.presence(pos);
            self.push(present, cell, None);
        } else if alts.len() > 1 {
            let mut parts = Vec::new();
            if need_present {
                parts.push(self.presence(pos));
            }
            parts.push(self.alts(alts, pos));
            self.push(F::And(parts), cell, None);
        }
    }
}

pub(super) fn path_pieces<'v>(
    c: &mut Compiled<'v>,
    row: &Rule<'v>,
    pivot: usize,
    limit: usize,
    mask: u32,
    run: usize,
    shape: Shape,
) -> Option<Vec<Piece>> {
    let star_at = row.slots.iter().position(|slot| runs(slot.quant));
    let start = c.pieces.len();
    let (placed_slots, cursor) = place_slots(&row.slots[..limit], mask, run);
    if !placed_slots[pivot].hit {
        return None;
    }
    let rejects = row.view.slice(row.rule.rejects);
    let right_known = limit == row.slots.len() && shape != Shape::Front;
    let shift = placed_slots[pivot].pos;
    let placement = CtxPlacement { shape, shift, cursor, right_known, not_base: rejects.len() };
    for (k, &placed) in placed_slots.iter().enumerate() {
        if !cut_off_by_shape(shape, k, star_at) {
            slot_pieces(c, k, &row.slots[k], placed, run, placement);
        }
    }
    neighbour_pieces(c, row.rule, placement);
    if shape != Shape::Back {
        for (index, reject) in rejects.iter().enumerate() {
            reject_piece(c, row.view.slice(reject.atoms), index, shift);
        }
    }
    if let Some(ctx) = &row.ctx {
        ctx_path_pieces(c, ctx, placement);
    }
    Some(c.pieces.split_off(start))
}

#[derive(Clone, Copy)]
struct PlacedSlot {
    pos: i32,
    hit: bool,
}

fn place_slots(slots: &[SlotIR], mask: u32, run: usize) -> (Vec<PlacedSlot>, i32) {
    let mut cursor = 0i32;
    let mut placed = Vec::with_capacity(slots.len());
    let mut opt_index = 0;
    for slot in slots {
        let hit = match slot.quant {
            QuantIR::Opt => {
                opt_index += 1;
                mask >> (opt_index - 1) & 1 == 1
            }
            QuantIR::Greedy | QuantIR::GreedyBounded(_) | QuantIR::Lazy | QuantIR::LazyBounded(_) => run > 0,
            QuantIR::One => true,
        };
        placed.push(PlacedSlot { pos: cursor, hit });
        cursor += if runs(slot.quant) { run as i32 } else { i32::from(hit) };
    }
    (placed, cursor)
}

fn cut_off_by_shape(shape: Shape, k: usize, star_at: Option<usize>) -> bool {
    star_at.is_some_and(|star| match shape {
        Shape::Back => k < star,
        Shape::Front => k > star,
        Shape::Whole => false,
    })
}

fn slot_pieces(
    c: &mut Compiled,
    k: usize,
    slot: &SlotIR,
    placed: PlacedSlot,
    run: usize,
    placement: CtxPlacement,
) {
    let alts = c.view.slice(slot.terms);
    let star = runs(slot.quant);
    let first = placed.pos - placement.shift;
    if placed.hit {
        let len = if star { run } else { 1 };
        for step in 0..len as i32 {
            c.alts_pieces(alts, first + step, Cell::Slot(k), true);
        }
    }
    if requires_next_miss(slot.quant, placed.hit, run, placement.shape) {
        let end = first + if star { run as i32 } else { 0 };
        let present = c.presence(end);
        let test = c.negated(|c| c.alts(alts, end));
        c.push(F::Not(Box::new(F::And(vec![present, test]))), Cell::Slot(k), None);
    }
}

fn requires_next_miss(quant: QuantIR, hit: bool, run: usize, shape: Shape) -> bool {
    let at_limit = matches!(quant, QuantIR::GreedyBounded(limit) if run >= usize::from(limit));
    let star = runs(quant);
    !is_lazy(quant) && !at_limit && (!hit || star) && !(star && shape == Shape::Front)
}

fn neighbour_pieces(c: &mut Compiled, rule: &RuleIR, placement: CtxPlacement) {
    let left = c.view.slice(rule.left);
    if !left.is_empty() && placement.reaches(Side::Left) {
        c.alts_pieces(left, placement.first_pos(Side::Left), Cell::Left, false);
    }
    if placement.reaches(Side::Right) {
        let right = c.view.slice(rule.right);
        c.alts_pieces(right, placement.first_pos(Side::Right), Cell::Right, false);
    }
}

fn reject_piece(c: &mut Compiled, atoms: &[RejectAtomIR], index: usize, shift: i32) {
    if atoms.iter().any(|atom| atom.at.0.unsigned_abs() > REJECT_REACH) {
        c.flag(REASON_REJECT_REACH);
        return;
    }
    let vetoed = c.negated(|c| {
        F::And(atoms.iter().map(|atom| c.group(c.view.slice(atom.conds), atom.at.0 - shift)).collect())
    });
    c.push_veto(vetoed, index);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

impl Side {
    fn cell(self) -> Cell {
        match self {
            Side::Left => Cell::Left,
            Side::Right => Cell::Right,
        }
    }
}

#[derive(Clone, Copy)]
struct CtxPlacement {
    shape: Shape,
    shift: i32,
    cursor: i32,
    right_known: bool,
    not_base: usize,
}

impl CtxPlacement {
    fn reaches(self, side: Side) -> bool {
        match side {
            Side::Left => self.shape != Shape::Back,
            Side::Right => self.right_known,
        }
    }

    fn first_pos(self, side: Side) -> i32 {
        match side {
            Side::Left => -self.shift - 1,
            Side::Right => self.cursor - self.shift,
        }
    }
}

fn plain(items: &[SlotIR]) -> bool {
    items.iter().all(|item| item.quant == QuantIR::One)
}

fn ctx_path_pieces<'v>(c: &mut Compiled<'v>, ctx: &Ctx<'v>, placement: CtxPlacement) {
    for (side, items) in [(Side::Left, ctx.left), (Side::Right, ctx.right)] {
        if placement.reaches(side) {
            ctx_side_pieces(c, items, side, placement.first_pos(side));
        }
    }
    for (t, &(is_left, items)) in ctx.not.iter().enumerate() {
        let side = if is_left { Side::Left } else { Side::Right };
        if !placement.reaches(side) {
            continue;
        }
        let first = placement.first_pos(side);
        let vetoed = c.negated(|c| ctx_side_match(c, items, side, first));
        c.push_veto(vetoed, placement.not_base + t);
    }
}

fn ctx_side_pieces(c: &mut Compiled, items: &[SlotIR], side: Side, first: i32) {
    if !plain(items) {
        let f = ctx_column(c, items, side == Side::Left, first);
        c.push(f, side.cell(), None);
        return;
    }
    for (pos, item) in outward(items, side, first) {
        let f = c.alts(c.view.slice(item.terms), pos);
        c.push(f, side.cell(), None);
    }
}

fn ctx_side_match(c: &mut Compiled, items: &[SlotIR], side: Side, first: i32) -> F {
    if !plain(items) {
        return ctx_column(c, items, side == Side::Left, first);
    }
    F::And(outward(items, side, first).map(|(pos, item)| c.alts(c.view.slice(item.terms), pos)).collect())
}

fn outward(items: &[SlotIR], side: Side, first: i32) -> impl Iterator<Item = (i32, &SlotIR)> {
    let step = match side {
        Side::Left => -1,
        Side::Right => 1,
    };
    let mut rest = items.iter();
    let nearest_first = std::iter::from_fn(move || match side {
        Side::Left => rest.next_back(),
        Side::Right => rest.next(),
    });
    nearest_first.enumerate().map(move |(k, item)| (first + k as i32 * step, item))
}
