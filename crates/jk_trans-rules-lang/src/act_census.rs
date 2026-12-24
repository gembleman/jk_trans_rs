use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use crate::act_ast::ParsedAction;
use crate::act_view::Run;
use jk_trans_rules_ir::census_switch;

use crate::census::{self, ACT_CELL, ACT_READ};
use crate::rewrite_syntax::{Col, Filter};

pub(crate) type CellKey = (u32, u32, usize, usize);

thread_local! {
    static BLOCK_CELLS: RefCell<HashMap<CellKey, bool>> = RefCell::new(HashMap::new());
}

pub(crate) fn new_block() {
    if census_switch::enabled() {
        BLOCK_CELLS.with(|cells| cells.borrow_mut().clear());
    }
}

fn first_visit(key: CellKey) -> bool {
    BLOCK_CELLS.with(|cells| match cells.borrow_mut().entry(key) {
        Entry::Vacant(slot) => {
            slot.insert(false);
            true
        }
        Entry::Occupied(_) => false,
    })
}

fn claim(key: CellKey) -> bool {
    BLOCK_CELLS.with(|cells| !std::mem::replace(cells.borrow_mut().entry(key).or_insert(false), true))
}

pub(crate) fn cell_planned(key: CellKey, raw: &str, parsed: &ParsedAction) {
    if !census_switch::enabled() {
        return;
    }
    let first = first_visit(key);
    census::act(ACT_CELL, if first { "first_visit" } else { "revisit" });
    let order_form = parsed.head.is_order_form();
    if first && order_form {
        census::act(ACT_CELL, "first_visit_order");
    }
    if first && !order_form {
        census::amount(ACT_CELL, "text_bytes", raw.len());
        if parsed.body.is_err() {
            census::act(ACT_CELL, "lex_failed");
        }
    }
}

fn tally_once(key: CellKey, form: &'static str) {
    census::act(ACT_READ, form);
    if claim(key) {
        census::act(ACT_CELL, form);
    }
}

pub(crate) fn order_read(key: CellKey, operands: &str) {
    if !census_switch::enabled() {
        return;
    }
    tally_once(key, "head_order");
    if operands.contains('[') {
        tally_once(key, "head_order_indexed");
    }
}

pub(crate) struct ReadTally {
    cell: Option<CellKey>,
    first_pass: Cell<Option<bool>>,
}

impl ReadTally {
    pub(crate) fn of(cell: CellKey) -> Self {
        ReadTally { cell: Some(cell), first_pass: Cell::new(None) }
    }

    pub(crate) fn silent() -> Self {
        ReadTally { cell: None, first_pass: Cell::new(None) }
    }

    pub(crate) fn active(&self) -> bool {
        self.cell.is_some() && census_switch::enabled()
    }

    pub(crate) fn form(&self, form: &'static str) {
        let Some(cell) = self.cell else { return };
        if !census_switch::enabled() {
            return;
        }
        census::act(ACT_READ, form);
        let first = self.first_pass.get().unwrap_or_else(|| {
            let first = claim(cell);
            self.first_pass.set(Some(first));
            first
        });
        if first {
            census::act(ACT_CELL, form);
        }
    }

    pub(crate) fn quoting(&self, value: Run) {
        if !self.active() {
            return;
        }
        match value.literal_mix() {
            (true, false) => self.form("quoted_whole_value"),
            (true, true) => self.form("quoted_glue"),
            _ => {}
        }
    }
}

pub(crate) fn filter_form(filter: Filter) -> &'static str {
    match filter {
        Filter::Kata => "filter_kata",
        Filter::Hira => "filter_hira",
        Filter::NoLong => "filter_nolong",
        Filter::Udan => "filter_udan",
        Filter::Edan => "filter_edan",
        Filter::Stretch => "filter_stretch",
        Filter::Godan => "filter_godan",
        Filter::Row => "filter_row",
        Filter::Dict => "filter_dict",
        Filter::ElongBase => "filter_elbase",
    }
}

pub(crate) fn edit_key_forms(key: u8) -> (&'static str, &'static str) {
    match key {
        b's' => ("key_s", "empty_s"),
        b'p' => ("key_p", "empty_p"),
        b'l' => ("key_l", "empty_l"),
        b't' => ("key_t", "empty_t"),
        b'f' => ("key_f", "empty_f"),
        b'r' => ("key_r", "empty_r"),
        _ => ("key_k", "empty_k"),
    }
}

pub(crate) fn by_form_owner(col: Col) -> &'static str {
    match col {
        Col::Pos => "by_form_p",
        Col::ConjType => "by_form_t",
        _ => "by_form_f",
    }
}
