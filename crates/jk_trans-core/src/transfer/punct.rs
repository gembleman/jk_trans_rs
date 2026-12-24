use jk_trans_text::letters;
use super::boundary::MarkEvidence;
use super::normalize::NormalizedDocument;
use super::{LONG_MARK_OUTPUT, PlanOrigin, korean_punctuation};
use crate::rewrite::{CENSOR_KIND, CENSOR_PREFIX_KIND};
use crate::token::Token;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PunctReason {
    Censor,
    Merged,
    Dakuten,
    PunctShift,
    Rewrite,
    MergeTail,
    MergeDots,
    Tto,
    TtoDots,
    RestoredParticle,
    DupPolite,
    ToiuWake,
    LoneParticle,
    TildeAbsorb,
    NameSeparator,
    HeartMarkup,
}

pub const PUNCT_REASONS: [&str; 16] = [
    "censor",
    "merged",
    "dakuten",
    "punct_shift",
    "rewrite",
    "merge_tail",
    "merge_dots",
    "tto",
    "tto_dots",
    "restored_particle",
    "dup_polite",
    "toiu_wake",
    "lone_particle",
    "tilde_absorb",
    "name_separator",
    "heart_markup",
];

impl PunctReason {
    pub fn label(self) -> &'static str {
        PUNCT_REASONS[self as usize]
    }

    pub fn index(self) -> usize {
        self as usize
    }

    fn from_rewrite(kind: &str) -> Self {
        match kind {
            CENSOR_KIND | CENSOR_PREFIX_KIND => Self::Censor,
            "merged" => Self::Merged,
            "dakuten" => Self::Dakuten,
            "punct-shift" => Self::PunctShift,
            _ => Self::Rewrite,
        }
    }

    pub fn from_drop_name(name: &str) -> Option<Self> {
        Some(match name {
            "merge_tail" => Self::MergeTail,
            "merge_dots" => Self::MergeDots,
            "tto" => Self::Tto,
            "tto_dots" => Self::TtoDots,
            "dup_polite" => Self::DupPolite,
            "toiu_wake" => Self::ToiuWake,
            "restored_particle" => Self::RestoredParticle,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LateDrops {
    pub per_reason: [usize; PUNCT_REASONS.len()],
}

impl LateDrops {
    pub fn add(&mut self, reason: PunctReason, count: usize) {
        self.per_reason[reason.index()] += count;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PunctDrop {
    pub mark: char,
    pub reason: PunctReason,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PunctReport {
    pub drops: [usize; PUNCT_REASONS.len()],
    pub converts: usize,
    pub unexplained: Vec<(char, i32)>,
    pub source: String,
}

pub fn planned_drops(text: &str, reason: PunctReason) -> Vec<PunctDrop> {
    if !super::rule_log::punct_events_enabled() {
        return Vec::new();
    }
    text.chars().filter_map(key).map(|mark| PunctDrop { mark, reason }).collect()
}

const FULLWIDTH_ASCII_OFFSET: u32 = 0xFEE0;

pub fn key(character: char) -> Option<char> {
    if letters::is_alphanumeric(character) || character.is_whitespace() || character == 'ー' {
        return None;
    }
    Some(match character {
        '、' | '，' | '､' => ',',
        '。' | '．' | '｡' => '.',
        '～' | '〜' => '~',
        '‥' | '⋯' => '…',
        '―' | '─' => '—',
        '・' | '･' => '·',
        '「' | '“' => '「',
        '」' | '”' => '」',
        '『' | '‘' | '《' => '『',
        '』' | '’' | '》' => '』',
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(character as u32 - FULLWIDTH_ASCII_OFFSET).unwrap_or(character),
        other => other,
    })
}

type Counts = Vec<(char, i32)>;

fn add(counts: &mut Counts, mark: char, amount: i32) {
    match counts.iter_mut().find(|(seen, _)| *seen == mark) {
        Some((_, count)) => *count += amount,
        None => counts.push((mark, amount)),
    }
}

fn count_of(counts: &Counts, mark: char) -> i32 {
    counts.iter().find(|(seen, _)| *seen == mark).map_or(0, |(_, count)| *count)
}

fn count_text(text: &str) -> Counts {
    let mut counts = Counts::new();
    for mark in text.chars().filter_map(key) {
        add(&mut counts, mark, 1);
    }
    counts
}

fn difference(after: &Counts, before: &Counts) -> Counts {
    let mut result = Counts::new();
    for &(mark, count) in after {
        add(&mut result, mark, count);
    }
    for &(mark, count) in before {
        add(&mut result, mark, -count);
    }
    result.retain(|&(_, count)| count != 0);
    result.sort_unstable();
    result
}

pub fn node_absorbed(
    tokens: &[Token],
    origin: &PlanOrigin,
    output: &str,
    absorbs_separator: bool,
    drops: &mut Vec<PunctDrop>,
) {
    let PlanOrigin::Tokens(span) = origin else {
        return;
    };
    let covered = &tokens[span.start.min(tokens.len())..span.end.min(tokens.len())];
    record_lost_separators(covered, output, absorbs_separator, drops);
    record_lost_tildes(expected_tildes(covered), output, drops);
}

struct UnclaimedOutput(Vec<(char, usize)>);

impl UnclaimedOutput {
    fn of(output: &str) -> Self {
        let mut counts: Vec<(char, usize)> = Vec::new();
        for character in output.chars() {
            match counts.iter_mut().find(|(seen, _)| *seen == character) {
                Some((_, count)) => *count += 1,
                None => counts.push((character, 1)),
            }
        }
        Self(counts)
    }

    fn claim(&mut self, character: char) -> bool {
        match self.0.iter_mut().find(|(seen, _)| *seen == character) {
            Some((_, count)) if *count > 0 => {
                *count -= 1;
                true
            }
            _ => false,
        }
    }
}

fn record_lost_separators(
    covered: &[Token],
    output: &str,
    absorbs_separator: bool,
    drops: &mut Vec<PunctDrop>,
) {
    let mut available: Option<UnclaimedOutput> = None;
    for token in covered {
        let evidence = MarkEvidence::of(token);
        let Some(punctuation) = evidence.punctuation_text() else {
            continue;
        };
        let unclaimed = available.get_or_insert_with(|| UnclaimedOutput::of(output));
        for character in korean_punctuation(punctuation).chars() {
            let reflected = unclaimed.claim(character);
            if !reflected && absorbs_separator && character == '\u{00B7}' {
                drops.push(PunctDrop { mark: '·', reason: PunctReason::NameSeparator });
            }
        }
    }
}

fn tilde_count(text: &str) -> usize {
    text.chars().filter(|&c| key(c) == Some('~')).count()
}

fn expected_tildes(covered: &[Token]) -> usize {
    covered.iter().map(|token| token_tildes(&MarkEvidence::of(token))).sum()
}

fn token_tildes(evidence: &MarkEvidence) -> usize {
    let surface = evidence.counted_text();
    if evidence.punctuation_text().is_some() {
        tilde_count(&korean_punctuation(surface))
    } else {
        tilde_count(surface)
    }
}

fn record_lost_tildes(expected: usize, output: &str, drops: &mut Vec<PunctDrop>) {
    if expected == 0 {
        return;
    }
    for _ in tilde_count(output)..expected {
        drops.push(PunctDrop { mark: '~', reason: PunctReason::TildeAbsorb });
    }
}

pub struct LineFacts<'a> {
    pub document: &'a NormalizedDocument,
    pub tokens: &'a [Token],
    pub late_drops: LateDrops,
    pub extra: Vec<PunctDrop>,
    pub output: &'a str,
    pub spelled_dots: usize,
    pub long_marks: usize,
    pub loanword_dots: usize,
}

pub fn reconcile(facts: LineFacts) -> (Vec<PunctDrop>, PunctReport) {
    let document = facts.document;
    let original = document.original_source();
    let mut tally = Reconciliation::of_source(original);
    let spelled_removed = tally.apply_rewrites(document);
    tally.apply_line_marks(&facts, spelled_removed);
    let mut delta = token_delta(facts.tokens, &document.source);
    tally.apply_token_drops(facts.tokens, &mut delta);
    tally.apply_heart_markup(&delta);
    tally.apply_placeholders(&mut delta);
    tally.apply_vanished_tildes(&delta);
    tally.apply_stretched_marks(facts.tokens);
    tally.apply_renderer_drops(facts.extra, facts.late_drops);
    tally.into_report(facts.output, original)
}

fn token_delta(tokens: &[Token], source: &str) -> Counts {
    let mut surface_counts = Counts::new();
    for token in tokens {
        for mark in MarkEvidence::of(token).counted_text().chars().filter_map(key) {
            add(&mut surface_counts, mark, 1);
        }
    }
    difference(&surface_counts, &count_text(source))
}

#[derive(Default)]
struct Reconciliation {
    expected: Counts,
    drops: Vec<PunctDrop>,
    converts: usize,
}

impl Reconciliation {
    fn of_source(original: &str) -> Self {
        Self { expected: count_text(original), ..Self::default() }
    }

    fn push_drops(&mut self, mark: char, reason: PunctReason, times: usize) {
        self.drops.extend(std::iter::repeat_n(PunctDrop { mark, reason }, times));
    }

    fn drop_expected(&mut self, mark: char, reason: PunctReason) {
        add(&mut self.expected, mark, -1);
        self.drops.push(PunctDrop { mark, reason });
    }

    fn apply_rewrites(&mut self, document: &NormalizedDocument) -> usize {
        let original = document.original_source();
        let mut spelled_removed = 0usize;
        for rewrite in &document.rewrites {
            let before = count_text(original.get(rewrite.original.clone()).unwrap_or(""));
            if rewrite.kind == crate::rewrite::SPELLED_KIND {
                spelled_removed += count_of(&before, '·') as usize;
                continue;
            }
            let after = count_text(&document.quote_sites.written(&document.source, rewrite.analysis.clone()));
            for (mark, change) in difference(&after, &before) {
                self.apply_rewrite_change(mark, change, PunctReason::from_rewrite(rewrite.kind));
            }
        }
        spelled_removed
    }

    fn apply_rewrite_change(&mut self, mark: char, change: i32, reason: PunctReason) {
        add(&mut self.expected, mark, change);
        if change < 0 {
            self.push_drops(mark, reason, (-change) as usize);
        } else {
            self.converts += change as usize;
        }
    }

    fn apply_line_marks(&mut self, facts: &LineFacts, spelled_removed: usize) {
        add(&mut self.expected, '·', facts.spelled_dots as i32 - spelled_removed as i32);
        let restored_short = spelled_removed.saturating_sub(facts.spelled_dots);
        self.push_drops('·', PunctReason::Rewrite, restored_short);
        self.converts += facts.spelled_dots.saturating_sub(spelled_removed);
        add(&mut self.expected, LONG_MARK_OUTPUT, facts.long_marks as i32);
        self.converts += facts.long_marks;
        add(&mut self.expected, '·', -(facts.loanword_dots as i32));
        self.converts += facts.loanword_dots;
    }

    fn apply_token_drops(&mut self, tokens: &[Token], delta: &mut Counts) {
        for token in tokens {
            let Some(drop) = MarkEvidence::of(token).drop() else {
                continue;
            };
            let Some(reason) = PunctReason::from_drop_name(drop.reason) else {
                continue;
            };
            let Some(mark) = key(drop.mark) else {
                continue;
            };
            for _ in 0..drop.len {
                self.drop_expected(mark, reason);
                add(delta, mark, 1);
            }
        }
    }

    fn apply_heart_markup(&mut self, delta: &Counts) {
        let hearts = count_of(delta, '♥').min(-count_of(delta, '<')).min(-count_of(delta, '>'));
        if hearts <= 0 {
            return;
        }
        self.converts += hearts as usize;
        add(&mut self.expected, '<', -hearts);
        add(&mut self.expected, '>', -hearts);
        add(&mut self.expected, '♥', hearts);
        self.push_drops('>', PunctReason::HeartMarkup, hearts as usize);
    }

    fn apply_placeholders(&mut self, delta: &mut Counts) {
        let placeholders = count_of(delta, '_').min(-count_of(delta, '~'));
        if placeholders > 0 {
            self.converts += placeholders as usize;
            add(delta, '~', placeholders);
        }
    }

    fn apply_vanished_tildes(&mut self, delta: &Counts) {
        for _ in 0..(-count_of(delta, '~')).max(0) {
            self.drop_expected('~', PunctReason::TildeAbsorb);
        }
    }

    fn apply_stretched_marks(&mut self, tokens: &[Token]) {
        for token in tokens {
            let evidence = MarkEvidence::of(token);
            let Some(punctuation) = evidence.punctuation_text() else {
                continue;
            };
            let stretched = punctuation.chars().filter(|&c| c == 'ー').count();
            if stretched > 0 {
                self.converts += stretched;
                add(&mut self.expected, '~', stretched as i32);
            }
        }
    }

    fn apply_renderer_drops(&mut self, extra: Vec<PunctDrop>, late_drops: LateDrops) {
        for event in extra {
            self.drop_expected(event.mark, event.reason);
        }
        for _ in 0..late_drops.per_reason[PunctReason::DupPolite.index()] {
            self.drop_expected(',', PunctReason::DupPolite);
        }
    }

    fn into_report(mut self, output: &str, original: &str) -> (Vec<PunctDrop>, PunctReport) {
        let mut report = PunctReport { converts: self.converts, ..PunctReport::default() };
        for event in &self.drops {
            report.drops[event.reason as usize] += 1;
        }
        self.expected.retain(|&(_, count)| count != 0);
        report.unexplained = difference(&count_text(output), &self.expected);
        if !report.unexplained.is_empty() {
            report.source = original.to_owned();
        }
        (self.drops, report)
    }
}

pub fn trace_lines(drops: &[PunctDrop], report: &PunctReport) -> Vec<String> {
    let mut lines: Vec<String> =
        drops.iter().map(|event| format!("#punct drop {} {}", event.mark, event.reason.label())).collect();
    if !report.unexplained.is_empty() {
        let detail: Vec<String> =
            report.unexplained.iter().map(|(mark, change)| format!("{mark}={change:+}")).collect();
        lines.push(format!("#punct unexplained {}", detail.join(" ")));
    }
    lines
}
