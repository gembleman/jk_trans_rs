use crate::transfer::layers::StemLayers;
use crate::transfer::rule_fault;
use crate::fast_hash::HashMap;
use jk_trans_rules_ir::generate_ir::Origin as RuleOrigin;
use jk_trans_rules_ir::span_math::Consumed;

use super::generate_table::frame_matches;
use super::inflection::{Inflection, InflectionRole, Polarity, Tense, negate_stem_layered};
use super::ir::{CopulaBody, FinalMood, Frame, FrameEnding, ReasonClose, Typed, known_endings};
use super::table_eval::columns::{EnumIn, TokensIn};
use super::table_eval::handle::{Chosen, Row as TableRow, ShapeLookup, expect_column};
use super::rules_loaded;
use super::table_eval;
use crate::transfer::table_eval::static_tables::{CHAIN_TAIL_REF, ChainTailRow, ChainTailRowIn};
use crate::conjugate::Stem;
use crate::layer::{Layer, NecessityForm};
use crate::transfer::necessity::{self, necessity_layer};
use crate::token::Token;
use jk_trans_rules_ir::generate_schema::{ChainAfter, TypedFlag};
use jk_trans_rules_ir::table_ir::fixed::{
    ChainFinish, ChainTail, FrameElem, LayerName, PolarityPolicy, Politeness, TableIR,
};
use jk_trans_rules_ir::table_ref::col;

expect_column!(ChainTailRow::TAIL: col::PrefixTokens);

const RULE: &str = "chain.tail_table";

#[derive(Clone, Copy)]
pub struct Follow<'a> {
    pub next: Option<&'a Token>,
    pub question: bool,
    pub final_or_symbol: bool,
}

pub enum Outcome {
    Finish(Stem, Inflection),
    Continue { stem: Stem, polarity: Polarity, consumed: Consumed },
}

pub struct Row {
    pub id: &'static str,
    result: ChainTail,
    tail_len: usize,
    ending: Option<FrameEnding>,
}

pub type Endings = HashMap<&'static str, FrameEnding>;

#[track_caller]
fn endings() -> Result<&'static Endings, &'static String> {
    rules_loaded::endings(|| resolve_endings_in(table_eval::rows(CHAIN_TAIL_REF), &located_message))
}

pub fn validate() -> Result<(), String> {
    endings().map(|_| ()).map_err(Clone::clone)
}

pub type RowMessage<'a> = &'a dyn Fn(RuleOrigin<'_>, usize, String) -> String;

pub fn candidate_endings(
    tables: &'static [TableIR],
    describe: RowMessage,
) -> Result<Endings, String> {
    let candidates = table_eval::CandidateTables::reloaded(tables);
    resolve_endings_in(table_eval::candidate_rows(CHAIN_TAIL_REF, &candidates), describe)
}

#[cold]
fn located_message(origin: RuleOrigin<'_>, _id_length: usize, message: String) -> String {
    format!("{}:{}: {message}", origin.file, origin.line)
}

fn typed_of(source: Option<TypedFlag>) -> Typed {
    let mut typed = Typed::default();
    match source {
        None => {}
        Some(TypedFlag::Literary) => typed.literary = true,
        Some(TypedFlag::Volitional) => typed.volitional = true,
        Some(TypedFlag::FoldTense) => typed.fold_tense = true,
        Some(TypedFlag::RenyouStop) => typed.renyou_stop = true,
        Some(TypedFlag::TeForm) => typed.te_form = true,
        Some(TypedFlag::WhHead) => typed.wh_head = true,
        Some(TypedFlag::NaForm) => typed.na_form = true,
        Some(TypedFlag::TteQuote) => typed.tte_quote = true,
        Some(TypedFlag::QuestionMark) => typed.question_mark = true,
        Some(TypedFlag::Spoken) => typed.spoken = true,
        Some(TypedFlag::CasualFinal) => typed.casual_final = true,
        Some(TypedFlag::Rhetorical) => typed.rhetorical = true,
        Some(TypedFlag::CopulaParticled) => typed.copula_body = Some(CopulaBody::Particled),
        Some(TypedFlag::UnmarkedAsk) => typed.unmarked_ask = true,
        Some(TypedFlag::Deliberative) => typed.deliberative = true,
        Some(TypedFlag::AskedByMark) => typed.asked_by_mark = true,
        Some(TypedFlag::KaraCopula) => typed.reason_close = Some(ReasonClose::Copula),
        Some(TypedFlag::KaraConjecture) => typed.reason_close = Some(ReasonClose::Conjecture),
    }
    typed
}

fn frames_match(elems: &[FrameElem], frames: &[Frame]) -> bool {
    elems.len() == frames.len() && elems.iter().zip(frames).all(|(elem, frame)| frame_matches(frame, elem))
}

fn resolve_ending(known: &[FrameEnding], finish: &ChainFinish) -> Result<FrameEnding, String> {
    let typed = typed_of(finish.source);
    let trail_frame = Frame::Final(FinalMood::Trail);
    let (shape, trail) = match finish.frames.split_last() {
        Some((last, rest)) if frame_matches(&trail_frame, last) => (rest, true),
        _ => (finish.frames, false),
    };
    let mut candidates: Vec<FrameEnding> = Vec::new();
    for ending in known {
        let shaped = ending.trail == trail && ending.typed == typed && frames_match(shape, ending.frames);
        if shaped && !candidates.contains(ending) {
            candidates.push(*ending);
        }
    }
    match candidates.as_slice() {
        [only] => Ok(*only),
        [] => Err("not a known ending shape".to_string()),
        many => Err(format!("two or more endings have the same shape: {many:?}")),
    }
}

fn resolve_endings_in(
    rows: impl Iterator<Item = TableRow<ChainTailRow>>,
    describe: RowMessage,
) -> Result<Endings, String> {
    let known = known_endings();
    let mut resolved = HashMap::default();
    for row in rows {
        let ChainTail::Finish(finish) = row.out() else { continue };
        let ending = resolve_ending(&known, &finish).map_err(|message| {
            describe(row.origin(), row.id().len(), format!("chain_tail {}: {message}", row.id()))
        })?;
        resolved.insert(row.id(), ending);
    }
    Ok(resolved)
}

fn layer_of(name: LayerName) -> Layer {
    match name {
        LayerName::HardNot => Layer::hard_not(),
        LayerName::Mal => Layer::mal(),
        LayerName::Oblige => necessity_layer(necessity::named::MUST_PLAIN, NecessityForm::Beki),
        LayerName::Prohibit => necessity_layer(necessity::named::MUST_NOT_BEKARAZU, NecessityForm::Bekarazu),
        LayerName::Caus => Layer::causative(),
        LayerName::Hard => Layer::hard(),
    }
}

fn follow_fits(follow: Follow<'_>, after: ChainAfter) -> bool {
    match after {
        ChainAfter::Question => follow.question,
        ChainAfter::NotQuestion => !follow.question,
        ChainAfter::FinalOrSymbol => follow.final_or_symbol,
    }
}

pub fn lookup(rest: &[Token], prev: Option<&Token>, follow: Follow<'_>) -> Option<Row> {
    let resolved = endings().ok()?;
    let fits = |after: ChainAfter| follow_fits(follow, after);
    let input = ChainTailRowIn { tail: TokensIn::of(rest), prev, after: EnumIn::Fits(&fits), next: follow.next };
    let ShapeLookup::Selected(Chosen { row, consumed }) = table_eval::select(CHAIN_TAIL_REF, &input) else {
        return None;
    };
    Some(Row { id: row.id(), result: row.out(), tail_len: consumed, ending: resolved.get(row.id()).copied() })
}

fn layered(stem: &Stem, polarity: Polarity, layers: &[LayerName]) -> (Stem, Polarity) {
    if layers.is_empty() {
        return (stem.clone(), polarity);
    }
    let (mut stem, polarity) = match polarity {
        Polarity::Negative => (negate_stem_layered(stem), Polarity::Affirmative),
        other => (stem.clone(), other),
    };
    for name in layers {
        stem = Stem::layered(&stem, layer_of(*name));
    }
    (stem, polarity)
}

impl Row {
    pub fn apply(&self, stem: &Stem, polarity: Polarity, tense: Tense, polite: bool) -> Option<Outcome> {
        match self.result {
            ChainTail::Finish(finish) => {
                let polarity = match finish.polarity {
                    PolarityPolicy::Keep => polarity,
                    PolarityPolicy::Aff => Polarity::Affirmative,
                    PolarityPolicy::Neg => Polarity::Negative,
                };
                let (stem, polarity) = layered(stem, polarity, finish.layers);
                let ending = self.ending.expect("resolved finish rows carry an ending");
                let inflection = Inflection {
                    polarity,
                    tense,
                    polite: polite || finish.politeness == Politeness::Polite,
                    ending,
                    rule_id: RULE,
                    role: InflectionRole::Plain,
                    past_korean_only: false,
                    past_folded_into_adnominal: false,
                    completion_left_unread: false,
                    negated_teiru: None,
                };
                Some(Outcome::Finish(stem, inflection))
            }
            ChainTail::Continue { layers, peek } => {
                let (stem, polarity) = layered(stem, polarity, layers);
                let Some(consumed) = self
                    .tail_len
                    .checked_sub(usize::from(peek))
                    .and_then(|count| Consumed::new(count, self.tail_len))
                else {
                    rule_fault::record(self.id);
                    return None;
                };
                Some(Outcome::Continue { stem, polarity, consumed })
            }
        }
    }
}
