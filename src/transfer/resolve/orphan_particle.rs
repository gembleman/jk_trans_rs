use crate::token::{joined_surface, pos};

use super::ResolveCx;
use super::function_passes::{Before, orphan_before};
use super::node_facts::{is_interrogative, is_quote_verb, is_sound_fragment, plain_noun_before};
use super::{adjoins, nodes_abut, token_end, token_start};
use super::lone_kana::{is_stutter_sep, is_unknown_node};
use crate::semantic_class::{self, SemClass};
use crate::token::Token;
use crate::transfer::rewrite_table::CommonList;
use crate::transfer::orphan::quoted_josa_form;
use crate::transfer::grammar::nominal_chain::NominalTail;
use crate::transfer::table_eval::columns::{EnumIn, FactsIn};
use crate::transfer::table_eval::handle::{Chosen, Row, ShapeLookup};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    ORPHAN_PARTICLE_REF, OrphanParticleRow, OrphanParticleRowIn, OrphanParticleRowProbe,
};
use crate::transfer::{NodeEffect, NodeTag, PlanNode, PlanNodeKind};
use crate::transfer::context::punct::{is_comma_surface, is_exclamation_surface, is_tilde_surface};
use jk_trans_rules_ir::generate_schema::{
    OrphanHead, OrphanNextCond, OrphanPlace, OrphanSlot, OrphanSuffix,
};
use jk_trans_rules_ir::table_ir::fixed::{OrphanOutcome, Realization};

#[derive(Clone, Copy)]
struct PrecedingFacts {
    after_time_word: bool,
    after_interrogative: bool,
}

const NO_PRECEDING_FACTS: PrecedingFacts =
    PrecedingFacts { after_time_word: false, after_interrogative: false };

#[derive(Clone, Copy)]
struct Surroundings<'a> {
    place: OrphanPlace,
    suffix: Option<OrphanSuffix>,
    next: Option<&'a Token>,
    holds: &'a dyn Fn(OrphanNextCond) -> bool,
}

fn no_next_condition(_: OrphanNextCond) -> bool {
    false
}

fn no_class(_: &str) -> bool {
    false
}

const NO_SURROUNDINGS: Surroundings<'static> = Surroundings {
    place: OrphanPlace::Direct,
    suffix: None,
    next: None,
    holds: &no_next_condition,
};

fn is_table_particle(token: &Token) -> bool {
    let probe = OrphanParticleRowProbe {
        particle: Some(Some(token)),
        slot: Some(EnumIn::Value(OrphanSlot::Late)),
        head: None,
        after_time_word: None,
        after_interrogative: None,
        place: None,
        suffix: None,
        next: None,
        facts: None,
    };
    table_eval::matching(ORPHAN_PARTICLE_REF, &probe).next().is_some()
}

fn lookup_row(
    token: &Token,
    slot: OrphanSlot,
    head: OrphanHead,
    preceding: PrecedingFacts,
    around: Surroundings,
) -> Option<Row<OrphanParticleRow>> {
    let suffix_is = |wanted: OrphanSuffix| around.suffix == Some(wanted);
    let input = OrphanParticleRowIn {
        particle: Some(token),
        slot: EnumIn::Value(slot),
        head: EnumIn::Value(head),
        after_time_word: EnumIn::Value(table_eval::truth(preceding.after_time_word)),
        after_interrogative: EnumIn::Value(table_eval::truth(preceding.after_interrogative)),
        place: EnumIn::Value(around.place),
        suffix: EnumIn::Fits(&suffix_is),
        next: around.next,
        facts: FactsIn { lemma: None, head: None, fact: around.holds, class: &no_class },
    };
    match table_eval::select(ORPHAN_PARTICLE_REF, &input) {
        ShapeLookup::Selected(Chosen { row, .. }) => Some(row),
        ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
    }
}

fn late_head(chained: bool) -> OrphanHead {
    if chained { OrphanHead::Josa } else { OrphanHead::Noun }
}

fn select_row(
    token: &Token,
    before_token: &Token,
    chained: bool,
    around: Surroundings,
) -> Option<Row<OrphanParticleRow>> {
    let preceding = PrecedingFacts {
        after_time_word: !chained && is_time_word(before_token),
        after_interrogative: !chained && is_interrogative(before_token),
    };
    lookup_row(token, OrphanSlot::Late, late_head(chained), preceding, around)
}

fn realization_of(row: Row<OrphanParticleRow>) -> Option<Realization> {
    let OrphanOutcome::Realized(realization) = row.out() else {
        return None;
    };
    Some(realization)
}

fn early_head(before: Before) -> OrphanHead {
    match before {
        Before::Noun => OrphanHead::Noun,
        Before::Adnominal => OrphanHead::Adnominal,
    }
}

fn early_realization(token: &Token, head: OrphanHead) -> Option<Realization> {
    realization_of(lookup_row(token, OrphanSlot::Early, head, NO_PRECEDING_FACTS, NO_SURROUNDINGS)?)
}

fn realized_kind(realization: Realization) -> PlanNodeKind {
    match realization {
        Realization::Attached { with_coda, without_coda } => {
            PlanNodeKind::QuotedJosa { with_coda, without_coda }
        }
        Realization::Word(text) => {
            PlanNodeKind::word(text)
        }
    }
}

const RULE_ID: &str = "lex.orphan_particle";
const EARLY_RULE_ID: &str = "orphan.particle_attach";

fn slot_rule_id(slot: OrphanSlot) -> &'static str {
    match slot {
        OrphanSlot::Early => EARLY_RULE_ID,
        OrphanSlot::Late => RULE_ID,
    }
}

fn is_orphan_particle_node(node: &PlanNode) -> bool {
    node.rule_id() == RULE_ID && matches!(node.kind(), PlanNodeKind::QuotedJosa { .. })
}

fn is_strict(suffix: OrphanSuffix) -> bool {
    matches!(suffix, OrphanSuffix::Percent | OrphanSuffix::Exclamation | OrphanSuffix::AngleNoun)
}

fn symbol_place(suffix: OrphanSuffix) -> OrphanPlace {
    if is_strict(suffix) { OrphanPlace::StrictSymbol } else { OrphanPlace::RelaxedSymbol }
}

fn is_closing_tag(symbols: &[&str]) -> bool {
    let joined: String = symbols.concat();
    joined
        .strip_prefix("</")
        .and_then(|rest| rest.strip_suffix('>'))
        .is_some_and(|name| name.chars().all(|character| character.is_ascii_alphanumeric()))
}

fn is_tag_name_node(cx: &ResolveCx, nodes: &[PlanNode], at: usize) -> bool {
    let node = &nodes[at];
    let (Some(start), Some(end)) = (token_start(node), token_end(node)) else {
        return false;
    };
    let slash_before = at.checked_sub(1).is_some_and(|before| {
        nodes_abut(&nodes[before], node)
            && start
                .checked_sub(1)
                .is_some_and(|slash| cx.line.tokens()[slash].surface.as_ref() == "/")
    });
    start < end
        && slash_before
        && matches!(node.kind(), PlanNodeKind::Nominal(chain) if chain.particles.is_empty() && chain.tail == NominalTail::None)
        && cx.line.tokens()[start..end]
            .iter()
            .all(|token| token.surface.chars().all(|character| character.is_ascii_alphanumeric()))
}

fn symbol_suffix_before(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    index: usize,
    particle_start: usize,
) -> Option<(usize, OrphanSuffix)> {
    if cx.line.gap_before(particle_start) {
        return None;
    }
    let mut first_symbol = index;
    let mut next_token_start = particle_start;
    while first_symbol > 0 {
        let node = &nodes[first_symbol - 1];
        if !matches!(node.kind(), PlanNodeKind::Punctuation { .. })
            && !is_tag_name_node(cx, nodes, first_symbol - 1)
        {
            break;
        }
        let (Some(start), Some(end)) = (token_start(node), token_end(node)) else {
            return None;
        };
        if end != next_token_start || cx.line.gap_before(start) {
            return None;
        }
        next_token_start = start;
        first_symbol -= 1;
    }
    if first_symbol == index {
        return None;
    }

    let anchor_index = first_symbol.checked_sub(1)?;
    let anchor = &nodes[anchor_index];
    if anchor.effect != NodeEffect::Plain || !adjoins(cx, anchor, &nodes[first_symbol]) {
        return None;
    }
    let anchor_start = token_start(anchor)?;

    let symbol_start = token_start(&nodes[first_symbol])?;
    let symbol_end = token_end(&nodes[index - 1])?;
    if symbol_end != particle_start {
        return None;
    }
    let symbols: Vec<&str> = cx.line.tokens()[symbol_start..symbol_end]
        .iter()
        .map(|token| token.surface.as_ref())
        .collect();

    let suffix = if symbols.as_slice() == ["%"] {
        OrphanSuffix::Percent
    } else if symbols.iter().all(|surface| is_exclamation_surface(surface)) {
        OrphanSuffix::Exclamation
    } else if symbols.len() == 1
        && matches!(
            symbols[0],
            "〟" | "」" | "』" | ")" | "】" | "〕" | "〉" | "》" | "”" | "’"
        )
    {
        OrphanSuffix::ClosingQuote
    } else if symbols.as_slice() == [">"]
        && angle_delimited_plain_noun(cx, anchor, anchor_start, symbol_start)
    {
        OrphanSuffix::AngleNoun
    } else if is_closing_tag(&symbols) {
        OrphanSuffix::ClosingTag
    } else if symbols.iter().all(|surface| CommonList::OrphanBridgeMarks.contains(surface)) {
        OrphanSuffix::BridgeMark
    } else {
        return None;
    };

    if !plain_symbol_host_before(cx, anchor, suffix) {
        return None;
    }
    Some((anchor_index, suffix))
}

fn host_korean(node: &PlanNode) -> Option<&str> {
    match node.kind() {
        PlanNodeKind::Word { text, .. } => Some(text),
        PlanNodeKind::Nominal(chain) => chain.words.last().map(|word| word.korean.as_str()),
        _ => None,
    }
}

fn append_to_host(node: &mut PlanNode, suffix: &str) {
    match node.kind_mut() {
        PlanNodeKind::Word { text, .. } => text.push_str(suffix),
        PlanNodeKind::Nominal(chain) => {
            if let Some(word) = chain.words.last_mut() {
                word.push_text(suffix);
            }
        }
        _ => {}
    }
}

fn comma_host_before(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    index: usize,
    particle_start: usize,
    particle: &str,
) -> Option<usize> {
    let host_index = index.checked_sub(2)?;
    let comma = &nodes[index - 1];
    if !matches!(comma.kind(), PlanNodeKind::Punctuation { .. }) {
        return None;
    }
    let comma_start = token_start(comma)?;
    if !adjoins(cx, comma, &nodes[index])
        || comma_start + 1 != particle_start
        || cx.line.gap_before(comma_start)
        || !is_comma_surface(cx.line.tokens()[comma_start].surface.as_ref())
    {
        return None;
    }
    let host = &nodes[host_index];
    if !nodes_abut(host, comma) || !plain_noun_before(cx, host, particle) {
        return None;
    }
    let host_token = &cx.line.tokens()[comma_start - 1];
    let stutter_sized = host_token.surface.chars().count() <= 2
        && host_token
            .surface
            .chars()
            .all(|character| matches!(character, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー'));
    (!stutter_sized).then_some(host_index)
}

fn angle_delimited_plain_noun(
    cx: &ResolveCx,
    anchor: &PlanNode,
    anchor_start: usize,
    close: usize,
) -> bool {
    let Some(anchor_end) = token_end(anchor) else {
        return false;
    };
    if anchor_end != close
        || anchor_start == 0
        || cx.line.tokens()[anchor_start - 1].surface.as_ref() != "<"
    {
        return false;
    }
    if cx.line.gap_before(anchor_start) {
        return false;
    }
    let Some((start, end)) = token_start(anchor).zip(token_end(anchor)) else {
        return false;
    };
    if start != anchor_start || start >= end {
        return false;
    }
    if !cx.line.run_is_joined(start..close + 1)
        || !matches!(anchor.kind(), PlanNodeKind::Nominal(chain) if chain.particles.is_empty() && chain.tail == NominalTail::None)
    {
        return false;
    }
    cx.line.tokens()[start..end].iter().all(|token| {
        (token.is(pos::NOUN) || token.is(pos::PRONOUN) || token.is(pos::SUFFIX))
            && token.surface.chars().all(is_japanese_noun_character)
    })
}

fn is_japanese_noun_character(character: char) -> bool {
    matches!(character, '一'..='龯' | '々' | 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー')
}

fn plain_symbol_host_before(cx: &ResolveCx, previous: &PlanNode, suffix: OrphanSuffix) -> bool {
    if plain_noun_before(cx, previous, "") {
        return true;
    }
    if previous.effect != NodeEffect::Plain
        || !matches!(previous.kind(), PlanNodeKind::Nominal(chain) if chain.particles.is_empty() && chain.tail == NominalTail::None)
    {
        return false;
    }
    let (Some(start), Some(end)) = (token_start(previous), token_end(previous)) else {
        return false;
    };
    if start >= end || !cx.line.tokens()[end - 1].is(pos::NOUN) {
        return false;
    }
    let PlanNodeKind::Nominal(chain) = previous.kind() else {
        return false;
    };
    let Some(word) = chain.words.last() else {
        return false;
    };
    if word.korean.is_empty() || word.spaced || word.unknown {
        return false;
    }
    let surfaces = joined_surface(&cx.line.tokens()[start..end]);
    match suffix {
        OrphanSuffix::Percent => cx.line.tokens()[end - 1].is(pos::NOUN_NUMERAL),
        OrphanSuffix::Exclamation => {
            !surfaces.is_empty()
                && surfaces
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric())
        }
        OrphanSuffix::ClosingQuote
        | OrphanSuffix::AngleNoun
        | OrphanSuffix::ClosingTag
        | OrphanSuffix::BridgeMark => false,
    }
}

fn symbol_bridge_is_repeated_vocative_stutter(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    host_index: usize,
    particle_index: usize,
    suffix: OrphanSuffix,
) -> bool {
    if suffix != OrphanSuffix::Exclamation {
        return false;
    }
    let host = &nodes[host_index];
    let (Some(host_start), Some(host_end)) = (token_start(host), token_end(host)) else {
        return false;
    };
    if host_end != host_start + 1
        || host.effect != NodeEffect::Plain
        || !matches!(host.kind(), PlanNodeKind::Nominal(chain) if chain.particles.is_empty() && chain.tail == NominalTail::None)
    {
        return false;
    }
    let host_token = &cx.line.tokens()[host_start];
    let host_surface = host_token.surface.as_ref();
    let kana_count = host_surface.chars().count();
    if !host_token.is(pos::NOUN)
        || !(2..=4).contains(&kana_count)
        || !host_surface
            .chars()
            .all(|character| matches!(character, 'ぁ'..='ゖ' | 'ァ'..='ヺ'))
    {
        return false;
    }
    let Some(initial) = host_surface.chars().next() else {
        return false;
    };
    let initial = initial.to_string();

    let mut at = particle_index;
    let mut previous_end = None;
    let mut run_len = 0;
    while at < nodes.len() && is_unknown_node(&nodes[at]) {
        let (Some(start), Some(end)) = (token_start(&nodes[at]), token_end(&nodes[at])) else {
            return false;
        };
        if end != start + 1
            || previous_end.is_some_and(|previous| previous != start)
            || cx.line.gap_before(start)
            || !cx.line.tokens()[start].is(pos::PARTICLE)
            || cx.line.tokens()[start].surface.as_ref() != initial.as_str()
            || !is_table_particle(&cx.line.tokens()[start])
        {
            break;
        }
        run_len += 1;
        if run_len > 4 {
            return false;
        }
        previous_end = Some(end);
        at += 1;
    }
    if run_len == 0 {
        return false;
    }
    let Some(repeated_host) = nodes.get(at) else {
        return false;
    };
    let (Some(repeat_start), Some(repeat_end)) =
        (token_start(repeated_host), token_end(repeated_host))
    else {
        return false;
    };
    if repeat_end != repeat_start + 1
        || !adjoins(cx, &nodes[at - 1], repeated_host)
        || repeated_host.effect != NodeEffect::Plain
        || !matches!(repeated_host.kind(), PlanNodeKind::Nominal(chain) if chain.particles.is_empty() && chain.tail == NominalTail::None)
    {
        return false;
    }
    let repeated_token = &cx.line.tokens()[repeat_start];
    repeated_token.is(pos::NOUN)
        && repeated_token.surface.as_ref() == host_surface
        && repeated_token.lemma == host_token.lemma
}

fn has_following_content(cx: &ResolveCx, nodes: &[PlanNode], index: usize) -> bool {
    let mut at = index + 1;
    let mut previous_end = token_end(&nodes[index]);
    let mut particle_count = 1;
    while at < nodes.len() && is_unknown_node(&nodes[at]) {
        let (Some(start), Some(end)) = (token_start(&nodes[at]), token_end(&nodes[at])) else {
            return false;
        };
        if end != start + 1
            || !adjoins(cx, &nodes[at - 1], &nodes[at])
            || !is_table_particle(&cx.line.tokens()[start])
        {
            break;
        }
        particle_count += 1;
        if particle_count > 4 {
            return false;
        }
        previous_end = Some(end);
        at += 1;
    }
    while at < nodes.len() && is_opening_quote_node(cx, &nodes[at]) {
        if !adjoins(cx, &nodes[at - 1], &nodes[at]) {
            return false;
        }
        previous_end = token_end(&nodes[at]);
        at += 1;
    }
    let before_events = at;
    while nodes.get(at).is_some_and(|node| node.event.is_some()) {
        at += 1;
    }
    let crossed_events = at != before_events;
    let Some(next) = nodes.get(at) else {
        return false;
    };
    let Some(start) = token_start(next) else {
        return false;
    };
    if Some(start) != previous_end
        || (!crossed_events && cx.line.gap_before(start))
        || is_unknown_node(next)
    {
        return false;
    }
    let Some(token) = cx.line.tokens().get(start) else {
        return false;
    };
    !token.is(pos::INTERJECTION) && !token.is(pos::SUPPLEMENTARY_SYMBOL) && !token.is(pos::PARTICLE) && !token.is(pos::AUX_VERB)
}

fn is_opening_quote_node(cx: &ResolveCx, node: &PlanNode) -> bool {
    let PlanNodeKind::Punctuation { opening: true, .. } = node.kind() else {
        return false;
    };
    let (Some(start), Some(end)) = (token_start(node), token_end(node)) else {
        return false;
    };
    let opener = &cx.line.tokens()[start];
    end == start + 1
        && matches!(opener.surface.as_ref(), "「" | "『" | "“" | "‘")
}

fn ni_before_topic_blocks(cx: &ResolveCx, nodes: &[PlanNode], index: usize, start: usize) -> bool {
    let tokens = cx.line.tokens();
    let next_unknown_surface = nodes
        .get(index + 1)
        .filter(|node| is_unknown_node(node))
        .and_then(token_start)
        .and_then(|at| tokens.get(at))
        .map(|token| token.surface.as_ref());
    if next_unknown_surface != Some("は") {
        return true;
    }
    let after_topic = start + 2;
    let Some(next) = tokens.get(after_topic) else {
        return false;
    };
    if next.is(pos::VERB) || next.is(pos::ADJECTIVE) {
        return true;
    }
    (next.is(pos::NOUN_COMMON_SURU_CAPABLE) || next.is(pos::NOUN_COMMON_GENERAL))
        && tokens.get(after_topic + 1).is_some_and(|token| token.lemma_base() == "為る")
        && tokens.get(after_topic + 2).is_some_and(|token| token.lemma_base() == "れる")
}

fn dake_before_aru_te(tokens: &[Token], start: usize) -> bool {
    tokens.get(start + 1).is_some_and(|token| token.lemma_base() == "有る")
        && tokens.get(start + 2).is_some_and(|token| token.surface.as_ref() == "て")
}

fn symbol_chain_lookahead_blocks(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    index: usize,
    start: usize,
    suffix: OrphanSuffix,
    surface: &str,
) -> bool {
    match surface {
        "に" => is_strict(suffix) && ni_before_topic_blocks(cx, nodes, index, start),
        "だけ" => dake_before_aru_te(cx.line.tokens(), start),
        _ => false,
    }
}

fn is_time_word(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        || semantic_class::has_sym(token.surface.sym(), SemClass::TimeWordSurface)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SitePath {
    EarlyDirect,
    EarlyAcrossEllipsis,
    EarlyRotatedBeforeComma,
    LateDirect,
    LateSymbolSuffix(OrphanSuffix),
    LateCommaHost,
}

impl SitePath {
    fn place(self) -> OrphanPlace {
        match self {
            SitePath::LateSymbolSuffix(suffix) => symbol_place(suffix),
            SitePath::LateCommaHost => OrphanPlace::Comma,
            SitePath::EarlyDirect
            | SitePath::EarlyAcrossEllipsis
            | SitePath::EarlyRotatedBeforeComma
            | SitePath::LateDirect => OrphanPlace::Direct,
        }
    }

    fn suffix(self) -> Option<OrphanSuffix> {
        match self {
            SitePath::LateSymbolSuffix(suffix) => Some(suffix),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct OrphanSite {
    host: usize,
    head: OrphanHead,
    path: SitePath,
    move_to: Option<usize>,
}

impl OrphanSite {
    fn is_chained(&self) -> bool {
        self.head == OrphanHead::Josa
    }
}

fn single_particle_span(cx: &ResolveCx, nodes: &[PlanNode], index: usize) -> Option<(usize, usize)> {
    if !is_unknown_node(&nodes[index]) {
        return None;
    }
    let (Some(start), Some(end)) = (token_start(&nodes[index]), token_end(&nodes[index])) else {
        return None;
    };
    (end == start + 1 && is_table_particle(&cx.line.tokens()[start])).then_some((start, end))
}

fn late_site(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    index: usize,
    start: usize,
) -> Option<OrphanSite> {
    let tokens = cx.line.tokens();
    let token = &tokens[start];
    let previous = &nodes[index - 1];
    let directly_attached = adjoins(cx, previous, &nodes[index]);
    let chained = directly_attached && is_orphan_particle_node(previous);
    let direct_noun = directly_attached
        && !chained
        && plain_noun_before(cx, previous, token.surface.as_ref());
    let symbol_host = if !chained && !direct_noun {
        symbol_suffix_before(cx, nodes, index, start)
    } else {
        None
    };
    if let Some((_, suffix)) = symbol_host
        && symbol_chain_lookahead_blocks(cx, nodes, index, start, suffix, token.surface.as_ref())
    {
        return None;
    }
    if let Some((host_index, suffix)) = symbol_host
        && symbol_bridge_is_repeated_vocative_stutter(cx, nodes, host_index, index, suffix)
    {
        return None;
    }
    let comma_host = if !chained && !direct_noun && symbol_host.is_none() {
        comma_host_before(cx, nodes, index, start, token.surface.as_ref())
    } else {
        None
    };
    let (host_index, path) = if chained || direct_noun {
        (index - 1, SitePath::LateDirect)
    } else if let Some((host_index, suffix)) = symbol_host {
        if !has_following_content(cx, nodes, index) {
            return None;
        }
        (host_index, SitePath::LateSymbolSuffix(suffix))
    } else {
        let host_index = comma_host?;
        if !has_following_content(cx, nodes, index) {
            return None;
        }
        (host_index, SitePath::LateCommaHost)
    };
    let host = &nodes[host_index];
    if !chained && host_index == index - 1 && !plain_noun_before(cx, host, token.surface.as_ref()) {
        return None;
    }
    Some(OrphanSite { host: host_index, head: late_head(chained), path, move_to: None })
}

fn next_condition_holds(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    index: usize,
    (start, end): (usize, usize),
    cond: OrphanNextCond,
) -> bool {
    let tokens = cx.line.tokens();
    match cond {
        OrphanNextCond::NextUnknown => nodes.get(index + 1).is_some_and(is_unknown_node),
        OrphanNextCond::QuoteVerbFollows => tokens.get(end).is_some_and(is_quote_verb),
        OrphanNextCond::WaveMarkBefore => start
            .checked_sub(1)
            .and_then(|at| tokens.get(at))
            .is_some_and(|mark| is_tilde_surface(mark.surface.as_ref())),
    }
}

fn selected_realization(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    index: usize,
    (start, end): (usize, usize),
    site: &OrphanSite,
) -> Option<Realization> {
    let tokens = cx.line.tokens();
    let before_token = token_end(&nodes[site.host])
        .and_then(|end| end.checked_sub(1))
        .and_then(|at| tokens.get(at))
        .unwrap_or(&tokens[start - 1]);
    let holds = |cond: OrphanNextCond| next_condition_holds(cx, nodes, index, (start, end), cond);
    let around = Surroundings {
        place: site.path.place(),
        suffix: site.path.suffix(),
        next: tokens.get(end),
        holds: &holds,
    };
    realization_of(select_row(&tokens[start], before_token, site.is_chained(), around)?)
}

fn follows_single_kana_before(tokens: &[Token], nodes: &[PlanNode], index: usize, start: usize) -> bool {
    if let Some(prev_start) = token_start(&nodes[index - 1])
        && tokens[prev_start..start]
            .iter()
            .map(|t| t.surface.chars().count())
            .sum::<usize>()
            == 1
        && tokens[start - 1]
            .surface
            .chars()
            .all(|c| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ'))
    {
        return true;
    }
    false
}

fn particle_context_blocks(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    index: usize,
    (start, end): (usize, usize),
    chained: bool,
) -> bool {
    let tokens = cx.line.tokens();
    (!chained && follows_single_kana_before(tokens, nodes, index, start))
        || tokens.get(end).is_some_and(is_sound_fragment)
}

fn realize(
    nodes: &mut [PlanNode],
    index: usize,
    site: &OrphanSite,
    slot: OrphanSlot,
    realization: Realization,
) {
    if site.path == SitePath::LateCommaHost {
        let Realization::Attached { with_coda, without_coda } = realization else {
            return;
        };
        let Some(host_korean) = host_korean(&nodes[site.host]).map(str::to_owned) else {
            return;
        };
        let josa = quoted_josa_form(&host_korean, with_coda, without_coda);
        append_to_host(&mut nodes[site.host], josa);
        nodes[index].set_kind(PlanNodeKind::Layout(String::new()));
    } else {
        nodes[index].set_kind(realized_kind(realization));
    }
    nodes[index].set_rule(slot_rule_id(slot), NodeTag::OrphanParticleAttach);
    if slot == OrphanSlot::Late {
        nodes[index].effect = NodeEffect::Plain;
    }
    if let Some(target) = site.move_to {
        nodes[target..=index].rotate_right(1);
    }
}

pub(super) fn apply(cx: &ResolveCx, nodes: &mut [PlanNode]) {
    for index in 1..nodes.len() {
        let Some(span) = single_particle_span(cx, nodes, index) else {
            continue;
        };
        let Some(site) = late_site(cx, nodes, index, span.0) else {
            continue;
        };
        let Some(realization) = selected_realization(cx, nodes, index, span, &site) else {
            continue;
        };
        if particle_context_blocks(cx, nodes, index, span, site.is_chained()) {
            continue;
        }
        realize(nodes, index, &site, OrphanSlot::Late, realization);
    }
}

fn lone_token<'t>(tokens: &'t [Token], node: &PlanNode) -> Option<&'t Token> {
    let start = token_start(node)?;
    if token_end(node)? != start + 1 {
        return None;
    }
    tokens.get(start)
}

fn early_site(tokens: &[Token], nodes: &[PlanNode], index: usize) -> Option<OrphanSite> {
    let glued_to = |a: usize, b: usize| nodes_abut(&nodes[a], &nodes[b]);
    let content_ok = |node: &PlanNode| {
        node.effect == NodeEffect::Plain
            && !is_unknown_node(node)
            && matches!(
                node.kind(),
                PlanNodeKind::Word { .. } | PlanNodeKind::Nominal(_)
                    | PlanNodeKind::Predicate(_)
            )
    };
    let found = if glued_to(index - 1, index) && glued_to(index, index + 1)
        && content_ok(&nodes[index + 1]) {
        Some((index - 1, index, SitePath::EarlyDirect))
    } else if glued_to(index - 1, index) && is_stutter_sep(&nodes[index + 1]) {
        let mut at = index + 1;
        while at < nodes.len() && (is_stutter_sep(&nodes[at])
            || matches!(nodes[at].kind(), PlanNodeKind::Layout(_))) {
            at += 1;
        }
        let reaches_content = at < nodes.len() && content_ok(&nodes[at]);
        reaches_content.then_some((index - 1, index, SitePath::EarlyAcrossEllipsis))
    } else if index >= 2 && is_stutter_sep(&nodes[index - 1]) && glued_to(index, index + 1)
        && content_ok(&nodes[index + 1]) {
        let mut at = index - 1;
        while at > 0 && is_stutter_sep(&nodes[at - 1]) {
            at -= 1;
        }
        let ok = at > 0 && glued_to(at - 1, at) && (at..index - 1).all(|k| glued_to(k, k + 1))
            && glued_to(index - 1, index);
        ok.then_some((at - 1, at, SitePath::EarlyRotatedBeforeComma))
    } else {
        None
    };
    let (host, target, path) = found?;
    if nodes[host].effect != NodeEffect::Plain {
        return None;
    }
    let head = early_head(orphan_before(tokens, &nodes[host])?);
    Some(OrphanSite { host, head, path, move_to: (target < index).then_some(target) })
}

pub(super) fn apply_early(cx: &ResolveCx, nodes: &mut [PlanNode]) {
    let tokens = cx.line.tokens();
    for index in 1..nodes.len().saturating_sub(1) {
        if !is_unknown_node(&nodes[index]) {
            continue;
        }
        let Some(particle) = lone_token(tokens, &nodes[index]) else {
            continue;
        };
        let Some(site) = early_site(tokens, nodes, index) else {
            continue;
        };
        let Some(realization) = early_realization(particle, site.head) else {
            continue;
        };
        realize(nodes, index, &site, OrphanSlot::Early, realization);
    }
}
