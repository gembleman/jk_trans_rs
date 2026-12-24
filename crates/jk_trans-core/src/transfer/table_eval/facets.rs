use std::borrow::Cow;

use crate::data_table::DataTable;
use crate::noun_facet::{self, FacetId};
use super::static_tables::LOOKUP_TABLES;
use jk_trans_rules_ir::table_ir::fixed::{CellIR, CondIR, Key, Pat, TableIR, TestIR};

struct LoweredFacets {
    by_address: Vec<(usize, Vec<FacetId>)>,
}

static LOWERED: DataTable<LoweredFacets> = DataTable::new(lower_active_tables);

fn address(patterns: &[Pat]) -> usize {
    patterns.as_ptr() as usize
}

fn cell_conds(cell: &CellIR) -> Vec<CondIR> {
    match cell {
        CellIR::Token(cond) | CellIR::Chain(_, cond) | CellIR::Facts(cond) => vec![*cond],
        CellIR::Sequence(positions) => positions.iter().map(|position| position.cond).collect(),
        CellIR::Window(steps) => steps.iter().map(|step| step.cond).collect(),
        CellIR::Free | CellIR::Surface(_) | CellIR::Frames(_) | CellIR::Enum(_) => Vec::new(),
    }
}

fn lower_active_tables() -> Result<LoweredFacets, String> {
    lower_tables(&LOOKUP_TABLES)
}

fn lower_tables(tables: &[TableIR]) -> Result<LoweredFacets, String> {
    let mut by_address = Vec::new();
    for table in tables {
        let conds = table.rows.iter().flat_map(|row| row.cells.iter()).flat_map(cell_conds);
        for atom in conds.flat_map(|cond| cond.terms.iter()).flat_map(|term| term.iter()) {
            let TestIR::Field { key: Key::NounFacet, patterns } = atom.test else { continue };
            let ids = noun_facet::checked_facet_ids(patterns.iter().map(|pat| pat.text))
                .map_err(|name| format!("{}: unknown noun sense facet nf={name}", table.id))?;
            by_address.push((address(patterns), ids));
        }
    }
    by_address.sort_by_key(|(at, _)| *at);
    by_address.dedup_by_key(|(at, _)| *at);
    Ok(LoweredFacets { by_address })
}

pub fn check_facets() -> Result<(), String> {
    LOWERED.check()
}

pub fn check_facets_in(tables: &[TableIR]) -> Result<(), String> {
    lower_tables(tables).map(|_| ())
}

pub fn lowered(patterns: &[Pat]) -> Cow<'static, [FacetId]> {
    let table = LOWERED.get();
    match table.by_address.binary_search_by_key(&address(patterns), |(at, _)| *at) {
        Ok(found) => Cow::Borrowed(table.by_address[found].1.as_slice()),
        Err(_) => Cow::Owned(noun_facet::facet_ids(patterns.iter().map(|pat| pat.text))),
    }
}
