use jk_trans_rules_ir::generate_ir::fixed::{Table, TableCall};

use super::chain_ir_static::static_rule_table;
use super::rules_loaded;

pub mod embedded {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../generated/skeleton/generate_ir.rs"));
}

pub use embedded::*;

static_rule_table!(GenerateTables, GENERATE_TABLES, Table, rules_loaded::generate_tables);

pub fn callee(call: &TableCall) -> &'static Table {
    rules_loaded::generate_callee(call)
}
