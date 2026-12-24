use super::phrase_trie::PhraseTrie;
use super::{CompactEntry, WordEntry};

#[derive(Clone, Debug, Default)]
pub(super) struct KoreanArena {
    pub(super) bytes: String,
    stale_bytes: usize,
}

impl KoreanArena {
    pub(super) fn push(&mut self, korean: &str) -> (u32, u32) {
        let offset = u32::try_from(self.bytes.len()).expect("dictionary Korean arena is too large");
        let length =
            u32::try_from(korean.len()).expect("dictionary Korean translation is too long");
        self.bytes.push_str(korean);
        (offset, length)
    }

    #[inline]
    pub(super) fn get<'a>(&'a self, entry: &CompactEntry) -> &'a str {
        let start = entry.korean_offset as usize;
        let end = start + entry.korean_length as usize;
        &self.bytes[start..end]
    }

    pub(super) fn mark_stale(&mut self, bytes: usize) {
        self.stale_bytes = self.stale_bytes.saturating_add(bytes);
    }

    pub(super) fn compact(&mut self, word_entries: &mut [WordEntry], phrases: &mut PhraseTrie) {
        if self.stale_bytes == 0 {
            return;
        }
        let old = std::mem::take(&mut self.bytes);
        let live_length = word_entries
            .iter()
            .map(|word_entry| word_entry.entry.korean_length as usize)
            .chain(phrases.nodes.iter().filter_map(|node| {
                node.terminal
                    .as_ref()
                    .map(|entry| entry.korean_length as usize)
            }))
            .try_fold(0_usize, usize::checked_add)
            .expect("dictionary Korean arena is too large");
        let mut compacted = String::with_capacity(live_length);
        for word_entry in word_entries {
            Self::copy_entry(&old, &mut compacted, &mut word_entry.entry);
        }
        for node in &mut phrases.nodes {
            if let Some(entry) = &mut node.terminal {
                Self::copy_entry(&old, &mut compacted, entry);
            }
        }
        self.bytes = compacted;
        self.stale_bytes = 0;
    }

    fn copy_entry(old: &str, compacted: &mut String, entry: &mut CompactEntry) {
        let start = entry.korean_offset as usize;
        let end = start + entry.korean_length as usize;
        let offset = u32::try_from(compacted.len()).expect("dictionary Korean arena is too large");
        compacted.push_str(&old[start..end]);
        entry.korean_offset = offset;
    }

    pub(super) fn shrink_to_fit(&mut self) {
        self.bytes.shrink_to_fit();
    }
}
