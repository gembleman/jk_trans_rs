use crate::semantic_class::{self, SemClass};
use crate::token::{ctype, joined_surface, pos};
use crate::ja_form::JaForm;
use crate::transfer::context::punct::{QUESTION_MARKS, TERMINAL_MARK_CHARS};
use super::ResolveCx;
use super::{adjoins, last_token, run_token_span, token_end, token_start};
use super::node_facts::{is_interrogative, lone_function_token, negative_adjective_node};
use super::residual_function::{
    QuoteHost, quote_host, quote_verb_follows, sound_fragment_follows, translated_without_unknown,
};
use crate::token::Token;
use crate::transfer::bunsetsu::starts_content;
use crate::transfer::grammar::nominal_chain::{NominalTail, WordKind};
use crate::transfer::normalize::NormalizedSpan;
use crate::transfer::sentence_idiom;
use crate::transfer::table_eval::columns::{EnumAfterIn, EnumIn, FactsIn, TokensWithGapsIn};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, expect_column};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{FUNCTION_COVER_REF, FunctionCoverRow, FunctionCoverRowIn, FunctionCoverRowProbe};
use crate::transfer::{NodeEffect, NodeTag, PlanNode, PlanNodeKind, PlanOrigin};
use jk_trans_rules_ir::generate_schema::{CoverFact, CoverHost as Host};
use jk_trans_rules_ir::table_ir::fixed::{CoverForm, Realization};
use jk_trans_rules_ir::table_ref::col;

expect_column!(FunctionCoverRow::RUN: col::PrefixTokens);

const RULE_ID: &str = "residual.function_cover";

const CASE_JOSA: [(&str, &str); 11] = [
    ("이", "가"),
    ("과", "와"),
    ("의", "의"),
    ("에", "에"),
    ("에게", "에게"),
    ("에서", "에서"),
    ("을", "를"),
    ("은", "는"),
    ("으로", "로"),
    ("부터", "부터"),
    ("까지", "까지"),
];
const CLOSING_QUOTE_MARKS: &[char] = &['`', '\'', '"', '%', ')', ']', '}'];

fn is_verb_or_verbal_suffix_or_verb_like_aux(token: &Token) -> bool {
    let conjugates_like_verb = token.conjugation_type.is(ctype::VERB_LIKE);
    token.is(pos::VERB) || token.is(pos::SUFFIX_VERBAL) || (token.is(pos::AUX_VERB) && conjugates_like_verb)
}

fn is_verb_end(token: &Token) -> bool {
    is_verb_or_verbal_suffix_or_verb_like_aux(token)
        && matches!(token.form.function, JaForm::Terminal | JaForm::Adnominal)
        && !semantic_class::has_base(&token.lemma, SemClass::ProgressiveAuxLemma)
}

fn is_verb_stem(token: &Token) -> bool {
    is_verb_or_verbal_suffix_or_verb_like_aux(token)
        && matches!(token.form.function, JaForm::Continuative | JaForm::Irrealis)
}

fn is_verb_continuative(token: &Token) -> bool {
    is_verb_or_verbal_suffix_or_verb_like_aux(token) && token.form.is_plain(JaForm::Continuative)
}

fn is_sound_token(token: &Token) -> bool {
    let lemma = token.lemma_base();
    let short_interjection = token.surface.chars().count() <= 2 || token.surface.ends_with(['っ', 'ッ', 'ー']);
    (token.is(pos::INTERJECTION) && short_interjection)
        || (token.is(pos::ADVERB) && lemma.ends_with('っ') && lemma != token.surface.as_ref() && lemma.starts_with(token.surface.as_ref()))
}


fn is_copula_before_negation(token: &Token) -> bool {
    token.is(pos::AUX_VERB)
        || token.is_surface(pos::CASE_PARTICLE, "で")
        || (token.is(pos::CONJUNCTION) && token.lemma_base() == "で")
}

fn follows_auxiliary_or_de(cx: &ResolveCx, start: usize) -> bool {
    let before = |back: usize| start.checked_sub(back).and_then(|at| cx.line.tokens().get(at));
    before(1).is_some_and(is_copula_before_negation)
        || (before(1).is_some_and(|token| token.is(pos::BINDING_PARTICLE)) && before(2).is_some_and(is_copula_before_negation))
}

fn copula_negation_token<'a>(cx: &'a ResolveCx, node: &PlanNode) -> Option<&'a Token> {
    let token = negative_adjective_node(cx, node)?;
    token_start(node).is_some_and(|start| follows_auxiliary_or_de(cx, start)).then_some(token)
}

fn eligible_token<'a>(cx: &'a ResolveCx, node: &PlanNode) -> Option<&'a Token> {
    if let Some(negation) = copula_negation_token(cx, node) {
        return Some(negation);
    }
    let token = lone_function_token(cx, node)?;
    let (start, _) = sentence_idiom::occupied_span(node)?;
    let probe = FunctionCoverRowProbe {
        run: Some(TokensWithGapsIn::of(std::slice::from_ref(token), cx.line.origins(), start)),
        host: None,
        facts: None,
        ends_run: None,
    };
    table_eval::matching(FUNCTION_COVER_REF, &probe).next().is_some().then_some(token)
}

fn run_len(cx: &ResolveCx, nodes: &[PlanNode], first: usize) -> usize {
    let eligible = |node: &PlanNode| eligible_token(cx, node).is_some();
    if !eligible(&nodes[first]) {
        return 0;
    }
    1 + nodes[first..]
        .windows(2)
        .take_while(|pair| adjoins(cx, &pair[0], &pair[1]) && eligible(&pair[1]))
        .count()
}

fn host_of(cx: &ResolveCx, nodes: &[PlanNode], index: usize) -> Host {
    let Some(previous) = index.checked_sub(1).map(|at| &nodes[at]) else {
        return Host::None;
    };
    if matches!(previous.kind(), PlanNodeKind::Punctuation { .. })
        || !adjoins(cx, previous, &nodes[index])
        || !translated_without_unknown(previous)
        || matches!(previous.rule_id(), "lex.kana_transliterate" | "chain.kana_tail")
    {
        return Host::None;
    }
    let ends_in_particle = match previous.kind() {
        PlanNodeKind::Nominal(chain) => !chain.particles.is_empty() && chain.tail == NominalTail::None,
        PlanNodeKind::QuotedJosa { .. } => true,
        _ => false,
    };
    if ends_in_particle && previous.effect == NodeEffect::Plain {
        return Host::Josa;
    }
    match quote_host(cx, nodes, index) {
        Some(QuoteHost::Noun) => Host::Noun,
        _ => Host::Pred,
    }
}

fn is_mark_node(cx: &ResolveCx, node: &PlanNode) -> bool {
    matches!(node.kind(), PlanNodeKind::Punctuation { .. })
        && (node.event.is_some()
            || token_start(node)
                .zip(token_end(node))
                .is_some_and(|(start, end)| cx.line.tokens()[start..end].iter().all(|token| token.is(pos::SUPPLEMENTARY_SYMBOL))))
}

fn is_skippable_between(cx: &ResolveCx, node: &PlanNode) -> bool {
    let stretch_tail = is_stretch_only(cx, node) && !matches!(node.kind(), PlanNodeKind::Word { .. });
    is_mark_node(cx, node) || matches!(node.kind(), PlanNodeKind::Layout(_)) || stretch_tail
}

fn translated_host_before<'a>(cx: &ResolveCx, nodes: &'a [PlanNode], index: usize) -> Option<&'a PlanNode> {
    for node in nodes[..index].iter().rev() {
        if is_sentence_boundary(node) {
            return None;
        }
        if !is_skippable_between(cx, node) {
            let sound_like = is_sound_node(cx, node) || is_onomatopoeic_adverb(cx, node);
            return (translated_without_unknown(node) && !sound_like).then_some(node);
        }
    }
    None
}

fn is_analyzed_host(node: &PlanNode) -> bool {
    match node.kind() {
        PlanNodeKind::Predicate(_) | PlanNodeKind::Nominal(_) => true,
        PlanNodeKind::Word { .. } => !matches!(node.rule_id(), "lex.word" | "chain.adverbial"),
        _ => false,
    }
}

fn split_host(cx: &ResolveCx, nodes: &[PlanNode], index: usize, len: usize) -> Option<Host> {
    let divided_by_mark = index.checked_sub(1).is_some_and(|at| is_mark_node(cx, &nodes[at]));
    if !divided_by_mark || negation_without_verb(cx, &nodes[index..index + len]) {
        return None;
    }
    let beyond = translated_host_before(cx, nodes, index).filter(|node| is_analyzed_host(node))?;
    let plain_noun = matches!(beyond.kind(), PlanNodeKind::Nominal(chain) if chain.particles.is_empty() && chain.tail == NominalTail::None);
    Some(if plain_noun { Host::SplitNoun } else { Host::SplitPred })
}

const SOUND_FRAGMENT_MAX_CHARS: usize = 2;

fn sound_precedes(cx: &ResolveCx, first_token: usize) -> bool {
    let Some(previous) = first_token.checked_sub(1) else {
        return false;
    };
    if cx.line.gap_before(first_token) {
        return false;
    }
    if cx.line.tokens().get(previous).is_some_and(is_sound_token) {
        return true;
    }
    let fragment = |token: &Token| {
        !token.is(pos::SUPPLEMENTARY_SYMBOL) && token.surface.chars().count() <= SOUND_FRAGMENT_MAX_CHARS
    };
    previous
        .checked_sub(1)
        .is_some_and(|earlier| {
            cx.line.tokens().get(previous).is_some_and(fragment)
                && cx.line.tokens().get(earlier).is_some_and(is_sound_token)
                && !cx.line.gap_before(previous)
        })
}

fn sentence_end_follows(cx: &ResolveCx, last: &PlanNode) -> bool {
    token_end(last)
        .and_then(|end| cx.line.tokens().get(end))
        .is_none_or(|next| next.is(pos::PERIOD) && !next.surface.starts_with('.'))
}

const STRETCH_MARKS: [char; 11] = ['ー', '〜', '~', 'ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ', 'ァ', 'ィ', 'ゥ'];

fn stretched_interjection_precedes(cx: &ResolveCx, first_token: usize) -> bool {
    first_token
        .checked_sub(1)
        .and_then(|previous| cx.line.tokens().get(previous))
        .is_some_and(|previous| {
            previous.is(pos::INTERJECTION)
                && previous.surface.contains(STRETCH_MARKS)
                && !cx.line.gap_before(first_token)
        })
}

fn stretched_end_follows(cx: &ResolveCx, last: &PlanNode) -> bool {
    let Some(end) = token_end(last) else {
        return false;
    };
    stretch_fragment_at(cx, end) && clause_ends_after_stretch(cx, end)
}

fn clause_end_at(cx: &ResolveCx, at: usize) -> bool {
    cx.line.tokens().get(at).is_none_or(|next| {
        cx.line.gap_before(at) || next.is(pos::SUPPLEMENTARY_SYMBOL) || next.is(pos::FINAL_PARTICLE)
    })
}

fn clause_end_follows(cx: &ResolveCx, last: &PlanNode) -> bool {
    token_end(last).is_none_or(|end| {
        clause_end_at(cx, end)
            || (closes_on_final_particle(cx, end) && cx.line.tokens().get(end).is_some_and(starts_content))
    })
}

fn closes_on_final_particle(cx: &ResolveCx, end: usize) -> bool {
    end.checked_sub(1)
        .and_then(|last| cx.line.tokens().get(last))
        .is_some_and(|last| last.is(pos::FINAL_PARTICLE))
}

fn question_mark_follows(cx: &ResolveCx, last: &PlanNode) -> bool {
    token_end(last).is_some_and(|end| {
        !cx.line.gap_before(end) && cx.line.tokens().get(end).is_some_and(|next| next.surface.starts_with(QUESTION_MARKS))
    })
}

struct RunContext {
    quote_follows: bool,
    sentence_end_follows: bool,
    clause_end_follows: bool,
    derived_verb_before: bool,
    stretched_end_follows: bool,
    question_mark_follows: bool,
    first_token: usize,
    last_token: usize,
}

fn fact_holds(cx: &ResolveCx, context: &RunContext, token_at: usize, fact: CoverFact) -> bool {
    let before = token_at.checked_sub(1).and_then(|before| cx.line.tokens().get(before));
    let adjacent_before = |test: fn(&Token) -> bool| before.is_some_and(test) && !cx.line.gap_before(token_at);
    match fact {
        CoverFact::QuoteFollows => context.quote_follows,
        CoverFact::AfterInterrogative => before.is_some_and(is_interrogative),
        CoverFact::AfterVerbEnd => adjacent_before(is_verb_end),
        CoverFact::AfterVerbStem => adjacent_before(is_verb_stem),
        CoverFact::AfterVerbContinuative => adjacent_before(is_verb_continuative),
        CoverFact::RepeatsPrevious => {
            before.zip(cx.line.tokens().get(token_at)).is_some_and(|(before, token)| before.surface == token.surface)
                && !cx.line.gap_before(token_at)
        }
        CoverFact::SentenceEndFollows => context.sentence_end_follows,
        CoverFact::ClauseEndFollows => context.clause_end_follows,
        CoverFact::StretchedEndFollows => context.stretched_end_follows,
        CoverFact::QuestionMarkFollows => context.question_mark_follows,
        CoverFact::AfterDerivedVerb => context.derived_verb_before && token_at == context.first_token,
    }
}

fn longest_group(cx: &ResolveCx, hosts: &[Host], context: &RunContext, token_at: usize) -> Option<(usize, CoverForm)> {
    let run = &cx.line.tokens()[token_at..=context.last_token];
    let fact = |fact: CoverFact| fact_holds(cx, context, token_at, fact);
    let no_class = |_: &str| false;
    let ends_run = |consumed: usize| table_eval::truth(consumed == run.len());
    let input = FunctionCoverRowIn {
        run: TokensWithGapsIn::of(run, cx.line.origins(), token_at),
        host: EnumIn::Order(hosts),
        facts: FactsIn { lemma: None, head: None, fact: &fact, class: &no_class },
        ends_run: EnumAfterIn(&ends_run),
    };
    match table_eval::select(FUNCTION_COVER_REF, &input) {
        ShapeLookup::Selected(Chosen { row, consumed }) => Some((consumed, row.out())),
        ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
    }
}

fn leading_hosts(cx: &ResolveCx, nodes: &[PlanNode], position: usize, remaining: usize, token_at: usize) -> Vec<Host> {
    [
        sound_precedes(cx, token_at).then_some(Host::Sound),
        stretched_interjection_precedes(cx, token_at).then_some(Host::Stretched),
        split_host(cx, nodes, position, remaining),
        Some(host_of(cx, nodes, position)),
        Some(Host::Any),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn hosts_at(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    position: usize,
    remaining: usize,
    context: &RunContext,
    state: (usize, bool, bool),
) -> Vec<Host> {
    let (at, previous_attached, negation_left_open) = state;
    match (at, previous_attached, negation_left_open) {
        (0, _, _) | (_, _, true) => leading_hosts(cx, nodes, position, remaining, context.first_token + at),
        (_, true, _) => vec![Host::Josa, Host::Any],
        _ => vec![Host::Any],
    }
}

fn josa_pair(text: &str) -> Option<(&'static str, &'static str)> {
    CASE_JOSA.iter().copied().find(|(with_coda, without_coda)| [*with_coda, *without_coda].contains(&text))
}

fn follows_ascii_word(cx: &ResolveCx, node: &PlanNode) -> bool {
    token_start(node)
        .and_then(|start| start.checked_sub(1))
        .and_then(|before| cx.line.tokens().get(before))
        .is_some_and(|token| token.surface.chars().all(|character| character.is_ascii_alphabetic()))
}

fn takes_flush_josa(cx: &ResolveCx, nodes: &[PlanNode], position: usize) -> bool {
    let host = nodes[..position]
        .iter()
        .rev()
        .find(|node| !matches!(node.kind(), PlanNodeKind::Layout(_)));
    let Some(host) = host else { return false };
    if let PlanNodeKind::Punctuation { text, opening, .. } = host.kind() {
        let closes_quote = !opening && !text.is_empty() && text.chars().all(|mark| CLOSING_QUOTE_MARKS.contains(&mark));
        return closes_quote || (text.as_str() == "." && follows_ascii_word(cx, host));
    }
    let inflected = |token: &Token| token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB);
    last_token(cx.line.tokens(), host).is_some_and(|token| !inflected(token) && !token.is(pos::SUPPLEMENTARY_SYMBOL))
}

fn run_context(cx: &ResolveCx, nodes: &[PlanNode], first: usize, len: usize) -> RunContext {
    let run = cx.cover_run(nodes, first, len);
    let first_token = run.start;
    RunContext {
        quote_follows: quote_verb_follows(cx, &nodes[first + len - 1]),
        sentence_end_follows: sentence_end_follows(cx, &nodes[first + len - 1]),
        clause_end_follows: clause_end_follows(cx, &nodes[first + len - 1]),
        stretched_end_follows: stretched_end_follows(cx, &nodes[first + len - 1]),
        question_mark_follows: question_mark_follows(cx, &nodes[first + len - 1]),
        derived_verb_before: first.checked_sub(1).is_some_and(|before| {
            nodes[before].rule_id() == "lex.renyou_derived" && adjoins(cx, &nodes[before], &nodes[first])
        }),
        first_token,
        last_token: run.end - 1,
    }
}

fn realize(cx: &ResolveCx, nodes: &mut Vec<PlanNode>, first: usize, len: usize, walked: Vec<CoverStep>) -> usize {
    let mut walked = walked.into_iter();
    let context = run_context(cx, nodes, first, len);
    let mut at = 0;
    let mut position = first;
    let mut previous_attached = false;
    let mut negation_left_open = false;
    while at < len {
        let step = walked.next().unwrap_or_else(|| {
            let state = (at, previous_attached, negation_left_open);
            let hosts = hosts_at(cx, nodes, position, len - at, &context, state);
            longest_group(cx, &hosts, &context, context.first_token + at)
        });
        negation_left_open = false;
        let Some((covered, form)) = step else {
            negation_left_open = copula_negation_token(cx, &nodes[position]).is_some();
            at += 1;
            position += 1;
            previous_attached = false;
            continue;
        };
        previous_attached = matches!(form, CoverForm::Realized(Realization::Attached { .. }));
        at += covered;
        match form {
            CoverForm::Sound => {
                position += covered;
                continue;
            }
            CoverForm::Absorbed => {
                nodes[position].set_kind(PlanNodeKind::Layout(String::new()));
            }
            CoverForm::Realized(Realization::Attached { with_coda, without_coda }) => {
                nodes[position].set_kind(PlanNodeKind::QuotedJosa { with_coda, without_coda });
            }
            CoverForm::Realized(Realization::Word(text)) => {
                let josa = josa_pair(text).filter(|_| takes_flush_josa(cx, nodes, position));
                nodes[position].set_kind(josa.map_or_else(
                    || PlanNodeKind::word(text),
                    |(with_coda, without_coda)| PlanNodeKind::QuotedJosa { with_coda, without_coda },
                ));
            }
        }
        if let Some((start, end)) = run_token_span(nodes, position, position + covered) {
            nodes[position].origin = PlanOrigin::Tokens(NormalizedSpan::new(start, end));
        }
        nodes[position].set_cover_rule(RULE_ID, NodeTag::OrphanParticleAttach);
        sentence_idiom::drain_merged(nodes, position + 1..position + covered);
        position += 1;
    }
    position - first
}

fn vowel_lengthening_follows(cx: &ResolveCx, node: &PlanNode) -> bool {
    token_end(node)
        .and_then(|end| cx.line.tokens().get(end))
        .is_some_and(|next| next.surface.starts_with(['ぁ', 'ぅ', 'ぇ', 'ぉ', 'ァ', 'ィ', 'ゥ', 'ェ', 'ォ']))
}

fn negation_without_verb(cx: &ResolveCx, run: &[PlanNode]) -> bool {
    let Some((start, end)) = run.first().and_then(token_start).zip(run.last().and_then(token_end)) else {
        return false;
    };
    (start..end).any(|at| {
        let is_negation = cx.line.tokens()[at].conjugation_type.is(ctype::AUX_NU);
        let supported = at
            .checked_sub(1)
            .and_then(|before| cx.line.tokens().get(before))
            .is_some_and(|before| {
                is_verb_or_verbal_suffix_or_verb_like_aux(before)
                    || before.conjugation_type.is(ctype::AUX_MASU)
            });
        is_negation && !supported
    })
}

fn stop_mark_follows(cx: &ResolveCx, node: &PlanNode) -> bool {
    let Some(end) = token_end(node) else {
        return false;
    };
    cx.line.tokens().get(end).is_some_and(|next| next.surface.starts_with(['っ', 'ッ', 'ー'])) && clause_ends_after_stretch(cx, end)
}

fn is_audible_stretch(cx: &ResolveCx, at: usize) -> bool {
    is_stretch_surface(cx.line.tokens()[at].surface.as_ref())
}

fn stretch_fragment_at(cx: &ResolveCx, at: usize) -> bool {
    at < cx.line.tokens().len() && !cx.line.gap_before(at) && is_audible_stretch(cx, at)
}

fn clause_ends_after_stretch(cx: &ResolveCx, stretch_start: usize) -> bool {
    let after = (stretch_start..cx.line.tokens().len()).find(|&at| !is_audible_stretch(cx, at)).unwrap_or(cx.line.tokens().len());
    clause_end_at(cx, after)
}

const MAX_REPEAT_UNIT: usize = 3;

fn required_repeats(unit: usize) -> usize {
    if unit == 1 { 3 } else { 2 }
}

fn repeats_sound(cx: &ResolveCx, run_start: usize, run_end: usize) -> bool {
    let surfaces: Vec<&str> = cx.line.tokens()[run_start..run_end].iter().map(|token| token.surface.as_ref()).collect();
    (1..=MAX_REPEAT_UNIT).any(|unit| {
        let span = unit * required_repeats(unit);
        (0..(surfaces.len() + 1).saturating_sub(span))
            .any(|at| (1..required_repeats(unit)).all(|copy| surfaces[at..at + unit] == surfaces[at + copy * unit..at + (copy + 1) * unit]))
    })
}

#[derive(Clone, Copy, Eq, PartialEq, strum::IntoStaticStr)]
enum SoundContext {
    #[strum(serialize = "residual.function_cover_sound_repeat")]
    Repeated,
    #[strum(serialize = "residual.function_cover_sound_stretch")]
    Stretched,
    #[strum(serialize = "residual.function_cover_sound_neighbor")]
    Neighbor,
    #[strum(serialize = "residual.function_cover_sound_isolated")]
    Isolated,
}

fn transliterated_sound(cx: &ResolveCx, node: &PlanNode) -> Option<String> {
    let text = node.unknown_word_text()?;
    if node.effect != NodeEffect::Plain {
        return None;
    }
    let (start, end) = token_start(node).zip(token_end(node))?;
    let surface = joined_surface(&cx.line.tokens()[start..end]);
    if surface != *text || cx.line.tokens()[start..end].iter().any(carries_meaning) {
        return None;
    }
    crate::kana::transliterate_kana(text).filter(|korean| !korean.is_empty())
}

fn base_kana_count(surface: &str) -> usize {
    surface.chars().filter(|ch| !matches!(ch, 'ー' | 'っ' | 'ッ' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ャ' | 'ュ' | 'ョ' | 'ヮ')).count()
}

fn is_function_or_verb(token: &Token) -> bool {
    is_verb_or_verbal_suffix_or_verb_like_aux(token) || token.is(pos::FUNCTION_MEANING_BEARING)
}

fn carries_meaning(token: &Token) -> bool {
    is_function_or_verb(token) && base_kana_count(token.surface.as_ref()) >= 2
}

fn hangs_on_translated_host(cx: &ResolveCx, nodes: &[PlanNode], index: usize) -> bool {
    let Some(previous) = index.checked_sub(1).map(|at| &nodes[at]) else {
        return false;
    };
    let function_like = token_start(&nodes[index])
        .zip(token_end(&nodes[index]))
        .is_some_and(|(start, end)| cx.line.tokens()[start..end].iter().any(is_function_or_verb));
    function_like
        && adjoins(cx, previous, &nodes[index])
        && !matches!(previous.kind(), PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_))
        && translated_without_unknown(previous)
        && !is_sound_node(cx, previous)
}

fn has_loan_katakana(cx: &ResolveCx, node: &PlanNode) -> bool {
    token_start(node).zip(token_end(node)).is_some_and(|(start, end)| {
        cx.line.tokens()[start..end]
            .iter()
            .any(|token| token.surface.chars().any(|ch| ('ァ'..='ヺ').contains(&ch) && !matches!(ch, 'ッ' | 'ン' | 'ー')))
    })
}

fn is_sound_word(cx: &ResolveCx, node: &PlanNode) -> bool {
    matches!(node.kind(), PlanNodeKind::Word { .. })
        && node.effect == NodeEffect::Plain
        && !node.is_unknown_word()
        && is_sound_node(cx, node)
        && !has_loan_katakana(cx, node)
}

fn is_sound_node(cx: &ResolveCx, node: &PlanNode) -> bool {
    let transliterated = matches!(node.rule_id(), "lex.kana_transliterate" | "chain.kana_tail")
        || matches!(node.tag(), NodeTag::KanaTransliterate | NodeTag::KanaTail | NodeTag::LoneKana)
        || matches!(node.kind(), PlanNodeKind::KanaTail(_))
        || matches!(node.kind(), PlanNodeKind::Nominal(chain)
            if chain.words.iter().any(|word| word.kind == WordKind::KanaTransliterate));
    transliterated
        || token_start(node)
            .zip(token_end(node))
            .is_some_and(|(start, end)| end == start + 1 && cx.line.tokens().get(start).is_some_and(is_sound_token))
}

fn stretch_follows(cx: &ResolveCx, last: &PlanNode) -> bool {
    let Some(end) = token_end(last) else {
        return false;
    };
    stretch_fragment_at(cx, end)
}

const MAX_STRETCHED_RUN: usize = 2;

const STRETCH_FRAGMENT_CHARS: [char; 15] =
    ['っ', 'ッ', 'ー', '〜', '~', 'ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ', 'ァ', 'ィ', 'ゥ', 'ェ', 'ォ'];

fn stands_alone(cx: &ResolveCx, nodes: &[PlanNode], korean: &[Option<String>], first: usize, last: usize) -> bool {
    let is_bridge = |node: &PlanNode| matches!(node.kind(), PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_));
    let among_sounds = |at: usize| korean[at].is_some() || is_sound_node(cx, &nodes[at]);
    nodes[..first].iter().rposition(|node| !is_bridge(node)).is_none_or(among_sounds)
        && nodes[last + 1..].iter().position(|node| !is_bridge(node)).is_none_or(|offset| among_sounds(last + 1 + offset))
}

fn is_sentence_boundary(node: &PlanNode) -> bool {
    matches!(node.kind(), PlanNodeKind::Punctuation { text, .. }
        if text.chars().any(|c| TERMINAL_MARK_CHARS.contains(c)))
}

fn is_stretch_surface(surface: &str) -> bool {
    surface.chars().all(|ch| STRETCH_FRAGMENT_CHARS.contains(&ch))
}

fn is_stretch_only(cx: &ResolveCx, node: &PlanNode) -> bool {
    if let Some(id) = node.event {
        return cx.line.origins().event(id).is_some_and(|event| is_stretch_surface(event.presentation.surface_text()));
    }
    token_start(node).zip(token_end(node)).is_some_and(|(start, end)| {
        start < end
            && cx.line.tokens()[start..end].iter().all(|token| is_stretch_surface(token.surface.as_ref()))
    })
}

fn is_function_tail(token: &Token) -> bool {
    is_verb_or_verbal_suffix_or_verb_like_aux(token)
        || token.is(pos::PARTICLE)
        || token.is(pos::AUX_VERB)
}

fn is_sound_chain_member(cx: &ResolveCx, nodes: &[PlanNode], korean: &[Option<String>], at: usize) -> bool {
    korean[at].is_some() || (is_sound_node(cx, &nodes[at]) && !has_loan_katakana(cx, &nodes[at]))
}

fn meaning_chains(cx: &ResolveCx, nodes: &[PlanNode], korean: &[Option<String>]) -> Vec<bool> {
    let mut meaning = vec![false; nodes.len()];
    let mut first = 0;
    while first < nodes.len() {
        if !is_sound_chain_member(cx, nodes, korean, first) {
            first += 1;
            continue;
        }
        let mut last = first;
        while last + 1 < nodes.len() && is_sound_chain_member(cx, nodes, korean, last + 1) && adjoins(cx, &nodes[last], &nodes[last + 1]) {
            last += 1;
        }
        let chain_trails_meaning = trails_meaning(cx, nodes, korean, &meaning, first, last);
        meaning[first..=last].fill(chain_trails_meaning);
        first = last + 1;
    }
    meaning
}

fn is_onomatopoeic_adverb(cx: &ResolveCx, node: &PlanNode) -> bool {
    token_start(node).zip(token_end(node)).is_some_and(|(start, end)| {
        end == start + 1 && cx.line.tokens()[start].is(pos::ADVERB) && cx.line.tokens()[start].surface.ends_with(['っ', 'ッ'])
    })
}

fn trails_meaning(cx: &ResolveCx, nodes: &[PlanNode], korean: &[Option<String>], meaning: &[bool], first: usize, last: usize) -> bool {
    let Some((start, end)) = token_start(&nodes[first]).zip(token_end(&nodes[last])) else {
        return false;
    };
    let chain_tokens = &cx.line.tokens()[start..end];
    if !chain_tokens.iter().any(is_function_tail) || chain_tokens.iter().any(is_sound_token) || repeats_sound(cx, start, end) {
        return false;
    }
    let is_bridge = |node: &PlanNode| matches!(node.kind(), PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_)) || is_stretch_only(cx, node);
    for at in (0..first).rev() {
        if is_sentence_boundary(&nodes[at]) {
            return false;
        }
        if !is_bridge(&nodes[at]) {
            if korean[at].is_some() || is_sound_node(cx, &nodes[at]) {
                return meaning[at];
            }
            return !is_onomatopoeic_adverb(cx, &nodes[at]);
        }
    }
    false
}

fn classify_sound_runs(cx: &ResolveCx, nodes: &[PlanNode], korean: &[Option<String>], meaning: &[bool]) -> Vec<Option<SoundContext>> {
    let mut contexts = vec![None; nodes.len()];
    let mut first = 0;
    while first < nodes.len() {
        if korean[first].is_none() {
            first += 1;
            continue;
        }
        let mut last = first;
        while last + 1 < nodes.len() && korean[last + 1].is_some() && adjoins(cx, &nodes[last], &nodes[last + 1]) {
            last += 1;
        }
        let repeated = token_start(&nodes[first]).zip(token_end(&nodes[last])).is_some_and(|(start, end)| repeats_sound(cx, start, end));
        let hangs = (first..=last).any(|at| hangs_on_translated_host(cx, nodes, at));
        let context = if repeated {
            Some(SoundContext::Repeated)
        } else if hangs || meaning[first] {
            None
        } else if last - first < MAX_STRETCHED_RUN && stretch_follows(cx, &nodes[last]) {
            Some(SoundContext::Stretched)
        } else if stands_alone(cx, nodes, korean, first, last) {
            Some(SoundContext::Isolated)
        } else {
            None
        };
        contexts[first..=last].fill(context);
        first = last + 1;
    }
    contexts
}

fn spread_to_neighbors(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    korean: &[Option<String>],
    meaning: &[bool],
    contexts: &mut [Option<SoundContext>],
) {
    loop {
        let mut changed = false;
        for index in 0..nodes.len() {
            if korean[index].is_none() || contexts[index].is_some() || meaning[index] || hangs_on_translated_host(cx, nodes, index) {
                continue;
            }
            let sounds = |at: usize| contexts[at].is_some() || (is_sound_node(cx, &nodes[at]) && !has_loan_katakana(cx, &nodes[at]));
            let before = index > 0 && adjoins(cx, &nodes[index - 1], &nodes[index]) && sounds(index - 1);
            let after = index + 1 < nodes.len() && adjoins(cx, &nodes[index], &nodes[index + 1]) && sounds(index + 1);
            if before || after {
                contexts[index] = Some(SoundContext::Neighbor);
                changed = true;
            }
        }
        if !changed {
            return;
        }
    }
}

struct SoundGroup {
    first: usize,
    end: usize,
    context: SoundContext,
}

fn sound_groups(cx: &ResolveCx, nodes: &[PlanNode], korean: &[Option<String>], contexts: &[Option<SoundContext>]) -> Vec<SoundGroup> {
    let joinable = |at: usize| contexts[at].is_some() || is_sound_word(cx, &nodes[at]);
    let joins = |at: usize| {
        joinable(at)
            && joinable(at + 1)
            && (contexts[at].is_some() || contexts[at + 1].is_some())
            && adjoins(cx, &nodes[at], &nodes[at + 1])
    };
    let mut groups = Vec::new();
    let mut first = 0;
    while first < nodes.len() {
        let mut end = first + 1;
        while end < nodes.len() && joins(end - 1) {
            end += 1;
        }
        if let Some(context) = contexts[first..end].iter().flatten().next().copied()
            && korean[first..end].iter().any(Option::is_some)
        {
            groups.push(SoundGroup { first, end, context });
        }
        first = end;
    }
    groups
}

fn apply_sound(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let korean: Vec<Option<String>> = nodes.iter().map(|node| transliterated_sound(cx, node)).collect();
    if korean.iter().all(Option::is_none) {
        return;
    }
    let meaning = meaning_chains(cx, nodes, &korean);
    let mut contexts = classify_sound_runs(cx, nodes, &korean, &meaning);
    spread_to_neighbors(cx, nodes, &korean, &meaning, &mut contexts);
    let groups = sound_groups(cx, nodes, &korean, &contexts);
    for group in groups.iter().rev() {
        let text: String = (group.first..group.end)
            .map(|at| match (&korean[at], nodes[at].kind()) {
                (Some(korean), _) => korean.clone(),
                (None, PlanNodeKind::Word { text, .. }) => text.clone(),
                _ => String::new(),
            })
            .collect();
        if let Some((start, end)) = run_token_span(nodes, group.first, group.end) {
            nodes[group.first].origin = PlanOrigin::Tokens(NormalizedSpan::new(start, end));
        }
        nodes[group.first].rewrite_cover(
            PlanNodeKind::word(text),
            <&str>::from(group.context),
            NodeTag::KanaTransliterate,
        );
        sentence_idiom::drain_merged(nodes, group.first + 1..group.end);
    }
}

const MAX_CUT_HEAD_CHARS: usize = 2;
const MAX_SHORT_SOUND_CHARS: usize = 6;
const SOUND_HEAD_KANA: [char; 6] = ['れ', 'る', 'ん', 'ゃ', 'ろ', 'り'];
const SOUND_TAIL_EXTRA_KANA: [char; 5] = ['ず', 'や', 'っ', 'し', 'ょ'];

fn is_plain_kana(ch: char) -> bool {
    ('ぁ'..='ゖ').contains(&ch) || ('ァ'..='ヺ').contains(&ch) || ch == 'ー'
}

fn is_untranslated_head(cx: &ResolveCx, node: &PlanNode) -> bool {
    let Some(text) = node.unknown_word_text() else {
        return false;
    };
    node.effect == NodeEffect::Plain
        && text.chars().count() <= MAX_CUT_HEAD_CHARS
        && text.chars().all(|ch| SOUND_HEAD_KANA.contains(&ch))
        && transliterated_sound(cx, node).is_some()
}

fn closes_sound_section(cx: &ResolveCx, node: &PlanNode) -> bool {
    matches!(node.kind(), PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_)) && !is_stretch_only(cx, node)
}

fn cut_head_section_end(cx: &ResolveCx, nodes: &[PlanNode], head: usize) -> usize {
    let mut end = head + 1;
    while end < nodes.len() && !closes_sound_section(cx, &nodes[end]) && adjoins(cx, &nodes[end - 1], &nodes[end]) {
        end += 1;
    }
    end
}

fn section_surface(cx: &ResolveCx, nodes: &[PlanNode], first: usize, end: usize) -> Option<String> {
    let (start, stop) = run_token_span(nodes, first, end)?;
    Some(joined_surface(&cx.line.tokens()[start..stop]).into_owned())
}

fn tail_keeps_meaning(token: &Token) -> bool {
    let sound_function = token.surface.chars().all(|ch| SOUND_HEAD_KANA.contains(&ch) || SOUND_TAIL_EXTRA_KANA.contains(&ch));
    let function_like = is_function_or_verb(token) || token.is(pos::PARTICLE);
    (function_like && !sound_function) || carries_meaning(token)
}

fn heard_beside(cx: &ResolveCx, node: &PlanNode) -> bool {
    let audible = token_start(node)
        .zip(token_end(node))
        .is_some_and(|(start, end)| cx.line.tokens()[start..end].iter().any(|token| base_kana_count(token.surface.as_ref()) >= 1));
    audible && is_sound_node(cx, node) && !has_loan_katakana(cx, node)
}

fn tail_is_sound_shaped(cx: &ResolveCx, nodes: &[PlanNode], surface: &str) -> bool {
    let short_stretch = surface.ends_with(|ch| STRETCH_FRAGMENT_CHARS.contains(&ch)) && surface.chars().count() <= MAX_SHORT_SOUND_CHARS;
    short_stretch
        || nodes.iter().any(|node| {
            is_onomatopoeic_adverb(cx, node)
                || token_start(node)
                    .zip(token_end(node))
                    .is_some_and(|(start, end)| cx.line.tokens()[start..end].iter().any(is_sound_token))
        })
}

fn sound_beside(cx: &ResolveCx, nodes: &[PlanNode], first: usize, end: usize) -> bool {
    let is_bridge = |node: &PlanNode| matches!(node.kind(), PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_));
    let is_sound = |node: &PlanNode| heard_beside(cx, node);
    nodes[..first].iter().rev().find(|node| !is_bridge(node)).is_some_and(is_sound)
        || nodes[end..].iter().find(|node| !is_bridge(node)).is_some_and(is_sound)
}

fn apply_cut_head(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let mut first = 0;
    while first < nodes.len() {
        let starts_section = first == 0 || closes_sound_section(cx, &nodes[first - 1]);
        if !starts_section || !is_untranslated_head(cx, &nodes[first]) || translated_host_before(cx, nodes, first).is_some() {
            first += 1;
            continue;
        }
        let end = cut_head_section_end(cx, nodes, first);
        let section_closed = end == nodes.len() || closes_sound_section(cx, &nodes[end]);
        let surface = section_surface(cx, nodes, first, end);
        let tail_tokens = run_token_span(nodes, first, end).map(|(start, stop)| &cx.line.tokens()[start + 1..stop]);
        let readable = end > first + 1
            && section_closed
            && surface.as_deref().is_some_and(|surface| surface.chars().all(is_plain_kana))
            && tail_tokens.is_some_and(|tokens| !tokens.iter().any(tail_keeps_meaning));
        let sound = readable
            && surface
                .as_deref()
                .is_some_and(|surface| tail_is_sound_shaped(cx, &nodes[first + 1..end], surface) || sound_beside(cx, nodes, first, end));
        let korean = surface.as_deref().filter(|_| sound).and_then(crate::kana::transliterate_kana).filter(|korean| !korean.is_empty());
        let Some(korean) = korean else {
            first = end;
            continue;
        };
        if let Some((start, stop)) = run_token_span(nodes, first, end) {
            nodes[first].origin = PlanOrigin::Tokens(NormalizedSpan::new(start, stop));
        }
        nodes[first].rewrite_cover(
            PlanNodeKind::word(korean),
            "residual.function_cover_sound_cut_head",
            NodeTag::KanaTransliterate,
        );
        sentence_idiom::drain_merged(nodes, first + 1..end);
        first += 1;
    }
}

fn is_sound_run(cx: &ResolveCx, nodes: &[PlanNode], index: usize, len: usize) -> bool {
    let last = &nodes[index + len - 1];
    let repeated = token_start(&nodes[index]).zip(token_end(last)).is_some_and(|(start, end)| repeats_sound(cx, start, end));
    let analyzed_host = translated_host_before(cx, nodes, index).is_some_and(is_analyzed_host);
    let cut_off_tail = sound_fragment_follows(cx, last)
        && stop_mark_follows(cx, last)
        && analyzed_host
        && !negation_without_verb(cx, &nodes[index..index + len]);
    repeated || vowel_lengthening_follows(cx, last) || (sound_fragment_follows(cx, last) && !cut_off_tail)
}

fn len_before_negation(cx: &ResolveCx, nodes: &[PlanNode], index: usize, len: usize) -> usize {
    nodes[index..index + len].iter().position(|node| copula_negation_token(cx, node).is_some()).unwrap_or(len)
}

type CoverStep = Option<(usize, CoverForm)>;

fn len_before_uncovered_negation(cx: &ResolveCx, nodes: &[PlanNode], index: usize, len: usize) -> (usize, Vec<CoverStep>) {
    let context = run_context(cx, nodes, index, len);
    let mut steps = Vec::new();
    let mut at = 0;
    let mut previous_attached = false;
    while at < len {
        let hosts = hosts_at(cx, nodes, index + at, len - at, &context, (at, previous_attached, false));
        let step = longest_group(cx, &hosts, &context, context.first_token + at);
        match step {
            Some((covered, form)) => {
                previous_attached = matches!(form, CoverForm::Realized(Realization::Attached { .. }));
                at += covered;
            }
            None if copula_negation_token(cx, &nodes[index + at]).is_some() => return (at, Vec::new()),
            None => {
                previous_attached = false;
                at += 1;
            }
        }
        steps.push(step);
    }
    (len, steps)
}

pub(super) fn apply(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let mut index = 0;
    while index < nodes.len() {
        let mut len = if copula_negation_token(cx, &nodes[index]).is_some() { 0 } else { run_len(cx, nodes, index) };
        let mut sound = len > 0 && is_sound_run(cx, nodes, index, len);
        let mut steps = Vec::new();
        if len > 0 {
            let (kept, walked) = if sound {
                (len_before_negation(cx, nodes, index, len), Vec::new())
            } else {
                len_before_uncovered_negation(cx, nodes, index, len)
            };
            if kept == len {
                steps = walked;
            } else if kept > 0 {
                sound = is_sound_run(cx, nodes, index, kept);
            }
            len = kept;
        }
        if len == 0 {
            index += 1;
            continue;
        }
        index += if sound { len } else { realize(cx, nodes, index, len, steps) };
    }
    apply_sound(cx, nodes);
    apply_cut_head(cx, nodes);
}
