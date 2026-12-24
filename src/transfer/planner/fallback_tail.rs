use crate::transfer::layers::StemLayers;
use crate::token::pos;
use super::*;
use crate::conjugate::{PredKind, Stem};
use crate::layer::{Layer, TeAuxKind};
use crate::transfer::grammar::predicate_chain::{ArgumentShift, PredicateChainMatch};
use crate::transfer::inflection::{Inflection, Polarity, Tense};
use crate::transfer::ir::{self, FrameEnding, Rel};
use crate::transfer::lexicon::peek_content_word;
use crate::transfer::sentence_idiom::{attachable_previous, occupied_span};
use crate::transfer::table_eval::columns::{EnumAfterIn, TokensWithGapsIn};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, expect_column};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    FALLBACK_TAIL_REF, FallbackTailRow, FallbackTailRowIn,
};
use jk_trans_rules_ir::generate_schema as schema;
use jk_trans_rules_ir::table_ir::fixed::{FallbackTail, Politeness, TailAux};
use jk_trans_rules_ir::table_ref::col;

expect_column!(FallbackTailRow::TAIL: col::PrefixTokens);

const RULE: &str = "chain.fallback_tail";

pub(super) fn named_ending(name: &str, boundary: bool) -> Option<FrameEnding> {
    let relation = |rel: Rel| Some(if boundary { ir::relation_final(rel) } else { ir::relation(rel) });
    match name {
        "declarative" => Some(FrameEnding::DECLARATIVE),
        "propositive" => Some(FrameEnding::PROPOSITIVE),
        "imperative" => Some(FrameEnding::IMPERATIVE),
        "adnominal" => Some(FrameEnding::ADNOMINAL),
        "toka" => Some(ir::TOKA),
        "without_doing" => Some(ir::WITHOUT_DOING),
        "and" => relation(Rel::And),
        "condition" => relation(Rel::Condition),
        "even" => relation(Rel::Even),
        "reason" => relation(Rel::Reason),
        "concessive" => relation(Rel::Concessive),
        "background" => relation(Rel::Background),
        "while" => relation(Rel::While),
        "alternative" => relation(Rel::Alternative),
        "sequence" => relation(Rel::Sequence),
        _ => None,
    }
}

struct TailMatch {
    tail: FallbackTail,
    consumed: usize,
}

impl TransferPlanner<'_> {
    fn tail_boundary(&self, tokens: &[Token], end: usize) -> bool {
        let comma_then_particle = tokens.get(end).is_some_and(|t| t.is(pos::COMMA)) && tokens.get(end + 1).is_some_and(|t| t.is(pos::PARTICLE));
        self.boundary_at(tokens, end) && !self.line.gap_before(end) && !comma_then_particle
    }

    fn closing_at(&self, tokens: &[Token], end: usize) -> schema::Closing {
        if self.tail_boundary(tokens, end) {
            schema::Closing::Boundary
        } else if tokens.get(end).is_some() && self.line.gap_before(end) {
            schema::Closing::Gapped
        } else {
            schema::Closing::Joined
        }
    }

    fn lookup_fallback_tail(&self, tokens: &[Token], index: usize, head: &Token) -> Option<TailMatch> {
        let closing = |consumed: usize| self.closing_at(tokens, index + consumed);
        let input = FallbackTailRowIn {
            tail: TokensWithGapsIn::of(&tokens[index..], self.line.origins(), index),
            head: Some(head),
            closing: EnumAfterIn(&closing),
        };
        match table_eval::select(FALLBACK_TAIL_REF, &input) {
            ShapeLookup::Selected(Chosen { row, consumed }) => {
                Some(TailMatch { tail: row.out(), consumed })
            }
            ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
        }
    }

    pub(super) fn plan_fallback_tail(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let at = self.state.nodes.len() - 1;
        if index == 0 || !self.state.nodes[at].is_unknown_word() {
            return None;
        }
        let previous = attachable_previous(&self.state.nodes, at)?;
        if self.state.nodes[previous].tag() != NodeTag::Word {
            return None;
        }
        let PlanNodeKind::Word { text, .. } = self.state.nodes[previous].kind() else {
            return None;
        };
        let korean = text.trim().to_owned();
        let (head_start, head_end) = occupied_span(&self.state.nodes[previous])?;
        if head_end != index || head_end - head_start != 1 || korean.chars().count() < 2 {
            return None;
        }
        let head = &tokens[head_start];
        let entry = peek_content_word(self.dictionary, head).filter(|entry| entry.korean == korean);
        if !korean.ends_with('다') && !entry.as_ref().is_some_and(|entry| entry.conj.is_finished()) {
            return None;
        }
        let default_kind = if head.is(pos::ADJECTIVE) {
            PredKind::Descriptive
        } else if head.is(pos::VERB) {
            PredKind::Action
        } else {
            return None;
        };
        let TailMatch { tail, consumed } = self.lookup_fallback_tail(tokens, index, head)?;
        let end = index + consumed;
        let boundary = self.tail_boundary(tokens, end);
        let (kind, conj) = match &entry {
            Some(entry) => (entry.kind.unwrap_or(default_kind), entry.conj),
            None => (default_kind, Default::default()),
        };
        let stem = Stem::from_dictionary_form_with(&korean, kind, conj)?;
        let stem = match tail.aux {
            TailAux::Bare => stem,
            TailAux::Completive => Stem::layered(&stem, Layer::te_aux(TeAuxKind::Completive)),
            TailAux::Progressive => Stem::layered_regular(&stem, Layer::progressive()),
        };
        let ending = named_ending(tail.ending.keyword(), boundary).unwrap_or(FrameEnding::DECLARATIVE);
        let mut inflection = Inflection::plain(ending, RULE);
        inflection = inflection.with_tense(Tense::from(tail.tense));
        if tail.polarity == schema::Polarity::Neg {
            inflection = inflection.with_polarity(Polarity::Negative);
        }
        inflection = inflection.with_polite(tail.politeness == Politeness::Polite);
        crate::transfer::inflection::realize(&stem, &inflection, crate::transfer::inflection::Register::Plain)?;
        let chain = PredicateChainMatch { stem, inflection, rule_id: RULE, argument_shift: ArgumentShift::Unchanged, unknown: Vec::new(), read_roles: Vec::new() };
        self.state.nodes.pop();
        let node = &mut self.state.nodes[previous];
        node.origin = PlanOrigin::Tokens(NormalizedSpan::new(head_start, end));
        node.rewrite(PlanNodeKind::Predicate(chain), RULE, NodeTag::ChainPredicate);
        node.effect = NodeEffect::Plain;
        self.state.resolve_unknown_at(index);
        Some(end - index)
    }
}
