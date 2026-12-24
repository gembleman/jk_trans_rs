use super::*;

#[derive(Clone, Copy)]
pub(super) enum RejectMove {
    Left,
    Slot(i32),
    Right,
}

impl std::fmt::Display for RejectMove {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RejectMove::Left => f.write_str("left"),
            RejectMove::Slot(relative) => write!(f, "slot {relative}"),
            RejectMove::Right => f.write_str("right"),
        }
    }
}

pub(super) fn movable_reject_pass(rows: &[Rule], origin: &Origin, out: &mut Vec<(usize, Diagnostic)>, summary: &mut Summary) {
    for (index, row) in rows.iter().enumerate() {
        let all_one = |upto: usize| row.slots.iter().take(upto).all(|slot| slot.quant == QuantIR::One);
        let flat = origin.rows[index].lines == row.slots.len();
        for (t, reject) in row.view.slice(row.rule.rejects).iter().enumerate() {
            let item = row.view.slice(reject.atoms);
            let mut rels: Vec<i32> = item.iter().map(|atom| atom.at.0).collect();
            rels.sort_unstable();
            rels.dedup();
            let single = match rels[..] {
                [relative] => match usize::try_from(relative) {
                    Err(_) if relative == -1 => Some(RejectMove::Left),
                    Ok(n) if n < row.slots.len() && flat && all_one(n + 1) => Some(RejectMove::Slot(relative)),
                    Ok(n) if n == row.slots.len() && all_one(n) => Some(RejectMove::Right),
                    _ => None,
                },
                _ => None,
            };
            let Some(target) = single else {
                context_reject(row, origin, index, t, item, out, summary);
                continue;
            };
            let (span, text) = origin.locate(index, Cell::Not(t), None, "");
            let message = format!("single-position reject `{text}` can move to `!( )` of the {target} condition");
            let mut d = diag("reject-movable", Severity::Warning, ProofStatus::AssumesContract, row, message);
            d.primary_span = Some(span);
            d.assumptions.push("reject evaluation (rewrite_table::Row::matches) uses the same condition evaluation on the same token as left, slot and right conditions".to_string());
            out.push((index, d));
            *summary.other.entry("reject-movable").or_default() += 1;
        }
    }
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
pub(super) enum StayReason {
    #[strum(serialize = "reject-stay:positions inside the pattern are mixed")]
    Inside,
    #[strum(serialize = "reject-stay:before and after directions are mixed")]
    Mixed,
    #[strum(serialize = "reject-stay:pattern end is variable, so the distance behind is unknown")]
    Variable,
    #[strum(serialize = "reject-stay:not directly adjacent to the pattern")]
    Detached,
    #[strum(serialize = "reject-stay:exceeds the context column item limit")]
    TooFar,
}

fn context_reject(
    row: &Rule,
    origin: &Origin,
    index: usize,
    t: usize,
    item: &[RejectAtomIR],
    out: &mut Vec<(usize, Diagnostic)>,
    summary: &mut Summary,
) {
    let mut stay = |reason: StayReason| {
        *summary.other.entry(<&str>::from(reason)).or_default() += 1;
    };
    let width = row.slots.len() as i32;
    if item.iter().any(|atom| (0..width).contains(&atom.at.0)) {
        return stay(StayReason::Inside);
    }
    let left = item.iter().all(|atom| atom.at.0 < 0);
    if !left && !item.iter().all(|atom| atom.at.0 >= width) {
        return stay(StayReason::Mixed);
    }
    let distance_of = |atom: &RejectAtomIR| if left { -i64::from(atom.at.0) } else { i64::from(atom.at.0) - i64::from(width) + 1 };
    let mut distances: Vec<i64> = item.iter().map(distance_of).collect();
    distances.sort_unstable();
    distances.dedup();
    if !left && row.slots.iter().any(|slot| slot.quant != QuantIR::One) {
        return stay(StayReason::Variable);
    }
    if distances[0] != 1 {
        return stay(StayReason::Detached);
    }
    let farthest = distances[distances.len() - 1];
    let Ok(farthest) = usize::try_from(farthest) else { return stay(StayReason::TooFar) };
    if farthest > MAX_SLOTS {
        return stay(StayReason::TooFar);
    }
    let (span, text) = origin.locate(index, Cell::Not(t), None, "");
    let atoms: Vec<&str> = text.split(" & ").collect();
    let fillers = farthest - distances.len();
    let mut entries: Vec<String> = vec!["_".to_string(); farthest];
    if atoms.len() == item.len() {
        for (reject_atom, atom) in item.iter().zip(&atoms) {
            let distance = distance_of(reject_atom);
            let cond = atom.split_once(':').map_or(atom.trim(), |(_, cond)| cond.trim());
            let entry = &mut entries[distance as usize - 1];
            if entry == "_" {
                *entry = cond.to_string();
            } else {
                entry.push(' ');
                entry.push_str(cond);
            }
        }
    }
    if left {
        entries.reverse();
    }
    let side = if left { RejectMove::Left } else { RejectMove::Right };
    let message = format!(
        "reject `{text}` continues {} the pattern for {farthest} slots{}, so it can move to a `reject {side} {{ … }}` context column (items, in text order: {})",
        if left { "before" } else { "after" },
        if fillers > 0 { format!(" (the {fillers} middle slots are `_`)") } else { String::new() },
        entries.join(" / ")
    );
    let mut d = diag("reject-movable", Severity::Warning, ProofStatus::AssumesContract, row, message);
    d.primary_span = Some(span);
    d.assumptions.push("reject evaluation (rewrite_table::Row::matches) and context column (rewrite_table::CtxSpec) use the same condition evaluation where there is no token".to_string());
    out.push((index, d));
    *summary.other.entry("reject-movable").or_default() += 1;
}

pub(super) fn redundant_anchor_pass(rows: &[Rule], origin: &Origin, out: &mut Vec<(usize, Diagnostic)>, summary: &mut Summary) {
    for (index, row) in rows.iter().enumerate() {
        let Some(loc) = &origin.rows[index].anchor else { continue };
        if !anchor_derivable(row.view, row.rule) {
            continue;
        }
        let message = format!("written anchor `{}` equals the one derived from the slot condition and can be removed (`jk_trans-rules fmt` removes it)", loc.text);
        let mut d = diag("anchor-redundant", Severity::Warning, ProofStatus::Proven, row, message);
        d.primary_span = Some(origin.span_of(index, loc, None, loc.text.len(), ""));
        out.push((index, d));
        *summary.other.entry("anchor-redundant").or_default() += 1;
    }
}
