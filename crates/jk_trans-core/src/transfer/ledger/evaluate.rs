use super::*;
use crate::token::joined_surface;

struct Judgement {
    kind: usize,
    skip: bool,
    reason: Option<Reason>,
    missing: Vec<char>,
}

impl Judgement {
    fn of(kind: usize, skip: bool, reason: Option<Reason>) -> Judgement {
        Judgement { kind, skip, reason, missing: Vec::new() }
    }
}

struct NodeScan<'a> {
    line: LedgerLine<'a>,
    nodes: &'a [LedgerNode],
    position: usize,
    node: &'a LedgerNode,
    inflection: Option<&'a NodeInflection>,
    own_necessity: bool,
    exclude: bool,
    available: Option<HashMap<char, usize>>,
}

struct TokenSite<'a> {
    index: usize,
    token: &'a Token,
}

type KindJudge = fn(&mut NodeScan<'_>, &TokenSite<'_>) -> Option<Judgement>;

static KIND_JUDGES: [(&str, KindJudge); 5] = [
    ("punct", judge_punct),
    ("negation", judge_negation),
    ("past", judge_past),
    ("question", judge_question),
    ("prohibition", judge_prohibition),
];

struct LedgerRun<'a> {
    tokens: &'a [Token],
    show_absorbed: bool,
    summary: LedgerSummary,
    lines: Vec<String>,
    punct_misses: Vec<(usize, Vec<char>)>,
}

pub fn evaluate(
    line: LedgerLine,
    nodes: &[LedgerNode],
    late_drops: &LateDrops,
    events: &[PunctDrop],
    show_absorbed: bool,
    exclude: bool,
) -> (LedgerSummary, Vec<String>) {
    let mut run = LedgerRun {
        tokens: line.tokens,
        show_absorbed,
        summary: LedgerSummary::default(),
        lines: Vec::new(),
        punct_misses: Vec::new(),
    };
    for position in 0..nodes.len() {
        let mut scan = NodeScan::of(line, nodes, position, exclude);
        for index in scan.node.start..scan.node.end {
            run.judge_token(&mut scan, index);
        }
    }
    run.settle_deleted_punct(events);
    run.count_dropped_marks();
    run.move_late_drops(late_drops);
    run.finish()
}

impl<'a> NodeScan<'a> {
    fn of(line: LedgerLine<'a>, nodes: &'a [LedgerNode], position: usize, exclude: bool) -> Self {
        let node = &nodes[position];
        let carried = matches!(
            node.tag,
            NodeTag::OrphanPolite | NodeTag::OrphanComma | NodeTag::Urge
        )
            .then(|| nodes[..position].iter().rev().find(|before| before.tag != NodeTag::Punct))
            .flatten()
            .and_then(|before| before.inflection.as_ref());
        let own_necessity = node.inflection.as_ref().is_some_and(|own| own.necessity);
        NodeScan {
            line,
            nodes,
            position,
            node,
            inflection: node.inflection.as_ref().or(carried),
            own_necessity,
            exclude,
            available: None,
        }
    }
}

impl LedgerRun<'_> {
    fn judge_token(&mut self, scan: &mut NodeScan<'_>, index: usize) {
        let tokens = self.tokens;
        let site = TokenSite { index, token: &tokens[index] };
        for (_, judge) in KIND_JUDGES.iter() {
            if let Some(judgement) = judge(scan, &site) {
                self.record(scan.node, &site, judgement);
            }
        }
    }

    fn surfaces_around(&self, range: std::ops::Range<usize>) -> String {
        let surfaces: Vec<&str> = self.tokens[range].iter().map(|t| t.surface.as_ref()).collect();
        surfaces.join("|")
    }

    fn record(&mut self, node: &LedgerNode, site: &TokenSite<'_>, judgement: Judgement) {
        let Judgement { kind, skip, reason, missing } = judgement;
        if skip {
            self.record_excluded(node, site, kind);
            return;
        }
        self.summary.total[kind] += 1;
        let surface = site.token.surface.as_ref();
        let is_raw = node.tag == NodeTag::Unknown && node.output.contains(surface);
        if kind != KIND_PUNCT && is_raw {
            self.summary.raw[kind] += 1;
            self.lines.push(self.raw_line(node, site, kind));
            return;
        }
        if kind == KIND_PUNCT && reason.is_none() {
            self.punct_misses.push((site.index, missing));
        }
        match reason {
            Some(reason) => {
                self.summary.reflected[kind] += 1;
                let shown = !matches!(reason, Reason::Inflection(_) | Reason::Punct);
                if self.show_absorbed && shown {
                    self.lines.push(format!(
                        "#ledger ok {} {} {} {} {reason}",
                        LEDGER_KINDS[kind], site.index, site.token.surface, node.rule_id
                    ));
                }
            }
            None => self.lines.push(self.miss_line(node, site, kind)),
        }
    }

    fn record_excluded(&mut self, node: &LedgerNode, site: &TokenSite<'_>, kind: usize) {
        self.summary.excluded[kind] += 1;
        let index = site.index;
        let line = format!(
            "#ledger excl {} {index} {} node {}..{} {} ctx {} [{}] {} => {}",
            LEDGER_KINDS[kind],
            site.token.surface,
            node.start,
            node.end,
            node.rule_id,
            self.surfaces_around(index.saturating_sub(3)..index),
            site.token.surface,
            self.surfaces_around(index + 1..(index + 4).min(self.tokens.len())),
            node.output.trim()
        );
        self.lines.push(line);
    }

    fn raw_line(&self, node: &LedgerNode, site: &TokenSite<'_>, kind: usize) -> String {
        format!(
            "#ledger raw {} {} {} node {}..{} {} => {}",
            LEDGER_KINDS[kind],
            site.index,
            site.token.surface,
            node.start,
            node.end,
            node.rule_id,
            node.output.trim()
        )
    }

    fn miss_line(&self, node: &LedgerNode, site: &TokenSite<'_>, kind: usize) -> String {
        format!(
            "#ledger miss {} {} {} node {}..{} {} => {}",
            LEDGER_KINDS[kind],
            site.index,
            site.token.surface,
            node.start,
            node.end,
            node.rule_id,
            node.output.trim()
        )
    }

    fn text_before(&self, index: usize) -> String {
        let window = &self.tokens[index.saturating_sub(4)..index];
        joined_surface(window).into_owned()
    }

    fn settle_deleted_punct(&mut self, events: &[PunctDrop]) {
        let mut used = vec![false; events.len()];
        let mut edits: Vec<(usize, String)> = Vec::new();
        let misses = std::mem::take(&mut self.punct_misses);
        for (index, missing) in &misses {
            if missing.is_empty() {
                continue;
            }
            let Some(chosen) = claim_events(events, &used, missing) else {
                continue;
            };
            for &position in &chosen {
                used[position] = true;
            }
            let reason = events[chosen[0]].reason;
            self.summary.deleted[reason.index()] += 1;
            let prefix = format!("#ledger miss {} {index} ", LEDGER_KINDS[KIND_PUNCT]);
            if let Some(position) = self.lines.iter().position(|line| line.starts_with(&prefix)) {
                let before = self.text_before(*index);
                edits.push((position, format!(
                    "#ledger deleted {} {index} {} {before}",
                    LEDGER_KINDS[KIND_PUNCT],
                    reason.label()
                )));
            }
        }
        for (position, line) in edits.into_iter().rev() {
            if self.show_absorbed {
                self.lines[position] = line;
            } else {
                self.lines.remove(position);
            }
        }
    }

    fn count_dropped_marks(&mut self) {
        let tokens = self.tokens;
        for (index, token) in tokens.iter().enumerate() {
            if let Some(reason) = token_drop_reason(token) {
                self.summary.total[KIND_PUNCT] += 1;
                self.summary.deleted[reason] += 1;
                if self.show_absorbed {
                    let before = self.text_before(index);
                    self.lines.push(format!(
                        "#ledger deleted {} {index} {} {before}",
                        LEDGER_KINDS[KIND_PUNCT], PUNCT_REASONS[reason]
                    ));
                }
            }
        }
    }

    fn move_late_drops(&mut self, late_drops: &LateDrops) {
        for (reason, &count) in late_drops.per_reason.iter().enumerate() {
            let moved = count.min(self.summary.reflected[KIND_PUNCT]);
            self.summary.reflected[KIND_PUNCT] -= moved;
            self.summary.deleted[reason] += moved;
            if self.show_absorbed && moved > 0 {
                self.lines.push(format!(
                    "#ledger deleted {} late {} x{moved}",
                    LEDGER_KINDS[KIND_PUNCT], PUNCT_REASONS[reason]
                ));
            }
        }
    }

    fn finish(mut self) -> (LedgerSummary, Vec<String>) {
        self.lines.push(format!("#ledger summary {}", self.summary.render()));
        (self.summary, self.lines)
    }
}

fn usable_punct_reason(reason: PunctReason) -> bool {
    matches!(reason, PunctReason::LoneParticle | PunctReason::TildeAbsorb | PunctReason::ToiuWake)
}

fn claim_events(events: &[PunctDrop], used: &[bool], missing: &[char]) -> Option<Vec<usize>> {
    let mut chosen: Vec<usize> = Vec::new();
    for mark in missing {
        let found = events.iter().enumerate().position(|(position, event)| {
            !used[position]
                && !chosen.contains(&position)
                && usable_punct_reason(event.reason)
                && event.mark == *mark
        });
        chosen.push(found?);
    }
    Some(chosen)
}

fn output_character_counts(output: &str) -> HashMap<char, usize> {
    let mut counts = HashMap::default();
    for character in output.chars() {
        *counts.entry(character).or_insert(0usize) += 1;
    }
    counts
}

fn judge_punct(scan: &mut NodeScan<'_>, site: &TokenSite<'_>) -> Option<Judgement> {
    let evidence = MarkEvidence::of(site.token);
    let punctuation = evidence.punctuation_text()?;
    let node = scan.node;
    let counts = scan.available.get_or_insert_with(|| output_character_counts(&node.output));
    let mut reflected = true;
    let mut missing: Vec<char> = Vec::new();
    for character in korean_punctuation(punctuation).chars() {
        match counts.get_mut(&character) {
            Some(count) if *count > 0 => *count -= 1,
            _ => {
                reflected = false;
                missing.extend(punct::key(character));
            }
        }
    }
    let name_separator = node.absorbs_separator && matches!(site.token.surface.as_ref(), "・" | "·");
    let reason = if reflected {
        Some(Reason::Punct)
    } else if name_separator {
        Some(Reason::NameSeparator)
    } else {
        None
    };
    Some(Judgement { missing, ..Judgement::of(KIND_PUNCT, false, reason) })
}

fn judge_negation(scan: &mut NodeScan<'_>, site: &TokenSite<'_>) -> Option<Judgement> {
    let tokens = scan.line.tokens;
    if !is_negation_evidence(tokens, site.index) {
        return None;
    }
    let skip = scan.exclude && negation_false_positive(tokens, site.index);
    Some(Judgement::of(KIND_NEGATION, skip, negation_reason(scan, site)))
}

fn negation_reason(scan: &NodeScan<'_>, site: &TokenSite<'_>) -> Option<Reason> {
    let node = scan.node;
    let idiom = negation_idiom(scan.line.tokens, node, site.index);
    match scan.inflection {
        Some(inflection) if inflection.negative => Some(Reason::Inflection(inflection.rule_id)),
        Some(NodeInflection { absorbs_negation: Some(reason), .. }) => Some(reason.clone()),
        Some(NodeInflection { asks: true, .. })
            if negation_before_final_ka(&scan.line, site.index) =>
        {
            Some(Reason::Request)
        }
        _ if idiom.is_some() => idiom.map(Reason::Idiom),
        _ if matches!(node.tag, NodeTag::DictPhrase(_)) => Some(Reason::Phrase(node.rule_id)),
        Some(NodeInflection { phrase_rule: Some(rule), .. }) => Some(Reason::Phrase(rule)),
        _ if scan.own_necessity => Some(Reason::Necessity),
        _ => find_lexical_negation(&node.output).map(Reason::Lexical),
    }
}

fn judge_past(scan: &mut NodeScan<'_>, site: &TokenSite<'_>) -> Option<Judgement> {
    if !is_past_evidence(&scan.line, site.index) {
        return None;
    }
    let skip = scan.exclude && past_false_positive(&scan.line, site.index);
    Some(Judgement::of(KIND_PAST, skip, past_reason(scan, site)))
}

fn past_reason(scan: &NodeScan<'_>, site: &TokenSite<'_>) -> Option<Reason> {
    let node = scan.node;
    let tokens = scan.line.tokens;
    match scan.inflection {
        Some(inflection) if inflection.past => Some(Reason::Inflection(inflection.rule_id)),
        Some(inflection) if inflection.adnominal && site.index + 1 == node.end => {
            Some(Reason::AdnominalState(inflection.rule_id))
        }
        Some(NodeInflection { concessive: true, .. }) if concessive_tte(tokens, site.index) => {
            Some(Reason::Concessive)
        }
        _ if has_past_syllable(&node.output) => Some(Reason::BakedPast),
        _ if is_douka_shita(tokens, site.index) => Some(Reason::Idiom("どうかした")),
        _ if matches!(node.rule_id, "lex.doushita" | "lex.demonstrative_iu") => {
            Some(Reason::Phrase(node.rule_id))
        }
        _ => FOLDED_PAST_PIECES
            .iter()
            .find(|&&piece| node.output.contains(piece))
            .map(|&piece| Reason::Idiom(piece)),
    }
}

fn judge_question(scan: &mut NodeScan<'_>, site: &TokenSite<'_>) -> Option<Judgement> {
    let phrase_lacks_q = scan.node.phrase_ops.as_ref().is_some_and(|ops| !ops.contains(&Op::Q));
    if phrase_lacks_q || !is_question_evidence(&scan.line, site.index) {
        return None;
    }
    let skip = scan.exclude && question_false_positive(&scan.line, site.index);
    Some(Judgement::of(KIND_QUESTION, skip, question_reason(scan, site)))
}

fn question_reason(scan: &NodeScan<'_>, site: &TokenSite<'_>) -> Option<Reason> {
    let node = scan.node;
    let phrase_node = matches!(node.tag, NodeTag::DictPhrase(_))
        || node.rule_id.starts_with("idiom.")
        || node.rule_id == "lex.idiom_tail";
    let negated_before = scan.line.tokens[node.start..site.index]
        .iter()
        .any(|before| semantic_class::has_untagged(&before.lemma, SemClass::NegationUntagged))
        && (scan.own_necessity || find_lexical_negation(&node.output).is_some());
    match scan.inflection {
        Some(NodeInflection { asks: true, rule_id, .. }) => Some(Reason::Inflection(rule_id)),
        Some(NodeInflection { closes_question: Some(reason), .. }) => Some(reason.clone()),
        Some(NodeInflection { absorbs_negation: Some(reason), .. }) => Some(reason.clone()),
        _ if phrase_node => Some(Reason::Phrase(node.rule_id)),
        Some(NodeInflection { reminds: true, .. }) => Some(Reason::Reminder),
        _ if negated_before => Some(Reason::Idiom("부정의문")),
        _ if question_mark_follows(scan.nodes, scan.position) => Some(Reason::TrailingQuestionMark),
        _ => find_question_ending(&node.output).map(Reason::Lexical),
    }
}

fn judge_prohibition(scan: &mut NodeScan<'_>, site: &TokenSite<'_>) -> Option<Judgement> {
    let contracted = prohibition_evidence_kind(&scan.line, site.index)?;
    let skip = scan.exclude
        && prohibition_false_positive(scan.line.tokens, site.index, contracted);
    Some(Judgement::of(KIND_PROHIBIT, skip, prohibition_reason(scan, site, contracted)))
}

fn prohibition_reason(
    scan: &NodeScan<'_>,
    site: &TokenSite<'_>,
    contracted: bool,
) -> Option<Reason> {
    let output = &scan.node.output;
    match scan.inflection {
        _ if contracted => find_prohibition(output).map(Reason::Lexical),
        Some(inflection) if inflection.prohibits => Some(Reason::Inflection(inflection.rule_id)),
        _ => find_prohibition(output)
            .or_else(|| {
                (site.token.surface.as_ref() == "で")
                    .then(|| find_negative_request(output))
                    .flatten()
            })
            .map(Reason::Lexical),
    }
}
