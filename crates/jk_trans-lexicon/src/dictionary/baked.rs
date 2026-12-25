use super::hit_counts::HitStore;
use super::hit_report::{OverwrittenKind, OverwrittenRow};
use super::phrase_trie::{PhraseTrie, PinnedPhraseKind, PinnedPhraseTrie};
use super::word_index::WordSpanFilter;
use super::arena::KoreanArena;
use super::{
    CollocationByParticle, CollocationValue, CollocationVoice, Dictionary, SortedStrMap,
    SortedStrSet, StrList, VoicePhrases, WordIndex,
};
use crate::dictionary_baked::{self, BakedLayer};
use crate::fast_hash::HashMap;
use jk_trans_rules_ir::lexicon_rules::CollocCondSet;

const OVERWRITTEN_PHRASE: u8 = 0;
const OVERWRITTEN_WORD: u8 = 1;

#[allow(dead_code)]
struct BakedWriter(Vec<u8>);

#[allow(dead_code)]
impl BakedWriter {
    fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    fn u32(&mut self, value: u32) {
        let mut value = value;
        while value >= 0x80 {
            self.0.push((value & 0x7f) as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }

    fn len(&mut self, value: usize) {
        self.u32(u32::try_from(value).expect("baked dictionary section is too large"));
    }

    fn str(&mut self, value: &str) {
        self.len(value.len());
        self.0.extend_from_slice(value.as_bytes());
    }

    fn str_list(&mut self, list: &StrList) {
        self.str(&list.arena);
        self.len(list.ends.len());
        for end in &list.ends {
            self.u32(*end);
        }
    }

    fn overwritten_row(&mut self, row: &OverwrittenRow) {
        self.u32(row.order);
        self.str(&row.japanese);
        self.str(&row.korean);
        match row.kind {
            OverwrittenKind::Phrase => self.u8(OVERWRITTEN_PHRASE),
            OverwrittenKind::Word(prefix) => {
                self.u8(OVERWRITTEN_WORD);
                self.u32(prefix);
            }
        }
    }

    fn list<T>(&mut self, items: &[T], mut write: impl FnMut(&mut Self, &T)) {
        self.len(items.len());
        for item in items {
            write(self, item);
        }
    }

    fn boxed_strs(&mut self, values: &[Box<str>]) {
        self.list(values, |writer, value| writer.str(value));
    }

    fn map_in_key_order<K: Ord, V>(
        &mut self,
        map: &HashMap<K, V>,
        mut write: impl FnMut(&mut Self, &K, &V),
    ) {
        let mut entries: Vec<_> = map.iter().collect();
        entries.sort_unstable_by(|left, right| left.0.cmp(right.0));
        self.len(entries.len());
        for (key, value) in entries {
            write(self, key, value);
        }
    }

    fn collocations(&mut self, collocations: &HashMap<Box<str>, CollocationByParticle>) {
        self.map_in_key_order(collocations, |writer, noun, by_particle| {
            writer.str(noun);
            writer.map_in_key_order(by_particle, |writer, particle, by_verb| {
                writer.str(particle);
                writer.map_in_key_order(by_verb, |writer, verb, rows| {
                    writer.str(verb);
                    writer.list(rows, Self::collocation_value);
                });
            });
        });
    }

    fn collocation_value(&mut self, value: &CollocationValue) {
        self.u8(value.cond.bits());
        self.str(&value.phrase);
        self.u8(value.flags);
        for voice in CollocationVoice::ALL {
            if let Some(phrase) = value.voice_phrases.get(voice) {
                self.u8(1);
                self.str(phrase);
            } else {
                self.u8(0);
            }
        }
        self.u32(value.source);
    }
}

struct BakedReader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> BakedReader<'a> {
    fn bytes(&mut self, length: usize) -> Option<&'a [u8]> {
        let end = self.position.checked_add(length)?;
        let slice = self.data.get(self.position..end)?;
        self.position = end;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    fn u32(&mut self) -> Option<u32> {
        let mut value = 0_u32;
        for shift in [0, 7, 14, 21, 28] {
            let byte = self.u8()?;
            value |= u32::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    fn count(&mut self) -> Option<usize> {
        let count = self.u32()? as usize;
        (count <= self.data.len() - self.position).then_some(count)
    }

    fn str(&mut self) -> Option<&'a str> {
        let length = self.u32()? as usize;
        std::str::from_utf8(self.bytes(length)?).ok()
    }

    fn string(&mut self) -> Option<String> {
        self.str().map(str::to_owned)
    }

    fn str_list(&mut self) -> Option<StrList> {
        Some(StrList { arena: self.string()?, ends: self.vec(Self::u32)? })
    }

    fn overwritten_row(&mut self, prefix_count: usize) -> Option<OverwrittenRow> {
        let order = self.u32()?;
        let japanese = self.str()?;
        let korean = self.str()?;
        let kind = match self.u8()? {
            OVERWRITTEN_PHRASE => OverwrittenKind::Phrase,
            OVERWRITTEN_WORD => {
                let prefix = self.u32()?;
                if prefix as usize > prefix_count {
                    return None;
                }
                OverwrittenKind::Word(prefix)
            }
            _ => return None,
        };
        Some(OverwrittenRow::of(order, japanese, kind, korean))
    }

    fn vec<T>(&mut self, mut read: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.count()?;
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            items.push(read(self)?);
        }
        Some(items)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidBakedLayer;

impl Dictionary {
    #[allow(dead_code)]
    pub fn to_baked(&self) -> Vec<u8> {
        assert!(self.base.is_empty(), "only a dictionary without a base layer can be baked");
        let trie = dictionary_baked::encode_trie(&self.phrases.nodes);
        let mut parts: [Vec<u8>; dictionary_baked::SECTION_COUNT] = Default::default();
        parts[dictionary_baked::KEY_ARENA] = self.words.arena.as_bytes().to_vec();
        parts[dictionary_baked::KEYS] = dictionary_baked::encode_keys(&self.words.keys);
        parts[dictionary_baked::BUCKETS] =
            dictionary_baked::encode_buckets(&self.words.baked_buckets());
        parts[dictionary_baked::WORD_ENTRIES] =
            dictionary_baked::encode_word_entries(&self.word_entries);
        parts[dictionary_baked::KOREAN_ARENA] = self.korean_arena.bytes.as_bytes().to_vec();
        parts[dictionary_baked::TRIE_STARTS] = trie.starts;
        parts[dictionary_baked::TRIE_EDGES] = trie.edges;
        parts[dictionary_baked::TRIE_TERMINALS] = trie.terminals;
        parts[dictionary_baked::PHRASE_ENTRIES] = trie.entries;
        parts[dictionary_baked::SMALL_TABLES] = self.small_tables_to_baked();
        parts[dictionary_baked::WORD_PREFIX_LENGTHS] = dictionary_baked::encode_word_prefix_lengths(
            self.word_span_filter
                .prefix_lengths
                .iter()
                .map(|(&prefix, &lengths)| (prefix, lengths)),
        );
        parts[dictionary_baked::TRIE_ROOT] = dictionary_baked::encode_trie_root(&self.phrases.nodes);
        parts[dictionary_baked::LONG_KEY_STARTS] = dictionary_baked::encode_long_key_starts(
            self.word_span_filter.long_key_starts.iter().copied(),
        );
        dictionary_baked::assemble(&parts)
    }

    #[allow(dead_code)]
    fn small_tables_to_baked(&self) -> Vec<u8> {
        let mut writer = BakedWriter(Vec::new());
        writer.boxed_strs(&self.prefixes);
        writer.boxed_strs(&self.place_phrases);
        writer.boxed_strs(&self.person_phrases);
        writer.u32(self.next_order);
        writer.len(self.longest_key_chars);
        writer.str_list(&self.sino_verbal_nouns.items);
        writer.str_list(&self.teki_bases.keys.items);
        writer.str_list(&self.teki_bases.values);
        writer.str_list(&self.teki_open_hanja.items);
        writer.str_list(&self.teki_hangul.items);
        writer.collocations(&self.collocations);
        writer.map_in_key_order(&self.adverbial_forms, |writer, order, form| {
            writer.u32(*order);
            writer.str(form);
        });
        writer.list(&self.overwritten_rows, BakedWriter::overwritten_row);
        writer.0
    }

    pub fn gap_to_baked(&self) -> Option<Vec<u8>> {
        self.gap.as_deref().map(Self::to_baked)
    }

    pub fn attach_gap_from_baked(&mut self, data: &'static [u8]) -> Result<(), InvalidBakedLayer> {
        let gap = Self::from_baked(data).ok_or(InvalidBakedLayer)?;
        self.gap = Some(Box::new(gap));
        Ok(())
    }

    pub fn from_baked(data: &'static [u8]) -> Option<Self> {
        let parts = dictionary_baked::split(data)?;
        let base = BakedLayer::parse(&parts)?;
        let mut reader = BakedReader {
            data: parts[dictionary_baked::SMALL_TABLES],
            position: 0,
        };
        let prefixes = reader.vec(|reader| reader.str().map(Box::from))?;
        let place_phrases = reader.vec(|reader| reader.str().map(Box::from))?;
        let person_phrases: Vec<Box<str>> = reader.vec(|reader| reader.str().map(Box::from))?;
        let mut pinned_phrases = PinnedPhraseTrie::default();
        for phrase in &person_phrases {
            pinned_phrases.insert(phrase, PinnedPhraseKind::Person);
        }
        let next_order = reader.u32()?;
        let longest_key_chars = usize::try_from(reader.u32()?).ok()?;
        let sino_verbal_nouns = SortedStrSet { items: reader.str_list()? };
        let teki_bases = SortedStrMap {
            keys: SortedStrSet { items: reader.str_list()? },
            values: reader.str_list()?,
        };
        if teki_bases.keys.items.ends.len() != teki_bases.values.ends.len() {
            return None;
        }
        let teki_open_hanja = SortedStrSet { items: reader.str_list()? };
        let teki_hangul = SortedStrSet { items: reader.str_list()? };
        let noun_count = reader.count()?;
        let mut collocations = HashMap::with_capacity_and_hasher(noun_count, Default::default());
        for _ in 0..noun_count {
            let noun: Box<str> = reader.str()?.into();
            let particle_count = reader.count()?;
            let mut by_particle =
                HashMap::with_capacity_and_hasher(particle_count, Default::default());
            for _ in 0..particle_count {
                let particle: Box<str> = reader.str()?.into();
                let verb_count = reader.count()?;
                let mut by_verb = HashMap::with_capacity_and_hasher(verb_count, Default::default());
                for _ in 0..verb_count {
                    let verb: Box<str> = reader.str()?.into();
                    let row_count = reader.count()?;
                    let mut rows = Vec::with_capacity(row_count);
                    for _ in 0..row_count {
                        let cond = CollocCondSet::from_bits(reader.u8()?);
                        let phrase = reader.str()?;
                        let flags = reader.u8()?;
                        let mut voice_phrases = VoicePhrases::default();
                        for voice in CollocationVoice::ALL {
                            match reader.u8()? {
                                0 => {}
                                1 => voice_phrases.set(voice, reader.str()?),
                                _ => return None,
                            }
                        }
                        let source = reader.u32()?;
                        rows.push(CollocationValue::new(
                            phrase, cond, flags, voice_phrases, source,
                        ));
                    }
                    by_verb.insert(verb, rows);
                }
                by_particle.insert(particle, by_verb);
            }
            collocations.insert(noun, by_particle);
        }
        let adverbial_forms: HashMap<u32, Box<str>> = reader
            .vec(|reader| Some((reader.u32()?, Box::<str>::from(reader.str()?))))?
            .into_iter()
            .collect();
        let overwritten_rows = reader.vec(|reader| reader.overwritten_row(prefixes.len()))?;
        if reader.position != reader.data.len() {
            return None;
        }
        let mut dictionary = Self {
            base,
            shadowed_words: 0,
            shadowed_phrases: 0,
            words: WordIndex::default(),
            word_span_filter: WordSpanFilter::default(),
            word_entries: Vec::new(),
            korean_arena: KoreanArena::default(),
            prefixes,
            phrases: PhraseTrie::new(),
            place_phrases,
            person_phrases,
            pinned_phrases,
            next_order,
            longest_key_chars,
            hit_store: HitStore::default(),
            overwritten_rows,
            row_origins: None,
            declared_ops: HashMap::default(),
            adverbial_forms,
            sino_verbal_nouns,
            teki_bases,
            teki_open_hanja,
            teki_hangul,
            collocations,
            document_names: None,
            proper_nouns: None,
            gap: None,
        };
        dictionary.rebuild_kana_names();
        Some(dictionary)
    }
}
