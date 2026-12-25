pub use jk_trans_core::transfer::*;

use crate::fast_hash::{HashMap, HashSet};

mod function_role;
pub mod startup;
mod orphan;
mod planner;
mod render;
pub(crate) mod resolve;
mod sense_outcome;
mod sense_trace;
mod sentence_seal;
mod sound_chunk;

use self::{context::*, orphan::*, phrase::*, plan::*, planner::*, render::*, token_repair::*};
pub use jk_trans_core::transfer::{normalize, punct};
use jk_trans_core::transfer::stage_counts::LineCount;
use crate::dictionary::Dictionary;
use crate::sense_choice::Withdrawal;
use crate::hangul;
use crate::kana;
use crate::token::{RetagMark, StutterMark, Token, pos};
use bunsetsu::{Bunsetsu, BunsetsuKind, SegRule, CompoundSuffix, CompoundSuffixLead};
use kakari::TracedSegments;
use grammar::nominal_chain::{
    DeMoRole, NominalChainMatch, NominalTail, interpret_nominal_chain, match_numeral_lexeme,
};
use grammar::predicate_chain::{
    PredicateChainMatch, interpret_collocation_chain, interpret_predicate_chain,
    quote_verb_licenses_tte,
};
use grammar::{CommaPrevious, NeighborContext, NextContext, WonderIdiom};
use lexicon::accept_content_entry;
use line::{Line, LineRegister};
use sound_chunk::{continues_sound_chunk, is_silent_drawl, sound_phrase_at};
use node_state::{FallbackSpan, NodeFacts, fallback_failure_at, node_status};
use boundary::{BoundaryEvent, EventId, TokenCue};
use residual_schedule::{CutEntry, EventClaims, ResidualClaims, ResidualId, ResidualSchedule};
use normalize::{NormalizedDocument, NormalizedSpan};
use token_origins::Origins;

struct CoverSeed {
    nodes: Vec<PlanNode>,
    reading: ReadingLedger,
    punct_planned: Vec<punct::PunctDrop>,
}
struct PlannedDocument {
    translation: Translation,
    withdrawals: Vec<Withdrawal>,
}

pub(crate) fn translate_document(
    document: &NormalizedDocument,
    grammar: &GrammarTokens,
    dictionary: &Dictionary,
    options: &Options,
) -> Translation {
    stage_counts::count(LineCount::TranslateDocument, 1);
    let (mut planned, mut attempt) = plan_attempt(document, grammar, dictionary, options);
    let mut settled: Option<GrammarTokens> = None;
    while !planned.withdrawals.is_empty() {
        let current = settled.get_or_insert_with(|| grammar.clone());
        sense_settle::withdraw_unrealized(current, &planned.withdrawals);
        let superseded = planned.translation;
        let superseded_attempt = attempt;
        (planned, attempt) = plan_attempt(document, current, dictionary, options);
        record_withdrawal(superseded_attempt, attempt, planned.withdrawals.len());
        planned.translation.discarded_rule_events.splice(
            0..0,
            superseded.discarded_rule_events.into_iter().chain(superseded.rule_events),
        );
    }
    pattern_trace::settle_translation(attempt);
    planned.translation
}

fn plan_attempt(
    document: &NormalizedDocument,
    grammar: &GrammarTokens,
    dictionary: &Dictionary,
    options: &Options,
) -> (PlannedDocument, pattern_trace::AttemptId) {
    let attempt = pattern_trace::begin_attempt("plan");
    let _scope = pattern_trace::begin_token_scope("grammar");
    let planned = plan_document(document, grammar, dictionary, options);
    (planned, attempt.id())
}

fn record_withdrawal(
    superseded: pattern_trace::AttemptId,
    replacement: pattern_trace::AttemptId,
    still_pending: usize,
) {
    pattern_trace::record(|record| {
        record
            .phase(pattern_trace::Phase::Retry)
            .event("sense_withdrawal")
            .result(pattern_trace::Outcome::Reverted)
            .attempt("superseded", superseded)
            .attempt("replacement", replacement)
            .number("pending", still_pending);
    });
}

fn plan_document(
    document: &NormalizedDocument,
    grammar: &GrammarTokens,
    dictionary: &Dictionary,
    options: &Options,
) -> PlannedDocument {
    stage_counts::count(LineCount::PlanDocument, 1);
    tame_sites::start_recording(options.tame_sites);
    let register = LineRegister::of_spoken(is_spoken_register_line(&grammar.tokens));
    let line = Line::new(document, grammar, register);
    let tokens = line.tokens();
    let schedule = line.residual_schedule();
    let claims = ResidualClaims::for_schedule(&schedule);
    let event_claims = EventClaims::for_events(line.origins().event_count());
    let line_cues = grammar::LineCues::of(tokens);
    let segmentation_mark = rule_log::len();
    let line_facts = planner::LineFacts::of(tokens, line.origins(), dictionary);
    let mut segmentation_events = rule_log::AnalysisEvents::detach_since(segmentation_mark);
    let mut planner = TransferPlanner {
        dictionary,
        line_cues: &line_cues,
        options,
        schedule,
        state: planner::PlannerState {
            claims,
            event_claims,
            nodes: Vec::with_capacity(tokens.len()).into(),
            chain_trace_lines: Vec::new(),
            census: Census::default(),
            fallback_count: 0,
            unknown: Vec::new(),
            unknown_seen: HashSet::default(),
            fail_reasons: HashMap::default(),
            fail_partials: HashMap::default(),
            fail_kinds: HashMap::default(),
            fail_log: Vec::new(),
            retry_rejections: 0,
            fallbacks: Vec::new(),
            punct_planned: Vec::new(),
            collocation_fallthroughs: Vec::new(),
        },
        line,
        slotted_cache: Default::default(),
        phrase_starts: Default::default(),
        retry: planner::RetryFlags::default(),
        te_split_depth: 0,
        late_tails_reached: false,
    };
    drop(rule_log::take());
    drop(rule_log::take_discarded());
    crate::case_frame::begin_log(options.trace);
    carry_log::begin(options.census || options.trace);
    crate::sense_choice::begin_use_log(grammar.senses.iter().any(|sense| sense.chosen().is_some()));
    fail_reason::set_mode(if options.census || options.trace {
        fail_reason::RecordMode::Full
    } else {
        fail_reason::RecordMode::KindOnly
    });
    planner.run(&line_facts);
    planner.emit_trailing_residuals();
    planner.finish_cuts();
    let resolve_cx = resolve::ResolveCx {
        line,
        line_cues: &line_cues,
        dictionary,
        punct_planned: Default::default(),
        merged_facts: &line_facts,
    };
    planner.state.chain_trace_lines.extend(crate::case_frame::finish_log(options.trace));
    let mut reading = ReadingLedger::default();
    resolve::run(&resolve_cx, &mut planner.state.nodes, &mut planner.state.unknown, &mut reading);
    planner.state.punct_planned.extend(resolve_cx.punct_planned.take());
    segmentation_events.adopt();
    let late_tails_inert = !options.late_tails
        && !planner.late_tails_reached
        && !planner.late_explanation_possible(tokens);
    if options.late_tails {
        planner.plan_late_explanations(tokens);
    }
    planner::settle_dead_ends(&mut planner.state.chain_trace_lines, &planner.state.nodes);
    let facts = line_facts.flags.env(tokens, line.origins(), &line_facts.segments);
    benefactive_frame::mark_givers(&mut planner.state.nodes, &facts, facts.morau_bindings());
    kana_name_agent::mark_name_agents(&mut planner.state.nodes, &facts);
    let mut omission_rows = Vec::new();
    if register.is_spoken() {
        if options.omission_sites {
            omission_rows = omission_sites::OmissionSite::collect(&planner.state.nodes);
        } else {
            particle_omission::omit_particles(&mut planner.state.nodes);
        }
    }
    let sense_uses = crate::sense_choice::take_uses();
    let sense_outcomes = sense_outcome::SenseOutcomes {
        nodes: &planner.state.nodes,
        collocation_fallthroughs: &planner.state.collocation_fallthroughs,
        uses: &sense_uses,
    };
    let withdrawals = sense_outcomes.withdrawals(&grammar.senses);
    if options.trace {
        let lines = sense_trace::trace_lines(line, &grammar.senses, &sense_outcomes);
        planner.state.chain_trace_lines.extend(lines);
    }
    sentence_seal::seal_sentence_end(&mut planner.state.nodes, &line_facts);
    let cover_seed = (!resolve::failing(&planner.state.nodes).is_empty()).then(|| CoverSeed {
        nodes: planner.state.nodes.to_vec(),
        reading: if options.ledger { reading.clone() } else { ReadingLedger::default() },
        punct_planned: if options.ledger { planner.state.punct_planned.clone() } else { Vec::new() },
    });
    planner::record_last_resort_tails(&planner.state.nodes, tokens, dictionary, &mut reading);
    reading.attach_nodes(&planner.state.nodes);
    let phrase_decls = if options.trace || options.ops.is_some() || options.ledger {
        scope::phrase_decls(&planner.state.nodes, dictionary)
    } else {
        Vec::new()
    };
    let sites = if options.hou_sites {
        let segments = &line_facts.segments;
        hou_sites::HouSite::collect(tokens, segments, &planner.state.nodes, line.origins())
    } else {
        Vec::new()
    };
    let teiru_sites = if options.teiru_sites {
        teiru_sites::TeiruSite::collect(tokens, &planner.state.nodes, line.origins())
    } else {
        Vec::new()
    };
    let kara_sites = if options.kara_sites {
        kara_sites::KaraSite::collect(line)
    } else {
        Vec::new()
    };
    let tame_sites = if options.tame_sites {
        tame_sites::TameSite::collect(line)
    } else {
        Vec::new()
    };
    let benefactive_frames = if options.benefactive_frames {
        let kakari = line_facts.flags.kakari();
        benefactive_frame::BenefactiveFrame::collect(tokens, &line_facts.segments, kakari)
    } else {
        Vec::new()
    };
    let mut translation = render_plan(
        TransferPlan {
            nodes: planner.state.nodes.into_vec(),
            unknown: planner::unresolved_surfaces(planner.state.unknown),
            reading,
            fallbacks: planner.state.fallbacks,
            punct_planned: planner.state.punct_planned,
            phrase_decls,
        },
        line,
        options,
        &document.residuals,
        options.trace.then(|| line_facts.traced_segments()),
        planner.state.chain_trace_lines,
        planner.state.census,
    );
    let carry_events = carry_log::finish();
    translation.census.carry = carry_log::CarryCensus::tally(&carry_events);
    if options.trace {
        translation.trace.extend(carry_events.iter().filter_map(carry_log::CarryEvent::trace_line));
    }
    translation.late_tails_inert = late_tails_inert;
    translation.hou_sites = sites;
    translation.teiru_sites = teiru_sites;
    translation.kara_sites = kara_sites;
    translation.tame_sites = tame_sites;
    translation.benefactive_frames = benefactive_frames;
    translation.omission_sites = omission_rows;
    translation.rule_events = rule_log::take();
    translation.discarded_rule_events = rule_log::take_discarded();
    translation.cover = cover_seed.and_then(|seed| render_cover(&resolve_cx, seed, options));
    drop(rule_log::take());
    PlannedDocument { translation, withdrawals }
}

fn render_cover(cx: &resolve::ResolveCx, seed: CoverSeed, options: &Options) -> Option<CoverRender> {
    let CoverSeed { mut nodes, mut reading, punct_planned } = seed;
    let consumed_weight = resolve::cover(cx, &mut nodes, &mut []);
    if consumed_weight == 0 {
        return None;
    }
    sentence_seal::seal_sentence_end(&mut nodes, cx.merged_facts);
    if options.ledger {
        planner::record_last_resort_tails(&nodes, cx.line.tokens(), cx.dictionary, &mut reading);
        reading.attach_nodes(&nodes);
    }
    let cover_options = Options {
        trace: false,
        census: false,
        compete: false,
        chain_alt: false,
        dead_end: false,
        punct: false,
        ops: None,
        rule_log: false,
        check_ops: false,
        ..*options
    };
    let phrase_decls = if options.trace || options.ops.is_some() || options.ledger {
        scope::phrase_decls(&nodes, cx.dictionary)
    } else {
        Vec::new()
    };
    let plan = TransferPlan {
        nodes,
        unknown: Vec::new(),
        reading,
        fallbacks: Vec::new(),
        punct_planned,
        phrase_decls,
    };
    let recording = RenderRecording {
        expected_residuals: &cx.line.document().residuals,
        trace_segments: None,
        chain_trace_lines: Vec::new(),
        census: Census::default(),
        records_cover: true,
    };
    let (rendered, covered_nodes) =
        render_plan_recording_cover(plan, cx.line, &cover_options, recording);
    let trace = if options.trace { covered_nodes.iter().map(RenderedNode::plan_line).collect() } else { Vec::new() };
    let runs = covered_nodes
        .into_iter()
        .map(|node| CoverOutputRun { rule_id: node.rule_id, source: node.source, output: node.output })
        .collect();
    Some(CoverRender {
        text: rendered.text,
        trace,
        runs,
        consumed_weight,
        ledger: rendered.ledger,
        gloss_sites: rendered.gloss_sites,
    })
}

fn validate_tables() -> Result<(), String> {
    humble_pronoun::validate()?;
    ledger::validate()?;
    render::check_refusing_nouns()?;
    grammar::predicate_chain::check_compound_prefixes()?;
    grammar::predicate_chain::check_compound_layers()?;
    grammar::predicate_chain::check_compound_motion()?;
    grammar::predicate_chain::check_te_aux_simple()?;
    grammar::predicate_chain::check_suru_passive()?;
    grammar::predicate_chain::check_humble_offer()?;
    grammar::predicate_chain::check_lexical_negation()?;
    construction::check_demonstratives()?;
    grammar::nominal_chain::check_copula_particle_tables()?;
    grammar::nominal_chain::check_numeral_values()?;
    idiom_value::check_idiom_values()?;
    spoken_gloss::check_spoken_gloss()?;
    planner::check_copula_residue()?;
    table_eval::check_facets()?;
    rewrite_table::validate_common_lists()
}

pub(crate) fn validate_loaded_tables() -> Result<(), String> {
    crate::data_table::validate_lower_tables()?;
    validate_tables()?;
    chain_tail::validate()?;
    grammar::predicate_chain::construction_frame::validate()?;
    grammar::predicate_chain::first_token::validate()
}
