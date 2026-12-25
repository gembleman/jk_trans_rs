use std::ops::{Deref, Range};

use jk_trans_lexicon::lex_record::ranges_recording;
use strum::{EnumCount, EnumIter, IntoEnumIterator, IntoStaticStr};

#[derive(Clone, Copy, Debug, Eq, PartialEq, EnumCount, EnumIter, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Producer {
    Append,
    ParticleStrip,
    NumeralDrain,
    FakeNounStrip,
    ParentAppend,
    Copula,
    KanaTail,
    LiteralN,
    GenitiveDrop,
    GapDrop,
    DupPolite,
    SoftenDa,
    BeforeNegation,
    StutterInsert,
    SpelledSeparate,
    RepeatedWord,
    GeotPair,
    GeotWord,
    Matter,
    SayWonder,
    Dative,
    WordGap,
    Quotes,
    Joiners,
    LastResortReplace,
    LastResortDeletion,
    MarkupReturn,
}

impl Producer {
    fn name(self) -> &'static str {
        self.into()
    }

    fn reports_witness(self) -> bool {
        self != Self::Append
    }

    fn replaces_from_anchor(self) -> bool {
        matches!(self, Self::Copula | Self::KanaTail)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum RewriteStage {
    Matter,
    SayWonder,
    Geot,
    Dative,
    WordGap,
    Quotes,
    Joiners,
    LastResort,
    Markup,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SiteId {
    pub node: u32,
    pub part: u32,
}

impl SiteId {
    pub const WHOLE_NODE: u32 = 0;

    pub fn node(node: u32) -> Self {
        Self { node, part: Self::WHOLE_NODE }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RangeState {
    Ok,
    Edited,
    Deleted,
}

impl RangeState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Edited => "edited",
            Self::Deleted => "deleted",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Edit {
    pub at: u32,
    pub removed: u32,
    pub inserted: u32,
}

fn to_u32(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

fn edit_of(at: usize, removed: usize, inserted: usize) -> Edit {
    Edit { at: to_u32(at), removed: to_u32(removed), inserted: to_u32(inserted) }
}

impl Edit {
    fn removed_end(self) -> u32 {
        self.at + self.removed
    }

    fn shifted(self, position: u32) -> u32 {
        position - self.removed + self.inserted
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrackedRange {
    pub site: SiteId,
    pub range: Range<u32>,
    pub state: RangeState,
}

impl TrackedRange {
    fn apply(&mut self, edit: Edit) {
        if self.state == RangeState::Deleted {
            return;
        }
        let Range { start, end } = self.range;
        if end <= edit.at {
            return;
        }
        if start >= edit.removed_end() {
            self.range = edit.shifted(start)..edit.shifted(end);
            return;
        }
        let wholly_inside = start >= edit.at && end <= edit.removed_end();
        if wholly_inside && edit.inserted == 0 {
            self.range = edit.at..edit.at;
            self.state = RangeState::Deleted;
            return;
        }
        let new_start = start.min(edit.at);
        let new_end =
            if end > edit.removed_end() { edit.shifted(end) } else { edit.at + edit.inserted };
        self.range = new_start..new_end;
        self.state = RangeState::Edited;
    }
}

#[derive(Debug)]
struct ReportedEdit {
    producer: Producer,
    edit: Edit,
    bytes: Box<str>,
}

#[derive(Debug)]
pub struct EditSink {
    recording: bool,
    edits: Vec<ReportedEdit>,
}

impl EditSink {
    pub fn new(recording: bool) -> Self {
        Self { recording, edits: Vec::new() }
    }

    pub fn report(&mut self, producer: Producer, at: usize, removed: usize, inserted: &str) {
        if self.recording {
            let edit = edit_of(at, removed, inserted.len());
            self.edits.push(ReportedEdit { producer, edit, bytes: inserted.into() });
        }
    }
}

fn first_difference(left: &str, right: &str) -> usize {
    let shorter = left.len().min(right.len());
    left.bytes().zip(right.bytes()).position(|(a, b)| a != b).unwrap_or(shorter)
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CheckLog {
    shadow: String,
    errors: Vec<String>,
    witnesses: [u32; Producer::COUNT],
    anchor_fallbacks: [u32; Producer::COUNT],
    captures: Vec<(SiteId, Box<str>)>,
}

impl CheckLog {
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    fn fail(&mut self, source: &str, detail: &str) {
        self.errors.push(format!("#edit_err {source} {detail}"));
    }

    fn resync(&mut self, text: &str) {
        self.shadow.clear();
        self.shadow.push_str(text);
    }

    fn verify_shadow(&mut self, source: &str, text: &str) {
        if self.shadow != text {
            let (replayed, actual) = (self.shadow.len(), text.len());
            let at = first_difference(&self.shadow, text);
            let detail =
                format!("replayed {replayed} bytes, buffer {actual} bytes, first difference {at}");
            self.fail(source, &detail);
            self.resync(text);
        }
    }

    fn verify_ranges(&mut self, source: &str, ranges: &[TrackedRange], text: &str) {
        let live = ranges.iter().filter(|tracked| tracked.state != RangeState::Deleted);
        for tracked in live {
            let Range { start, end } = tracked.range;
            if text.get(start as usize..end as usize).is_none() {
                let length = text.len();
                let detail = format!("range {start}..{end} outside {length} bytes or off boundary");
                self.fail(source, &detail);
            }
        }
    }

    fn replay_edit(&mut self, producer: Producer, edit: Edit, inserted: &str, text_after: &str) {
        self.witnesses[producer as usize] += 1;
        let removed = edit.at as usize..edit.removed_end() as usize;
        if self.shadow.get(removed.clone()).is_none() {
            let (at, removed, length) = (edit.at, edit.removed, self.shadow.len());
            let detail = format!("edit {at}+{removed} outside the replayed {length} bytes");
            self.fail(producer.name(), &detail);
            self.resync(text_after);
            return;
        }
        self.shadow.replace_range(removed, inserted);
        self.verify_shadow(producer.name(), text_after);
    }

    fn replay_rewrite(
        &mut self,
        stage: RewriteStage,
        edits: &[ReportedEdit],
        input: &str,
        output: &str,
    ) {
        let source: &'static str = stage.into();
        self.verify_shadow(source, input);
        let mut expected = String::with_capacity(output.len());
        let mut cursor = 0;
        let mut ordered = true;
        for reported in edits {
            self.witnesses[reported.producer as usize] += 1;
            let at = reported.edit.at as usize;
            let end = reported.edit.removed_end() as usize;
            if at < cursor || input.get(at..end).is_none() {
                ordered = false;
                break;
            }
            expected.push_str(&input[cursor..at]);
            expected.push_str(&reported.bytes);
            cursor = end;
        }
        if !ordered {
            self.fail(source, "reported edits overlap, run backwards or leave the input");
        } else {
            expected.push_str(&input[cursor..]);
            if expected != output {
                let (replayed, actual) = (expected.len(), output.len());
                let at = first_difference(&expected, output);
                let count = edits.len();
                let detail = format!(
                    "replay of {count} edits gives {replayed} bytes, output {actual} bytes, \
                     first difference {at}"
                );
                self.fail(source, &detail);
            }
        }
        self.resync(output);
    }

    fn merge_counts(&mut self, other: &CheckLog) {
        for (mine, theirs) in self.witnesses.iter_mut().zip(other.witnesses) {
            *mine += theirs;
        }
        for (mine, theirs) in self.anchor_fallbacks.iter_mut().zip(other.anchor_fallbacks) {
            *mine += theirs;
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Registry {
    ranges: Vec<TrackedRange>,
    check: Option<CheckLog>,
}

impl Registry {
    fn new(check_edits: bool) -> Self {
        Self { ranges: Vec::new(), check: check_edits.then(CheckLog::default) }
    }

    fn child(&self) -> Self {
        Self::new(self.check.is_some())
    }

    pub fn check(&self) -> Option<&CheckLog> {
        self.check.as_ref()
    }

    pub fn range_of(&self, site: SiteId) -> Option<&TrackedRange> {
        self.ranges.iter().find(|tracked| tracked.site == site)
    }

    pub fn apply(&mut self, edit: Edit) {
        for tracked in &mut self.ranges {
            tracked.apply(edit);
        }
    }

    fn register(&mut self, site: SiteId, range: Range<usize>, captured: &str) {
        if let Some(check) = self.check.as_mut() {
            check.captures.push((site, captured.into()));
        }
        let range = to_u32(range.start)..to_u32(range.end);
        self.ranges.push(TrackedRange { site, range, state: RangeState::Ok });
    }

    pub fn verify_node_slices(&mut self, text: &str) {
        let Self { ranges, check } = self;
        let Some(check) = check.as_mut() else { return };
        let mut failures = Vec::new();
        for (site, captured) in &check.captures {
            let Some(tracked) = ranges.iter().find(|tracked| tracked.site == *site) else {
                continue;
            };
            let Range { start, end } = tracked.range;
            let slice = text.get(start as usize..end as usize);
            if tracked.state == RangeState::Ok && slice != Some(&**captured) {
                let detail =
                    format!("site {}.{} {start}..{end} final slice differs from its write", site.node, site.part);
                failures.push(detail);
            }
        }
        for failure in failures {
            check.fail("node_slice", &failure);
        }
    }

    fn last_live_start(&self) -> usize {
        let live = self.ranges.iter().filter(|tracked| tracked.state != RangeState::Deleted);
        live.map(|tracked| tracked.range.start as usize).max().unwrap_or(0)
    }

    fn record(&mut self, producer: Producer, edit: Edit, inserted: &str, text_after: &str) {
        self.apply(edit);
        let Self { ranges, check } = self;
        if let Some(check) = check {
            check.replay_edit(producer, edit, inserted, text_after);
            check.verify_ranges(producer.name(), ranges, text_after);
        }
    }

    pub fn record_rewrite(
        &mut self,
        stage: RewriteStage,
        sink: EditSink,
        input: &str,
        output: &str,
    ) {
        if let Some(check) = self.check.as_mut() {
            check.replay_rewrite(stage, &sink.edits, input, output);
        }
        for reported in sink.edits.iter().rev() {
            self.apply(reported.edit);
        }
        let Self { ranges, check } = self;
        if let Some(check) = check {
            check.verify_ranges(stage.into(), ranges, output);
        }
    }

    fn note_anchor_fallback(&mut self, producer: Producer) {
        if let Some(check) = self.check.as_mut() {
            check.anchor_fallbacks[producer as usize] += 1;
        }
    }

    fn absorb(&mut self, child: Option<Box<Registry>>, appended: &str, text_after: &str) {
        let at = text_after.len() - appended.len();
        let edit = edit_of(at, 0, appended.len());
        self.record(Producer::ParentAppend, edit, appended, text_after);
        let Some(child) = child else { return };
        let Registry { ranges, check } = *child;
        let offset = to_u32(at);
        let moved = ranges.into_iter().map(|mut tracked| {
            tracked.range = tracked.range.start + offset..tracked.range.end + offset;
            tracked
        });
        self.ranges.extend(moved);
        if let (Some(mine), Some(mut theirs)) = (self.check.as_mut(), check) {
            theirs.verify_shadow(Producer::ParentAppend.name(), appended);
            mine.merge_counts(&theirs);
            mine.errors.append(&mut theirs.errors);
        }
    }

    pub fn absorb_check_of(&mut self, earlier: Registry) {
        if let (Some(mine), Some(mut theirs)) = (self.check.as_mut(), earlier.check) {
            mine.merge_counts(&theirs);
            theirs.errors.append(&mut mine.errors);
            mine.errors = theirs.errors;
        }
    }

    fn verify_handoff(&mut self, text: &str) {
        let Self { ranges, check } = self;
        if let Some(check) = check {
            check.verify_shadow("handoff", text);
            check.verify_ranges("handoff", ranges, text);
        }
    }
}

#[derive(Debug, Default)]
pub struct WitnessTable {
    witnesses: [u32; Producer::COUNT],
    anchor_fallbacks: [u32; Producer::COUNT],
}

impl WitnessTable {
    pub fn add(&mut self, log: &CheckLog) {
        for (total, seen) in self.witnesses.iter_mut().zip(log.witnesses) {
            *total += seen;
        }
        for (total, seen) in self.anchor_fallbacks.iter_mut().zip(log.anchor_fallbacks) {
            *total += seen;
        }
    }

    pub fn lines(&self) -> Vec<String> {
        Producer::iter()
            .filter(|producer| producer.reports_witness())
            .map(|producer| {
                let name = producer.name();
                let seen = self.witnesses[producer as usize];
                let fallbacks = self.anchor_fallbacks[producer as usize];
                match (seen, producer.replaces_from_anchor()) {
                    (0, _) => format!("#edit_witness {name} no witness"),
                    (_, true) => format!("#edit_witness {name} {seen} anchor_fallback {fallbacks}"),
                    (_, false) => format!("#edit_witness {name} {seen}"),
                }
            })
            .collect()
    }
}

#[derive(Debug)]
pub struct TrackedText {
    text: String,
    reg: Option<Box<Registry>>,
}

impl Deref for TrackedText {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl TrackedText {
    pub fn collecting(capacity: usize, check_edits: bool) -> Self {
        let reg = ranges_recording().then(|| Box::new(Registry::new(check_edits)));
        Self { text: String::with_capacity(capacity), reg }
    }

    pub fn empty_like(&self, capacity: usize) -> Self {
        let reg = self.reg.as_deref().map(|registry| Box::new(registry.child()));
        Self { text: String::with_capacity(capacity), reg }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn last_site_start(&self) -> usize {
        self.reg.as_deref().map_or(0, Registry::last_live_start)
    }

    fn report(&mut self, producer: Producer, at: usize, removed: usize, inserted: usize) {
        if removed == 0 && inserted == 0 {
            return;
        }
        let Self { text, reg } = self;
        if let Some(registry) = reg.as_deref_mut() {
            let edit = edit_of(at, removed, inserted);
            registry.record(producer, edit, &text[at..at + inserted], text);
        }
    }

    pub fn push_str(&mut self, text: &str) {
        let at = self.text.len();
        self.text.push_str(text);
        self.report(Producer::Append, at, 0, text.len());
    }

    pub fn push(&mut self, character: char) {
        let at = self.text.len();
        self.text.push(character);
        self.report(Producer::Append, at, 0, character.len_utf8());
    }

    pub fn push_site(&mut self, site: SiteId, text: &str) {
        let at = self.text.len();
        self.push_str(text);
        self.mark_site(site, at..at + text.len());
    }

    pub fn is_collecting(&self) -> bool {
        self.reg.is_some()
    }

    pub fn mark_site(&mut self, site: SiteId, range: Range<usize>) {
        let Self { text, reg } = self;
        let (Some(registry), Some(captured)) = (reg.as_deref_mut(), text.get(range.clone())) else {
            return;
        };
        registry.register(site, range, captured);
    }

    pub fn insert_str(&mut self, at: usize, text: &str, producer: Producer) {
        self.text.insert_str(at, text);
        self.report(producer, at, 0, text.len());
    }

    pub fn truncate_from(&mut self, at: usize, producer: Producer) {
        let removed = self.text.len().saturating_sub(at);
        self.text.truncate(at);
        self.report(producer, at, removed, 0);
    }

    pub fn drain_front(&mut self, length: usize, producer: Producer) {
        self.text.drain(..length);
        self.report(producer, 0, length, 0);
    }

    pub fn replace_range(&mut self, range: Range<usize>, replacement: &str, producer: Producer) {
        let (at, removed) = (range.start, range.end - range.start);
        self.text.replace_range(range, replacement);
        self.report(producer, at, removed, replacement.len());
    }

    pub fn replace_tail(&mut self, strip: usize, suffix: &str, producer: Producer) {
        let at = self.text.len().saturating_sub(strip);
        let removed = self.text.len() - at;
        self.text.truncate(at);
        self.text.push_str(suffix);
        self.report(producer, at, removed, suffix.len());
    }

    pub fn replace_from(&mut self, anchor: usize, producer: Producer, new: String) {
        let old_length = self.text.len();
        let anchor =
            if anchor <= old_length && self.text.is_char_boundary(anchor) { anchor } else { 0 };
        let keeps_prefix = new.len() >= anchor
            && new.is_char_boundary(anchor)
            && new.as_bytes()[..anchor] == self.text.as_bytes()[..anchor];
        let at = if keeps_prefix { anchor } else { 0 };
        self.text = new;
        let inserted = self.text.len() - at;
        self.report(producer, at, old_length - at, inserted);
        if !keeps_prefix && let Some(registry) = self.reg.as_deref_mut() {
            registry.note_anchor_fallback(producer);
        }
    }

    pub fn rewrite_with<F>(&mut self, stage: RewriteStage, rewrite: F)
    where
        F: FnOnce(&str, &mut EditSink) -> Option<String>,
    {
        let Self { text, reg } = self;
        let mut sink = EditSink::new(reg.is_some());
        let previous = rewrite(text, &mut sink).map(|new| std::mem::replace(text, new));
        if let Some(registry) = reg.as_deref_mut() {
            registry.record_rewrite(stage, sink, previous.as_deref().unwrap_or(text), text);
        }
    }

    pub fn append_tracked(&mut self, child: TrackedText) {
        let Self { text, reg } = self;
        text.push_str(&child.text);
        if let Some(registry) = reg.as_deref_mut() {
            registry.absorb(child.reg, &child.text, text);
        }
    }

    pub fn into_parts(self) -> (String, Option<Box<Registry>>) {
        let Self { text, mut reg } = self;
        if let Some(registry) = reg.as_deref_mut() {
            registry.verify_handoff(&text);
        }
        (text, reg)
    }
}
