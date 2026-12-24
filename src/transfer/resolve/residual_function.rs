use crate::token::pos;
use crate::ja_form::JaForm;
use super::ResolveCx;
use super::function_passes::{Before, orphan_before};
use super::{adjoins, last_token, nodes_abut, token_end, token_start};
use super::node_facts::{
    has_relation, is_interrogative, is_negative_adjective, is_quote_verb, is_sound_fragment,
    lone_function_token, negative_adjective_node, plain_noun_before, reads_as_reminder,
};
use crate::semantic_class::{self, SemClass};
use crate::token::Token;
use crate::transfer::orphan::is_closing_bracket_punct;
use crate::transfer::bunsetsu::{Bunsetsu, BunsetsuKind, SegRule};
use crate::transfer::grammar::NeighborContext;
use crate::transfer::grammar::nominal_chain::{
    ChainEffect, NominalChainMatch, NominalTail, NominalWord, ParticleKind, QuoteNextContext, WordKind,
    interpret_function_part,
};
use crate::transfer::inflection::{Inflection, Polarity, Tense};
use crate::transfer::ir::{Frame, Rel};
use crate::transfer::normalize::NormalizedSpan;
use crate::transfer::sentence_idiom;
use crate::transfer::table_eval::columns::{EnumIn, ShapeInputs};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, TableRef};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    FUNCTION_ROLE_NOUN_REF, FUNCTION_ROLE_QUOTE_REF, FunctionRoleNounRowIn,
    FunctionRoleNounRowProbe, FunctionRoleQuoteRowIn,
};
use crate::transfer::{NodeEffect, NodeTag, PlanNode, PlanNodeKind, PlanOrigin, PunctPlacement, context};
use jk_trans_rules_ir::generate_schema::QuoteUse;
use jk_trans_rules_ir::table_ir::fixed::{FunctionJosa, JosaChain, QuoteForm, QuoteJosa};
use jk_trans_rules_ir::table_ref::{OutOf, Shape};

const RULE_ID: &str = "residual.function_josa";
const REPARSE_RULE_ID: &str = "residual.nominal_reparse";
const QUOTE_RULE_ID: &str = "residual.quote_josa";
const QUOTE_LIST_RULE_ID: &str = "residual.quote_list";
const ORPHAN_DAKE_RULE_ID: &str = "residual.orphan_dake";

fn selected<'a, S: Shape>(table: TableRef<S>, input: &S::In<'a>) -> Option<OutOf<S>>
where
    S::In<'a>: ShapeInputs,
{
    match table_eval::select(table, input) {
        ShapeLookup::Selected(Chosen { row, .. }) => Some(row.out()),
        ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
    }
}

fn josa_of(token: &Token, quote_next: bool, after_interrogative: bool) -> Option<FunctionJosa> {
    let input = FunctionRoleNounRowIn {
        token: Some(token),
        quote_next: EnumIn::Value(table_eval::truth(quote_next)),
        after_interrogative: EnumIn::Value(table_eval::truth(after_interrogative)),
    };
    selected(FUNCTION_ROLE_NOUN_REF, &input)
}

fn chain_of(token: &Token) -> Option<JosaChain> {
    let probe = FunctionRoleNounRowProbe {
        token: Some(Some(token)),
        quote_next: None,
        after_interrogative: None,
    };
    let row = table_eval::matching(FUNCTION_ROLE_NOUN_REF, &probe).next()?;
    Some(row.out().chain)
}

fn quote_form(token: &Token, usage: QuoteUse) -> Option<QuoteForm> {
    let position = EnumIn::Value(usage);
    let input = FunctionRoleQuoteRowIn { token: Some(token), position };
    selected(FUNCTION_ROLE_QUOTE_REF, &input)
}

fn quote_josa(token: &Token, usage: QuoteUse) -> Option<QuoteJosa> {
    let QuoteForm::Josa(josa) = quote_form(token, usage)? else { return None };
    Some(*josa)
}

pub(super) fn sound_fragment_follows(cx: &ResolveCx, node: &PlanNode) -> bool {
    token_end(node).and_then(|end| cx.line.tokens().get(end)).is_some_and(is_sound_fragment)
}

pub(super) fn quote_verb_follows(cx: &ResolveCx, node: &PlanNode) -> bool {
    token_end(node).and_then(|end| cx.line.tokens().get(end)).is_some_and(is_quote_verb)
}

fn blocked_by_next_function(cx: &ResolveCx, nodes: &[PlanNode], index: usize, chain: JosaChain) -> bool {
    let Some(next) = nodes.get(index + 1) else {
        return false;
    };
    if chain != JosaChain::First || !nodes_abut(&nodes[index], next) {
        return false;
    }
    let Some(next_token) = lone_function_token(cx, next) else {
        return false;
    };
    chain_of(next_token) != Some(JosaChain::Second)
}

fn host_accepts(
    cx: &ResolveCx,
    previous: &PlanNode,
    node: &PlanNode,
    token: &Token,
    chain: JosaChain,
) -> bool {
    if !adjoins(cx, previous, node) {
        return false;
    }
    if previous.rule_id() == RULE_ID {
        let previous_chain = token_start(previous).and_then(|at| cx.line.tokens().get(at)).and_then(chain_of);
        return previous_chain == Some(JosaChain::First) && chain == JosaChain::Second;
    }
    last_token(cx.line.tokens(), previous).is_some_and(Token::is_nominal_word)
        && plain_noun_before(cx, previous, token.surface.as_ref())
}

fn is_negatable_copula(token: &Token) -> bool {
    token.is(pos::AUX_VERB) && semantic_class::has_sym(token.surface.sym(), SemClass::DeJaSurface)
}

fn is_de_after_dake(cx: &ResolveCx, at: usize) -> bool {
    cx.line.tokens().get(at).is_some_and(|token| token.is_surface(pos::CASE_PARTICLE, "で"))
        && at
            .checked_sub(1)
            .and_then(|index| cx.line.tokens().get(index))
            .is_some_and(|token| token.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ"))
}

fn follows_ja_de_copula_or_dake_de(cx: &ResolveCx, at: usize) -> bool {
    let before = |back: usize| at.checked_sub(back).and_then(|index| cx.line.tokens().get(index));
    let topic_between = before(1).is_some_and(|token| token.is(pos::BINDING_PARTICLE));
    before(1).is_some_and(is_negatable_copula)
        || (topic_between && before(2).is_some_and(is_negatable_copula))
        || is_de_after_dake(cx, at.wrapping_sub(1))
        || (topic_between && is_de_after_dake(cx, at.wrapping_sub(2)))
}

fn negations_in(cx: &ResolveCx, range: std::ops::Range<usize>) -> Vec<usize> {
    range
        .filter(|&at| cx.line.tokens().get(at).is_some_and(|token| is_negative_adjective(token)
            && follows_ja_de_copula_or_dake_de(cx, at)))
        .collect()
}

fn function_run_len(cx: &ResolveCx, nodes: &[PlanNode], host: usize) -> usize {
    let in_run = |node: &PlanNode| {
        lone_function_token(cx, node).is_some_and(Token::is_particle_or_aux)
            || (negative_adjective_node(cx, node).is_some()
                && token_start(node).is_some_and(|at| follows_ja_de_copula_or_dake_de(cx, at)))
    };
    nodes[host..]
        .windows(2)
        .take_while(|pair| adjoins(cx, &pair[0], &pair[1]) && in_run(&pair[1]))
        .count()
}

fn reparse_host(cx: &ResolveCx, node: &PlanNode, first: &Token) -> bool {
    let hosted = node.effect == NodeEffect::Plain
        && match node.kind() {
            PlanNodeKind::Nominal(chain) => {
                node.tag() != NodeTag::Unknown
                    && chain.effect == ChainEffect::Plain
                    && chain.particles.is_empty()
                    && chain.tail == NominalTail::None
                    && !chain.words.is_empty()
                    && chain.words.iter().all(|word| !word.unknown && word.kind != WordKind::Unknown)
            }
            PlanNodeKind::Word { .. } => node.tag() == NodeTag::Word,
            _ => false,
        };
    hosted
        && last_token(cx.line.tokens(), node).is_some_and(Token::is_nominal_word)
        && plain_noun_before(cx, node, first.surface.as_ref())
}

fn neighbor_after<'c>(cx: &'c ResolveCx<'_>, run_end: usize) -> Option<NeighborContext<'c>> {
    let facts = cx.merged_facts();
    let index = facts.segments.iter().position(|segment| segment.span.end >= run_end)?;
    Some(context::neighbor_context(
        facts.tokens,
        &facts.segments,
        &facts.heads,
        &facts.flags,
        cx.line_cues,
        index,
        cx.line.origins(),
        cx.dictionary,
    ))
}

fn quote_next_after<'n>(
    cx: &ResolveCx,
    host_end: usize,
    neighbor: Option<&'n NeighborContext<'_>>,
) -> QuoteNextContext<'n> {
    let Some(neighbor) = neighbor else {
        return QuoteNextContext::default();
    };
    let mut quote_next = neighbor.next.quote_next();
    quote_next.head_attached = cx.line.source_touches(host_end - 1, host_end);
    quote_next
}

fn is_ka_adverbial_or_final_surface(token: &Token) -> bool {
    token.surface.as_ref() == "か" && (token.is(pos::FINAL_PARTICLE) || token.is(pos::ADVERBIAL_PARTICLE))
}

fn is_quote_to(token: &Token) -> bool {
    token.surface.as_ref() == "と" && token.is(pos::PARTICLE)
}

fn reading_is_sound(
    prefix: &[Token],
    next: Option<&Token>,
    particles: &[ParticleKind],
    tail: &NominalTail,
) -> bool {
    let inflection = tail.inflection();
    let asks = inflection.is_some_and(Inflection::has_question)
        || particles.iter().any(|particle| matches!(particle, ParticleKind::OrSomething | ParticleKind::OrSome));
    if prefix.iter().any(is_ka_adverbial_or_final_surface) && !asks {
        return false;
    }
    let reads_to_ka_as_condition = prefix.windows(2).any(|pair| is_quote_to(&pair[0])
        && is_ka_adverbial_or_final_surface(&pair[1]))
        && inflection.is_some_and(|inflection| {
            inflection
                .frames()
                .iter()
                .any(|frame| matches!(frame, Frame::Relation(Rel::Condition | Rel::CondDeclarative)))
        });
    let lone_final_before_function = prefix.len() == 1
        && inflection.is_some_and(Inflection::is_bare_final)
        && next.is_some_and(|next| next.is(pos::PARTICLE) || next.is(pos::AUX_VERB));
    let splits_toka = prefix.last().is_some_and(is_quote_to)
        && next.is_some_and(is_ka_adverbial_or_final_surface);
    !reads_to_ka_as_condition && !lone_final_before_function && !splits_toka
}

fn negation_is_realized(after_negation: &[Token], tail: &NominalTail) -> bool {
    let Some(inflection) = tail.inflection() else {
        return false;
    };
    let connects = after_negation.iter().any(|token| token.is(pos::CONJUNCTIVE_PARTICLE) || token.is(pos::BINDING_PARTICLE));
    (inflection.polarity == Polarity::Negative || reads_as_reminder(inflection))
        && (!connects || has_relation(inflection))
}

fn trim_before_ka_mo(tokens: &[Token], host_end: usize, run_len: usize) -> usize {
    (0..run_len)
        .find(|offset| {
            is_ka_adverbial_or_final_surface(&tokens[host_end + offset])
                && tokens.get(host_end + offset + 1).is_some_and(|next| next.surface.as_ref() == "も")
        })
        .unwrap_or(run_len)
}

fn longest_reading(
    cx: &ResolveCx,
    host_start: usize,
    host_end: usize,
    run_end: usize,
) -> Option<(Vec<ParticleKind>, NominalTail, usize)> {
    let head = cx.line.tokens().get(host_end.checked_sub(1)?)?;
    longest_reading_with(cx, head, host_start, host_end, run_end)
}

fn longest_reading_with(
    cx: &ResolveCx,
    head: &Token,
    host_start: usize,
    host_end: usize,
    run_end: usize,
) -> Option<(Vec<ParticleKind>, NominalTail, usize)> {
    let neighbor = neighbor_after(cx, run_end);
    let quote_next = quote_next_after(cx, host_end, neighbor.as_ref());
    let negations = negations_in(cx, host_end..run_end);
    if negations.len() > 1 {
        return None;
    }
    let first_end = negations.first().map_or(host_end + 1, |at| at + 1);
    for end in (first_end..=run_end).rev() {
        let bunsetsu = Bunsetsu {
            span: NormalizedSpan::new(host_start, end),
            content: NormalizedSpan::new(host_start, host_end),
            function: NormalizedSpan::new(host_end, end),
            kind: BunsetsuKind::Nominal,
            content_kind: BunsetsuKind::Nominal,
            rule_id: SegRule::Nominal,
            merged_from: None,
            construction: None,
            frame_match: None,
            absorbs: None,
            accepted: None,
        };
        let (origins, tokens) = (cx.line.origins(), cx.line.tokens());
        let function_part = interpret_function_part(origins, tokens, &bunsetsu, head, quote_next);
        let Some((particles, tail)) = function_part else {
            continue;
        };
        if particles.is_empty() && tail == NominalTail::None {
            continue;
        }
        if !reading_is_sound(&cx.line.tokens()[host_end..end], cx.line.tokens().get(end), &particles, &tail) {
            continue;
        }
        if let Some(&negation) = negations.first()
            && !negation_is_realized(&cx.line.tokens()[negation + 1..end], &tail)
        {
            continue;
        }
        return Some((particles, tail, end));
    }
    None
}

fn continues_into_predicate(cx: &ResolveCx, end: usize) -> bool {
    let last_is_copula_de = end
        .checked_sub(1)
        .and_then(|last| cx.line.tokens().get(last))
        .is_some_and(|token| token.is(pos::AUX_VERB) && token.surface.as_ref() == "で");
    last_is_copula_de
        && cx
            .line
            .tokens()
            .get(end)
            .is_some_and(|next| next.is(pos::VERB) || next.is(pos::ADJECTIVE) || next.is(pos::ADJECTIVAL_NOUN))
}

fn reparse_at(cx: &ResolveCx, nodes: &mut Vec<PlanNode>, index: usize) -> Option<()> {
    let host_end = token_end(&nodes[index])?;
    let full = function_run_len(cx, nodes, index);
    let before_negation = negations_in(cx, host_end..host_end + full).first().map(|at| at - host_end);
    reparse_run(cx, nodes, index, full).or_else(|| reparse_run(cx, nodes, index, before_negation?))
}

fn reparse_run(cx: &ResolveCx, nodes: &mut Vec<PlanNode>, index: usize, run_limit: usize) -> Option<()> {
    let host_start = token_start(&nodes[index])?;
    let host_end = token_end(&nodes[index])?;
    let run_len = trim_before_ka_mo(cx.line.tokens(), host_end, run_limit);
    if run_len == 0 {
        return None;
    }
    let first = lone_function_token(cx, &nodes[index + 1])?;
    let interrogative_mo = first.surface.as_ref() == "も"
        && host_end.checked_sub(1).and_then(|at| cx.line.tokens().get(at)).is_some_and(is_interrogative);
    if interrogative_mo
        || !reparse_host(cx, &nodes[index], first) || sound_fragment_follows(cx, &nodes[index + run_len]) {
        return None;
    }
    let (particles, tail, end) = longest_reading(cx, host_start, host_end, host_end + run_len)?;
    if (tail == NominalTail::None && particles.len() == 1) || continues_into_predicate(cx, end) {
        return None;
    }
    let host_rule = nodes[index].rule_id();
    let mut chain = match std::mem::replace(nodes[index].kind_mut(), PlanNodeKind::Layout(String::new())) {
        PlanNodeKind::Nominal(chain) => chain,
        PlanNodeKind::Word { text, explicitly_spaced, lex } => {
            let mut word = NominalWord::plain(text, host_rule).with_kind(WordKind::Dictionary);
            word.spaced = explicitly_spaced;
            word.lex = lex;
            NominalChainMatch::single(word, REPARSE_RULE_ID)
        }
        other => {
            nodes[index].set_kind(other);
            return None;
        }
    };
    chain.particles = particles;
    chain.tail = tail;
    nodes[index].set_kind(PlanNodeKind::Nominal(chain));
    nodes[index].origin = PlanOrigin::Tokens(NormalizedSpan::new(host_start, end));
    nodes[index].set_rule(REPARSE_RULE_ID, NodeTag::ChainNominal);
    let absorbed = cx.cover_run(nodes, index + 1, end - host_end);
    assert_eq!(absorbed, host_end..end, "the reparsed run starts where the host ends");
    sentence_idiom::drain_merged(nodes, index + 1..index + 1 + absorbed.len());
    Some(())
}

pub(super) fn reparse(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let mut index = 0;
    while index < nodes.len() {
        reparse_at(cx, nodes, index);
        index += 1;
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum QuoteHost {
    Noun,
    Open,
    Head,
}

pub(super) fn translated_without_unknown(node: &PlanNode) -> bool {
    match node.kind() {
        PlanNodeKind::Word { .. } => !node.is_unknown_word(),
        PlanNodeKind::Nominal(chain) => chain.words.iter().all(|word| !word.unknown && word.kind != WordKind::Unknown),
        PlanNodeKind::Predicate(_) | PlanNodeKind::QuotedJosa { .. } => true,
        _ => false,
    }
}

pub(super) fn quote_host(cx: &ResolveCx, nodes: &[PlanNode], index: usize) -> Option<QuoteHost> {
    let Some(previous) = index.checked_sub(1).map(|at| &nodes[at]) else {
        return Some(QuoteHost::Head);
    };
    if matches!(previous.kind(), PlanNodeKind::Punctuation { .. }) {
        return Some(QuoteHost::Head);
    }
    if !adjoins(cx, previous, &nodes[index])
        || previous.effect != NodeEffect::Plain
        || !translated_without_unknown(previous)
    {
        return None;
    }
    match orphan_before(cx.line.tokens(), previous) {
        Some(Before::Noun) => return Some(QuoteHost::Noun),
        Some(Before::Adnominal) => return None,
        None => {}
    }
    let plain_noun = matches!(previous.kind(), PlanNodeKind::Nominal(chain) if chain.particles.is_empty() && chain.tail == NominalTail::None)
        && last_token(cx.line.tokens(), previous).is_some_and(Token::is_nominal_word);
    Some(if plain_noun { QuoteHost::Noun } else { QuoteHost::Open })
}

fn is_adnominal_copula_noun(cx: &ResolveCx, node: &PlanNode) -> bool {
    let PlanNodeKind::Nominal(chain) = node.kind() else {
        return false;
    };
    let NominalTail::Copula(inflection) = &chain.tail else {
        return false;
    };
    chain.particles.is_empty()
        && inflection.polarity == Polarity::Affirmative
        && inflection.tense == Tense::NonPast
        && last_token(cx.line.tokens(), node).is_some_and(|last| last.is_da_aux() && last.form.is(JaForm::Adnominal))
}

fn quote_verb_adjoins(cx: &ResolveCx, node: &PlanNode) -> bool {
    token_end(node).is_some_and(|end| !cx.line.gap_before(end)) && quote_verb_follows(cx, node)
}

fn nominal_quote_end(cx: &ResolveCx, nodes: &[PlanNode], index: usize) -> Option<&'static str> {
    let link = nodes.get(index + 1)?;
    let end = nodes.get(index + 2)?;
    if !adjoins(cx, &nodes[index], link) || !adjoins(cx, link, end) {
        return None;
    }
    quote_form(lone_function_token(cx, link)?, QuoteUse::Link)?;
    let QuoteForm::Word(word) = quote_form(lone_function_token(cx, end)?, QuoteUse::End)? else {
        return None;
    };
    Some(word)
}

fn quote_host_without_copula(cx: &ResolveCx, nodes: &mut [PlanNode], index: usize) -> Option<QuoteHost> {
    let host = quote_host(cx, nodes, index)?;
    if host != QuoteHost::Head && is_adnominal_copula_noun(cx, &nodes[index - 1]) {
        if let PlanNodeKind::Nominal(chain) = nodes[index - 1].kind_mut() {
            chain.tail = NominalTail::None;
        }
        return Some(QuoteHost::Noun);
    }
    Some(host)
}

fn ends_in_bound_form(cx: &ResolveCx, node: &PlanNode) -> bool {
    last_token(cx.line.tokens(), node)
        .is_some_and(|last| matches!(last.form.function, JaForm::Adnominal | JaForm::Conditional | JaForm::Irrealis))
}

fn list_continues(nodes: &[PlanNode], index: usize) -> bool {
    nodes.get(index).is_none_or(|next| {
        matches!(next.kind(), PlanNodeKind::Punctuation { .. }) || translated_without_unknown(next)
    })
}

type ListTail = (&'static str, &'static str);

fn list_tail_josa(cx: &ResolveCx, nodes: &[PlanNode], index: usize) -> Option<ListTail> {
    let tail = nodes.get(index + 2)?;
    if !adjoins(cx, &nodes[index + 1], tail) {
        return None;
    }
    let QuoteForm::Attached { with_coda, without_coda } =
        quote_form(lone_function_token(cx, tail)?, QuoteUse::ListTail)?
    else {
        return None;
    };
    Some((with_coda, without_coda))
}

fn quote_list_end(cx: &ResolveCx, nodes: &[PlanNode], index: usize) -> Option<Option<ListTail>> {
    let end = nodes.get(index + 1)?;
    if !adjoins(cx, &nodes[index], end) {
        return None;
    }
    quote_form(lone_function_token(cx, end)?, QuoteUse::ListEnd)?;
    if let Some(tail) = list_tail_josa(cx, nodes, index) {
        return list_continues(nodes, index + 3).then_some(Some(tail));
    }
    list_continues(nodes, index + 2).then_some(None)
}

fn final_particle_follows_list(cx: &ResolveCx, nodes: &[PlanNode], at: usize) -> bool {
    nodes
        .get(at)
        .and_then(token_start)
        .and_then(|start| cx.line.tokens().get(start))
        .is_some_and(|token| token.is(pos::FINAL_PARTICLE))
}

pub(super) fn apply_quote_list(cx: &ResolveCx, nodes: &mut [PlanNode]) {
    for index in 0..nodes.len() {
        let Some(row) = lone_function_token(cx, &nodes[index]).and_then(|token| quote_josa(token, QuoteUse::List)) else {
            continue;
        };
        let Some(tail) = quote_list_end(cx, nodes, index) else {
            continue;
        };
        let Some(host) = quote_host_without_copula(cx, nodes, index) else {
            continue;
        };
        let kind = match host {
            QuoteHost::Head if index == 0 || final_particle_follows_list(cx, nodes, index + 2 + usize::from(tail.is_some())) => {
                continue;
            }
            QuoteHost::Head => PlanNodeKind::word(row.without_coda),
            QuoteHost::Noun => PlanNodeKind::QuotedJosa { with_coda: row.with_coda, without_coda: row.without_coda },
            QuoteHost::Open if ends_in_bound_form(cx, &nodes[index - 1]) => continue,
            QuoteHost::Open => {
                PlanNodeKind::QuotedJosa { with_coda: row.open_with_coda, without_coda: row.open_without_coda }
            }
        };
        nodes[index].rewrite(kind, QUOTE_LIST_RULE_ID, NodeTag::OrphanParticleAttach);
        nodes[index + 1].rewrite(PlanNodeKind::Layout(String::new()), QUOTE_LIST_RULE_ID, NodeTag::Other);
        if let Some((with_coda, without_coda)) = tail {
            nodes[index + 2].rewrite(
                PlanNodeKind::QuotedJosa { with_coda, without_coda },
                QUOTE_LIST_RULE_ID,
                NodeTag::OrphanParticleAttach,
            );
        }
    }
}

pub(super) fn apply_quote(cx: &ResolveCx, nodes: &mut [PlanNode]) {
    for index in 0..nodes.len() {
        let Some(token) = lone_function_token(cx, &nodes[index]) else {
            continue;
        };
        let Some(host_row) = quote_josa(token, QuoteUse::Host) else {
            continue;
        };
        let nominal =
            quote_josa(token, QuoteUse::Nominal).and_then(|row| Some((row, nominal_quote_end(cx, nodes, index)?)));
        if nominal.is_none() && !quote_verb_adjoins(cx, &nodes[index]) {
            continue;
        }
        let Some(host) = quote_host_without_copula(cx, nodes, index) else {
            continue;
        };
        let row = nominal.map_or(host_row, |(row, _)| row);
        let kind = match host {
            QuoteHost::Head => PlanNodeKind::word(row.without_coda),
            QuoteHost::Noun => PlanNodeKind::QuotedJosa { with_coda: row.with_coda, without_coda: row.without_coda },
            QuoteHost::Open => {
                PlanNodeKind::QuotedJosa { with_coda: row.open_with_coda, without_coda: row.open_without_coda }
            }
        };
        nodes[index].rewrite(kind, QUOTE_RULE_ID, NodeTag::OrphanParticleAttach);
        if let Some((_, end_word)) = nominal {
            nodes[index + 1].rewrite(PlanNodeKind::Layout(String::new()), QUOTE_RULE_ID, NodeTag::Other);
            nodes[index + 2].rewrite(PlanNodeKind::word(end_word), QUOTE_RULE_ID, NodeTag::OrphanParticleAttach);
        }
    }
}

pub(super) fn apply(cx: &ResolveCx, nodes: &mut [PlanNode]) {
    for index in 1..nodes.len() {
        let Some(token) = lone_function_token(cx, &nodes[index]) else {
            continue;
        };
        let previous = &nodes[index - 1];
        let after_interrogative = previous.rule_id() != RULE_ID && last_token(cx.line.tokens(), previous).is_some_and(is_interrogative);
        let Some(josa) = josa_of(token, quote_verb_follows(cx, &nodes[index]), after_interrogative) else {
            continue;
        };
        if sound_fragment_follows(cx, &nodes[index])
            || blocked_by_next_function(cx, nodes, index, josa.chain)
            || !host_accepts(cx, previous, &nodes[index], token, josa.chain)
        {
            continue;
        }
        nodes[index].rewrite(
            PlanNodeKind::QuotedJosa { with_coda: josa.with_coda, without_coda: josa.without_coda },
            RULE_ID,
            NodeTag::OrphanParticleAttach,
        );
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum DakeBridge {
    Spaced,
    Glued,
}

fn is_dake_bridge_text(text: &str) -> bool {
    let dots = text.chars().filter(|c| *c == '.').count();
    !text.is_empty()
        && (dots == 0 || dots >= 2)
        && text.chars().all(|c| ",、.…‥~〜ー―・".contains(c) || is_closing_bracket_punct(&c.to_string()))
}

fn is_translated_nominal_host(node: &PlanNode) -> bool {
    node.effect == NodeEffect::Plain
        && match node.kind() {
            PlanNodeKind::Word { .. } => node.tag() == NodeTag::Word,
            PlanNodeKind::Nominal(chain) => {
                chain.effect == ChainEffect::Plain
                    && chain.tail == NominalTail::None
                    && !chain.words.is_empty()
                    && chain.words.iter().all(|word| !word.unknown && word.kind != WordKind::Unknown)
            }
            _ => false,
        }
}

fn dake_bridge(nodes: &[PlanNode], index: usize) -> Option<DakeBridge> {
    let mut bridge = None;
    for node in nodes[..index].iter().rev() {
        match node.kind() {
            PlanNodeKind::Layout(_) => {}
            PlanNodeKind::KanaTail(_) => {
                bridge.get_or_insert(DakeBridge::Glued);
            }
            PlanNodeKind::Punctuation { text, opening: false, placement: PunctPlacement::Plain }
                if is_dake_bridge_text(text) =>
            {
                let found = *bridge.get_or_insert(if text.starts_with([',', '、']) {
                    DakeBridge::Spaced
                } else {
                    DakeBridge::Glued
                });
                if is_closing_bracket_punct(text) {
                    return Some(found);
                }
            }
            _ => return bridge.filter(|_| is_translated_nominal_host(node)),
        }
    }
    None
}

fn is_dake_restriction(particles: &[ParticleKind]) -> bool {
    match particles {
        [ParticleKind::Only, ..] => true,
        [only] => *only == ParticleKind::ONLY_COPULA,
        _ => false,
    }
}

fn orphan_dake_at(cx: &ResolveCx, nodes: &mut Vec<PlanNode>, index: usize) -> Option<()> {
    if !lone_function_token(cx, &nodes[index])?.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") {
        return None;
    }
    let bridge = dake_bridge(nodes, index)?;
    let start = token_start(&nodes[index])?;
    let run_len = trim_before_ka_mo(cx.line.tokens(), start, function_run_len(cx, nodes, index - 1));
    if run_len == 0 {
        return None;
    }
    let host_head = cx.line.tokens()[..start].iter().rev().find(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))?;
    let mark_head = cx.line.tokens().get(start.checked_sub(1)?)?;
    let (particles, tail, end) = [host_head, mark_head]
        .into_iter()
        .find_map(|head| longest_reading_with(cx, head, start, start, start + run_len))?;
    if !is_dake_restriction(&particles)
        || matches!(tail, NominalTail::Predicate(..))
        || continues_into_predicate(cx, end)
        || cx.line.tokens().get(end).is_some_and(|next| is_negative_adjective(next) || next.lemma_base() == "有る")
    {
        return None;
    }
    let effect = if bridge == DakeBridge::Glued { ChainEffect::SymbolCopula } else { ChainEffect::Plain };
    let absorbed = cx.cover_run(nodes, index, end - start);
    assert_eq!(absorbed, start..end, "the dake run starts at the dake token");
    nodes[index].set_kind(PlanNodeKind::Nominal(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        words: Vec::new(),
        particles,
        tail,
        rule_id: ORPHAN_DAKE_RULE_ID,
        effect,
    }));
    nodes[index].origin = PlanOrigin::Tokens(NormalizedSpan::new(start, end));
    nodes[index].set_rule(ORPHAN_DAKE_RULE_ID, NodeTag::ChainNominal);
    sentence_idiom::drain_merged(nodes, index + 1..index + absorbed.len());
    Some(())
}

pub(super) fn apply_orphan_dake(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let mut index = 1;
    while index < nodes.len() {
        orphan_dake_at(cx, nodes, index);
        index += 1;
    }
}
