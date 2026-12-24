use std::collections::BTreeSet;
use std::fmt::{self, Write};
use std::ops::Range;

use jk_trans_text::feature_index::{FeatureId, FeatureIndex, KeyHash};

use crate::rewrite::{Rewrite, original_range};
use crate::token::Token;
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};
use crate::transfer::token_origins::Origins;

const NO_OFFSET: &str = "-";
const ABSTAIN_PROVENANCE: &str = "prov_ambiguous";
const PART_SEPARATOR: char = '|';
const KEY_SEPARATOR: char = '=';
const POS_LEVEL_SEPARATOR: char = '-';
pub(crate) const DECIMAL_DIGITS: &str = "0123456789";
const REPORT_SEPARATOR: &str = "\t";

pub struct Around<'a> {
    tokens: &'a [&'a Token],
    center: usize,
}

impl<'a> Around<'a> {
    pub fn new(tokens: &'a [&'a Token], center: usize) -> Self {
        Self { tokens, center }
    }

    pub fn at(&self, offset: isize) -> Option<&'a Token> {
        self.center.checked_add_signed(offset).and_then(|index| self.tokens.get(index)).copied()
    }

    pub fn surface(&self, offset: isize) -> &'a str {
        self.at(offset).map_or("", |token| token.surface.as_ref())
    }

    pub fn lemma(&self, offset: isize) -> &'a str {
        self.at(offset).map_or("", |token| token.lemma.as_ref())
    }

    fn pos(&self, offset: isize) -> &'a str {
        self.at(offset).map_or("", |token| &*token.pos)
    }

    pub fn pos_two_levels(&self, offset: isize) -> &'a str {
        pos_levels(self.pos(offset), 2)
    }

    pub fn pos_first_level(&self, offset: isize) -> &'a str {
        pos_levels(self.pos(offset), 1)
    }
}

fn pos_levels(text: &str, levels: usize) -> &str {
    text.match_indices(POS_LEVEL_SEPARATOR)
        .nth(levels - 1)
        .map_or(text, |(end, _)| &text[..end])
}

fn write_escaped(target: &mut impl Write, text: &str) -> fmt::Result {
    let mut start = 0;
    for (offset, character) in text.char_indices() {
        if character != '\\' && character != PART_SEPARATOR
            && !character.is_whitespace() && !character.is_control()
        {
            continue;
        }
        target.write_str(&text[start..offset])?;
        match character {
            '\\' => target.write_str("\\\\")?,
            ' ' => target.write_str("\\s")?,
            '\t' => target.write_str("\\t")?,
            '\n' => target.write_str("\\n")?,
            '\r' => target.write_str("\\r")?,
            PART_SEPARATOR => target.write_str("\\p")?,
            other if other.is_whitespace() || other.is_control() => {
                write!(target, "\\u{{{:X}}}", u32::from(other))?;
            }
            other => target.write_char(other)?,
        }
        start = offset + character.len_utf8();
    }
    target.write_str(&text[start..])
}

pub fn push_escaped(target: &mut String, text: &str) {
    write_escaped(target, text).unwrap();
}

pub fn escaped(text: &str) -> String {
    let mut escaped = String::new();
    push_escaped(&mut escaped, text);
    escaped
}

#[derive(Clone, Copy)]
pub enum FeatureName<'a> {
    Literal(&'a str),
    Offset(&'a str, isize, bool),
    Particle(&'a str, &'a str),
    Scoped(&'static str, &'a FeatureName<'a>),
}

fn write_offset(target: &mut impl Write, offset: isize, signed: bool) -> fmt::Result {
    let magnitude = offset.unsigned_abs();
    let Some(digit) = DECIMAL_DIGITS.get(magnitude..magnitude + 1) else {
        return if signed { write!(target, "{offset:+}") } else { write!(target, "{offset}") };
    };
    if offset < 0 {
        target.write_char('-')?;
    } else if signed {
        target.write_char('+')?;
    }
    target.write_str(digit)
}

fn write_name(target: &mut impl Write, name: FeatureName<'_>) -> fmt::Result {
    match name {
        FeatureName::Literal(name) => target.write_str(name),
        FeatureName::Offset(name, offset, signed) => {
            target.write_str(name).and_then(|_| write_offset(target, offset, signed))
        }
        FeatureName::Particle(prefix, particle) => {
            target.write_str(prefix).and_then(|_| write_escaped(target, particle))
        }
        FeatureName::Scoped(scope, inner) => {
            target.write_str(scope).and_then(|_| write_name(target, *inner))
        }
    }
}

fn write_feature(target: &mut impl Write, name: FeatureName<'_>, separator: char, parts: Option<&[&str]>) {
    write_name(target, name).unwrap();
    if let Some(parts) = parts {
        target.write_char(KEY_SEPARATOR).unwrap();
        for (position, part) in parts.iter().enumerate() {
            if position > 0 {
                target.write_char(separator).unwrap();
            }
            write_escaped(target, part).unwrap();
        }
    }
}

pub trait FeatureSink {
    fn emit(&mut self, name: FeatureName<'_>, separator: char, parts: Option<&[&str]>);

    fn insert(&mut self, name: &str, parts: &[&str]) {
        self.insert_joined(name, PART_SEPARATOR, parts);
    }

    fn insert_joined(&mut self, name: &str, separator: char, parts: &[&str]) {
        self.emit(FeatureName::Literal(name), separator, Some(parts));
    }

    fn insert_flag(&mut self, name: &str) {
        self.emit(FeatureName::Literal(name), PART_SEPARATOR, None);
    }

    fn insert_offset(&mut self, name: &str, offset: isize, signed: bool, parts: &[&str]) {
        self.emit(FeatureName::Offset(name, offset, signed), PART_SEPARATOR, Some(parts));
    }

    fn insert_particle(&mut self, prefix: &str, particle: &str, parts: &[&str]) {
        self.emit(FeatureName::Particle(prefix, particle), PART_SEPARATOR, Some(parts));
    }
}

pub struct ScopedSink<'a, S> {
    sink: &'a mut S,
    scope: &'static str,
}

impl<'a, S: FeatureSink> ScopedSink<'a, S> {
    pub fn new(sink: &'a mut S, scope: &'static str) -> Self {
        Self { sink, scope }
    }
}

impl<S: FeatureSink> FeatureSink for ScopedSink<'_, S> {
    fn emit(&mut self, name: FeatureName<'_>, separator: char, parts: Option<&[&str]>) {
        self.sink.emit(FeatureName::Scoped(self.scope, &name), separator, parts);
    }
}

#[derive(Default)]
pub struct KeySet(BTreeSet<String>);

impl FeatureSink for KeySet {
    fn emit(&mut self, name: FeatureName<'_>, separator: char, parts: Option<&[&str]>) {
        let mut key = String::new();
        write_feature(&mut key, name, separator, parts);
        self.0.insert(key);
    }
}

impl KeySet {
    pub fn into_keys(self) -> Vec<String> {
        self.0.into_iter().collect()
    }
}

pub struct FeatureIds<'a> {
    index: &'a FeatureIndex,
    ids: Vec<FeatureId>,
    key: String,
}

impl<'a> FeatureIds<'a> {
    pub fn new(index: &'a FeatureIndex) -> Self {
        Self { index, ids: Vec::with_capacity(64), key: String::new() }
    }

    pub fn into_ids(mut self) -> Vec<FeatureId> {
        self.ids.sort_unstable();
        self.ids.dedup();
        self.ids
    }

    fn render(&mut self, name: FeatureName<'_>, separator: char, parts: Option<&[&str]>) -> KeyHash {
        self.key.clear();
        write_feature(&mut self.key, name, separator, parts);
        KeyHash::of(&self.key)
    }

    fn push(&mut self, hash: KeyHash) {
        self.ids.push(self.index.find(hash));
    }
}

impl FeatureSink for FeatureIds<'_> {
    fn emit(&mut self, name: FeatureName<'_>, separator: char, parts: Option<&[&str]>) {
        let hash = self.render(name, separator, parts);
        self.push(hash);
    }
}

pub fn collect_ids(index: &FeatureIndex, fill: impl FnOnce(&mut FeatureIds<'_>)) -> Vec<FeatureId> {
    let mut ids = FeatureIds::new(index);
    fill(&mut ids);
    ids.into_ids()
}

pub struct FeatureIdPair<'a> {
    first: FeatureIds<'a>,
    second: FeatureIds<'a>,
}

impl FeatureSink for FeatureIdPair<'_> {
    fn emit(&mut self, name: FeatureName<'_>, separator: char, parts: Option<&[&str]>) {
        let hash = self.first.render(name, separator, parts);
        self.first.push(hash);
        self.second.push(hash);
    }
}

pub fn collect_id_pair(
    first: &FeatureIndex,
    second: &FeatureIndex,
    fill: impl FnOnce(&mut FeatureIdPair<'_>),
) -> (Vec<FeatureId>, Vec<FeatureId>) {
    let mut pair = FeatureIdPair { first: FeatureIds::new(first), second: FeatureIds::new(second) };
    fill(&mut pair);
    (pair.first.into_ids(), pair.second.into_ids())
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CharSpan {
    pub start: Option<usize>,
    pub end: Option<usize>,
}

fn char_index(line: &str, byte: usize) -> Option<usize> {
    line.get(..byte).map(|prefix| prefix.chars().count())
}

fn original_char_span(line: &str, rewrites: &[Rewrite], source: Range<usize>) -> CharSpan {
    let original = original_range(rewrites, source);
    CharSpan {
        start: char_index(line, original.start),
        end: char_index(line, original.end),
    }
}

pub fn original_char_spans(
    line: &str,
    rewrites: &[Rewrite],
    tokens: &[NormalizedToken],
) -> Vec<CharSpan> {
    tokens
        .iter()
        .map(|normalized| original_char_span(line, rewrites, normalized.source_range.clone()))
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SpanProvenance {
    Exact { start: usize, end: usize },
    Discontinuous,
    Ambiguous,
}

impl fmt::Display for SpanProvenance {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exact { start, end } => write!(formatter, "c={start}..{end}"),
            Self::Discontinuous | Self::Ambiguous => formatter.write_str(ABSTAIN_PROVENANCE),
        }
    }
}

pub fn original_run_provenance(document: &NormalizedDocument, run: Range<usize>) -> SpanProvenance {
    let Some(tokens) = document.tokens.get(run) else {
        return SpanProvenance::Ambiguous;
    };
    let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else {
        return SpanProvenance::Ambiguous;
    };
    let source = first.source_range.start..last.source_range.end;
    let span = original_char_span(document.original_source(), &document.rewrites, source);
    match (span.start, span.end) {
        (Some(start), Some(end)) => SpanProvenance::Exact { start, end },
        _ => SpanProvenance::Ambiguous,
    }
}

pub fn reject_char_span(origins: Origins<'_>, run: Range<usize>) -> SpanProvenance {
    match origins.original_ranges_covered_by(run).as_slice() {
        [] => SpanProvenance::Ambiguous,
        [only] => original_run_provenance(origins.document(), only.clone()),
        _ => SpanProvenance::Discontinuous,
    }
}

pub fn original_char_offsets(
    line: &str,
    rewrites: &[Rewrite],
    tokens: &[NormalizedToken],
) -> Vec<Option<usize>> {
    original_char_spans(line, rewrites, tokens).into_iter().map(|span| span.start).collect()
}

pub fn offset_column(offset: Option<usize>) -> String {
    offset.map_or_else(|| NO_OFFSET.to_owned(), |offset| offset.to_string())
}

pub fn push_report_row(
    report: &mut String,
    tag: &str,
    line_number: usize,
    index: usize,
    columns: impl IntoIterator<Item = String>,
) {
    let mut fields = vec![tag.to_owned(), line_number.to_string(), index.to_string()];
    fields.extend(columns);
    report.push_str(&fields.join(REPORT_SEPARATOR));
    report.push('\n');
}
