use super::*;

impl TransferPlanner<'_> {
    pub(super) fn apply_hou(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        chain: &mut NominalChainMatch,
        next_is_adjective: bool,
    ) -> Carried<Option<usize>> {
        use grammar::nominal_chain as nominal;
        let nothing = Carried::plain(None);
        if nominal::is_hou_koso_bunsetsu(tokens, segment) {
            return self.merge_hou_koso(tokens, segment, chain);
        }
        if !nominal::is_hou_noun_bunsetsu(tokens, segment) {
            return nothing;
        }
        if nominal::is_person_hou_bunsetsu(tokens, segment)
            && let Some(realized) = self.realize_hou_person(tokens, segment, chain)
        {
            return realized;
        }
        let is_hou = nominal::is_hou_bunsetsu(tokens, segment);
        let is_kata = nominal::is_kata_bunsetsu(tokens, segment);
        let hou_like = is_hou || (next_is_adjective && nominal::is_kata_as_hou_bunsetsu(tokens, segment));
        let hou_carry = if hou_like && nominal::hou_reads_comparison(tokens, segment) {
            SegmentCarry::hou()
        } else {
            SegmentCarry::NONE
        };
        let Some((PlanOrigin::Tokens(span), kind)) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return nothing;
        };
        if !self.line.adjoins(span, &segment.span) {
            return nothing;
        }
        let span = span.clone();
        if nominal::hou_copula_reading(tokens, segment.content.start)
            == Some(nominal::HouCopulaReading::Degree)
        {
            return Self::hou_degree_copula(chain);
        }
        match kind {
            PlanNodeKind::Predicate(previous)
                if is_hou
                    && previous.inflection.is_plain_adnominal()
                    && !tokens[span.end - 1].is_surface(pos::CASE_PARTICLE, "の") =>
            {
                Self::hou_after_predicate(chain, previous.stem.outer_is_honorific_come(), hou_carry)
            }
            PlanNodeKind::Nominal(previous)
                if previous.tail == nominal::NominalTail::None
                    && previous.particles.last() == Some(&nominal::ParticleKind::Genitive) =>
            {
                self.hou_after_genitive_nominal(tokens, segment, chain, &span, hou_carry)
            }
            PlanNodeKind::Word { .. } if span.end - span.start == 1 && (is_hou || is_kata) => {
                self.kata_after_demonstrative(tokens, chain, &span, hou_like, hou_carry)
            }
            _ => nothing,
        }
    }

    fn realize_hou_person(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        chain: &mut NominalChainMatch,
    ) -> Option<Carried<Option<usize>>> {
        use grammar::nominal_chain as nominal;
        let modifier = nominal::hou_person_modifier(tokens, segment.content.start);
        if modifier == nominal::HouPersonModifier::Counted {
            let merged_from = self.merge_counted_hou(tokens, segment, chain)?;
            return Some(Carried::plain(Some(merged_from)));
        }
        if modifier == nominal::HouPersonModifier::HonorificPredicate
            && nominal::hou_modifier_is_person(tokens, segment.content.start)
            && let Some(merged_from) = self.merge_silent_hou(segment, chain)
        {
            return Some(Carried::plain(Some(merged_from)));
        }
        let plural_suffix = nominal::has_hou_plural_suffix(tokens, segment);
        let plural = plural_suffix || modifier == nominal::HouPersonModifier::Collective;
        if plural_suffix {
            chain.words.truncate(1);
        }
        if let Some(word) = chain.words.first_mut() {
            word.set_text(if plural { "분들" } else { "분" });
        }
        if let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(previous))) =
            self.state.nodes.last_mut().map(PlanNode::origin_mut_and_kind_mut)
            && self.line.adjoins(span, &segment.span)
            && previous.tail == nominal::NominalTail::None
            && previous.particles.last() == Some(&nominal::ParticleKind::Genitive)
        {
            previous.particles.pop();
        }
        let merged_from = self.join_person_demonstrative(tokens, segment, chain, plural);
        Some(Carried::plain(merged_from))
    }

    fn join_person_demonstrative(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        chain: &mut NominalChainMatch,
        plural: bool,
    ) -> Option<usize> {
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Word { .. })) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return None;
        };
        if !self.line.adjoins(span, &segment.span)
            || span.end - span.start != 1
            || !tokens[span.start].is(pos::ADNOMINAL)
        {
            return None;
        }
        let span = span.clone();
        self.join_kata_demonstrative(tokens, chain, &span, if plural { "들" } else { "" })
    }

    fn join_kata_demonstrative(
        &mut self,
        tokens: &[Token],
        chain: &mut NominalChainMatch,
        span: &NormalizedSpan,
        plural_ending: &str,
    ) -> Option<usize> {
        use grammar::nominal_chain as nominal;
        let joined = nominal::demonstrative_kata_words(tokens[span.start].surface.as_ref())?;
        chain.words = vec![nominal::NominalWord::plain(
            format!("{joined}{plural_ending}"),
            "lex.kata_demonstrative",
        )];
        self.state.nodes.pop();
        Some(span.start)
    }

    fn merge_silent_hou(
        &mut self,
        segment: &Bunsetsu,
        chain: &mut NominalChainMatch,
    ) -> Option<usize> {
        use grammar::nominal_chain as nominal;
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(previous))) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return None;
        };
        if !self.line.adjoins(span, &segment.span)
            || previous.tail != nominal::NominalTail::None
            || previous.particles != [nominal::ParticleKind::Genitive]
        {
            return None;
        }
        let start = span.start;
        chain.words.clear();
        *chain = Self::merge_hou_into_previous(previous, chain);
        self.state.nodes.pop();
        Some(start)
    }

    fn merge_counted_hou(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        chain: &mut NominalChainMatch,
    ) -> Option<usize> {
        use grammar::nominal_chain as nominal;
        let hou = segment.content.start;
        let unit = hou.checked_sub(2)?;
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(previous))) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return None;
        };
        if !self.line.adjoins(span, &segment.span)
            || previous.tail != nominal::NominalTail::None
            || previous.particles != [nominal::ParticleKind::Genitive]
        {
            return None;
        }
        let start = span.start;
        let text =
            nominal::hou_counted_numeral(self.dictionary, tokens, start, unit, &tokens[hou])?;
        let mut counted_previous = previous.clone();
        if nominal::has_hou_plural_suffix(tokens, segment) {
            chain.words.clear();
            counted_previous.words.last_mut()?.set_text(format!("{text}들"));
        } else {
            counted_previous.words.last_mut()?.set_text(text);
        }
        *chain = Self::merge_hou_into_previous(&counted_previous, chain);
        self.state.nodes.pop();
        Some(start)
    }

    fn merge_hou_koso(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        chain: &mut NominalChainMatch,
    ) -> Carried<Option<usize>> {
        use grammar::nominal_chain as nominal;
        let nothing = Carried::plain(None);
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(previous))) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return nothing;
        };
        if !self.line.adjoins(span, &segment.span)
            || span.end - span.start < 2
            || previous.tail != nominal::NominalTail::None
            || !(previous.particles.is_empty()
                || previous.particles == [nominal::ParticleKind::Genitive])
            || !tokens[span.end - 1].is_surface(pos::CASE_PARTICLE, "の")
            || !nominal::koso_hou_person(&tokens[span.start..span.end - 1])
        {
            return nothing;
        }
        let span = span.clone();
        let mut merged = previous.clone();
        merged.particles = chain.particles.clone();
        if span.end - span.start == 2
            && nominal::is_first_person_token(&tokens[span.start])
            && let Some(word) = merged.words.last_mut()
        {
            word.korean = crate::transfer::humble_pronoun::humble_korean(&tokens[span.start], "나")
                .unwrap_or("나")
                .to_string();
        }
        *chain = merged;
        self.state.nodes.pop();
        Carried::plain(Some(span.start))
    }

    fn hou_after_predicate(
        chain: &mut NominalChainMatch,
        previous_is_honorific_come: bool,
        carry: SegmentCarry,
    ) -> Carried<Option<usize>> {
        let nothing = Carried::plain(None);
        if previous_is_honorific_come {
            let Some(word) = chain.words.first_mut() else {
                return nothing;
            };
            word.set_text("분");
            return nothing;
        }
        let contracts = chain.particles.first() != Some(&grammar::nominal_chain::ParticleKind::Additive);
        let Some(word) = chain.words.first_mut() else {
            return nothing;
        };
        word.set_text(if contracts { "거" } else { "것" });
        Carried::with(None, carry)
    }

    fn hou_degree_copula(chain: &mut NominalChainMatch) -> Carried<Option<usize>> {
        if let Some(word) = chain.words.first_mut() {
            word.set_text("편");
        }
        Carried::plain(None)
    }

    fn hou_after_genitive_nominal(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        chain: &mut NominalChainMatch,
        span: &NormalizedSpan,
        carry: SegmentCarry,
    ) -> Carried<Option<usize>> {
        use grammar::nominal_chain as nominal;
        let Some(PlanNodeKind::Nominal(previous)) = self.state.nodes.last().map(PlanNode::kind)
        else {
            return Carried::plain(None);
        };
        if previous.particles.len() == 1
            && previous
                .words
                .last()
                .is_some_and(|word| crate::gloss_shape::ends_direction(&word.korean))
        {
            *chain = Self::merge_hou_into_previous(previous, chain);
            self.state.nodes.pop();
            return Carried::with(Some(span.start), carry);
        }
        if nominal::is_comparative_hou(tokens, segment, &tokens[span.start..span.end]) {
            *chain = Self::merge_hou_into_previous(previous, chain);
            self.state.nodes.pop();
            return Carried::with(Some(span.start), carry);
        }
        self.drop_genitive_before_hou(tokens, segment, span);
        Carried::with(None, carry)
    }

    fn merge_hou_into_previous(
        previous: &NominalChainMatch,
        function: &NominalChainMatch,
    ) -> NominalChainMatch {
        let mut merged = previous.clone();
        merged.words.extend(function.words.iter().filter(|word| word.korean != "쪽").cloned());
        merged.particles = function.particles.clone();
        merged.tail = function.tail.clone();
        merged.effect = function.effect;
        merged.rule_id = function.rule_id;
        merged
    }

    fn drop_genitive_before_hou(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        span: &NormalizedSpan,
    ) {
        use grammar::nominal_chain as nominal;
        let keeps = span
            .end
            .checked_sub(2)
            .and_then(|index| tokens.get(index))
            .is_some_and(|modifier| {
                let kept = if nominal::is_hou_bunsetsu(tokens, segment) {
                    nominal::is_personal(modifier)
                } else {
                    !nominal::is_place_pronoun(modifier)
                };
                let plural_person = modifier.is_first_person_plural_lemma();
                modifier.is(pos::PRONOUN) && !plural_person && kept
            });
        if !keeps
            && let Some(PlanNodeKind::Nominal(previous)) =
                self.state.nodes.last_mut().map(PlanNode::kind_mut)
        {
            previous.particles.pop();
        }
    }

    fn kata_after_demonstrative(
        &mut self,
        tokens: &[Token],
        chain: &mut NominalChainMatch,
        span: &NormalizedSpan,
        hou_like: bool,
        hou_carry: SegmentCarry,
    ) -> Carried<Option<usize>> {
        let nothing = Carried::plain(None);
        let demonstrative = &tokens[span.start];
        if !demonstrative.is(pos::ADNOMINAL) {
            return nothing;
        }
        if hou_like {
            let Some(word) = chain.words.first_mut() else {
                return nothing;
            };
            word.set_text("편");
            return Carried::with(None, hou_carry);
        }
        Carried::plain(self.join_kata_demonstrative(tokens, chain, span, ""))
    }

    pub(super) fn take_sou_before(&mut self, tokens: &[Token], segment: &Bunsetsu) -> Option<usize> {
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(_))) =
            self.state.nodes.last().map(|node| (&node.origin, node.kind()))
        else {
            return None;
        };
        if !self.line.adjoins(span, &segment.span)
            || span.end - span.start != 1
            || tokens[span.start].surface.as_ref() != "そう"
        {
            return None;
        }
        let start = span.start;
        self.state.nodes.pop();
        Some(start)
    }
}
