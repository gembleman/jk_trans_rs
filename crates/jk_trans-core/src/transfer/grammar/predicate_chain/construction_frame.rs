use super::*;
use super::interp::{mirror_enum, rel};
use crate::transfer::grammar::ClauseSite;
use crate::fast_hash::HashMap;
use crate::transfer::generate_table::frame_of_elem;
use crate::transfer::orphan_hosts::fact_cell;
use crate::transfer::table_eval::columns::{EnumIn, TokensIn};
use crate::transfer::table_eval::handle::{Chosen, Row, ShapeLookup, expect_column, expect_roles};
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::table_eval::{self, RealizationFailure, enum_name};
use crate::transfer::table_eval::static_tables::{
    CONSTRUCTION_FRAME_REF, ConstructionFrameRow, ConstructionFrameRowChooseIn, ConstructionFrameRowRequireIn,
    HOST_FORM_REF, HostFormRow, HostFormRowIn,
};
use jk_trans_rules_ir::generate_schema::{
    FrameCond, FrameSlot, HostForm, PredKind as SchemaPredKind, TailJoin,
};
use jk_trans_rules_ir::table_ir::fixed::{CloseEnding, ConstructionFrame, FrameLayer, FrameOutcome, TableIR};
use std::sync::OnceLock;
use jk_trans_rules_ir::table_ref::col;

expect_column!(ConstructionFrameRow::RUN: col::PrefixTokens);
expect_column!(HostFormRow::RUN: col::PrefixTokens);

const CONSTRUCTION_RULE: &str = "chain.construction";

fn join_of(join: TailJoin, host: Tense) -> Join {
    let past = host == Tense::Past;
    match join {
        TailJoin::A => Join::A,
        TailJoin::Go => Join::Go,
        TailJoin::Eu => Join::Eu,
        TailJoin::Text => Join::Text,
        TailJoin::Copula => Join::Copula,
        TailJoin::Special => Join::Special,
        TailJoin::Adnominal => Join::Adnominal { past },
        TailJoin::Gi => Join::Gi { past },
        TailJoin::EmbeddedQuestion => Join::EmbeddedQuestion { past },
        TailJoin::Prospective => Join::Prospective { past },
    }
}

fn is_clause_join(layer: &FrameLayer) -> bool {
    match layer {
        FrameLayer::Phrase { join, .. } | FrameLayer::NegateCopula { join, .. } => matches!(
            join,
            TailJoin::Adnominal
                | TailJoin::Gi
                | TailJoin::Prospective
                | TailJoin::EmbeddedQuestion
        ),
        FrameLayer::Progressive => false,
    }
}

mirror_enum!(fn pred_kind_of(SchemaPredKind => PredKind) {
    Action, Descriptive, Existence, Copula
});

fn layer_of(layer: FrameLayer, host: Tense) -> Layer {
    match layer {
        FrameLayer::Phrase { join, text, kind } => Layer::phrase(join_of(join, host), text, pred_kind_of(kind)),
        FrameLayer::NegateCopula { join, text, kind } => {
            Layer::new(LayerOp::Negate(NegKind::Copula), join_of(join, host), text, pred_kind_of(kind))
        }
        FrameLayer::Progressive => Layer::progressive(),
    }
}

pub fn framed_stem(base: &Stem, layer: FrameLayer, regular: bool, host: Tense) -> Stem {
    let layer = layer_of(layer, host);
    if regular { Stem::layered_regular(base, layer) } else { Stem::layered(base, layer) }
}

pub fn framed_noun_stem(base: &Stem, noun: &str, layer: FrameLayer, regular: bool, host: Tense) -> Stem {
    if base.kind != PredKind::Copula && !layer_attaches_to_noun(&layer) {
        return framed_stem(base, layer, regular, host);
    }
    let root = if layer_keeps_copula(&layer) { base.text.as_str() } else { noun };
    let layer = layer_of(layer, host);
    if regular {
        Stem::layered_text_regular(root, PredKind::Action, layer)
    } else {
        Stem::layered_text(root, PredKind::Action, layer)
    }
}

const CASE_PARTICLE_LEAD: char = '에';

fn layer_attaches_to_noun(layer: &FrameLayer) -> bool {
    match layer {
        FrameLayer::NegateCopula { join: TailJoin::Text, text, .. } => {
            text.starts_with(CASE_PARTICLE_LEAD)
        }
        _ => false,
    }
}

const PAST_NOMINALIZER_LEAD: &str = "었기";

fn layer_keeps_copula(layer: &FrameLayer) -> bool {
    match layer {
        FrameLayer::Phrase { join: TailJoin::Gi | TailJoin::Prospective, .. } => true,
        FrameLayer::Phrase { join: TailJoin::Text, text, .. } => {
            text.starts_with('기') || text.starts_with(PAST_NOMINALIZER_LEAD)
        }
        _ => false,
    }
}

static CLOSE_ENDINGS: OnceLock<Result<HashMap<&'static str, FrameEnding>, String>> = OnceLock::new();

fn close_endings() -> &'static Result<HashMap<&'static str, FrameEnding>, String> {
    CLOSE_ENDINGS.get_or_init(|| resolve_close_endings(table_eval::rows(CONSTRUCTION_FRAME_REF)))
}

pub fn validate() -> Result<(), String> {
    close_endings().as_ref().map(|_| ()).map_err(Clone::clone)
}

pub fn validate_in(tables: &'static [TableIR]) -> Result<(), String> {
    let candidates = table_eval::CandidateTables::reloaded(tables);
    resolve_close_endings(table_eval::candidate_rows(CONSTRUCTION_FRAME_REF, &candidates)).map(|_| ())
}

fn resolve_close_endings(
    rows: impl Iterator<Item = Row<ConstructionFrameRow>>,
) -> Result<HashMap<&'static str, FrameEnding>, String> {
    let mut resolved = HashMap::default();
    for row in rows {
        let FrameOutcome::Close { ending, fold_tense, .. } = row.out().outcome else { continue };
        let ending = close_ending_value(ending, fold_tense)
            .map_err(|message| format!("construction_frame {}: {message}", row.id()))?;
        resolved.insert(row.id(), ending);
    }
    Ok(resolved)
}

fn close_ending_value(ending: CloseEnding, fold_tense: bool) -> Result<FrameEnding, String> {
    match ending {
        CloseEnding::Frames(elems) => {
            let frames = elems
                .iter()
                .map(|elem| frame_of_elem(elem).ok_or(elem.tag.name()))
                .collect::<Result<Vec<ir::Frame>, &str>>()
                .map_err(|tag| format!("could not read the Frame {tag} value"))?;
            let ending = ir::frames_ending(&frames);
            Ok(if fold_tense { ending.with_fold_tense() } else { ending })
        }
        CloseEnding::Relation(relation) => Ok(ir::relation(rel(relation))),
    }
}

pub fn close_ending(row: &str, rest: &[Token], next: &ClauseSite) -> Option<FrameEnding> {
    let resolved = close_endings().as_ref().expect("validate checked the closing endings at load");
    let ending = *resolved.get(row).expect("an ending is built at load for every closing row");
    finals_or_empty(rest).then(|| finalize_at_utterance_end(ending, rest, next))
}

fn frame_proposal(
    state: &ChainState,
    input: &ChainInput<'_>,
    row: &str,
    frame: ConstructionFrame,
    run: &[Token],
    rest: &[Token],
) -> Proposal {
    match frame.outcome {
        FrameOutcome::Layer { layer, regular, past_folded, dates_past } => {
            let folds_tense = state.tense.effective() == Tense::Past && is_clause_join(&layer);
            let stem = framed_stem(&state.baked_stem(), layer, regular, state.tense.effective());
            let mut edits = vec![Edit::Stem(stem), Edit::Polarity(Polarity::Affirmative)];
            if folds_tense {
                edits.push(Edit::Tense(Tense::NonPast));
                if past_folded {
                    edits.push(Edit::PastFolded);
                }
            }
            if dates_past && state.tense.effective() == Tense::NonPast {
                edits.push(Edit::Tense(Tense::Past));
            }
            if run.iter().any(Token::is_masu) {
                edits.push(Edit::Polite(true));
            }
            edits.push(Edit::Other(CONSTRUCTION_RULE));
            Proposal::apply(state, input, run.len(), edits, frame.trace)
        }
        FrameOutcome::Close { tense, .. } => {
            let Some(ending) = close_ending(row, rest, &input.ctx.next) else {
                RealizationFailure::RealizationFailed.record(Phase::Realize, "frame_proposal", |record| {
                    record.text("row", row).number("rest_tokens", rest.len());
                });
                return Proposal::NoMatch;
            };
            let inflection = state.inflection(ending, CONSTRUCTION_RULE);
            let inflection = match tense {
                Some(tense) => inflection.with_tense(tense.into()),
                None => inflection,
            };
            let note = Note::new(state.cursor, state.cursor + run.len(), frame.trace);
            Proposal::Done(state.stem.clone(), inflection, vec![note])
        }
    }
}

pub const NOMINAL_HOST_SLOTS: [FrameSlot; 2] = [FrameSlot::NominalEvent, FrameSlot::NominalHost];

pub fn host_form_of(function: &[Token]) -> (HostForm, usize) {
    let input = HostFormRowIn { run: TokensIn::of(function) };
    let ShapeLookup::Selected(Chosen { row, consumed }) = table_eval::select(HOST_FORM_REF, &input) else {
        return (HostForm::Bare, 0);
    };
    (row.out(), consumed)
}

pub type FrameHit = (&'static str, ConstructionFrame, usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameMiss {
    Absent,
    Unconfirmed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSelect {
    pub row: Row<ConstructionFrameRow>,
    pub frame: ConstructionFrame,
    pub consumed: usize,
}

expect_roles!(ConstructionFrameRow {
    key: [RUN],
    choose: [SLOT, HOST, PREV, AFTER, FOLLOW],
    require: [CONFIRM],
});

fn frame_choose<'a>(
    slot: FrameSlot,
    host: HostForm,
    tokens: &'a [Token],
    prev: Option<&'a Token>,
    follow: Option<&'a Token>,
) -> ConstructionFrameRowChooseIn<'a> {
    ConstructionFrameRowChooseIn {
        slot: EnumIn::Value(slot),
        host: EnumIn::Value(host),
        run: TokensIn::of(tokens),
        prev,
        follow,
    }
}

pub fn frame_select(
    slot: FrameSlot,
    host: HostForm,
    tokens: &[Token],
    prev: Option<&Token>,
    follow: Option<&Token>,
    admits: impl Fn(usize) -> bool,
) -> Option<FrameSelect> {
    let choose = frame_choose(slot, host, tokens, prev, follow);
    let selected = table_eval::select_unconfirmed(CONSTRUCTION_FRAME_REF, &choose, admits);
    let Some(Chosen { row, consumed }) = selected else {
        RealizationFailure::NoCandidate.record(Phase::Interpret, "frame_select", |record| {
            record.text("slot", enum_name(slot)).text("host", enum_name(host)).number("run_tokens", tokens.len());
        });
        return None;
    };
    Some(FrameSelect { row, frame: row.out(), consumed })
}

pub fn frame_confirm(
    select: &FrameSelect,
    slot: FrameSlot,
    host: HostForm,
    tokens: &[Token],
    prev: Option<&Token>,
    follow: Option<&Token>,
    fact: &dyn Fn(FrameCond) -> bool,
) -> Result<FrameHit, FrameMiss> {
    let choose = frame_choose(slot, host, tokens, prev, follow);
    let require = ConstructionFrameRowRequireIn { confirm: fact_cell(fact) };
    if !table_eval::requires_hold(select.row, &choose, &require) {
        RealizationFailure::RequireRejected.record(Phase::Interpret, "frame_confirm", |record| {
            record.text("row", select.row.id()).text("slot", enum_name(slot)).text("host", enum_name(host));
        });
        return Err(FrameMiss::Unconfirmed);
    }
    let close_rest_rejected = matches!(select.frame.outcome, FrameOutcome::Close { .. })
        && !finals_or_empty(&tokens[select.consumed..]);
    if close_rest_rejected {
        RealizationFailure::TailUnconsumed.record(Phase::Interpret, "frame_confirm", |record| {
            record.text("row", select.row.id()).number("consumed", select.consumed).number("run_tokens", tokens.len());
        });
        return Err(FrameMiss::Absent);
    }
    pattern_trace::record(|record| {
        record
            .phase(Phase::Interpret)
            .event("frame_confirm")
            .result(Outcome::Confirmed)
            .text("row", select.row.id())
            .text("slot", enum_name(slot))
            .text("host", enum_name(host))
            .number("consumed", select.consumed);
    });
    Ok((select.row.id(), select.frame, select.consumed))
}

pub fn frame_lookup(
    slot: FrameSlot,
    host: HostForm,
    tokens: &[Token],
    prev: Option<&Token>,
    follow: Option<&Token>,
    fact: &dyn Fn(FrameCond) -> bool,
) -> Result<FrameHit, FrameMiss> {
    let select = frame_select(slot, host, tokens, prev, follow, |_| true).ok_or(FrameMiss::Absent)?;
    frame_confirm(&select, slot, host, tokens, prev, follow, fact)
}

pub fn construction_frame_table(
    state: &ChainState,
    input: &ChainInput<'_>,
    slot: FrameSlot,
) -> Option<Proposal> {
    let tokens = &input.tokens[state.cursor..];
    let prev = last_token_before(input, state.cursor);
    let fact = |cond| input.ctx.prev.frame_cond(cond);
    let recorded = input.frame_match.and_then(|record| {
        record.select_at(slot, HostForm::Pred, input.function_start + state.cursor)
    });
    let found = match recorded {
        Some(select) => {
            frame_confirm(select, slot, HostForm::Pred, tokens, prev, input.after_token, &fact)
        }
        None => frame_lookup(slot, HostForm::Pred, tokens, prev, input.after_token, &fact),
    };
    match found {
        Ok((row, frame, consumed)) => {
            Some(frame_proposal(state, input, row, frame, &tokens[..consumed], &tokens[consumed..]))
        }
        Err(FrameMiss::Unconfirmed) if input.merged => {
            RealizationFailure::GuardFailed.record(Phase::Interpret, "construction_frame_table", |record| {
                record.text("slot", enum_name(slot)).text("detail", "merged_unconfirmed");
            });
            Some(Proposal::fail())
        }
        Err(FrameMiss::Unconfirmed | FrameMiss::Absent) => None,
    }
}
