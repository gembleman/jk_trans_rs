use super::*;
use crate::conjugate::Stem;
use crate::transfer::bunsetsu::is_quote_verb;
use crate::transfer::grammar::ResultComplement;
use crate::transfer::inflection::Inflection;
use crate::transfer::ir::Role;

fn is_causative_passive(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let function = segment.function(tokens);
    let long_form = matches!(
        function,
        [causative, passive, ..] if causative.is_causative_aux() && passive.is_passive_aux()
    );
    let short_form = segment.content(tokens).last().is_some_and(|verb| {
        verb.conjugation_type.is(ctype::GODAN_SA)
            && verb.form.is(JaForm::Irrealis)
            && verb.surface.ends_with('さ')
    }) && function.first().is_some_and(Token::is_passive_aux);
    long_form || short_form
}

fn ends_in_role_title(nominal: &[Token]) -> bool {
    nominal
        .iter()
        .rfind(|token| !token.is(pos::PARTICLE))
        .is_some_and(|head| semantic_class::has_sym(head.surface.sym(), SemClass::RoleTitle))
}

fn asks_opinion_content(asked: &[Token], verb: &[Token]) -> bool {
    let [verb] = verb else {
        return false;
    };
    let [what, marker @ ..] = asked else {
        return false;
    };
    let quotes_or_governs = matches!(marker, [mark]
        if mark.is(pos::PARTICLE) && semantic_class::has_sym(mark.surface.sym(), SemClass::AskedOpinionMarker));
    let asks = semantic_class::has_base(&what.lemma, SemClass::AskedOpinionManner)
        || (what.lemma_untagged() == "何" && quotes_or_governs);
    asks && semantic_class::has_exact_lemma(verb, SemClass::OpinionVerb)
}

fn is_intransitive_head(content: &[Token]) -> bool {
    content
        .last()
        .is_some_and(|verb| verb.is(pos::VERB) && crate::verb_transitivity::is_intransitive_verb(verb.lemma_base()))
}

fn is_accompanying_clause(clause: &[Token]) -> bool {
    let [verb, .., link] = clause else {
        return false;
    };
    if !link.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") || clause.iter().any(Token::is_passive_aux) {
        return false;
    }
    let key = grammar::headword_government_key_of(verb, false);
    !crate::verb_government::governs_ni_dative(key) && !crate::verb_government::governs_ni_acc(key)
}

fn subject_stands_between(tokens: &[Token], segment: &Bunsetsu, agent: &AgentFound) -> bool {
    tokens[agent.particle_token + 1..segment.span.start].iter().any(|token| {
        token.is_surface(pos::CASE_PARTICLE, "が") || token.is_surface(pos::BINDING_PARTICLE, "は")
    })
}

fn quoted_under_passive_or_saying(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let mut after_verb = tokens[segment.content.end..].iter().skip_while(|token| {
        token.is(pos::AUX_VERB) || token.is_te_de() || token.is(pos::VERB_NON_INDEPENDENT)
    });
    if !after_verb.next().is_some_and(|to| to.is_surface(pos::CASE_PARTICLE, "と")) {
        return false;
    }
    let mut outer = after_verb
        .take_while(|token| !token.is_sentence_end_mark())
        .skip_while(|token| !(token.is(pos::VERB) || token.is_suru_verb()));
    outer.next().is_some_and(|verb| {
        is_quote_verb(verb)
            || outer.next().is_some_and(|aux| {
                aux.is_lemma(pos::AUX_VERB, "れる") || aux.is_lemma(pos::AUX_VERB, "られる")
            })
    })
}

const EXPERIENCE_TAIL_REACH: usize = 5;

pub(super) fn told_as_experience(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let mut after = tokens[segment.content.end..]
        .iter()
        .skip_while(|token| token.is(pos::AUX_VERB) && !token.is_ta_aux());
    after.next().is_some_and(Token::is_ta_aux)
        && after.next().is_some_and(|koto| koto.is(pos::NOUN) && koto.lemma.as_ref() == "事")
        && after
            .take(EXPERIENCE_TAIL_REACH)
            .take_while(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
            .any(|token| matches!(token.lemma.as_ref(), "有る" | "無い"))
}

pub(super) fn agent_belongs_to_outer_verb(
    tokens: &[Token],
    segment: &Bunsetsu,
    agent: &AgentFound,
) -> bool {
    tokens[agent.particle_token].is_surface(pos::CASE_PARTICLE, "から")
        && subject_stands_between(tokens, segment, agent)
        && quoted_under_passive_or_saying(tokens, segment)
}

fn is_open_adverbial(stem: &Stem, inflection: &Inflection) -> bool {
    matches!(inflection.ending.role, Role::Adverbial(None)) && !stem.is_closed()
}

fn is_attributive_adjective(content: &[Token]) -> bool {
    matches!(
        content,
        [adjective] if adjective.is(pos::ADJECTIVE) && adjective.form.is(JaForm::Adnominal)
    )
}

impl TransferPlanner<'_> {
    pub(super) fn result_complement_precedes(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
    ) -> ResultComplement {
        use grammar::nominal_chain::{NominalTail, ParticleKind};
        let Some(node) = self.state.nodes.last() else {
            return ResultComplement::Absent;
        };
        let PlanOrigin::Tokens(span) = &node.origin else {
            return ResultComplement::Absent;
        };
        if !self.line.adjoins(span, &segment.span) {
            return ResultComplement::Absent;
        }
        let last = &tokens[span.end - 1];
        match node.kind() {
            PlanNodeKind::Nominal(chain) => match &chain.tail {
                NominalTail::Predicate(stem, inflection)
                    if last.is_ni_case_or_copula() && is_open_adverbial(stem, inflection) =>
                {
                    ResultComplement::Adverbial
                }
                _ if matches!(chain.particles.last(), Some(ParticleKind::Instrumental))
                    && last.is_surface(pos::CASE_PARTICLE, "に") =>
                {
                    ResultComplement::Instrumental
                }
                _ => ResultComplement::Absent,
            },
            PlanNodeKind::Predicate(chain) if is_open_adverbial(&chain.stem, &chain.inflection) => {
                ResultComplement::Adverbial
            }
            _ => ResultComplement::Absent,
        }
    }

    pub(super) fn agent_ni_precedes(&self, tokens: &[Token], segment: &Bunsetsu) -> Option<AgentFound> {
        use grammar::nominal_chain::{NominalTail, ParticleKind};
        let mut end = segment.span.start;
        let mut object_seen = false;
        let mut person_object = false;
        let mut loose = false;
        let mut opinion_asked = false;
        for (node_index, node) in self.state.nodes.iter().enumerate().rev().take(AGENT_LOOKBACK_NODES) {
            if let PlanNodeKind::Layout(_) = node.kind() {
                match &node.origin {
                    PlanOrigin::Tokens(span) if span.end == end => end = span.start,
                    PlanOrigin::Tokens(_) => return None,
                    PlanOrigin::Residual(_) => {}
                }
                continue;
            }
            let PlanOrigin::Tokens(span) = &node.origin else {
                return None;
            };
            if span.end != end {
                return None;
            }
            end = span.start;
            if asks_opinion_content(&tokens[span.start..span.end], segment.content(tokens)) {
                opinion_asked = true;
                continue;
            }
            let found = AgentFound {
                index: node_index,
                particle_token: span.end - 1,
                person_object,
                organization: false,
                source_argument: false,
            };
            match node.kind() {
                PlanNodeKind::Punctuation { .. }
                    if span.end - span.start == 1
                        && (tokens[span.start].is(pos::COMMA) || tokens[span.start].surface.as_ref() == "…") =>
                {
                    loose = true;
                }
                PlanNodeKind::Nominal(chain) if chain.tail == NominalTail::None => {
                    match chain.particles.last() {
                        Some(ParticleKind::Dative { personal: true }) => {
                            let first = &tokens[span.start];
                            let first_person = first.is(pos::PRONOUN)
                                && semantic_class::has_sym(
                                    first.surface.sym(),
                                    SemClass::PlanFirstPersonSurface,
                                );
                            return (!(loose && first_person)).then_some(found);
                        }
                        Some(ParticleKind::Dative { personal: false })
                            if is_agent_noun(&tokens[span.start..span.end])
                                || (is_causative_passive(tokens, segment)
                                    && ends_in_role_title(&tokens[span.start..span.end]))
                                || ((opinion_asked || is_intransitive_head(segment.content(tokens)))
                                    && semantic_class::has_base(&tokens[span.start].lemma, SemClass::OpinionHolderNoun)) =>
                        {
                            return Some(found);
                        }
                        Some(ParticleKind::Dative { personal: false })
                            if is_org_agent_noun(&tokens[span.start..span.end])
                                && !is_recipient_predicate(segment.content(tokens)) =>
                        {
                            return Some(AgentFound { organization: true, ..found });
                        }
                        Some(ParticleKind::From(grammar::nominal_chain::FromSense::Person)) => {
                            let source_argument =
                                grammar::content_has_source_slot(segment.content(tokens));
                            return Some(AgentFound { source_argument, ..found });
                        }
                        None => loose = true,
                        Some(ParticleKind::Additive) => loose = true,
                        Some(ParticleKind::QuoteTopic) => loose = true,
                        Some(ParticleKind::OrSome) if tokens[span.end - 1].surface.as_ref() == "も" => {
                            loose = true;
                        }
                        Some(ParticleKind::Object) if !object_seen => {
                            object_seen = true;
                            person_object = is_person_object(&tokens[span.start..span.end]);
                        }
                        _ => return None,
                    }
                }
                PlanNodeKind::Nominal(_)
                    if semantic_class::has_sym(
                        tokens[span.end - 1].surface.sym(),
                        SemClass::ToTteSurface,
                    ) && tokens[span.end - 1].is(pos::PARTICLE) =>
                {
                    loose = true;
                }
                PlanNodeKind::Predicate(_)
                    if object_seen && is_attributive_adjective(&tokens[span.start..span.end]) => {}
                PlanNodeKind::Predicate(_) if is_accompanying_clause(&tokens[span.start..span.end]) => {}
                PlanNodeKind::Predicate(_)
                    if is_command_content_clause(&tokens[span.start..span.end]) && is_reported_command(segment.content(tokens)) =>
                {
                    loose = true;
                }
                _ => return None,
            }
        }
        None
    }

    pub(super) fn causee_ni_precedes(&self, tokens: &[Token]) -> bool {
        use grammar::nominal_chain::{NominalTail, ParticleKind, is_first_person_content};
        let mut quote_depth = 0usize;
        for node in self.state.nodes.iter().rev().take(CAUSEE_LOOKBACK_NODES) {
            let PlanOrigin::Tokens(span) = &node.origin else {
                continue;
            };
            if let PlanNodeKind::Punctuation { .. } = node.kind()
                && span.end - span.start == 1
            {
                let mark = &tokens[span.start];
                if quote_depth == 0 && mark.is_sentence_end_mark() {
                    return false;
                }
                if mark.is(pos::BRACKET_CLOSE) {
                    quote_depth += 1;
                } else if mark.is(pos::BRACKET_OPEN) {
                    quote_depth = quote_depth.saturating_sub(1);
                }
                continue;
            }
            if quote_depth > 0 {
                continue;
            }
            let chain = match node.kind() {
                PlanNodeKind::Predicate(_) => return false,
                PlanNodeKind::Nominal(chain) if chain.tail == NominalTail::None => chain,
                _ => continue,
            };
            let content_end = content_end(tokens, span);
            let content = &tokens[span.start..content_end];
            if content.is_empty() {
                continue;
            }
            let ni_marked = tokens[content_end..span.end]
                .first()
                .is_some_and(|particle| particle.surface.as_ref() == "に");
            let adverbial = grammar::nominal_chain::is_adverbial_ni_content(content);
            let ni_role = matches!(
                chain.particles.last(),
                Some(
                    ParticleKind::Subject
                        | ParticleKind::Dative { .. }
                        | ParticleKind::TopicIn
                        | ParticleKind::AlsoIn
                        | ParticleKind::TopicInPerson
                        | ParticleKind::AlsoInPerson
                )
            );
            if ni_role && ni_marked && !adverbial && !is_first_person_content(content) {
                return true;
            }
        }
        false
    }

    pub(super) fn compound_agent_scan(&self, tokens: &[Token]) -> CompoundAgentScan {
        use grammar::nominal_chain::{NominalTail, ParticleKind};
        let nodes = &self.state.nodes;
        let step = |node: &PlanNode| {
            let mut scan = CompoundAgentScan::default();
            match node.kind() {
                _ if host::is_pause_gap(node) => {}
                PlanNodeKind::Word { .. } => {}
                PlanNodeKind::Nominal(chain) if chain.tail == NominalTail::None => {
                    scan.agent_precedes = matches!(
                        chain.particles.last(),
                        Some(ParticleKind::Compound { passive: true, .. })
                    );
                    scan.ni_argument_in_clause = is_ni_argument(chain, tokens, &node.origin);
                }
                _ => return ControlFlow::Break(scan),
            }
            ControlFlow::Continue(scan)
        };
        nodes.compound_agent.over(nodes, step, CompoundAgentScan::join)
    }

    pub(super) fn ni_giver_is_honored_title(&self, tokens: &[Token]) -> bool {
        use grammar::nominal_chain::{NominalTail, ParticleKind};
        for node in self.state.nodes.iter().rev().take(AGENT_LOOKBACK_NODES) {
            match (node.kind(), &node.origin) {
                (PlanNodeKind::Predicate(_), _) => return false,
                (PlanNodeKind::Nominal(chain), PlanOrigin::Tokens(span))
                    if chain.tail == NominalTail::None
                        && chain.particles.last() == Some(&ParticleKind::Subject)
                        && tokens[span.end - 1].surface.as_ref() == "に" =>
                {
                    return tokens[span.start..span.end]
                        .iter()
                        .rev()
                        .find(|token| !token.is(pos::PARTICLE))
                        .is_some_and(crate::semantic_class::is_honored_title);
                }
                _ => {}
            }
        }
        false
    }

    pub(super) fn opinion_is_asked_after(&self, tokens: &[Token], agent_index: usize, segment: &Bunsetsu) -> bool {
        self.state.nodes[agent_index + 1..].iter().any(|node| {
            matches!(&node.origin, PlanOrigin::Tokens(span)
                if asks_opinion_content(&tokens[span.start..span.end], segment.content(tokens)))
        })
    }

    pub(super) fn subject_precedes_agent(&self, tokens: &[Token], agent_index: usize, opinion_asked: bool) -> bool {
        use grammar::nominal_chain::{NominalTail, ParticleKind};
        let mut crossed_predicate = false;
        for node in self.state.nodes[..agent_index].iter().rev().take(SUBJECT_LOOKBACK_NODES) {
            let PlanOrigin::Tokens(span) = &node.origin else {
                continue;
            };
            match node.kind() {
                PlanNodeKind::Layout(_) => {}
                PlanNodeKind::Punctuation { .. }
                    if span.end - span.start == 1
                        && matches!(
                            tokens[span.start].surface.as_ref(),
                            "。" | "!" | "?" | "「" | "」" | "『" | "』" | "(" | ")"
                        ) =>
                {
                    return false;
                }
                PlanNodeKind::Punctuation { .. } => {}
                PlanNodeKind::Nominal(chain)
                    if chain.tail == NominalTail::None && !tokens[span.start].is(pos::PARTICLE) =>
                {
                    let particle = chain.particles.last();
                    let adverbial_time = tokens[span.start..span.end]
                        .iter()
                        .take_while(|token| !token.is(pos::PARTICLE))
                        .last()
                        .is_some_and(|head| head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE));
                    let topic = !adverbial_time
                        && !opinion_asked
                        && matches!(particle, Some(ParticleKind::Topic | ParticleKind::QuoteTopic));
                    let same_clause_subject =
                        matches!(
                            particle,
                            Some(ParticleKind::Subject | ParticleKind::Additive | ParticleKind::AlsoIn)
                        );
                    if topic || (same_clause_subject && !crossed_predicate) {
                        return true;
                    }
                }
                PlanNodeKind::Predicate(_) => crossed_predicate = true,
                _ => {}
            }
        }
        false
    }

    pub(super) fn is_interrogative_agent(&self, tokens: &[Token], agent_index: usize) -> bool {
        let Some(PlanNode { origin: PlanOrigin::Tokens(span), .. }) = self.state.nodes.get(agent_index) else {
            return false;
        };
        tokens[span.start..span.end].first().is_some_and(|first| {
            semantic_class::has_exact_lemma(first, SemClass::WhPersonWhatLemma)
                && !tokens.get(span.start + 1).is_some_and(|next| next.surface.as_ref() == "か")
        })
    }

    pub(super) fn is_reflexive_agent(&self, tokens: &[Token], agent_index: usize) -> bool {
        let Some(PlanNode { origin: PlanOrigin::Tokens(span), .. }) = self.state.nodes.get(agent_index) else {
            return false;
        };
        tokens[span.start..span.end].first().is_some_and(|first| {
            semantic_class::has_sym(first.surface.sym(), SemClass::ReflexivePronoun)
                || semantic_class::has_base(&first.lemma, SemClass::ReflexivePronoun)
        })
    }

    pub(super) fn promote_agent_to_subject(&mut self, node_index: usize) {
        use grammar::nominal_chain::{FromSense, ParticleKind};
        let Some(PlanNodeKind::Nominal(chain)) =
            self.state.nodes.get_mut(node_index).map(PlanNode::kind_mut)
        else {
            return;
        };
        if let Some(last) = chain.particles.last_mut() {
            *last = match *last {
                ParticleKind::Dative { .. } | ParticleKind::From(FromSense::Person) => ParticleKind::Subject,
                kind @ (ParticleKind::TopicInPerson
                | ParticleKind::TopicFrom(FromSense::Person)
                | ParticleKind::AlsoInPerson
                | ParticleKind::AlsoFrom(FromSense::Person)) => {
                    grammar::nominal_chain::marker_particle(kind).unwrap_or(kind)
                }
                other => other,
            };
        }
    }

    pub(super) fn remark_object(&mut self, particle_token: usize, marking: grammar::nominal_chain::ParticleKind) {
        use grammar::nominal_chain::ParticleKind;
        let governed = self.state.nodes.iter_mut().rev().find(|node| {
            matches!(&node.origin, PlanOrigin::Tokens(span)
                if span.start <= particle_token && particle_token < span.end)
        });
        let Some(PlanNodeKind::Nominal(chain)) = governed.map(PlanNode::kind_mut) else {
            return;
        };
        if let Some(last) = chain.particles.last_mut()
            && *last == ParticleKind::Object
        {
            *last = marking;
        }
    }

    pub(super) fn person_marker_precedes(
        &self,
        tokens: &[Token],
        names_person: impl Fn(&[Token], &NormalizedSpan, &NominalChainMatch) -> bool,
    ) -> bool {
        for node in self.state.nodes.iter().rev().take(SECOND_PERSON_LOOKBACK_NODES) {
            let PlanOrigin::Tokens(span) = &node.origin else {
                continue;
            };
            match node.kind() {
                PlanNodeKind::Punctuation { .. } if ends_sentence_at(tokens, span) => return false,
                kind if bare_nominal(kind).is_some_and(|chain| names_person(tokens, span, chain)) => {
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    pub(super) fn agentive_adverbial_precedes(&self, tokens: &[Token]) -> bool {
        for node in self.state.nodes.iter().rev().take(AGENTIVE_LOOKBACK_NODES) {
            let PlanOrigin::Tokens(span) = &node.origin else {
                continue;
            };
            match node.kind() {
                PlanNodeKind::Predicate(_) => return false,
                PlanNodeKind::Punctuation { .. } if ends_sentence_at(tokens, span) => return false,
                _ if semantic_class::has_agentive_adverbial(&tokens[span.start..span.end]) => return true,
                _ => {}
            }
        }
        false
    }

    pub(super) fn object_precedes(&self, tokens: &[Token], segment: &Bunsetsu) -> bool {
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
        span.end == end
            && chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles.last() == Some(&grammar::nominal_chain::ParticleKind::Object)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VerbReading {
    Surface,
    GodanPotential,
    ShortCausative,
    LongCausative,
}

impl VerbReading {
    pub(super) fn absorbs_causative_aux(self) -> bool {
        self == Self::LongCausative
    }

    pub(super) fn layers_stem(self) -> bool {
        matches!(self, Self::GodanPotential | Self::ShortCausative)
    }
}

pub(super) fn short_causative_base(dictionary: &Dictionary, verb: &Token, function: &[Token]) -> Option<String> {
    if !(verb.is(pos::VERB) && verb.conjugation_type.is(ctype::GODAN_SA))
        || function.first().is_some_and(|aux| aux.is_passive_aux() || aux.is_causative_aux())
        || dictionary.lookup(verb.lemma.as_str(), "動詞").is_some()
    {
        return None;
    }
    let stem = crate::lemma::without_gloss_of(verb.lemma.sense_free()).strip_suffix('す')?;
    let irrealis = stem.chars().next_back()?;
    let dictionary_form = crate::token::godan_row_of_irrealis(irrealis)?.dictionary;
    let root = &stem[..stem.len() - irrealis.len_utf8()];
    (!root.is_empty() && verb.surface.starts_with(root)).then(|| format!("{root}{dictionary_form}"))
}

fn bare_nominal(kind: &PlanNodeKind) -> Option<&NominalChainMatch> {
    match kind {
        PlanNodeKind::Nominal(chain) if chain.tail == grammar::nominal_chain::NominalTail::None => Some(chain),
        _ => None,
    }
}

fn content_end(tokens: &[Token], span: &NormalizedSpan) -> usize {
    (span.start..span.end).find(|&i| tokens[i].is(pos::PARTICLE)).unwrap_or(span.end)
}

#[derive(Clone, Copy, Default)]
pub(super) struct CompoundAgentScan {
    pub(super) agent_precedes: bool,
    pub(super) ni_argument_in_clause: bool,
}

impl CompoundAgentScan {
    fn join(self, farther: Self) -> Self {
        Self {
            agent_precedes: self.agent_precedes || farther.agent_precedes,
            ni_argument_in_clause: self.ni_argument_in_clause || farther.ni_argument_in_clause,
        }
    }

    pub(super) fn ni_beside_agent(self) -> bool {
        self.agent_precedes && self.ni_argument_in_clause
    }
}

fn is_ni_argument(chain: &NominalChainMatch, tokens: &[Token], origin: &PlanOrigin) -> bool {
    let PlanOrigin::Tokens(span) = origin else {
        return false;
    };
    let content = &tokens[span.start..content_end(tokens, span)];
    matches!(chain.particles.last(), Some(grammar::nominal_chain::ParticleKind::Dative { .. }))
        && !grammar::nominal_chain::is_adverbial_ni_content(content)
}

fn ends_sentence_at(tokens: &[Token], span: &NormalizedSpan) -> bool {
    span.end - span.start == 1 && tokens[span.start].is_sentence_end_mark()
}

fn is_speaker_or_listener(tokens: &[Token], start: usize, end: usize) -> bool {
    let pronoun_only = end - start == 1
        || (end - start == 2
            && tokens[start + 1].is(pos::SUFFIX)
            && semantic_class::has_sym(tokens[start + 1].surface.sym(), SemClass::TachiDomoSurface));
    pronoun_only
        && tokens[start].is(pos::PRONOUN)
        && semantic_class::has_sym(tokens[start].surface.sym(), SemClass::PlanSpeakerListenerSurface)
}

fn marks_person(kind: &grammar::nominal_chain::ParticleKind) -> bool {
    use grammar::nominal_chain::{FromSense, ParticleKind};
    matches!(
        kind,
        ParticleKind::Dative { personal: true }
            | ParticleKind::TopicInPerson
            | ParticleKind::AlsoInPerson
            | ParticleKind::From(FromSense::Person)
            | ParticleKind::TopicFrom(FromSense::Person)
            | ParticleKind::AlsoFrom(FromSense::Person)
    )
}

pub(super) fn names_second_person(tokens: &[Token], span: &NormalizedSpan, chain: &NominalChainMatch) -> bool {
    use grammar::nominal_chain::{ParticleKind, is_second_person_content};
    chain
        .particles
        .last()
        .is_some_and(|kind| marks_person(kind) || matches!(kind, ParticleKind::Subject | ParticleKind::Topic))
        && is_second_person_content(&tokens[span.start..content_end(tokens, span)])
}

pub(super) fn names_third_person(tokens: &[Token], span: &NormalizedSpan, chain: &NominalChainMatch) -> bool {
    third_person_marked(tokens, span, chain)
        || third_person_subject_marked(tokens, span, chain)
        || third_person_named_ni(tokens, span, chain)
}

fn third_person_marked(tokens: &[Token], span: &NormalizedSpan, chain: &NominalChainMatch) -> bool {
    chain.particles.last().is_some_and(|kind| marks_person(kind) && !marks_topic_beside_ni(kind))
        && !is_speaker_or_listener(tokens, span.start, content_end(tokens, span))
}

fn marks_topic_beside_ni(kind: &grammar::nominal_chain::ParticleKind) -> bool {
    use grammar::nominal_chain::ParticleKind;
    matches!(kind, ParticleKind::TopicInPerson | ParticleKind::AlsoInPerson)
}

fn marker_names_person(tokens: &[Token], marker: usize) -> bool {
    use grammar::nominal_chain::{is_from_person, ni_particle_is_person};
    if tokens[marker].is_surface(pos::CASE_PARTICLE, "に") {
        ni_particle_is_person(tokens, marker)
    } else if tokens[marker].is_surface(pos::CASE_PARTICLE, "から") {
        is_from_person(tokens, marker, &tokens[marker - 1])
    } else {
        false
    }
}

fn third_person_subject_marked(tokens: &[Token], span: &NormalizedSpan, chain: &NominalChainMatch) -> bool {
    use grammar::nominal_chain::{ParticleKind, is_first_person_content, is_second_person_content};
    if !matches!(chain.particles.last(), Some(ParticleKind::Subject)) {
        return false;
    }
    let content_end = content_end(tokens, span);
    let content = &tokens[span.start..content_end];
    content_end > span.start
        && content_end < span.end
        && marker_names_person(tokens, content_end)
        && !is_first_person_content(content)
        && !is_second_person_content(content)
}

fn third_person_named_ni(tokens: &[Token], span: &NormalizedSpan, chain: &NominalChainMatch) -> bool {
    use grammar::nominal_chain::ParticleKind;
    matches!(chain.particles.last(), Some(ParticleKind::Dative { personal: false }))
        && is_named_third_person(&tokens[span.start..content_end(tokens, span)])
}
