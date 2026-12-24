use crate::semantic_class::{self, SemClass};
use crate::token::{joined_surface, pos};
use std::ops::Range;
use std::sync::LazyLock;

use super::boundary::TokenCue;
use crate::transfer::context::punct::is_comma_surface;
use super::grammar::nominal_chain::{NominalTail, NominalWord, ParticleKind};
use super::inflection::{Inflection, Polarity, Tense};
use super::op_names::OP_NAMES;
use super::ir::{FinalMood, Frame, Frames, ModalKind, QuoteMood, Rel};
use super::line::Line;
use super::plan::{NodeEffect, NodeTag, PlanNode, PlanNodeKind, PlanOrigin, PunctPlacement};
use super::teiru_sites::dropped_aspect_site_count;
use super::table_eval::columns::EnumIn;
use super::table_eval::handle::{Chosen, ShapeLookup};
use super::table_eval::{self, UniqueIndex};
use crate::transfer::table_eval::static_tables::{PHRASE_OPS_REF, PhraseOpsRow, SCOPE_JOIN_REF, ScopeJoinRowIn};
use jk_trans_rules_ir::generate_schema::{CparticleShape, Polarity as PolarityValue};
use jk_trans_rules_ir::table_ir::fixed::ScopeJoin;
use crate::conjugate::{NegKind, Stem};
use crate::layer::{LayerOp, Necessity};
use crate::rewrite::{Rewrite, original_range};
use crate::token::Token;

macro_rules! define_op {
    ($($variant:ident $name:literal),*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Op {
            $($variant),*
        }

        impl Op {
            pub const ALL: [Op; OP_NAMES.len()] = [$(Op::$variant),*];
        }
    };
}

jk_trans_rules_ir::with_ops!(define_op);

impl Op {
    pub fn name(self) -> &'static str {
        OP_NAMES[self as usize]
    }

    fn is_relation(self) -> bool {
        matches!(self, Op::Cond | Op::Concess | Op::Reason | Op::Purpose)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScopeView {
    Decision,
    Meaning,
    Report,
}

fn layer_op(op: LayerOp, view: ScopeView) -> Option<Op> {
    match op {
        LayerOp::Condition => (view == ScopeView::Report).then_some(Op::Cond),
        LayerOp::Negate(_) => Some(Op::Neg),
        LayerOp::Potential { .. } => Some(Op::Pot),
        LayerOp::Permission => Some(Op::Permit),
        LayerOp::Obligation(Necessity::Must, _) => Some(Op::Oblige),
        LayerOp::Obligation(Necessity::MustNot, _) => Some(Op::Prohibit),
        LayerOp::Passive(_) | LayerOp::PassiveDang | LayerOp::PassiveLexical(_) => Some(Op::Pass),
        LayerOp::Causative(_) | LayerOp::CausativeLexical => Some(Op::Caus),
        LayerOp::Hard => Some(Op::Hard),
        LayerOp::Progressive | LayerOp::ProgressiveHonorific => Some(Op::Prog),
        LayerOp::Resultative => Some(Op::Result),
        LayerOp::Want | LayerOp::Desire => Some(Op::Want),
        LayerOp::Appearance => Some(Op::Seem),
        LayerOp::KotoExistence => Some(Op::Exper),
        LayerOp::Benefactive | LayerOp::BenefactiveHonorific => Some(Op::Ben),
        LayerOp::Past => Some(Op::Past),
        LayerOp::Gyeot
        | LayerOp::Guess
        | LayerOp::Honorific { .. }
        | LayerOp::HonorificCome
        | LayerOp::Humble
        | LayerOp::Become
        | LayerOp::TeAux(_)
        | LayerOp::Prefix
        | LayerOp::Phrase
        | LayerOp::Receive
        | LayerOp::DemandedGiving
        | LayerOp::Unsure
        | LayerOp::Hope
        | LayerOp::Idiom
        | LayerOp::NominalCopulaHead
        | LayerOp::Lexical(_) => None,
    }
}

fn modal_op(kind: ModalKind) -> Option<Op> {
    match kind {
        ModalKind::Guess | ModalKind::Presumed => Some(Op::Guess),
        ModalKind::Hearsay => Some(Op::Hearsay),
        ModalKind::Wonder => Some(Op::Wonder),
        ModalKind::Reminder => Some(Op::Remind),
        ModalKind::ObligationReminder => Some(Op::Oblige),
        ModalKind::Recall
        | ModalKind::Exclaim
        | ModalKind::Surprise
        | ModalKind::Resolve
        | ModalKind::Possible => None,
    }
}

fn rel_op(rel: Rel) -> Option<Op> {
    match rel {
        Rel::Condition | Rel::CondDeclarative | Rel::Counterfactual => Some(Op::Cond),
        Rel::Even | Rel::Concessive => Some(Op::Concess),
        Rel::Reason => Some(Op::Reason),
        Rel::Purpose => Some(Op::Purpose),
        Rel::And
        | Rel::After
        | Rel::Sequence
        | Rel::Background
        | Rel::While
        | Rel::Alternative
        | Rel::Intention
        | Rel::Either
        | Rel::Replace
        | Rel::AsSoonAs
        | Rel::Deoni
        | Rel::Discovery
        | Rel::Transition
        | Rel::Alternating
        | Rel::Carried => None,
    }
}

fn final_op(mood: FinalMood) -> Option<Op> {
    match mood {
        FinalMood::Question => Some(Op::Q),
        FinalMood::Imperative => Some(Op::Imp),
        FinalMood::Propositive => Some(Op::Prop),
        FinalMood::Prohibitive => Some(Op::NegImp),
        FinalMood::Request => Some(Op::Req),
        FinalMood::Declarative
        | FinalMood::Assertive
        | FinalMood::Exclamative
        | FinalMood::Confirm
        | FinalMood::Unmarked
        | FinalMood::Trail => None,
    }
}

fn quote_op(mood: QuoteMood) -> Op {
    match mood {
        QuoteMood::Declarative => Op::Quote,
        QuoteMood::Question => Op::QuoteQ,
        QuoteMood::Imperative => Op::QuoteImp,
        QuoteMood::Propositive => Op::QuoteProp,
    }
}

fn frame_op(frame: &Frame) -> Option<Op> {
    match frame {
        Frame::Negate => Some(Op::Neg),
        Frame::Past => Some(Op::Past),
        Frame::Modal(kind) => modal_op(*kind),
        Frame::EmbeddedQuestion => Some(Op::EmbQ),
        Frame::Quote(mood) => Some(quote_op(*mood)),
        Frame::Relation(rel) => rel_op(*rel),
        Frame::Final(mood) => final_op(*mood),
        Frame::Adnominal(_)
        | Frame::Head(_)
        | Frame::Nominal(_)
        | Frame::Copula
        | Frame::Polite
        | Frame::Focus(_)
        | Frame::Adverbial(_)
        | Frame::Fixed { .. } => None,
    }
}

fn is_prohibition_stem(stem: &Stem) -> bool {
    stem.outer_layer().is_some_and(|layer| layer.op == LayerOp::Negate(NegKind::Mal))
}

fn fold_imperative_prohibition(ops: &mut Vec<Op>) {
    if ops.ends_with(&[Op::Neg, Op::Imp]) {
        ops.truncate(ops.len() - 2);
        ops.push(Op::NegImp);
    }
}

pub fn node_scope(stem: Option<&Stem>, inflection: &Inflection, view: ScopeView) -> Vec<Op> {
    let mut ops: Vec<Op> = Vec::new();
    if let Some(stem) = stem {
        ops.extend(stem.layer_slice().iter().filter(|layer| !layer.korean_only).filter_map(|layer| layer_op(layer.op, view)));
    }
    ops.extend(inflection.negated_op().and_then(|op| layer_op(LayerOp::of_pred(op), view)));
    if inflection.polarity == Polarity::Negative {
        ops.push(Op::Neg);
    }
    if inflection.tense == Tense::Past && !inflection.past_korean_only {
        ops.push(Op::Past);
    }
    ops.extend(inflection.frames().iter().filter_map(frame_op));
    if stem.is_some_and(is_prohibition_stem) {
        fold_imperative_prohibition(&mut ops);
    }
    if inflection.ending.typed.rhetorical && ops.iter().any(|op| matches!(op, Op::Q | Op::Wonder)) {
        ops.push(Op::Rhet);
    }
    ops
}

pub fn layer_labels(layers: &[crate::layer::Layer]) -> String {
    let labels: Vec<String> = layers
        .iter()
        .map(|layer| {
            let name = layer_op(layer.op, ScopeView::Decision).map_or("-", Op::name);
            if layer.korean_only { format!("{name}*") } else { name.to_owned() }
        })
        .collect();
    labels.join(",")
}

pub fn notation(ops: &[Op]) -> String {
    ops.iter().fold("e".to_owned(), |inner, op| format!("{}({inner})", op.name()))
}

pub struct NodeScope {
    pub range: String,
    pub ops: Vec<Op>,
    frames: Frames,
    final_end: bool,
    phrase_row: bool,
}

pub fn node_scopes(nodes: &[PlanNode], line: Line, phrases: &[PhraseDecl], view: ScopeView) -> Vec<Option<NodeScope>> {
    (0..nodes.len()).map(|index| scope_of_node(nodes, line, index, phrases, view)).collect()
}

fn node_inflection(node: &PlanNode) -> Option<(Option<&Stem>, &Inflection)> {
    match node.kind() {
        PlanNodeKind::Predicate(chain) => Some((Some(&chain.stem), &chain.inflection)),
        PlanNodeKind::Nominal(chain) => match &chain.tail {
            NominalTail::Copula(inflection) => Some((None, inflection)),
            NominalTail::Predicate(stem, inflection) => Some((Some(stem), inflection)),
            NominalTail::None => None,
        },
        _ => None,
    }
}

fn node_tokens<'a>(node: &PlanNode, tokens: &'a [Token]) -> &'a [Token] {
    let spanned = match &node.origin {
        PlanOrigin::Tokens(span) if span.start < span.end => tokens.get(span.start..span.end).unwrap_or(&[]),
        _ => &[],
    };
    if node.event.is_some() {
        assert!(
            spanned.iter().all(|token| {
                (token.is_slot() || token.is_vacant()) && !lexical_negation(token)
            }),
            "a removed node carries scope evidence: {:?}",
            node.origin
        );
        return &[];
    }
    spanned
}

fn lexical_negation(token: &Token) -> bool {
    semantic_class::has_sym(token.lemma.sym(), SemClass::LexicalNegationLemma)
}

fn unmarked_question_tail(span_tokens: &[Token]) -> bool {
    span_tokens
        .last()
        .is_some_and(|last| {
            last.is(pos::FINAL_PARTICLE)
                && semantic_class::has_sym(
                    last.surface.sym(),
                    SemClass::UnmarkedQuestionFinalSurface,
                )
        })
}

fn polite_no_statement(nodes: &[PlanNode], line: Line, index: usize, end: usize) -> bool {
    let tokens = line.tokens();
    let span_tokens = node_tokens(&nodes[index], tokens);
    let [head @ .., particle] = span_tokens else {
        return false;
    };
    if !(particle.is(pos::FINAL_PARTICLE) && particle.surface.as_ref() == "の") {
        return false;
    }
    let mut head = head;
    while let [rest @ .., tail] = head
        && tail.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(tail, SemClass::TaNuZuAuxLemma)
    {
        head = rest;
    }
    if !head.last().is_some_and(|aux| {
        aux.is(pos::AUX_VERB) && semantic_class::has_exact_lemma(aux, SemClass::DesuMasuLemma)
    }) {
        return false;
    }
    !question_mark_follows(line, end) && !super::grammar::has_clause_interrogative_before(tokens, end)
}

fn question_mark_follows(line: Line, end: usize) -> bool {
    let tokens = line.tokens();
    for index in end.min(tokens.len())..tokens.len() {
        if line.origins().token_cue(tokens, index, TokenCue::QuestionMark) {
            return true;
        }
        if !line.origins().token_cue(tokens, index, TokenCue::QuestionFiller) {
            return false;
        }
    }
    false
}

fn dropped_aspect_ops(node: &PlanNode, tokens: &[Token], held: &[Op]) -> Vec<Op> {
    let (PlanNodeKind::Predicate(chain), PlanOrigin::Tokens(span), None) =
        (node.kind(), &node.origin, &node.event)
    else {
        return Vec::new();
    };
    let held_prog = held.iter().filter(|op| **op == Op::Prog).count();
    let sites = dropped_aspect_site_count(tokens, span.start..span.end, chain);
    vec![Op::Prog; sites.saturating_sub(held_prog)]
}

fn scope_of_node(
    nodes: &[PlanNode],
    line: Line,
    index: usize,
    phrases: &[PhraseDecl],
    view: ScopeView,
) -> Option<NodeScope> {
    let tokens = line.tokens();
    let node = &nodes[index];
    let range = match &node.origin {
        PlanOrigin::Tokens(span) => format!("{}..{}", span.start, span.end),
        PlanOrigin::Residual(range) => format!("r{}..{}", range.start, range.end),
    };
    if let Some(ops) = phrase_row_ops(index, phrases) {
        return Some(NodeScope { range, ops, frames: Frames::new(), final_end: false, phrase_row: true });
    }
    let passive_words = matches!(
        node.kind(),
        PlanNodeKind::Nominal(chain) if chain.words.iter().any(|word| word.is_passive_progressive())
    );
    let Some((stem, inflection)) = node_inflection(node) else {
        if passive_words {
            return Some(NodeScope {
                range,
                ops: vec![Op::Pass],
                frames: Frames::new(),
                final_end: false,
                phrase_row: false,
            });
        }
        if let Some(ops) = compound_shape_ops(node.kind()) {
            return Some(NodeScope { range, ops, frames: Frames::new(), final_end: false, phrase_row: false });
        }
        if let PlanOrigin::Tokens(span) = &node.origin
            && let [token] = node_tokens(node, tokens)
            && lexical_negation(token)
        {
            let mut ops = vec![Op::Neg];
            if question_mark_follows(line, span.end) {
                ops.push(Op::Q);
            }
            return Some(NodeScope { range, ops, frames: Frames::new(), final_end: true, phrase_row: false });
        }
        return None;
    };
    let frames = inflection.frames();
    let mut ops = node_scope(stem, inflection, view);
    if view == ScopeView::Meaning {
        let dropped = dropped_aspect_ops(node, tokens, &ops);
        ops.splice(0..0, dropped);
    }
    if node_tokens(node, tokens).iter().any(lexical_negation) {
        ops.insert(0, Op::Neg);
    }
    if passive_words {
        ops.insert(0, Op::Pass);
    }
    if let PlanOrigin::Tokens(span) = &node.origin {
        match frames.last() {
            Some(Frame::Final(FinalMood::Unmarked))
                if unmarked_question_tail(node_tokens(node, tokens))
                    && !ops.iter().any(|op| matches!(op, Op::Q | Op::Wonder | Op::EmbQ)) =>
            {
                ops.push(Op::Q);
            }
            Some(Frame::Final(FinalMood::Question))
                if ops.last() == Some(&Op::Q) && polite_no_statement(nodes, line, index, span.end) =>
            {
                ops.pop();
            }
            Some(Frame::Final(
                FinalMood::Declarative
                | FinalMood::Assertive
                | FinalMood::Confirm
                | FinalMood::Exclamative
                | FinalMood::Trail
                | FinalMood::Unmarked,
            )
            | Frame::Modal(ModalKind::Reminder | ModalKind::Recall))
                if !ops.iter().any(|op| matches!(op, Op::Q | Op::Wonder | Op::EmbQ | Op::QuoteQ))
                    && question_mark_follows(line, span.end) =>
            {
                ops.push(Op::Q);
            }
            _ => {}
        }
    }
    Some(NodeScope {
        range,
        ops,
        frames,
        final_end: match frames.last() {
            Some(Frame::Final(mood)) => *mood != FinalMood::Trail,
            Some(Frame::Modal(_)) => true,
            _ => false,
        },
        phrase_row: false,
    })
}

pub fn compound_shape_ops(kind: &PlanNodeKind) -> Option<Vec<Op>> {
    let PlanNodeKind::Nominal(chain) = kind else { return None };
    let shape = chain.particles.iter().find_map(|particle| match particle {
        ParticleKind::Compound { suffix, .. } => Some(suffix.shape),
        _ => None,
    })?;
    match shape {
        CparticleShape::ToBa | CparticleShape::CausativeCond => Some(vec![Op::Cond]),
        CparticleShape::TaAdnominal => Some(vec![Op::Past]),
        CparticleShape::TeJaNaku => Some(vec![Op::Neg]),
        _ => None,
    }
}

static PHRASE_INDEX: LazyLock<UniqueIndex<PhraseOpsRow>> = LazyLock::new(|| UniqueIndex::of(PHRASE_OPS_REF));

pub fn validate_phrase_ops(dictionary: &crate::Dictionary) -> Result<(), String> {
    let mut missing: Vec<&str> = PHRASE_INDEX.keys().filter(|phrase| dictionary.phrase(phrase).is_none()).collect();
    missing.sort_unstable();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("phrase_ops.rules: headwords missing from the dictionary phrase headwords {missing:?}"))
    }
}

pub fn declare_phrase_ops(dictionary: &mut crate::Dictionary) {
    for key in PHRASE_INDEX.keys() {
        if let Some(row) = PHRASE_INDEX.get(key) {
            dictionary.declare_phrase_ops(key, row.out());
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PhraseDecl {
    pub index: usize,
    pub ops: Option<Vec<Op>>,
}

fn is_phrase_node(node: &PlanNode) -> bool {
    match node.kind() {
        PlanNodeKind::Word { .. } => matches!(node.tag(), NodeTag::DictPhrase(_)),
        PlanNodeKind::Nominal(chain) => chain.words.iter().any(|word| word.dictionary_phrase_merge().is_some()),
        _ => false,
    }
}

fn node_token_count(node: &PlanNode) -> Option<usize> {
    match &node.origin {
        PlanOrigin::Tokens(span) if span.start < span.end => Some(span.end - span.start),
        _ => None,
    }
}

fn whole_node_phrase_entry(node: &PlanNode) -> Option<u32> {
    match node.kind() {
        PlanNodeKind::Word { .. } => match node.tag() {
            NodeTag::DictPhrase(entry) => entry,
            _ => None,
        },
        PlanNodeKind::Nominal(chain) => chain
            .words
            .iter()
            .filter_map(NominalWord::dictionary_phrase_merge)
            .find(|&(_, tokens)| node_token_count(node) == Some(tokens))
            .map(|(entry, _)| entry),
        _ => None,
    }
}

fn declared_ops(dictionary: &crate::Dictionary, entry: u32) -> Option<Vec<Op>> {
    let ids = dictionary.declared_ops(entry)?;
    Some(ids.iter().map(|id| Op::ALL[usize::from(id.0)]).collect())
}

pub fn phrase_decls(nodes: &[PlanNode], dictionary: &crate::Dictionary) -> Vec<PhraseDecl> {
    nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| is_phrase_node(node))
        .map(|(index, node)| PhraseDecl {
            index,
            ops: whole_node_phrase_entry(node).and_then(|entry| declared_ops(dictionary, entry)),
        })
        .collect()
}

fn node_surface(node: &PlanNode, tokens: &[Token]) -> String {
    joined_surface(node_tokens(node, tokens)).into_owned()
}

pub fn phrase_row_ops(index: usize, phrases: &[PhraseDecl]) -> Option<Vec<Op>> {
    phrases.iter().find(|phrase| phrase.index == index)?.ops.clone()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpSpan {
    pub source: Range<usize>,
    pub ops: Vec<&'static str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PhraseSpan {
    pub source: Range<usize>,
    pub surface: String,
    pub declared: Option<Vec<&'static str>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AbsorptionSpan {
    pub source: Range<usize>,
    pub consumed: &'static str,
    pub replacement: &'static str,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OpSpans {
    pub nodes: Vec<OpSpan>,
    pub phrases: Vec<PhraseSpan>,
    pub absorptions: Vec<AbsorptionSpan>,
}

impl OpSpans {
    pub fn into_original(mut self, rewrites: &[Rewrite]) -> Self {
        for span in &mut self.nodes {
            span.source = original_range(rewrites, span.source.clone());
        }
        for span in &mut self.phrases {
            span.source = original_range(rewrites, span.source.clone());
        }
        for span in &mut self.absorptions {
            span.source = original_range(rewrites, span.source.clone());
        }
        self
    }
}

fn node_source(line: Line, node: &PlanNode) -> Option<Range<usize>> {
    match &node.origin {
        PlanOrigin::Tokens(span) if span.start < span.end && span.end <= line.tokens().len() => {
            Some(line.source_start(span.start)..line.source_end(span.end - 1))
        }
        _ => None,
    }
}

pub fn op_spans(
    nodes: &[PlanNode],
    line: Line,
    scopes: &[Option<NodeScope>],
    joins: &[Option<Merged>],
    phrases: &[PhraseDecl],
) -> OpSpans {
    let mut consumed = vec![false; scopes.len()];
    for merged in joins.iter().flatten() {
        consumed[merged.first] = true;
    }
    let mut spans = OpSpans::default();
    for (index, scope) in scopes.iter().enumerate() {
        let Some(scope) = scope else { continue };
        if consumed[index] {
            continue;
        }
        let (ops, source) = match &joins[index] {
            Some(merged) => {
                let first = node_source(line, &nodes[merged.first]);
                let head = node_source(line, &nodes[index]);
                (&merged.ops, first.zip(head).map(|(first, head)| first.start..head.end))
            }
            None => (&scope.ops, node_source(line, &nodes[index])),
        };
        if let Some(source) = source
            && !ops.is_empty()
        {
            spans.nodes.push(OpSpan { source, ops: ops.iter().map(|op| op.name()).collect() });
        }
    }
    for PhraseDecl { index, .. } in phrases {
        let node = &nodes[*index];
        let Some(source) = node_source(line, node) else {
            continue;
        };
        let surface = node_surface(node, line.tokens());
        let declared = scopes[*index]
            .as_ref()
            .filter(|scope| scope.phrase_row)
            .map(|scope| scope.ops.iter().map(|op| op.name()).collect());
        spans.phrases.push(PhraseSpan { source, surface, declared });
    }
    for (index, node) in nodes.iter().enumerate() {
        let Some(absorbs) = node.absorbs else { continue };
        if consumed[index] {
            continue;
        }
        if let Some(source) = node_source(line, node) {
            let (consumed, replacement) = (absorbs.consumed.name(), absorbs.replacement.name());
            spans.absorptions.push(AbsorptionSpan { source, consumed, replacement });
        }
    }
    spans
}

pub struct Merged {
    pub first: usize,
    pub id: &'static str,
    pub ops: Vec<Op>,
}

pub fn resolve_joins(
    nodes: &[PlanNode],
    tokens: &[Token],
    scopes: &[Option<NodeScope>],
) -> Vec<Option<Merged>> {
    let mut merged: Vec<Option<Merged>> = scopes.iter().map(|_| None).collect();
    for (index, scope) in scopes.iter().enumerate() {
        let Some(first) = scope else { continue };
        if !matches!(first.frames.first(), Some(Frame::Relation(_))) {
            continue;
        }
        let Some(next) = next_content_node(nodes, index) else { continue };
        let Some(head) = &scopes[next] else { continue };
        if !head.final_end {
            continue;
        }
        if nodes[next].is_collocation_predicate() {
            continue;
        }
        let Some(token) = (match &nodes[next].origin {
            PlanOrigin::Tokens(span) if span.start < span.end => tokens.get(span.start),
            _ => None,
        }) else {
            continue;
        };
        if let Some((id, ops)) = join_by_table(first, head, token) {
            merged[next] = Some(Merged { first: index, id, ops });
        }
    }
    merged
}

fn polarity_of(negated: bool) -> PolarityValue {
    if negated { PolarityValue::Neg } else { PolarityValue::Aff }
}

fn without_trail(frames: &[Frame]) -> &[Frame] {
    match frames {
        [relation @ .., Frame::Final(FinalMood::Trail)] => relation,
        _ => frames,
    }
}

fn join_by_table(first: &NodeScope, head: &NodeScope, token: &Token) -> Option<(&'static str, Vec<Op>)> {
    let relation_frame = matches!(first.frames.first(), Some(Frame::Relation(rel)) if rel_op(*rel).is_some());
    let relation_op_count = usize::from(relation_frame && first.ops.last().is_some_and(|op| op.is_relation()));
    let inner = &first.ops[..first.ops.len() - relation_op_count];
    let neg_inside = inner.last() == Some(&Op::Neg);
    let head_has_neg = head.ops.first() == Some(&Op::Neg);
    let input = ScopeJoinRowIn {
        first: without_trail(first.frames.as_slice()),
        first_neg: EnumIn::Value(polarity_of(neg_inside)),
        head: Some(token),
        head_neg: EnumIn::Value(polarity_of(head_has_neg)),
    };
    let ShapeLookup::Selected(Chosen { row, .. }) = table_eval::select(SCOPE_JOIN_REF, &input) else {
        return None;
    };
    let (op, absorbs_neg) = match row.out() {
        ScopeJoin::Join(op) => (op, false),
        ScopeJoin::AbsorbNeg(op) => (op, true),
    };
    let kept = if absorbs_neg && neg_inside { &inner[..inner.len() - 1] } else { inner };
    let mut ops: Vec<Op> = kept.to_vec();
    ops.push(Op::ALL[usize::from(op.0)]);
    ops.extend(&head.ops[usize::from(head_has_neg)..]);
    Some((row.id(), ops))
}

fn next_content_node(nodes: &[PlanNode], index: usize) -> Option<usize> {
    for (next, node) in nodes.iter().enumerate().skip(index + 1) {
        let skippable = node.effect == NodeEffect::CoverageOnly
            || match node.kind() {
                PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. } => {
                    is_comma_surface(text)
                }
                PlanNodeKind::Layout(_) => true,
                _ => false,
            };
        if !skippable {
            return Some(next);
        }
    }
    None
}

pub fn trace_line(scopes: &[Option<NodeScope>], joins: &[Option<Merged>], index: usize) -> Option<String> {
    let scope = scopes[index].as_ref()?;
    Some(match &joins[index] {
        Some(merged) => {
            let first = scopes[merged.first].as_ref()?;
            format!("#ops {}+{} {} join:{}", first.range, scope.range, notation(&merged.ops), merged.id)
        }
        None => format!("#ops {} {}", scope.range, notation(&scope.ops)),
    })
}

pub fn line_notations(scopes: &[Option<NodeScope>], joins: &[Option<Merged>]) -> Vec<String> {
    let mut consumed = vec![false; scopes.len()];
    for merged in joins.iter().flatten() {
        consumed[merged.first] = true;
    }
    let mut out = Vec::new();
    for (index, scope) in scopes.iter().enumerate() {
        let Some(scope) = scope else { continue };
        if consumed[index] {
            continue;
        }
        let ops = match &joins[index] {
            Some(merged) => &merged.ops,
            None => &scope.ops,
        };
        if !ops.is_empty() {
            out.push(notation(ops));
        }
    }
    out
}
