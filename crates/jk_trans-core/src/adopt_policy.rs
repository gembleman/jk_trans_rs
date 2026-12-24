use crate::token::pos;
use crate::ja_form::CForm;
use crate::transfer::{NodeStatus, Translation};

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
pub enum AdoptReason {
    #[strum(serialize = "adopt_chars")]
    AdoptedChars,
    #[strum(serialize = "adopt_rank")]
    AdoptedRank,
    #[strum(serialize = "adopt_split")]
    AdoptedSplit,
    #[strum(serialize = "reject_literal_n")]
    LiteralN,
    #[strum(serialize = "reject_chars")]
    NotFewerChars,
    #[strum(serialize = "reject_worse")]
    RankWorse,
    #[strum(serialize = "reject_ledger")]
    Ledger,
    #[strum(serialize = "reject_evidence")]
    Evidence,
    #[strum(serialize = "reject_meaning")]
    Meaning,
}

impl AdoptReason {
    pub fn adopts(self) -> bool {
        matches!(self, Self::AdoptedChars | Self::AdoptedRank | Self::AdoptedSplit)
    }
}

pub struct Verdict {
    pub reason: AdoptReason,
    pub note: Option<String>,
}

impl Verdict {
    pub fn plain(reason: AdoptReason) -> Self {
        Self { reason, note: None }
    }

    pub fn rejected(reason: AdoptReason, note: String) -> Self {
        Self { reason, note: Some(note) }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NodeScore {
    unread_visible: usize,
    unread_event: usize,
    covered: usize,
    rewritten: usize,
}

impl NodeScore {
    pub fn of(translation: &Translation) -> Self {
        let mut score = Self::default();
        for state in translation.node_states.iter().filter(|state| state.content) {
            match state.status {
                NodeStatus::Unread(_) if state.shown_japanese => score.unread_visible += 1,
                NodeStatus::Unread(_) => score.unread_event += 1,
                NodeStatus::Covered(_) => score.covered += 1,
                NodeStatus::ResolvedRewritten => score.rewritten += 1,
                NodeStatus::Resolved => {}
            }
        }
        score
    }

    pub fn unread(self) -> usize {
        self.unread_visible + self.unread_event
    }

    pub fn tab_columns(self) -> String {
        format!("{}\t{}\t{}\t{}", self.unread_visible, self.unread_event, self.covered, self.rewritten)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TokenKey {
    start: usize,
    surface: std::sync::Arc<str>,
    pos: crate::Pos,
    lemma: std::sync::Arc<str>,
    conjugation_type: crate::CType,
    form: CForm,
    bare_kana_noun: bool,
}

impl TokenKey {
    pub fn of_document(document: &crate::transfer::normalize::NormalizedDocument) -> Vec<Self> {
        document
            .tokens
            .iter()
            .map(|normalized| Self {
                start: normalized.source_range.start,
                surface: normalized.token.surface.arc(),
                pos: normalized.token.pos,
                lemma: normalized.token.lemma.arc(),
                conjugation_type: normalized.token.conjugation_type,
                form: normalized.token.form,
                bare_kana_noun: normalized.token.is(pos::NOUN)
                    && normalized.token.surface.chars().all(|c| ('\u{3040}'..='\u{30ff}').contains(&c)),
            })
            .collect()
    }
}

pub fn changed_spans(before: &[TokenKey], after: &[TokenKey]) -> usize {
    let mut spans = 0;
    let mut inside = false;
    for key in after {
        let changed = !before.contains(key);
        if changed && !inside {
            spans += 1;
        }
        inside = changed;
    }
    spans
}

fn introduces_bare_noun(anchor: &[TokenKey], candidate: &[TokenKey]) -> bool {
    candidate.iter().any(|key| key.bare_kana_noun && !anchor.contains(key))
}

pub fn rank_keys_can_adopt(anchor: &[TokenKey], candidate: &[TokenKey]) -> bool {
    changed_spans(anchor, candidate) == 1 && !introduces_bare_noun(anchor, candidate)
}

pub fn fork_retry_reason(
    first: &Translation,
    second: &Translation,
    anchor: &[TokenKey],
    candidate: &[TokenKey],
) -> AdoptReason {
    let unread_grew = NodeScore::of(second).unread() > NodeScore::of(first).unread();
    let japanese_grew = crate::remaining_japanese(second) > crate::remaining_japanese(first);
    let shown_grew = crate::shown_japanese(second) > crate::shown_japanese(first);
    let one_span = changed_spans(anchor, candidate) == 1;
    if !unread_grew && !japanese_grew && !shown_grew && one_span && !introduces_bare_noun(anchor, candidate) {
        AdoptReason::AdoptedRank
    } else {
        AdoptReason::RankWorse
    }
}

pub fn rank_retry_reason(
    first: &Translation,
    second: &Translation,
    anchor: &[TokenKey],
    candidate: &[TokenKey],
) -> AdoptReason {
    let unread_dropped = NodeScore::of(second).unread() < NodeScore::of(first).unread();
    let japanese_grew = crate::remaining_japanese(second) > crate::remaining_japanese(first);
    let shown_dropped = crate::shown_japanese(second) < crate::shown_japanese(first);
    let one_span = changed_spans(anchor, candidate) == 1;
    let new_bare_noun = introduces_bare_noun(anchor, candidate);
    if unread_dropped && shown_dropped && !japanese_grew && one_span && !new_bare_noun {
        AdoptReason::AdoptedRank
    } else {
        AdoptReason::RankWorse
    }
}

pub fn split_retry_reason(
    first: &Translation,
    second: &Translation,
    anchor: &[TokenKey],
    candidate: &[TokenKey],
) -> AdoptReason {
    let unread_dropped = NodeScore::of(second).unread() < NodeScore::of(first).unread();
    let japanese_grew = crate::remaining_japanese(second) > crate::remaining_japanese(first);
    let shown_grew = crate::shown_japanese(second) > crate::shown_japanese(first);
    let one_span = changed_spans(anchor, candidate) == 1;
    if unread_dropped && !japanese_grew && !shown_grew && one_span {
        AdoptReason::AdoptedSplit
    } else {
        AdoptReason::RankWorse
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdoptDumpRow {
    pub kind: String,
    pub adopted: bool,
    pub features: String,
    pub first_text: String,
    pub candidate_text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdoptDumpReport {
    pub rows: Vec<AdoptDumpRow>,
    pub first_text: String,
}

const FINAL_KIND: &str = "FINAL";

const FEATURE_COLUMNS: usize = 25;

pub fn escape_tsv_cell(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

impl AdoptDumpReport {
    pub const HEADER: &'static str = "line\tseq\tkind\tadopted\treason\
        \tb_remaining\tb_shown\tb_unread_visible\tb_unread_event\tb_covered\tb_rewritten\tb_core_ops\tb_all_ops\
        \tc_remaining\tc_shown\tc_unread_visible\tc_unread_event\tc_covered\tc_rewritten\tc_core_ops\tc_all_ops\
        \tlost_core_op\tlost_any_op\tledger_regressions\tevidence\tliteral_n_changed\tchanged_spans\tcost_gap\
        \tlong_vowel\tbaseline_text\tcandidate_text";

    pub fn tsv_rows(&self, line_number: usize, final_text: &str) -> Vec<String> {
        let mut rows: Vec<String> = self
            .rows
            .iter()
            .enumerate()
            .map(|(seq, row)| {
                format!(
                    "{line_number}\t{seq}\t{}\t{}\t{}\t{}\t{}",
                    row.kind,
                    u8::from(row.adopted),
                    row.features,
                    escape_tsv_cell(&row.first_text),
                    escape_tsv_cell(&row.candidate_text),
                )
            })
            .collect();
        let blank_features = vec!["-"; FEATURE_COLUMNS].join("\t");
        rows.push(format!(
            "{line_number}\t{}\t{FINAL_KIND}\t-\t{blank_features}\t{}\t{}",
            self.rows.len(),
            escape_tsv_cell(&self.first_text),
            escape_tsv_cell(final_text),
        ));
        rows
    }
}

pub fn remaining_japanese(translation: &Translation) -> usize {
    crate::analysis::count_japanese_chars(&translation.text) + translation.reading.retry_weight()
}

pub fn shown_japanese(translation: &Translation) -> usize {
    crate::analysis::count_japanese_chars(
        translation.cover.as_ref().map_or(&translation.text, |cover| &cover.text),
    )
}
