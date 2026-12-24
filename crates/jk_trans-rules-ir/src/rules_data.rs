use crate::chain_ir::fixed::ChainGroup;
use crate::chain_ops::Decl;
use crate::class_ir::{CLASS_WORDS, ForkSource};
use crate::fact_ir::{FactDef, ScanDef};
use crate::generate_ir::fixed::Table;
use crate::rewrite_syntax::band_order::{AnalysisRust, Band, BranchRust, GrammarRust, LexicalRust, Step};
use crate::table_index_ir::fixed::TableIndexIR;
use crate::table_ir::fixed::TableIR;
use crate::text_ir::fixed::TextTableIR;

pub struct RulesData {
    pub skeleton_hash: u64,
    pub symbol_texts: &'static [&'static str],
    pub symbol_slots: &'static [u32],
    pub maps: &'static [(&'static str, &'static [u32], &'static [&'static str])],
    pub chain_matchers: &'static [(&'static str, usize)],
    pub chain_groups: &'static [(&'static str, &'static str)],
    pub chain_ops: &'static [Decl<'static>],
    pub rule_groups: &'static [ChainGroup],
    pub fork_sources: &'static [ForkSource],
    pub lookup_tables: &'static [TableIR],
    pub lookup_indexes: &'static [TableIndexIR],
    pub generate_tables: &'static [Table],
    pub text_tables: &'static [TextTableIR],
    pub class_present: &'static [u64],
    pub class_symbols: &'static [u32],
    pub class_bits: &'static [[u128; CLASS_WORDS]],
    pub class_sense_mask: [u128; CLASS_WORDS],
    pub lexical_plan: &'static [Step<LexicalRust, usize>],
    pub lexical_bands: &'static [Band],
    pub analysis_plan: &'static [Step<AnalysisRust, usize>],
    pub analysis_bands: &'static [Band],
    pub grammar_plan: &'static [Step<GrammarRust, usize>],
    pub grammar_bands: &'static [Band],
    pub branch_plan: &'static [Step<BranchRust, usize>],
    pub branch_bands: &'static [Band],
    pub rewrite_lexical: &'static [u8],
    pub rewrite_analysis: &'static [u8],
    pub rewrite_grammar: &'static [u8],
    pub rewrite_branch: &'static [u8],
    pub rewrite_common: &'static [u8],
    pub context_facts: &'static [FactDef<'static>],
    pub context_scans: &'static [ScanDef<'static>],
    pub context_seg_fact_slots: &'static [u16],
    pub context_seg_scan_slots: &'static [u16],
    pub context_seg_slot_count: usize,
}
