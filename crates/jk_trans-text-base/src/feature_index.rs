use std::borrow::Cow;
use std::hash::{BuildHasher, Hasher};

use foldhash::quality::FixedState;
use fst::raw::Fst;
use fst::{MapBuilder, Streamer};

const MISSING: u32 = u32::MAX;
const SORTED_UNIQUE_KEYS: &str = "feature keys must be a sorted unique list";
const IN_MEMORY_BUILD: &str = "building an in-memory FST does not fail";

const KEY_HASH_SEED: u64 = 0x6a6b_7472_616e_7301;
const KEYS_PER_BUCKET: usize = 8;
const MIN_BUCKETS: usize = 2;
const ORDINAL_BITS: u32 = 20;
const ORDINAL_MASK: u64 = (1 << ORDINAL_BITS) - 1;
const TAG_MASK: u64 = u64::MAX >> ORDINAL_BITS;
const MAX_KEYS: usize = 1 << ORDINAL_BITS;
const START_BYTES: usize = size_of::<u32>();
const ENTRY_BYTES: usize = size_of::<u64>();

type Bytes = Cow<'static, [u8]>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FeatureId(u32);

impl FeatureId {
    pub const MISSING: Self = Self(MISSING);

    pub fn index(self) -> usize {
        self.0 as usize
    }

    pub fn is_missing(self) -> bool {
        self.0 == MISSING
    }
}

#[derive(Clone, Copy)]
pub struct KeyHash(u64);

impl KeyHash {
    pub fn of(key: &str) -> Self {
        let mut hasher = FixedState::with_seed(KEY_HASH_SEED).build_hasher();
        hasher.write(key.as_bytes());
        Self(hasher.finish())
    }

    fn tag(self) -> u64 {
        self.0 & TAG_MASK
    }
}

fn bucket_count(keys: usize) -> usize {
    (keys / KEYS_PER_BUCKET).next_power_of_two().max(MIN_BUCKETS)
}

struct KeyBuckets {
    starts: Bytes,
    entries: Bytes,
    shift: u32,
}

impl KeyBuckets {
    fn from_parts(starts: Bytes, entries: Bytes, keys: usize) -> Option<Self> {
        let buckets = bucket_count(keys);
        let sized = keys <= MAX_KEYS
            && starts.len() == (buckets + 1) * START_BYTES
            && entries.len() == keys * ENTRY_BYTES;
        sized.then(|| Self { starts, entries, shift: u64::BITS - buckets.trailing_zeros() })
    }

    fn build(keys: &[&str]) -> Result<Self, String> {
        if keys.len() > MAX_KEYS {
            return Err(format!("{} feature keys exceed the model limit of {MAX_KEYS}", keys.len()));
        }
        let buckets = bucket_count(keys.len());
        let shift = u64::BITS - buckets.trailing_zeros();
        let mut placed: Vec<(usize, u64)> = keys
            .iter()
            .enumerate()
            .map(|(ordinal, key)| {
                let hash = KeyHash::of(key);
                ((hash.0 >> shift) as usize, hash.tag() << ORDINAL_BITS | ordinal as u64)
            })
            .collect();
        placed.sort_unstable();
        let shares_tag = |pair: &[(usize, u64)]| {
            pair[0].0 == pair[1].0 && pair[0].1 >> ORDINAL_BITS == pair[1].1 >> ORDINAL_BITS
        };
        if let Some(pair) = placed.windows(2).find(|pair| shares_tag(pair)) {
            let ordinal = |entry: u64| (entry & ORDINAL_MASK) as usize;
            let (first, second) = (keys[ordinal(pair[0].1)], keys[ordinal(pair[1].1)]);
            return Err(format!("feature keys {first} and {second} have colliding hashes"));
        }
        let mut ends = vec![0u32; buckets + 1];
        for &(bucket, _) in &placed {
            ends[bucket + 1] += 1;
        }
        for bucket in 1..ends.len() {
            ends[bucket] += ends[bucket - 1];
        }
        let starts = ends.iter().flat_map(|start| start.to_le_bytes()).collect();
        let entries = placed.iter().flat_map(|(_, entry)| entry.to_le_bytes()).collect();
        Ok(Self { starts: Cow::Owned(starts), entries: Cow::Owned(entries), shift })
    }

    fn start(&self, bucket: usize) -> usize {
        u32::from_le_bytes(self.starts.as_chunks::<START_BYTES>().0[bucket]) as usize
    }

    fn find(&self, hash: KeyHash) -> FeatureId {
        let bucket = (hash.0 >> self.shift) as usize;
        let held = &self.entries.as_chunks::<ENTRY_BYTES>().0[self.start(bucket)..self.start(bucket + 1)];
        let tag = hash.tag();
        held.iter()
            .map(|&entry| u64::from_le_bytes(entry))
            .find(|entry| entry >> ORDINAL_BITS == tag)
            .map_or(FeatureId::MISSING, |entry| FeatureId((entry & ORDINAL_MASK) as u32))
    }

    fn validate(&self) -> Option<()> {
        let buckets = self.starts.len() / START_BYTES - 1;
        let ordered = (0..buckets).all(|bucket| self.start(bucket) <= self.start(bucket + 1));
        let spans = self.start(0) == 0 && self.start(buckets) == self.entries.len() / ENTRY_BYTES;
        (ordered && spans).then_some(())
    }
}

pub(crate) struct IndexParts<'a> {
    pub(crate) count: usize,
    pub(crate) fst: &'a [u8],
    pub(crate) starts: &'a [u8],
    pub(crate) entries: &'a [u8],
}

pub struct FeatureIndex {
    fst: Fst<Bytes>,
    buckets: KeyBuckets,
    count: usize,
}

impl FeatureIndex {
    pub fn build(keys: &[&str]) -> Result<Self, String> {
        let buckets = KeyBuckets::build(keys)?;
        let mut builder = MapBuilder::memory();
        for (ordinal, key) in keys.iter().enumerate() {
            builder.insert(key.as_bytes(), ordinal as u64).expect(SORTED_UNIQUE_KEYS);
        }
        let bytes = builder.into_inner().expect(IN_MEMORY_BUILD);
        let fst = Fst::new(Cow::Owned(bytes)).expect(IN_MEMORY_BUILD);
        Ok(Self { fst, buckets, count: keys.len() })
    }

    pub(crate) fn from_parts(parts: IndexParts<'static>) -> Option<Self> {
        let IndexParts { count, fst, starts, entries } = parts;
        let buckets = KeyBuckets::from_parts(Cow::Borrowed(starts), Cow::Borrowed(entries), count)?;
        let fst = Fst::new(Cow::Borrowed(fst)).ok()?;
        (fst.len() == count).then_some(Self { fst, buckets, count })
    }

    pub(crate) fn validate(&self) -> Option<()> {
        self.fst.verify().ok()?;
        self.buckets.validate()?;
        let mut found = true;
        self.visit_keys(|ordinal, key| {
            found &= self.get(key).is_some_and(|id| id.index() == ordinal);
        })?;
        found.then_some(())
    }

    pub(crate) fn parts(&self) -> IndexParts<'_> {
        IndexParts {
            count: self.count,
            fst: self.fst.as_bytes(),
            starts: &self.buckets.starts,
            entries: &self.buckets.entries,
        }
    }

    pub(crate) fn visit_keys(&self, mut visit: impl FnMut(usize, &str)) -> Option<()> {
        let mut stream = self.fst.stream();
        let mut ordinal = 0;
        while let Some((key, value)) = stream.next() {
            if value.value() != ordinal as u64 {
                return None;
            }
            visit(ordinal, std::str::from_utf8(key).ok()?);
            ordinal += 1;
        }
        Some(())
    }

    pub fn find(&self, hash: KeyHash) -> FeatureId {
        self.buckets.find(hash)
    }

    pub fn get(&self, key: &str) -> Option<FeatureId> {
        let id = self.find(KeyHash::of(key));
        (!id.is_missing()).then_some(id)
    }
}
