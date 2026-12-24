use super::*;
use super::sound::{SoundRole, sound_role};
use crate::token::joined_surface;
use crate::dictionary::Dictionary;
use jk_trans_rules_ir::char_class::is_hiragana;
use jk_trans_text::kana_char::is_long_mark;


struct SoundGroup {
    start: usize,
    end: usize,
    korean: String,
    rule: (&'static str, NodeTag),
}

fn reconnect_dictionary(
    tokens: &[Token],
    dictionary: &Dictionary,
    nodes: &[PlanNode],
    roles: &[SoundRole],
    index: usize,
) -> Option<(usize, String)> {
    let mut end = index + 1;
    while end < nodes.len()
        && nodes_abut(&nodes[end - 1], &nodes[end])
        && (is_unknown_node(&nodes[end]) || nodes[end].tag() == NodeTag::KanaTail
            || roles[end] == SoundRole::Sound)
    {
        end += 1;
    }
    if end < nodes.len() && !is_boundary(&nodes[end]) {
        return None;
    }
    let (first, last) = run_token_span(nodes, index, end)?;
    let surface = joined_surface(&tokens[first..last]);
    if !surface.chars().all(|c| is_hiragana(c) || matches!(c, 'ー' | 'ッ')) {
        return None;
    }
    let stripped: String = surface
        .chars()
        .filter(|c| !matches!(c, 'ー' | 'っ' | 'ッ' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ'))
        .collect();
    if stripped.chars().count() < 2 {
        return None;
    }
    if matches!(stripped.as_str(), "だめ") {
        return Some((end, "안 돼".to_owned()));
    }
    for pos in ["感動詞"] {
        if !dictionary.has_exact_pos_entry(&stripped, pos) {
            continue;
        }
        if let Some(entry) = dictionary.lookup(&stripped, &format!("{pos}-一般")) {
            let korean = entry.korean.trim();
            if korean.is_empty() || crate::gloss_shape::is_predicate(korean) {
                continue;
            }
            let korean = if korean == "안돼" { "안 돼".to_owned() } else { korean.to_owned() };
            return Some((end, korean));
        }
    }
    None
}

fn stretch_after_word(nodes: &[PlanNode], index: usize) -> bool {
    let stretch = |node: &PlanNode| {
        matches!(
            node.kind(),
            PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. }
                if !text.is_empty() && text.chars().all(is_long_mark)
        )
    };
    index >= 2
        && stretch(&nodes[index - 1])
        && nodes_abut(&nodes[index - 1], &nodes[index])
        && nodes_abut(&nodes[index - 2], &nodes[index - 1])
        && !is_boundary(&nodes[index - 2])
}

pub(super) fn sound_before(tokens: &[Token], nodes: &[PlanNode], index: usize) -> bool {
    if index > 0 && matches!(nodes[index - 1].kind(), PlanNodeKind::Punctuation { opening: true,
        .. }) {
        return false;
    }
    if stretch_after_word(nodes, index) {
        return false;
    }
    let Some(previous) = nodes[..index]
        .iter()
        .rev()
        .take(6)
        .find(|n| !matches!(n.kind(), PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_)))
    else {
        return false;
    };
    let sound_token = match (token_start(previous), token_end(previous)) {
        (Some(start), Some(end)) => {
            tokens.get(start..end).is_some_and(|ts| ts.iter().all(|t| t.is(pos::ADVERB)
                || t.is(pos::INTERJECTION)))
        }
        _ => false,
    };
    sound_token
        && sound_role(tokens, previous) == SoundRole::Sound
        && kana_surface(tokens,
            previous).is_some_and(|s| s.chars().filter(|c| !is_small_or_long(*c)).count() <= 2)
}

pub(super) fn is_small_or_long(c: char) -> bool {
    matches!(
        c,
        'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'っ' | 'ー' | 'ァ' | 'ィ' | 'ゥ' | 'ェ'
            | 'ォ' | 'ャ' | 'ュ' | 'ョ' | 'ッ'
    )
}

fn is_hira(c: char) -> bool {
    is_hiragana(c) || matches!(c, 'ー' | 'ッ')
}

fn strip_small_or_long(surface: &str) -> String {
    surface.chars().filter(|c| !is_small_or_long(*c)).collect()
}

struct SoundStep {
    group: Option<SoundGroup>,
    next: usize,
}

impl SoundStep {
    fn skip(next: usize) -> Self {
        Self { group: None, next }
    }

    fn group(group: SoundGroup, next: usize) -> Self {
        Self { group: Some(group), next }
    }
}

struct SoundRun {
    start: usize,
    end: usize,
    first_token: usize,
    last_token: usize,
    has_sound: bool,
    has_tail: bool,
    ta_sound: bool,
    surface: String,
    core: String,
    core_count: usize,
}

struct SoundScan<'a> {
    tokens: &'a [Token],
    dictionary: &'a Dictionary,
    roles: Vec<SoundRole>,
}

impl SoundScan<'_> {
    fn first_core_len(&self, node: &PlanNode) -> usize {
        kana_surface_borrowed(self.tokens, node)
            .map(|s| s.chars().filter(|c| !is_small_or_long(*c)).count())
            .unwrap_or(0)
    }

    fn is_ta_sound(&self, nodes: &[PlanNode], index: usize, first_token_at: usize) -> bool {
        self.tokens[first_token_at].is(pos::AUX_VERB)
            && self.tokens[first_token_at].surface.as_ref() == "た"
            && nodes.get(index + 1).is_some_and(|next| {
                next.tag() == NodeTag::KanaTail && nodes_abut(&nodes[index], next)
            })
    }

    fn attached_run_end(&self, nodes: &[PlanNode], index: usize) -> (usize, bool, bool) {
        let tokens = self.tokens;
        let mut end = index + 1;
        let (mut has_sound, mut has_tail) = (false, false);
        while end < nodes.len() && nodes_abut(&nodes[end - 1], &nodes[end]) {
            if is_unknown_node(&nodes[end]) {
                let this = kana_surface(tokens, &nodes[end]).unwrap_or_default();
                let before = kana_surface(tokens, &nodes[end - 1]).unwrap_or_default();
                if self.roles[end] != SoundRole::Target && this != before
                    && format!("{before}{this}") != "んは" {
                    break;
                }
            } else if nodes[end].tag() == NodeTag::KanaTail {
                has_tail = true;
            } else if self.roles[end] == SoundRole::Sound {
                has_sound = true;
            } else {
                break;
            }
            end += 1;
        }
        (end, has_sound, has_tail)
    }

    fn has_auxiliary(&self, run: &SoundRun) -> bool {
        let aux_from = run.first_token + usize::from(run.ta_sound);
        self.tokens[aux_from..run.last_token].iter().any(|t| {
            t.is(pos::AUX_VERB)
                && (semantic_class::has_base(&t.lemma, SemClass::HasAuxiliaryLemma)
                    || (semantic_class::has_base(&t.lemma, SemClass::ZuNuLemma)
                        && t.surface.as_ref() == "ん"))
        })
    }

    fn cut_verb(&self, nodes: &[PlanNode], end: usize) -> bool {
        nodes[end.min(nodes.len())..]
            .iter()
            .enumerate()
            .find(|(_, n)| !is_boundary(n))
            .filter(|&(offset, n)| !(n.tag() == NodeTag::KanaTransliterate
                || self.roles.get(end + offset) == Some(&SoundRole::Sound)))
            .map(|(_, n)| n)
            .and_then(token_start)
            .and_then(|at| self.tokens.get(at))
            .is_some_and(|t| {
                t.is(pos::CONJUNCTIVE_PARTICLE)
                    || (t.is(pos::AUX_VERB)
                        && semantic_class::has_base(&t.lemma, SemClass::CutVerbAuxLemma))
            })
    }

    fn is_repeat(&self, nodes: &[PlanNode], run: &SoundRun) -> bool {
        (2..=4).contains(&run.core_count) && {
            let first = run.core.chars().next().unwrap_or(' ');
            run.core.chars().all(|c| c == first)
                && nodes[run.end.min(nodes.len())..]
                    .iter()
                    .find(|n| !is_boundary(n))
                    .and_then(token_start)
                    .and_then(|at| self.tokens.get(at))
                    .is_some_and(|t| {
                        t.surface.starts_with(first)
                            || kana::kana_to_hiragana(&t.kana).starts_with(first)
                    })
        }
    }

    fn honorific_group(&self, nodes: &[PlanNode], run: &SoundRun) -> Option<SoundGroup> {
        let (index, end) = (run.start, run.end);
        if !run.has_sound && !run.has_tail && (2..=3).contains(&run.core_count)
            && run.surface.chars().all(|c| c == run.core.chars().next().unwrap_or(' '))
            && end < nodes.len()
            && nodes_abut(&nodes[end - 1], &nodes[end])
            && nodes.get(end + 1).is_none_or(is_boundary)
            && let Some(honorific) = kana_surface(self.tokens, &nodes[end])
        {
            let base: String = honorific.chars().filter(|&c| c != 'ー' && c != 'ぁ'
                && c != 'あ').collect();
            let suffix = match base.as_str() {
                "ちゃん" => Some("짱"),
                "くん" => Some("군"),
                "さん" => Some("씨"),
                _ => None,
            };
            if let (Some(suffix), Some(name)) = (suffix, kana::transliterate_kana(&run.surface)) {
                let tilde = if honorific.chars().count() > base.chars().count() { "~" } else { "" };
                return Some(SoundGroup { start: index, end: end + 1,
                    korean: format!("{name} {suffix}{tilde}"), rule: KANA_RULE });
            }
        }
        None
    }

    fn is_function_like(&self, run: &SoundRun) -> bool {
        let surface = &run.surface;
        let mut function_core: Vec<char> = surface.chars().collect();
        while function_core.len() > 1
            && matches!(function_core[function_core.len() - 1], 'ー' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ'
                | 'あ' | 'っ' | 'ッ')
        {
            function_core.pop();
        }
        let function_core: String = function_core.into_iter().collect();
        let hira_core = kana::kana_to_hiragana(&function_core);
        let extended = *surface != run.core;
        let exempt = extended && (semantic_class::has(function_core.as_str(), SemClass::SoundExemptCore) || (run.ta_sound
            && function_core == "た"));
        !exempt
            && (surface.contains("です")
                || surface.contains("ます")
                || semantic_class::has(function_core.as_str(), SemClass::LonekanaKeep)
                || semantic_class::has(surface.as_str(), SemClass::LonekanaKeep)
                || semantic_class::has(hira_core.as_str(), SemClass::LonekanaFunctionLike)
                || classify(surface).is_some())
    }

    fn plain_group(&self, nodes: &[PlanNode], run: &SoundRun) -> Option<SoundGroup> {
        let first_token = run.first_token;
        let repeat = self.is_repeat(nodes, run);
        let particle_first = self.tokens[first_token].is(pos::PARTICLE)
            && !self.tokens[first_token].is(pos::FINAL_PARTICLE);
        let max_core = if particle_first && !repeat { 4 } else { 6 };
        if run.core_count == 0 || run.core_count > max_core || !run.surface.chars().all(is_hira) {
            return None;
        }
        let plain_unknown = !run.has_sound && !run.has_tail;
        let allowed = !plain_unknown || (run.core_count > 3 && repeat);
        let function = self.is_function_like(run);
        let repeated_shape = run.core_count >= 2
            && run.core.chars().next().is_some_and(|first| run.core.chars().all(|c| c == first));
        if allowed && !function && (!repeated_shape || repeat)
            && let Some(korean) = kana::transliterate_kana(&run.surface)
        {
            return Some(SoundGroup { start: run.start, end: run.end, korean, rule: KANA_RULE });
        }
        None
    }

    fn step(&self, nodes: &[PlanNode], index: usize) -> SoundStep {
        let tokens = self.tokens;
        if !is_unknown_node(&nodes[index]) || (index > 0 && !is_boundary(&nodes[index - 1])) {
            return SoundStep::skip(index + 1);
        }
        let first_len = self.first_core_len(&nodes[index]);
        if first_len == 0 || first_len > 2 {
            return SoundStep::skip(index + 1);
        }
        if let Some((rend, korean)) = reconnect_dictionary(tokens, self.dictionary, nodes, &self.roles,
            index) {
            let group = SoundGroup { start: index, end: rend, korean, rule: ("lex.sound_dict",
                NodeTag::Other) };
            return SoundStep::group(group, rend);
        }
        let first_token_at = token_start(&nodes[index]).unwrap_or(0);
        let ta_sound = self.is_ta_sound(nodes, index, first_token_at);
        if tokens[first_token_at].is(pos::AUX_VERB)
            && semantic_class::has(tokens[first_token_at].lemma_base(), SemClass::DaTaLemma) && !ta_sound {
            return SoundStep::skip(index + 1);
        }
        let (end, has_sound, has_tail) = self.attached_run_end(nodes, index);
        let Some((first_token, last_token)) = run_token_span(nodes, index, end) else {
            return SoundStep::skip(end);
        };
        let surface = joined_surface(&tokens[first_token..last_token]).into_owned();
        let core = strip_small_or_long(&surface);
        let core_count = core.chars().count();
        let run = SoundRun {
            start: index, end, first_token, last_token, has_sound, has_tail, ta_sound, surface, core,
            core_count,
        };
        let content_prefix = semantic_class::starts_with_class(&run.core, SemClass::ContentWordPrefix);
        if stretch_after_word(nodes, index) || self.has_auxiliary(&run) || self.cut_verb(nodes, end)
            || content_prefix {
            return SoundStep::skip(end);
        }
        if let Some(group) = self.honorific_group(nodes, &run) {
            return SoundStep::group(group, end + 1);
        }
        if end < nodes.len() && !is_boundary(&nodes[end]) {
            return SoundStep::skip(end);
        }
        SoundStep { group: self.plain_group(nodes, &run), next: end }
    }
}

pub(in crate::transfer::resolve) fn apply_sound_start(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let tokens = cx.line.tokens();
    let roles: Vec<SoundRole> = nodes.iter().map(|node| sound_role(tokens, node)).collect();
    let scan = SoundScan { tokens, dictionary: cx.dictionary, roles };
    let mut groups: Vec<SoundGroup> = Vec::new();
    let mut index = 0;
    while index < nodes.len() {
        let step = scan.step(nodes, index);
        groups.extend(step.group);
        index = step.next;
    }
    for SoundGroup { start, end, korean, rule: (rule_id, tag) } in groups.into_iter().rev() {
        let Some((first, last)) = run_token_span(nodes, start, end) else {
            continue;
        };
        let span = crate::transfer::normalize::NormalizedSpan::new(first, last);
        let kind = PlanNodeKind::word(korean);
        let merged = PlanNode::plain_over_tokens(span, kind, rule_id, tag);
        sentence_idiom::replace_merged(nodes, start..end, merged);
    }
}
