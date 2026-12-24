use crate::token::pos;
use super::*;

pub(super) struct FixedPhraseCall<'a> {
    pub(super) tokens: &'a [Token],
    pub(super) segment: &'a Bunsetsu,
    pub(super) ctx: &'a NeighborContext<'a>,
    pub(super) index: &'a mut usize,
}

impl TransferPlanner<'_> {
    pub(super) fn dispatch_fixed_phrase(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> bool {
        let mut call = FixedPhraseCall { tokens, segment, ctx, index };
        if self.fixed_phrase_stage(&mut call) {
            return true;
        }
        self.drop_sa_filler_after_word(&mut call)
    }

    fn drop_sa_filler_after_word(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        if is_sa_filler_after_word(tokens, segment) {
            self.drop_interjection_sa(segment.span.clone(), &mut *call.index);
            return true;
        }
        false
    }

    pub(super) fn try_nante_koto_nai(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if segment.kind == BunsetsuKind::Nominal
            && *index > 0
            && let Some((consumed, korean)) = nante_koto_nai(tokens, *index)
            && {
                let slotted = self.slotted();
                nante_before_koto(&slotted.tokens, slotted.position(*index)).is_some()
            }
            && self.line.run_is_joined(*index..*index + consumed)
        {
            let span = NormalizedSpan::new(*index, *index + consumed);
            let rule = ("lex.nante_koto_nai", NodeTag::Other);
            self.emit_span(index, span, PlanNodeKind::word(korean), rule);
            return true;
        }
        false
    }

    pub(super) fn try_doushita(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let tokens = call.tokens;
        let index = &mut *call.index;
        if let Some((korean, consumed)) = doushita_phrase(tokens, *index) {
            let span = NormalizedSpan::new(*index, *index + consumed);
            let rule = ("lex.doushita", NodeTag::Other);
            self.emit_span(index, span, PlanNodeKind::word(korean), rule);
            return true;
        }
        false
    }

    pub(super) fn try_da_to_condition(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let tokens = call.tokens;
        let index = &mut *call.index;
        if let Some((korean, consumed)) = da_to_condition_phrase(tokens, *index)
            && self.line.run_is_joined(*index..*index + consumed)
        {
            let span = NormalizedSpan::new(*index, *index + consumed);
            let rule = ("lex.da_to_condition", NodeTag::Other);
            self.emit_span(index, span, PlanNodeKind::word(korean), rule);
            return true;
        }
        false
    }

    pub(super) fn try_da_to_suru_absorbed(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if segment.kind == BunsetsuKind::Predicate
            && segment.span.start >= 2
            && self.absorb_suru_condition_after_da_to(tokens, segment)
        {
            self.handle_gap_before(*index);
            self.push_node(
                PlanOrigin::Tokens(segment.span.clone()),
                PlanNodeKind::StutterFiller,
                "lex.da_to_suru_absorbed",
            );
            *index = segment.span.end;
            return true;
        }
        false
    }

    pub(super) fn try_korean_surname(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if let Some((korean, end, joins)) =
            korean_surname_translation(tokens, segment, self.line.origins())
        {
            self.handle_gap_before(*index);
            let (rule_id, effect) = if joins {
                (RULE_KOREAN_SURNAME_JOIN, NodeEffect::JoinNext)
            } else {
                ("lex.korean_surname", NodeEffect::Plain)
            };
            self.push_node_with(
                PlanOrigin::Tokens(NormalizedSpan::new(segment.span.start, end)),
                PlanNodeKind::word(korean),
                rule_id,
                effect,
            );
            *index = end;
            return true;
        }
        false
    }

    pub(super) fn try_interjection_to(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        let origins = self.line.origins();
        if let Some((korean, end)) = interjection_to_translation(origins, tokens, segment) {
            let span = NormalizedSpan::new(segment.span.start, end);
            let rule = ("lex.interjection_to", NodeTag::Other);
            self.emit_span(index, span, PlanNodeKind::word(korean), rule);
            return true;
        }
        false
    }

    pub(super) fn try_same_noun_de(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if let Some(end) = same_noun_de_end(tokens, segment)
            && let Some(noun) = grammar::nominal_chain::join_nominal_words(
                &grammar::nominal_chain::translate_content_words(
                    self.dictionary,
                    segment.content(tokens),
                ),
            )
        {
            let noun = match noun.as_str() {
                "이것" => "이거".to_string(),
                "그것" => "그거".to_string(),
                "저것" => "저거".to_string(),
                _ => noun,
            };
            let kind_index = if segment.kind == BunsetsuKind::Nominal {
                CENSUS_NOMINAL
            } else {
                CENSUS_PREDICATE
            };
            self.record_attempt(kind_index, segment, segment.merged_from.is_some());
            self.handle_gap_before(*index);
            let kind = PlanNodeKind::word(format!("{noun}대로"));
            let origin = PlanOrigin::Tokens(NormalizedSpan::new(segment.span.start, end));
            self.push_node(origin, kind, "lex.same_noun_de");
            *index = end;
            self.consume_through(tokens, &segment.span, index);
            return true;
        }
        false
    }

    pub(super) fn try_nominal_tsuu_no_topic(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if segment.kind == BunsetsuKind::Nominal
            && ctx.next.is_comma()
            && !segment.content.is_empty()
            && segment.content(tokens).iter().all(|t| t.is(pos::NOUN) || t.is(pos::PRONOUN))
            && matches!(
                segment.function(tokens),
                [tsuu, no] if grammar::predicate_chain::is_tsuu_rentai(tsuu)
                    && no.is_surface(pos::FINAL_PARTICLE, "の")
            )
            && let Some(noun) = grammar::nominal_chain::join_nominal_words(
                &grammar::nominal_chain::translate_content_words(self.dictionary, segment.content(tokens)),
            )
        {
            self.record_attempt(CENSUS_NOMINAL, segment, true);
            let kind = PlanNodeKind::word(format!("{noun} 말이야"));
            self.emit_segment(segment, index, kind, "lex.nominal_tsuu_no_topic");
            return true;
        }
        false
    }

    pub(super) fn try_interjection_tte_quote(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if matches!(segment.kind, BunsetsuKind::Independent | BunsetsuKind::Nominal)
            && let [word] = segment.content(tokens)
            && (word.is(pos::INTERJECTION) || word.is_lemma(pos::NOUN, "御免"))
            && let [tte] = segment.function(tokens)
            && tte.surface.as_ref() == "って"
            && (tte.is_tte_quote())
            && (ctx.next.quote.licenses_tte_quote()
                || (ctx.next.kind() == Some(BunsetsuKind::Predicate)
                    && ctx.next.content_first_token.is_some_and(grammar::predicate_chain::tte_only_quote_verb))
                || ctx.next.is_comma()
                || ctx.next.is_final_or_symbol())
        {
            let fixed = match word.lemma.as_ref() {
                "有り難う" => Some("고맙다고"),
                "御免" => Some("미안하다고"),
                _ => None,
            };
            if let Some(text) = fixed {
                if segment.kind == BunsetsuKind::Nominal {
                    self.record_attempt(CENSUS_NOMINAL, segment, true);
                }
                self.emit_segment(
                    segment,
                    index,
                    PlanNodeKind::word(text),
                    "lex.interjection_quote",
                );
                return true;
            }
            if segment.kind == BunsetsuKind::Independent
                && (ctx.next.quote.licenses_tte_quote()
                    || (ctx.next.kind() == Some(BunsetsuKind::Predicate)
                        && ctx.next.content_first_token.is_some_and(grammar::predicate_chain::tte_only_quote_verb)))
            {
                let start = segment.span.start;
                *index += self.consume(tokens, start);
                self.handle_gap_before(start + 1);
                let kind = PlanNodeKind::QuotedJosa { with_coda: "이라고", without_coda: "라고" };
                let span = NormalizedSpan::new(start + 1, segment.span.end);
                self.push_node(PlanOrigin::Tokens(span), kind, "lex.interjection_quote");
                *index = segment.span.end;
                return true;
            }
        }
        false
    }
}
