use crate::semantic_class::{self, SemClass};
use crate::token::{joined_surface, pos};
use crate::ja_form::JaForm;
use super::*;
use crate::transfer::bunsetsu::construction_table::LineWords;
use crate::transfer::bunsetsu::merge_rules::MergeContext;
use crate::transfer::surface_marks::is_opening_quotation;
use jk_trans_rules_ir::generate_schema::CparticleShape;
use crate::transfer::carry_log::{self, CarryStage};

pub(super) struct IndependentCall<'a> {
    tokens: &'a [Token],
    segment: &'a Bunsetsu,
    ctx: &'a NeighborContext<'a>,
    index: &'a mut usize,
    carry: SegmentCarry,
}

struct PickedOrphan {
    orphan: OrphanComma,
    absorbed: usize,
}

impl TransferPlanner<'_> {
    fn absorption_end_accepted(
        &self,
        ctx: &NeighborContext<'_>,
        segment: &Bunsetsu,
        absorbed: usize,
    ) -> bool {
        if absorbed == 0 {
            return true;
        }
        let end = segment.span.end + absorbed;
        let Some(host) = ctx.bunsetsu_cut_at(end) else {
            return true;
        };
        self.line.tokens().get(end..host.span.end).is_some_and(is_droppable_orphan_tail)
    }

    fn slotted_orphan(
        &self,
        document_segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
    ) -> Option<PickedOrphan> {
        let slotted = self.slotted();
        let origins = self.line.origins().over_slotted(slotted);
        let (tokens, segment) = (&slotted.tokens[..], &slotted.segment(document_segment));
        let orphan = orphan_nante_extra(origins, tokens, segment, &ctx.next)
            .or_else(|| orphan_da_to_translation(origins, tokens, segment))
            .or_else(|| orphan_nado_to_translation(origins, tokens, segment, &ctx.next))
            .or_else(|| orphan_to_translation(origins, tokens, segment, ctx.next.kind()))
            .or_else(|| orphan_tteka_translation(origins, tokens, segment))
            .or_else(|| {
                orphan_comma_translation(
                    origins,
                    tokens,
                    segment,
                    ctx.next.kind(),
                    ctx.comma_previous(),
                    ctx.next.follow.orphan_no_follows,
                    ctx.next.quote_verb_in_reach(),
                )
            })
            .or_else(|| orphan_bakari_translation(tokens, segment))
            .or_else(|| orphan_kana_translation(origins, tokens, segment))
            .or_else(|| orphan_darou_widened(tokens, segment).map(OrphanComma::Word))?;
        let absorbed = slotted.real_tokens_in(segment.span.end, orphan.slotted_absorbed());
        if self.absorption_end_accepted(ctx, document_segment, absorbed) {
            return Some(PickedOrphan { orphan, absorbed });
        }
        orphan_quote_before_say(self.line.tokens(), document_segment, &ctx.next)
            .map(|orphan| PickedOrphan { orphan, absorbed: 0 })
    }

    fn slotted_orphan_conjunction(
        &self,
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
    ) -> Option<&'static str> {
        let slotted = self.slotted();
        let origins = self.line.origins().over_slotted(slotted);
        let (tokens, segment) = (&slotted.tokens[..], &slotted.segment(segment));
        let copula_comma_tail = ctx.comma_previous().is_some_and(|before| {
            before.copula_host
                && segment.span.start > 0
                && tokens[segment.span.start - 1].is(pos::COMMA)
                && orphan_bare_tail(tokens, segment, false, true).is_some()
        });
        if copula_comma_tail || orphan_nante_extra(origins, tokens, segment, &ctx.next).is_some() {
            return None;
        }
        orphan_conjunction_translation(tokens, segment, origins)
            .or_else(|| orphan_nante_translation(origins, tokens, segment, ctx.next.kind()))
    }

    pub(super) fn dispatch_independent(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Dispatched {
        let mut call = IndependentCall { tokens, segment, ctx, index, carry: SegmentCarry::NONE };
        let handled = self.independent_stage(&mut call);
        if handled { Dispatched::done(call.carry) } else { Dispatched::declined(call.carry) }
    }

    pub(super) fn try_ne_drop_after_interjection(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::Independent])
            && !segment.content.is_empty()
            && tokens[segment.content.start].is(pos::INTERJECTION)
            && is_ne_class_only_function(tokens, segment)
        {
            let content_tokens = segment.content(tokens);
            let words =
                grammar::nominal_chain::translate_content_words(self.dictionary, content_tokens);
            let chain = NominalChainMatch {
                model_kept_genitive: false,
                spoken_drops_genitive: false,
                effect: grammar::nominal_chain::ChainEffect::Plain,
                words,
                particles: Vec::new(),
                tail: NominalTail::None,
                rule_id: "chain.independent_ne_drop",
            };
            self.note_unknown_words(&chain, segment.span.start);
            self.emit_segment(
                segment,
                index,
                PlanNodeKind::Nominal(chain),
                "chain.independent_ne_drop",
            );
            return true;
        }
        false
    }

    pub(super) fn try_interjection_tte(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::Independent])
            && !segment.content.is_empty()
            && segment.content(tokens).iter().all(|t| t.is(pos::INTERJECTION))
            && !ctx.next.content_first_token.is_some_and(|t| t.lemma.as_ref() == "言う")
            && matches!(
                segment.function(tokens),
                [tte] if tte.surface.as_ref() == "って"
                    && (tte.is(pos::ADVERBIAL_PARTICLE) || tte.is_tsuu_aux())
            )
        {
            let words =
                grammar::nominal_chain::translate_content_words(self.dictionary, segment.content(tokens));
            let chain = NominalChainMatch {
                model_kept_genitive: false,
                spoken_drops_genitive: false,
                effect: grammar::nominal_chain::ChainEffect::Plain,
                words,
                particles: Vec::new(),
                tail: NominalTail::None,
                rule_id: "chain.independent_tte",
            };
            self.note_unknown_words(&chain, segment.content.start);
            self.handle_gap_before(*index);
            self.push_node(
                PlanOrigin::Tokens(segment.content.clone()),
                PlanNodeKind::Nominal(chain),
                "chain.independent_tte",
            );
            let next_is_suru = ctx.next.kind() == Some(BunsetsuKind::Predicate)
                && ctx.next.content_first_token.is_some_and(|t| t.lemma.as_ref() == "為る");
            let kind = if next_is_suru {
                PlanNodeKind::StutterFiller
            } else {
                let text = if ctx.next.next_is_nominal() { "하는" } else { "하고" };
                PlanNodeKind::word(text)
            };
            self.push_node(PlanOrigin::Tokens(segment.function.clone()), kind, "lex.independent_tte");
            self.push_interior_gaps(&segment.span);
            *index = segment.span.end;
            return true;
        }
        false
    }

    pub(super) fn try_shikashinagara(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::Independent])
            && !segment.content.is_empty()
            && matches!(segment.content(tokens), [shikashi] if shikashi.is_lemma(pos::CONJUNCTION, "然し"))
            && matches!(segment.function(tokens), [nagara] if nagara.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら"))
        {
            let words = grammar::nominal_chain::translate_content_words(
                self.dictionary,
                segment.content(tokens),
            );
            let chain = NominalChainMatch {
                model_kept_genitive: false,
                spoken_drops_genitive: false,
                effect: grammar::nominal_chain::ChainEffect::Plain,
                words,
                particles: Vec::new(),
                tail: NominalTail::None,
                rule_id: "chain.shikashinagara",
            };
            self.note_unknown_words(&chain, segment.span.start);
            self.emit_segment(segment, index, PlanNodeKind::Nominal(chain), "chain.shikashinagara");
            return true;
        }
        false
    }

    pub(super) fn try_de_nai_to(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if segment.kind == BunsetsuKind::Independent
            && matches!(&tokens[segment.span.start..segment.span.end], [de] if de.is_lemma(pos::CONJUNCTION, "で"))
            && matches!(
                tokens.get(segment.span.end..segment.span.end + 2),
                Some([nai, to]) if nai.is_nai_adjective()
                    && nai.form.is(JaForm::Terminal)
                    && to.is_enumeration_to()
            )
            && (segment.span.start == 0
                || tokens[segment.span.start - 1].is(pos::SUPPLEMENTARY_SYMBOL)
                    && !matches!(tokens[segment.span.start - 1].surface.as_ref(), ")" | "」" | "』"))
            && !tokens.get(segment.span.end + 2).is_some_and(|after| {
                semantic_class::has_exact_lemma(after, SemClass::IuOmouLemma)
            })
        {
            let span = NormalizedSpan::new(segment.span.start, segment.span.end + 2);
            let rule = ("lex.de_nai_to", NodeTag::Other);
            let kind = PlanNodeKind::word("그렇지 않으면");
            self.emit_span(index, span, kind, rule);
            return true;
        }
        false
    }

    pub(super) fn try_onaji_kurai(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::Independent])
            && matches!(segment.content(tokens), [only] if only.is_lemma(pos::ADNOMINAL, "同じ"))
            && !segment.function.is_empty()
            && let Some(korean) = {
                let function = joined_surface(segment.function(tokens));
                match &*function {
                    "くらいだよ" | "ぐらいだよ" => Some("같은 정도야"),
                    "くらいだ" | "ぐらいだ" => Some("같은 정도다"),
                    "くらいです" | "ぐらいです" | "くらいですよ" | "ぐらいですよ" => {
                        Some("같은 정도예요")
                    }
                    _ => None,
                }
            }
            && ctx.next.is_final_or_symbol()
        {
            self.emit_segment(segment, index, PlanNodeKind::word(korean), "lex.onaji_kurai");
            return true;
        }
        false
    }

    pub(super) fn try_mata_na(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if matches!(segment.kind, BunsetsuKind::Independent | BunsetsuKind::Adverbial)
            && matches!(
                segment.content(tokens),
                [only] if only.is_lemma(pos::CONJUNCTION, "又") || only.is_lemma(pos::ADVERB, "又")
            )
            && matches!(
                segment.function(tokens),
                [na] if na.is_lemma(pos::FINAL_PARTICLE, "な") && !na.has_wave_dash()
            )
            && ctx.next.is_final_or_symbol()
        {
            self.emit_segment(segment, index, PlanNodeKind::word("또 보자"), "lex.mata_na");
            return true;
        }
        false
    }

    pub(super) fn try_de_ne_before_comma(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if segment.kind == BunsetsuKind::Independent
            && matches!(segment.content(tokens), [de] if de.is(pos::CONJUNCTION) && de.surface.as_ref() == "で")
            && matches!(segment.function(tokens), [ne] if ne.is_surface(pos::FINAL_PARTICLE, "ね"))
            && segment.span.start.checked_sub(1).is_none_or(|before| {
                let before = &tokens[before];
                is_punctuation(before) && !is_closing_bracket_punct(&before.surface)
            })
            && tokens
                .get(segment.span.end)
                .is_some_and(|next| next.is(pos::COMMA))
        {
            self.emit_segment(segment, index, PlanNodeKind::word("있잖아"), "lex.orphan_conjunction");
            return true;
        }
        false
    }

    pub(super) fn try_orphan_tteba(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && let Some(korean) = orphan_tteba_translation(tokens, segment)
                .or_else(|| orphan_tte_na_translation(tokens, segment))
        {
            self.emit_segment(segment, index, PlanNodeKind::word(korean), "lex.orphan_tteba");
            return true;
        }
        false
    }

    pub(super) fn try_filler_desu_ne(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        let origins = self.line.origins();
        if segment.kind == BunsetsuKind::Independent
            && let Some(korean) = filler_desu_ne_translation(tokens, segment, origins)
        {
            self.emit_segment(segment, index, PlanNodeKind::word(korean), "lex.filler_desu_ne");
            return true;
        }
        false
    }

    pub(super) fn try_orphan_deshou(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && let Some(korean) = orphan_deshou_translation(tokens, segment)
        {
            self.emit_segment(segment, index, PlanNodeKind::word(korean), "lex.orphan_deshou");
            return true;
        }
        false
    }

    pub(super) fn try_orphan_rashii_word(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && let Some(korean) = orphan_rashii_translation(tokens, segment)
        {
            self.emit_segment(segment, index, PlanNodeKind::word(korean), "lex.orphan_rashii");
            return true;
        }
        false
    }

    pub(super) fn try_orphan_rashiku(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && !self.line.gap_before(segment.span.start)
            && let Some(korean) = orphan_rashiku_translation(tokens, segment)
        {
            self.emit_segment(segment, index, PlanNodeKind::word(korean), "lex.orphan_rashiku");
            return true;
        }
        false
    }

    pub(super) fn try_orphan_conjunction(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && let Some(korean) = self.slotted_orphan_conjunction(segment, ctx)
        {
            self.emit_segment(segment, index, PlanNodeKind::word(korean), "lex.orphan_conjunction");
            if orphan_de_mo_negates_next(tokens, segment) {
                let negation = SegmentCarry::de_mo(Some(DeMoRole::NegativeDescriptive));
                call.carry = call.carry.then(negation);
            }
            return true;
        }
        false
    }

    pub(super) fn try_orphan_rashiku_nai(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if segment.kind == BunsetsuKind::Independent
            && let Some(chain) = grammar::nominal_chain::interpret_orphan_rashiku_nai(
                tokens,
                segment,
                self.dictionary,
                ctx,
            )
        {
            self.emit_nominal(segment, index, chain);
            return true;
        }
        false
    }

    pub(super) fn try_orphan_rashii_chain(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && let Some(chain) =
                grammar::nominal_chain::interpret_orphan_rashii(tokens, segment, ctx.next.quote_next())
        {
            self.emit_nominal(segment, index, chain);
            return true;
        }
        false
    }

    pub(super) fn try_orphan_copula_negative(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        let origins = self.line.origins();
        if is_independent_by(segment, &[SegRule::CopulaAux, SegRule::OrphanFunction])
            && let Some(chain) = grammar::nominal_chain::interpret_orphan_copula_negative(
                origins,
                tokens,
                segment,
                ctx.next.quote_next(),
            )
        {
            self.emit_nominal(segment, index, chain);
            return true;
        }
        false
    }

    pub(super) fn try_independent_head_janai(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::CopulaAux, SegRule::OrphanFunction])
            && let Some(chain) = grammar::nominal_chain::interpret_independent_head_janai(
                tokens,
                segment,
                self.dictionary,
                ctx.next.quote_next(),
            )
        {
            self.emit_nominal(segment, index, chain);
            return true;
        }
        false
    }

    pub(super) fn try_orphan_de_wa_aru(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::CopulaAux, SegRule::OrphanFunction])
            && let Some(chain) =
                grammar::nominal_chain::interpret_orphan_de_wa_aru(tokens, segment, ctx.next.quote_next())
        {
            self.emit_nominal(segment, index, chain);
            return true;
        }
        false
    }

    pub(super) fn try_gapped_conditional(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && self.attach_gapped_conditional_to(tokens, segment)
        {
            *index = segment.span.end;
            return true;
        }
        false
    }

    pub(super) fn try_detached_explanation(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        is_independent_by(segment, &[SegRule::OrphanFunction])
            && self.plan_detached_explanation(tokens, segment, index)
    }

    pub(super) fn try_orphan_comma(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && let Some(picked) = self.slotted_orphan(segment, ctx)
        {
            self.emit_orphan_comma(picked, tokens, segment, index);
            return true;
        }
        false
    }

    fn emit_absorbing(
        &mut self,
        segment: &Bunsetsu,
        absorbed: usize,
        index: &mut usize,
        kind: PlanNodeKind,
        rule: (&'static str, NodeTag),
    ) {
        let span = NormalizedSpan::new(segment.span.start, segment.span.end + absorbed);
        self.emit_span(index, span, kind, rule);
    }

    fn emit_orphan_comma(
        &mut self,
        picked: PickedOrphan,
        tokens: &[Token],
        segment: &Bunsetsu,
        index: &mut usize,
    ) {
        let PickedOrphan { orphan, absorbed } = picked;
        match orphan {
            OrphanComma::WordAbsorbing(korean, _) => {
                let rule = ("lex.orphan_comma", NodeTag::OrphanComma);
                self.emit_absorbing(segment, absorbed, index, PlanNodeKind::word(korean), rule);
            }
            OrphanComma::Word(korean) => {
                let kind = PlanNodeKind::word(korean);
                self.emit_segment_tagged(segment, index, kind, "lex.orphan_comma", NodeTag::OrphanComma);
            }
            OrphanComma::Urge(korean) => {
                let kind = PlanNodeKind::word(korean);
                self.emit_segment_tagged(segment, index, kind, "lex.orphan_comma", NodeTag::Urge);
            }
            OrphanComma::Copula(with_coda, without_coda) => {
                let (with_coda, without_coda) = self.formal_comma_copula(tokens, segment, (with_coda, without_coda));
                let kind = PlanNodeKind::CommaCopula {
                    with_coda,
                    without_coda,
                    plain_forms: None,
                };
                self.emit_segment(segment, index, kind, "lex.orphan_comma_copula");
            }
            OrphanComma::CopulaRegister(with_coda, without_coda, plain) => {
                let kind = PlanNodeKind::CommaCopula {
                    with_coda,
                    without_coda,
                    plain_forms: Some(plain),
                };
                self.emit_segment(segment, index, kind, "lex.orphan_comma_copula");
            }
            OrphanComma::StopCopula(with_coda, without_coda) => {
                let (with_coda, without_coda) = self.formal_comma_copula(tokens, segment, (with_coda, without_coda));
                let kind = PlanNodeKind::StopCopula {
                    with_coda,
                    without_coda,
                };
                self.emit_segment(segment, index, kind, "lex.orphan_stop_copula");
            }
            OrphanComma::Josa(with_coda, without_coda) => {
                let kind = PlanNodeKind::QuotedJosa {
                    with_coda,
                    without_coda,
                };
                self.emit_segment(segment, index, kind, "lex.orphan_josa");
            }
            OrphanComma::JosaAbsorbingIu(with_coda, without_coda) => {
                let kind = PlanNodeKind::QuotedJosa {
                    with_coda,
                    without_coda,
                };
                let rule = ("lex.orphan_josa", NodeTag::Other);
                self.emit_absorbing(segment, absorbed, index, kind, rule);
            }
        }
    }

    pub(super) fn try_hazu_demonstrative(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if segment.kind == BunsetsuKind::Independent
            && ctx.next.next_is_nominal()
            && ctx.next.content_first_token.is_some_and(|t| t.is_lemma(pos::NOUN, "筈"))
            && let [only] = bunsetsu::span_tokens(tokens, &segment.span)
            && only.is(pos::ADNOMINAL)
            && let Some(korean) = match only.surface.as_ref() {
                "そんな" | "その" => Some("그럴"),
                "こんな" => Some("이럴"),
                "あんな" => Some("저럴"),
                "ある" => Some("있을"),
                _ => None,
            }
        {
            self.emit_segment(segment, index, PlanNodeKind::word(korean), "lex.hazu_demonstrative");
            return true;
        }
        false
    }

    pub(super) fn try_stutter_de_desu(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && let Some(korean) = orphan_stutter_de_desu(tokens, segment)
        {
            let kind = PlanNodeKind::word(korean);
            self.emit_segment_tagged(segment, index, kind, "lex.orphan_polite", NodeTag::OrphanPolite);
            return true;
        }
        false
    }

    pub(super) fn try_orphan_polite_tail(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && let Some((korean, placement)) = orphan_polite_tail(self.slotted(), segment)
        {
            let fallback = bunsetsu::span_tokens(tokens, &segment.span)
                .iter()
                .map(|token| if token.surface.as_ref() == "もん" { "것" } else { token.surface.as_ref() })
                .collect::<Vec<_>>()
                .join(" ");
            let kind = PlanNodeKind::PoliteTail { text: korean, placement, fallback };
            self.emit_segment_tagged(segment, index, kind, "lex.orphan_polite", NodeTag::OrphanPolite);
            return true;
        }
        false
    }

    pub(super) fn try_symbol_copula(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        let origins = self.line.origins();
        if is_independent_by(segment, &[SegRule::CopulaAux, SegRule::OrphanFunction])
            && let Some(chain) = grammar::nominal_chain::interpret_symbol_copula(
                origins,
                tokens,
                segment,
                ctx.next.quote_next(),
            )
        {
            let end = segment.span.end;
            let is_de_aru = matches!(
                bunsetsu::span_tokens(tokens, &segment.span),
                [de, aru] if grammar::nominal_chain::is_dearu_pair(de, aru)
            );
            if is_de_aru
                && tokens.get(end).is_some_and(|tame| tame.surface.as_ref() == "ため")
                && !tokens.get(end + 1).is_some_and(|after| after.is(pos::PARTICLE))
            {
                let kind = PlanNodeKind::QuotedJosa {
                    with_coda: "이기 때문에",
                    without_coda: "이기 때문에",
                };
                let span = NormalizedSpan::new(segment.span.start, end + 1);
                let rule = ("lex.symbol_copula_tame", NodeTag::Other);
                self.emit_span(index, span, kind, rule);
                return true;
            }
            self.emit_segment(segment, index, PlanNodeKind::Nominal(chain), "chain.symbol_copula");
            return true;
        }
        false
    }

    pub(super) fn try_closing_bracket_to_iu(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::OrphanFunction])
            && closing_bracket_to_iu_noun(tokens, segment)
        {
            let kind = PlanNodeKind::QuotedJosa { with_coda: "이라는", without_coda: "라는" };
            let span = NormalizedSpan::new(segment.span.start, segment.span.end + 1);
            let rule = ("lex.closing_bracket_to_iu", NodeTag::Other);
            self.emit_span(index, span, kind, rule);
            return true;
        }
        false
    }

    pub(super) fn try_closing_bracket_compound(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let Some((end, kind)) = self.quoted_compound_particle(tokens, segment, ctx) else {
            return false;
        };
        let span = NormalizedSpan::new(segment.span.start, end);
        let rule = ("lex.closing_bracket_compound", NodeTag::Other);
        self.emit_span(call.index, span, kind, rule);
        true
    }

    fn quoted_compound_particle(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
    ) -> Option<(usize, PlanNodeKind)> {
        if !is_independent_by(segment, &[SegRule::OrphanFunction]) {
            return None;
        }
        let [stem] = bunsetsu::span_tokens(tokens, &segment.span) else {
            return None;
        };
        if !stem.is(pos::CASE_PARTICLE) {
            return None;
        }
        let host = bunsetsu::bracketed_host(tokens, segment.span.start)?;
        let at = ctx.segments.iter().position(|other| other.span == segment.span)?;
        let origins = self.line.origins();
        let words = LineWords::of(tokens);
        let context = MergeContext { origins, collocations: self.dictionary, words: &words };
        let end = ctx.segments.get(at + 1)?.span.end;
        let mut segments = ctx.segments.to_vec();
        let particle = &mut segments[at];
        particle.content = NormalizedSpan::new(segment.span.start, segment.span.start);
        particle.function = segment.span.clone();
        let found = bunsetsu::compound_particle_merge_match(tokens, &segments, at, context)?;
        let mut merged = segments.swap_remove(at);
        merged.span = NormalizedSpan::new(segment.span.start, end);
        merged.function = merged.span.clone();
        merged.construction = found.construction;
        let mut after = ctx.next.clone();
        after.lazy = after.lazy.reanchored(at + 1);
        let chain = grammar::nominal_chain::interpret_compound_particle(
            origins,
            tokens,
            &merged,
            self.dictionary,
            after.quote_next(),
        )?;
        if !chain.words.is_empty() || chain.tail != grammar::nominal_chain::NominalTail::None {
            return None;
        }
        let ends_in_clause = host.is(pos::VERB)
            || host.is(pos::ADJECTIVE)
            || host.is(pos::AUX_VERB)
            || host.is(pos::FINAL_PARTICLE)
            || host.is(pos::ADVERBIAL_PARTICLE) && host.surface.as_ref() == "か"
            || host.is_sentence_end_mark();
        let to_shape = match chain.particles.as_slice() {
            [grammar::nominal_chain::ParticleKind::Compound { suffix, .. }]
                if stem.surface.as_ref() == "と" =>
            {
                Some(suffix.shape)
            }
            _ => None,
        };
        if ends_in_clause {
            let reason = PlanNodeKind::QuotedJosa { with_coda: "이라며", without_coda: "라며" };
            return (to_shape == Some(CparticleShape::Te)).then_some((end, reason));
        }
        let reports_speech = match to_shape {
            Some(CparticleShape::Renyo) => true,
            Some(CparticleShape::Te) => opens_quotation_after(tokens, end),
            _ => false,
        };
        (!reports_speech).then_some((end, PlanNodeKind::ClosingBracketParticles(chain.particles)))
    }

    pub(super) fn try_bracket_resemblance(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if !is_independent_by(segment, &[SegRule::OrphanFunction]) {
            return false;
        }
        let (josa, end) = match bracket_resemblance(tokens, segment) {
            Some(BracketResemblance::Like { end }) => ("처럼", end),
            Some(BracketResemblance::Same) => ("", segment.span.end),
            None => return false,
        };
        let kind = PlanNodeKind::QuotedJosa { with_coda: josa, without_coda: josa };
        let span = NormalizedSpan::new(segment.span.start, end);
        self.emit_span(index, span, kind, ("lex.bracket_resemblance", NodeTag::Other));
        true
    }

    pub(super) fn try_closing_bracket_josa(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if enters_closing_bracket_josa(tokens, segment)
            && let Some(josa) = {
                let slotted = self.slotted();
                let origins = self.line.origins().over_slotted(slotted);
                closing_bracket_josa_translation(
                    origins,
                    &slotted.tokens,
                    &slotted.segment(segment),
                    ctx.next.quote_next(),
                )
            }
        {
            let kind = match josa {
                ClosingBracketJosa::Attached(with_coda, without_coda) => {
                    PlanNodeKind::QuotedJosa { with_coda, without_coda }
                }
                ClosingBracketJosa::Particles(mut particles) => {
                    if let Some(role) = ctx.pair.de_mo {
                        let applied = grammar::nominal_chain::apply_de_mo_role_to_particles(
                            tokens,
                            segment,
                            &mut particles,
                            role,
                        );
                        call.carry = call.carry.then(SegmentCarry::de_mo(applied));
                    }
                    PlanNodeKind::ClosingBracketParticles(particles)
                }
            };
            self.emit_segment_tagged(segment, index, kind, "lex.closing_bracket_josa", NodeTag::ClosingBracketJosa);
            return true;
        }
        false
    }

    pub(super) fn try_demonstrative_iu(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::DemonstrativeIu])
            && let Some(korean) = tokens
                .get(segment.content.start)
                .and_then(bunsetsu::demonstrative_iu_korean)
        {
            self.emit_segment(segment, index, PlanNodeKind::word(korean), "lex.demonstrative_iu");
            return true;
        }
        false
    }

    pub(super) fn try_sore_ni_shitemo(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let segment = call.segment;
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::SoreNiShitemo]) {
            self.emit_segment(segment, index, PlanNodeKind::word("그건 그렇고"), "lex.sore_ni_shitemo");
            return true;
        }
        false
    }

    pub(super) fn try_dict_phrase(&mut self, call: &mut IndependentCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if is_independent_by(segment, &[SegRule::DictPhrase]) {
            let content_len = segment.content.end - segment.content.start;
            let found = carry_log::lookup_once(
                CarryStage::DictPhrase,
                segment.accepted.as_ref(),
                self.dictionary,
                content_len,
                || dict_phrase_entry(tokens, segment, self.line.origins(), self.dictionary),
            );
            let Some(entry) = found else {
                return false;
            };
            let korean = entry.korean.to_owned();
            let korean = self.formal_dict_phrase(tokens, segment).map_or(korean, str::to_owned);
            let korean = match korean.strip_suffix('다') {
                Some(stem) if ctx.next.follow.orphan_no_follows && !stem.is_empty() => adnominal_verb_ending(stem),
                _ => korean,
            };
            let kind = PlanNodeKind::word(korean);
            let phrase_order = entry.phrase.then_some(entry.order);
            self.emit_segment_tagged(segment, index, kind, "lex.dict_phrase", NodeTag::DictPhrase(phrase_order));
            return true;
        }
        false
    }
}

fn is_independent_by(segment: &Bunsetsu, rules: &[SegRule]) -> bool {
    segment.kind == BunsetsuKind::Independent && rules.contains(&segment.rule_id)
}

fn opens_quotation_after(tokens: &[Token], end: usize) -> bool {
    tokens
        .iter()
        .skip(end)
        .find(|token| !token.is(pos::COMMA))
        .is_some_and(|token| is_opening_quotation(&token.surface))
}

fn enters_closing_bracket_josa(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    is_independent_by(segment, &[SegRule::OrphanFunction])
        || is_independent_by(segment, &[SegRule::CopulaAux])
            && matches!(after_plain_copula(span), Some([_]))
}

fn adnominal_verb_ending(stem: &str) -> String {
    let stem = match hangul::last_syllable(stem) {
        Some(last) if last.jong == hangul::jong::L => hangul::set_last_jong(stem, 0),
        _ => stem.to_owned(),
    };
    format!("{stem}는")
}
