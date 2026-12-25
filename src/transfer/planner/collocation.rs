use super::*;
use crate::conjugate::ConjOverride;
use crate::noun_class::NounClass;

impl TransferPlanner<'_> {
    pub(super) fn collocation_for(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
    ) -> Option<CollocationFound> {
        let verb = collocation_verb(tokens, segment)?;
        if !(verb.is(pos::VERB) || verb.is(pos::ADJECTIVE))
            || self.line.gap_before(segment.span.start)
            || takes_mimetic_predicate(tokens, segment, verb)
        {
            return None;
        }
        let adverb_nodes = self.trailing_adverb_nodes(tokens, segment.span.start, 0);
        let splittable = ctx.suru_passive.is_none();
        (0..=adverb_nodes)
            .find_map(|skipped| {
                let site = CollocationSite { skipped, splittable, over_agent: false };
                self.collocation_across(tokens, segment, verb, site)
            })
            .or_else(|| {
                let skipped = self.nodes_up_to_agent_subject(tokens, adverb_nodes)?;
                let site = CollocationSite { skipped, splittable, over_agent: true };
                self.collocation_across(tokens, segment, verb, site)
            })
            .or_else(|| self.collocation_by_dependent_class(tokens, segment, verb, ctx))
            .or_else(|| self.collocation_over_modified_noun(tokens, segment, verb, ctx))
    }

    fn collocation_over_modified_noun(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        verb: &Token,
        ctx: &NeighborContext<'_>,
    ) -> Option<CollocationFound> {
        let noun_start = segment.span.end;
        let attributive = tokens[..noun_start].last()?.form.is(JaForm::Adnominal);
        let function = segment.function(tokens);
        if !attributive
            || !tokens.get(noun_start)?.is(pos::NOUN_COMMON)
            || self.line.gap_before(noun_start)
            || ctx.suru_passive.is_some()
            || collocation_voice_of(function).is_some()
            || self.object_among_dependents(ctx)
        {
            return None;
        }
        let noun_end = (noun_start + 1..tokens.len())
            .find(|&index| {
                let token = &tokens[index];
                !(token.is(pos::NOUN_COMMON) || token.is(pos::SUFFIX_NOMINAL))
                    || self.line.gap_before(index)
            })
            .unwrap_or(tokens.len());
        let noun_tokens = &tokens[noun_start..noun_end];
        let head = noun_tokens.last()?;
        if head.is(pos::ADVERBIAL_CAPABLE)
            || semantic_class::has_sym(head.lemma.sym(), SemClass::FormalNounLemma)
            || grammar::predicate_chain::heads_content_clause(head)
            || [NounClass::Person, NounClass::Time, NounClass::Ability]
                .into_iter()
                .any(|class| collocation_noun_is(noun_tokens, class))
        {
            return None;
        }
        let CollocationLookup { hit, row_key, reading, .. } = self
            .collocation_hit_after_adverbial_nouns(
                noun_tokens,
                "を",
                verb,
                None,
                CollocationRetry::NONE.with_facts(predicate_facts(tokens, segment)),
                CollocationKeys::WordsOnly,
            )?;
        let noun_gloss = [head.surface.as_ref(), head.lemma.as_ref()]
            .into_iter()
            .find_map(|key| self.dictionary.lookup(key, &head.pos))?
            .korean;
        let takes_the_noun = hit.parts().head.is_some_and(|phrase| {
            phrase.text == phrase.lead
                && !phrase.noun.contains(' ')
                && noun_gloss.ends_with(phrase.noun)
                && (phrase.particle.is_object()
                    || matches!(phrase.particle, LeadParticle::Ni | LeadParticle::Ege))
        });
        if !takes_the_noun {
            return None;
        }
        let noun = CollocationNoun::Kept;
        let trace_line = self
            .options
            .trace
            .then(|| collocation_trace_line(&row_key, &hit, <&str>::from(&noun)));
        let found = (hit, row_key, reading);
        let phrase_head = PhraseHead::PredicateOnly;
        let (_, stem, passive) =
            self.collocation_stem(tokens, segment, noun_start, found, phrase_head, "")?;
        Some((noun, stem, passive, trace_line, reading))
    }

    pub(super) fn object_among_dependents(&self, ctx: &NeighborContext<'_>) -> bool {
        ctx.prev.lazy.dependent_spans().iter().any(|dependent| {
            self.state.nodes.iter().any(|node| match (&node.origin, node.kind()) {
                (PlanOrigin::Tokens(span), PlanNodeKind::Nominal(nominal)) => {
                    span == dependent
                        && nominal.particles.contains(&grammar::nominal_chain::ParticleKind::Object)
                }
                _ => false,
            })
        })
    }

    fn collocation_by_dependent_class(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        verb: &Token,
        ctx: &NeighborContext<'_>,
    ) -> Option<CollocationFound> {
        let dependents: Vec<(&NormalizedSpan, &grammar::nominal_chain::NominalChainMatch)> = ctx
            .prev
            .lazy
            .dependent_spans()
            .iter()
            .filter_map(|dependent| {
                self.state.nodes.iter().find_map(|node| match (&node.origin, node.kind()) {
                    (PlanOrigin::Tokens(span), PlanNodeKind::Nominal(nominal))
                        if span == dependent && !nominal.is_collocation_object() =>
                    {
                        Some((span, nominal))
                    }
                    _ => None,
                })
            })
            .collect();
        let has_object_argument = dependents.iter().any(|(_, nominal)| {
            nominal.particles.contains(&grammar::nominal_chain::ParticleKind::Object)
        });
        let voice = collocation_voice_of(segment.function(tokens));
        let mut nearer_particles = Vec::new();
        dependents.iter().find_map(|&(span, nominal)| {
            let CollocationArgument { particle, noun_tokens, focus, .. } =
                collocation_argument(&tokens[span.start..span.end], verb)?;
            let between = tokens.get(span.end..segment.span.start).unwrap_or_default();
            let described = describes_noun(segment.function(tokens), &tokens[..span.start])
                && !between.iter().any(|t| t.is(pos::VERB) || t.is(pos::ADJECTIVE));
            if (particle == BARE_NOUN && !described)
                || noun_tokens.is_empty()
                || nearer_particles.contains(&particle)
            {
                return None;
            }
            if !is_adjunct_dependent(noun_tokens) {
                nearer_particles.push(particle);
            }
            let facts = collocation_facts(tokens, segment, span.start);
            if has_object_argument && !described {
                return None;
            }
            let retry = collocation_retry_particles(
                particle,
                verb,
                noun_tokens,
                nominal.particles == [grammar::nominal_chain::ParticleKind::Object],
                matches!(voice, Some(CollocationVoice::Passive)),
                false,
            );
            let described_row = described
                && self
                    .collocation_hit_after_adverbial_nouns(
                        noun_tokens,
                        particle,
                        verb,
                        None,
                        retry.with_facts(CollocCondSet::NONE),
                        CollocationKeys::WordsThenClass,
                    )
                    .is_none();
            let keys = match (described_row, has_object_argument) {
                (true, _) => CollocationKeys::WordsThenClass,
                (false, false) => CollocationKeys::ClassOnly,
                (false, true) => return None,
            };
            let retry = retry.with_facts(facts).with_focus(focus);
            let CollocationLookup { hit, row_key, reading, remarked_head, by_class, .. } = self
                .collocation_hit_after_adverbial_nouns(
                    noun_tokens, particle, verb, None, retry, keys,
                )?;
            let (noun, phrase_head) = if by_class {
                if has_object_argument {
                    return None;
                }
                let whole = PhraseHead::Whole { remarked: None, adverbs: "" };
                (CollocationNoun::Kept, whole)
            } else {
                let marked = remarked_head.is_some();
                let object = hit.parts().head.and_then(|head| head.object())?;
                let split = SplitNoun::of(object, &hit, nominal, span.start, &row_key, marked)?
                    .with_focus(focus);
                (CollocationNoun::Split(split), PhraseHead::PredicateOnly)
            };
            let trace_line = self
                .options
                .trace
                .then(|| collocation_trace_line(&row_key, &hit, <&str>::from(&noun)));
            let found = (hit, row_key, reading);
            let (_, stem, passive) =
                self.collocation_stem(tokens, segment, span.start, found, phrase_head, "")?;
            Some((noun, stem, passive, trace_line, reading))
        })
    }

    fn nodes_up_to_agent_subject(
        &self,
        tokens: &[Token],
        adverbs_after: usize,
    ) -> Option<usize> {
        let node = self.state.nodes.iter().rev().nth(adverbs_after)?;
        let (PlanOrigin::Tokens(span), PlanNodeKind::Nominal(nominal)) = (&node.origin, node.kind())
        else {
            return None;
        };
        let (_, noun_tokens) = tokens[span.start..span.end].split_last()?;
        let is_agent = nominal.particles == [grammar::nominal_chain::ParticleKind::Subject]
            && collocation_noun_is(noun_tokens, NounClass::Person);
        if !is_agent {
            return None;
        }
        let through_agent = adverbs_after + 1;
        Some(through_agent + self.trailing_adverb_nodes(tokens, span.start, through_agent))
    }

    fn trailing_adverb_nodes(&self, tokens: &[Token], mut end: usize, skipped: usize) -> usize {
        let mut count = 0;
        for node in self.state.nodes.iter().rev().skip(skipped) {
            let (PlanOrigin::Tokens(span), PlanNodeKind::Nominal(nominal)) = (&node.origin, node.kind())
            else {
                break;
            };
            let bare = nominal.particles.is_empty() && matches!(nominal.tail, grammar::nominal_chain::NominalTail::None);
            let words = &tokens[span.start..span.end];
            let adverbial = words
                .iter()
                .all(|token| token.is(pos::ADVERB) || token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
                || is_counted_quantity(words);
            if span.end != end || span.end <= span.start || !bare || !adverbial {
                break;
            }
            end = span.start;
            count += 1;
        }
        count
    }

    fn collocation_across(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        verb: &Token,
        CollocationSite { skipped, splittable, over_agent }: CollocationSite,
    ) -> Option<CollocationFound> {
        let nodes = &self.state.nodes;
        let noun_index = nodes.len().checked_sub(skipped + 1)?;
        let node = &nodes[noun_index];
        let (PlanOrigin::Tokens(span), PlanNodeKind::Nominal(nominal)) =
            (&node.origin, node.kind())
        else {
            return None;
        };
        let following_start = match nodes.get(noun_index + 1) {
            Some(PlanNode { origin: PlanOrigin::Tokens(next), .. }) => next.start,
            _ => segment.span.start,
        };
        if span.end != following_start || span.end <= span.start {
            return None;
        }
        let adverbs: String = nodes[noun_index + 1..]
            .iter()
            .filter_map(|node| match node.kind() {
                PlanNodeKind::Nominal(adverb) => Some(adverb.words.iter()),
                _ => None,
            })
            .flatten()
            .map(|word| format!("{} ", word.korean.trim()))
            .collect();
        let argument = &tokens[span.start..span.end];
        let CollocationArgument { particle, noun_tokens, focus, keeps_particle } =
            even_copula_argument(argument, &nominal.particles).or_else(|| collocation_argument(argument, verb))?;
        if skipped > 0 && grammar::nominal_chain::is_tame_content(noun_tokens) {
            return None;
        }
        let retry = if particle == ADNOMINAL_CLAUSE_SUBJECT {
            if collocation_noun_is(noun_tokens, NounClass::Person) {
                CollocationRetry::NONE
            } else {
                CollocationRetry::ADNOMINAL_CLAUSE_SUBJECT
            }
        } else {
            collocation_retry_particles(
                particle,
                verb,
                noun_tokens,
                nominal.particles == [grammar::nominal_chain::ParticleKind::Object],
                matches!(
                    collocation_voice_of(segment.function(tokens)),
                    Some(CollocationVoice::Passive)
                ),
                self.object_argument_before_collocation_noun(skipped),
            )
        }
        .with_facts(collocation_facts(tokens, segment, span.start))
        .with_focus(focus);
        let retry = if over_agent { retry.beside_agent(particle)? } else { retry };
        if noun_tokens.is_empty() {
            return None;
        }
        let derived_base = self
            .lexical_potential_base(tokens, segment, verb, skipped)
            .or_else(|| {
                let does_the_deed = nominal.particles.contains(&grammar::nominal_chain::ParticleKind::Subject);
                let came_about = segment.function(tokens).first().is_some_and(Token::is_ta_aux)
                    && !self.object_argument_before_collocation_noun(skipped);
                (particle == "に" && !does_the_deed && !came_about).then(|| verb.suru_of_dekiru()).flatten()
            })
            .map(|base| (base, VerbReading::GodanPotential))
            .or_else(|| {
                short_causative_base(self.dictionary, verb, segment.function(tokens))
                    .map(|base| (base, VerbReading::ShortCausative))
            })
            .or_else(|| {
                grammar::predicate_chain::long_causative_lemma(
                    self.dictionary,
                    verb,
                    segment.function(tokens),
                )
                .map(|lemma| (lemma, VerbReading::LongCausative))
            });
        let lookup = |retry| {
            self.collocation_hit_after_adverbial_nouns(
                noun_tokens,
                particle,
                verb,
                derived_base.as_ref().map(|(base, reading)| (base.as_str(), *reading)),
                retry,
                CollocationKeys::WordsThenClass,
            )
        };
        let own_row = keeps_particle
            .then(|| lookup(CollocationRetry { particles: &[], ..retry }))
            .flatten();
        let keeps_particle = keeps_particle && own_row.is_none();
        let CollocationLookup { hit, row_key, adverbial_words, reading, remarked_head, by_class } =
            own_row.or_else(|| lookup(retry))?;
        let quantity_gap = nodes[noun_index + 1..].iter().any(|node| {
            matches!(&node.origin, PlanOrigin::Tokens(gap) if is_counted_quantity(&tokens[gap.start..gap.end]))
        });
        let literal_noun: String = nominal.words.iter().map(|word| word.korean.trim()).collect();
        if !by_class
            && quantity_gap
            && (literal_noun.is_empty() || !leads_with_noun(&hit, literal_noun.as_str()))
        {
            return None;
        }
        let noun = if by_class {
            CollocationNoun::Kept
        } else {
            let marked = remarked_head.is_some();
            hit.parts()
                .aligned_object()
                .and_then(|object| SplitNoun::of(object, &hit, nominal, span.start, &row_key, marked))
                .filter(|_| splittable && adverbial_words.is_empty())
                .map(|split| SplitNoun { keeps_particle, ..split.with_focus(focus) })
                .map_or(CollocationNoun::Merged { start: span.start }, CollocationNoun::Split)
        };
        if (keeps_particle || over_agent) && !matches!(noun, CollocationNoun::Split(_)) {
            return None;
        }
        let trace_line =
            self.options.trace.then(|| collocation_trace_line(&row_key, &hit, <&str>::from(&noun)));
        let phrase_head = match noun {
            CollocationNoun::Split(_) => PhraseHead::PredicateOnly,
            CollocationNoun::Kept => {
                PhraseHead::Whole { remarked: remarked_head.as_deref(), adverbs: "" }
            }
            CollocationNoun::Merged { .. } => {
                PhraseHead::Whole { remarked: remarked_head.as_deref(), adverbs: adverbs.as_str() }
            }
        };
        let (_, stem, passive) = self.collocation_stem(
            tokens,
            segment,
            span.start,
            (hit, row_key, reading),
            phrase_head,
            adverbial_words.as_str(),
        )?;
        let stem = match adverbial_words.as_str() {
            "" => stem,
            words => stem.with_prefix(words),
        };
        Some((noun, stem, passive, trace_line, reading))
    }

    fn lexical_potential_base(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        verb: &Token,
        skipped: usize,
    ) -> Option<String> {
        let function = segment.function(tokens);
        if function.iter().any(Token::is_benefactive_or_preparatory_aux)
            || self.object_argument_before_collocation_noun(skipped)
        {
            return None;
        }
        verb.godan_base_of_lexical_potential(function.first())
    }

    fn object_argument_before_collocation_noun(&self, skipped: usize) -> bool {
        self.state
            .nodes
            .iter()
            .rev()
            .skip(skipped + 1)
            .map_while(|node| match node.kind() {
                PlanNodeKind::Nominal(nominal) => Some(nominal),
                _ => None,
            })
            .any(|nominal| nominal.particles.contains(&grammar::nominal_chain::ParticleKind::Object))
    }

    fn collocation_hit_after_adverbial_nouns(
        &self,
        noun_tokens: &[Token],
        particle: &str,
        verb: &Token,
        derived_base: Option<(&str, VerbReading)>,
        retry: CollocationRetry,
        keys: CollocationKeys,
    ) -> Option<CollocationLookup<'_>> {
        let verb_keys = lexicon::CollocationVerbKeys::new(verb);
        let original_lemma = if verb.lemma.as_ref() == "引き籠もる" && verb.surface.starts_with('籠') {
            "籠もる"
        } else {
            ""
        };
        let [lemma, lemma_base, orthographic] = verb_keys.lookup();
        let verbs = [lemma, lemma_base, orthographic, original_lemma];
        let derived_verbs = [derived_base.map_or("", |(base, _)| base)];
        let mut lookups: Vec<(&[&str], VerbReading)> = vec![(&verbs[..], VerbReading::Surface)];
        if let Some((_, reading)) = derived_base {
            lookups.push((&derived_verbs[..], reading));
        }
        if keys != CollocationKeys::ClassOnly {
            let noun_keys = lexicon::CollocationNounKeys::new(noun_tokens);
            for &(lookup_verbs, reading) in &lookups {
                let retry = retry.for_lookup(reading);
                for head in noun_keys.heads() {
                    if let Some(adverbial_words) = self.adverbial_noun_words(head.adverbials)
                        && let Some((hit, row_key, remarked_head)) =
                            self.collocation_hit(&head, particle, verb, lookup_verbs, retry)
                    {
                        return Some(CollocationLookup {
                            hit,
                            row_key,
                            adverbial_words,
                            reading,
                            remarked_head,
                            by_class: false,
                        });
                    }
                }
            }
        }
        if particle == ADNOMINAL_CLAUSE_SUBJECT || keys == CollocationKeys::WordsOnly {
            return None;
        }
        collocation_noun_classes(noun_tokens.last()?).iter().find_map(|&class| {
            let class_key = crate::noun_class::class_key(class);
            lookups.iter().find_map(|&(lookup_verbs, reading)| {
                let (hit, remarked_head) = self.collocation_in_tables(
                    &[class_key.as_str()],
                    particle,
                    lookup_verbs,
                    retry.for_lookup(reading),
                    true,
                )?;
                Some(CollocationLookup {
                    hit,
                    row_key: format!("{class_key}{particle}{}", verb.lemma_base()),
                    adverbial_words: String::new(),
                    reading,
                    remarked_head,
                    by_class: true,
                })
            })
        })
    }

    fn adverbial_noun_words(&self, adverbials: &[Token]) -> Option<String> {
        let mut words = String::new();
        for token in adverbials {
            let entry = lexicon::realize_content_word(self.dictionary, token)?;
            words.push_str(entry.korean);
            words.push(' ');
        }
        Some(words)
    }

    fn collocation_hit(
        &self,
        head: &lexicon::CollocationHeadKeys<'_>,
        particle: &str,
        verb: &Token,
        verbs: &[&str],
        retry: CollocationRetry,
    ) -> Option<(crate::dictionary::CollocationHit<'_>, String, Option<String>)> {
        let (hit, remarked_head) =
            self.collocation_in_tables(&head.nouns(), particle, verbs, retry, false)?;
        Some((hit, format!("{}{particle}{}", head.lemma(), verb.lemma_base()), remarked_head))
    }

    fn collocation_in_tables(
        &self,
        keys: &[&str],
        particle: &str,
        verbs: &[&str],
        retry: CollocationRetry,
        noun_stays: bool,
    ) -> Option<(crate::dictionary::CollocationHit<'_>, Option<String>)> {
        CollocationTable::IN_PRIORITY_ORDER.into_iter().find_map(|table| {
            let in_table = |particle, facts| {
                self.dictionary.collocation_in_table(table, keys, particle, verbs, facts)
            };
            if let Some(hit) = in_table(particle, retry.facts) {
                return match retry.focus.filter(|_| !noun_stays) {
                    Some(marker) => marked_hit(hit, marker),
                    None => Some((hit, None)),
                };
            }
            let (first, deferred) = retry.retried_particles(noun_stays);
            first.iter().chain(deferred).find_map(|retried| {
                let marker = retry.topic_marker(particle).filter(|_| !noun_stays);
                let facts = if marker.is_some() { CollocCondSet::NONE } else { retry.facts };
                let hit = in_table(retried, facts)?;
                match marker {
                    Some(marker) => marked_hit(hit, marker),
                    None => Some((hit, None)),
                }
            })
        })
    }

    fn collocation_stem(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        noun_start: usize,
        (hit, row_key, reading): (crate::dictionary::CollocationHit<'_>, String, VerbReading),
        head: PhraseHead<'_>,
        lead: &str,
    ) -> Option<CollocationStem> {
        let derived = reading != VerbReading::Surface;
        let owner = || lexicon::collocation_verb_index(tokens, segment);
        let descriptive = hit.descriptive;
        let via = collocation_via(&hit);
        let parts = hit.parts();
        let head_kind = head;
        let (phrase, adverbs) = match head {
            PhraseHead::Whole { remarked, adverbs } => (StemPhrase::of(parts, remarked, hit.conj), adverbs),
            PhraseHead::PredicateOnly => (StemPhrase::predicate_only(parts, hit.conj), ""),
        };
        let phrase = if adverbs.is_empty() {
            phrase
        } else {
            phrase.with_adverbs(adverbs)
        };
        if phrase.predicate.ends_with("오다")
            && segment.function(tokens).iter().any(|token| token.lemma.as_ref() == "来る")
        {
            return None;
        }
        let kind = if descriptive {
            crate::conjugate::PredKind::Descriptive
        } else {
            crate::conjugate::PredKind::Action
        };
        let sugi_nominal = matches!(
            segment.own_op(),
            Some(crate::transfer::construction::ConstructionOp::SugiNominal { .. })
        );
        let sugi_compound = segment.content(tokens).last().is_some_and(Token::is_sugi_aux_verb);
        if sugi_nominal || sugi_compound {
            if descriptive || derived {
                return None;
            }
            let stem = if sugi_compound {
                phrase.excess_stem(kind)
            } else {
                crate::conjugate::Stem::from_dictionary_form_with(&phrase.text(), kind, phrase.conj)
                    .map(|stem| stem.with_prefix("너무 "))
            };
            return stem.map(|stem| {
                (noun_start, stem.with_source(row_key, via).with_owner(owner), None)
            });
        }
        let voice = collocation_voice_of(segment.function(tokens))
            .filter(|_| !reading.absorbs_causative_aux());
        let content = segment.content(tokens);
        if let Some(aux) = lexicon::plain_compound_aux(content) {
            if descriptive || derived || voice.is_some() {
                return None;
            }
            let base = phrase.dictionary_stem(kind)?;
            let stem = grammar::predicate_chain::stem::compound_prefix_stem(
                aux.lemma_base(),
                content[0].lemma_base(),
                &base,
            )?;
            return Some((noun_start, stem.with_source(row_key, via).with_owner(owner), None));
        }
        if reading.layers_stem() && (descriptive || voice.is_some()) {
            return None;
        }
        let lexical_causative = voice == Some(CollocationVoice::Causative)
            && hit.result_state
            && !grammar::predicate_chain::voice::has_te_receive(segment.function(tokens));
        let split_lead = match head_kind {
            PhraseHead::PredicateOnly => parts.head.map(|head| format!("{} ", head.text)),
            PhraseHead::Whole { .. } => None,
        };
        let voice_phrase = voice.and_then(|voice| {
            let cell = hit
                .voice_phrases
                .get(voice)
                .map(|text| (text.to_owned(), ConjOverride::Auto));
            cell.map(|(text, conj)| {
                let bare = split_lead.as_deref().and_then(|noun| text.strip_prefix(noun));
                (bare.map_or(text.clone(), str::to_owned), conj)
            })
            .or_else(|| lexical_causative.then(|| (phrase.text(), phrase.conj)))
            .map(|(text, conj)| (voice, format!("{lead}{text}"), hit.result_state, conj))
        });
        let from_cell = voice.is_some_and(|voice| hit.voice_phrases.get(voice).is_some());
        if from_cell && !adverbs.is_empty() {
            return None;
        }
        phrase.dictionary_stem(kind).map(|stem| {
            let stem = match reading {
                VerbReading::Surface | VerbReading::LongCausative => stem,
                VerbReading::GodanPotential => grammar::predicate_chain::potential_stem(&stem),
                VerbReading::ShortCausative => <crate::conjugate::Stem as crate::transfer::layers::StemLayers>::layered_regular(
                    &stem,
                    crate::layer::Layer::causative(),
                ),
            };
            (noun_start, stem.with_source(row_key, via).with_owner(owner), voice_phrase)
        })
    }
}

#[derive(Clone, Copy)]
enum AdverbSlot {
    BeforePredicate,
    BeforePhrase,
}

struct StemPhrase<'a> {
    head: Option<Cow<'a, str>>,
    dropped_particle: Option<LeadParticle>,
    predicate: &'a str,
    adverb_slot: AdverbSlot,
    conj: crate::conjugate::ConjOverride,
}

impl<'a> StemPhrase<'a> {
    fn of(
        parts: CollocationParts<'a>,
        remarked_head: Option<&str>,
        conj: crate::conjugate::ConjOverride,
    ) -> Self {
        let head = match remarked_head {
            Some(remarked) => Some(Cow::Owned(remarked.to_owned())),
            None => parts.head.map(|head| Cow::Borrowed(head.text)),
        };
        let adverb_slot = match (remarked_head, parts.head) {
            (None, Some(head)) if head.particle_less => AdverbSlot::BeforePhrase,
            _ => AdverbSlot::BeforePredicate,
        };
        Self { head, dropped_particle: None, predicate: parts.predicate, adverb_slot, conj }
    }

    fn predicate_only(parts: CollocationParts<'a>, conj: crate::conjugate::ConjOverride) -> Self {
        let dropped_particle = parts.head.map(|head| head.particle);
        let adverb_slot = AdverbSlot::BeforePredicate;
        Self { head: None, dropped_particle, predicate: parts.predicate, adverb_slot, conj }
    }

    fn dictionary_stem(&self, kind: crate::conjugate::PredKind) -> Option<crate::conjugate::Stem> {
        match self.dropped_particle {
            Some(particle) => {
                let kept =
                    crate::conjugate::LexAux::kept_by_split_predicate(particle, self.predicate);
                crate::conjugate::Stem::from_dictionary_predicate(self.predicate, kind, kept, self.conj)
            }
            None => crate::conjugate::Stem::from_dictionary_form_with(&self.text(), kind, self.conj),
        }
    }

    fn text(&self) -> String {
        match &self.head {
            Some(head) => format!("{head} {}", self.predicate),
            None => self.predicate.to_owned(),
        }
    }

    fn with_adverbs(self, spaced_adverbs: &str) -> Self {
        let adverbs = spaced_adverbs.strip_suffix(' ').unwrap_or(spaced_adverbs);
        let head = match (&self.head, self.adverb_slot) {
            (Some(head), AdverbSlot::BeforePredicate) => format!("{head} {adverbs}"),
            (Some(head), AdverbSlot::BeforePhrase) => format!("{adverbs} {head}"),
            (None, _) => adverbs.to_owned(),
        };
        Self { head: Some(Cow::Owned(head)), ..self }
    }

    fn excess_stem(&self, kind: crate::conjugate::PredKind) -> Option<crate::conjugate::Stem> {
        match (&self.head, self.adverb_slot) {
            (Some(head), AdverbSlot::BeforePredicate) => {
                let stem = crate::conjugate::Stem::from_dictionary_form_with(self.predicate, kind, self.conj)?
                    .with_prefix("너무 ");
                Some(stem.with_prefix(&format!("{head} ")))
            }
            _ => crate::conjugate::Stem::from_dictionary_form_with(&self.text(), kind, self.conj)
                .map(|stem| stem.with_prefix("너무 ")),
        }
    }
}

const BARE_NOUN: &str = "-";
const ADNOMINAL_CLAUSE_SUBJECT: &str = "の";

#[derive(Clone, Copy)]
struct CollocationRetry {
    particles: &'static [&'static str],
    mark_subject: bool,
    surface_takes_object: bool,
    facts: CollocCondSet,
    focus: Option<TopicMarker>,
}

#[derive(Clone, Copy)]
enum TopicMarker {
    Topic,
    Additive,
    Subject,
}

impl TopicMarker {
    fn of_focus_particle(particle: &Token) -> Option<Self> {
        match particle.surface.as_ref() {
            "は" if particle.is(pos::BINDING_PARTICLE) => Some(Self::Topic),
            "も" if particle.is(pos::BINDING_PARTICLE) => Some(Self::Additive),
            _ => None,
        }
    }

    fn particle_kind(self) -> grammar::nominal_chain::ParticleKind {
        match self {
            Self::Topic => grammar::nominal_chain::ParticleKind::Topic,
            Self::Additive => grammar::nominal_chain::ParticleKind::Additive,
            Self::Subject => grammar::nominal_chain::ParticleKind::Subject,
        }
    }
}

impl CollocationRetry {
    const NONE: Self = Self {
        particles: &[],
        mark_subject: false,
        surface_takes_object: true,
        facts: CollocCondSet::NONE,
        focus: None,
    };
    const ADNOMINAL_CLAUSE_SUBJECT: Self = Self { particles: &["が"], ..Self::NONE };
    const OBJECT_FIRST_PARTICLE_COUNT: usize = 1;

    fn with_facts(self, facts: CollocCondSet) -> Self {
        Self { facts, ..self }
    }

    fn with_focus(self, focus: Option<TopicMarker>) -> Self {
        Self { focus, ..self }
    }

    fn for_lookup(self, reading: VerbReading) -> Self {
        if reading == VerbReading::Surface {
            return self;
        }
        let kept = self.particles.len().min(Self::OBJECT_FIRST_PARTICLE_COUNT);
        Self { particles: &self.particles[..kept], surface_takes_object: true, ..self }
    }

    fn retried_particles(
        self,
        noun_stays: bool,
    ) -> (&'static [&'static str], &'static [&'static str]) {
        if self.surface_takes_object || self.particles.first() != Some(&"を") {
            return (self.particles, &[]);
        }
        let (object, others) = self.particles.split_at(Self::OBJECT_FIRST_PARTICLE_COUNT);
        (others, if noun_stays { &[] } else { object })
    }

    fn beside_agent(self, source_particle: &str) -> Option<Self> {
        let particles: &'static [&'static str] = match source_particle {
            "を" => &[],
            "が" => return None,
            _ if self.particles.first() == Some(&"を") => &["を"],
            _ => return None,
        };
        Some(Self { particles, surface_takes_object: true, ..self })
    }

    fn topic_marker(self, source_particle: &str) -> Option<TopicMarker> {
        match source_particle {
            "は" => Some(TopicMarker::Topic),
            "も" => Some(TopicMarker::Additive),
            "が" if self.mark_subject => Some(TopicMarker::Subject),
            _ => None,
        }
    }
}

fn marked_hit(
    hit: crate::dictionary::CollocationHit<'_>,
    marker: TopicMarker,
) -> Option<(crate::dictionary::CollocationHit<'_>, Option<String>)> {
    match remark_head(hit.parts(), marker) {
        Some(head) => Some((hit, Some(head))),
        None => (!matches!(marker, TopicMarker::Subject)).then_some((hit, None)),
    }
}

fn remark_head(parts: CollocationParts<'_>, marker: TopicMarker) -> Option<String> {
    let head = parts.head?;
    let remarked_lead = if head.particle.is_case() {
        let josa = match marker {
            TopicMarker::Topic => crate::hangul::josa(head.noun, "은", "는"),
            TopicMarker::Additive => "도",
            TopicMarker::Subject => crate::hangul::josa(head.noun, "이", "가"),
        };
        format!("{}{josa}", head.noun)
    } else {
        let josa = match marker {
            TopicMarker::Topic => "는",
            TopicMarker::Additive => "도",
            TopicMarker::Subject => return None,
        };
        if !head.particle.is_adverbial_set() {
            let marks_place = ["에", "에서", "에게"].iter().any(|ending| head.text.ends_with(ending));
            return (head.text != head.lead && marks_place).then(|| format!("{}{josa}", head.text));
        }
        format!("{}{josa}", head.lead)
    };
    Some(format!("{remarked_lead}{}", &head.text[head.lead.len()..]))
}

fn leads_with_noun(hit: &crate::dictionary::CollocationHit<'_>, literal_noun: &str) -> bool {
    match hit.parts().aligned_object() {
        Some(object) => object.noun.starts_with(literal_noun),
        None => hit.phrase.starts_with(literal_noun),
    }
}

#[derive(Clone, Copy)]
enum PhraseHead<'a> {
    Whole { remarked: Option<&'a str>, adverbs: &'a str },
    PredicateOnly,
}

#[derive(Clone, strum::IntoStaticStr)]
pub(super) enum CollocationNoun {
    #[strum(serialize = "merged")]
    Merged { start: usize },
    #[strum(serialize = "class")]
    Kept,
    #[strum(serialize = "split")]
    Split(SplitNoun),
}

#[derive(Clone)]
pub(super) struct SplitNoun {
    pub(super) start: usize,
    pub(super) noun: String,
    row_case: grammar::nominal_chain::ParticleKind,
    marked: bool,
    focus: Option<TopicMarker>,
    keeps_particle: bool,
    pub(super) row_key: String,
    pub(super) via: crate::conjugate::LexVia,
}

impl SplitNoun {
    fn of(
        object: crate::dictionary::CollocationObject<'_>,
        hit: &crate::dictionary::CollocationHit<'_>,
        nominal: &grammar::nominal_chain::NominalChainMatch,
        start: usize,
        row_key: &str,
        marked: bool,
    ) -> Option<Self> {
        use grammar::nominal_chain::{ChainEffect, NominalTail, ParticleKind};
        let plain_single_word = matches!(nominal.words.as_slice(), [_])
            && nominal.tail == NominalTail::None
            && nominal.effect == ChainEffect::Plain;
        plain_single_word.then(|| Self {
            start,
            noun: object.noun.to_owned(),
            row_case: if object.particle.is_object() {
                ParticleKind::Object
            } else {
                ParticleKind::Subject
            },
            marked,
            focus: None,
            keeps_particle: false,
            row_key: row_key.to_owned(),
            via: collocation_via(hit),
        })
    }

    fn with_focus(self, focus: Option<TopicMarker>) -> Self {
        Self { focus, ..self }
    }

    pub(super) fn remark_object(&mut self, marking: grammar::nominal_chain::ParticleKind) {
        if self.row_case == grammar::nominal_chain::ParticleKind::Object {
            self.row_case = marking;
        }
    }

    pub(super) fn realized_particles(
        &self,
        current: &[grammar::nominal_chain::ParticleKind],
    ) -> Option<Vec<grammar::nominal_chain::ParticleKind>> {
        if self.keeps_particle {
            return None;
        }
        if let Some(focus) = self.focus {
            return Some(vec![focus.particle_kind()]);
        }
        match (self.marked, current.split_last()) {
            (true, Some((&marker, [_, ..]))) => Some(vec![marker]),
            (true, _) => None,
            (false, _) => {
                let realized = vec![self.row_case];
                (realized != current).then_some(realized)
            }
        }
    }
}

fn collocation_via(hit: &crate::dictionary::CollocationHit<'_>) -> crate::conjugate::LexVia {
    crate::conjugate::LexVia::Collocation {
        resultative: hit.resultative,
        past_state: hit.past_state,
    }
}

struct CollocationLookup<'d> {
    hit: crate::dictionary::CollocationHit<'d>,
    row_key: String,
    adverbial_words: String,
    reading: VerbReading,
    remarked_head: Option<String>,
    by_class: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CollocationKeys {
    WordsThenClass,
    WordsOnly,
    ClassOnly,
}

type VoicePhraseCell = (CollocationVoice, String, bool, ConjOverride);

type CollocationStem = (usize, crate::conjugate::Stem, Option<VoicePhraseCell>);

pub(super) type CollocationFound = (
    CollocationNoun,
    crate::conjugate::Stem,
    Option<VoicePhraseCell>,
    Option<String>,
    VerbReading,
);

fn collocation_trace_line(
    row_key: &str,
    hit: &crate::dictionary::CollocationHit<'_>,
    path: &str,
) -> String {
    let kind = match (hit.descriptive, hit.resultative) {
        (false, false) if hit.past_state => "PastState",
        (false, false) if hit.result_state => "ResultState",
        (false, false) => "Plain",
        (true, false) => "Descriptive",
        (false, true) => "Resultative",
        (true, true) => "Both",
    };
    format!("{COLLOCATION_LINE_PREFIX}{row_key} => {} {kind}/{path}", hit.phrase)
}

fn collocation_noun_is(noun_tokens: &[Token], class: NounClass) -> bool {
    noun_tokens.last().is_some_and(|noun| collocation_noun_classes(noun).contains(&class))
}

fn collocation_noun_is_place(noun_tokens: &[Token]) -> bool {
    collocation_noun_is(noun_tokens, NounClass::Place)
}

fn collocation_retry_particles(
    particle: &str,
    verb: &Token,
    noun_tokens: &[Token],
    object_only: bool,
    passive: bool,
    object_before: bool,
) -> CollocationRetry {
    match particle {
        "が" if object_only || (passive && !object_before) => {
            CollocationRetry {
                particles: &["を"],
                mark_subject: passive && !object_before,
                ..CollocationRetry::NONE
            }
        }
        _ if semantic_class::has_any(particle, &[SemClass::MoWaSurface, SemClass::CollocationFocusParticle])
            && !object_before =>
        {
            let noun_is_place = collocation_noun_is_place(noun_tokens);
            let takes_object =
                crate::verb_transitivity::takes_accusative(verb.lemma_base(), noun_is_place);
            let written_as_intransitive = !takes_object
                && lexicon::has_kanji_orth_base_form(verb)
                && !crate::verb_transitivity::is_potential_of_transitive(verb.lemma_base());
            CollocationRetry {
                particles: if written_as_intransitive { &["が"] } else { &["を", "が"] },
                mark_subject: false,
                surface_takes_object: takes_object,
                ..CollocationRetry::NONE
            }
        }
        BARE_NOUN if !object_before && !is_adjunct_dependent(noun_tokens) => {
            CollocationRetry {
                particles: &["を", "が"],
                mark_subject: false,
                surface_takes_object: crate::verb_transitivity::takes_accusative(
                    verb.lemma_base(),
                    collocation_noun_is_place(noun_tokens),
                ),
                ..CollocationRetry::NONE
            }
        }
        _ => CollocationRetry::NONE,
    }
}

fn predicate_facts(tokens: &[Token], segment: &Bunsetsu) -> CollocCondSet {
    let function = segment.function(tokens);
    let nante_follows =
        tokens.get(segment.span.end).is_some_and(|t| t.surface.as_ref() == "なんて")
            || function.iter().any(|t| t.surface.as_ref() == "なんて");
    let mut facts = CollocCondSet::NONE;
    if is_ongoing(function) {
        facts.insert(CollocCond::Ongoing);
    }
    if function.iter().any(Token::has_passive_lemma) {
        facts.insert(CollocCond::Passive);
    }
    if nante_follows {
        facts.insert(CollocCond::FollowNante);
    }
    facts
}

fn collocation_facts(tokens: &[Token], segment: &Bunsetsu, noun_start: usize) -> CollocCondSet {
    let function = segment.function(tokens);
    let dative_person_before = noun_start >= 2
        && tokens[noun_start - 1].is(pos::CASE_PARTICLE)
        && tokens[noun_start - 1].surface.as_ref() == "に"
        && {
            let who = &tokens[noun_start - 2];
            who.is(pos::PRONOUN)
                || who.is(pos::NOUN_PROPER_PERSON)
                || semantic_class::has_sym(who.surface.sym(), SemClass::PlanPersonNounSurface)
        };
    let mut facts = predicate_facts(tokens, segment);
    if dative_person_before {
        facts.insert(CollocCond::DativePersonBefore);
    }
    if describes_noun(function, &tokens[..noun_start]) {
        facts.insert(CollocCond::DescribedNoun);
        if noun_is_reproached(&tokens[..noun_start]) {
            facts.insert(CollocCond::ReproachedNoun);
        }
    }
    facts
}

fn describes_noun(function: &[Token], before: &[Token]) -> bool {
    !function.iter().any(|t| t.surface.as_ref() == "まで")
        && (noun_is_described(before) || noun_is_reproached(before))
}

fn noun_is_reproached(before: &[Token]) -> bool {
    let [head @ .., last] = before else {
        return false;
    };
    let reproaches = |t: &Token| {
        semantic_class::has_text(&t.surface, SemClass::PlanReproachDescriber)
            || semantic_class::has_base(&t.lemma, SemClass::PlanReproachDescriber)
    };
    let after = head.last();
    let adnominal = last.form.is(JaForm::Adnominal);
    let forbidding = adnominal
        && last.lemma_base() == "ない"
        && after.is_some_and(|t| t.surface.as_ref() == "いけ");
    let pointing_iu = adnominal
        && last.lemma_base() == "言う"
        && after.is_some_and(|t| {
            semantic_class::has_text(&t.surface, SemClass::PlanReproachPointer)
        });
    (last.is(pos::ADNOMINAL) && reproaches(last))
        || (last.is(pos::ADJECTIVE) && adnominal && reproaches(last))
        || (last.is_da_aux() && last.surface.as_ref() == "な" && after.is_some_and(reproaches))
        || forbidding
        || pointing_iu
}

fn noun_is_described(before: &[Token]) -> bool {
    let [head @ .., last] = before else {
        return false;
    };
    let surface = last.surface.as_ref();
    let after = head.last();
    let points = semantic_class::has(surface, SemClass::PlanPointingAdnominal);
    let adnominal = last.form.is(JaForm::Adnominal);
    let quoting = adnominal
        && last.lemma_base() == "言う"
        && after.is_some_and(|t| t.is(pos::PARTICLE) || t.is(pos::ADVERB));
    (last.is(pos::ADNOMINAL) && !points)
        || (last.is(pos::ADJECTIVE) && adnominal)
        || (last.is_da_aux() && surface == "な")
        || (surface == "の" && after.is_some_and(|t| t.is(pos::ADJECTIVAL_NOUN)))
        || surface == "って"
        || quoting
}

fn is_ongoing(function: &[Token]) -> bool {
    let aspect = match function {
        [teru, ..] if teru.is_lemma(pos::AUX_VERB, "てる") => true,
        [te, iru, ..] => {
            te.is(pos::CONJUNCTIVE_PARTICLE) && iru.is_lemma(pos::VERB, "居る")
        }
        _ => false,
    };
    aspect && !function.iter().any(Token::is_ta_aux)
}

#[derive(Clone, Copy)]
struct CollocationSite {
    skipped: usize,
    splittable: bool,
    over_agent: bool,
}

fn collocation_voice_of(function: &[Token]) -> Option<CollocationVoice> {
    if function.first().is_some_and(Token::is_passive_aux) {
        Some(CollocationVoice::Passive)
    } else if function.first().is_some_and(Token::is_causative_aux) {
        Some(if function.get(1).is_some_and(Token::is_passive_aux) {
            CollocationVoice::CausativePassive
        } else {
            CollocationVoice::Causative
        })
    } else {
        None
    }
}

fn collocation_verb<'t>(tokens: &'t [Token], segment: &Bunsetsu) -> Option<&'t Token> {
    lexicon::collocation_verb_index(tokens, segment).map(|index| &tokens[index])
}

struct CollocationArgument<'t> {
    particle: &'t str,
    noun_tokens: &'t [Token],
    focus: Option<TopicMarker>,
    keeps_particle: bool,
}

fn is_kept_focus_particle(token: &Token) -> bool {
    token.is(pos::ADVERBIAL_PARTICLE) && semantic_class::has(&token.surface, SemClass::CollocationFocusParticle)
}

fn before_topic_of_focus(argument: &[Token]) -> &[Token] {
    match argument {
        [focused @ .., topic]
            if topic.is(pos::BINDING_PARTICLE)
                && topic.surface.as_ref() == "は"
                && focused.last().is_some_and(is_kept_focus_particle) =>
        {
            focused
        }
        _ => argument,
    }
}

fn collocation_argument<'t>(
    argument: &'t [Token],
    verb: &Token,
) -> Option<CollocationArgument<'t>> {
    let argument = before_topic_of_focus(argument);
    if let Some((last, case_marked)) = argument.split_last()
        && let Some(focus) = TopicMarker::of_focus_particle(last)
        && let Some((particle, noun_tokens)) = collocation_particle(case_marked, verb)
        && noun_tokens.len() < case_marked.len()
        && noun_tokens.last().is_some_and(|noun| noun.is(pos::NOUN))
    {
        return Some(CollocationArgument { particle, noun_tokens, focus: Some(focus), keeps_particle: false });
    }
    let (particle, noun_tokens) = collocation_particle(argument, verb)?;
    let keeps_particle = argument.last().is_some_and(is_kept_focus_particle);
    Some(CollocationArgument { particle, noun_tokens, focus: None, keeps_particle })
}

fn collocation_particle<'t>(
    argument: &'t [Token],
    verb: &Token,
) -> Option<(&'t str, &'t [Token])> {
    match argument.split_last()? {
        (last, rest) if last.is(pos::CASE_PARTICLE) => Some((last.surface.as_ref(), rest)),
        (last, rest) if last.is(pos::BINDING_PARTICLE) || last.is(pos::ADVERBIAL_PARTICLE) => {
            Some((last.surface.as_ref(), rest))
        }
        (last, rest)
            if last.is_da_aux()
                && last.surface.as_ref() == "に"
                && (matches!(verb.lemma_base(), "成る" | "出来る")
                    || (verb.lemma_base() == "為る" && verb.surface.as_ref() != "さ")) =>
        {
            Some(("に", rest))
        }
        (last, _) if last.is(pos::PARTICLE) => None,
        _ => Some((BARE_NOUN, argument)),
    }
}

const EVEN_COPULA: &str = "でも";

fn even_copula_argument<'t>(
    argument: &'t [Token],
    particles: &[grammar::nominal_chain::ParticleKind],
) -> Option<CollocationArgument<'t>> {
    let [noun_tokens @ .., copula, additive] = argument else { return None };
    let ends_in_even = matches!(particles, [grammar::nominal_chain::ParticleKind::EvenCopula])
        && copula.surface.as_ref() == "で"
        && additive.surface.as_ref() == "も";
    (ends_in_even && noun_tokens.last().is_some_and(|noun| noun.is(pos::NOUN))).then_some(CollocationArgument {
        particle: EVEN_COPULA,
        noun_tokens,
        focus: None,
        keeps_particle: true,
    })
}

fn takes_mimetic_predicate(tokens: &[Token], segment: &Bunsetsu, verb: &Token) -> bool {
    (verb.is_suru_verb() || verb.lemma_base() == "成る")
        && tokens[..segment.span.start].last().is_some_and(|word| {
            word.is(pos::ADVERB)
                && jk_trans_core::analysis::bracket_mimetic::is_sokuon_mimetic_adverb(word.surface.as_ref())
        })
}

fn is_counted_quantity(words: &[Token]) -> bool {
    words.first().is_some_and(|first| first.is(pos::NOUN_NUMERAL))
        && words.last().is_some_and(|last| last.is(pos::COUNTER))
        && words.iter().all(|token| token.is(pos::NOUN_NUMERAL) || token.is(pos::COUNTER))
}

fn is_adjunct_dependent(noun_tokens: &[Token]) -> bool {
    use crate::noun_class::NounClass;
    let Some(head) = noun_tokens.last() else {
        return false;
    };
    if head.is_lemma_untagged(pos::ADVERBIAL_PARTICLE, "なり") {
        return true;
    }
    let classes = collocation_noun_classes(head);
    classes
        .iter()
        .any(|class| matches!(class, NounClass::Adverbial | NounClass::Manner | NounClass::Time))
        && !classes.iter().any(|class| matches!(class, NounClass::Place | NounClass::Person))
}

fn collocation_noun_classes(noun: &Token) -> &'static [crate::noun_class::NounClass] {
    if noun.is(pos::NOUN_PROPER_PERSON) {
        return &[NounClass::Person];
    }
    crate::noun_class::token_noun_classes(noun)
}
