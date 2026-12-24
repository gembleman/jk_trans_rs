use jk_trans_text::hangul::is_hangul_syllable;
use crate::token::pos;
use crate::ja_form::JaForm;
use crate::transfer::context::punct::{COMMA_MARKS, DASH_MARKS};
use super::*;
use super::host::{before_skipping, is_pause_gap};
use crate::transfer::grammar::nominal_chain::NominalTail;
use crate::transfer::reading::{CoverSource, ReadingLedger};
use crate::transfer::sentence_idiom::{
    korean_before_marks, occupied_span, surface_of,
};
use jk_trans_rules_ir::generate_schema::{DetachedFlag, DetachedHost};

mod for_surface;

struct After {
    boundary: bool,
    adnominal: bool,
    ni_follows: bool,
    question_follows: bool,
}

#[derive(Clone, Copy)]
pub(super) enum TailPass {
    Main,
    Copula,
    Late,
}

enum TailHost {
    Start,
    LineStart,
    Noun(String),
    AdjectiveNoun,
    Predicate,
}

pub(in crate::transfer) fn record_last_resort_tails(
    nodes: &[PlanNode],
    tokens: &[Token],
    dictionary: &Dictionary,
    reading: &mut ReadingLedger,
) {
    let spans = nodes
        .iter()
        .filter(|node| matches!(node.tag(), NodeTag::PastCopulaLast | NodeTag::QuestionTail))
        .filter_map(occupied_span);
    for (start, end) in spans {
        for (offset, token) in tokens[start..end].iter().enumerate() {
            let word = grammar::nominal_chain::default_word(dictionary, token);
            if word.unknown {
                reading.record(CoverSource::LastResortTail, start + offset, &word.korean);
            }
        }
    }
}

fn starts_with_explanation_noun(text: &str) -> bool {
    text.starts_with(['거', '건', '걸', '것'])
}

struct LateExplanation {
    index: usize,
    end: usize,
    covered_to: usize,
    row: detached_tail::Tail,
    copula: bool,
}

impl TransferPlanner<'_> {
    fn respelled_copula_at(&self, tokens: &[Token], index: usize) -> bool {
        let initial = |text: &str| kana::kana_to_hiragana(text).chars().next();
        let Some(token) = tokens.get(index) else {
            return false;
        };
        token.is(pos::AUX_VERB)
            && self
                .line
                .original_source(index)
                .and_then(initial)
                .is_some_and(|written| Some(written) != initial(&token.surface))
    }

    pub(super) fn plan_polite_tail(&mut self, tokens: &[Token], index: usize, pass: TailPass) -> Option<usize> {
        let at = self.state.nodes.len() - 1;
        if !self.state.nodes[at].is_unknown_word() {
            return None;
        }
        self.line.original_get(index)?;
        let source = self.line.original_source(index);
        let katakana_source = source.is_some_and(|source| source.starts_with('デ'));
        let past_source = source.is_some_and(|source| source.starts_with(['だ', 'で', 'ん', 'の', 'ち']));
        let found = match pass {
            TailPass::Copula => self.polite_tail_at(tokens, at, index, (false, true, false)),
            TailPass::Late if katakana_source => None,
            TailPass::Late => self.polite_tail_at(tokens, at, index, (false, false, true)),
            TailPass::Main => {
                let found = if katakana_source { None } else { self.polite_tail_at(tokens, at, index, (false, false, false)) };
                found.or_else(|| if past_source { self.polite_tail_at(tokens, at, index, (true, false, false)) } else { None })
            }
        };
        let (end, last_resort) = found?;
        self.state.resolve_unknown_in(index..end);
        if last_resort {
            self.state.nodes[at].set_tag(NodeTag::PastCopulaLast);
        }
        Some(end - index)
    }

    fn tail_after(&self, tokens: &[Token], end: usize) -> After {
        let mut pos = end;
        let first = loop {
            if pos >= tokens.len() || self.line.gap_before(pos) {
                break None;
            }
            if is_small_kana_tail(&tokens[pos]) {
                pos += 1;
                continue;
            }
            break Some(pos);
        };
        let boundary = first.is_none_or(|pos| self.boundary_at(tokens, pos));
        let adnominal = first.filter(|_| !boundary).is_some_and(|pos| {
            let head: String = tokens[pos..].iter().take(4).map(|t| t.surface.as_ref()).collect();
            semantic_class::starts_with_class(&head, SemClass::PoliteAdnominalPrefix)
                || tokens[pos].is_noun_or_pronoun()
                || tokens[pos].is(pos::ADJECTIVAL_NOUN)
        });
        let mut ahead = end;
        while ahead < tokens.len()
            && is_punctuation(&tokens[ahead])
            && !is_small_kana_tail(&tokens[ahead])
        {
            ahead += 1;
        }
        let ni_follows = tokens.get(ahead).is_some_and(|token| token.surface.starts_with('に'));
        let question_follows = first.is_some_and(|pos| tokens[pos].is_question_mark());
        After { boundary, adnominal, ni_follows, question_follows }
    }

    fn polite_tail_at(&mut self, tokens: &[Token], at: usize, index: usize, pass: (bool, bool, bool)) -> Option<(usize, bool)> {
        let (last_resort, copula, late) = pass;
        let run = self.surface_run(tokens, index);
        let mut candidates = run.iter_spelled().rev().filter(|(_, s)| detached_tail::is_tail(s, last_resort, copula, late));
        if !last_resort {
            let (end, surface) = candidates.next()?;
            return self.polite_tail_for(tokens, at, index, pass, end, surface);
        }
        candidates.find_map(|(end, surface)| self.polite_tail_for(tokens, at, index, pass, end, surface))
    }

    pub(super) fn note_late_tail_candidate(&mut self, tokens: &[Token], index: usize) {
        self.late_tails_reached = self.late_tails_reached || self.late_tail_has_host(tokens, index);
    }

    fn late_tail_has_host(&self, tokens: &[Token], index: usize) -> bool {
        let at = self.state.nodes.len() - 1;
        let written = self.line.original_source(index);
        let readable = self.state.nodes[at].is_unknown_word()
            && self.line.original_get(index).is_some()
            && !written.is_some_and(|source| source.starts_with('デ'));
        readable
            && self
                .surface_run(tokens, index)
                .iter_spelled()
                .rev()
                .find(|(_, surface)| detached_tail::is_tail(surface, false, false, true))
                .is_some_and(|(end, surface)| self.late_tail_is_hosted(tokens, at, index, end, surface))
    }

    pub(in crate::transfer) fn late_explanation_possible(&self, tokens: &[Token]) -> bool {
        let nodes = self.state.nodes.iter().enumerate();
        nodes.filter(|(_, node)| node.is_unknown_word())
            .any(|(at, _)| self.late_explanation_at(tokens, at).is_some())
    }

    pub(in crate::transfer) fn plan_late_explanations(&mut self, tokens: &[Token]) {
        let mut at = 0;
        while at < self.state.nodes.len() {
            if self.state.nodes[at].is_unknown_word() {
                self.read_late_explanation(tokens, at);
            }
            at += 1;
        }
    }

    fn late_explanation_at(&self, tokens: &[Token], at: usize) -> Option<LateExplanation> {
        let (index, _) = occupied_span(&self.state.nodes[at])?;
        self.surface_run(tokens, index).iter_spelled().rev().find_map(|(end, surface)| {
            let boundary = self.tail_after(tokens, end).boundary;
            let (row, copula) = detached_tail::late_nominalizer(surface, boundary)?;
            let starts_explanation = match copula {
                true => tokens[index].is_da_aux(),
                false => tokens[index].is(pos::PARTICLE),
            };
            if !starts_explanation {
                return None;
            }
            let covered_to = self.words_cover(at, end)?;
            let dialect_head = !copula
                && self.respelled_copula_at(tokens, index + 1)
                && self.hostless_before(tokens, at);
            (!dialect_head).then_some(LateExplanation { index, end, covered_to, row, copula })
        })
    }

    fn read_late_explanation(&mut self, tokens: &[Token], at: usize) {
        let Some(LateExplanation { index, end, covered_to, row, copula }) =
            self.late_explanation_at(tokens, at)
        else {
            return;
        };
        let kind = if copula && self.adjacent_noun_host(tokens, at, index) {
            PlanNodeKind::QuotedJosa { with_coda: row.plain, without_coda: row.plain }
        } else {
            PlanNodeKind::word(row.without)
        };
        self.state.nodes.drain(at + 1..covered_to);
        if !copula && starts_with_explanation_noun(row.without) {
            self.adnominalize_host_before(tokens, at);
        }
        self.put(at, index, end, kind);
        self.state.resolve_unknown_in(index..end);
    }

    fn hostless_before(&self, tokens: &[Token], at: usize) -> bool {
        let Some(previous) = at.checked_sub(1).map(|previous| &self.state.nodes[previous]) else {
            return true;
        };
        match previous.kind() {
            PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_) => true,
            _ => occupied_span(previous)
                .is_some_and(|(_, end)| tokens[end - 1].is(pos::INTERJECTION)),
        }
    }

    fn words_cover(&self, at: usize, end: usize) -> Option<usize> {
        let mut next = at + 1;
        let mut covered_end = occupied_span(&self.state.nodes[at])?.1;
        while covered_end < end {
            let node = self.state.nodes.get(next)?;
            let (start, node_end) = occupied_span(node)?;
            let plain = matches!(node.kind(), PlanNodeKind::Word { .. } | PlanNodeKind::Layout(_));
            if start != covered_end || node_end > end || !plain {
                return None;
            }
            covered_end = node_end;
            next += 1;
        }
        (covered_end == end).then_some(next)
    }

    fn adjacent_noun_host(&self, tokens: &[Token], at: usize, index: usize) -> bool {
        let Some(node) = at.checked_sub(1).map(|previous| &self.state.nodes[previous]) else {
            return false;
        };
        let Some((_, end)) = occupied_span(node) else {
            return false;
        };
        let last = &tokens[end - 1];
        if end != index
            || matches!(node.tag(), NodeTag::Unknown | NodeTag::KanaTransliterate)
            || !(last.is_noun_or_pronoun() || last.is(pos::SUFFIX_ADJECTIVAL_NOUN))
        {
            return false;
        }
        let korean = match node.kind() {
            PlanNodeKind::Word { text, .. } => text.trim(),
            PlanNodeKind::Nominal(chain) if chain.particles.is_empty() && chain.tail == NominalTail::None => {
                chain.words.last().map_or("", |word| word.korean.trim())
            }
            _ => return false,
        };
        korean.chars().next_back().is_some_and(|c| is_hangul_syllable(c) && c != '다')
    }

    fn adnominalizable_host(&self, tokens: &[Token], at: usize, negation_allowed: bool) -> Option<usize> {
        let host_at = host_node_index(&self.state.nodes, at)?;
        let (_, end) = occupied_span(&self.state.nodes[host_at])?;
        let last = &tokens[end - 1];
        let PlanNodeKind::Predicate(chain) = self.state.nodes[host_at].kind() else {
            return None;
        };
        let content_end = last.is(pos::VERB)
            || last.is(pos::ADJECTIVE)
            || (last.is(pos::AUX_VERB)
                && !semantic_class::has_exact_lemma(last, SemClass::PoliteCopulaLemma));
        let finite = last.form.is(JaForm::Terminal) || last.form.is(JaForm::Adnominal);
        (content_end
            && finite
            && chain.unknown.is_empty()
            && !chain.inflection.polite
            && (negation_allowed || chain.inflection.polarity == crate::transfer::inflection::Polarity::Affirmative)
            && !chain.stem.outer_is_gyeot()
            && chain.inflection.ending.same_shape(crate::transfer::ir::FrameEnding::DECLARATIVE))
        .then_some(host_at)
    }

    fn adnominalize_host_before(&mut self, tokens: &[Token], at: usize) {
        if let Some(host_at) = self.adnominalizable_host(tokens, at, true) {
            self.make_host_adnominal(host_at);
        }
    }

    fn make_host_adnominal(&mut self, host_at: usize) {
        if let PlanNodeKind::Predicate(chain) = self.state.nodes[host_at].kind_mut() {
            chain.inflection.replace_ending(crate::transfer::ir::FrameEnding::ADNOMINAL);
        }
    }

    fn put(&mut self, at: usize, index: usize, end: usize, kind: PlanNodeKind) {
        let node = &mut self.state.nodes[at];
        node.origin = PlanOrigin::Tokens(NormalizedSpan::new(index, end));
        node.rewrite(kind, "idiom.polite_tail", NodeTag::Other);
        node.effect = NodeEffect::Plain;
    }
}

#[derive(Clone, Copy, Default)]
struct HostScan {
    dash: bool,
    adjacent: bool,
    closing: bool,
}

enum ScanStep {
    Separator,
    Filler,
    LineStart,
    SentenceStart,
    Barrier,
    Host,
}

fn is_tail_pause_mark(c: char) -> bool {
    matches!(c, '、' | ',' | '…' | '‥' | '.' | '・')
}

fn is_mark_run(text: &str, member: impl Fn(char) -> bool) -> bool {
    !text.is_empty() && text.chars().all(member)
}

impl HostScan {
    fn separates(self, mark: &str) -> bool {
        (self.closing
            && is_mark_run(mark, |c| matches!(c, '”' | '」' | '』' | ')' | '〟' | '"' | '’')))
            || is_mark_run(mark, |c| {
                is_tail_pause_mark(c) || (self.dash && DASH_MARKS.contains(&c))
            })
    }

    fn step(self, node: &PlanNode) -> ScanStep {
        match node.kind() {
            PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. }
                if self.separates(text) => ScanStep::Separator,
            PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. }
                if is_mark_run(text, |c| matches!(c, '~' | '〜' | 'ー')) => ScanStep::Filler,
            PlanNodeKind::Punctuation { opening: true, .. } => ScanStep::LineStart,
            PlanNodeKind::Punctuation { text, .. }
                if text.chars().any(Token::is_sentence_end_char) => ScanStep::SentenceStart,
            kind if kind.is_blank() => ScanStep::Filler,
            _ if node.tag() == NodeTag::KanaTail => ScanStep::Filler,
            PlanNodeKind::Punctuation { .. } if self.adjacent => ScanStep::Separator,
            PlanNodeKind::Punctuation { .. } => ScanStep::Barrier,
            _ => ScanStep::Host,
        }
    }

    fn accepts_host(self, node: &PlanNode, separated: bool) -> bool {
        if self.adjacent {
            !matches!(node.tag(), NodeTag::Unknown | NodeTag::KanaTransliterate)
        } else {
            separated
        }
    }
}

fn classify_host(tokens: &[Token], node: &PlanNode) -> Option<TailHost> {
    let (_, end) = occupied_span(node)?;
    let last = &tokens[end - 1];
    Some(match node.kind() {
        PlanNodeKind::Nominal(chain) if matches!(chain.tail, NominalTail::Predicate(..)) => {
            TailHost::AdjectiveNoun
        }
        PlanNodeKind::Nominal(chain)
            if chain.particles.is_empty() && chain.tail == NominalTail::None =>
        {
            match chain.words.last() {
                Some(word) if last.is_noun_or_pronoun() && !word.korean.trim().is_empty() => {
                    TailHost::Noun(word.korean.clone())
                }
                _ => TailHost::Predicate,
            }
        }
        PlanNodeKind::Word { text, .. } if last.is_noun_or_pronoun() && !text.trim().is_empty() => {
            TailHost::Noun(text.trim().to_owned())
        }
        _ => TailHost::Predicate,
    })
}

fn tail_host(
    tokens: &[Token],
    nodes: &[PlanNode],
    index: usize,
    scan: HostScan,
) -> Option<TailHost> {
    let mut separated = false;
    for node in nodes[..index].iter().rev() {
        match scan.step(node) {
            ScanStep::Separator => separated = true,
            ScanStep::Filler => {}
            ScanStep::LineStart => return Some(TailHost::LineStart),
            ScanStep::SentenceStart => return Some(TailHost::Start),
            ScanStep::Barrier => return None,
            ScanStep::Host if scan.accepts_host(node, separated) => {
                return classify_host(tokens, node);
            }
            ScanStep::Host => return None,
        }
    }
    Some(TailHost::LineStart)
}

pub(super) fn adjacent_question_host(tokens: &[Token], nodes: &[PlanNode], at: usize, index: usize) -> Option<String> {
    let node = nodes.get(at.checked_sub(1)?)?;
    let (_, end) = occupied_span(node)?;
    if end != index
        || !matches!(node.kind(), PlanNodeKind::Word { .. } | PlanNodeKind::Nominal(_))
        || matches!(node.tag(), NodeTag::Unknown | NodeTag::KanaTransliterate)
    {
        return None;
    }
    let last = &tokens[end - 1];
    if let Some(TailHost::Noun(korean)) = tail_host(tokens, nodes, at, HostScan { adjacent: true, ..HostScan::default() }) {
        return Some(korean);
    }
    match node.kind() {
        PlanNodeKind::Word { text, .. }
            if (last.is(pos::ADVERB) && !last.is_deictic_adverb_surface())
                || (last.is(pos::CONJUNCTION) && last.surface.as_ref() == "また")
                || (last.is(pos::ADVERBIAL_PARTICLE)
                    && semantic_class::has_sym(last.surface.sym(), SemClass::PoliteLimitSurface)) =>
        {
            let text = text.trim();
            (!text.is_empty() && !text.ends_with('다')).then(|| text.to_owned())
        }
        _ => None,
    }
}

fn gap_noun_host(tokens: &[Token], nodes: &[PlanNode], index: usize) -> Option<String> {
    let mut at = index;
    let mut gap = false;
    while at > 0 {
        let node = &nodes[at - 1];
        match node.kind() {
            PlanNodeKind::Layout(text) if !text.is_empty() && text.trim().is_empty() => {
                gap = true;
                at -= 1;
            }
            PlanNodeKind::Layout(text) if text.is_empty() => at -= 1,
            PlanNodeKind::Nominal(chain) if gap && chain.particles.is_empty() && chain.tail == NominalTail::None => {
                let (_, end) = occupied_span(node)?;
                let last = &tokens[end - 1];
                let word = chain.words.last()?;
                return ((last.is_noun_or_pronoun() || last.is(pos::SUFFIX_NOMINAL)) && !word.korean.trim().is_empty()).then(|| word.korean.clone());
            }
            _ => return None,
        }
    }
    None
}

fn adverb_host_index(tokens: &[Token], nodes: &[PlanNode], index: usize) -> Option<usize> {
    let is_pause = |node: &PlanNode| {
        matches!(
            node.kind(),
            PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. }
                if is_mark_run(text, is_tail_pause_mark)
        )
    };
    let host = before_skipping(nodes, index, |node| is_pause(node) || node.kind().is_blank())?;
    if !nodes[host + 1..index].iter().any(is_pause) {
        return None;
    }
    let node = &nodes[host];
    if !matches!(node.kind(), PlanNodeKind::Word { .. } | PlanNodeKind::Nominal(_) | PlanNodeKind::Predicate(_)) {
        return None;
    }
    let (start, end) = occupied_span(node)?;
    (end - start == 1
        && semantic_class::has_sym(tokens[start].surface.sym(), SemClass::SooKooAaAdverb))
        .then_some(host)
}

fn noun_like_copula(nodes: &[PlanNode], index: usize, forms: (&'static str, &'static str)) -> PlanNodeKind {
    let comma = previous_nonblank_node(nodes, index)
        .map(|previous| &nodes[previous])
        .is_some_and(|node| {
            matches!(node.kind(), PlanNodeKind::Punctuation { text, .. }
                if text.ends_with(COMMA_MARKS))
        });
    if comma {
        PlanNodeKind::CommaCopula { with_coda: forms.0, without_coda: forms.1, plain_forms: None }
    } else {
        PlanNodeKind::StopCopula { with_coda: forms.0, without_coda: forms.1 }
    }
}

fn host_node_index(nodes: &[PlanNode], index: usize) -> Option<usize> {
    before_skipping(nodes, index, |node| {
        node.kind().is_blank_or_punct()
            || node.tag() == NodeTag::KanaTail
    })
}

fn tail_text(
    row: &detached_tail::Tail,
    surface: &str,
    host: &TailHost,
    extended: Option<String>,
    last_resort: bool,
    predicate_host: bool,
    stutter_line: bool,
) -> Option<String> {
    match host {
        _ if row.has_host(DetachedHost::Any) => Some(row.plain.to_owned()),
        TailHost::Predicate | TailHost::AdjectiveNoun if extended.is_some() => extended,
        TailHost::Start | TailHost::LineStart => match surface {
            "です" | "ですよ" if stutter_line => Some(if surface == "です" { "그" } else { "그래요" }.to_owned()),
            _ if row.has_host(DetachedHost::Start) || (last_resort && row.has_host(DetachedHost::Lone)) => {
                Some(row.plain.to_owned())
            }
            _ => None,
        },
        TailHost::Predicate if last_resort && row.has_host(DetachedHost::Lone) => {
            Some(if predicate_host { row.without } else { row.plain }.to_owned())
        }
        TailHost::Noun(korean) if row.has_host(DetachedHost::Noun) => Some(row.josa(korean)),
        TailHost::AdjectiveNoun if row.has_host(DetachedHost::Adjn) => Some(row.without.to_owned()),
        _ => None,
    }
}

fn stutter_start_before(tokens: &[Token], nodes: &[PlanNode], index: usize) -> Option<usize> {
    let comma = |node: &PlanNode| match node.kind() {
        PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. } => {
            text.chars().all(|c| COMMA_MARKS.contains(&c))
        }
        kind => matches!(kind, PlanNodeKind::Layout(_)),
    };
    let host = before_skipping(nodes, index, comma)?;
    let (start, _) = occupied_span(&nodes[host])
        .filter(|_| nodes[host].tag() == NodeTag::StutterStart)?;
    tokens[start].surface.starts_with("です").then_some(host)
}

fn host_ends_with_particle(tokens: &[Token], nodes: &[PlanNode], at: usize) -> bool {
    host_node_index(nodes, at)
        .and_then(|host_at| occupied_span(&nodes[host_at]))
        .is_some_and(|(_, end)| tokens[end - 1].is(pos::PARTICLE))
}

fn followed_by_aru_after_copula_te(tokens: &[Token], end: usize) -> bool {
    tokens[end - 1].is(pos::AUX_VERB)
        && tokens[end - 1].form.is(JaForm::Continuative)
        && tokens.get(end).is_some_and(|next| next.is(pos::VERB) && next.lemma_base() == "有る")
}

fn host_follows_copula_stem(tokens: &[Token], nodes: &[PlanNode], host_at: usize) -> bool {
    let Some(before) = before_skipping(nodes, host_at, is_pause_gap) else {
        return false;
    };
    occupied_span(&nodes[before]).is_some_and(|(_, end)| {
        let last = &tokens[end - 1];
        (last.is(pos::AUX_VERB) || last.is(pos::CASE_PARTICLE))
            && semantic_class::has_sym(last.surface.sym(), SemClass::PoliteCopulaHostSurface)
    })
}

fn host_ends_with_janai(tokens: &[Token], nodes: &[PlanNode], index: usize) -> bool {
    let Some(host) = before_skipping(nodes, index, is_pause_gap) else {
        return false;
    };
    occupied_span(&nodes[host]).is_some_and(|(start, end)| {
        end - start >= 2
            && tokens[end - 1].is(pos::ADJECTIVE)
            && tokens[end - 1].lemma_base_untagged() == "無い"
            && tokens[end - 2].is(pos::AUX_VERB)
            && semantic_class::has_sym(
                tokens[end - 2].surface.sym(),
                SemClass::PoliteCopulaStemSurface,
            )
    })
}

fn host_ends_with_copula(tokens: &[Token], nodes: &[PlanNode], index: usize) -> bool {
    let Some(host) = before_skipping(nodes, index, is_pause_gap).filter(|&host| host + 1 < index) else {
        return false;
    };
    occupied_span(&nodes[host]).is_some_and(|(_, end)| {
        let last = &tokens[end - 1];
        last.is(pos::AUX_VERB)
            && semantic_class::has_base(&last.lemma, SemClass::PoliteCopulaLemma)
    })
}
