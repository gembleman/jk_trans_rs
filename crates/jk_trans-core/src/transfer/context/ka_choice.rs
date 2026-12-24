use super::ahead::is_symbol_segment;
use super::facts::{ContextEnumNative, ContextSegNative, FactData, OptFact, encode_ka_choice_role};
use super::symbol_mask::SymbolMask;
use super::*;
use crate::ja_form::JaForm;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::transfer::grammar::predicate_chain::closing::embedded_clause_particle_tail;
use crate::transfer::grammar::predicate_chain::ka_closing::node_invites_by_negation;
use crate::transfer::grammar::predicate_chain::pattern::is_ka_any;
use crate::transfer::phrase::is_punctuation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KaChoice {
    First,
    Middle,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KaGovernor {
    Embedded,
    ChoiceQuestion,
    Deliberation,
    Assertion,
}

#[derive(Clone, Copy)]
struct Member {
    segment: usize,
    ka: usize,
}

#[derive(Clone, Copy)]
struct Group {
    first: usize,
    last: usize,
    alternative: bool,
    lone_alternative: bool,
}

impl Group {
    fn role_of(self, position: usize) -> Option<KaChoice> {
        let receives = self.first < self.last || self.lone_alternative;
        if !receives || position < self.first || position > self.last {
            return None;
        }
        Some(match position {
            at if at == self.first => KaChoice::First,
            at if at == self.last => KaChoice::Last,
            _ => KaChoice::Middle,
        })
    }
}

const SENTENCE_BOUNDARY: SymbolMask = SymbolMask::HAS_SENTENCE_END.union(SymbolMask::ONLY_BRACKETS);
const CLAUSE_BREAK: SymbolMask = SymbolMask::HAS_PLAIN_COMMA.union(SymbolMask::ONLY_SOFT_BREAK);

fn in_class_of_any_sense(token: &Token, class: SemClass) -> bool {
    semantic_class::has_in_any_sense(token.lemma.untagged(), class)
}

fn names_decision(token: &Token) -> bool {
    in_class_of_any_sense(token, SemClass::Ctxu8UncertainLemma)
        || in_class_of_any_sense(token, SemClass::KaChoiceDecisionLemma)
}

fn is_kamo_tail(trailing: &[Token]) -> bool {
    trailing.first().is_some_and(|particle| particle.is_surface(pos::BINDING_PARTICLE, "も"))
}

fn vocal_tail_after(env: &FactData, ka: usize) -> bool {
    env.tokens.get(ka + 1).is_some_and(|next| next.is(pos::INTERJECTION))
}

fn quotes_before(env: &FactData, index: usize) -> bool {
    index.checked_sub(1).is_some_and(|before| {
        let span = &env.segments[before].span;
        span.end > span.start && env.tokens[span.end - 1].is_quote_particle()
    })
}

fn plain_host_before_ka(host: &Token, segment_tokens: &[Token]) -> bool {
    (host.is(pos::VERB) || host.is(pos::ADJECTIVE) || host.is(pos::AUX_VERB))
        && !segment_tokens
            .iter()
            .any(|token| token.is_masu() || token.is_da_or_desu_aux() || token.form.is(JaForm::Volitional))
}

fn member_at(env: &FactData, index: usize) -> Option<Member> {
    let segment = env.segments.get(index)?;
    if segment.kind != BunsetsuKind::Predicate {
        return None;
    }
    let span = &segment.span;
    let tokens = &env.tokens[span.start..span.end];
    let ka_offset = tokens.iter().rposition(is_ka_any).filter(|&offset| offset > 0)?;
    let content = segment.content(env.tokens);
    let heads_predicate = content.last().is_some_and(|head| head.is(pos::VERB) || head.is(pos::ADJECTIVE));
    let trailing = &tokens[ka_offset + 1..];
    let closes_after_particles = trailing.iter().all(|token| token.is(pos::PARTICLE) || token.is_tsuu_aux());
    (heads_predicate
        && closes_after_particles
        && !is_kamo_tail(trailing)
        && !vocal_tail_after(env, span.start + ka_offset)
        && plain_host_before_ka(&tokens[ka_offset - 1], tokens)
        && !content.iter().any(names_decision)
        && !(content.last().is_some_and(Token::is_say_verb) && quotes_before(env, index)))
    .then_some(Member { segment: index, ka: span.start + ka_offset })
}

fn invites_by_negation(env: &FactData, member: Member) -> bool {
    let span = &env.segments[member.segment].span;
    node_invites_by_negation(env.tokens, (span.start, span.end)) && !asks_within_clause(env, member)
}

fn written_symbols(env: &FactData, index: usize) -> SymbolMask {
    let span = &env.segments[index].span;
    if span.end > span.start { env.symbols[index] } else { SymbolMask::empty() }
}

fn closes_sentence(env: &FactData, index: usize) -> bool {
    is_symbol_segment(&env.segments[index]) && written_symbols(env, index).intersects(SENTENCE_BOUNDARY)
}

fn sentence_bounds(env: &FactData, at: usize) -> (usize, usize) {
    let start = (0..at).rev().find(|&index| closes_sentence(env, index)).map_or(0, |index| index + 1);
    let end = (at + 1..env.segments.len()).find(|&index| closes_sentence(env, index)).unwrap_or(env.segments.len());
    (start, end)
}

fn is_clause_break(env: &FactData, index: usize) -> bool {
    is_symbol_segment(&env.segments[index]) && env.symbols[index].intersects(CLAUSE_BREAK)
}

fn comma_between(env: &FactData, earlier: Member, later: Member) -> bool {
    (earlier.segment + 1..later.segment).any(|index| {
        is_symbol_segment(&env.segments[index]) && env.symbols[index].intersects(SymbolMask::HAS_PLAIN_COMMA)
    })
}

fn segment_text(env: &FactData, segment: &Bunsetsu) -> String {
    env.tokens[segment.span.start..segment.span.end].iter().map(|token| token.surface.as_ref()).collect()
}

fn alternative_conjunction(env: &FactData, member: Member, end: usize) -> Option<usize> {
    (member.segment + 1..end)
        .find(|&index| !is_clause_break(env, index))
        .filter(|&index| {
            semantic_class::starts_with_class(&segment_text(env, &env.segments[index]), SemClass::Ctxu8AlternativeSurface)
        })
}

fn closes_with_question(env: &FactData, end: usize) -> bool {
    end < env.segments.len() && env.symbols[end].intersects(SymbolMask::HAS_QUESTION)
}

fn alternative_partner_is_statement(env: &FactData, conjunction: usize, end: usize) -> bool {
    let names_ka = env.segments[conjunction..end]
        .iter()
        .any(|segment| env.tokens[segment.span.start..segment.span.end].iter().any(is_ka_any));
    !names_ka && !closes_with_question(env, end)
}

fn asks_within_clause(env: &FactData, member: Member) -> bool {
    (0..member.ka)
        .rev()
        .take_while(|&index| {
            let token = &env.tokens[index];
            !is_punctuation(token) && !is_ka_any(token) && !grammar::is_sentence_stop(token)
        })
        .any(|index| grammar::interrogative_cue(env.tokens, index))
}

fn parallel_clauses(env: &FactData, earlier: Member, later: Member) -> bool {
    asks_within_clause(env, earlier) == asks_within_clause(env, later)
}

fn wh_clause_before_plain(env: &FactData, earlier: Member, later: Member) -> bool {
    asks_within_clause(env, earlier) && !asks_within_clause(env, later)
}

fn group_from(env: &FactData, members: &[Member], start: usize, end: usize) -> Group {
    let conjunction = alternative_conjunction(env, members[start], end);
    let lone_alternative = conjunction.is_some_and(|index| alternative_partner_is_statement(env, index, end))
        && !grammar::has_interrogative_before(env.tokens, members[start].ka);
    let single = Group { first: start, last: start, alternative: conjunction.is_some(), lone_alternative };
    let Some(&next) = members.get(start + 1) else {
        return single;
    };
    if conjunction.is_some() {
        return Group { last: start + 1, lone_alternative: false, ..single };
    }
    if !comma_between(env, members[start], next) {
        let pairs_tightly =
            adjacent_without_symbol(env, members[start], next) && !wh_clause_before_plain(env, members[start], next);
        return if pairs_tightly { Group { last: start + 1, ..single } } else { single };
    }
    if !parallel_clauses(env, members[start], next) {
        return single;
    }
    let opens_tight_pair = |position: usize| {
        members.get(position + 1).is_some_and(|&later| !comma_between(env, members[position], later))
    };
    let mut last = start + 1;
    while members.get(last + 1).is_some_and(|&later| comma_between(env, members[last], later))
        && !opens_tight_pair(last)
        && parallel_clauses(env, members[last], members[last + 1])
    {
        last += 1;
    }
    Group { last, ..single }
}

fn groups_of(env: &FactData, members: &[Member], end: usize) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut start = 0;
    while start < members.len() {
        let group = group_from(env, members, start, end);
        start = group.last + 1;
        groups.push(group);
    }
    groups
}

fn governing_group(env: &FactData, members: &[Member], groups: &[Group], index: usize) -> Group {
    let mut governing = groups[index];
    for next in &groups[index + 1..] {
        let continues = next.role_of(next.first).is_some()
            && linked(env, members[governing.last], members[next.first]);
        if !continues {
            break;
        }
        governing = *next;
    }
    governing
}

fn members_between(env: &FactData, start: usize, end: usize) -> Vec<Member> {
    let mut members: Vec<Member> = Vec::new();
    for member in (start..end).filter_map(|index| member_at(env, index)) {
        let pairs_tightly = members.last().is_some_and(|&before| !comma_between(env, before, member));
        if pairs_tightly || !invites_by_negation(env, member) {
            members.push(member);
        }
    }
    members
}

fn linked(env: &FactData, earlier: Member, later: Member) -> bool {
    (earlier.segment + 1..later.segment).all(|index| env.segments[index].kind != BunsetsuKind::Predicate)
}

fn adjacent_without_symbol(env: &FactData, earlier: Member, later: Member) -> bool {
    (earlier.segment + 1..later.segment)
        .all(|index| env.segments[index].kind != BunsetsuKind::Predicate && !is_symbol_segment(&env.segments[index]))
}

fn names_governing_decision(env: &FactData, segment: &Bunsetsu) -> bool {
    env.tokens[segment.span.start..segment.span.end].iter().any(names_decision)
}

fn opens_with_copula(env: &FactData, segment: &Bunsetsu) -> bool {
    env.tokens[segment.span.start..segment.span.end].first().is_some_and(Token::is_da_or_desu_aux)
}

fn names_either_choice(env: &FactData, segment: &Bunsetsu) -> bool {
    env.tokens[segment.span.start..segment.span.end]
        .iter()
        .any(|token| in_class_of_any_sense(token, SemClass::KaChoiceEitherLemma))
}

fn follows_with_light_verb(env: &FactData, member: Member) -> bool {
    env.segments.get(member.segment + 1).is_some_and(|next| {
        next.kind == BunsetsuKind::Predicate
            && env.tokens.get(next.span.start).is_some_and(|head| in_class_of_any_sense(head, SemClass::KaChoiceLightLemma))
    })
}

fn opens_alternative_clause(env: &FactData, segment: &Bunsetsu) -> bool {
    semantic_class::starts_with_class(&segment_text(env, segment), SemClass::Ctxu8AlternativeSurface)
}

fn governor_of_own_tail(trailing: &[Token]) -> Option<KaGovernor> {
    let quotes_noun_question = matches!(trailing, [particle] if particle.is_tsuu_aux());
    let embeds = quotes_noun_question || embedded_clause_particle_tail(trailing).is_some();
    embeds.then_some(KaGovernor::Embedded)
}

fn extends_choice(env: &FactData, index: usize) -> bool {
    member_at(env, index).is_some() || opens_alternative_clause(env, &env.segments[index])
}

fn governor_named_by(env: &FactData, segment: &Bunsetsu, alternative: bool) -> Option<KaGovernor> {
    if names_governing_decision(env, segment) {
        return Some(KaGovernor::Embedded);
    }
    if opens_with_copula(env, segment) {
        return Some(if alternative { KaGovernor::Assertion } else { KaGovernor::Embedded });
    }
    names_either_choice(env, segment).then_some(KaGovernor::Assertion)
}

fn governor_from_following(
    env: &FactData,
    member: Member,
    end: usize,
    alternative: bool,
) -> KaGovernor {
    let mut asks = closes_with_question(env, end);
    let mut reaches_head = false;
    let mut trails_off = false;
    for index in member.segment + 1..end {
        let following = &env.segments[index];
        if is_symbol_segment(following) {
            let written = written_symbols(env, index);
            asks |= written.intersects(SymbolMask::HAS_QUESTION);
            trails_off |= written.intersects(SymbolMask::ONLY_ELLIPSIS);
            continue;
        }
        if extends_choice(env, index) {
            continue;
        }
        if let Some(governor) = governor_named_by(env, following, alternative) {
            return governor;
        }
        reaches_head |= !trails_off;
        if following.kind == BunsetsuKind::Predicate {
            if !trails_off && grammar::has_clause_interrogative_before(env.tokens, following.span.end) {
                return KaGovernor::Embedded;
            }
            break;
        }
    }
    match (reaches_head, asks) {
        (true, _) => KaGovernor::Embedded,
        (false, true) => KaGovernor::ChoiceQuestion,
        (false, false) => KaGovernor::Deliberation,
    }
}

fn governor_after(env: &FactData, member: Member, end: usize, alternative: bool) -> Option<KaGovernor> {
    let segment_end = env.segments[member.segment].span.end;
    let trailing = &env.tokens[member.ka + 1..segment_end];
    if !trailing.is_empty() {
        return governor_of_own_tail(trailing);
    }
    if grammar::has_interrogative_before(env.tokens, member.ka) {
        return Some(KaGovernor::Embedded);
    }
    if follows_with_light_verb(env, member) {
        return Some(KaGovernor::Assertion);
    }
    Some(governor_from_following(env, member, end, alternative))
}

struct Placement {
    role: KaChoice,
    governor: KaGovernor,
}

fn placement(env: &FactData, at: usize) -> Option<Placement> {
    member_at(env, at)?;
    let (start, end) = sentence_bounds(env, at);
    let members = members_between(env, start, end);
    let position = members.iter().position(|member| member.segment == at)?;
    let groups = groups_of(env, &members, end);
    let index = groups.iter().position(|group| position <= group.last)?;
    let role = groups[index].role_of(position)?;
    let governing = governing_group(env, &members, &groups, index);
    let governor = if governing.lone_alternative {
        KaGovernor::Assertion
    } else {
        governor_after(env, members[governing.last], end, governing.alternative)?
    };
    Some(Placement { role, governor })
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    let governor = placement(env, at).map(|placed| placed.governor);
    match native {
        ContextSegNative::KaPairEmbedded => governor == Some(KaGovernor::Embedded),
        ContextSegNative::KaPairChoiceQuestion => governor == Some(KaGovernor::ChoiceQuestion),
        ContextSegNative::KaPairDeliberation => governor == Some(KaGovernor::Deliberation),
        ContextSegNative::KaPairAssertion => governor == Some(KaGovernor::Assertion),
        _ => unreachable!("segment native outside the ka choice set"),
    }
}

pub(super) fn enum_native(native: ContextEnumNative, env: &FactData, at: usize) -> u8 {
    match native {
        ContextEnumNative::KaChoiceRole => encode_ka_choice_role(placement(env, at).map(|placed| placed.role)),
        _ => unreachable!("enum native outside the ka choice set"),
    }
}

pub fn ka_choice_role(
    flags: &LineFlags,
    tokens: &[Token],
    origins: Origins,
    segments: &[Bunsetsu],
    index: usize,
) -> Option<KaChoice> {
    flags.env(tokens, origins, segments).optional_fact(OptFact::KA_CHOICE, index)
}
