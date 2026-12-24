use jk_trans_text::kanji_char::is_unified_kanji;
use crate::token::{joined_surface, pos};
use crate::ja_form::JaForm;
use crate::transfer::orphan_hosts::is_wonder_kashira;
use crate::semantic_class::{self, SemClass};
use super::host::realize_dictionary;
use super::polite_tail::adjacent_question_host;
use super::*;
use crate::transfer::grammar::nominal_chain::NominalTail;
use crate::transfer::inflection::{Inflection, Register, Tense};
use crate::transfer::ir::FrameEnding;
use crate::transfer::question_mark_next;
use crate::transfer::sentence_idiom::occupied_span;

const RULE: &str = "idiom.question_tail";

const LONG_HOST_CHARS: usize = 3;

fn host_is_long_enough(tokens: &[Token], start: usize, end: usize) -> bool {
    let surface = joined_surface(&tokens[start..end]);
    surface.chars().count() >= LONG_HOST_CHARS || surface.chars().any(is_unified_kanji)
}

enum Tail {
    Direct,
    Nominalizer,
    Past,
    Dakke,
    Particle(&'static str, &'static str),
}

struct QuestionKa<'t> {
    tokens: &'t [Token],
    index: usize,
    end: usize,
    at: usize,
    wonder: bool,
    question_mark: bool,
    register: Register,
    ending: FrameEnding,
}

impl QuestionKa<'_> {
    fn width(&self) -> usize {
        self.end - self.index
    }
}

struct TailNodes {
    tail: Tail,
    nodes: Vec<usize>,
    start: usize,
}

struct QuestionHost<'t> {
    node: usize,
    start: usize,
    end: usize,
    last: &'t Token,
    is_word: bool,
    negative: bool,
    copular_aru: bool,
}

fn particle_josa(surface: &str) -> Option<(&'static str, &'static str)> {
    match surface {
        "が" => Some(("이", "가")),
        "を" => Some(("을", "를")),
        "も" => Some(("도", "도")),
        "に" => Some(("에", "에")),
        "で" => Some(("으로", "로")),
        "へ" => Some(("으로", "로")),
        _ => None,
    }
}

fn is_comma_ka_particle(token: &Token) -> bool {
    semantic_class::has_sym(token.surface.sym(), SemClass::PlanKaVariantSurface)
        && (token.is(pos::FINAL_PARTICLE) || token.is(pos::ADVERBIAL_PARTICLE))
}

fn is_pause_run(surface: &str) -> bool {
    let dots = surface.chars().filter(|c| *c == '.').count();
    surface.chars().all(|c| matches!(c, '、' | ',' | '…' | '‥' | '.')) && dots != 1
}

fn takes_comma_ka(tokens: &[Token], node: &PlanNode) -> bool {
    if matches!(node.tag(), NodeTag::Unknown | NodeTag::KanaTransliterate) {
        return false;
    }
    let Some((start, end)) = occupied_span(node) else {
        return false;
    };
    let last = &tokens[end - 1];
    !last.is(pos::INTERJECTION)
        && !is_short_without_kanji(&tokens[start..end])
        && is_bare_nominal(tokens, node)
        && !is_reflective_adverb(last)
        && !is_verbal_tail(last)
}

fn is_short_without_kanji(tokens: &[Token]) -> bool {
    let surface = joined_surface(tokens);
    let kanji = surface.chars().any(is_unified_kanji);
    !kanji && surface.chars().count() <= 2
}

fn is_bare_nominal(tokens: &[Token], node: &PlanNode) -> bool {
    match node.kind() {
        PlanNodeKind::Word { text, .. } => !text.trim().is_empty() && !node.ends_in_predicate_token(tokens),
        PlanNodeKind::Nominal(chain) => chain.tail == NominalTail::None && !chain.words.is_empty(),
        _ => false,
    }
}

fn is_reflective_adverb(token: &Token) -> bool {
    token.is(pos::ADVERB)
        && semantic_class::has_sym(token.surface.sym(), SemClass::PlanReflectiveSurface)
}

fn is_verbal_tail(token: &Token) -> bool {
    token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::AUX_VERB)
        || semantic_class::has_base(&token.lemma, SemClass::PlanIuLemma)
}

fn comma_ka_copula(previous: &PlanNodeKind) -> PlanNodeKind {
    if matches!(previous, PlanNodeKind::Punctuation { text, .. } if text.ends_with(',')) {
        PlanNodeKind::CommaCopula { with_coda: "인가", without_coda: "인가", plain_forms: None }
    } else {
        PlanNodeKind::StopCopula { with_coda: "인가", without_coda: "인가" }
    }
}

impl TransferPlanner<'_> {
    fn question_final_at(&self, tokens: &[Token], next: usize) -> bool {
        let Some(token) = tokens.get(next) else {
            return true;
        };
        let origins = self.line.origins();
        if self.line.gap_before(next) || origins.barrier_before(next) {
            return false;
        }
        is_mark_punctuation(token)
            && !token.is(pos::COMMA)
            && !kana::is_small_kana_run(&token.surface)
            && !token.surface.chars().all(|c| matches!(c, 'ー' | '〜' | '~' | '―' | '─' | '、' | ','))
    }

    fn single_unknown_ending_at(&self, node: usize, end: usize) -> Option<usize> {
        let (start, stop) = occupied_span(&self.state.nodes[node])?;
        (self.state.nodes[node].is_unknown_word() && stop == end && stop - start == 1).then_some(start)
    }

    fn question_ka_extent(&self, tokens: &[Token], index: usize) -> Option<(usize, bool)> {
        let mut end = index + 1;
        let mut wonder = false;
        if let Some(next) = tokens.get(end)
            && !self.line.gap_before(end)
            && !self.question_final_at(tokens, end)
            && semantic_class::has_sym(next.surface.sym(), SemClass::PlanKaExtentSurface)
        {
            wonder = semantic_class::has_sym(next.surface.sym(), SemClass::FinalNeNa);
            if semantic_class::has_sym(next.surface.sym(), SemClass::PlanYoYooSurface)
                && !question_mark_next(tokens, end + 1)
            {
                return None;
            }
            end += 1;
        }
        Some((end, wonder))
    }

    fn classify_question_tail(
        &self,
        tokens: &[Token],
        tail_node: usize,
        position: usize,
    ) -> Option<(Tail, Option<(usize, usize)>)> {
        let surface = tokens[position].surface.as_ref();
        if semantic_class::has_sym(tokens[position].surface.sym(), SemClass::TailNominalizer)
            && tokens[position].is(pos::PARTICLE)
        {
            return Some((Tail::Nominalizer, None));
        }
        if surface == "た" && tokens[position].is(pos::AUX_VERB) {
            return Some((Tail::Past, None));
        }
        if let Some((with_coda, without_coda)) = particle_josa(surface)
            && tokens[position].is(pos::PARTICLE)
        {
            return Some((Tail::Particle(with_coda, without_coda), None));
        }
        if surface == "っけ"
            && let Some(da_node) = tail_node.checked_sub(1)
            && let Some(da) = self.single_unknown_ending_at(da_node, position)
            && tokens[da].surface.as_ref() == "だ"
        {
            return Some((Tail::Dakke, Some((da_node, da))));
        }
        None
    }

    fn question_tail_nodes(&self, ka: &QuestionKa) -> Option<TailNodes> {
        let mut found = TailNodes { tail: Tail::Direct, nodes: Vec::new(), start: ka.index };
        if let Some(tail_node) = ka.at.checked_sub(1)
            && let Some(position) = self.single_unknown_ending_at(tail_node, ka.index)
        {
            let (tail, dakke_da) = self.classify_question_tail(ka.tokens, tail_node, position)?;
            if let Some((da_node, da)) = dakke_da {
                found.nodes.push(da_node);
                found.start = da;
            }
            found.nodes.push(tail_node);
            if matches!(tail, Tail::Dakke) {
                found.nodes.reverse();
            } else {
                found.start = position;
            }
            found.tail = tail;
        }
        Some(found)
    }

    fn question_host<'t>(&self, ka: &QuestionKa<'t>, tails: &TailNodes) -> Option<QuestionHost<'t>> {
        let tokens = ka.tokens;
        let node = ka.at.checked_sub(1 + tails.nodes.len())?;
        let (start, end) = occupied_span(&self.state.nodes[node])?;
        if end != tails.start {
            return None;
        }
        let last = &tokens[end - 1];
        let is_word = self.state.nodes[node].tag() == NodeTag::Word
            && matches!(self.state.nodes[node].kind(), PlanNodeKind::Word { .. })
            && self.state.nodes[node].ends_in_predicate_token(tokens);
        let negative =
            semantic_class::has(last.lemma_base_untagged(), SemClass::PlanNegativeUntaggedLemma);
        let copular_aru = semantic_class::has_base(&last.lemma, SemClass::PlanAruLemma)
            && start > 0
            && semantic_class::has_sym(tokens[start - 1].surface.sym(), SemClass::NiDeSurface);
        Some(QuestionHost { node, start, end, last, is_word, negative, copular_aru })
    }

    pub(super) fn plan_question_ka(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let token = &tokens[index];
        let kashira = is_wonder_kashira(token);
        let ka_particle = token.surface.as_ref() == "か"
            && (token.is(pos::FINAL_PARTICLE) || token.is(pos::ADVERBIAL_PARTICLE) || token.is(pos::BINDING_PARTICLE));
        if !kashira && !ka_particle {
            return None;
        }
        let at = self.state.nodes.len() - 1;
        if !kashira && !self.state.nodes[at].is_unknown_word() {
            return None;
        }
        let (end, soft) = self.question_ka_extent(tokens, index)?;
        let wonder = soft || kashira;
        if !self.question_final_at(tokens, end) {
            return None;
        }
        let question_mark = question_mark_next(tokens, end);
        let ka = QuestionKa {
            tokens,
            index,
            end,
            at,
            wonder,
            question_mark,
            register: if question_mark { Register::Casual } else { Register::Plain },
            ending: if wonder { FrameEnding::WONDER } else { FrameEnding::QUESTION },
        };
        let tails = self.question_tail_nodes(&ka)?;
        let host = self.question_host(&ka, &tails)?;
        match tails.tail {
            Tail::Direct | Tail::Nominalizer => {
                if let Some(width) = self.rewrite_direct_tail(&ka, &host, &tails)? {
                    return Some(width);
                }
            }
            Tail::Past => return self.cover_past_tail(&ka, &host, &tails),
            Tail::Dakke => return self.cover_dakke_tail(&ka, &host, &tails),
            Tail::Particle(with_coda, without_coda) => {
                return self.cover_particle_tail(&ka, &host, &tails, (with_coda, without_coda));
            }
        }
        self.cover_question_tail(&tails.nodes, at, index, end, PlanNodeKind::Layout(String::new()));
        Some(ka.width())
    }

    fn rewrite_direct_tail(
        &mut self,
        ka: &QuestionKa,
        host: &QuestionHost,
        tails: &TailNodes,
    ) -> Option<Option<usize>> {
        let (ending, last) = (ka.ending, host.last);
        match self.state.nodes[host.node].kind_mut() {
            PlanNodeKind::Predicate(chain) => {
                if !chain.inflection.ending.same_shape(FrameEnding::DECLARATIVE) {
                    return None;
                }
                chain.inflection.replace_ending(ending);
            }
            PlanNodeKind::Nominal(chain)
                if chain.particles.is_empty() && chain.tail != NominalTail::None =>
            {
                match chain.tail.inflection_mut() {
                    Some(inflection) if inflection.ending == FrameEnding::DECLARATIVE => {
                        inflection.replace_ending(ending);
                    }
                    _ => return None,
                }
            }
            PlanNodeKind::Word { text, .. } if host.is_word => {
                let plain_form = last.form.function.ends_clause();
                if !plain_form || host.negative || host.copular_aru {
                    return None;
                }
                *text = realize_dictionary(text, last, &Inflection::plain(ending, RULE), ka.register)?;
            }
            _ => return self.cover_quoted_host(ka, host, tails).map(Some),
        }
        Some(None)
    }

    fn cover_quoted_host(&mut self, ka: &QuestionKa, host: &QuestionHost, tails: &TailNodes) -> Option<usize> {
        let (tokens, index, end, wonder) = (ka.tokens, ka.index, ka.end, ka.wonder);
        if !wonder && !ka.question_mark {
            return None;
        }
        if end != index + 1 && !wonder {
            return None;
        }
        if !host_is_long_enough(tokens, host.start, host.end) && !host.last.is(pos::ADVERBIAL_PARTICLE) {
            return None;
        }
        let kind = if let Some(nominalizer) = tails.nodes.first().copied() {
            let position = occupied_span(&self.state.nodes[nominalizer])?.0;
            if tokens[position].surface.as_ref() != "の" || !adjacent_nominal_host(tokens, &self.state.nodes, host.node, tails.start) {
                return None;
            }
            PlanNodeKind::QuotedJosa { with_coda: " 거야", without_coda: " 거야" }
        } else {
            adjacent_question_host(tokens, &self.state.nodes, host.node + 1, index)?;
            if wonder {
                PlanNodeKind::QuotedJosa { with_coda: "일까", without_coda: "일까" }
            } else {
                PlanNodeKind::QuotedJosa { with_coda: "이야", without_coda: "야" }
            }
        };
        self.cover_question_tail(&tails.nodes, ka.at, index, end, kind);
        Some(ka.width())
    }

    fn cover_past_tail(&mut self, ka: &QuestionKa, host: &QuestionHost, tails: &TailNodes) -> Option<usize> {
        let tail_node = tails.nodes[0];
        let PlanNodeKind::Word { text, .. } = self.state.nodes[host.node].kind() else {
            return None;
        };
        if !host.is_word || host.negative || host.copular_aru || ka.wonder || !host.last.form.is(JaForm::Continuative) {
            return None;
        }
        let inflection = Inflection::plain(ka.ending, RULE).with_tense(Tense::Past);
        let realized = realize_dictionary(text, host.last, &inflection, ka.register)?;
        self.state.nodes[host.node].set_kind(PlanNodeKind::Layout(String::new()));
        self.state.nodes[tail_node].set_kind(PlanNodeKind::word(realized));
        let (from, to) = occupied_span(&self.state.nodes[tail_node])?;
        self.state.nodes[tail_node].origin = PlanOrigin::Tokens(NormalizedSpan::new(from, to));
        self.state.nodes[tail_node].set_rule(RULE, NodeTag::QuestionTail);
        self.cover_question_tail(&[], ka.at, ka.index, ka.end, PlanNodeKind::Layout(String::new()));
        self.state.resolve_unknown_at(from);
        Some(ka.width())
    }

    fn cover_dakke_tail(&mut self, ka: &QuestionKa, host: &QuestionHost, tails: &TailNodes) -> Option<usize> {
        if !ka.question_mark && !ka.wonder {
            return None;
        }
        if !host_is_long_enough(ka.tokens, host.start, host.end) || !adjacent_nominal_host(ka.tokens, &self.state.nodes, host.node, tails.start) {
            return None;
        }
        let kind = PlanNodeKind::QuotedJosa { with_coda: "이었던가", without_coda: "였던가" };
        self.cover_question_tail(&tails.nodes, ka.at, ka.index, ka.end, kind);
        Some(ka.width())
    }

    fn cover_particle_tail(
        &mut self,
        ka: &QuestionKa,
        host: &QuestionHost,
        tails: &TailNodes,
        (with_coda, without_coda): (&'static str, &'static str),
    ) -> Option<usize> {
        if !ka.question_mark || ka.end != ka.index + 1 {
            return None;
        }
        if !host_is_long_enough(ka.tokens, host.start, host.end) || !adjacent_nominal_host(ka.tokens, &self.state.nodes, host.node, tails.start) {
            return None;
        }
        let particle_node = tails.nodes[0];
        let (from, to) = occupied_span(&self.state.nodes[particle_node])?;
        self.cover_as(particle_node, from, to, PlanNodeKind::QuotedJosa { with_coda, without_coda }, RULE);
        self.state.nodes[particle_node].set_tag(NodeTag::QuestionTail);
        self.cover_question_tail(&[], ka.at, ka.index, ka.end, PlanNodeKind::Layout(String::new()));
        Some(ka.width())
    }

    fn host_before_pause(&self, tokens: &[Token], at: usize) -> Option<usize> {
        let mut i = at;
        let mut skipped = false;
        while i > 0 {
            let node = &self.state.nodes[i - 1];
            match node.kind() {
                PlanNodeKind::Punctuation { text, opening: false, .. } if !text.is_empty() => {
                    let (from, to) = occupied_span(node)?;
                    if !is_pause_run(&joined_surface(&tokens[from..to])) {
                        return None;
                    }
                    skipped = true;
                }
                kind if kind.is_blank() => {}
                _ => break,
            }
            i -= 1;
        }
        if !skipped {
            return None;
        }
        i.checked_sub(1)
    }

    pub(super) fn plan_comma_ka(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        if !is_comma_ka_particle(&tokens[index]) {
            return None;
        }
        let at = self.state.nodes.len() - 1;
        if !self.state.nodes[at].is_unknown_word()
            || occupied_span(&self.state.nodes[at]) != Some((index, index + 1))
        {
            return None;
        }
        let end = index + 1;
        if !self.question_final_at(tokens, end) {
            return None;
        }
        let host = self.host_before_pause(tokens, at)?;
        if !takes_comma_ka(tokens, &self.state.nodes[host]) {
            return None;
        }
        let kind = comma_ka_copula(self.state.nodes[at - 1].kind());
        self.cover_question_tail(&[], at, index, end, kind);
        Some(end - index)
    }

    fn cover_question_tail(&mut self, tail_nodes: &[usize], at: usize, index: usize, end: usize, kind: PlanNodeKind) {
        for &n in tail_nodes {
            if let Some((from, to)) = occupied_span(&self.state.nodes[n]) {
                self.cover(n, from, to, RULE);
                self.state.nodes[n].set_tag(NodeTag::QuestionTail);
            }
        }
        self.cover_as(at, index, end, kind, RULE);
        self.state.nodes[at].set_tag(NodeTag::QuestionTail);
    }
}

fn adjacent_nominal_host(tokens: &[Token], nodes: &[PlanNode], host: usize, tail_start: usize) -> bool {
    let node = &nodes[host];
    let Some((_, end)) = occupied_span(node) else {
        return false;
    };
    end == tail_start
        && !matches!(node.tag(), NodeTag::Unknown | NodeTag::KanaTransliterate)
        && match node.kind() {
            PlanNodeKind::Word { text, .. } => !text.trim().is_empty() && !node.ends_in_predicate_token(tokens),
            PlanNodeKind::Nominal(chain) => chain.particles.is_empty() && chain.tail == NominalTail::None && !chain.words.is_empty(),
            _ => false,
        }
        && (tokens[end - 1].is(pos::NOUN) || tokens[end - 1].is(pos::PRONOUN))
}
