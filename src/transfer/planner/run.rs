use crate::token::pos;
use crate::transfer::inflection::{Inflection, InflectionRole};
use jk_trans_rules_ir::generate_schema::TameReading;
use super::voice::{
    agent_belongs_to_outer_verb, names_second_person, names_third_person, told_as_experience,
};
use super::*;

pub(crate) use jk_trans_core::transfer::line_facts::LineFacts;

const RULE_SOUND_PHRASE: &str = "lex.sound_phrase";
const RULE_WORD_DRAWL: &str = "lex.word_drawl";

#[derive(Default)]
struct LineCarry {
    wonder_after: Option<(usize, WonderIdiom)>,
    tame_after: Option<(usize, TameReading)>,
    previous_carry: Option<(usize, SegmentCarry)>,
    gaman_pending: bool,
    ha_mo_after: Option<usize>,
    ha_mo_stative: bool,
    pending_say: Vec<quote::PendingSay>,
}

impl LineCarry {
    fn reset_at_event(&mut self, segment_index: usize) {
        self.previous_carry = Some((segment_index, SegmentCarry::NONE));
        self.wonder_after = None;
        self.tame_after = None;
        self.ha_mo_after = None;
        self.ha_mo_stative = false;
        self.gaman_pending = false;
    }

    fn adjacent_carry(&self, segment_index: usize) -> Option<(usize, SegmentCarry)> {
        self.previous_carry
            .as_ref()
            .filter(|&&(previous, _)| previous + 1 == segment_index)
            .map(|(previous, carry)| (*previous, *carry))
    }
}

struct SegmentSite<'f> {
    facts: &'f LineFacts<'f>,
    segment: &'f Bunsetsu,
    segment_index: usize,
    adjacent_carry: Option<(usize, SegmentCarry)>,
}

impl<'a> TransferPlanner<'a> {
    pub(in crate::transfer) fn run(&mut self, facts: &LineFacts<'a>) {
        let tokens = facts.tokens;
        let mut carry = LineCarry::default();
        let mut index = 0;
        for segment in facts.segments.iter().filter(|segment| segment.event().is_none()) {
            self.absorb_interior_events(&segment.span);
        }
        for segment_index in 0..facts.segments.len() {
            let segment = &facts.segments[segment_index];
            if let Some(event) = segment.event() {
                if index == segment.span.start {
                    self.emit_boundary_event(index, event);
                    carry.reset_at_event(segment_index);
                }
                continue;
            }
            if index >= tokens.len() {
                break;
            }
            if index >= segment.span.end {
                continue;
            }
            let placed_at_start = index == segment.span.start
                && (self.place_sound_phrase(&mut index) || self.place_word_drawl(&mut index));
            if placed_at_start && index >= segment.span.end {
                continue;
            }
            if index > segment.span.start {
                self.consume_remainder(tokens, segment, &mut index, &mut carry);
                continue;
            }
            let site = SegmentSite {
                facts,
                segment,
                segment_index,
                adjacent_carry: carry.adjacent_carry(segment_index),
            };
            let ctx = self.segment_context(&site, &mut carry);
            let nodes_before = self.state.nodes.len();
            let segment_carry = self.dispatch_bunsetsu(tokens, segment, &ctx, &mut index);
            self.settle_segment(&site, &mut carry, nodes_before, index, segment_carry);
            if index < segment.span.end {
                self.consume_remainder(tokens, segment, &mut index, &mut carry);
            }
        }
        let tail_from = self.state.nodes.len();
        while index < tokens.len() {
            index += self.consume(tokens, index);
        }
        self.settle_quote(tokens, tail_from, usize::MAX, &mut carry.pending_say);
    }

    fn place_word_drawl(&mut self, index: &mut usize) -> bool {
        if !is_silent_drawl(self.line, *index) {
            return false;
        }
        let cut_marks = self.line.tokens()[*index + 1..]
            .iter()
            .take_while(|token| matches!(token.surface.as_ref(), "っ" | "ッ"))
            .count();
        let span = NormalizedSpan::new(*index, *index + 1 + cut_marks);
        let silent = PlanNodeKind::Layout(String::new());
        self.emit_span(index, span, silent, (RULE_WORD_DRAWL, NodeTag::Other));
        true
    }

    fn place_sound_phrase(&mut self, index: &mut usize) -> bool {
        let Some((end, korean)) = sound_phrase_at(self.line, *index) else {
            return false;
        };
        let span = NormalizedSpan::new(*index, end);
        self.emit_span(index, span, PlanNodeKind::word(korean), (RULE_SOUND_PHRASE, NodeTag::Other));
        true
    }

    fn consume_remainder(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        index: &mut usize,
        carry: &mut LineCarry,
    ) {
        let overshoot_rule = self.state.nodes.last().map_or("-", |node| node.rule_id());
        let remainder_from = *index;
        let consumed_from = self.state.nodes.len();
        self.consume_through(tokens, &segment.span, index);
        self.settle_quote(tokens, consumed_from, *index, &mut carry.pending_say);
        self.record_remainder(tokens, segment, overshoot_rule, remainder_from, *index);
    }

    fn record_remainder(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        rule: &'static str,
        from: usize,
        to: usize,
    ) {
        if !(self.options.census || self.options.trace) {
            return;
        }
        let surfaces = tokens
            .get(from..to)
            .unwrap_or_default()
            .iter()
            .map(|token| token.surface.to_string())
            .collect();
        self.record_attempt(census_kind_of(segment.kind), segment, segment.merged_from.is_some());
        self.record_failure(tokens, segment, FailReason::Remainder { rule, surfaces });
    }

    fn segment_context<'f>(
        &self,
        site: &SegmentSite<'f>,
        carry: &mut LineCarry,
    ) -> NeighborContext<'f>
    where
        'a: 'f,
    {
        let facts = site.facts;
        let mut ctx = neighbor_context(
            facts.tokens,
            &facts.segments,
            &facts.heads,
            &facts.flags,
            self.line_cues,
            site.segment_index,
            facts.origins,
            self.dictionary,
        );
        ctx.compete = self.options.compete;
        ctx.chain_alt = self.options.chain_alt;
        ctx.prev.previous_wonder = carry
            .wonder_after
            .filter(|&(framed_at, _)| framed_at == site.segment_index)
            .map(|(_, idiom)| idiom);
        self.fill_koto_and_tame_roles(site, carry, &mut ctx);
        self.fill_scope_cues(site, &mut ctx);
        self.fill_reading_roles(site, &mut ctx);
        self.fill_carried_cues(site, carry, &mut ctx);
        self.fill_lexical_de_mo_clause(site, &mut ctx);
        ctx
    }

    fn fill_lexical_de_mo_clause<'f>(&self, site: &SegmentSite<'f>, ctx: &mut NeighborContext<'f>) {
        let facts = site.facts;
        let (tokens, segments) = (facts.tokens, &facts.segments[..]);
        let (dictionary, head) = (self.dictionary, site.segment_index);
        ctx.pair.lexical_de_mo_clause = lexical_de_mo_clause(dictionary, tokens, segments, head);
        if let Some(previous) = head.checked_sub(1)
            && lexical_de_mo_clause(dictionary, tokens, segments, previous)
        {
            ctx.prev.previous_de_mo_clause = None;
        }
    }

    fn fill_koto_and_tame_roles<'f>(
        &self,
        site: &SegmentSite<'f>,
        carry: &LineCarry,
        ctx: &mut NeighborContext<'f>,
    ) {
        let facts = site.facts;
        let role_site = RoleSite {
            flags: &facts.flags,
            tokens: facts.tokens,
            origins: facts.origins,
            segments: &facts.segments[..],
        };
        let pair_carry =
            PairCarry::before(site.segment_index, carry.tame_after, site.adjacent_carry);
        fill_head_pairs(ctx, role_site, site.segment_index, pair_carry);
    }

    fn fill_scope_cues<'f>(&self, site: &SegmentSite<'f>, ctx: &mut NeighborContext<'f>) {
        let facts = site.facts;
        let (tokens, segment) = (facts.tokens, site.segment);
        ctx.adverb_alone_before = segment.kind == BunsetsuKind::Predicate
            && self.previous_node_is_adverb_alone(tokens, segment, ctx.previous_content_last_token);
        ctx.before = grammar::BeforeCues::new(ctx.prev.lazy);
        ctx.scope.object_before = self.object_precedes(tokens, segment);
        ctx.scope.agentive_adverbial_before = self.agentive_adverbial_precedes(tokens);
        let compound = self.compound_agent_scan(tokens);
        let agent = self
            .agent_ni_precedes(tokens, segment)
            .filter(|found| !agent_belongs_to_outer_verb(tokens, segment, found));
        let chain_agent = agent.filter(|found| !found.source_argument && !compound.agent_precedes);
        ctx.suru_passive = grammar::predicate_chain::suru_passive_role(
            tokens,
            &facts.segments,
            site.segment_index,
            chain_agent.map(|found| found.particle_token),
        )
        .filter(|role| self.previous_node_fits_suru_passive(segment, role.quoted));
        ctx.scope.agent_ni_before = chain_agent.is_some();
        ctx.scope.agent_particle_token = chain_agent.map(|found| found.particle_token);
        ctx.scope.causee_ni_before = self.causee_ni_precedes(tokens);
        ctx.scope.compound_agent_before = compound.agent_precedes;
        ctx.scope.ni_beside_compound_agent = compound.ni_beside_agent();
        ctx.scope.result_before = self.result_complement_precedes(tokens, segment);
        ctx.scope.agent_ni_honored = self.ni_giver_is_honored_title(tokens);
        ctx.scope.agent_active_node = chain_agent
            .filter(|found| {
                let opinion_asked = self.opinion_is_asked_after(tokens, found.index, segment);
                !found.person_object
                    && !found.organization
                    && !told_as_experience(tokens, segment)
                    && (opinion_asked || !self.is_interrogative_agent(tokens, found.index))
                    && !self.is_reflexive_agent(tokens, found.index)
                    && !self.subject_precedes_agent(tokens, found.index, opinion_asked)
            })
            .map(|found| found.index);
        ctx.scope.agent_active_dative = ctx.scope.agent_active_node.is_some_and(|node| {
            matches!(
                self.state.nodes.get(node).map(PlanNode::kind),
                Some(PlanNodeKind::Nominal(chain))
                    if matches!(chain.particles.last(), Some(grammar::nominal_chain::ParticleKind::Dative { .. }))
            )
        });
        ctx.scope.agent_active_first_person = ctx.scope.agent_active_node.is_some_and(|node| {
            matches!(
                self.state.nodes.get(node),
                Some(PlanNode { origin: PlanOrigin::Tokens(span), .. })
                    if tokens[span.start].is(pos::PRONOUN) && tokens[span.start].is_first_person_or_self_surface()
            )
        });
        ctx.pair.kikareru = self.kikareru_reading(tokens, segment, agent);
        ctx.prev.quote_say = self.quote_say_before(tokens, segment);
        ctx.scope.third_person_ni_person_before = self.person_marker_precedes(tokens, names_third_person);
        ctx.scope.second_person_ni_before = self.person_marker_precedes(tokens, names_second_person);
        ctx.scope.lazy = ctx.prev.lazy;
    }

    fn fill_reading_roles<'f>(&self, site: &SegmentSite<'f>, ctx: &mut NeighborContext<'f>) {
        let facts = site.facts;
        let (tokens, segments) = (facts.tokens, &facts.segments[..]);
        let segment_index = site.segment_index;
        let roles = RoleSite { flags: &facts.flags, tokens, origins: facts.origins, segments };
        ctx.pair.lazy = ctx.prev.lazy;
        ctx.prev.previous_hou = site.adjacent_carry.is_some_and(|(_, carry)| carry.hou.onto(false));
        ctx.prev.previous_contrast_focus =
            site.adjacent_carry.is_some_and(|(_, carry)| carry.contrast_focus.onto(false));
        ctx.pair.de_mo = roles.de_mo(segment_index);
        let carried = site.adjacent_carry.and_then(|(_, carry)| carry.de_mo.onto(None));
        ctx.prev.previous_de_mo = carried.or_else(|| {
            follows_also_existence(tokens, segments, segment_index).then_some(DeMoRole::Also)
        });
    }

    fn fill_carried_cues<'f>(
        &self,
        site: &SegmentSite<'f>,
        carry: &mut LineCarry,
        ctx: &mut NeighborContext<'f>,
    ) {
        let facts = site.facts;
        let (tokens, segment, segment_index) = (facts.tokens, site.segment, site.segment_index);
        if !carry.ha_mo_after.is_some_and(|previous| previous + 1 == segment_index) {
            ctx.prev.previous_verb_ha_mo = None;
        } else if ctx.prev.previous_verb_ha_mo.is_none()
            && let Some(previous) = segment_index.checked_sub(1).and_then(|i| facts.segments.get(i))
            && previous.span.end >= 2
            && let before = &tokens[previous.span.end - 2]
            && (before.is(pos::VERB)
                || before.is(pos::SUFFIX_VERBAL)
                || (before.is(pos::AUX_VERB) && before.has_voice_lemma()))
        {
            ctx.prev.previous_verb_ha_mo = Some(&tokens[previous.span.end - 2]);
        }
        ctx.prev.previous_ha_mo_stative = carry.ha_mo_stative;
        let punct_only = tokens[segment.span.start..segment.span.end]
            .iter()
            .all(|token| token.is(pos::SUPPLEMENTARY_SYMBOL) || token.is(pos::INTERJECTION));
        ctx.gaman = grammar::GamanInputs {
            follow: Self::gaman_follow(tokens, &facts.segments, segment_index),
            carried: !punct_only && std::mem::take(&mut carry.gaman_pending),
        };
    }

    fn is_yori_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
        segment.function(tokens).last().is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, "より"))
    }

    fn is_comparative_degree_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
        segment.function.is_empty()
            && !segment.content.is_empty()
            && (segment.content.start..segment.content.end)
                .all(|at| grammar::nominal_chain::is_comparative_degree_adverb_at(tokens, at))
    }

    fn settle_segment(
        &mut self,
        site: &SegmentSite<'_>,
        carry: &mut LineCarry,
        nodes_before: usize,
        index: usize,
        segment_carry: SegmentCarry,
    ) {
        let tokens = site.facts.tokens;
        carry.gaman_pending = segment_carry.gaman_pending.onto(None).unwrap_or(carry.gaman_pending);
        self.settle_quote(tokens, nodes_before, index, &mut carry.pending_say);
        if carry.ha_mo_after.is_some_and(|previous| previous + 1 == site.segment_index) {
            self.settle_ha_mo_obligation(nodes_before);
        }
        let ha_mo_kind = self.ji_particle_kind_since(nodes_before, site.segment.span.end);
        carry.ha_mo_after = ha_mo_kind.map(|_| site.segment_index);
        carry.ha_mo_stative = ha_mo_kind.is_some_and(|kind| kind != crate::conjugate::PredKind::Action);
        let hou_before = carry
            .adjacent_carry(site.segment_index)
            .is_some_and(|(_, previous)| previous.hou.onto(false));
        let passes_hou_on = Self::is_yori_segment(tokens, site.segment)
            || Self::is_comparative_degree_segment(tokens, site.segment);
        let segment_carry = if hou_before && passes_hou_on {
            segment_carry.then(SegmentCarry::hou())
        } else {
            segment_carry
        };
        carry.previous_carry = Some((site.segment_index, segment_carry));
        let added_any = nodes_before < self.state.nodes.len();
        let framed_at = added_any
            .then(|| self.state.nodes.last_mut())
            .flatten()
            .and_then(|node| {
                soften_thought_quote(tokens, &site.facts.segments, site.segment_index, node.kind_mut())
            });
        let idiom = self
            .state
            .nodes
            .get(nodes_before..)
            .and_then(|added| added.last())
            .and_then(|node| wonder_idiom_of(node.kind()));
        carry.wonder_after = match idiom {
            Some(idiom) => Some((framed_at.unwrap_or(site.segment_index + 1), idiom)),
            None => carry.wonder_after.filter(|&(at, _)| at > site.segment_index),
        };
        carry.tame_after = self
            .tame_reading_added_since(nodes_before)
            .map(|reading| (site.segment_index, reading));
        self.settle_de_shika(tokens, nodes_before);
    }

    pub(super) fn tame_reading_added_since(&self, nodes_before: usize) -> Option<TameReading> {
        let added = self.state.nodes.get(nodes_before..)?;
        tame_clause_reading(added.last()?.kind())
    }

    pub(super) fn tame_reading_ending_at(&self, segment_start: usize) -> Option<TameReading> {
        let node = self.state.nodes.last()?;
        match &node.origin {
            PlanOrigin::Tokens(span) if span.end == segment_start => {
                tame_clause_reading(node.kind())
            }
            _ => None,
        }
    }

    fn settle_ha_mo_obligation(&mut self, nodes_before: usize) {
        let obliged = self.state.nodes.get(nodes_before..).is_some_and(|added| {
            added.iter().any(|node| match node.kind() {
                PlanNodeKind::Predicate(chain) => obliges_directly(&scope::node_scope(
                    Some(&chain.stem),
                    &chain.inflection,
                    scope::ScopeView::Decision,
                )),
                _ => false,
            })
        });
        if !obliged {
            return;
        }
        let front = nodes_before.checked_sub(1).and_then(|front| self.state.nodes.get_mut(front));
        if let Some(inflection) = front.and_then(|node| ji_particle_inflection_mut(node.kind_mut()))
            && let Some(gi_form) = inflection.gi_form_of_ji_particle()
        {
            inflection.replace_ending(gi_form);
        }
    }

    fn ji_particle_kind_since(
        &self,
        nodes_before: usize,
        segment_end: usize,
    ) -> Option<crate::conjugate::PredKind> {
        let ends_segment =
            |node: &&PlanNode| matches!(&node.origin, PlanOrigin::Tokens(span) if span.end == segment_end);
        let added = self.state.nodes.get(nodes_before..).and_then(<[PlanNode]>::last);
        added.or_else(|| self.state.nodes.last().filter(ends_segment)).and_then(|node| match node.kind() {
            PlanNodeKind::Predicate(p) if p.inflection.is_ji_particle() => Some(p.stem.korean_kind()),
            PlanNodeKind::Nominal(chain) => match &chain.tail {
                grammar::nominal_chain::NominalTail::Predicate(stem, inflection)
                    if inflection.is_ji_particle() =>
                {
                    Some(stem.korean_kind())
                }
                _ => None,
            },
            _ => None,
        })
    }
}

fn obliges_directly(ops: &[scope::Op]) -> bool {
    ops.first() == Some(&scope::Op::Oblige)
}

fn ji_particle_inflection_mut(kind: &mut PlanNodeKind) -> Option<&mut Inflection> {
    match kind {
        PlanNodeKind::Predicate(chain) => Some(&mut chain.inflection),
        PlanNodeKind::Nominal(chain) => match &mut chain.tail {
            grammar::nominal_chain::NominalTail::Predicate(_, inflection) => Some(inflection),
            _ => None,
        },
        _ => None,
    }
    .filter(|inflection| inflection.is_ji_particle())
}

fn tame_clause_reading(kind: &PlanNodeKind) -> Option<TameReading> {
    match kind {
        PlanNodeKind::Predicate(chain) => tame_role_reading(chain.inflection.role),
        PlanNodeKind::Nominal(chain) => match &chain.tail {
            grammar::nominal_chain::NominalTail::Copula(inflection) => {
                tame_role_reading(inflection.role)
            }
            _ => None,
        },
        _ => None,
    }
}

fn tame_role_reading(role: InflectionRole) -> Option<TameReading> {
    match role {
        InflectionRole::TameClause(reading) => Some(reading),
        _ => None,
    }
}

fn carried_purpose_role(
    reading: Option<TameReading>,
    tokens: &[Token],
    tame: &Bunsetsu,
    ends_bare: bool,
) -> Option<grammar::nominal_chain::TameRole> {
    match reading? {
        TameReading::Cause => None,
        TameReading::Purpose => Some(
            grammar::nominal_chain::tame_role_from_function(tokens, tame, ends_bare, true)
                .unwrap_or(grammar::nominal_chain::TameRole::Purpose),
        ),
    }
}

#[derive(Clone, Copy)]
pub(super) struct PairCarry {
    tame_reading: Option<TameReading>,
    koto_before: bool,
}

impl PairCarry {
    pub(super) fn before(
        index: usize,
        tame_after: Option<(usize, TameReading)>,
        previous: Option<(usize, SegmentCarry)>,
    ) -> Self {
        let adjacent = |at: usize| at + 1 == index;
        Self {
            tame_reading: tame_after.filter(|&(at, _)| adjacent(at)).map(|(_, reading)| reading),
            koto_before: previous.is_some_and(|(at, carry)| adjacent(at) && carry.koto.onto(false)),
        }
    }
}

pub(super) fn fill_head_pairs(
    ctx: &mut NeighborContext<'_>,
    site: RoleSite<'_>,
    index: usize,
    carry: PairCarry,
) {
    let pairs = HeadPairs::of(site);
    let pair = pairs.at(index);
    let previous = index.checked_sub(1);
    ctx.pair.tame_head = pair.tame_head();
    let segment = &site.segments[index];
    let ends_bare = ctx.next.ends_bare();
    ctx.pair.tame = carried_purpose_role(carry.tame_reading, site.tokens, segment, ends_bare)
        .or_else(|| pairs.at(previous?).tame_head());
    ctx.pair.koto_head = pair.koto_head();
    ctx.pair.koto = previous
        .filter(|_| carry.koto_before)
        .and_then(|previous| pairs.at(previous).koto_head())
        .or_else(|| pair.until_koto());
    ctx.pair.sonna_koto = pair.sonna_koto();
    ctx.pair.dou_ka_suru = pair.dou_ka_suru();
    ctx.pair.toori = pair.toori();
    ctx.pair.toori_head = pair.toori_head();
}
