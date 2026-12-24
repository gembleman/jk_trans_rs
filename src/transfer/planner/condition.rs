use super::*;
use crate::transfer::inflection::Polarity;

impl TransferPlanner<'_> {
    pub(super) fn follows_da_to_condition(&self, tokens: &[Token], segment: &Bunsetsu) -> bool {
        use ir::FrameEnding;
        let mut end = segment.span.start;
        let mut nodes = self.state.nodes.iter().rev();
        let mut node = nodes.next();
        if let Some((PlanOrigin::Tokens(span), PlanNodeKind::Punctuation { .. })) =
            node.map(|node| (&node.origin, node.kind()))
            && span.end == end
            && span.end - span.start == 1
            && tokens[span.start].is(pos::COMMA)
        {
            end = span.start;
            node = nodes.next();
        }
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(chain))) =
            node.map(|node| (&node.origin, node.kind()))
        else {
            return false;
        };
        if span.end != end || end < 2 {
            return false;
        }
        let ends_da_to = is_orphan_da_terminal(&tokens[end - 2])
            && (tokens[end - 1].is_surface(pos::CASE_PARTICLE, "と")
                || tokens[end - 1].is_surface(pos::CONJUNCTIVE_PARTICLE, "と"));
        let condition = |ending: FrameEnding| {
            ir::is_relation(ending, ir::Rel::Condition) || ir::is_relation(ending, ir::Rel::CondDeclarative)
        };
        ends_da_to && chain.tail.inflection().is_some_and(|inflection| condition(inflection.ending))
    }

    pub(super) fn absorb_suru_condition_after_da_to(&mut self, tokens: &[Token], segment: &Bunsetsu) -> bool {
        use ir::FrameEnding;
        use ir::QuoteMood;
        let start = segment.span.start;
        let is_to = |token: &Token| token.is_enumeration_to();
        let follows_da_to = is_orphan_da_terminal(&tokens[start - 2]) && is_to(&tokens[start - 1]);
        let follows_negated_copula_to =
            is_to(&tokens[start - 1]) && self.previous_node_is_negated_copula(tokens, start);
        if !(follows_da_to || follows_negated_copula_to) || self.line.gap_before(start) {
            return false;
        }
        if follows_da_to
            && let [iu, no, ni] = &tokens[start..segment.span.end]
            && iu.is_say_verb()
            && no.surface.as_ref() == "の"
            && ni.surface.as_ref() == "に"
        {
            let Some((PlanOrigin::Tokens(span), kind)) =
                self.state.nodes.last_mut().map(PlanNode::origin_mut_and_kind_mut)
            else {
                return false;
            };
            if span.end == start
                && let PlanNodeKind::Nominal(chain) = kind
                && let grammar::nominal_chain::NominalTail::Copula(inflection) = &mut chain.tail
                && inflection.ending.same_shape(ir::quotative(QuoteMood::Declarative))
            {
                inflection.replace_ending(FrameEnding::THOUGH_EVEN);
                return true;
            }
            return false;
        }
        let ok = match &tokens[start..segment.span.end] {
            [suru, tara] => {
                suru.is_lemma(pos::VERB, "為る")
                    && ((suru.surface.as_ref() == "し" && tara.is_lemma(pos::AUX_VERB, "たら") && tara.surface.as_ref() == "たら")
                        || (suru.surface.as_ref() == "すれ" && tara.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば"))
                        || (suru.surface.as_ref() == "する" && tara.is(pos::PARTICLE) && tara.surface.as_ref() == "と"))
            }
            _ => false,
        };
        if !ok {
            return false;
        }
        let Some((PlanOrigin::Tokens(span), kind)) =
            self.state.nodes.last_mut().map(PlanNode::origin_mut_and_kind_mut)
        else {
            return false;
        };
        if span.end != start {
            return false;
        }
        match kind {
            PlanNodeKind::Nominal(chain) => {
                if let Some(inflection) = chain.tail.inflection_mut()
                    && ir::is_relation(inflection.ending, ir::Rel::Condition)
                {
                    inflection.replace_ending(ir::relation(ir::Rel::CondDeclarative));
                    return true;
                }
                false
            }
            PlanNodeKind::Predicate(chain) => {
                if chain.inflection.ending.same_shape(ir::quotative(QuoteMood::Declarative)) {
                    chain.inflection.replace_ending(ir::relation(ir::Rel::CondDeclarative));
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn previous_node_is_negated_copula(&self, tokens: &[Token], start: usize) -> bool {
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(chain))) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return false;
        };
        span.end == start
            && tokens[start - 2].is_nai_adjective()
            && matches!(
                &chain.tail,
                grammar::nominal_chain::NominalTail::Copula(inflection)
                    if inflection.polarity == Polarity::Negative
            )
    }

    pub(super) fn previous_node_is_nan_tomo(&self, segment: &Bunsetsu) -> bool {
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(chain))) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return false;
        };
        span.end == segment.span.start
            && chain.words.first().is_some_and(|word| word.kind == grammar::nominal_chain::WordKind::NanTomo)
    }

    pub(super) fn merge_person_koto_copula(
        &mut self,
        segment: &Bunsetsu,
        chain: &mut NominalChainMatch,
    ) -> Option<usize> {
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(previous))) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return None;
        };
        if !self.line.adjoins(span, &segment.span)
            || previous.tail != grammar::nominal_chain::NominalTail::None
            || !previous.particles.is_empty()
            || previous.words.is_empty()
        {
            return None;
        }
        let start = span.start;
        let mut merged = previous.clone();
        merged.tail = chain.tail.clone();
        *chain = merged;
        self.state.nodes.pop();
        Some(start)
    }

    pub(super) fn absorb_mono_de_na(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        chain: &grammar::nominal_chain::NominalChainMatch,
    ) -> bool {
        use grammar::nominal_chain::NominalTail;
        let content = segment.content(tokens);
        if !matches!(content, [mono] if mono.is(pos::NOUN) && mono.lemma.as_ref() == "物")
            || !matches!(
                &chain.tail,
                NominalTail::Copula(infl)
                    if infl.ending.same_shape(ir::FrameEnding::TE_NA_CAUSE)
            )
        {
            return false;
        }
        let Some((PlanOrigin::Tokens(span), kind)) =
            self.state.nodes.last_mut().map(PlanNode::origin_mut_and_kind_mut)
        else {
            return false;
        };
        if !self.line.adjoins(span, &segment.span) {
            return false;
        }
        let sequence = ir::relation(ir::Rel::Sequence);
        match kind {
            PlanNodeKind::Predicate(previous)
                if previous.inflection.ending.same_shape(ir::FrameEnding::ADNOMINAL) =>
            {
                previous.inflection.replace_ending(sequence);
                true
            }
            PlanNodeKind::Nominal(previous) => match previous.tail.inflection_mut() {
                Some(infl)
                    if infl.ending.same_shape(ir::FrameEnding::ADNOMINAL) || infl.is_bare_final() =>
                {
                    infl.replace_ending(sequence);
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    pub(super) fn attach_gapped_conditional_to(&mut self, tokens: &[Token], segment: &Bunsetsu) -> bool {
        let start = segment.span.start;
        if start == 0
            || segment.span.end != start + 1
            || !tokens[start].is_surface(pos::CONJUNCTIVE_PARTICLE, "と")
            || !tokens[start - 1].is(pos::VERB)
            || !tokens[start - 1].form.is(JaForm::Terminal)
            || !self.line.gap_before(start)
        {
            return false;
        }
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Word { text, .. })) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return false;
        };
        let Some(stem) = crate::gloss_shape::strip_predicate(text) else {
            return false;
        };
        let Some(last) = stem.chars().last().and_then(crate::hangul::Syllable::from_char) else {
            return false;
        };
        if span.end != start || last.jong == crate::hangul::jong::L {
            return false;
        }
        let stem = stem.to_owned();
        let Some(residual) = self.claim_cut_residual(start) else {
            return false;
        };
        if let Some(PlanNodeKind::Word { text, .. }) =
            self.state.nodes.last_mut().map(PlanNode::kind_mut)
        {
            *text = stem;
        }
        self.push_node(
            PlanOrigin::Residual(residual),
            PlanNodeKind::Layout(String::new()),
            "layout.gap",
        );
        self.push_node(
            PlanOrigin::Tokens(NormalizedSpan::new(start, start + 1)),
            PlanNodeKind::QuotedJosa {
                with_coda: "으면",
                without_coda: "면",
            },
            "lex.gapped_conditional_to",
        );
        true
    }
}
