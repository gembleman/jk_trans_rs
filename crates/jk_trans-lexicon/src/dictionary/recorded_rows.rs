use std::fmt;

use super::hit_counts::{KeyLayer, RowUse};
use super::word_index::WordIndex;
use super::{
    CompactEntry, Dictionary, DictSide, EntryLayer, EntryRef, LayeredEntry, NAME_WORD_POS,
    NO_WORD_ENTRY, PERSON_NAME_WORD_POS, PHRASE_POS, PosPrefixId, PrefixedEntry, RowHandle,
    WordEntry,
};

const WILDCARD_POS_LABEL: &str = "*";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RowLayer {
    Main,
    Overlay,
    Gap,
}

impl RowLayer {
    pub(super) fn of(layer: EntryLayer, in_gap: bool) -> Self {
        match (in_gap, layer) {
            (true, _) => Self::Gap,
            (false, EntryLayer::Base) => Self::Main,
            (false, EntryLayer::Overlay) => Self::Overlay,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Overlay => "overlay",
            Self::Gap => "gap",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TracedWordRow<'a> {
    pub entry: EntryRef<'a>,
    pub pos: &'a str,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SurfaceRow {
    pub layer: RowLayer,
    pub pos: String,
}

impl fmt::Display for SurfaceRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}@{}", self.pos, self.layer.label())
    }
}

impl Dictionary {
    pub(super) fn overlay_chain(
        &self,
        japanese: &str,
        hash: u32,
    ) -> impl Iterator<Item = &WordEntry> + '_ {
        let head = self
            .words
            .find_hashed(japanese, hash)
            .map(|index| self.words.head(index))
            .filter(|&head| head != NO_WORD_ENTRY);
        std::iter::successors(head.map(|head| &self.word_entries[head as usize]), |previous| {
            (previous.next != NO_WORD_ENTRY).then(|| &self.word_entries[previous.next as usize])
        })
    }

    fn best_in_chain(
        &self,
        chain: impl Iterator<Item = (PosPrefixId, CompactEntry)>,
        layer: EntryLayer,
        pos: &str,
    ) -> Option<PrefixedEntry> {
        let mut best: Option<PrefixedEntry> = None;
        for (prefix_id, entry) in chain {
            let prefix = self.prefix(prefix_id);
            if pos.starts_with(prefix) && best.is_none_or(|(length, _)| prefix.len() > length) {
                best = Some((prefix.len(), LayeredEntry { layer, entry }));
            }
        }
        best
    }

    fn best_word_entry(&self, japanese: &str, pos: &str) -> Option<LayeredEntry> {
        self.best_word_entry_with_prefix(japanese, pos).map(|(_, found)| found)
    }

    fn best_word_entry_with_prefix(&self, japanese: &str, pos: &str) -> Option<PrefixedEntry> {
        let hash = WordIndex::hash(japanese);
        let overlay_chain = self.overlay_chain(japanese, hash);
        let overlay = self.best_in_chain(
            overlay_chain.map(|found| (found.prefix, found.entry)),
            EntryLayer::Overlay,
            pos,
        );
        let base_chain = self.base.chain(japanese, hash);
        let base = self.best_in_chain(
            base_chain.map(|found| (found.prefix, found.entry)),
            EntryLayer::Base,
            pos,
        );
        match (overlay, base) {
            (Some(overlay), Some(base)) if base.0 > overlay.0 => Some(base),
            (Some(overlay), _) => Some(overlay),
            (None, base) => base,
        }
    }

    fn exact_pos_word_entry(&self, japanese: &str, prefix: PosPrefixId) -> Option<LayeredEntry> {
        let hash = WordIndex::hash(japanese);
        let overlay = self.overlay_chain(japanese, hash).find(|found| found.prefix == prefix);
        if let Some(found) = overlay {
            return Some(LayeredEntry { layer: EntryLayer::Overlay, entry: found.entry });
        }
        let base = self.base.chain(japanese, hash).find(|found| found.prefix == prefix)?;
        Some(LayeredEntry { layer: EntryLayer::Base, entry: base.entry })
    }

    pub(super) fn phrase_entry(&self, surface: &str) -> Option<LayeredEntry> {
        self.phrases
            .get(surface)
            .map(|entry| LayeredEntry { layer: EntryLayer::Overlay, entry: *entry })
            .or_else(|| {
                self.base
                    .phrase(surface)
                    .map(|entry| LayeredEntry { layer: EntryLayer::Base, entry })
            })
    }

    fn entry_ref(&self, found: LayeredEntry) -> EntryRef<'_> {
        let entry = found.entry;
        let korean = match found.layer {
            EntryLayer::Base => self.base.korean(&entry),
            EntryLayer::Overlay => self.korean_arena.get(&entry),
        };
        EntryRef {
            korean,
            kind: entry.kind,
            conj: entry.conj,
            spaced: entry.flags.is_spaced(),
            adverbial: self.adverbial_form(&entry),
            shape: entry.shape,
            ko: entry.ko,
            phrase: false,
            order: entry.order,
            row: Some(RowHandle::new(DictSide::Main, found.layer, false, entry)),
        }
    }

    fn adverbial_form(&self, entry: &CompactEntry) -> Option<&str> {
        if !entry.flags.has_adverbial() {
            return None;
        }
        self.adverbial_forms.get(&entry.order).map(|form| &**form)
    }

    fn hit_entry_ref(&self, found: LayeredEntry) -> EntryRef<'_> {
        self.hit_store.record(found.entry.order, RowUse::Hit);
        self.entry_ref(found)
    }

    pub fn resolve(&self, row: RowHandle) -> EntryRef<'_> {
        let found = LayeredEntry { layer: row.entry_layer(), entry: row.entry };
        let entry = match row.side() {
            DictSide::Main => self.entry_ref(found),
            DictSide::Gap => self
                .gap
                .as_deref()
                .expect("a gap row handle is produced only by a dictionary with a gap")
                .entry_ref(found)
                .in_gap(),
        };
        if row.is_phrase() { entry.as_phrase() } else { entry }
    }

    fn probe_row(&self, found: LayeredEntry) {
        self.hit_store.record(found.entry.order, RowUse::Probe);
    }

    pub fn hit_form(&self, japanese: &str, pos: &str, korean: &str) -> Option<EntryRef<'_>> {
        self.form_entry(japanese, pos, korean).map(|found| self.hit_entry_ref(found))
    }

    pub fn probe_form(&self, japanese: &str, pos: &str, korean: &str) -> bool {
        self.form_entry(japanese, pos, korean).inspect(|&found| self.probe_row(found)).is_some()
    }

    fn form_entry(&self, japanese: &str, pos: &str, korean: &str) -> Option<LayeredEntry> {
        let hash = WordIndex::hash(japanese);
        let overlay = self
            .overlay_chain(japanese, hash)
            .map(|found| (found.prefix, found.entry, EntryLayer::Overlay));
        let base = self
            .base
            .chain(japanese, hash)
            .map(|found| (found.prefix, found.entry, EntryLayer::Base));
        overlay
            .chain(base)
            .filter(|&(prefix, _, _)| pos.starts_with(self.prefix(prefix)))
            .map(|(_, entry, layer)| LayeredEntry { layer, entry })
            .find(|&found| self.entry_ref(found).korean == korean)
    }

    pub(super) fn hit_word(&self, japanese: &str, pos: &str) -> Option<EntryRef<'_>> {
        self.best_word_entry(japanese, pos).map(|found| self.hit_entry_ref(found))
    }

    pub(super) fn hit_typed_word(&self, japanese: &str, pos: &str) -> Option<EntryRef<'_>> {
        self.best_word_entry_with_prefix(japanese, pos)
            .filter(|&(prefix_length, _)| prefix_length > 0)
            .map(|(_, found)| self.hit_entry_ref(found))
    }

    pub(super) fn hit_by_strength<'dict, 'key, const KEYS: usize>(
        &'dict self,
        keys: [&'key str; KEYS],
        pos: &'key str,
        lead_pos: &'key str,
    ) -> impl Iterator<Item = EntryRef<'dict>> {
        let mut found = [None; KEYS];
        for at in 0..KEYS {
            found[at] = match keys[..at].iter().position(|&earlier| earlier == keys[at]) {
                Some(same) => found[same],
                None => self.best_word_entry_with_prefix(keys[at], pos),
            };
        }
        let leads = move |&(prefix_length, _): &PrefixedEntry| {
            prefix_length > 0 && prefix_length >= lead_pos.len() && pos.starts_with(lead_pos)
        };
        let leading = found.into_iter().flatten().filter(leads);
        let following = found.into_iter().flatten().filter(move |entry| !leads(entry));
        leading.chain(following).map(|(_, entry)| self.hit_entry_ref(entry))
    }

    pub(super) fn hit_phrase(&self, surface: &str) -> Option<EntryRef<'_>> {
        self.phrase_entry(surface)
            .map(|found| self.hit_entry_ref(found).as_phrase())
    }

    pub(super) fn hit_exact_pos_row(&self, japanese: &str, pos_prefix: &str) -> bool {
        let hash = WordIndex::hash(japanese);
        let overlay_order = self
            .overlay_chain(japanese, hash)
            .find(|word_entry| self.prefix(word_entry.prefix) == pos_prefix)
            .map(|word_entry| word_entry.entry.order);
        overlay_order
            .or_else(|| {
                self.base
                    .chain(japanese, hash)
                    .find(|word_entry| self.prefix(word_entry.prefix) == pos_prefix)
                    .map(|word_entry| word_entry.entry.order)
            })
            .inspect(|&order| self.hit_store.record(order, RowUse::Hit))
            .is_some()
    }

    pub(super) fn hit_phrase_preference(&self, surface: &str, pos: &str) -> bool {
        let Some(phrase) = self.phrase_entry(surface) else {
            return false;
        };
        match self.best_word_entry(surface, pos) {
            Some(found) if phrase.entry.order < found.entry.order => {
                self.hit_store.record(found.entry.order, RowUse::Hit);
                false
            }
            _ => {
                self.hit_store.record(phrase.entry.order, RowUse::Hit);
                true
            }
        }
    }

    pub(super) fn probe_phrase_row(&self, surface: &str) -> bool {
        let found = self.phrase_entry(surface);
        found.inspect(|&row| self.probe_row(row)).is_some()
    }

    pub(super) fn trace_phrase_row(&self, surface: &str) -> Option<EntryRef<'_>> {
        self.phrase_entry(surface).map(|found| self.entry_ref(found).as_phrase())
    }

    pub(super) fn trace_word_row(&self, surface: &str, pos: &str) -> Option<TracedWordRow<'_>> {
        let (_, found) = self.best_word_entry_with_prefix(surface, pos)?;
        Some(TracedWordRow { entry: self.entry_ref(found), pos: self.row_pos_label(surface, found) })
    }

    fn row_pos_label(&self, surface: &str, found: LayeredEntry) -> &str {
        let hash = WordIndex::hash(surface);
        let prefix = match found.layer {
            EntryLayer::Overlay => self
                .overlay_chain(surface, hash)
                .find(|word_entry| word_entry.entry.order == found.entry.order)
                .map(|word_entry| word_entry.prefix),
            EntryLayer::Base => self
                .base
                .chain(surface, hash)
                .find(|word_entry| word_entry.entry.order == found.entry.order)
                .map(|word_entry| word_entry.prefix),
        };
        match prefix.map(|prefix_id| self.prefix(prefix_id)) {
            Some(label) if !label.is_empty() => label,
            _ => WILDCARD_POS_LABEL,
        }
    }

    pub(super) fn trace_phrase_preferred(&self, surface: &str, pos: &str) -> bool {
        let Some(phrase) = self.phrase_entry(surface) else {
            return false;
        };
        !self
            .best_word_entry(surface, pos)
            .is_some_and(|word| phrase.entry.order < word.entry.order)
    }

    pub(super) fn trace_word_key(&self, japanese: &str) -> bool {
        let hash = WordIndex::hash(japanese);
        self.words.find_hashed(japanese, hash).is_some()
            || self.base.find_key(japanese, hash).is_some()
    }

    pub(super) fn trace_rows_of_surface(&self, surface: &str) -> Vec<SurfaceRow> {
        let mut rows = self.trace_layer_rows(surface, false);
        if let Some(gap) = self.gap.as_deref() {
            rows.extend(gap.trace_layer_rows(surface, true));
        }
        rows
    }

    fn trace_layer_rows(&self, surface: &str, in_gap: bool) -> Vec<SurfaceRow> {
        let hash = WordIndex::hash(surface);
        let row = |layer: EntryLayer, pos: &str| SurfaceRow {
            layer: RowLayer::of(layer, in_gap),
            pos: (if pos.is_empty() { WILDCARD_POS_LABEL } else { pos }).to_owned(),
        };
        let overlay = self
            .overlay_chain(surface, hash)
            .map(|found| row(EntryLayer::Overlay, self.prefix(found.prefix)));
        let base = self
            .base
            .chain(surface, hash)
            .map(|found| row(EntryLayer::Base, self.prefix(found.prefix)));
        let phrase = self.phrase_entry(surface).map(|found| row(found.layer, PHRASE_POS));
        overlay.chain(base).chain(phrase).collect()
    }

    pub(super) fn probe_person_name(&self, japanese: &str, pos: &str) -> bool {
        let tagged_word = self
            .best_word_entry_with_prefix(japanese, pos)
            .filter(|&(prefix_length, _)| prefix_length >= PERSON_NAME_WORD_POS.len());
        match tagged_word {
            Some((_, found)) => {
                self.probe_row(found);
                true
            }
            None => self.probe_phrase_row(japanese),
        }
    }

    pub(super) fn probe_word_key(&self, japanese: &str) -> bool {
        let hash = WordIndex::hash(japanese);
        if let Some(index) = self.words.find_hashed(japanese, hash) {
            self.hit_store.record_key_probe(KeyLayer::Overlay, index);
            return true;
        }
        let Some(index) = self.base.find_key(japanese, hash) else {
            return false;
        };
        self.hit_store.record_key_probe(KeyLayer::Base, index);
        true
    }

    pub(super) fn probe_name_key_unreached(&self, surface: &str, head_pos: &str) -> bool {
        let hash = WordIndex::hash(surface);
        let rows = self
            .overlay_chain(surface, hash)
            .map(|found| (found.prefix, found.entry.order))
            .chain(self.base.chain(surface, hash).map(|found| (found.prefix, found.entry.order)));
        let mut has_row = false;
        for (prefix_id, order) in rows {
            self.hit_store.record(order, RowUse::Probe);
            let prefix = self.prefix(prefix_id);
            if !prefix.starts_with(NAME_WORD_POS) || head_pos.starts_with(prefix) {
                return false;
            }
            has_row = true;
        }
        has_row && !self.probe_phrase_row(surface)
    }

    pub(super) fn overlay_word_rows(&self) -> impl Iterator<Item = (&str, &WordEntry)> + '_ {
        self.words.key_strs().zip(&self.words.keys).flat_map(|(key, word_key)| {
            self.overlay_chain(key, word_key.hash).map(move |found| (key, found))
        })
    }

    pub(super) fn load_time_exact_pos_gloss(
        &self,
        japanese: &str,
        prefix: PosPrefixId,
    ) -> Option<(&str, bool)> {
        let entry = self.entry_ref(self.exact_pos_word_entry(japanese, prefix)?);
        Some((entry.korean, entry.spaced))
    }

    pub(super) fn load_time_phrase_gloss(&self, surface: &str) -> Option<(&str, bool)> {
        let entry = self.entry_ref(self.phrase_entry(surface)?);
        Some((entry.korean, entry.spaced))
    }

    pub(super) fn load_time_phrase_order(&self, surface: &str) -> Option<u32> {
        self.phrase_entry(surface).map(|found| found.entry.order)
    }
}
