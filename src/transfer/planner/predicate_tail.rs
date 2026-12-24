use crate::token::pos;
use super::fallback_tail::named_ending;
use super::*;
use crate::transfer::inflection::{Register, realize};
use crate::transfer::grammar::nominal_chain::{NominalTail, ParticleKind};
use crate::transfer::ir::{self, FrameEnding};
use crate::transfer::sentence_idiom::occupied_span;
use crate::transfer::table_eval::columns::{ChainIn, TokensWithGapsIn};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, expect_column};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    PREDICATE_TAIL_REF, PredicateTailRow, PredicateTailRowIn,
};
use jk_trans_rules_ir::table_ir::fixed::{TailEnding, ThanMode};
use jk_trans_rules_ir::table_ref::col;

expect_column!(PredicateTailRow::TAIL: col::PrefixTokens);

const RULE: &str = "chain.predicate_tail";

struct TailMatch {
    consumed: usize,
    ending: Option<FrameEnding>,
}

fn tail_ending(ending: TailEnding, boundary: bool) -> Option<FrameEnding> {
    match ending {
        TailEnding::NoNi(particle) => Some(ir::no_ni(particle.text())),
        TailEnding::Than(particle, mode) => Some(ir::than(particle.text(), mode == ThanMode::Gi)),
        TailEnding::Nante => Some(FrameEnding::NANTE),
        TailEnding::Relation(name) => named_ending(name.keyword(), boundary),
    }
}

impl TransferPlanner<'_> {
    fn lookup_tail(&self, tokens: &[Token], start: usize, end: usize, index: usize) -> Option<TailMatch> {
        let input = PredicateTailRowIn {
            tail: TokensWithGapsIn::of(&tokens[index..], self.line.origins(), index),
            prev: Some(&tokens[end - 1]),
            chain: ChainIn(&tokens[start..end]),
        };
        match table_eval::select(PREDICATE_TAIL_REF, &input) {
            ShapeLookup::Selected(Chosen { row, consumed }) => {
                let boundary = self.boundary_at(tokens, index + consumed);
                Some(TailMatch { consumed, ending: tail_ending(row.out(), boundary) })
            }
            ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
        }
    }

    pub(super) fn plan_predicate_tail(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let at = self.state.nodes.len().checked_sub(1)?;
        let previous = at.checked_sub(1)?;
        if index == 0 || !self.state.nodes[at].is_unknown_word() || self.line.gap_before(index) {
            return None;
        }
        let (start, end) = occupied_span(&self.state.nodes[previous])?;
        let PlanNodeKind::Predicate(chain) = self.state.nodes[previous].kind() else {
            return None;
        };
        if end != index || self.state.nodes[previous].effect != NodeEffect::Plain || !chain.unknown.is_empty() || chain.inflection.polite {
            return None;
        }
        if !(chain.inflection.is_bare_final() || chain.inflection.is_plain_adnominal()) {
            return None;
        }
        let yori_after_quote_host = tokens.get(index).is_some_and(|t| t.surface.as_ref() == "より")
            && previous.checked_sub(1).is_some_and(|before| {
                matches!(self.state.nodes[before].kind(), PlanNodeKind::Nominal(host) if host.tail == NominalTail::None && matches!(host.particles.as_slice(), [ParticleKind::Comitative | ParticleKind::QuoteTopic | ParticleKind::NanteQuote | ParticleKind::QuoteAdjective]))
            });
        if yori_after_quote_host {
            return None;
        }
        let TailMatch { consumed, ending } = self.lookup_tail(tokens, start, end, index)?;
        let stop = index + consumed;
        let next = tokens.get(stop);
        let after_gap = next.is_some() && self.line.gap_before(stop);
        let comma_particle = next.is_some_and(|t| t.is(pos::COMMA)) && tokens.get(stop + 1).is_some_and(|t| t.is(pos::PARTICLE));
        if after_gap || comma_particle {
            return None;
        }
        let ending = ending?;
        let mut revised = chain.clone();
        revised.inflection.replace_ending(ending);
        realize(&revised.stem, &revised.inflection, Register::Plain)?;
        self.state.nodes[previous].set_kind(PlanNodeKind::Predicate(revised));
        self.cover(at, index, stop, RULE);
        Some(stop - index)
    }
}
