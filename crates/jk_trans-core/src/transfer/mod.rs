pub mod boundary;
pub mod bunsetsu;
pub mod carry_log;
pub mod chain_tail;
pub mod dependency;
pub mod kakari;
pub mod construction;
pub mod context;
pub mod chain_ir_static;
pub mod decision;
pub mod fail_reason;
pub mod generate;
pub mod generate_entry;
pub mod generate_ir_static;
pub mod generate_table;
pub mod cond_eval;
pub mod table_eval;
pub mod text_ir_static;
pub mod ir;
pub mod idiom_value;
pub mod speech;
pub mod spoken_gloss;
pub mod particle_omission;
pub mod grammar;
pub mod inflection;
pub mod joiners;
pub mod layers;
pub mod lexical_passive;
pub mod ability;
pub mod desire;
pub mod conjecture;
pub mod benefactive;
pub mod fixed_tail;
pub mod necessity;
pub mod event_ledger;
pub mod ledger;
pub mod line;
pub mod lexicon;
pub mod node_state;
pub mod normalize;
pub mod pattern_trace;
pub mod phrase;
pub mod plan;
pub mod polite_ending;
pub mod gloss_sites;
pub mod tracked_text;
pub mod punct;
pub mod reading;
pub mod residual_schedule;
pub use jk_trans_rules_ir::{chain_ops, op_names, rewrite_syntax};
pub mod rule_fault;
pub mod rule_log;
pub mod band_plan;
pub mod rewrite_ir_static;
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../generated/skeleton/rewrite_guards.rs"));
pub mod rules_loaded;
pub mod rewrite_table;
pub mod hou_sites;
pub mod kara_sites;
pub mod tame_sites;
pub mod omission_sites;
pub mod humble_pronoun;
pub mod scope;
pub mod sense_settle;
pub mod sentence_idiom;
pub mod site_stats;
pub mod stage_counts;
pub mod stretched_kana;
pub mod stutter;
pub mod teiru_sites;
pub mod benefactive_frame;
pub mod kana_name_agent;
pub mod token_origins;
pub mod token_repair;

pub fn validate_tables_against(dictionary: &Dictionary) -> Result<(), String> {
    spoken_gloss::check_written_glosses(dictionary)?;
    crate::sense_choice::check_against(dictionary)
}

use self::plan::*;
pub mod line_facts;
pub mod surface_marks;
pub use surface_marks::*;
pub mod orphan_hosts;
pub use orphan_hosts::*;
pub mod soft_break;
pub use decision::{DecisionCandidate, DecisionPoint, parse_forced_decision, set_forced_decisions};
pub use fail_reason::FailReason;
pub use rule_log::{
    ChainOutcome, OpsAlternative, OpsVerdict, RuleEvent, RuleInfo, STAGES as RULE_STAGES, chain_ops_alternatives, rule_catalog,
};
pub use phrase::{
    final_run_closes_before, is_mark_punctuation, is_punctuation, is_small_kana_tail,
};
pub use token_origins::{GrammarTokens, SlottedTokens};
pub use token_repair::{N_TOKO_LEMMA, grammar_tokens};

use crate::dictionary::Dictionary;
use crate::kana;
use crate::rewrite::Rewrite;
use crate::token::{RetagMark, Token, pos};
use bunsetsu::{Bunsetsu, BunsetsuKind, SegRule};
use kakari::KakariTree;
use grammar::nominal_chain::{
    DeMoHead, DeMoRole, NominalChainMatch, QuoteNextContext, TameRole,
    discourse_adverb_desu_ne_tail, interpret_adverbial_particles,
};
use grammar::predicate_chain::{PredicateChainMatch, quote_verb_licenses_tte};
use grammar::{NeighborContext, NextContext, PoliteClose, WonderIdiom};
use lexicon::{accept_content_entry, takes_purpose_ni};
use line::Line;
use boundary::{BoundaryEvent, EventId, EventPresentation};
use residual_schedule::ResidualSchedule;
use normalize::{NormalizedDocument, NormalizedSpan, NormalizedToken};
use token_origins::Origins;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PoliteStyle {
    #[default]
    ByEnding,
    Haeyo,
    Hapsyo,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Options {
    pub polite: PoliteStyle,
    pub trace: bool,
    pub census: bool,
    pub ledger: bool,
    pub ledger_all: bool,
    pub compete: bool,
    pub chain_alt: bool,
    pub punct: bool,
    pub ops: Option<scope::ScopeView>,
    pub rule_log: bool,
    pub check_ops: bool,
    pub late_tails: bool,
    pub adopt_dump: bool,
    pub dead_end: bool,
    pub node_marks: bool,
    pub hou_sites: bool,
    pub teiru_sites: bool,
    pub kara_sites: bool,
    pub tame_sites: bool,
    pub benefactive_frames: bool,
    pub omission_sites: bool,
    pub gloss_sites: bool,
    pub gloss_origin: bool,
    pub check_edits: bool,
    pub trace_patterns: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum FallbackReason {
    Panic,
    Verbatim,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Translation {
    pub text: String,
    pub fallback: Option<FallbackReason>,
    pub unknown: Vec<String>,
    pub trace: Vec<String>,
    pub census: Census,
    pub ledger: LedgerSummary,
    pub punct: PunctReport,
    pub retried_tokens: Vec<NormalizedToken>,
    pub retried_rewrites: Vec<Rewrite>,
    pub retried_grammar_tokens: Vec<Token>,
    pub reading: ReadingLedger,
    pub ops: Vec<String>,
    pub op_spans: scope::OpSpans,
    pub rule_events: Vec<RuleEvent>,
    pub discarded_rule_events: Vec<RuleEvent>,
    pub cover: Option<CoverRender>,
    pub covered_runs: Vec<CoverOutputRun>,
    pub node_states: Vec<NodeState>,
    pub adopt_dump: Option<crate::adopt_policy::AdoptDumpReport>,
    pub late_tails_inert: bool,
    pub last_resort: crate::last_resort::LastResortReport,
    pub hou_sites: Vec<hou_sites::HouSite>,
    pub teiru_sites: Vec<teiru_sites::TeiruSite>,
    pub kara_sites: Vec<kara_sites::KaraSite>,
    pub tame_sites: Vec<tame_sites::TameSite>,
    pub benefactive_frames: Vec<benefactive_frame::FrameSite>,
    pub omission_sites: Vec<omission_sites::OmissionSite>,
    pub gloss_sites: Option<Box<gloss_sites::GlossSites>>,
}

pub fn is_content_token(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::ADVERB)
        || token.is(pos::PRONOUN)
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CoverRender {
    pub text: String,
    pub trace: Vec<String>,
    pub runs: Vec<CoverOutputRun>,
    pub consumed_weight: usize,
    pub ledger: LedgerSummary,
    pub gloss_sites: Option<Box<gloss_sites::GlossSites>>,
}

impl Translation {
    pub fn with_cover(mut self) -> Self {
        if let Some(cover) = self.cover.take() {
            if cover.text != self.text {
                self.covered_runs = cover.runs;
            }
            self.ledger = cover.ledger;
            let earlier = std::mem::replace(&mut self.gloss_sites, cover.gloss_sites);
            if let (Some(sites), Some(earlier)) = (self.gloss_sites.as_mut(), earlier) {
                sites.registry_mut().absorb_check_of(earlier.into_registry());
            }
            self.text = cover.text;
            self.trace.extend(cover.trace);
        }
        self
    }
}

pub use ledger::{LEDGER_KINDS, LedgerSummary};
pub use plan::CoverOutputRun;
pub use punct::{PUNCT_REASONS, PunctReport};
pub use node_state::{FailureType, NodeMark, NodeState, NodeStatus};
pub use reading::{CoverSource, ReadingEvent, ReadingLedger};

pub fn reset_line_state() {
    crate::case_frame::begin_log(false);
    crate::effects::reset_frames();
}

pub const CENSUS_KINDS: [&str; 5] = ["Nominal", "Predicate", "Adverbial", "Independent", "Symbol"];
pub const CENSUS_NOMINAL: usize = 0;
pub const CENSUS_PREDICATE: usize = 1;
pub const CENSUS_ADVERBIAL: usize = 2;
pub const CENSUS_INDEPENDENT: usize = 3;
pub const CENSUS_SYMBOL: usize = 4;
pub const RULE_SURU_PASSIVE_ATTACH: &str = "chain.suru_passive_attach";
pub const RULE_KOREAN_SURNAME_JOIN: &str = "lex.korean_surname_join";
pub const RULE_GAP_INNER: &str = "layout.gap_inner";
pub const COMPETE_LINE_PREFIX: &str = "#compete ";
pub const ALT_LINE_PREFIX: &str = "#chainalt ";
pub const DEAD_END_LINE_PREFIX: &str = "#deadend ";
pub const FAIL_LINE_PREFIX: &str = "#fail ";
pub const PARTIAL_LINE_PREFIX: &str = "#partial ";
pub const RETRY_LINE_PREFIX: &str = "#retry ";
pub const COLLOCATION_LINE_PREFIX: &str = "#coll ";
pub const VSENSE_LINE_PREFIX: &str = "#vsense ";

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Census {
    pub attempted: [usize; CENSUS_KINDS.len()],
    pub failures: Vec<BunsetsuFailure>,
    pub carry: carry_log::CarryCensus,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BunsetsuFailure {
    pub kind: &'static str,
    pub content: String,
    pub function: Vec<String>,
    pub content_last: String,
    pub reason: FailReason,
    pub suspect: bool,
}
