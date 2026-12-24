use super::{ResolveCx, last_token, nodes_abut, token_end, token_start};
use super::lone_kana::{KANA_RULE, is_unknown_node, kana_surface, kana_surface_borrowed};
use crate::hangul::Syllable;
use crate::ja_form::JaForm;
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};
use crate::transfer::context::punct::{COMMA_MARKS, SENTENCE_END_MARKS};
use crate::transfer::grammar::nominal_chain::{NominalTail, WordKind};
use crate::transfer::orphan::{MIN_TAIL_RUN, is_tail_particle_surface, is_tail_run_word};
use crate::transfer::punct::PunctReason;
use crate::transfer::{NodeEffect, NodeTag, PlanNode, PlanNodeKind, PunctPlacement};
use crate::data_table::QUOTE_HEADS;

pub(super) const LONE_QUOTE_CLASSES: [SemClass; 3] =
    [SemClass::QuoteVerbCore, SemClass::QuoteVerbCall, SemClass::QuoteVerbLoneExtra];

fn tail_run(tokens: &[Token], nodes: &[PlanNode], index: usize) -> (Vec<usize>, usize) {
    let mut members = Vec::new();
    let mut at = index;
    while at < nodes.len() && is_unknown_node(&nodes[at])
        && kana_surface_borrowed(tokens, &nodes[at])
            .is_some_and(|s| is_tail_run_word(&s)) {
        members.push(at);
        at += 1;
        while at < nodes.len() && is_tail_filler(&nodes[at]) {
            at += 1;
        }
    }
    let end = members.last().map_or(index, |last| last + 1);
    (members, end)
}

fn is_tail_filler(node: &PlanNode) -> bool {
    node.tag() == NodeTag::KanaTail || matches!(node.kind(), PlanNodeKind::Layout(s) if s.is_empty())
}

fn tail_closes(nodes: &[PlanNode], from: usize) -> bool {
    let mut after = from;
    while after < nodes.len() && is_tail_filler(&nodes[after]) {
        after += 1;
    }
    after >= nodes.len()
        || matches!(nodes[after].kind(), PlanNodeKind::Punctuation { opening: false, .. })
}

fn is_prohibition_na(tokens: &[Token], node: &PlanNode) -> bool {
    token_start(node)
        .and_then(|start| tokens.get(start.checked_sub(1)?))
        .is_some_and(|t| {
            t.is(pos::VERB)
                && (t.form.is(JaForm::Terminal) || t.form.is(JaForm::Adnominal))
                && !semantic_class::has_base(&t.lemma, SemClass::AruIruExistenceLemma)
        })
}

fn ends_sentence_like(previous: &PlanNode) -> bool {
    if previous.effect != NodeEffect::Plain || is_unknown_node(previous) {
        return false;
    }
    match previous.kind() {
        PlanNodeKind::Predicate(chain) => chain.inflection.is_bare_final(),
        PlanNodeKind::Nominal(chain) if chain.particles.is_empty() => match &chain.tail {
            NominalTail::None => chain.words.last().is_some_and(|w| w.kind != WordKind::Unknown),
            NominalTail::Copula(inflection) | NominalTail::Predicate(_, inflection) => {
                inflection.is_bare_final()
            }
        },
        PlanNodeKind::Word { text, .. } => {
            !previous.is_unknown_word()
                && text.chars().next_back().is_some_and(|c| Syllable::from_char(c).is_some())
                && !text.ends_with(['고', '서', '며', '면'])
        }
        _ => false,
    }
}

struct TailSite<'a> {
    tokens: &'a [Token],
    index: usize,
    back: usize,
    surface: &'a str,
}

impl TailSite<'_> {
    fn drops_closing_tail(&self, nodes: &[PlanNode], closes_from: usize) -> bool {
        let prohibition_na =
            self.surface == "な" && is_prohibition_na(self.tokens, &nodes[self.index]);
        !prohibition_na && tail_closes(nodes, closes_from) && ends_sentence_like(&nodes[self.back - 1])
    }
}

fn back_over_blank_tail(nodes: &[PlanNode], index: usize) -> usize {
    let mut back = index;
    while back > 0
        && (nodes[back - 1].tag() == NodeTag::KanaTail
            || matches!(nodes[back - 1].kind(), PlanNodeKind::Layout(s) if s.trim().is_empty()))
    {
        back -= 1;
    }
    back
}

fn clear_tail_node(node: &mut PlanNode) {
    node.rewrite(PlanNodeKind::Layout(String::new()), "orphan.tail_drop", NodeTag::Other);
}

fn drop_tail_run(site: &TailSite, nodes: &mut [PlanNode], run: &[usize], run_end: usize) {
    if site.drops_closing_tail(nodes, run_end) {
        for &member in run {
            clear_tail_node(&mut nodes[member]);
        }
    }
}

fn drop_tail_particle(site: &TailSite, nodes: &mut [PlanNode]) {
    if site.drops_closing_tail(nodes, site.index + 1) {
        clear_tail_node(&mut nodes[site.index]);
    }
}

#[derive(Clone, Copy)]
enum AttachedQuoteHost {
    Predicate { polite: bool },
    Copula,
    Noun,
    Interjection,
}

impl AttachedQuoteHost {
    fn of(tokens: &[Token], previous: &PlanNode) -> Option<Self> {
        if last_token(tokens, previous).is_some_and(|last| last.is(pos::INTERJECTION)) {
            return Some(Self::Interjection);
        }
        match previous.kind() {
            PlanNodeKind::Predicate(chain) if chain.inflection.is_bare_final() => {
                Some(Self::Predicate { polite: chain.inflection.polite })
            }
            PlanNodeKind::Nominal(chain)
                if chain.tail.inflection().is_some_and(|inflection| inflection.is_bare_final()) =>
            {
                Some(Self::Copula)
            }
            _ if matches!(orphan_before(tokens, previous), Some(Before::Noun)) => Some(Self::Noun),
            _ => None,
        }
    }

    fn is_predicative(self) -> bool {
        !matches!(self, Self::Noun)
    }

    fn is_plain(self) -> bool {
        matches!(self, Self::Predicate { polite: false })
    }
}

#[derive(Clone, Copy)]
enum QuoteLink {
    Say,
    Unsaid,
    Noun,
}

fn quoted_josa(host: AttachedQuoteHost, link: QuoteLink) -> PlanNodeKind {
    let (with_coda, without_coda) = match (link, host.is_plain()) {
        (QuoteLink::Unsaid, _) => (" 하고", " 하고"),
        (QuoteLink::Say, _) if matches!(host, AttachedQuoteHost::Interjection) => (" 하고", "라고"),
        (QuoteLink::Say, true) => ("@이라고", "@라고"),
        (QuoteLink::Say, false) => ("이라고", "라고"),
        (QuoteLink::Noun, true) => ("@이라는", "@라는"),
        (QuoteLink::Noun, false) => ("이라는", "라는"),
    };
    PlanNodeKind::QuotedJosa { with_coda, without_coda }
}

fn glued_next<'a>(
    tokens: &'a [Token],
    nodes: &'a [PlanNode],
    index: usize,
) -> Option<(&'a PlanNode, &'a Token)> {
    let next = nodes.get(index + 1).filter(|next| nodes_abut(&nodes[index], next))?;
    Some((next, tokens.get(token_start(next)?)?))
}

fn lists_interjections(tokens: &[Token], nodes: &[PlanNode], index: usize) -> bool {
    glued_next(tokens, nodes, index).is_some_and(|(_, token)| token.is(pos::INTERJECTION))
}

fn quote_predicate_node_follows(tokens: &[Token], nodes: &[PlanNode], index: usize) -> bool {
    glued_next(tokens, nodes, index).is_some_and(|(next, token)| {
        matches!(next.kind(), PlanNodeKind::Predicate(_))
            && next.effect == NodeEffect::Plain
            && semantic_class::has_any(token.lemma_base(), &LONE_QUOTE_CLASSES)
    })
}

fn quote_noun_follows(tokens: &[Token], nodes: &[PlanNode], index: usize) -> bool {
    glued_next(tokens, nodes, index).is_some_and(|(next, token)| {
        matches!(next.kind(), PlanNodeKind::Nominal(_))
            && next.effect == NodeEffect::Plain
            && (semantic_class::has_text(&token.surface, SemClass::QuoteGlueNoun)
                || semantic_class::has_base(&token.lemma, SemClass::QuoteGlueNoun))
    })
}

fn leaves_saying_unsaid(tokens: &[Token], nodes: &[PlanNode], index: usize) -> bool {
    let rest = &nodes[index + 1..];
    let sentence_end = rest
        .iter()
        .position(|node| matches!(node.kind(), PlanNodeKind::Punctuation { .. }) && !punct_has(node, COMMA_MARKS))
        .unwrap_or(rest.len());
    let clause = &rest[..sentence_end];
    clause.iter().any(|node| matches!(node.kind(), PlanNodeKind::Predicate(_)))
        && !clause.iter().any(|node| {
            token_start(node)
                .zip(token_end(node))
                .and_then(|(start, end)| tokens.get(start..end))
                .is_some_and(|words| {
                    words.iter().any(|word| {
                        semantic_class::has_any(word.lemma_base(), &LONE_QUOTE_CLASSES)
                    })
                })
        })
}

fn attach_quote(site: &TailSite, nodes: &mut [PlanNode]) {
    let previous = &nodes[site.back - 1];
    if previous.effect != NodeEffect::Plain || !nodes_abut(previous, &nodes[site.index]) {
        return;
    }
    let Some(host) = AttachedQuoteHost::of(site.tokens, previous) else {
        return;
    };
    let may_quote = site.surface != "と" || host.is_predicative();
    let quote_noun = may_quote && quote_noun_follows(site.tokens, nodes, site.index);
    let closing = may_quote && tail_closes(nodes, site.index + 1);
    let exclaimed = matches!(host, AttachedQuoteHost::Interjection)
        && !lists_interjections(site.tokens, nodes, site.index);
    let link = if exclaimed && leaves_saying_unsaid(site.tokens, nodes, site.index) {
        QuoteLink::Unsaid
    } else if quote_predicate_node_follows(site.tokens, nodes, site.index)
        || (!quote_noun && (closing || exclaimed))
    {
        QuoteLink::Say
    } else if quote_noun {
        QuoteLink::Noun
    } else {
        return;
    };
    nodes[site.index].rewrite(
        quoted_josa(host, link),
        "orphan.quote_attach",
        NodeTag::OrphanParticleAttach,
    );
}

pub(super) fn apply_orphan_tail(cx: &ResolveCx, nodes: &mut [PlanNode]) {
    let tokens = cx.line.tokens();
    let mut skip_until = 0;
    for index in 1..nodes.len() {
        if index < skip_until || !is_unknown_node(&nodes[index]) {
            continue;
        }
        let Some(surface) = kana_surface(tokens, &nodes[index]) else {
            continue;
        };
        let back = back_over_blank_tail(nodes, index);
        if back == 0 {
            continue;
        }
        let site = TailSite { tokens, index, back, surface: &surface };
        let (run, run_end) = tail_run(tokens, nodes, index);
        if run.len() >= MIN_TAIL_RUN {
            skip_until = run_end;
            drop_tail_run(&site, nodes, &run, run_end);
        } else if is_tail_particle_surface(&surface) {
            drop_tail_particle(&site, nodes);
        } else if surface == "と" || surface == "って" {
            attach_quote(&site, nodes);
        }
    }
}

const FINAL_SIOS: u32 = 19;

fn skip_tail_filler_back(nodes: &[PlanNode], index: usize) -> usize {
    let mut back = index;
    while back > 0 && is_tail_filler(&nodes[back - 1]) {
        back -= 1;
    }
    back
}

fn is_punct_node(node: &PlanNode) -> bool {
    matches!(node.kind(), PlanNodeKind::Punctuation { .. })
}

fn punct_has(node: &PlanNode, set: &[char]) -> bool {
    matches!(node.kind(), PlanNodeKind::Punctuation { text,
        .. } if text.chars().any(|c| set.contains(&c)))
}

struct KanaRun {
    members: Vec<usize>,
    surface: String,
    end: usize,
}

fn unknown_kana_run(tokens: &[Token], nodes: &[PlanNode], index: usize, first: &str) -> KanaRun {
    let mut members = vec![index];
    let mut surface = first.to_owned();
    let mut at = index + 1;
    while at < nodes.len()
        && is_unknown_node(&nodes[at])
        && nodes_abut(&nodes[at - 1], &nodes[at])
        && let Some(s) = kana_surface(tokens, &nodes[at])
    {
        surface.push_str(&s);
        members.push(at);
        at += 1;
    }
    KanaRun { members, surface, end: at }
}

fn rewrite_quote_ask_run(nodes: &mut [PlanNode], index: usize, run: &KanaRun) -> bool {
    let run_end = run.end;
    let comma_ok = run.surface == "とは"
        && nodes
            .get(run_end + 1..)
            .unwrap_or_default()
            .iter()
            .find(|n| !is_punct_node(n) && !matches!(n.kind(), PlanNodeKind::Layout(_)))
            .is_none_or(|n| matches!(n.kind(), PlanNodeKind::Nominal(_)
                | PlanNodeKind::Word { .. }));
    let closes = run_end >= nodes.len()
        || punct_has(&nodes[run_end], &['?', '…'])
        || (punct_has(&nodes[run_end], COMMA_MARKS) && comma_ok);
    if !closes {
        return false;
    }
    nodes[index].rewrite(PlanNodeKind::word("라니"), "orphan.quote_ask", NodeTag::OrphanParticleAttach);
    for &member in &run.members[1..] {
        nodes[member].rewrite(PlanNodeKind::Layout(String::new()), "orphan.quote_ask", NodeTag::Other);
    }
    true
}

fn drop_tail_desu(cx: &ResolveCx, nodes: &mut [PlanNode], index: usize, back: usize, after: usize) -> bool {
    let b_tail_ok = after >= nodes.len()
        || matches!(
            nodes[after].kind(),
            PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. }
                if text.chars().all(|c| matches!(c, '!' | '…' | '.' | '。' | '」' | '』' | ')'))
        );
    if !(b_tail_ok && back > 0 && punct_has(&nodes[back - 1], SENTENCE_END_MARKS)) {
        return false;
    }
    nodes[index].rewrite(PlanNodeKind::Layout(String::new()), "orphan.tail_drop", NodeTag::Other);
    if after < nodes.len()
        && matches!(
            nodes[after].kind(),
            PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. }
                if text == "." || text == "。"
        ) {
        if let PlanNodeKind::Punctuation { text, .. } = nodes[after].kind() {
            cx.plan_punct_drops(text, PunctReason::LoneParticle);
        }
        nodes[after].set_kind(PlanNodeKind::Layout(String::new()));
    }
    true
}

fn rewrite_small_ya(nodes: &mut [PlanNode], index: usize, surface: &str) -> bool {
    let mut chars = surface.chars();
    let base = match chars.next() {
        Some('ゃ') => Some(("야", '아')),
        Some('ゅ') => Some(("유", '우')),
        Some('ょ') => Some(("요", '오')),
        _ => None,
    };
    let rest: Vec<char> = chars.collect();
    let Some((word, vowel)) = base else {
        return false;
    };
    if !(rest.iter().all(|c| matches!(c, 'っ' | 'ぁ' | 'あ' | 'ー'))
        && rest.iter().filter(|c| **c == 'っ').count() <= 1)
    {
        return false;
    }
    let korean = if rest.contains(&'っ') {
        let syllable = word.chars().next().unwrap_or('야') as u32;
        char::from_u32(syllable + FINAL_SIOS).map(String::from).unwrap_or_else(||
            word.to_string())
    } else if rest.iter().any(|c| matches!(c, 'ぁ' | 'あ' | 'ー')) {
        format!("{word}{vowel}")
    } else {
        word.to_string()
    };
    nodes[index].rewrite(PlanNodeKind::word(korean), KANA_RULE.0, KANA_RULE.1);
    true
}

fn lone_function_step(cx: &ResolveCx, nodes: &mut [PlanNode], index: usize) -> usize {
    let tokens = cx.line.tokens();
    if !is_unknown_node(&nodes[index]) || nodes[index].effect != NodeEffect::Plain {
        return index + 1;
    }
    let Some(first) = kana_surface(tokens, &nodes[index]) else {
        return index + 1;
    };
    let back = skip_tail_filler_back(nodes, index);
    let head_ok = back == 0 || is_punct_node(&nodes[back - 1]);
    let run = unknown_kana_run(tokens, nodes, index, &first);
    if head_ok
        && (run.surface == "とは" || run.surface == "ってのは")
        && rewrite_quote_ask_run(nodes, index, &run)
    {
        return run.end;
    }
    let mut after = index + 1;
    while after < nodes.len() && is_tail_filler(&nodes[after]) {
        after += 1;
    }
    let tail_ok = after >= nodes.len() || is_punct_node(&nodes[after]);
    if (first == "です" || first == "っす")
        && run.end == index + 1
        && drop_tail_desu(cx, nodes, index, back, after)
    {
        return index + 1;
    }
    if head_ok && tail_ok && run.end == index + 1 {
        rewrite_small_ya(nodes, index, &first);
    }
    index + 1
}

pub(super) fn apply_lone_function(cx: &ResolveCx, nodes: &mut [PlanNode]) {
    let mut index = 0;
    while index < nodes.len() {
        index = lone_function_step(cx, nodes, index);
    }
}

pub(super) fn apply_quote_head(cx: &ResolveCx, nodes: &mut [PlanNode]) {
    let tokens = cx.line.tokens();
    let quote_heads = QUOTE_HEADS.get();
    let mut index = 0;
    while index < nodes.len() {
        let at_head = index == 0
            || matches!(nodes[index - 1].kind(), PlanNodeKind::Punctuation { .. });
        if !at_head || !is_unknown_node(&nodes[index]) || nodes[index].effect != NodeEffect::Plain {
            index += 1;
            continue;
        }
        let Some(first) = kana_surface(tokens, &nodes[index]) else {
            index += 1;
            continue;
        };
        let second = nodes
            .get(index + 1)
            .filter(|n| is_unknown_node(n) && n.effect == NodeEffect::Plain)
            .and_then(|n| kana_surface(tokens, n))
            .filter(|s| nodes_abut(&nodes[index], &nodes[index + 1])
                && quote_heads.contains_key(format!("{first}{s}").as_str()));
        let (len, korean) = match &second {
            Some(s) => (2, quote_heads.get(format!("{first}{s}").as_str()).copied()),
            None => (1, quote_heads.get(first.as_str()).copied()),
        };
        let Some(korean) = korean else {
            index += 1;
            continue;
        };
        let end = index + len;
        let verb_follows = nodes.get(end).is_some_and(|n| {
            n.effect == NodeEffect::Plain
                && matches!(n.kind(), PlanNodeKind::Predicate(_))
                && nodes_abut(&nodes[end - 1], n)
                && token_start(n).and_then(|at| tokens.get(at)).is_some_and(|t| {
                    semantic_class::has_any(t.lemma_base(), &LONE_QUOTE_CLASSES)
                        || crate::transfer::quote_verb_licenses_tte(std::slice::from_ref(t))
                })
        });
        if !verb_follows {
            index += 1;
            continue;
        }
        if second.is_some() {
            nodes[index + 1].rewrite(PlanNodeKind::Layout(String::new()), "orphan.quote_head", NodeTag::Other);
        }
        nodes[index].rewrite(PlanNodeKind::word(korean), "orphan.quote_head", NodeTag::OrphanParticleAttach);
        index = end;
    }
}

#[derive(Clone, Copy)]
pub(super) enum Before {
    Noun,
    Adnominal,
}

pub(super) fn orphan_before(tokens: &[Token], previous: &PlanNode) -> Option<Before> {
    let ends_hangul =
        |text: &str| text.chars().next_back().is_some_and(|c| Syllable::from_char(c).is_some());
    let last = last_token(tokens, previous);
    let predicate_like = last.is_some_and(|t| t.is(pos::VERB) || t.is(pos::ADJECTIVE)
        || t.is(pos::AUX_VERB));
    let is_rentaishi = last.is_some_and(|t| t.is(pos::ADNOMINAL));
    let noun_like = |text: &str| ends_hangul(text) && !text.ends_with('다') && !predicate_like;
    match previous.kind() {
        PlanNodeKind::Nominal(chain)
            if chain.particles.is_empty()
                && chain.tail == NominalTail::None
                && chain.words.last().is_some_and(|w| w.kind != WordKind::Unknown
                    && noun_like(&w.korean)) =>
        {
            Some(if is_rentaishi { Before::Adnominal } else { Before::Noun })
        }
        PlanNodeKind::Word { text, .. }
            if matches!(previous.tag(), NodeTag::Word | NodeTag::KanaTransliterate)
                && noun_like(text) =>
        {
            Some(if is_rentaishi { Before::Adnominal } else { Before::Noun })
        }
        PlanNodeKind::Word { text, .. } if previous.tag() == NodeTag::DegreeParticle
            && text == "정도" => Some(Before::Noun),
        PlanNodeKind::Predicate(chain) if chain.inflection.is_plain_adnominal() =>
            Some(Before::Adnominal),
        _ => None,
    }
}
