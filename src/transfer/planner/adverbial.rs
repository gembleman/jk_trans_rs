use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use super::*;
use crate::transfer::spoken_gloss::WordSite;
fn is_adverb_tte(tokens: &[Token], segment: &Bunsetsu, ctx: &NeighborContext<'_>) -> bool {
    segment.kind == BunsetsuKind::Adverbial
        && !segment.content.is_empty()
        && segment.function.end == segment.span.end
        && segment.function.end - segment.function.start == 1
        && segment.content(tokens).iter().all(|t| t.is(pos::ADVERB))
        && !ctx.next.content_first_token.is_some_and(|t| t.lemma.as_ref() == "言う")
        && matches!(
            segment.function(tokens),
            [tte] if semantic_class::has_sym(tte.surface.sym(), SemClass::TeVariantSurface)
                && tte.is_lemma(pos::ADVERBIAL_PARTICLE, "って")
        )
}

impl TransferPlanner<'_> {
    fn dispatch_adverbial_tte(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Dispatched {
        let mut trimmed = segment.clone();
        trimmed.span = NormalizedSpan::new(segment.span.start, segment.function.start);
        trimmed.function = NormalizedSpan::new(segment.function.start, segment.function.start);
        trimmed.drop_merged_pieces();
        let keeps_compound_gloss = segment.rule_id == SegRule::DictCompound;
        if keeps_compound_gloss {
            trimmed.kind = BunsetsuKind::Nominal;
            trimmed.content_kind = BunsetsuKind::Nominal;
        }
        let trimmed_carry = self.dispatch_bunsetsu(tokens, &trimmed, ctx, index);
        self.handle_gap_before(segment.function.start);
        let quoted = ctx.next.content_first_token.is_some_and(|t| {
            semantic_class::has_text(t.lemma.text(), SemClass::QuoteVerbCore)
        });
        let kind = if ctx.next.next_is_nominal() {
            PlanNodeKind::word("하는")
        } else if quoted {
            PlanNodeKind::word("하고")
        } else {
            PlanNodeKind::StutterFiller
        };
        self.push_node(PlanOrigin::Tokens(segment.function.clone()), kind, "lex.adverbial_tte");
        *index = segment.span.end;
        Dispatched::done(trimmed_carry)
    }

    fn dispatch_fixed_adverbial(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Option<Dispatched> {
        if ctx.pair.nyan_tail() {
            self.record_attempt(CENSUS_ADVERBIAL, segment, true);
            let kind = PlanNodeKind::QuotedJosa { with_coda: "냥", without_coda: "냥" };
            self.emit_segment(segment, index, kind, "lex.nyan_tail");
            return Some(Dispatched::DONE);
        }
        if let Some(needs_copula) = ctx.pair.nyan_noun() {
            self.record_attempt(CENSUS_ADVERBIAL, segment, true);
            let kind = if needs_copula {
                PlanNodeKind::QuotedJosa { with_coda: "이다냥", without_coda: "다냥" }
            } else {
                PlanNodeKind::QuotedJosa { with_coda: "냥", without_coda: "냥" }
            };
            self.emit_segment(segment, index, kind, "lex.nyan_noun");
            return Some(Dispatched::DONE);
        }
        if ctx.pair.de_mo == Some(DeMoRole::NegativeDescriptive)
            && let Some(chain) =
                grammar::nominal_chain::demonstrative_de_mo_negative(tokens, segment)
        {
            self.record_attempt(CENSUS_ADVERBIAL, segment, true);
            self.emit_adverbial(segment, index, chain);
            return Some(Dispatched::done(SegmentCarry::de_mo(ctx.pair.de_mo)));
        }
        if let Some(role) = ctx.pair.dou_ka_suru {
            self.record_attempt(CENSUS_ADVERBIAL, segment, true);
            let mut chain = grammar::nominal_chain::NominalChainMatch::fixed(
                "무슨 일",
                "lex.dou_ka_suru",
            );
            if role == grammar::nominal_chain::DouKaSuruRole::Strange {
                chain.words.clear();
            }
            self.emit_adverbial(segment, index, chain);
            return Some(Dispatched::DONE);
        }
        if let Some(text) = grammar::nominal_chain::comparative_much_adverb_text(tokens, segment)
            .or_else(|| grammar::nominal_chain::ikura_adverb_text(tokens, segment))
            .or_else(|| grammar::nominal_chain::dou_ka_adverb_text(tokens, segment))
            .or_else(|| grammar::nominal_chain::dou_kana_question_text(self.line.origins(), tokens, segment))
        {
            self.record_attempt(CENSUS_ADVERBIAL, segment, true);
            let chain = grammar::nominal_chain::NominalChainMatch::fixed(text, "lex.ikura");
            self.emit_adverbial(segment, index, chain);
            return Some(Dispatched::DONE);
        }
        if ctx.next.follow.orphan_no_follows && segment.function.is_empty() {
            self.record_attempt(CENSUS_ADVERBIAL, segment, true);
            let chain = grammar::nominal_chain::NominalChainMatch::fixed("그런","lex.sou_orphan_no");
            self.emit_adverbial(segment, index, chain);
            return Some(Dispatched::DONE);
        }
        None
    }

    fn dispatch_adverbial_chain(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Dispatched {
        self.clear_fail_reason();
        let dictionary = self.dictionary;
        let origins = self.line.origins();
        let demonstrative_delegate = || {
            grammar::nominal_chain::interpret_demonstrative_adverb_delegate(
                tokens, segment, dictionary, ctx,
            )
        };
        let site = WordSite::of_bunsetsu(self.line.register(), tokens, segment, origins);
        let chain = interpret_adverbial_chain(
            origins,
            tokens,
            segment,
            dictionary,
            ctx.next.clone(),
            site,
            demonstrative_delegate,
        );
        if let Some(mut chain) = chain {
            self.record_attempt(CENSUS_ADVERBIAL, segment, true);
            let carry = ctx.pair.de_mo.map_or(SegmentCarry::NONE, |role| {
                let applied =
                    grammar::nominal_chain::apply_de_mo_role(tokens, segment, &mut chain, role);
                SegmentCarry::de_mo(applied)
            });
            let carry = if chain.effect == grammar::nominal_chain::ChainEffect::ContrastToNegation {
                carry.then(SegmentCarry::contrast_focus())
            } else {
                carry
            };
            self.note_unknown_words(&chain, segment.span.start);
            self.emit_adverbial(segment, index, chain);
            return Dispatched::done(carry);
        }
        self.note_fail_reason(segment);
        Dispatched::DECLINED
    }

    pub(super) fn dispatch_adverbial(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Dispatched {
        if is_adverb_tte(tokens, segment, ctx) {
            return self.dispatch_adverbial_tte(tokens, segment, ctx, index);
        }
        if segment.kind != BunsetsuKind::Adverbial {
            return Dispatched::DECLINED;
        }
        self.record_attempt(CENSUS_ADVERBIAL, segment, false);
        if let Some(dispatched) = self.dispatch_fixed_adverbial(tokens, segment, ctx, index) {
            return dispatched;
        }
        self.dispatch_adverbial_chain(tokens, segment, ctx, index)
    }
}
