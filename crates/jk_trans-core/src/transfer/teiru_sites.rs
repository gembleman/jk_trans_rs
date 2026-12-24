use super::grammar::predicate_chain::{
    PredicateChainMatch, is_progressive_present_content, is_progressive_stative_content,
    progressive_past_source, progressive_result_state_source,
};
use super::plan::{PlanNode, PlanNodeKind, PlanOrigin};
use super::token_origins::Origins;
use crate::adopt_policy::escape_tsv_cell;
use crate::fast_hash::HashMap;
use crate::conjugate::ProgressiveStandIn;
use crate::layer::PredOp;
use crate::teiru_aspect::{self, AspectSource, LexicalAspect, SiteLogits, TeiruShape};
use crate::token::{TeiruPresentSource, Token};
use std::borrow::Cow;
use std::fmt::Debug;
use std::ops::Range;

const ABSENT_CELL: &str = "-";
const MODEL_MARK_SOURCE: &str = "model";
const RESULTATIVE_MARK_CELL: &str = "Resultative";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AspectLayer {
    Stative,
    Past(AspectSource),
    PresentState,
    PresentByHead,
    Result(AspectSource),
    PlainPresent(TeiruPresentSource),
    RuleOrDefault,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SiteVoice {
    Active,
    Past,
    Passive,
}

impl SiteVoice {
    const fn label(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Past => "past",
            Self::Passive => "passive",
        }
    }
}

impl AspectLayer {
    fn of(content: &[Token], chain: Option<&PredicateChainMatch>) -> Self {
        if is_progressive_stative_content(content) {
            Self::Stative
        } else if chain.is_some_and(|chain| present_by_head_of(content, chain)) {
            Self::PresentByHead
        } else if let Some(source) = progressive_past_source(content) {
            Self::Past(source)
        } else if is_progressive_present_content(content) {
            Self::PresentState
        } else if let Some(source) = progressive_result_state_source(content) {
            Self::Result(source)
        } else if let Some(source) = plain_present_source(content, chain) {
            Self::PlainPresent(source)
        } else {
            Self::RuleOrDefault
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum RealizedAspect {
    #[default]
    Unread,
    Progressive,
    Resultative,
    Dropped,
    DroppedUnlessBareCasual,
}

impl RealizedAspect {
    fn of_chain(chain: &PredicateChainMatch) -> Self {
        let realized = chain.stem.layer_ops().into_iter().rev().find_map(|op| match op {
            PredOp::Progressive => Some(Self::Progressive),
            PredOp::Resultative => Some(Self::Resultative),
            _ => None,
        });
        realized.unwrap_or_else(|| Self::dropped_in(chain))
    }

    fn dropped_in(chain: &PredicateChainMatch) -> Self {
        match chain.stem.progressive_stand_in {
            ProgressiveStandIn::No => Self::Dropped,
            ProgressiveStandIn::ImperativeHomograph => Self::DroppedUnlessBareCasual,
        }
    }

    fn is_dropped(self) -> bool {
        matches!(self, Self::Dropped | Self::DroppedUnlessBareCasual)
    }

    fn in_plan(nodes: &[PlanNode], index: usize) -> Self {
        chain_at(nodes, index).map_or(Self::Unread, Self::of_chain)
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Unread => ABSENT_CELL,
            Self::Progressive => "progressive",
            Self::Resultative => "resultative",
            Self::Dropped => "dropped",
            Self::DroppedUnlessBareCasual => "dropped_unless_bare_casual",
        }
    }
}

fn present_by_head_of(content: &[Token], chain: &PredicateChainMatch) -> bool {
    RealizedAspect::of_chain(chain).is_dropped()
        && teiru_aspect::present_by_head(content, &chain.stem.text)
}

fn plain_present_source(
    content: &[Token],
    chain: Option<&PredicateChainMatch>,
) -> Option<TeiruPresentSource> {
    let source = content.last()?.mark.teiru_present?;
    RealizedAspect::of_chain(chain?).is_dropped().then_some(source)
}

fn chain_at(nodes: &[PlanNode], index: usize) -> Option<&PredicateChainMatch> {
    nodes.iter().find_map(|node| match (&node.origin, node.kind()) {
        (PlanOrigin::Tokens(span), PlanNodeKind::Predicate(chain))
            if span.start <= index && index < span.end =>
        {
            Some(chain)
        }
        _ => None,
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeiruSite {
    voice: SiteVoice,
    token_index: usize,
    document_index: Option<usize>,
    surface: String,
    lemma: String,
    key: Option<String>,
    shape: TeiruShape,
    resultative_mark: bool,
    table: Option<LexicalAspect>,
    key_table: Option<LexicalAspect>,
    past_source: Option<AspectSource>,
    result_source: Option<AspectSource>,
    layer: AspectLayer,
    realized: RealizedAspect,
    model_logit: Option<String>,
    present_source: Option<TeiruPresentSource>,
    present_logit: Option<String>,
    scored_key: Option<String>,
}

fn debug_cell(value: Option<impl Debug>) -> String {
    value.map_or_else(|| ABSENT_CELL.to_owned(), |value| format!("{value:?}"))
}

fn marked_cell(marked: bool, text: &str) -> String {
    if marked { text.to_owned() } else { ABSENT_CELL.to_owned() }
}

fn site_content(tokens: &[Token], index: usize) -> &[Token] {
    &tokens[teiru_aspect::site_start(|at| tokens.get(at), index)..=index]
}

pub fn dropped_aspect_site_count(
    tokens: &[Token],
    span: Range<usize>,
    chain: &PredicateChainMatch,
) -> usize {
    if !RealizedAspect::of_chain(chain).is_dropped() {
        return 0;
    }
    span.filter(|&index| teiru_aspect::site_shape(|at| tokens.get(at), index).is_some()).count()
}

impl TeiruSite {
    pub const HEADER: &'static str = "line_no\ttoken_index\tsurface\tlemma\tkey\tshape\tmark\
        \ttable\tkey_table\tpast_source\tresult_source\tlayer\trealized\tko_line\tdocument_index\
        \tmark_source\tmodel_logit\tpresent_source\tpresent_logit\tscored_key\tvoice";

    pub fn collect(tokens: &[Token], nodes: &[PlanNode], origins: Origins<'_>) -> Vec<Self> {
        let logits = teiru_aspect::site_logits(&origins.document().tokens);
        (0..tokens.len())
            .filter_map(|index| {
                let token_at = |at| tokens.get(at);
                let (voice, shape) = teiru_aspect::site_shape(token_at, index)
                    .map(|shape| (SiteVoice::Active, shape))
                    .or_else(|| {
                        teiru_aspect::past_site_shape(token_at, index)
                            .map(|shape| (SiteVoice::Past, shape))
                    })
                    .or_else(|| {
                        teiru_aspect::passive_site_shape(token_at, index)
                            .map(|shape| (SiteVoice::Passive, shape))
                    })?;
                let site = Self::read(tokens, nodes, origins, &logits, index, shape);
                Some(Self { voice, ..site })
            })
            .collect()
    }

    fn read(
        tokens: &[Token],
        nodes: &[PlanNode],
        origins: Origins<'_>,
        logits: &HashMap<usize, SiteLogits>,
        index: usize,
        shape: TeiruShape,
    ) -> Self {
        let verb = &tokens[index];
        let content = site_content(tokens, index);
        let key = teiru_aspect::site_key(|at| tokens.get(at), index);
        let surface: &str = verb.surface.as_ref();
        let document_index = origins.anchor_at(index);
        let site_logits = document_index.and_then(|anchor| logits.get(&anchor));
        Self {
            voice: SiteVoice::Active,
            token_index: index,
            document_index,
            surface: surface.to_owned(),
            lemma: teiru_aspect::lexical_key(verb).to_owned(),
            shape,
            resultative_mark: verb.mark.teiru_resultative,
            table: teiru_aspect::table_aspect_of(teiru_aspect::lexical_key(verb)),
            key_table: key.as_deref().and_then(teiru_aspect::table_aspect_of),
            key: key.map(Cow::into_owned),
            past_source: progressive_past_source(content),
            result_source: progressive_result_state_source(content),
            layer: AspectLayer::of(content, chain_at(nodes, index)),
            realized: RealizedAspect::in_plan(nodes, index),
            model_logit: site_logits.map(|logits| format!("{:.3}", logits.resultative)),
            present_source: verb.mark.teiru_present,
            present_logit: site_logits.map(|logits| format!("{:.3}", logits.present)),
            scored_key: site_logits.map(|logits| logits.key.clone()),
        }
    }

    pub fn tsv_row(&self, line_number: usize, ko_line: &str) -> String {
        let cells = [
            line_number.to_string(),
            self.token_index.to_string(),
            escape_tsv_cell(&self.surface),
            escape_tsv_cell(&self.lemma),
            self.key.as_deref().map_or_else(|| ABSENT_CELL.to_owned(), escape_tsv_cell),
            self.shape.label().to_owned(),
            marked_cell(self.resultative_mark, RESULTATIVE_MARK_CELL),
            debug_cell(self.table),
            debug_cell(self.key_table),
            debug_cell(self.past_source),
            debug_cell(self.result_source),
            format!("{:?}", self.layer),
            self.realized.label().to_owned(),
            escape_tsv_cell(ko_line),
            debug_cell(self.document_index),
            marked_cell(self.resultative_mark, MODEL_MARK_SOURCE),
            self.model_logit.clone().unwrap_or_else(|| ABSENT_CELL.to_owned()),
            debug_cell(self.present_source),
            self.present_logit.clone().unwrap_or_else(|| ABSENT_CELL.to_owned()),
            self.scored_key.as_deref().map_or_else(|| ABSENT_CELL.to_owned(), escape_tsv_cell),
            self.voice.label().to_owned(),
        ];
        cells.join("\t")
    }
}
