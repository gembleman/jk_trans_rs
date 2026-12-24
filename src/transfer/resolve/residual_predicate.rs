use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::ja_form::JaForm;
use super::ResolveCx;
use super::{adjoins, last_token, token_end, token_start};
use super::node_facts::{
    has_relation, is_negative_adjective, lone_function_token, negative_adjective_node,
    reads_as_reminder,
};
use crate::token::Token;
use crate::transfer::bunsetsu::{self, Bunsetsu, BunsetsuKind};
use crate::transfer::carry_log::CarrySite;
use crate::transfer::grammar::predicate_chain::{PredicateChainMatch, ReadRole, interpret_predicate_chain};
use crate::transfer::inflection::{Inflection, Polarity, Tense};
use crate::transfer::ir::{self, Frame};
use crate::transfer::normalize::NormalizedSpan;
use crate::transfer::sentence_idiom;
use crate::transfer::function_role::role_after;
use crate::transfer::{scope, NodeEffect, NodeTag, PlanNode, PlanNodeKind, PlanOrigin, context, dependency, fail_reason};
use jk_trans_rules_ir::table_ir::fixed::PredicateRole as Role;

const RULE_ID: &str = "residual.predicate_tail";

fn run_token<'a>(cx: &'a ResolveCx, node: &PlanNode) -> Option<&'a Token> {
    lone_function_token(cx, node).or_else(|| negative_adjective_node(cx, node))
}

fn limit_after_only(roles: &mut Vec<Role>) {
    if let Some(only) = roles.iter().position(|&role| role == Role::Only)
        && let Some(nai) = roles[only..].iter().position(|&role| role == Role::Nai)
    {
        roles.truncate(only + nai + 1);
    }
}

fn run_roles(cx: &ResolveCx, nodes: &[PlanNode], host: usize, host_last: &Token) -> Vec<Role> {
    let mut roles: Vec<Role> = Vec::new();
    for pair in nodes[host..].windows(2) {
        let Some(token) = run_token(cx, &pair[1]).filter(|_| adjoins(cx, &pair[0], &pair[1])) else {
            break;
        };
        let previous = roles.last().copied().unwrap_or(Role::Start);
        let Some(role) = role_after(token, previous, roles.is_empty().then_some(host_last)) else {
            break;
        };
        roles.push(role);
    }
    limit_after_only(&mut roles);
    roles
}

fn is_copula_token(token: &Token) -> bool {
    token.is(pos::AUX_VERB) && semantic_class::has_exact_lemma(token, SemClass::DaDesuJaLemma)
}

fn follows_da_desu_ja_copula(cx: &ResolveCx, start: usize) -> bool {
    let before = |back: usize| start.checked_sub(back).and_then(|at| cx.line.tokens().get(at));
    before(1).is_some_and(is_copula_token)
        || (before(1).is_some_and(|token| token.is(pos::BINDING_PARTICLE)) && before(2).is_some_and(is_copula_token))
}

fn host_inflection<'a>(cx: &ResolveCx, node: &'a PlanNode) -> Option<Option<&'a Inflection>> {
    if node.effect != NodeEffect::Plain {
        return None;
    }
    let (start, end) = token_start(node).zip(token_end(node))?;
    let first = cx.line.tokens().get(start)?;
    let last = last_token(cx.line.tokens(), node)?;
    if is_negative_adjective(first) && follows_da_desu_ja_copula(cx, start) {
        return None;
    }
    match node.kind() {
        PlanNodeKind::Predicate(chain) if node.tag() != NodeTag::Unknown => {
            (last.is(pos::VERB) || last.is(pos::ADJECTIVE) || last.is(pos::AUX_VERB)).then_some(Some(&chain.inflection))
        }
        PlanNodeKind::Word { .. } if node.tag() == NodeTag::Word => {
            (end == start + 1 && (last.is(pos::VERB) || last.is(pos::ADJECTIVE))).then_some(None)
        }
        _ => None,
    }
}

fn repeats_host_operator(host: Option<&Inflection>, roles: &[Role]) -> bool {
    host.is_some_and(|host| {
        roles.iter().any(|role| match role {
            Role::Past => host.tense == Tense::Past,
            Role::Negate => host.polarity == Polarity::Negative,
            Role::Polite => host.polite,
            _ => false,
        })
    })
}

fn read_as(chain: &PredicateChainMatch, at: usize) -> Option<ReadRole> {
    chain.read_roles.iter().find(|(index, _)| *index == at).map(|(_, role)| *role)
}

fn negates_copula(roles: &[Role]) -> bool {
    roles
        .iter()
        .position(|&role| role == Role::Copula)
        .is_some_and(|copula| roles[copula..].contains(&Role::Nai))
}

fn copula_negation_sound(cx: &ResolveCx, roles: &[Role], first_at: usize, chain: &PredicateChainMatch) -> bool {
    let Some(nai) = roles.iter().position(|&role| role == Role::Nai) else {
        return true;
    };
    if !roles[..nai].contains(&Role::Copula) {
        return true;
    }
    let inflection = &chain.inflection;
    let negates = inflection.polarity == Polarity::Negative || reads_as_reminder(inflection);
    let connects_after = (nai + 1..roles.len()).any(|offset| {
        cx.line.tokens()
            .get(first_at + offset)
            .is_some_and(|token| token.is(pos::CONJUNCTIVE_PARTICLE) || token.is(pos::BINDING_PARTICLE))
    });
    negates && (!connects_after || has_relation(inflection))
}

fn realizes_roles(cx: &ResolveCx, roles: &[Role], first_at: usize, chain: &PredicateChainMatch) -> bool {
    let inflection = &chain.inflection;
    copula_negation_sound(cx, roles, first_at, chain)
        && roles.iter().enumerate().all(|(offset, &role)| {
        let read = read_as(chain, first_at + offset);
        match role {
            Role::Copula => read.is_some(),
            Role::Past => inflection.tense == Tense::Past,
            Role::Negate => inflection.polarity == Polarity::Negative,
            Role::Polite => inflection.polite,
            Role::Nominal => matches!(read, Some(ReadRole::Explanation | ReadRole::Nominalized)),
            Role::Only => read == Some(ReadRole::Only),
            Role::Nai => {
                read.is_some()
                    && (inflection.polarity == Polarity::Negative
                        || (roles.contains(&Role::Copula) && reads_as_reminder(inflection)))
            }
            Role::Tail => read.is_some(),
            _ => {
                role.connects()
                    && ir::is_connective(inflection.ending)
                    && !inflection.is_bare_final()
                    && inflection.frames().iter().any(|frame| matches!(frame, Frame::Relation(_)))
            }
        }
    })
}

fn ends_with_copula_renyou(cx: &ResolveCx, end: usize) -> bool {
    end.checked_sub(1)
        .and_then(|last| cx.line.tokens().get(last))
        .is_some_and(|token| is_copula_token(token) && token.form.is(JaForm::Continuative))
}

fn closes_cleanly(cx: &ResolveCx, roles: &[Role], end: usize, chain: &PredicateChainMatch, final_site: bool) -> bool {
    if !roles.iter().any(|role| role.is_extended()) {
        return true;
    }
    if ends_with_copula_renyou(cx, end) {
        return false;
    }
    if roles.contains(&Role::Only) && roles.last().is_none_or(|&role| role != Role::Nai) {
        return false;
    }
    final_site || (roles.last().is_some_and(|&role| role != Role::Nominal) && !chain.inflection.is_bare_final())
}

#[derive(Clone, Copy)]
enum Following {
    Dropped,
    Kept,
}

fn tail_from(segment: &Bunsetsu, from: usize) -> Bunsetsu {
    if segment.span.start >= from {
        return segment.clone();
    }
    let clamp = |span: &NormalizedSpan| NormalizedSpan::new(span.start.max(from).min(span.end.max(from)), span.end.max(from));
    let content = clamp(&segment.content);
    Bunsetsu {
        span: NormalizedSpan::new(from, segment.span.end),
        accepted: segment.accepted_in(&content, CarrySite::TailFrom),
        content,
        function: clamp(&segment.function),
        kind: segment.kind,
        content_kind: segment.content_kind,
        rule_id: segment.rule_id,
        merged_from: None,
        construction: None,
        frame_match: None,
        absorbs: None,
    }
}

fn words_follow_inside_bunsetsu(cx: &ResolveCx, line: &[Bunsetsu], end: usize) -> bool {
    line.iter()
        .find(|other| other.span.start < end && end < other.span.end)
        .is_some_and(|other| {
            cx.line.tokens()[end..other.span.end].iter().any(|token| !token.is(pos::FINAL_PARTICLE))
        })
}

fn reinterpret(
    cx: &ResolveCx,
    line: &[Bunsetsu],
    start: usize,
    end: usize,
    following: Following,
) -> Option<(PredicateChainMatch, bool)> {
    let segments = bunsetsu::segment_range(cx.line, cx.dictionary, start, end)?;
    let [segment] = segments.as_slice() else {
        return None;
    };
    if segment.kind != BunsetsuKind::Predicate || segment.span.start != start || segment.span.end != end {
        return None;
    }
    let mut local: Vec<Bunsetsu> = line.iter().filter(|other| other.span.end <= start).cloned().collect();
    let index = local.len();
    local.push(segment.clone());
    match following {
        Following::Dropped => local.extend(line.iter().filter(|other| other.span.start >= end).cloned()),
        Following::Kept => local.extend(line.iter().filter(|other| other.span.end > end).map(|other| tail_from(other, end))),
    }
    let heads = dependency::adnominal_heads(cx.line.tokens(), cx.line.origins(), &local);
    let flags = context::line_flags(cx.line.tokens(), &local, &heads);
    let mut neighbor = context::neighbor_context(
        cx.line.tokens(),
        &local,
        &heads,
        &flags,
        cx.line_cues,
        index,
        cx.line.origins(),
        cx.dictionary,
    );
    neighbor.next.site.set_tail_follows(
        matches!(following, Following::Dropped) && words_follow_inside_bunsetsu(cx, line, end),
    );
    let chain = interpret_predicate_chain(cx.line.tokens(), segment, cx.dictionary, &neighbor, None);
    fail_reason::clear();
    chain.filter(|chain| chain.unknown.is_empty()).map(|chain| (chain, neighbor.next.is_final()))
}

fn realize_at(cx: &ResolveCx, nodes: &mut Vec<PlanNode>, index: usize) -> Option<()> {
    let host_inflection = host_inflection(cx, &nodes[index])?.cloned();
    let host_ops = match nodes[index].kind() {
        PlanNodeKind::Predicate(chain) => scope::node_scope(Some(&chain.stem), &chain.inflection, scope::ScopeView::Decision),
        _ => Vec::new(),
    };
    let host_start = token_start(&nodes[index])?;
    let host_end = token_end(&nodes[index])?;
    let roles = run_roles(cx, nodes, index, last_token(cx.line.tokens(), &nodes[index])?);
    roles.first()?;
    let line = &cx.merged_facts().segments;
    let (chain, len) = (1..=roles.len()).rev().find_map(|len| {
        let used = &roles[..len];
        if repeats_host_operator(host_inflection.as_ref(), used)
            || (len < roles.len() && used.iter().any(|role| role.is_extended()) && !negates_copula(used))
        {
            return None;
        }
        let followings: &[Following] =
            if used.iter().any(|role| role.is_extended()) { &[Following::Kept] } else { &[Following::Dropped, Following::Kept] };
        followings.iter().copied().find_map(|following| {
            let (chain, final_site) = reinterpret(cx, line, host_start, host_end + len, following)?;
            let ops = scope::node_scope(Some(&chain.stem), &chain.inflection, scope::ScopeView::Decision);
            (realizes_roles(cx, used, host_end, &chain)
                && closes_cleanly(cx, used, host_end + len, &chain, final_site)
                && host_ops.iter().all(|op| ops.contains(op)))
            .then_some((chain, len))
        })
    })?;
    let absorbed = cx.cover_run(nodes, index + 1, len);
    assert_eq!(absorbed, host_end..host_end + len, "the predicate run starts where the host ends");
    let (kind, tag) = match chain.nominal_copula_head() {
        Some(nominal) => (PlanNodeKind::Nominal(nominal), NodeTag::Other),
        None => (PlanNodeKind::Predicate(chain), NodeTag::ChainPredicate),
    };
    nodes[index].set_kind(kind);
    nodes[index].origin = PlanOrigin::Tokens(NormalizedSpan::new(host_start, host_end + len));
    nodes[index].set_rule(RULE_ID, tag);
    sentence_idiom::drain_merged(nodes, index + 1..index + 1 + len);
    Some(())
}

pub(super) fn apply(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let mut index = 0;
    while index + 1 < nodes.len() {
        realize_at(cx, nodes, index);
        index += 1;
    }
}
