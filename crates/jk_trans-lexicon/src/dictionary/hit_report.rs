use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::hit_counts::KeyLayer;
use super::word_index::WordIndex;
use super::{
    CollocationSourceId, CollocationTable, CollocationValue, Dictionary, EntryLayer, PHRASE_POS,
    PosPrefixId,
};

const HEADER: &str = "order\tdict\tja\tprefix\tkorean\thits\tprobes\tkey_probes\tstatus\n";
const GAP_LABEL: &str = "gap";
const COLLOCATION_LABEL: &str = "collocation";
const KEY_LIST_SEPARATOR: &str = ",";
const KEY_PART_SEPARATOR: &str = "|";

#[derive(Clone, Copy, Debug)]
pub(super) enum OverwrittenKind {
    Word(PosPrefixId),
    Phrase,
}

#[derive(Clone, Debug)]
pub(super) struct OverwrittenRow {
    pub(super) order: u32,
    pub(super) japanese: Box<str>,
    pub(super) kind: OverwrittenKind,
    pub(super) korean: Box<str>,
}

impl OverwrittenRow {
    pub(super) fn of(order: u32, japanese: &str, kind: OverwrittenKind, korean: &str) -> Self {
        Self { order, japanese: japanese.into(), kind, korean: korean.into() }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RowStatus {
    Effective,
    Shadowed,
}

impl RowStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Effective => "effective",
            Self::Shadowed => "shadowed",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReportDict {
    Main,
    Gap,
}

impl ReportDict {
    fn label(self, layer: EntryLayer) -> &'static str {
        match self {
            Self::Main => layer.label(),
            Self::Gap => GAP_LABEL,
        }
    }
}

struct ReportRow<'a> {
    order: u32,
    dict: &'static str,
    japanese: &'a str,
    prefix: &'a str,
    korean: &'a str,
    hits: u64,
    probes: u64,
    key_probes: u64,
    status: RowStatus,
}

impl ReportRow<'_> {
    fn write_to(&self, text: &mut String) {
        let status = self.status.label();
        writeln!(
            text,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{status}",
            self.order,
            self.dict,
            self.japanese,
            self.prefix,
            self.korean,
            self.hits,
            self.probes,
            self.key_probes,
        )
        .expect("writing to a String cannot fail");
    }
}

struct CollocationSourceRow<'a> {
    phrase: &'a str,
    table: CollocationTable,
    nouns: BTreeSet<&'a str>,
    particles: BTreeSet<&'a str>,
    verbs: BTreeSet<&'a str>,
}

impl<'a> CollocationSourceRow<'a> {
    fn of(value: &'a CollocationValue) -> Self {
        Self {
            phrase: &value.phrase,
            table: value.table(),
            nouns: BTreeSet::new(),
            particles: BTreeSet::new(),
            verbs: BTreeSet::new(),
        }
    }

    fn japanese(&self) -> String {
        let join = |keys: &BTreeSet<&str>| {
            keys.iter().copied().collect::<Vec<_>>().join(KEY_LIST_SEPARATOR)
        };
        [join(&self.nouns), join(&self.particles), join(&self.verbs)].join(KEY_PART_SEPARATOR)
    }
}

impl Dictionary {
    pub fn hit_report(&self) -> String {
        let mut text = String::from(HEADER);
        self.write_row_report(ReportDict::Main, &mut text);
        if let Some(gap) = self.gap.as_deref() {
            gap.write_row_report(ReportDict::Gap, &mut text);
        }
        self.write_collocation_report(&mut text);
        text
    }

    fn write_row_report(&self, scope: ReportDict, text: &mut String) {
        for row in self.entry_rows() {
            let key_probes =
                if row.prefix == PHRASE_POS { 0 } else { self.word_key_probes(&row.japanese) };
            ReportRow {
                order: row.order,
                dict: scope.label(row.layer),
                japanese: &row.japanese,
                prefix: row.prefix,
                korean: row.korean,
                hits: self.hit_store.hits(row.order),
                probes: self.hit_store.probes(row.order),
                key_probes,
                status: RowStatus::Effective,
            }
            .write_to(text);
        }
        for row in &self.overwritten_rows {
            ReportRow {
                order: row.order,
                dict: scope.label(EntryLayer::Overlay),
                japanese: &row.japanese,
                prefix: self.overwritten_prefix(row.kind),
                korean: &row.korean,
                hits: self.hit_store.hits(row.order),
                probes: self.hit_store.probes(row.order),
                key_probes: 0,
                status: RowStatus::Shadowed,
            }
            .write_to(text);
        }
    }

    fn overwritten_prefix(&self, kind: OverwrittenKind) -> &str {
        match kind {
            OverwrittenKind::Word(prefix) => self.prefix(prefix),
            OverwrittenKind::Phrase => PHRASE_POS,
        }
    }

    fn word_key_probes(&self, japanese: &str) -> u64 {
        let hash = WordIndex::hash(japanese);
        let overlay = self.words.find_hashed(japanese, hash);
        let base = self.base.find_key(japanese, hash);
        let overlay_probes =
            overlay.map_or(0, |index| self.hit_store.key_probes(KeyLayer::Overlay, index));
        let base_probes = base.map_or(0, |index| self.hit_store.key_probes(KeyLayer::Base, index));
        overlay_probes + base_probes
    }

    fn write_collocation_report(&self, text: &mut String) {
        let mut sources: BTreeMap<CollocationSourceId, CollocationSourceRow<'_>> = BTreeMap::new();
        for (noun, by_particle) in &self.collocations {
            for (particle, by_verb) in by_particle {
                for (verb, values) in by_verb {
                    for value in values {
                        let row = sources
                            .entry(value.source)
                            .or_insert_with(|| CollocationSourceRow::of(value));
                        row.nouns.insert(&**noun);
                        row.particles.insert(&**particle);
                        row.verbs.insert(&**verb);
                    }
                }
            }
        }
        for (source, row) in &sources {
            ReportRow {
                order: *source,
                dict: COLLOCATION_LABEL,
                japanese: &row.japanese(),
                prefix: row.table.label(),
                korean: row.phrase,
                hits: self.hit_store.collocation_hits(*source),
                probes: 0,
                key_probes: 0,
                status: RowStatus::Effective,
            }
            .write_to(text);
        }
    }
}
