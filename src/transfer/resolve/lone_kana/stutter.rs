use super::*;
use crate::transfer::is_punctuation;
use super::sound_start::is_small_or_long;

pub(super) fn name_stutter(
    tokens: &[Token],
    nodes: &[PlanNode],
    end: usize,
    surface: &str,
) -> bool {
    use crate::transfer::grammar::nominal_chain::NominalWord;
    let Some(first) = surface.chars().next().and_then(|c| kana::transliterate_kana(&c.to_string()))
        else {
        return false;
    };
    let Some(node) = nodes[end.min(nodes.len())..]
        .iter()
        .take(16)
        .find(|n| !matches!(n.kind(), PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_)))
    else {
        return false;
    };
    let (PlanNodeKind::Nominal(chain), Some(start)) = (node.kind(), token_start(node)) else {
        return false;
    };
    let word: Option<&NominalWord> = chain.words.first();
    tokens[start].is(pos::NOUN_PROPER)
        && word.is_some_and(|w| w.korean.trim().starts_with(first.as_str()))
}

pub(super) fn stutter_like(cx: &ResolveCx, start: usize, end: usize, surface: &str) -> bool {
    let Some(first) = surface.chars().next() else {
        return false;
    };
    let tokens = cx.line.tokens();
    let skippable = |at: usize| is_punctuation(&tokens[at]);
    let next = (end..tokens.len()).take(16).find(|&at| !skippable(at)).map(|at| &tokens[at]);
    let previous = (0..start).rev().take(16).find(|&at| !skippable(at)).map(|at| &tokens[at]);
    let reading_starts = |t: &Token| {
        !t.kana.is_empty() && kana::kana_to_hiragana(&t.kana).starts_with(surface)
    };
    next.is_some_and(|t| t.surface.starts_with(first) || reading_starts(t))
        || previous.is_some_and(|t| t.surface.ends_with(first))
}

const PAIRED_FRAGMENTS: usize = 2;

fn begins_word_with(cx: &ResolveCx, word: &PlanNode, fragment: &str) -> bool {
    names_content_word(word)
        && token_start(word).and_then(|at| cx.line.tokens().get(at)).is_some_and(|t| {
            t.surface.starts_with(fragment) || kana::kana_to_hiragana(&t.kana).starts_with(fragment)
        })
}

pub(in crate::transfer::resolve) fn apply_unseparated_stutter(
    cx: &ResolveCx,
    nodes: &mut [PlanNode],
) {
    let mut index = 0;
    while index < nodes.len() {
        let fragment = kana_surface(cx.line.tokens(),
            &nodes[index]).filter(|s| s.chars().count() == 1);
        let at_start = index == 0 || is_boundary(&nodes[index - 1]);
        let (true, true, Some(fragment)) = (is_unknown_node(&nodes[index]), at_start,
            fragment) else {
            index += 1;
            continue;
        };
        let mut end = index + 1;
        while end < nodes.len()
            && is_unknown_node(&nodes[end])
            && nodes_abut(&nodes[end - 1], &nodes[end])
            && kana_surface(cx.line.tokens(), &nodes[end]).as_deref() == Some(fragment.as_str())
        {
            end += 1;
        }
        let glued_word = nodes.get(end).is_some_and(|word| {
            nodes_abut(&nodes[end - 1], word) && begins_word_with(cx, word, &fragment)
        });
        if glued_word && end - index == PAIRED_FRAGMENTS {
            for node in &mut nodes[index..end] {
                if let Some(korean) = kana::transliterate_kana(&fragment) {
                    node.rewrite(PlanNodeKind::word(korean), KANA_RULE.0, KANA_RULE.1);
                }
            }
        }
        index = end;
    }
}

pub(in crate::transfer::resolve) fn apply_head_stutter(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let tokens = cx.line.tokens();
    let mut index = 0;
    while index < nodes.len() {
        if is_unknown_node(&nodes[index])
            && !asks_about_the_quote(cx, nodes, index)
            && let Some((start, tail_end, korean)) = head_stutter(tokens, nodes, index)
            && (start == 0 || is_boundary(&nodes[start - 1]))
            && let Some((first, last)) = run_token_span(nodes, start, tail_end)
        {
            let span = crate::transfer::normalize::NormalizedSpan::new(first, last);
            let kind = PlanNodeKind::word(korean);
            let merged = PlanNode::plain_over_tokens(span, kind, KANA_RULE.0, KANA_RULE.1);
            sentence_idiom::replace_merged(nodes, start..tail_end, merged);
            index = start;
        }
        index += 1;
    }
}

fn at_line_head(nodes: &[PlanNode], index: usize, loose: bool) -> bool {
    for node in nodes[..index].iter().rev() {
        match node.kind() {
            kind if kind.is_blank() => {}
            PlanNodeKind::Punctuation { text, opening, .. } => {
                if *opening
                    || text.chars().any(|c| matches!(c, '。' | '!' | '?' | '」' | '』'))
                    || (loose && text.chars().any(|c| matches!(c, '…' | '‥')))
                {
                    return true;
                }
            }
            _ if node.tag() == NodeTag::KanaTransliterate => {}
            _ => return false,
        }
    }
    true
}

fn is_sokuon(c: char) -> bool {
    matches!(c, 'っ' | 'ッ')
}

fn is_stutter_sep_mark(c: char) -> bool {
    matches!(c, '、' | ',' | '…' | '‥')
}

pub(in crate::transfer::resolve) fn is_stutter_sep(node: &PlanNode) -> bool {
    matches!(
        node.kind(),
        PlanNodeKind::Punctuation { text, opening: false, placement: PunctPlacement::Plain }
            if !text.is_empty() && text.chars().all(is_stutter_sep_mark)
    )
}

fn short_kana_node(tokens: &[Token], node: &PlanNode) -> bool {
    kana_surface(tokens, node)
        .is_some_and(|s| (1..=2).contains(&s.chars().filter(|&c| !is_sokuon(c)).count()))
}

fn one_kana_node(tokens: &[Token], node: &PlanNode) -> bool {
    kana_surface_borrowed(tokens, node)
        .is_some_and(|s| s.chars().filter(|&c| !is_sokuon(c)).count() == 1)
}

fn link_before(tokens: &[Token], nodes: &[PlanNode], start: usize) -> Option<usize> {
    let mut at = start;
    let mut sep = false;
    while at > 0 {
        match nodes[at - 1].kind() {
            PlanNodeKind::Layout(_) => {}
            _ if is_stutter_sep(&nodes[at - 1]) => sep = true,
            _ => break,
        }
        at -= 1;
    }
    (sep && at > 0 && short_kana_node(tokens, &nodes[at - 1])).then(|| at - 1)
}

fn link_after(tokens: &[Token], nodes: &[PlanNode], end: usize) -> Option<usize> {
    let mut at = end;
    let mut sep = false;
    while at < nodes.len() {
        match nodes[at].kind() {
            PlanNodeKind::Layout(_) => {}
            _ if is_stutter_sep(&nodes[at]) => sep = true,
            _ => break,
        }
        at += 1;
    }
    (sep && nodes.get(at).is_some_and(|node| short_kana_node(tokens, node))).then_some(at)
}

struct GluedFragments {
    end: usize,
    joined: String,
}

fn glue_small_fragments(
    tokens: &[Token],
    nodes: &[PlanNode],
    index: usize,
    surface: &str,
) -> GluedFragments {
    let mut end = index + 1;
    let mut joined = surface.to_string();
    while end < nodes.len() && nodes_abut(&nodes[end - 1], &nodes[end]) {
        match kana_surface(tokens, &nodes[end]) {
            Some(s) if s.chars().all(is_small_or_long) => joined.push_str(&s),
            _ => break,
        }
        end += 1;
    }
    GluedFragments { end, joined }
}

fn sokuon_prefix_start(tokens: &[Token], nodes: &[PlanNode], index: usize) -> usize {
    let mut start = index;
    while start > 0
        && nodes_abut(&nodes[start - 1], &nodes[start])
        && kana_surface_borrowed(tokens, &nodes[start - 1]).is_some_and(|s| s.chars().all(is_sokuon))
    {
        start -= 1;
    }
    start
}

fn without_trailing_small(core: &str) -> String {
    let mut chars: Vec<char> = core.chars().collect();
    while chars.len() > 1 && chars.last().is_some_and(|&c| is_small_or_long(c)) {
        chars.pop();
    }
    chars.into_iter().collect()
}

fn is_single_kana_neighbor(tokens: &[Token], nodes: &[PlanNode], at: Option<usize>) -> bool {
    at.is_some_and(|at| {
        one_kana_node(tokens, &nodes[at]) && !matches!(nodes[at].kind(), PlanNodeKind::Predicate(_))
    })
}

struct StutterRun {
    index: usize,
    start: usize,
    end: usize,
    small_rest: bool,
    particle_initial: bool,
    strict_head: bool,
    loose_head: bool,
    has_tail: bool,
    core: String,
    base: String,
}

impl StutterRun {
    fn gather(tokens: &[Token], nodes: &[PlanNode], index: usize) -> Option<Self> {
        let surface = kana_surface(tokens, &nodes[index])?;
        let mut chars = surface.chars();
        let first = chars.next()?;
        if !is_kana_or_iteration_or_long_vowel_mark(first) || is_small_or_long(first) {
            return None;
        }
        let small_rest = chars.all(is_small_or_long);
        let start = sokuon_prefix_start(tokens, nodes, index);
        let strict_head = at_line_head(nodes, start, false);
        let loose_head = strict_head || at_line_head(nodes, start, true);
        let chained = link_before(tokens, nodes, start).is_some();
        if !(small_rest && loose_head) && !chained {
            return None;
        }
        let GluedFragments { end, joined } = glue_small_fragments(tokens, nodes, index, &surface);
        let has_tail = end > index + 1 || surface.chars().count() > 1;
        let core: String = joined.chars().filter(|&c| !is_sokuon(c)).collect();
        if !(small_rest && loose_head) && core.chars().count() > 2 {
            return None;
        }
        let base = without_trailing_small(&core);
        let particle_initial = matches!(first, 'で' | 'が' | 'と' | 'デ' | 'ガ' | 'ト');
        Some(Self {
            index,
            start,
            end,
            small_rest,
            particle_initial,
            strict_head,
            loose_head,
            has_tail,
            core,
            base,
        })
    }

    fn head_mode(&self) -> bool {
        self.small_rest && self.loose_head
    }

    fn particle_like(&self) -> bool {
        self.particle_initial || semantic_class::has(self.base.as_str(), SemClass::LonekanaStutterOnly)
    }

    fn function_like(&self) -> bool {
        self.particle_like()
            || if self.has_tail {
                semantic_class::has(self.base.as_str(), SemClass::LonekanaTailFunction)
            } else {
                classify(&self.core).is_some()
                    || semantic_class::has(self.core.as_str(), SemClass::LonekanaFunctionLike)
            }
    }

    fn function_admitted(&self, tokens: &[Token], nodes: &[PlanNode]) -> bool {
        let strict_ok = self.strict_head
            && self.small_rest
            && !(!self.has_tail && (classify(&self.core).is_some() || self.particle_initial));
        let sokuon_ta = self.start < self.index && self.base == "た";
        strict_ok
            || sokuon_ta
            || (is_single_kana_neighbor(tokens, nodes, link_before(tokens, nodes, self.start))
                && is_single_kana_neighbor(tokens, nodes, link_after(tokens, nodes, self.end)))
    }

    fn is_two_kana_particle(&self, tokens: &[Token], nodes: &[PlanNode]) -> bool {
        !self.small_rest
            && self.core.chars().count() == 2
            && token_start(&nodes[self.index]).is_some_and(|at| tokens[at].is(pos::PARTICLE))
    }

    fn ends_at_boundary(&self, nodes: &[PlanNode]) -> bool {
        let head_mode = self.head_mode();
        match nodes.get(self.end).map(|n| n.kind()) {
            Some(PlanNodeKind::Punctuation { text, .. }) => {
                !head_mode || text.chars().any(is_stutter_sep_mark)
            }
            None => !head_mode || self.has_tail,
            _ => false,
        }
    }

    fn korean(&self) -> Option<String> {
        let mut korean = kana::transliterate_kana(&self.core)?;
        if self.core.contains('ー') && !korean.ends_with('~') {
            korean.push('~');
        }
        Some(korean)
    }
}

fn head_stutter(
    tokens: &[Token],
    nodes: &[PlanNode],
    index: usize,
) -> Option<(usize, usize, String)> {
    let run = StutterRun::gather(tokens, nodes, index)?;
    if run.function_like() && !run.function_admitted(tokens, nodes) {
        return None;
    }
    if semantic_class::has(run.core.as_str(), SemClass::LonekanaKeep) {
        return None;
    }
    if run.is_two_kana_particle(tokens, nodes) || !run.ends_at_boundary(nodes) {
        return None;
    }
    Some((run.start, run.end, run.korean()?))
}
