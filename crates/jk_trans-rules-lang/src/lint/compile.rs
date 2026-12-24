use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    Whole,
    Front,
    Back,
}

pub(super) fn push_head(c: &mut Compiled, row: &Rule, pivot: usize) {
    let present = c.presence(0);
    let alts = c.alts(row.view.slice(row.slots[pivot].terms), 0);
    c.push(F::And(vec![present, alts]), Cell::Slot(pivot), None);
}

pub(super) fn ctx_column(c: &mut Compiled, items: &[SlotIR], left: bool, first: i32) -> F {
    let order: Vec<&SlotIR> = if left { items.iter().rev().collect() } else { items.iter().collect() };
    ctx_walk_f(c, &order, 0, first, if left { -1 } else { 1 })
}

fn ctx_hit(c: &mut Compiled, slot: &SlotIR, at: i32) -> F {
    let present = c.presence(at);
    let alts = c.alts(c.view.slice(slot.terms), at);
    F::And(vec![present, alts])
}

fn ctx_miss(c: &mut Compiled, slot: &SlotIR, at: i32) -> F {
    let present = c.presence(at);
    let test = c.negated(|c| c.alts(c.view.slice(slot.terms), at));
    F::Not(Box::new(F::And(vec![present, test])))
}

fn ctx_walk_f(c: &mut Compiled, order: &[&SlotIR], k: usize, next: i32, step: i32) -> F {
    let Some(&slot) = order.get(k) else { return F::T };
    let (cap, tail, stop) = match slot.quant {
        QuantIR::One => {
            let rest = ctx_walk_f(c, order, k + 1, next + step, step);
            return F::And(vec![c.alts(c.view.slice(slot.terms), next), rest]);
        }
        QuantIR::Opt => {
            let (hit, miss) = (ctx_hit(c, slot, next), ctx_miss(c, slot, next));
            let (after_hit, after_miss) = (ctx_walk_f(c, order, k + 1, next + step, step), ctx_walk_f(c, order, k + 1, next, step));
            return F::Or(vec![F::And(vec![hit, after_hit]), F::And(vec![miss, after_miss])]);
        }
        QuantIR::Greedy => (MAX_RUN, true, Some(usize::MAX)),
        QuantIR::GreedyBounded(limit) => (usize::from(limit).min(MAX_RUN), usize::from(limit) > MAX_RUN, Some(usize::from(limit))),
        QuantIR::Lazy => (MAX_RUN, true, None),
        QuantIR::LazyBounded(limit) => (usize::from(limit).min(MAX_RUN), usize::from(limit) > MAX_RUN, None),
    };
    let mut branches = Vec::new();
    for run in 0..=cap {
        let mut parts: Vec<F> = (0..run).map(|n| ctx_hit(c, slot, next + n as i32 * step)).collect();
        if stop.is_some_and(|limit| run < limit) {
            parts.push(ctx_miss(c, slot, next + run as i32 * step));
        }
        parts.push(ctx_walk_f(c, order, k + 1, next + run as i32 * step, step));
        branches.push(F::And(parts));
    }
    if tail && c.building_upper() {
        branches.push(F::And((0..=cap).map(|n| ctx_hit(c, slot, next + n as i32 * step)).collect()));
    }
    F::Or(branches)
}

fn ctx_cost(items: &[SlotIR]) -> usize {
    items
        .iter()
        .map(|slot| match slot.quant {
            QuantIR::One => 1,
            QuantIR::Opt => 2,
            QuantIR::Greedy | QuantIR::Lazy => MAX_RUN + 2,
            QuantIR::GreedyBounded(limit) | QuantIR::LazyBounded(limit) => usize::from(limit).min(MAX_RUN) + 1 + usize::from(usize::from(limit) > MAX_RUN),
        })
        .fold(1usize, |all, one| all.saturating_mul(one))
}

const CTX_BUDGET: usize = 400;

pub(super) const JOINT_CANDIDATE_CAP: usize = 24;
pub(super) const JOINT_CANDIDATE_CAP_WITH_CMP: usize = 48;

pub(super) const LITERAL_LIMIT: usize = 8;
pub(super) const NAMED_LIMIT: usize = 4;

fn ctx_has_tail(row: &Rule) -> bool {
    let tail = |items: &[SlotIR]| {
        items.iter().any(|slot| match slot.quant {
            QuantIR::Greedy | QuantIR::Lazy => true,
            QuantIR::GreedyBounded(limit) | QuantIR::LazyBounded(limit) => usize::from(limit) > MAX_RUN,
            QuantIR::One | QuantIR::Opt => false,
        })
    };
    row.ctx.as_ref().is_some_and(|ctx| tail(ctx.left) || tail(ctx.right) || ctx.not.iter().any(|(_, items)| tail(items)))
}

const MAX_OPT_SLOTS: usize = 6;

pub(super) fn compile<'v>(row: &Rule<'v>, pivot: usize) -> Compiled<'v> {
    let bounded = row.slots.iter().any(|slot| matches!(slot.quant, QuantIR::GreedyBounded(_)));
    let unmodeled = if bounded && !bounded_expandable(row) {
        Some("repetition bound (*N)")
    } else if row.ctx.as_ref().is_some_and(|ctx| ctx_cost(ctx.left).max(ctx_cost(ctx.right)).max(ctx.not.iter().map(|(_, items)| ctx_cost(items)).max().unwrap_or(1)) > CTX_BUDGET) {
        Some("optional or repeated context item (too many expansions)")
    } else {
        None
    };
    if let Some(reason) = unmodeled {
        let mut c = Compiled { star: true, ..Compiled::new(row.view) };
        push_head(&mut c, row, pivot);
        c.flag(reason);
        return c;
    }
    let mut c = if bounded { Compiled::new(row.view) } else { widened(row, pivot) };
    let stars = row.slots.iter().filter(|slot| runs(slot.quant)).count();
    let ctx_tail = ctx_has_tail(row);
    if ctx_tail {
        c.flag("repeated context item (beyond the length limit)");
    }
    c.star = (stars > 0 && !bounded) || ctx_tail;
    let opts = row.slots.iter().filter(|slot| slot.quant == QuantIR::Opt).count();
    if stars == 1 && opts <= MAX_OPT_SLOTS {
        let (lo, hi) = bounds(&mut c, row, pivot, opts);
        let lazy_after = row.slots.iter().position(|slot| runs(slot.quant)).is_some_and(|star_at| pivot > star_at && is_lazy(row.slots[star_at].quant));
        c.lo = if lazy_after { None } else { Some(lo) };
        c.pieces = vec![Piece { f: hi, cell: Cell::Slot(pivot), cond: None }];
    }
    if c.lookups > 0 {
        c.star = true;
        c.flag("dictionary(d·dx), semantic class(sc·scs) or source surface(os) condition");
    }
    if row.rule.texts.len > 0 {
        c.star = true;
        c.lo = None;
        c.flag("joined text(text) condition");
    }
    if row.ctx.as_ref().is_some_and(|ctx| ctx.tree) {
        c.star = true;
        c.lo = None;
        c.flag("係り受け context(head·dep) condition");
    }
    if row.ctx.as_ref().is_some_and(|ctx| ctx.extra) {
        c.star = true;
        c.lo = None;
        c.flag("second and later positive context blocks");
    }
    if c.reasons.contains(&REASON_REJECT_REACH) {
        c.star = true;
        c.lo = None;
    }
    c
}

fn bounds<'v>(c: &mut Compiled<'v>, row: &Rule<'v>, pivot: usize, opts: usize) -> (F, F) {
    let opt_slots: Vec<usize> = (0..row.slots.len()).filter(|&k| row.slots[k].quant == QuantIR::Opt).collect();
    let pivot_bit = opt_slots.iter().position(|&k| k == pivot);
    let star_at = row.slots.iter().position(|slot| runs(slot.quant)).unwrap_or(0);
    let tail = if pivot <= star_at { Shape::Front } else { Shape::Back };
    let cap = match row.slots[star_at].quant {
        QuantIR::LazyBounded(limit) => usize::from(limit),
        _ => usize::MAX,
    };
    let mut paths = Vec::new();
    let mut lows = Vec::new();
    let mut tails = Vec::new();
    let ctx_tail = ctx_has_tail(row);
    let (top, has_tail) = match row.slots[star_at].quant {
        QuantIR::GreedyBounded(limit) => (usize::from(limit), false),
        _ => (MAX_RUN, true),
    };
    for (run, shape, out) in (0..=top)
        .map(|run| (run, Shape::Whole, 0))
        .chain(has_tail.then_some((MAX_RUN + 1, tail, 1)))
        .filter(|&(run, _, _)| run <= cap)
    {
        for mask in 0..1u32 << opts {
            if pivot_bit.is_some_and(|bit| mask >> bit & 1 == 0) {
                continue;
            }
            let lookups_before = c.lookups;
            if let Some(path) = path_pieces(c, row, pivot, row.slots.len(), mask, run, shape) {
                let f = F::And(path.into_iter().map(|piece| piece.f).collect());
                if out == 0 {
                    if ctx_tail || c.lookups > lookups_before {
                        c.lower_build = true;
                        let low = path_pieces(c, row, pivot, row.slots.len(), mask, run, shape);
                        c.lower_build = false;
                        lows.extend(low.map(|path| F::And(path.into_iter().map(|piece| piece.f).collect())));
                    } else {
                        lows.push(f.clone());
                    }
                    paths.push(f);
                } else {
                    tails.push(f);
                }
            }
        }
    }
    let lo = F::Or(lows);
    paths.extend(tails);
    (lo, F::Or(paths))
}

pub(super) const MAX_RUN: usize = 4;
pub(super) const REJECT_REACH: u32 = (MAX_SLOTS * (MAX_RUN + 1)) as u32;
pub(super) const REASON_REJECT_REACH: &str = "reject: distance limit";

pub(super) fn runs(quant: QuantIR) -> bool {
    matches!(quant, QuantIR::Greedy | QuantIR::GreedyBounded(_) | QuantIR::Lazy | QuantIR::LazyBounded(_))
}

pub(super) fn is_lazy(quant: QuantIR) -> bool {
    matches!(quant, QuantIR::Lazy | QuantIR::LazyBounded(_))
}

const MAX_BOUNDED_PATHS: usize = 128;

fn bounded_expandable(row: &Rule) -> bool {
    let mut repeats = row.slots.iter().filter(|slot| runs(slot.quant));
    let (Some(slot), None) = (repeats.next(), repeats.next()) else { return false };
    let QuantIR::GreedyBounded(limit) = slot.quant else { return false };
    let opts = row.slots.iter().filter(|slot| slot.quant == QuantIR::Opt).count();
    opts <= MAX_OPT_SLOTS && (usize::from(limit) + 1) << opts <= MAX_BOUNDED_PATHS
}

pub(super) fn widened<'v>(row: &Rule<'v>, pivot: usize) -> Compiled<'v> {
    let mut c = Compiled::new(row.view);
    let limit = row.slots.iter().position(|slot| runs(slot.quant)).unwrap_or(row.slots.len());
    let opts: Vec<usize> = (0..limit).filter(|&k| row.slots[k].quant == QuantIR::Opt).collect();
    if limit < row.slots.len() {
        c.flag("repeated slot(~)");
    }
    if pivot >= limit || opts.len() > MAX_OPT_SLOTS {
        c.flag(if pivot >= limit { "anchor slot is after a repeated slot" } else { "7 or more optional slots" });
        push_head(&mut c, row, pivot);
        return c;
    }
    let pivot_bit = opts.iter().position(|&k| k == pivot);
    let mut paths: Vec<Vec<Piece>> = Vec::new();
    for mask in 0..1u32 << opts.len() {
        if pivot_bit.is_some_and(|bit| mask >> bit & 1 == 0) {
            continue;
        }
        paths.extend(path_pieces(&mut c, row, pivot, limit, mask, 0, Shape::Whole));
    }
    if (ctx_has_tail(row) || c.lookups > 0) && limit == row.slots.len() {
        c.lower_build = true;
        let mut lows = Vec::new();
        for mask in 0..1u32 << opts.len() {
            if pivot_bit.is_some_and(|bit| mask >> bit & 1 == 0) {
                continue;
            }
            lows.extend(path_pieces(&mut c, row, pivot, limit, mask, 0, Shape::Whole).map(|path| F::And(path.into_iter().map(|piece| piece.f).collect())));
        }
        c.lower_build = false;
        c.lo = Some(F::Or(lows));
    }
    if paths.len() == 1 {
        c.pieces = paths.pop().unwrap_or_default();
    } else {
        let first = opts.first().copied().unwrap_or(0);
        let joined = paths.into_iter().map(|path| F::And(path.into_iter().map(|piece| piece.f).collect())).collect();
        c.push(F::Or(joined), Cell::Slot(first), None);
    }
    c
}

fn is_dict_atom(atom: &RawAtom) -> bool {
    atom.field == Column::Named && atom.pats.first().is_some_and(|(name, _)| name.starts_with("d=") || name.starts_with("dx=") || name.starts_with("sc=") || name.starts_with("scs=") || name.starts_with("ss="))
}

pub(super) fn widen_dict(f: &F, atoms: &[RawAtom], positive: bool) -> F {
    match f {
        F::A(id) if is_dict_atom(&atoms[*id]) => {
            if positive { F::T } else { F::Not(Box::new(F::T)) }
        }
        F::T | F::A(_) => f.clone(),
        F::Not(inner) => F::Not(Box::new(widen_dict(inner, atoms, !positive))),
        F::And(parts) => F::And(parts.iter().map(|part| widen_dict(part, atoms, positive)).collect()),
        F::Or(parts) => F::Or(parts.iter().map(|part| widen_dict(part, atoms, positive)).collect()),
    }
}
