use std::sync::LazyLock;

use jk_trans_rules_ir::chain_ir::fixed::ChainGroup;
use jk_trans_rules_ir::fact_ir::{FactDef, ScanDef};
use jk_trans_rules_ir::generate_ir::fixed::Table;
use jk_trans_rules_ir::rules_data::RulesData;
use jk_trans_rules_ir::store::{Bump, Store};
use jk_trans_rules_ir::table_index_ir::fixed::TableIndexIR;
use jk_trans_rules_ir::table_ir::fixed::TableIR;
use jk_trans_rules_ir::wire::{Wire, WireReader};

mod generated {
    pub(crate) mod symbols {
        include!(concat!(env!("OUT_DIR"), "/symbols.rs"));
    }
    pub(crate) mod maps {
        include!(concat!(env!("OUT_DIR"), "/maps_data.rs"));
    }
    pub(crate) mod classes {
        include!(concat!(env!("OUT_DIR"), "/classes_data.rs"));
    }
    pub(crate) mod text {
        include!(concat!(env!("OUT_DIR"), "/text_ir.rs"));
    }
    pub(crate) mod chain_ops {
        pub(crate) const CHAIN_OPS: &[jk_trans_rules_ir::chain_ops::Decl<'static>] =
            include!(concat!(env!("OUT_DIR"), "/chain_ops.rs"));
    }
    pub(crate) mod chain_matchers {
        pub(crate) const CHAIN_MATCHERS: &[(&str, usize)] = include!(concat!(env!("OUT_DIR"), "/chain_matchers.rs"));
    }
    pub(crate) mod chain_groups {
        pub(crate) const CHAIN_GROUPS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/chain_groups.rs"));
    }
    pub(crate) mod forks {
        include!(concat!(env!("OUT_DIR"), "/forks.rs"));
    }
    pub(crate) mod band_plan {
        use jk_trans_rules_ir::rewrite_syntax::band_order::{
            AnalysisRust, Band, BranchRust, GrammarRust, LexicalRust, Selection, Step,
        };

        include!(concat!(env!("OUT_DIR"), "/band_plan.rs"));
    }
    pub(crate) mod context {
        include!(concat!(env!("OUT_DIR"), "/context_facts_data.rs"));
    }
}

struct Lookups {
    tables: &'static [TableIR],
    indexes: &'static [TableIndexIR],
}

fn decoded<T>(file: &'static str, bytes: &'static [u8], take: impl FnOnce(&mut WireReader<'static>) -> T) -> T {
    let store = Store::new(Box::leak(Box::new(Bump::new())));
    let mut input = WireReader::open(file, bytes, generated::classes::SKELETON_HASH, store);
    let value = take(&mut input);
    input.finish();
    value
}

static LOOKUPS: LazyLock<Lookups> = LazyLock::new(|| {
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/lookup_tables.bin"));
    decoded("lookup_tables.bin", bytes, |input| Lookups { tables: Wire::take(input), indexes: Wire::take(input) })
});

static RULE_GROUPS: LazyLock<&'static [ChainGroup]> = LazyLock::new(|| {
    decoded("chain_ir.bin", include_bytes!(concat!(env!("OUT_DIR"), "/chain_ir.bin")), Wire::take)
});

static GENERATE_TABLES: LazyLock<&'static [Table]> = LazyLock::new(|| {
    decoded("generate_ir.bin", include_bytes!(concat!(env!("OUT_DIR"), "/generate_ir.bin")), Wire::take)
});

struct ContextRules {
    facts: &'static [FactDef<'static>],
    scans: &'static [ScanDef<'static>],
}

static CONTEXT: LazyLock<ContextRules> = LazyLock::new(|| {
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/context_facts.bin"));
    decoded("context_facts.bin", bytes, |input| ContextRules { facts: Wire::take(input), scans: Wire::take(input) })
});

pub fn rules_data() -> RulesData {
    RulesData {
        skeleton_hash: generated::classes::SKELETON_HASH,
        symbol_texts: generated::symbols::SYMBOL_TEXTS,
        symbol_slots: generated::symbols::SYMBOL_SLOTS,
        maps: generated::maps::MAP_BODIES,
        chain_matchers: generated::chain_matchers::CHAIN_MATCHERS,
        chain_groups: generated::chain_groups::CHAIN_GROUPS,
        chain_ops: generated::chain_ops::CHAIN_OPS,
        rule_groups: *RULE_GROUPS,
        fork_sources: generated::forks::FORK_SOURCES,
        lookup_tables: LOOKUPS.tables,
        lookup_indexes: LOOKUPS.indexes,
        generate_tables: *GENERATE_TABLES,
        text_tables: generated::text::TEXT_TABLES,
        class_present: &generated::classes::CLASS_PRESENT,
        class_symbols: &generated::classes::CLASS_SYMBOLS,
        class_bits: &generated::classes::CLASS_BITS,
        class_sense_mask: generated::classes::CLASS_SENSE_MASK,
        lexical_plan: generated::band_plan::LEXICAL_PLAN,
        lexical_bands: generated::band_plan::LEXICAL_BANDS,
        analysis_plan: generated::band_plan::ANALYSIS_PLAN,
        analysis_bands: generated::band_plan::ANALYSIS_BANDS,
        grammar_plan: generated::band_plan::GRAMMAR_PLAN,
        grammar_bands: generated::band_plan::GRAMMAR_BANDS,
        branch_plan: generated::band_plan::BRANCH_PLAN,
        branch_bands: generated::band_plan::BRANCH_BANDS,
        rewrite_lexical: include_bytes!(concat!(env!("OUT_DIR"), "/rewrite_ir_lexical.bin")),
        rewrite_analysis: include_bytes!(concat!(env!("OUT_DIR"), "/rewrite_ir_analysis.bin")),
        rewrite_grammar: include_bytes!(concat!(env!("OUT_DIR"), "/rewrite_ir_grammar.bin")),
        rewrite_branch: include_bytes!(concat!(env!("OUT_DIR"), "/rewrite_ir_branch.bin")),
        rewrite_common: include_bytes!(concat!(env!("OUT_DIR"), "/rewrite_ir_common.bin")),
        context_facts: CONTEXT.facts,
        context_scans: CONTEXT.scans,
        context_seg_fact_slots: &generated::context::CONTEXT_SEG_FACT_SLOTS,
        context_seg_scan_slots: &generated::context::CONTEXT_SEG_SCAN_SLOTS,
        context_seg_slot_count: generated::context::CONTEXT_SEG_SLOT_COUNT,
    }
}
