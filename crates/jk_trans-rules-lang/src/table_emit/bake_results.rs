use super::{collocation_entry, compound_word, text};
use jk_trans_rules_ir::lexicon_rules::{ClassCostRow, ClassShift, ClassSurfaces, CollocationRow, CompoundRow};

const DATA: &str = "jk_trans_rules_ir::lexicon_rules";

fn strs(items: &[&str]) -> String {
    let parts: Vec<String> = items.iter().map(|item| text(item)).collect();
    format!("&[{}]", parts.join(", "))
}

pub(crate) fn class_shift(found: &ClassShift) -> String {
    let surfaces = match found.surfaces {
        ClassSurfaces::Chars { first, last, spared } => {
            format!("{DATA}::ClassSurfaces::Chars {{ first: {first:?}, last: {last:?}, spared: {} }}", text(spared))
        }
        ClassSurfaces::Listed(listed) => format!("{DATA}::ClassSurfaces::Listed({})", strs(listed)),
    };
    format!("{DATA}::ClassShift {{ surfaces: {surfaces}, delta: {} }}", found.delta)
}

pub(crate) fn collocation_row(row: &CollocationRow) -> String {
    format!(
        "{DATA}::CollocationRow {{ nouns: {}, particles: {}, verbs: {}, \
         cond: {DATA}::CollocCondSet::from_bits({}), entry: {} }}",
        strs(row.nouns),
        strs(row.particles),
        strs(row.verbs),
        row.cond.bits(),
        collocation_entry(&row.entry)
    )
}

pub(crate) fn compound_row(row: &CompoundRow) -> String {
    format!(
        "{DATA}::CompoundRow {{ head: {}, tail: {}, word: {} }}",
        text(row.head),
        text(row.tail),
        compound_word(&row.word)
    )
}

pub(crate) fn class_cost_row(row: &ClassCostRow) -> String {
    format!("{DATA}::ClassCostRow {{ pos_prefix: {}, shift: {} }}", text(row.pos_prefix), class_shift(&row.shift))
}
