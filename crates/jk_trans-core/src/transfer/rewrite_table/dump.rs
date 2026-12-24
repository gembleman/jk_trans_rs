use std::fmt::Write as _;

use super::guards;
use super::{Anchors, Row, Table};
use crate::transfer::rewrite_syntax::fixed::{Cond, Kind, Slot, TreeColumn};

fn cond(cond: &Cond) -> String {
    let kind = match &cond.kind {
        Kind::Field(key, pats) => {
            let pats: Vec<String> = pats.iter().map(|pat| format!("{:?}{:?}", pat.mode, pat.text)).collect();
            format!("Field({key:?},[{}])", pats.join(" "))
        }
        Kind::SemClassIds(key, ids) => format!("SemClassIds({key:?},{ids:?})"),
        Kind::Lemma(pats) => {
            let pats: Vec<String> = pats.iter().map(|lemma| format!("{:?}{:?}", lemma.test, lemma.pat.text)).collect();
            format!("Lemma([{}])", pats.join(" "))
        }
        Kind::Same(pair) => format!("Same({:?},{:?})", pair.left, pair.right),
        Kind::Class { key, mask, set, min, max, span } => format!("Class({key:?},{mask:#x},{set:?},{min},{max},{span:?})"),
        Kind::Contains(key, texts) => format!("Contains({key:?},{texts:?})"),
        Kind::Form(set) => format!("Form({:?})", set.spellings().collect::<Vec<_>>()),
        Kind::NounFacet(ids) => format!("NounFacet({ids:?})"),
        Kind::Adjacent => "Adjacent".to_string(),
        Kind::Stretch => "Stretch".to_string(),
        Kind::Edge => "Edge".to_string(),
        Kind::Vacant => "Vacant".to_string(),
        Kind::Extern(ids) => format!("Extern({:?})", ids.iter().map(|&id| guards::name_of(id)).collect::<Vec<_>>()),
    };
    format!("{}{kind}@{}..{}", if cond.neg { "!" } else { "" }, cond.range.start, cond.range.end)
}

fn group(group: &[Cond]) -> String {
    group.iter().map(cond).collect::<Vec<_>>().join(" & ")
}

fn alts(alts: &[Vec<Cond>]) -> String {
    if alts.is_empty() {
        return "none".to_string();
    }
    alts.iter().map(|alt| format!("({})", group(alt))).collect::<Vec<_>>().join(" | ")
}

fn slots(out: &mut String, label: &str, slots: &[Slot]) {
    for (at, slot) in slots.iter().enumerate() {
        let _ = writeln!(out, "  {label} {at} {:?} {}", slot.quant, alts(&slot.alts));
    }
}

fn tree_column(out: &mut String, column: &TreeColumn) {
    let _ = writeln!(out, "  ctx-tree {:?} reject={} repeat={}", column.relation, column.reject, column.repeat);
    slots(out, "ctx-tree-item", &column.items);
    if let Some(next) = &column.next {
        tree_column(out, next);
    }
}

fn row(out: &mut String, number: usize, row: &Row) {
    let _ = writeln!(out, "row {number} id={:?} band={} pass={} lazy={} reads_runs={}", row.id, row.band, row.pass, row.lazy, row.reads.any());
    let _ = writeln!(out, "  left {}", alts(&row.left.alts));
    slots(out, "slot", &row.slots);
    let _ = writeln!(out, "  right {}", alts(&row.right));
    for item in &row.not {
        let atoms: Vec<String> = item.iter().map(|atom| format!("{}:{}", atom.relative, group(&atom.group))).collect();
        let _ = writeln!(out, "  reject {}", atoms.join(" & "));
    }
    if let Some(ctx) = &row.ctx {
        let _ = writeln!(out, "  ctx lazy={}", ctx.lazy);
        slots(out, "ctx-left", &ctx.left);
        slots(out, "ctx-right", &ctx.right);
        for (side, items) in &ctx.also {
            let _ = writeln!(out, "  ctx-also left={}", *side == crate::rewrite_ir::Side::Left);
            slots(out, "ctx-also-item", items);
        }
        for (side, items) in &ctx.not {
            let _ = writeln!(out, "  ctx-reject left={}", *side == crate::rewrite_ir::Side::Left);
            slots(out, "ctx-reject-item", items);
        }
        for column in &ctx.tree {
            tree_column(out, column);
        }
    }
    for text in &row.texts {
        let spec = &text.spec;
        let _ = writeln!(out, "  text {:?} trim={:?} strip={:?} {}", spec.parts, spec.trim, spec.strip, alts(&spec.alts));
    }
    for (at, slot_act) in row.acts.iter().enumerate() {
        if let Some(slot_act) = slot_act {
            for case in &slot_act.cases {
                let guard = case.guard.as_ref().map(|guard| format!(" if {} {:?}", guard.site, guard.test));
                let _ = writeln!(out, "  act {at} {:?} reads_origin={}{}", case.act, slot_act.reads_origin, guard.unwrap_or_default());
            }
        }
    }
    if let Some(order) = &row.order {
        let _ = writeln!(out, "  order {}..{} perm={:?}", order.from, order.to, order.perm);
    }
}

fn anchors(out: &mut String, label: &str, map: &Anchors) {
    let mut keys: Vec<&&str> = map.keys().collect();
    keys.sort();
    let _ = writeln!(out, "{label} keys={}", keys.len());
    for key in keys {
        let _ = writeln!(out, "  {key:?} -> {:?}", map[*key]);
    }
}

pub fn dump(table: &Table) -> String {
    let mut out = String::new();
    for (number, one) in table.rows.iter().enumerate() {
        row(&mut out, number, one);
    }
    anchors(&mut out, "by_surface", &table.by_surface);
    anchors(&mut out, "by_lemma", &table.by_lemma);
    let _ = writeln!(out, "scan {:?}", table.scan);
    let _ = writeln!(out, "stretch_scan {:?}", table.stretch_scan);
    let _ = writeln!(out, "bands {:?}", table.bands);
    let guarded = || table.scan_index.entries().iter().filter_map(|entry| Some((entry.row, entry.pos_guard.as_ref()?)));
    for (number, guard) in guarded() {
        let _ = writeln!(out, "guard {number} {}", alts(guard));
    }
    let _ = writeln!(out, "total rows={} scan={} guards={}", table.rows.len(), table.scan.len(), guarded().count());
    out
}
