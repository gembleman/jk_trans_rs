use jk_trans_text::letters;
use std::borrow::Cow;
use std::ops::Range;

use super::char_view::CharView;
use super::{hiragana_vowel, is_hiragana};
use crate::mecab::CostedDocument;
use crate::rewrite::RewriteLog;

const LISP_MAP_KIND: &str = "lisp-map";
const EDIT_SLOTS: usize = u64::BITS as usize;
const LONG_VOWEL_U: char = 'う';
const LISP_MODES: [LispMode; 2] = [LispMode::Standard, LispMode::Sa];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LispMode {
    Standard,
    Sa,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LispPlan {
    pub mode: LispMode,
    pub edit_mask: u64,
}

struct LispDigraph {
    lead: char,
    smalls: &'static str,
    series: &'static str,
    stays_before_u: &'static str,
}

const STANDARD_DIGRAPHS: [LispDigraph; 3] = [
    LispDigraph { lead: 'し', smalls: "ぇ", series: "さしすせそ", stays_before_u: "" },
    LispDigraph { lead: 'じ', smalls: "ぇ", series: "ざじずぜぞ", stays_before_u: "" },
    LispDigraph { lead: 'に', smalls: "ゃゅょ", series: "なにぬねの", stays_before_u: "" },
];

const SA_DIGRAPHS: [LispDigraph; 5] = [
    LispDigraph { lead: 'ひ', smalls: "ゃゅょ", series: "さしすせそ", stays_before_u: "ゅ" },
    LispDigraph { lead: 'し', smalls: "ゅぇ", series: "さしすせそ", stays_before_u: "ゅ" },
    LispDigraph { lead: 'ち', smalls: "ゅ", series: "さしすせそ", stays_before_u: "ゅ" },
    LispDigraph { lead: 'じ', smalls: "ゅ", series: "ざじずぜぞ", stays_before_u: "ゅ" },
    LispDigraph { lead: 'に', smalls: "ゃゅょ", series: "なにぬねの", stays_before_u: "" },
];

#[derive(Debug, Eq, PartialEq)]
struct LispEdit {
    start: usize,
    end: usize,
    replacement: char,
}

fn digraphs(mode: LispMode) -> &'static [LispDigraph] {
    match mode {
        LispMode::Standard => &STANDARD_DIGRAPHS,
        LispMode::Sa => &SA_DIGRAPHS,
    }
}

fn hiragana_runs(text: &str) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut run_start: Option<usize> = None;
    for (index, character) in text.char_indices() {
        match (run_start, is_hiragana(character)) {
            (None, true) => run_start = Some(index),
            (Some(start), false) => {
                runs.push(start..index);
                run_start = None;
            }
            _ => {}
        }
    }
    runs.extend(run_start.map(|start| start..text.len()));
    runs
}

fn starts_after_boundary(text: &str, run: &Range<usize>) -> bool {
    text[..run.start].chars().next_back().is_none_or(|before| !letters::is_alphanumeric(before))
}

fn digraph_plain(mode: LispMode, lead: char, small: char, after: Option<char>) -> Option<char> {
    let digraph = digraphs(mode)
        .iter()
        .find(|digraph| digraph.lead == lead && digraph.smalls.contains(small))?;
    let long_after = matches!(after, Some(LONG_VOWEL_U | 'ー' | '〜'));
    if digraph.stays_before_u.contains(small) && long_after {
        return None;
    }
    let vowel = hiragana_vowel(small)?;
    digraph.series.chars().find(|&kana| hiragana_vowel(kana) == Some(vowel))
}

fn single_plain(character: char, run_initial: bool, next: Option<char>) -> Option<char> {
    match (character, run_initial) {
        ('ひ', _) => Some('し'),
        ('ら', true) if !matches!(next, Some('れ' | 'ん' | 'し')) => Some('だ'),
        _ => None,
    }
}

fn run_edits(text: &str, run: &Range<usize>, mode: LispMode) -> Vec<LispEdit> {
    let view = CharView::new(&text[run.clone()]);
    let run_initial_allowed = starts_after_boundary(text, run);
    let mut edits = Vec::new();
    let mut index = 0;
    while index < view.len() {
        let lead = view.expect_char_at(index);
        let start = run.start + view.byte_at(index);
        let small = view.char_at(index + 1);
        let after = view.char_at(index + 2);
        let digraph = small.and_then(|small| {
            digraph_plain(mode, lead, small, after).map(|plain| (small.len_utf8(), plain))
        });
        if let Some((small_len, replacement)) = digraph {
            let end = start + lead.len_utf8() + small_len;
            edits.push(LispEdit { start, end, replacement });
            index += 2;
            continue;
        }
        let run_initial = run_initial_allowed && index == 0;
        if let Some(replacement) = single_plain(lead, run_initial, small) {
            edits.push(LispEdit { start, end: start + lead.len_utf8(), replacement });
        }
        index += 1;
    }
    edits
}

fn candidate_edits(text: &str, mode: LispMode) -> Vec<LispEdit> {
    hiragana_runs(text).iter().flat_map(|run| run_edits(text, run, mode)).collect()
}

fn selected_edits(text: &str, edit_mask: u64, mode: LispMode) -> Vec<LispEdit> {
    candidate_edits(text, mode)
        .into_iter()
        .take(EDIT_SLOTS)
        .enumerate()
        .filter(|(index, _)| (edit_mask >> index) & 1 == 1)
        .map(|(_, edit)| edit)
        .collect()
}

pub fn has_lisp_syllable(text: &str, mode: LispMode) -> bool {
    hiragana_runs(text).iter().any(|run| !run_edits(text, run, mode).is_empty())
}

fn failed_edit_mask(text: &str, failed: &[(usize, usize)], mode: LispMode) -> u64 {
    let covered_by_failure = |edit: &LispEdit| {
        failed.iter().any(|&(start, end)| start < edit.end && edit.start < end)
    };
    candidate_edits(text, mode)
        .iter()
        .take(EDIT_SLOTS)
        .enumerate()
        .filter(|(_, edit)| covered_by_failure(edit))
        .fold(0, |mask, (index, _)| mask | (1u64 << index))
}

pub fn lisp_retry_plans(text: &str, failed: &[(usize, usize)]) -> Vec<LispPlan> {
    let mut seen: Vec<Vec<LispEdit>> = Vec::new();
    let mut plans = Vec::new();
    for mode in LISP_MODES {
        let edit_mask = failed_edit_mask(text, failed, mode);
        let edits = selected_edits(text, edit_mask, mode);
        if edits.is_empty() || seen.contains(&edits) {
            continue;
        }
        seen.push(edits);
        plans.push(LispPlan { mode, edit_mask });
    }
    plans
}

pub fn map_lisp_edits<'a>(
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    plan: LispPlan,
    log: &mut RewriteLog,
) -> (Cow<'a, str>, Option<CostedDocument>) {
    let edits = selected_edits(&text, plan.edit_mask, plan.mode);
    if edits.is_empty() {
        return (text, known);
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for edit in edits {
        result.push_str(&text[last..edit.start]);
        let start = result.len();
        result.push(edit.replacement);
        let old_len = edit.end - edit.start;
        log.record(LISP_MAP_KIND, start, start + old_len, edit.replacement.len_utf8());
        last = edit.end;
    }
    result.push_str(&text[last..]);
    (Cow::Owned(result), None)
}
