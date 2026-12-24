use crate::transfer::rules_loaded;
use jk_trans_rules_ir::table_ir::fixed::TableIR;

pub mod embedded {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../generated/skeleton/table_ir.rs"));
}

pub use embedded::*;

pub(in crate::transfer::table_eval) struct LookupTables;

impl std::ops::Deref for LookupTables {
    type Target = [TableIR];

    #[track_caller]
    fn deref(&self) -> &[TableIR] {
        rules_loaded::lookup_tables()
    }
}

pub(in crate::transfer::table_eval) static LOOKUP_TABLES: LookupTables = LookupTables;
