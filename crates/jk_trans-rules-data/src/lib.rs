use jk_trans_rules_ir::rules_data::RulesData;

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
    pub(crate) mod generate {
        include!(concat!(env!("OUT_DIR"), "/generate_ir_data.rs"));
    }
    pub(crate) mod table {
        include!(concat!(env!("OUT_DIR"), "/table_ir_data.rs"));
    }
    pub(crate) mod text {
        include!(concat!(env!("OUT_DIR"), "/text_ir.rs"));
    }
    pub(crate) mod chain {
        include!(concat!(env!("OUT_DIR"), "/chain_ir.rs"));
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

pub fn rules_data() -> RulesData {
    RulesData {
        skeleton_hash: generated::classes::SKELETON_HASH,
        symbol_texts: generated::symbols::SYMBOL_TEXTS,
        symbol_slots: generated::symbols::SYMBOL_SLOTS,
        maps: generated::maps::MAP_BODIES,
        chain_matchers: generated::chain_matchers::CHAIN_MATCHERS,
        chain_groups: generated::chain_groups::CHAIN_GROUPS,
        chain_ops: generated::chain_ops::CHAIN_OPS,
        rule_groups: generated::chain::RULE_GROUPS,
        fork_sources: generated::forks::FORK_SOURCES,
        lookup_tables: generated::table::LOOKUP_TABLES,
        lookup_indexes: generated::table::LOOKUP_INDEXES,
        generate_tables: generated::generate::GENERATE_TABLES,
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
        context_facts: &generated::context::CONTEXT_FACTS,
        context_scans: &generated::context::CONTEXT_SCANS,
        context_seg_fact_slots: &generated::context::CONTEXT_SEG_FACT_SLOTS,
        context_seg_scan_slots: &generated::context::CONTEXT_SEG_SCAN_SLOTS,
        context_seg_slot_count: generated::context::CONTEXT_SEG_SLOT_COUNT,
    }
}
