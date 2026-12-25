use super::*;
use super::grammar::nominal_chain::ParticleKind;
use crate::token::joined_surface;
use jk_trans_lexicon::lex_record::{BornRecord, GlossOrigin, LexRecord, LexRecords, LexTrace, SelectStage};
use crate::conjugate::{LexVia, Stem, TextOrigin};
use super::grammar::nominal_chain::{NominalTail, NominalWord};
use super::gloss_sites::{Carrier, SiteRecord};

pub struct TransferPlan {
    pub nodes: Vec<PlanNode>,
    pub unknown: Vec<String>,
    pub reading: ReadingLedger,
    pub fallbacks: Vec<node_state::FallbackSpan>,
    pub punct_planned: Vec<punct::PunctDrop>,
    pub phrase_decls: Vec<scope::PhraseDecl>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PolitePlacement {
    Attached,
    AttachedAfterNoun,
    Detached,
    Joined,
}

impl PolitePlacement {
    pub fn host(attach: bool, after_noun: bool) -> Self {
        match (attach, after_noun) {
            (true, true) => Self::AttachedAfterNoun,
            (true, false) => Self::Attached,
            (false, _) => Self::Detached,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlanNode {
    pub origin: PlanOrigin,
    kind: PlanNodeKind,
    rule_id: &'static str,
    tag: NodeTag,
    pub effect: NodeEffect,
    by_cover: bool,
    pub event: Option<EventId>,
    pub predicate_head: Option<usize>,
    pub sentence_seal: SentenceSeal,
    pub absorbs: Option<jk_trans_rules_ir::table_ir::fixed::Absorption>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SentenceSeal {
    pub ka_closing: Option<ir::KaClosing>,
    pub volitional_ask: bool,
    pub question_mark: bool,
    pub closes_with_bare_da: bool,
    pub plain_da_tail: bool,
    pub clause_closed_within_sentence: bool,
    pub ends_line: bool,
}

impl SentenceSeal {
    pub fn asks_own_clause(&self) -> bool {
        self.question_mark && !self.clause_closed_within_sentence
    }
}

pub struct RemovedNode {
    pub kind: PlanNodeKind,
    pub rule_id: &'static str,
    pub tag: NodeTag,
}

impl RemovedNode {
    pub fn presenting(presentation: &EventPresentation) -> Self {
        let layout = |text: &str| Self {
            kind: PlanNodeKind::Layout(text.to_owned()),
            rule_id: "layout.space",
            tag: NodeTag::Other,
        };
        match presentation {
            EventPresentation::EmptyLayout | EventPresentation::LiteralLayout(_) => {
                layout(presentation.surface_text())
            }
            EventPresentation::VacantPunctuation { kana, before_neg, .. } => Self {
                kind: PlanNodeKind::Punctuation {
                    text: if *before_neg {
                        kana.to_string()
                    } else {
                        presentation.surface_text().to_owned()
                    },
                    opening: is_opening_punctuation(presentation.surface_text()),
                    placement: if *before_neg {
                        PunctPlacement::BeforeNegation
                    } else {
                        PunctPlacement::Plain
                    },
                },
                rule_id: "punct",
                tag: NodeTag::Punct,
            },
        }
    }
}

impl PlanNode {
    pub fn new(
        origin: PlanOrigin,
        kind: PlanNodeKind,
        rule_id: &'static str,
        tag: NodeTag,
        effect: NodeEffect,
    ) -> Self {
        let absorbs = kind.absorbs();
        Self {
            origin,
            kind,
            rule_id,
            tag,
            effect,
            by_cover: false,
            event: None,
            predicate_head: None,
            sentence_seal: SentenceSeal::default(),
            absorbs,
        }
    }

    pub fn plain_over_tokens(
        span: NormalizedSpan,
        kind: PlanNodeKind,
        rule_id: &'static str,
        tag: NodeTag,
    ) -> Self {
        Self::new(PlanOrigin::Tokens(span), kind, rule_id, tag, NodeEffect::Plain)
    }

    pub fn ends_in_predicate_token(&self, tokens: &[Token]) -> bool {
        super::sentence_idiom::occupied_span(self).is_some_and(|(_, end)| {
            let last = &tokens[end - 1];
            last.is(crate::token::pos::VERB)
                || last.is(crate::token::pos::ADJECTIVE)
                || last.is(crate::token::pos::AUX_VERB)
        })
    }

    pub fn is_collocation_predicate(&self) -> bool {
        let starts_before_head = match (&self.origin, self.predicate_head) {
            (PlanOrigin::Tokens(span), Some(head)) => head != span.start,
            _ => false,
        };
        starts_before_head
            || matches!(&self.kind, PlanNodeKind::Predicate(chain) if chain.stem.is_collocation())
    }

    pub fn kind(&self) -> &PlanNodeKind {
        &self.kind
    }

    pub fn rule_id(&self) -> &'static str {
        self.rule_id
    }

    pub fn tag(&self) -> NodeTag {
        self.tag
    }

    pub fn by_cover(&self) -> bool {
        self.by_cover
    }

    pub fn rewrite(&mut self, kind: PlanNodeKind, rule_id: &'static str, tag: NodeTag) {
        self.kind = kind;
        self.set_rule(rule_id, tag);
    }

    pub fn set_kind(&mut self, kind: PlanNodeKind) {
        self.kind = kind;
    }

    pub fn kind_mut(&mut self) -> &mut PlanNodeKind {
        &mut self.kind
    }

    pub fn origin_mut_and_kind_mut(&mut self) -> (&mut PlanOrigin, &mut PlanNodeKind) {
        (&mut self.origin, &mut self.kind)
    }

    pub fn set_tag(&mut self, tag: NodeTag) {
        self.tag = tag;
    }

    pub fn set_rule(&mut self, rule_id: &'static str, tag: NodeTag) {
        self.rule_id = rule_id;
        self.tag = tag;
    }

    pub fn set_cover_rule(&mut self, rule_id: &'static str, tag: NodeTag) {
        self.set_rule(rule_id, tag);
        self.by_cover = true;
    }

    pub fn rewrite_cover(&mut self, kind: PlanNodeKind, rule_id: &'static str, tag: NodeTag) {
        self.kind = kind;
        self.set_cover_rule(rule_id, tag);
    }

    pub fn unknown_word_text(&self) -> Option<&str> {
        match &self.kind {
            PlanNodeKind::Word { text, .. } if self.tag == NodeTag::Unknown => Some(text.as_str()),
            _ => None,
        }
    }

    pub fn is_unknown_word(&self) -> bool {
        self.unknown_word_text().is_some()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenderedNode {
    pub rule_id: &'static str,
    pub range_label: String,
    pub source: String,
    pub output: String,
}

impl RenderedNode {
    pub fn plan_line(&self) -> String {
        format!("#plan {} {} {} => {}", self.rule_id, self.range_label, self.source, self.output)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CoverOutputRun {
    pub rule_id: &'static str,
    pub source: String,
    pub output: String,
}

impl CoverOutputRun {
    pub fn label(&self) -> String {
        format!("{}:{}=>{}", self.rule_id, self.source.trim(), self.output.trim())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NodeTag {
    #[default]
    Other,
    Word,
    Unknown,
    KanaTransliterate,
    LoneKana,
    OrphanParticleAttach,
    DegreeParticle,
    KanaTail,
    StutterStart,
    StutterFiller,
    Punct,
    OrphanPolite,
    OrphanComma,
    Urge,
    DictPhrase(Option<u32>),
    ClosingBracketJosa,
    ParticleAttach,
    ChainPredicate,
    ChainNominal,
    ChainAdverbial,
    PastCopulaLast,
    QuestionTail,
}

impl NodeTag {
    pub fn is_stutter(self) -> bool {
        matches!(self, Self::StutterStart | Self::StutterFiller)
    }

    pub fn stage(self) -> SelectStage {
        match self {
            Self::Unknown => SelectStage::FallbackUnknown,
            Self::KanaTransliterate | Self::LoneKana => SelectStage::FallbackKana,
            _ => SelectStage::NodeText,
        }
    }

    pub fn of_word(kind: grammar::nominal_chain::WordKind) -> Self {
        use grammar::nominal_chain::WordKind;
        match kind {
            WordKind::Dictionary => Self::Word,
            WordKind::Unknown => Self::Unknown,
            WordKind::KanaTransliterate => Self::KanaTransliterate,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NodeEffect {
    #[default]
    Plain,
    CoverageOnly,
    AttachToPrevious,
    JoinNext,
}

#[derive(Clone, Debug)]
pub enum PlanOrigin {
    Tokens(NormalizedSpan),
    Residual(std::ops::Range<usize>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PunctPlacement {
    Plain,
    BeforeNegation,
}

#[derive(Clone, Debug)]
pub enum PlanNodeKind {
    Word {
        text: String,
        explicitly_spaced: bool,
        lex: LexRecords,
    },
    Nominal(NominalChainMatch),
    Predicate(PredicateChainMatch),
    Punctuation {
        text: String,
        opening: bool,
        placement: PunctPlacement,
    },
    QuotedJosa {
        with_coda: &'static str,
        without_coda: &'static str,
    },
    ClosingBracketParticles(Vec<ParticleKind>),
    CommaCopula {
        with_coda: &'static str,
        without_coda: &'static str,
        plain_forms: Option<(&'static str, &'static str)>,
    },
    StopCopula {
        with_coda: &'static str,
        without_coda: &'static str,
    },
    PoliteTail {
        text: &'static str,
        placement: PolitePlacement,
        fallback: String,
    },
    Layout(String),
    Residual(String),
    KanaTail(String),
    StutterStart {
        repeat_count: usize,
        fallback: Option<String>,
        literal: bool,
    },
    StutterFiller,
}

impl PlanNodeKind {
    pub fn word(text: impl Into<String>) -> Self {
        Self::Word { text: text.into(), explicitly_spaced: false, lex: LexRecords::default() }
    }

    pub fn absorbs(&self) -> Option<jk_trans_rules_ir::table_ir::fixed::Absorption> {
        match self {
            Self::Predicate(chain) => chain.absorbs(),
            _ => None,
        }
    }

    pub fn take_lex_records(&mut self, node_rule: &'static str, tag: NodeTag) -> Vec<SiteRecord> {
        match self {
            Self::Word { text, lex, .. } => {
                let born = BornRecord {
                    origin: GlossOrigin { rule: node_rule, ..GlossOrigin::default() },
                    synthesized: LexRecord::synthesized(tag.stage(), text),
                    final_gloss: Some(text.as_str().into()),
                };
                carried(Carrier::WordNode, lex.take().into_records(born)).collect()
            }
            Self::Nominal(chain) => {
                let mut records: Vec<SiteRecord> = chain
                    .words
                    .iter_mut()
                    .flat_map(|word| {
                        let born = BornRecord {
                            origin: word_origin(word),
                            synthesized: LexRecord::synthesized(word.kind.stage(), &word.korean),
                            final_gloss: Some(word.korean.as_str().into()),
                        };
                        carried(Carrier::ChainWord, word.lex.take().into_records(born))
                    })
                    .collect();
                if let NominalTail::Predicate(stem, _) = &mut chain.tail {
                    records.extend(stem_records(stem, chain.rule_id));
                }
                records
            }
            Self::Predicate(chain) => stem_records(&mut chain.stem, chain.rule_id).collect(),
            Self::Residual(text) => {
                let born = BornRecord {
                    origin: GlossOrigin { rule: node_rule, ..GlossOrigin::default() },
                    synthesized: LexRecord::synthesized(SelectStage::FallbackResidual, text),
                    final_gloss: None,
                };
                carried(Carrier::Residual, LexTrace::default().into_records(born)).collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Word { .. } => "word",
            Self::Nominal(_) => "nominal",
            Self::Predicate(_) => "predicate",
            Self::Punctuation { .. } => "punct",
            Self::QuotedJosa { .. } => "quoted_josa",
            Self::ClosingBracketParticles(_) => "closing_bracket",
            Self::CommaCopula { .. } => "comma_copula",
            Self::StopCopula { .. } => "stop_copula",
            Self::PoliteTail { .. } => "polite_tail",
            Self::Layout(_) => "layout",
            Self::Residual(_) => "residual",
            Self::KanaTail(_) => "kana_tail",
            Self::StutterStart { .. } => "stutter",
            Self::StutterFiller => "stutter_filler",
        }
    }

    pub fn is_blank(&self) -> bool {
        matches!(self, Self::Layout(_) | Self::Residual(_))
    }

    pub fn is_blank_or_punct(&self) -> bool {
        self.is_blank() || matches!(self, Self::Punctuation { .. })
    }
}

pub fn previous_nonblank_node(nodes: &[PlanNode], index: usize) -> Option<usize> {
    (0..index).rev().find(|&at| !nodes[at].kind.is_blank())
}

pub fn plan_node_trace_prefix(
    line: Line,
    node: &PlanNode,
    event: Option<&BoundaryEvent>,
) -> (String, String) {
    match &node.origin {
        PlanOrigin::Tokens(span) => {
            let range_label = format!("{}..{}", span.start, span.end);
            let source = plan_span_surface(line.tokens(), span);
            match event {
                Some(event) => {
                    let surface = event.presentation.surface_text();
                    assert!(
                        span.is_empty() || source == surface,
                        "removed node {range_label} and its event differ in source"
                    );
                    (range_label, surface.to_owned())
                }
                None => (range_label, source),
            }
        }
        PlanOrigin::Residual(range) => {
            let range_label = format!("r{}..{}", range.start, range.end);
            let source = match &node.kind {
                PlanNodeKind::Residual(text) | PlanNodeKind::Layout(text) => text.clone(),
                _ => String::new(),
            };
            (range_label, source)
        }
    }
}

pub fn plan_span_surface(tokens: &[Token], span: &NormalizedSpan) -> String {
    joined_surface(&tokens[span.start..span.end]).into_owned()
}

pub fn bunsetsu_kind_label(kind: bunsetsu::BunsetsuKind) -> &'static str {
    match kind {
        bunsetsu::BunsetsuKind::Nominal => CENSUS_KINDS[CENSUS_NOMINAL],
        bunsetsu::BunsetsuKind::Predicate => CENSUS_KINDS[CENSUS_PREDICATE],
        bunsetsu::BunsetsuKind::Adverbial => CENSUS_KINDS[CENSUS_ADVERBIAL],
        bunsetsu::BunsetsuKind::Independent => CENSUS_KINDS[CENSUS_INDEPENDENT],
        bunsetsu::BunsetsuKind::Symbol => CENSUS_KINDS[CENSUS_SYMBOL],
    }
}

pub fn plan_has_complete_coverage(
    nodes: &[PlanNode],
    token_count: usize,
    expected_residuals: &[std::ops::Range<usize>],
) -> bool {
    let mut next_token = 0;
    let mut residual_index = 0;
    for node in nodes {
        match &node.origin {
            PlanOrigin::Tokens(span) => {
                if span.start != next_token || span.end > token_count {
                    return false;
                }
                next_token = span.end;
            }
            PlanOrigin::Residual(range) => {
                if expected_residuals.get(residual_index) != Some(range) {
                    return false;
                }
                residual_index += 1;
            }
        }
    }
    next_token == token_count && residual_index == expected_residuals.len()
}

pub fn plan_origin_is_valid(origin: &PlanOrigin) -> bool {
    match origin {
        PlanOrigin::Tokens(span) => span.start <= span.end,
        PlanOrigin::Residual(range) => range.start <= range.end,
    }
}

fn carried(carrier: Carrier, records: Vec<LexRecord>) -> impl Iterator<Item = SiteRecord> {
    records.into_iter().map(move |lex| SiteRecord { carrier, lex })
}

fn stem_records(stem: &mut Stem, rule_id: &'static str) -> impl Iterator<Item = SiteRecord> {
    let source = stem.source.as_deref();
    let collocation = source.is_some_and(|source| matches!(source.via, LexVia::Collocation { .. }));
    let stage = if collocation { SelectStage::Collocation } else { SelectStage::PredicateStem };
    let born = BornRecord {
        origin: GlossOrigin {
            rule: rule_id,
            lemma: source.map(|source| source.lemma.clone()),
            via: source.map(|source| source.via),
            text_origin: stem.text_origin.as_deref().map(TextOrigin::label),
        },
        synthesized: LexRecord::synthesized(stage, &stem.text),
        final_gloss: None,
    };
    let mut records = stem.lex.take().into_records(born);
    if collocation {
        records.iter_mut().for_each(|record| record.stage = SelectStage::Collocation);
    }
    carried(Carrier::PredicateStem, records)
}

fn word_origin(word: &NominalWord) -> GlossOrigin {
    GlossOrigin {
        rule: word.rule_id,
        lemma: word.source.as_ref().map(|source| source.lemma.clone()),
        via: word.source.as_ref().map(|source| source.via),
        text_origin: None,
    }
}
