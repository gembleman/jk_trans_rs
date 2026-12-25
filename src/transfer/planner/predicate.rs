use std::ops::ControlFlow;
use crate::token::{joined_surface, pos};
use jk_trans_core::sense_keys::DATO_GEUREOMYEON;
use super::*;
use crate::transfer::grammar::predicate_chain::ArgumentShift;
use crate::dictionary::CollocationVoicePhrase;

mod cessation;

type PredicateChain = grammar::predicate_chain::PredicateChainMatch;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ClauseLookback {
    Counterfactual,
    Barrier,
    Passable,
}

fn lookback_of_predicate(inflection: &inflection::Inflection) -> ClauseLookback {
    use ir::{Frame, Rel};
    match inflection.frames().as_slice() {
        [Frame::Relation(Rel::Counterfactual)] => ClauseLookback::Counterfactual,
        [Frame::Relation(Rel::And | Rel::Sequence)] => ClauseLookback::Passable,
        _ if inflection.is_plain_adnominal() => ClauseLookback::Passable,
        _ => ClauseLookback::Barrier,
    }
}

fn lookback_of(node: &PlanNode) -> ClauseLookback {
    match node.kind() {
        PlanNodeKind::Predicate(chain) => lookback_of_predicate(&chain.inflection),
        PlanNodeKind::Nominal(chain) => match &chain.tail {
            NominalTail::None => ClauseLookback::Passable,
            NominalTail::Copula(inflection) | NominalTail::Predicate(_, inflection) => {
                lookback_of_predicate(inflection)
            }
        },
        PlanNodeKind::Word { .. } | PlanNodeKind::ClosingBracketParticles(_) => ClauseLookback::Passable,
        PlanNodeKind::Punctuation { text, opening, .. } if *opening || is_closing_quotation(text) => {
            ClauseLookback::Passable
        }
        _ if host::is_pause_gap(node) => ClauseLookback::Passable,
        _ => ClauseLookback::Barrier,
    }
}

fn shifted_object_marking(shift: ArgumentShift) -> Option<grammar::nominal_chain::ParticleKind> {
    use grammar::nominal_chain::{FromSense, ParticleKind};
    match shift {
        ArgumentShift::ObjectToSubject { .. } => Some(ParticleKind::Subject),
        ArgumentShift::ObjectToSource { .. } => Some(ParticleKind::From(FromSense::Place)),
        ArgumentShift::AgentToSubject | ArgumentShift::Unchanged => None,
    }
}

fn is_plain_past_statement(inflection: &inflection::Inflection) -> bool {
    inflection.tense == inflection::Tense::Past
        && [ir::FrameEnding::DECLARATIVE, ir::FrameEnding::ASSERTIVE]
            .iter()
            .any(|mood| inflection.ending.same_shape(*mood))
}

fn opens_adjective_list(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let is_adjective = |token: &Token| token.is(pos::ADJECTIVE);
    let [adjective] = segment.content(tokens) else { return false };
    if !is_adjective(adjective) || !segment.function(tokens).is_empty() {
        return false;
    }
    let mut rest = &tokens[segment.function.end..];
    while let [comma, next, after @ ..] = rest {
        if !(comma.is(pos::COMMA) && is_adjective(next)) {
            return false;
        }
        if next.form.is(crate::ja_form::JaForm::Adnominal)
            && after.first().is_some_and(|noun| noun.is(pos::NOUN))
        {
            return true;
        }
        rest = &rest[2..];
    }
    false
}

pub(super) struct PredicateCall<'a> {
    tokens: &'a [Token],
    segment: &'a Bunsetsu,
    ctx: &'a NeighborContext<'a>,
    index: &'a mut usize,
}

struct ChainRead {
    chain: Option<PredicateChain>,
    collocation_noun: CollocationNoun,
    collocation_hit: bool,
    gaman_dekiru_used: bool,
}

const COLLOCATION_RULE: &str = grammar::nominal_chain::COLLOCATION_RULE;
const HONORED_DATIVE: &str = "께";
const GOAL_LOCATIVE: &str = "에";
const INDEFINITE_WHAT: &str = "뭔가";
const QUESTION_WHAT: &str = "뭐";
const EXCESS_ABSORBED_ADVERB: &str = "chain.excess_absorbed_adverb";
const MANNER_ATTRIBUTED_ADVERB: &str = "chain.manner_attributed_adverb";
const HA_ADVERBIAL: &str = "하게";
const MANNER_GLOSS_ENDINGS: [&str; 3] = [HA_ADVERBIAL, "히", "한"];
const HA_PREDICATE: &str = "하다";

pub(super) struct ChainEmit {
    chain: PredicateChain,
    collocation_noun: CollocationNoun,
    collocation_hit: bool,
    gaman_dekiru_used: bool,
    rule_id: &'static str,
    tag: NodeTag,
    effect: NodeEffect,
}

pub(super) type EmitFlow = ControlFlow<Dispatched, Box<ChainEmit>>;

fn drops_previous_node(call: &PredicateCall<'_>, emit: &ChainEmit) -> bool {
    call.ctx.suru_passive.is_some_and(|role| role.drop_previous)
        || (call.ctx.adverb_alone_before && emit.chain.stem.carries_adverb())
}

fn renders_excess(call: &PredicateCall<'_>, chain: &PredicateChain) -> bool {
    chain.stem.is_excess()
        && call.segment.content(call.tokens).iter().any(|token| {
            token.is(pos::VERB_NON_INDEPENDENT) && token.lemma.as_ref() == "過ぎる"
        })
}

fn is_excess_degree_adverb(run: &[Token]) -> bool {
    let [adverb, adverbial_tail @ ..] = run else {
        return false;
    };
    !adverb.is(pos::NOUN)
        && semantic_class::has_untagged(&adverb.lemma, SemClass::PcIntensifierDegreeAdverb)
        && adverbial_tail.iter().all(|token| {
            token.is_ni_case_or_copula() || token.is_surface(pos::BINDING_PARTICLE, "も")
        })
}

fn trailing_commas(tokens: &[Token], end: usize) -> std::ops::Range<usize> {
    let count = tokens.get(end..).map_or(0, |rest| {
        rest.iter().take_while(|token| token.is(pos::COMMA)).count()
    });
    end..end + count
}

fn is_punctuation_within(node: &PlanNode, range: &std::ops::Range<usize>) -> bool {
    matches!(node.kind(), PlanNodeKind::Punctuation { .. })
        && matches!(&node.origin, PlanOrigin::Tokens(origin)
            if range.start <= origin.start && origin.end <= range.end)
}

impl TransferPlanner<'_> {
    pub(super) fn quote_say_before(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
    ) -> Option<grammar::QuoteSay> {
        if !tokens[segment.span.start].is_say_verb() {
            return None;
        }
        quote::quote_say_of(tokens, self.state.nodes.last()?, segment.span.start)
    }

    pub(super) fn dispatch_predicate(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Dispatched {
        let gaman_carried = ctx.gaman.carried;
        if segment.kind != BunsetsuKind::Predicate {
            return Dispatched::DECLINED;
        }
        let spent = ctx.spent_by(segment.kind);
        let ctx = &*spent;
        let mut call = PredicateCall { tokens, segment, ctx, index };
        if let Some(dispatched) = self.try_verb_de_aru(&mut call) {
            return dispatched;
        }
        self.record_attempt(CENSUS_PREDICATE, segment, false);
        let read = self.read_predicate_chain(&call, gaman_carried);
        let Some(mut chain) = read.chain else {
            return self.retry_merged_predicate(call);
        };
        if opens_adjective_list(tokens, segment)
            && chain.inflection.ending.same_shape(ir::FrameEnding::DECLARATIVE)
        {
            chain.inflection.replace_ending(ir::relation(ir::Rel::And));
        }
        self.record_attempt(CENSUS_PREDICATE, segment, true);
        let emit = Box::new(ChainEmit {
            chain,
            collocation_noun: read.collocation_noun,
            collocation_hit: read.collocation_hit,
            gaman_dekiru_used: read.gaman_dekiru_used,
            rule_id: "chain.predicate",
            tag: NodeTag::ChainPredicate,
            effect: NodeEffect::Plain,
        });
        self.emit_predicate_chain(call, emit)
    }

    fn try_verb_de_aru(&mut self, call: &mut PredicateCall<'_>) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        let text = verb_de_aru_translation(tokens, segment, self.dictionary, call.ctx)?;
        self.record_attempt(CENSUS_PREDICATE, segment, segment.merged_from.is_some());
        let kind = PlanNodeKind::word(text);
        self.emit_segment(segment, index, kind, "lex.verb_de_aru");
        Some(Dispatched::DONE)
    }

    fn read_predicate_chain(&mut self, call: &PredicateCall<'_>, gaman_carried: bool) -> ChainRead {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let mut bunsetsu_ops = (self.options.trace
            || self.options.compete
            || self.options.chain_alt
            || self.options.dead_end)
            .then(Vec::new);
        let collocation = self.collocation_for(tokens, segment, ctx);
        if let Some((_, _, _, Some(line), _)) = &collocation {
            self.state.chain_trace_lines.push(line.clone());
        }
        let ask_stem = if collocation.is_none() {
            self.name_quote_stem(tokens, segment)
                .or_else(|| self.ukagau_stem(tokens, segment))
                .or_else(|| self.object_free_stem(tokens, segment, ctx))
        } else {
            None
        };
        let gaman_pending = gaman_carried;
        let gaman_dekiru_stem = (gaman_pending
            && matches!(segment.content(tokens), [verb] if verb.lemma.as_ref() == "出来る"))
        .then(|| crate::conjugate::Stem::new("있", crate::conjugate::PredKind::Existence));
        let gaman_dekiru_used = gaman_dekiru_stem.is_some();
        let suru_stem = if collocation.is_none() {
            gaman_dekiru_stem.or_else(|| self.suru_noun_collocation(tokens, segment))
        } else {
            None
        };
        self.clear_fail_reason();
        let passive_worded = collocation.as_ref().is_some_and(|(_, _, voice, _, _)| {
            matches!(voice, Some((crate::dictionary::CollocationVoice::Passive, ..)))
        });
        let collocation_ctx = NeighborContext {
            suru_passive: ctx.suru_passive.filter(|role| role.attach || !passive_worded),
            collocation_voice: collocation.as_ref().and_then(|(_, _, voice, _, _)| {
                voice.as_ref().map(|(voice, phrase, result_state, conj)| CollocationVoicePhrase {
                    voice: *voice,
                    phrase,
                    result_state: *result_state,
                    conj: *conj,
                })
            }),
            phrase_absorbs_causative: collocation
                .as_ref()
                .is_some_and(|(_, _, _, _, reading)| reading.absorbs_causative_aux()),
            ..ctx.clone()
        };
        let collocation_result = collocation
            .as_ref()
            .map(|(_, stem, _, _, _)| stem)
            .or(suru_stem.as_ref())
            .or(ask_stem.as_ref())
            .and_then(|stem| {
                interpret_collocation_chain(
                    tokens,
                    segment,
                    self.dictionary,
                    &collocation_ctx,
                    bunsetsu_ops.as_mut(),
                    stem,
                )
            });
        let collocation_result = collocation_result.filter(|chain| {
            !(chain.argument_shift == ArgumentShift::AgentToSubject
                && ctx.scope.agent_active_node.is_some_and(|node| node + 1 == self.state.nodes.len()))
        });
        let collocation_hit = collocation_result.is_some();
        if self.options.trace && collocation.is_some() && collocation_result.is_none() {
            self.state.collocation_fallthroughs.push(segment.span.start..segment.span.end);
        }
        let collocation_noun = collocation
            .as_ref()
            .filter(|_| collocation_result.is_some())
            .map_or(CollocationNoun::Kept, |(noun, _, _, _, _)| noun.clone());
        let chain = collocation_result.or_else(|| {
            fail_reason::clear();
            interpret_predicate_chain(tokens, segment, self.dictionary, ctx, bunsetsu_ops.as_mut())
        });
        if chain.is_none() {
            self.note_fail_reason(segment);
        }
        self.record_chain_ops(tokens, segment, bunsetsu_ops);
        ChainRead { chain, collocation_noun, collocation_hit, gaman_dekiru_used }
    }

    fn emit_predicate_chain(
        &mut self,
        mut call: PredicateCall<'_>,
        mut emit: Box<ChainEmit>,
    ) -> Dispatched {
        self.chain_adjustments(&call, &mut emit);
        let pending = match self.chain_placements(&mut call, emit) {
            EmitFlow::Continue(pending) => pending,
            EmitFlow::Break(dispatched) => return dispatched,
        };
        let ChainEmit { chain, rule_id, tag, effect, .. } = *pending;
        self.emit_segment_full(
            call.segment,
            call.index,
            PlanNodeKind::Predicate(chain),
            rule_id,
            tag,
            effect,
        );
        Dispatched::DONE
    }

    pub(super) fn honor_humble_dative(&mut self, call: &PredicateCall<'_>, _emit: &mut ChainEmit) {
        use crate::semantic_class::{self, SemClass};
        let content = call.segment.content(call.tokens);
        let Some((last, before)) = content.split_last() else {
            return;
        };
        let honorific_suru = before.first().is_some_and(Token::is_go_prefix)
            && last.is(pos::VERB_NON_INDEPENDENT)
            && semantic_class::has_exact_lemma(last, SemClass::SuruAuxLemma);
        let humble = honorific_suru
            || content
                .iter()
                .any(|token| semantic_class::has_base(&token.lemma, SemClass::HumbleAddresseeVerb));
        if !humble {
            return;
        }
        let Some(node_index) = self.honored_dative_node(call.tokens) else {
            return;
        };
        if let Some(PlanNodeKind::Nominal(chain)) =
            self.state.nodes.get_mut(node_index).map(PlanNode::kind_mut)
            && let Some(last) = chain.particles.last_mut()
        {
            *last = grammar::nominal_chain::ParticleKind::LikeText(HONORED_DATIVE);
        }
    }

    fn honored_title_node(
        &self,
        tokens: &[Token],
        marks_title_slot: impl Fn(&grammar::nominal_chain::ParticleKind) -> bool,
        is_title: impl Fn(&Token) -> bool,
    ) -> Option<usize> {
        use grammar::nominal_chain::NominalTail;
        for (index, node) in self.state.nodes.iter().enumerate().rev() {
            match (node.kind(), &node.origin) {
                (PlanNodeKind::Predicate(_), _) => return None,
                (PlanNodeKind::Punctuation { .. }, PlanOrigin::Tokens(span))
                    if tokens.get(span.start).is_some_and(|mark| !mark.is(pos::COMMA)) =>
                {
                    return None;
                }
                (PlanNodeKind::Nominal(chain), PlanOrigin::Tokens(span))
                    if chain.tail == NominalTail::None && chain.particles.last().is_some_and(&marks_title_slot) =>
                {
                    let head = tokens[span.start..span.end].iter().rev().find(|token| !token.is(pos::PARTICLE))?;
                    return is_title(head).then_some(index);
                }
                _ => {}
            }
        }
        None
    }

    fn honored_subject_title_node(&self, tokens: &[Token]) -> Option<usize> {
        use crate::semantic_class::{self, SemClass};
        use grammar::nominal_chain::ParticleKind;
        self.honored_title_node(
            tokens,
            |particle| matches!(particle, ParticleKind::Topic | ParticleKind::Subject),
            |head| head.is(pos::NOUN) && semantic_class::has_base(&head.lemma, SemClass::VocativeTitleNoun),
        )
    }

    pub(super) fn honor_subject_title(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        use crate::conjugate::{LexAux, PredOp};
        use crate::semantic_class::{self, SemClass};
        let honorific_layer = emit.chain.stem.layer_ops().iter().any(|op| {
            matches!(
                op,
                PredOp::Honorific
                    | PredOp::HonorificCome
                    | PredOp::BenefactiveHonorific
                    | PredOp::Lexical(LexAux::HonorificCome | LexAux::BenefactiveHonorific)
            )
        });
        let honorific_lexeme = call
            .segment
            .content(call.tokens)
            .iter()
            .any(|token| semantic_class::has_base(&token.lemma, SemClass::HonorificLexemeVerb));
        if !(honorific_layer || honorific_lexeme) {
            return;
        }
        let Some(node_index) = self.honored_subject_title_node(call.tokens) else {
            return;
        };
        if let Some(PlanNodeKind::Nominal(chain)) =
            self.state.nodes.get_mut(node_index).map(PlanNode::kind_mut)
            && let Some(word) = chain.words.last_mut()
            && !word.korean.ends_with('님')
        {
            word.push_text("님");
        }
    }

    pub(super) fn soften_direction_after_instrumental(
        &mut self,
        call: &PredicateCall<'_>,
        _emit: &mut ChainEmit,
    ) {
        use crate::semantic_class::{self, SemClass};
        let goal_motion = call
            .segment
            .content(call.tokens)
            .iter()
            .find(|token| token.is(pos::VERB))
            .is_some_and(|verb| semantic_class::has_base(&verb.lemma, SemClass::GoalMotionVerb));
        if !goal_motion {
            return;
        }
        if let Some(node_index) = self.direction_sharing_clause_with_instrumental() {
            self.replace_last_particle(node_index, grammar::nominal_chain::ParticleKind::LikeText(GOAL_LOCATIVE));
        }
    }

    fn direction_sharing_clause_with_instrumental(&self) -> Option<usize> {
        use grammar::nominal_chain::{NominalTail, ParticleKind};
        let mut direction = None;
        let mut instrumental = false;
        for (index, node) in self.state.nodes.iter().enumerate().rev() {
            if matches!(node.kind(), PlanNodeKind::Predicate(_)) || lookback_of(node) == ClauseLookback::Barrier {
                break;
            }
            if let PlanNodeKind::Nominal(chain) = node.kind()
                && chain.tail == NominalTail::None
            {
                match chain.particles.last() {
                    Some(ParticleKind::Direction) => direction = direction.or(Some(index)),
                    Some(ParticleKind::Instrumental) => instrumental = true,
                    _ => {}
                }
            }
        }
        direction.filter(|_| instrumental)
    }

    fn replace_last_particle(&mut self, node_index: usize, kind: grammar::nominal_chain::ParticleKind) {
        if let Some(PlanNodeKind::Nominal(chain)) =
            self.state.nodes.get_mut(node_index).map(PlanNode::kind_mut)
            && let Some(last) = chain.particles.last_mut()
        {
            *last = kind;
        }
    }

    fn honored_dative_node(&self, tokens: &[Token]) -> Option<usize> {
        use grammar::nominal_chain::ParticleKind;
        self.honored_title_node(
            tokens,
            |particle| *particle == ParticleKind::Dative { personal: true },
            crate::semantic_class::is_honored_title,
        )
    }

    fn mark_thing_done_as_object(&mut self, call: &PredicateCall<'_>) {
        use grammar::nominal_chain::{NominalTail, ParticleKind, is_thing_done_by_ability};
        let predicate = &call.tokens[call.segment.span.start..call.segment.span.end];
        for node in self.state.nodes.iter_mut().rev() {
            let PlanOrigin::Tokens(span) = &node.origin else { return };
            let span = span.clone();
            match node.kind_mut() {
                PlanNodeKind::Word { .. } | PlanNodeKind::Layout(_) => {}
                PlanNodeKind::Nominal(chain) if chain.tail != NominalTail::None => return,
                PlanNodeKind::Nominal(chain) if chain.particles == [ParticleKind::Subject] => {
                    let marked = &call.tokens[span.start..span.end];
                    let noun = match marked {
                        [noun @ .., ga] if ga.is_surface(pos::CASE_PARTICLE, "が") => noun,
                        _ => marked,
                    };
                    if is_thing_done_by_ability(noun, predicate) {
                        chain.particles = vec![ParticleKind::Object];
                    }
                    return;
                }
                PlanNodeKind::Nominal(chain)
                    if chain.particles == [ParticleKind::Topic]
                        || chain.particles.contains(&ParticleKind::Object)
                        || call.tokens[span.end - 1].is_surface(pos::CASE_PARTICLE, "に") =>
                {
                    return;
                }
                PlanNodeKind::Nominal(_) => {}
                _ => return,
            }
        }
    }

    pub(super) fn promote_shifted_argument(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        match emit.chain.argument_shift {
            ArgumentShift::AgentToSubject => {
                if let Some(node_index) = call.ctx.scope.agent_active_node {
                    self.promote_agent_to_subject(node_index);
                }
            }
            shift @ (ArgumentShift::ObjectToSubject { particle_token }
            | ArgumentShift::ObjectToSource { particle_token }) => {
                if let Some(marking) = shifted_object_marking(shift) {
                    self.remark_object(particle_token, marking);
                }
            }
            ArgumentShift::Unchanged if emit.chain.stem.states_plain_ability() => {
                self.mark_thing_done_as_object(call);
            }
            ArgumentShift::Unchanged => {}
        }
    }

    pub(super) fn presume_after_counterfactual(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        let inflection = &mut emit.chain.inflection;
        let asks = call.ctx.next.punct.punct_run_has_question;
        let near_miss = has_conjecture_head(call.tokens, call.segment);
        let presumable = !asks && !near_miss && is_plain_past_statement(inflection);
        if presumable && self.counterfactual_governs_next_clause() {
            inflection.replace_ending(ir::FrameEnding::PRESUMED);
            let stem = &mut emit.chain.stem;
            if let Some(perfect) = stem.without_outer_layer(crate::layer::LayerOp::Progressive) {
                *stem = perfect.with_focus(stem.focus);
            }
        }
    }

    fn counterfactual_governs_next_clause(&self) -> bool {
        let nodes = &self.state.nodes;
        let step = |node: &PlanNode| match lookback_of(node) {
            ClauseLookback::Passable => ControlFlow::Continue(None),
            reached => ControlFlow::Break(Some(reached)),
        };
        nodes.clause.over(nodes, step, Option::or) == Some(ClauseLookback::Counterfactual)
    }

    pub(super) fn soften_ii_after_da_to(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        let (tokens, segment) = (call.tokens, call.segment);
        let chain = &mut emit.chain;
        let after_da_to_conjunction = segment.span.start > 0
            && tokens[segment.span.start - 1].lemma.as_ref() == DATO_GEUREOMYEON;
        if (after_da_to_conjunction || self.follows_da_to_condition(tokens, segment))
            && chain.stem.is_bare()
            && chain.stem.has_source_lemma(&["良い"])
            && chain.inflection.tense == inflection::Tense::NonPast
            && chain.inflection.polarity == inflection::Polarity::Affirmative
            && (chain.inflection.is_bare_final() || ir::is_connective(chain.inflection.ending))
        {
            chain.stem = crate::conjugate::Stem::new("좋겠", crate::conjugate::PredKind::Existence);
        }
    }

    pub(super) fn drop_past_before_hou(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        let chain = &mut emit.chain;
        if call.ctx.pair.hou_next()
            && chain.inflection.is_plain_adnominal()
            && !chain.stem.outer_is_honorific_come()
        {
            chain.inflection.tense = inflection::Tense::NonPast;
        }
    }

    pub(super) fn prefix_comparative_after_hou(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        let predicate_start = call.segment.content.start;
        if call.ctx.prev.previous_hou
            && grammar::nominal_chain::comparative_prefix_applies(call.tokens, predicate_start)
        {
            emit.chain.stem.insert_prefix("더 ");
        }
    }

    pub(super) fn absorb_degree_adverb_into_excess(
        &mut self,
        call: &PredicateCall<'_>,
        emit: &mut ChainEmit,
    ) {
        if !renders_excess(call, &emit.chain) {
            return;
        }
        for span in call.ctx.prev.lazy.dependent_spans() {
            if !call.tokens.get(span.start..span.end).is_some_and(is_excess_degree_adverb) {
                continue;
            }
            let Some(adverb) = self.state.nodes.iter().rposition(|node| {
                matches!(&node.origin, PlanOrigin::Tokens(origin) if *origin == span)
            }) else {
                continue;
            };
            let commas = trailing_commas(call.tokens, span.end);
            for (offset, node) in self.state.nodes[adverb..].iter_mut().enumerate() {
                if offset == 0 || is_punctuation_within(node, &commas) {
                    let vacated = PlanNodeKind::Layout(String::new());
                    node.rewrite(vacated, EXCESS_ABSORBED_ADVERB, NodeTag::Other);
                }
            }
        }
    }

    pub(super) fn attribute_manner_before_suru(
        &mut self,
        call: &PredicateCall<'_>,
        emit: &mut ChainEmit,
    ) {
        let start = call.segment.content.start;
        let [suru] = call.segment.content(call.tokens) else {
            return;
        };
        let attributes = suru.is_suru_verb()
            && matches!(call.segment.function(call.tokens), [ta] if ta.lemma.as_ref() == "た")
            && emit.chain.inflection.is_plain_adnominal()
            && start.checked_sub(1).is_some_and(|at| call.tokens[at].is_surface(pos::CASE_PARTICLE, "と"));
        if !attributes {
            return;
        }
        let Some(node) = self.state.nodes.last_mut().filter(|node| {
            matches!(&node.origin, PlanOrigin::Tokens(origin) if origin.end == start)
        }) else {
            return;
        };
        let PlanNodeKind::Nominal(manner) = node.kind() else {
            return;
        };
        let [word] = manner.words.as_slice() else {
            return;
        };
        let Some(root) = MANNER_GLOSS_ENDINGS.iter().find_map(|ending| word.korean.strip_suffix(ending))
        else {
            return;
        };
        if !crate::hada_verb::is_basic_hada_adjective(root, "") {
            return;
        }
        let made_into_state = start.checked_sub(2).is_some_and(|at| {
            let state = &call.tokens[at];
            state.is(pos::ADJECTIVAL_NOUN_LIKE) && !state.is(pos::ADJECTIVAL_NOUN_TARI)
        });
        if made_into_state {
            let adverbial = format!("{root}{HA_ADVERBIAL}");
            node.rewrite(PlanNodeKind::word(adverbial), MANNER_ATTRIBUTED_ADVERB, NodeTag::Other);
            return;
        }
        let described = format!("{root}{HA_PREDICATE}");
        let kind = crate::conjugate::PredKind::Descriptive;
        let Some(stem) = crate::conjugate::Stem::from_dictionary_form(&described, kind) else {
            return;
        };
        emit.chain.stem = stem;
        emit.chain.inflection.tense = inflection::Tense::NonPast;
        let vacated = PlanNodeKind::Layout(String::new());
        node.rewrite(vacated, MANNER_ATTRIBUTED_ADVERB, NodeTag::Other);
    }

    pub(super) fn mark_absent_adverbial(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        let becomes = call
            .ctx
            .next
            .content_first_token
            .is_some_and(|verb| verb.is(pos::VERB) && verb.lemma.as_ref() == "成る");
        if !emit.gaman_dekiru_used && !becomes {
            return;
        }
        let chain = &mut emit.chain;
        if emit.gaman_dekiru_used {
            chain.inflection.set_rule("chain.gaman_dekiru");
        }
        if chain.inflection.ending.same_shape(ir::FrameEnding::ADVERBIAL)
            && chain.inflection.polarity == inflection::Polarity::Negative
            && inflection::negate_stem(&chain.stem).outer_negate_kind()
                == Some(crate::conjugate::NegKind::Existence)
        {
            chain.inflection.replace_ending(ir::FrameEnding::ADVERBIAL_ABSENT);
        }
    }

    pub(super) fn analyze_negation_after_degree_adverb(
        &mut self,
        call: &PredicateCall<'_>,
        emit: &mut ChainEmit,
    ) {
        let chain = &mut emit.chain;
        let merged_negation = chain.inflection.polarity == inflection::Polarity::Negative
            && inflection::negate_stem(&chain.stem).outer_negate_kind()
                == Some(crate::conjugate::NegKind::AdjEopt);
        if merged_negation && self.previous_node_is_negative_degree_adverb(call.tokens, call.segment) {
            chain.stem = inflection::negate_stem_analytic_layered(&chain.stem);
            chain.inflection.polarity = inflection::Polarity::Affirmative;
        }
    }

    fn previous_node_is_negative_degree_adverb(&self, tokens: &[Token], segment: &Bunsetsu) -> bool {
        let Some(PlanNode { origin: PlanOrigin::Tokens(span), .. }) = self.state.nodes.last() else {
            return false;
        };
        let surface = joined_surface(&tokens[span.start..span.end]);
        self.line.adjoins(span, &segment.span)
            && crate::semantic_class::has(&surface, crate::semantic_class::SemClass::NegativeDegreeAdverb)
    }

    pub(super) fn ask_what_in_question(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        if emit.chain.inflection.final_mood() != Some(ir::FinalMood::Question)
            || self.line.gap_before(call.segment.span.start)
        {
            return;
        }
        if let Some(PlanNodeKind::Nominal(chain)) =
            self.state.nodes.last_mut().map(PlanNode::kind_mut)
            && chain.tail == NominalTail::None
            && chain.particles.is_empty()
            && let [word] = chain.words.as_mut_slice()
            && word.korean == INDEFINITE_WHAT
        {
            word.korean = QUESTION_WHAT.to_owned();
        }
    }

    pub(super) fn negate_after_nan_tomo(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        let (tokens, segment) = (call.tokens, call.segment);
        if !self.previous_node_is_nan_tomo(segment) {
            return;
        }
        let chain = &mut emit.chain;
        let negated_think = chain.stem.is_bare()
            && chain.stem.has_source_lemma(&["思う"])
            && chain.inflection.polarity == inflection::Polarity::Negative;
        let is_nai = segment.content(tokens).last().is_some_and(|t| t.lemma_untagged() == "無い");
        if negated_think || is_nai {
            chain.stem.text = "않".to_string();
            chain.stem.reset_layers();
            chain.stem.kind = crate::conjugate::PredKind::Descriptive;
            chain.inflection.polarity = inflection::Polarity::Affirmative;
        }
    }

    pub(super) fn note_chain_unknowns(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        for surface in &emit.chain.unknown {
            self.note_unknown(surface, call.segment.span.start);
        }
    }

    pub(super) fn apply_suru_passive_role(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        let Some(role) = call.ctx.suru_passive else {
            return;
        };
        if role.quoted
            && let Some(node) = self.state.nodes.last_mut()
        {
            node.set_kind(PlanNodeKind::QuotedJosa {
                with_coda: "으로",
                without_coda: "로",
            });
        }
        if let Some(text) = role.previous_text
            && let Some(node) = self.state.nodes.last_mut()
        {
            node.rewrite(PlanNodeKind::word(text), "lex.suru_passive", NodeTag::Other);
            node.effect = NodeEffect::Plain;
        }
        if role.attach {
            emit.rule_id = RULE_SURU_PASSIVE_ATTACH;
            emit.tag = NodeTag::Other;
            emit.effect = NodeEffect::AttachToPrevious;
        }
    }

    pub(super) fn place_sou_iwarete_idiom(
        &mut self,
        call: &mut PredicateCall<'_>,
        emit: Box<ChainEmit>,
    ) -> EmitFlow {
        let (tokens, segment) = (call.tokens, call.segment);
        if !emit.chain.stem.is_idiom() {
            return EmitFlow::Continue(emit);
        }
        let start = self
            .take_sou_before(tokens, segment)
            .unwrap_or(segment.span.start);
        if start == segment.span.start {
            self.handle_gap_before(start);
        }
        let span = NormalizedSpan::new(start, segment.span.end);
        self.push_node(
            PlanOrigin::Tokens(span),
            PlanNodeKind::word("그러고 보니"),
            "idiom.sou_iwarete_miru",
        );
        *call.index = segment.span.end;
        EmitFlow::Break(Dispatched::DONE)
    }

    pub(super) fn place_nominal_copula_head(
        &mut self,
        call: &mut PredicateCall<'_>,
        emit: Box<ChainEmit>,
    ) -> EmitFlow {
        let segment = call.segment;
        let index = &mut *call.index;
        let Some(nominal) = emit.chain.nominal_copula_head() else {
            return EmitFlow::Continue(emit);
        };
        let ChainEmit { collocation_noun, .. } = *emit;
        match collocation_noun {
            CollocationNoun::Merged { start } => {
                self.push_collocation_node(start, segment, PlanNodeKind::Nominal(nominal));
                *index = segment.span.end;
                return EmitFlow::Break(Dispatched::DONE);
            }
            CollocationNoun::Split(split) => self.rewrite_split_noun(&split),
            CollocationNoun::Kept => {}
        }
        self.emit_segment(
            segment,
            index,
            PlanNodeKind::Nominal(nominal),
            grammar::predicate_chain::HEAD_NOMINAL_JA_TAIL_RULE,
        );
        EmitFlow::Break(Dispatched::DONE)
    }

    pub(super) fn place_dou_natteiru(
        &mut self,
        call: &mut PredicateCall<'_>,
        emit: Box<ChainEmit>,
    ) -> EmitFlow {
        let segment = call.segment;
        let index = &mut *call.index;
        if emit.chain.stem.text != grammar::predicate_chain::DOU_NARU_STEM
            || emit.chain.stem.kind != crate::conjugate::PredKind::Copula
        {
            return EmitFlow::Continue(emit);
        }
        let chain = emit.chain;
        let nominal = grammar::nominal_chain::NominalChainMatch {
            model_kept_genitive: false,
            spoken_drops_genitive: false,
            effect: grammar::nominal_chain::ChainEffect::Plain,
            words: vec![
                grammar::nominal_chain::NominalWord::plain(
                    grammar::predicate_chain::DOU_NARU_STEM,
                    "idiom.dou_natteiru",
                )
                .with_kind(grammar::nominal_chain::WordKind::DouNaru),
            ],
            particles: Vec::new(),
            tail: grammar::nominal_chain::NominalTail::Copula(chain.inflection),
            rule_id: "idiom.dou_natteiru",
        };
        self.emit_segment(
            segment,
            index,
            PlanNodeKind::Nominal(nominal),
            "idiom.dou_natteiru",
        );
        EmitFlow::Break(Dispatched::DONE)
    }

    pub(super) fn place_collocation(
        &mut self,
        call: &mut PredicateCall<'_>,
        mut emit: Box<ChainEmit>,
    ) -> EmitFlow {
        match emit.collocation_noun {
            CollocationNoun::Merged { start } => {
                let kind = PlanNodeKind::Predicate(emit.chain);
                self.push_collocation_node(start, call.segment, kind);
                *call.index = call.segment.span.end;
                EmitFlow::Break(Dispatched::DONE)
            }
            CollocationNoun::Split(ref mut split) => {
                if let Some(marking) = shifted_object_marking(emit.chain.argument_shift) {
                    split.remark_object(marking);
                }
                self.rewrite_split_noun(split);
                EmitFlow::Continue(emit)
            }
            CollocationNoun::Kept => EmitFlow::Continue(emit),
        }
    }

    fn push_collocation_node(&mut self, start: usize, segment: &Bunsetsu, kind: PlanNodeKind) {
        self.pop_nodes_from(start);
        let merged = NormalizedSpan::new(start, segment.span.end);
        self.push_node(PlanOrigin::Tokens(merged), kind, COLLOCATION_RULE);
        if let Some(node) = self.state.nodes.last_mut() {
            node.predicate_head = Some(segment.span.start);
        }
    }

    fn rewrite_split_noun(&mut self, split: &SplitNoun) {
        let Some(node) = self.state.nodes.iter_mut().rev().find(|node| {
            matches!(&node.origin, PlanOrigin::Tokens(span) if span.start == split.start)
        }) else {
            return;
        };
        let PlanNodeKind::Nominal(chain) = node.kind_mut() else {
            return;
        };
        let realized = split.realized_particles(&chain.particles);
        let [word] = chain.words.as_mut_slice() else {
            return;
        };
        let replaced_unknown = word.unknown.then(|| word.korean.clone());
        *word = grammar::nominal_chain::NominalWord::plain(split.noun.clone(), COLLOCATION_RULE)
            .with_kind(grammar::nominal_chain::WordKind::Dictionary)
            .with_source(split.row_key.clone(), split.via);
        word.realized_particles = realized;
        if let Some(surface) = replaced_unknown {
            self.forget_unknown(&surface, split.start);
        }
    }

    pub(super) fn place_drop_previous_merge(
        &mut self,
        call: &mut PredicateCall<'_>,
        emit: Box<ChainEmit>,
    ) -> EmitFlow {
        if drops_previous_node(call, &emit)
            && let Some(PlanNode { origin: PlanOrigin::Tokens(span), .. }) = self.state.nodes.pop()
        {
            return self.merge_into_popped(call, span, emit);
        }
        EmitFlow::Continue(emit)
    }

    pub(super) fn adopt_comma_desu_ending(
        &mut self,
        call: &mut PredicateCall<'_>,
        mut emit: Box<ChainEmit>,
    ) -> EmitFlow {
        if let Some(close) = call.ctx.next.comma_desu_follows() {
            let chain = &mut emit.chain;
            let ending = chain.inflection.ending;
            if ending.same_shape(ir::FrameEnding::DECLARATIVE)
                || (close.renyou && ir::is_relation(ending, ir::Rel::And))
            {
                chain.inflection.replace_ending(ir::FrameEnding::ASSERTIVE);
                chain.inflection.polite = false;
                if close.past {
                    chain.inflection.tense = inflection::Tense::Past;
                }
                if close.negative {
                    chain.inflection.polarity = inflection::Polarity::Negative;
                }
            }
        }
        EmitFlow::Continue(emit)
    }

    fn merge_into_popped(
        &mut self,
        call: &mut PredicateCall<'_>,
        popped: NormalizedSpan,
        emit: Box<ChainEmit>,
    ) -> EmitFlow {
        let merged = NormalizedSpan::new(popped.start, call.segment.span.end);
        self.push_node_full(
            PlanOrigin::Tokens(merged),
            PlanNodeKind::Predicate(emit.chain),
            emit.rule_id,
            emit.tag,
            emit.effect,
        );
        *call.index = call.segment.span.end;
        EmitFlow::Break(Dispatched::DONE)
    }

    fn retry_merged_predicate(&mut self, call: PredicateCall<'_>) -> Dispatched {
        let PredicateCall { tokens, segment, ctx, index } = call;
        let Some(originals) = &segment.merged_from else {
            return Dispatched::DECLINED;
        };
        if self.retry.final_ {
            return Dispatched::DECLINED;
        }
        trace_merged_retry(MergedRetryPath::Predicate, MergedRetryStep::Enter, segment);
        if let Some(attempt) = self.retry_merged_as_whole(tokens, segment, ctx, index) {
            trace_merged_retry(MergedRetryPath::Predicate, MergedRetryStep::WholeAdopted, segment);
            return Dispatched::done(attempt);
        }
        let follow_pieces = bunsetsu::follow_over_first_piece(tokens, segment, self.dictionary);
        let pieces_step = if follow_pieces.is_some() {
            MergedRetryStep::FollowPieces
        } else {
            MergedRetryStep::OriginalPieces
        };
        trace_merged_retry(MergedRetryPath::Predicate, pieces_step, segment);
        let pieces = follow_pieces.as_deref().unwrap_or(originals);
        Dispatched::done(self.retry_merged(tokens, pieces, ctx, None, index))
    }
}
