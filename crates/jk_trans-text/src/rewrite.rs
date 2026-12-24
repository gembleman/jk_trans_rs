use std::ops::Range;

use unicode_normalization::char::canonical_combining_class;
use unicode_normalization::UnicodeNormalization;

use crate::quote_mark::{DIRECTIONAL_LEN, QuoteSites};

pub const QUOTE_PAIR_KIND: &str = "quote-pair";
pub const SPELLED_KIND: &str = "spelled";
pub const RUBY_READING_KIND: &str = "ruby-reading";
pub const BRACKET_GLOSS_KIND: &str = "bracket-gloss";
pub const CENSOR_KIND: &str = "censor";
pub const CENSOR_PREFIX_KIND: &str = "censor-prefix";
pub const OPS_ORIGINAL_HEADER: &str = "#ops-coord\toriginal";

pub fn is_censor_kind(kind: &str) -> bool {
    matches!(kind, CENSOR_KIND | CENSOR_PREFIX_KIND)
}

const PUNCT_EXEMPT_KINDS: [&str; 6] = [
    "punct-shift",
    "long-vowel-wave",
    "reading-paren",
    "elongation",
    SPELLED_KIND,
    RUBY_READING_KIND,
];

fn is_punct_exempt_kind(kind: &str) -> bool {
    is_censor_kind(kind) || PUNCT_EXEMPT_KINDS.contains(&kind)
}

const PROLONGED_MARK: char = 'ー';
const WAVE_MARK: char = '〜';

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FoldedMarks {
    pub prolonged: bool,
    pub wave: bool,
}

const PROLONGED_ONLY: FoldedMarks = FoldedMarks { prolonged: true, wave: false };
const PROLONGED_AND_WAVE: FoldedMarks = FoldedMarks { prolonged: true, wave: true };

const FOLDING_KINDS: [(&str, FoldedMarks); 6] = [
    ("ohayo", PROLONGED_ONLY),
    ("long-vowel", PROLONGED_ONLY),
    ("tteba", PROLONGED_ONLY),
    ("tilde-word", PROLONGED_ONLY),
    ("lisp", PROLONGED_ONLY),
    ("small-vowel", PROLONGED_AND_WAVE),
];

impl FoldedMarks {
    fn of_kind(kind: &str) -> Self {
        FOLDING_KINDS
            .iter()
            .find(|(folding, _)| *folding == kind)
            .map_or_else(Self::default, |(_, marks)| *marks)
    }

    fn union(self, other: Self) -> Self {
        Self { prolonged: self.prolonged || other.prolonged, wave: self.wave || other.wave }
    }

    fn covers(self, character: char) -> bool {
        match character {
            PROLONGED_MARK => self.prolonged,
            WAVE_MARK => self.wave,
            _ => false,
        }
    }
}

pub const TEXT_RULE_KINDS: [&str; 11] = [
    "broken_off", "dakuten", "digit_times", "kana_spelling", "lisp", "mata", "ohayo", "old_aux",
    "sokuon_run", "tilde-word", "tteba",
];

pub fn text_rule_kind(name: &str) -> Option<&'static str> {
    TEXT_RULE_KINDS.iter().copied().find(|kind| *kind == name)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowSite {
    pub file: &'static str,
    pub line: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rewrite {
    pub kind: &'static str,
    pub original: Range<usize>,
    pub analysis: Range<usize>,
    pub site: Option<RowSite>,
    pub punct_exempt: bool,
    pub folded_marks: FoldedMarks,
}

impl Rewrite {
    fn offset_after(&self) -> isize {
        self.analysis.end as isize - self.original.end as isize
    }
}

#[derive(Clone, Debug)]
struct PinnedSpan {
    analysis: Range<usize>,
    pin: SpanPin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpanPin {
    Edges,
    Noun,
    Interjection,
}

fn pin_of(kind: &str) -> Option<SpanPin> {
    match kind {
        CENSOR_KIND => Some(SpanPin::Noun),
        CENSOR_PREFIX_KIND => Some(SpanPin::Edges),
        BRACKET_GLOSS_KIND => Some(SpanPin::Interjection),
        _ => None,
    }
}

#[derive(Debug, Default)]
pub struct RewriteLog {
    records: Vec<Rewrite>,
    pinned: Vec<PinnedSpan>,
    protected: Vec<Range<usize>>,
    protected_cut: bool,
    quote_pairs: Vec<[usize; 2]>,
}

impl RewriteLog {
    pub fn protecting(protected: Vec<Range<usize>>) -> Self {
        Self { protected, ..Self::default() }
    }

    pub fn intact_protected(&self) -> Option<&[Range<usize>]> {
        (!self.protected_cut).then_some(self.protected.as_slice())
    }

    pub fn control_sites_after(
        &self,
        splices: &[Splice<'_>],
        moved: &mut Vec<Range<usize>>,
    ) -> ControlSites {
        if self.protected_cut {
            return ControlSites::Cut;
        }
        move_sites(self.protected.iter().cloned(), splices, moved)
    }

    pub fn record(&mut self, kind: &'static str, start: usize, end: usize, new_len: usize) {
        self.insert(None, kind, start, end, new_len);
    }

    pub fn record_row(
        &mut self,
        site: RowSite,
        kind: &'static str,
        start: usize,
        end: usize,
        new_len: usize,
    ) {
        self.insert(Some(site), kind, start, end, new_len);
    }

    fn insert(
        &mut self,
        site: Option<RowSite>,
        kind: &'static str,
        start: usize,
        end: usize,
        new_len: usize,
    ) {
        let edit = Edit { start, end, new_len };
        let delta = edit.delta();
        self.move_protected(edit);
        self.quote_pairs.retain_mut(|pair| move_quote_pair(pair, edit));
        self.pinned.retain_mut(|span| move_pinned_span(span, edit, delta));
        if let Some(pin) = pin_of(kind) {
            self.pinned.push(PinnedSpan { analysis: start..start + new_len, pin });
        }
        self.coalesce_record(site, kind, edit, delta);
    }

    fn move_protected(&mut self, edit: Edit) {
        for span in &mut self.protected {
            let (moved, overlapped) = move_site(span, std::iter::once(edit));
            self.protected_cut |= overlapped;
            *span = moved;
        }
    }

    fn records_overlapping(&self, start: usize, end: usize) -> Range<usize> {
        let first = self.records.partition_point(|record| record.analysis.end <= start);
        let mut last = first;
        while last < self.records.len() && self.records[last].analysis.start < end {
            last += 1;
        }
        first..last
    }

    fn coalesce_record(&mut self, site: Option<RowSite>, kind: &'static str, edit: Edit, delta: isize) {
        let overlapping = self.records_overlapping(edit.start, edit.end);
        let first = overlapping.start;
        let offset_before = first.checked_sub(1).map_or(0, |index| self.records[index].offset_after());
        let absorbed = &self.records[overlapping.clone()];
        let punct_exempt = is_punct_exempt_kind(kind) || absorbed.iter().any(|record| record.punct_exempt);
        let folded_marks = absorbed
            .iter()
            .fold(FoldedMarks::of_kind(kind), |marks, record| marks.union(record.folded_marks));
        let (original, analysis) = coalesced_ranges(absorbed, offset_before, edit, delta);
        let kind = coalesced_kind(absorbed, kind);
        let same_site = absorbed.iter().all(|record| record.site == site);
        let site = if same_site { site } else { None };
        self.records.drain(overlapping);
        for record in &mut self.records[first..] {
            record.analysis.start = shifted(record.analysis.start, delta);
            record.analysis.end = shifted(record.analysis.end, delta);
        }
        self.records.insert(first, Rewrite { kind, original, analysis, site, punct_exempt, folded_marks });
    }

    pub fn pinned_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.pinned.iter().map(|span| span.analysis.clone())
    }

    pub fn ranges_pinned_as(&self, pin: SpanPin) -> impl Iterator<Item = Range<usize>> + '_ {
        self.pinned.iter().filter(move |span| span.pin == pin).map(|span| span.analysis.clone())
    }

    pub fn track_quote_pair(&mut self, open: usize, close: usize) {
        self.quote_pairs.push([open, close]);
    }

    pub fn into_records(self) -> Vec<Rewrite> {
        self.records
    }

    pub fn into_parts(self) -> (Vec<Rewrite>, QuoteSites) {
        let sites = QuoteSites::new(self.quote_pairs.into_iter().flatten().collect());
        (self.records, sites)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Splice<'t> {
    pub start: usize,
    pub end: usize,
    pub with: &'t str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlSites {
    Cut,
    Overlapped,
    Placed,
}

#[derive(Clone, Copy)]
struct Edit {
    start: usize,
    end: usize,
    new_len: usize,
}

impl From<&Splice<'_>> for Edit {
    fn from(splice: &Splice<'_>) -> Self {
        Self { start: splice.start, end: splice.end, new_len: splice.with.len() }
    }
}

impl Edit {
    fn delta(self) -> isize {
        self.new_len as isize - (self.end - self.start) as isize
    }

    fn overlaps(self, site: &Range<usize>) -> bool {
        site.start < self.end && self.start < site.end
    }

    fn precedes(self, position: usize, closes_site: bool) -> bool {
        if closes_site { self.end < position } else { self.end <= position }
    }
}

fn move_site(
    site: &Range<usize>,
    edits: impl Iterator<Item = Edit> + Clone,
) -> (Range<usize>, bool) {
    let moved_bound = |position: usize, closes_site: bool| {
        let delta: isize = edits
            .clone()
            .filter(|edit| edit.precedes(position, closes_site))
            .map(Edit::delta)
            .sum();
        (position as isize + delta) as usize
    };
    let overlapped = edits.clone().any(|edit| edit.overlaps(site));
    (moved_bound(site.start, false)..moved_bound(site.end, true), overlapped)
}

fn shifted(position: usize, delta: isize) -> usize {
    (position as isize + delta) as usize
}

fn move_pinned_span(span: &mut PinnedSpan, edit: Edit, delta: isize) -> bool {
    let Edit { start, end, .. } = edit;
    let Range { start: word_start, end: word_end } = span.analysis;
    if word_end <= start {
        true
    } else if word_start >= end {
        span.analysis = shifted(word_start, delta)..shifted(word_end, delta);
        true
    } else if word_start <= start && end <= word_end && (start, end) != (word_start, word_end) {
        span.analysis = word_start..shifted(word_end, delta);
        true
    } else {
        false
    }
}

fn coalesced_ranges(
    absorbed: &[Rewrite],
    offset_before: isize,
    edit: Edit,
    delta: isize,
) -> (Range<usize>, Range<usize>) {
    let Edit { start, end, new_len } = edit;
    let (Some(head), Some(tail)) = (absorbed.first(), absorbed.last()) else {
        let original = (start as isize - offset_before) as usize..(end as isize - offset_before) as usize;
        return (original, start..start + new_len);
    };
    let original_start = if start < head.analysis.start {
        (start as isize - offset_before) as usize
    } else {
        head.original.start
    };
    let original_end = if end > tail.analysis.end {
        (end as isize - tail.offset_after()) as usize
    } else {
        tail.original.end
    };
    let analysis_start = start.min(head.analysis.start);
    let analysis_end = shifted(end.max(tail.analysis.end), delta);
    (original_start..original_end, analysis_start..analysis_end)
}

fn coalesced_kind(absorbed: &[Rewrite], kind: &'static str) -> &'static str {
    if absorbed.iter().all(|record| record.kind == kind) {
        kind
    } else if kind == SPELLED_KIND || absorbed.iter().any(|record| record.kind == SPELLED_KIND) {
        SPELLED_KIND
    } else {
        "merged"
    }
}

fn move_quote_pair(pair: &mut [usize; 2], edit: Edit) -> bool {
    let mut intact = true;
    for start in pair.iter_mut() {
        let (moved, overlapped) = move_site(&(*start..*start + DIRECTIONAL_LEN), std::iter::once(edit));
        intact &= !overlapped;
        *start = moved.start;
    }
    intact
}

pub fn move_sites(
    sites: impl IntoIterator<Item = Range<usize>>,
    splices: &[Splice<'_>],
    moved: &mut Vec<Range<usize>>,
) -> ControlSites {
    moved.clear();
    let mut outcome = ControlSites::Placed;
    for site in sites {
        let (placed, overlapped) = move_site(&site, splices.iter().map(Edit::from));
        if overlapped {
            outcome = ControlSites::Overlapped;
        }
        moved.push(placed);
    }
    outcome
}

fn shifted_original(rewrites: &[Rewrite], position: usize, after: usize) -> usize {
    match after.checked_sub(1).map(|index| &rewrites[index]) {
        None => position,
        Some(record) => record.original.end + (position - record.analysis.end),
    }
}

pub fn original_range(rewrites: &[Rewrite], analysis: Range<usize>) -> Range<usize> {
    let start_after = rewrites.partition_point(|record| record.analysis.end <= analysis.start);
    let start = match rewrites.get(start_after) {
        Some(record) if record.analysis.start <= analysis.start => record.original.start,
        _ => shifted_original(rewrites, analysis.start, start_after),
    };
    let end_after = rewrites.partition_point(|record| record.analysis.end <= analysis.end);
    let end = match rewrites.get(end_after) {
        Some(record) if record.analysis.start < analysis.end => record.original.end,
        _ => shifted_original(rewrites, analysis.end, end_after),
    };
    start..end
}

fn is_punct_char(character: char) -> bool {
    if matches!(character, '\u{309B}' | '\u{309C}') || canonical_combining_class(character) != 0 {
        return false;
    }
    character == PROLONGED_MARK || (!crate::letters::is_alphanumeric(character) && !character.is_whitespace())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Original,
    Analysis,
}

fn punct_counts(fragment: &str, side: Side, folded: FoldedMarks) -> Vec<(char, usize)> {
    let mut counts: Vec<(char, usize)> = Vec::new();
    let mut add = |character: char| {
        if !is_punct_char(character) || folded.covers(character) {
            return;
        }
        match counts.iter_mut().find(|(seen, _)| *seen == character) {
            Some((_, count)) => *count += 1,
            None => counts.push((character, 1)),
        }
    };
    for character in fragment.chars() {
        if side == Side::Original && is_punct_char(character) {
            character.to_string().nfkc().for_each(&mut add);
        } else {
            add(character);
        }
    }
    counts.sort_unstable();
    counts
}

pub fn punct_violations<'a>(
    original: &str,
    analysis: &str,
    rewrites: &'a [Rewrite],
    sites: &QuoteSites,
) -> Vec<&'a Rewrite> {
    rewrites
        .iter()
        .filter(|rewrite| {
            if rewrite.punct_exempt {
                return false;
            }
            let before = original.get(rewrite.original.clone()).unwrap_or("");
            let after = sites.written(analysis, rewrite.analysis.clone());
            punct_counts(before, Side::Original, rewrite.folded_marks)
                != punct_counts(&after, Side::Analysis, rewrite.folded_marks)
        })
        .collect()
}

pub fn trace_line_bare(original: &str, analysis: &str, rewrite: &Rewrite) -> String {
    format!(
        "#rewrite {} {} => {}",
        rewrite.kind,
        original.get(rewrite.original.clone()).unwrap_or(""),
        analysis.get(rewrite.analysis.clone()).unwrap_or("")
    )
}

pub fn trace_line(original: &str, analysis: &str, rewrite: &Rewrite) -> String {
    let site = rewrite
        .site
        .map_or_else(String::new, |site| format!(" @{}:{}", site.file, site.line));
    format!("{}{site}", trace_line_bare(original, analysis, rewrite))
}
