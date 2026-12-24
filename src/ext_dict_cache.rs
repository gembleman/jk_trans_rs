use crate::baked_cache::{BakedCache, Digest, DigestBuilder, FormatDigest};
use crate::dictionary::Dictionary;
use crate::runtime_env;
use jk_trans_dict_build::{LAYER_BUILDER_HASH, key_folding_input};
use std::fs::File;
use std::io::{self, Read};

const FORMAT_TAG: &str = "jk_trans ext dict gap layer cache v5";
const CACHE_DIRECTORY: &str = "jk_trans_gap_layers";
const BUILTIN_ABSENT: u8 = 0;
const BUILTIN_EMBEDDED: u8 = 1;
const BUILTIN_REBAKED: u8 = 2;

#[derive(Clone, Copy)]
pub(crate) enum BuiltinParent {
    Absent,
    Embedded(Digest),
    Rebaked(&'static [u8]),
}

fn write_key_folding_table(digest: &mut DigestBuilder) {
    let (name, text) = key_folding_input();
    digest.write_framed(name.as_bytes());
    digest.write_framed(text);
}

fn cache_key<R: Read>(
    files: impl ExactSizeIterator<Item = io::Result<R>>,
    parent: BuiltinParent,
) -> io::Result<Digest> {
    let mut digest = DigestBuilder::for_format(FORMAT_TAG);
    match parent {
        BuiltinParent::Absent => digest.write(&[BUILTIN_ABSENT]),
        BuiltinParent::Embedded(content) => {
            digest.write(&[BUILTIN_EMBEDDED]);
            digest.write(&content);
        }
        BuiltinParent::Rebaked(base) => {
            digest.write(&[BUILTIN_REBAKED]);
            digest.write_framed(base);
        }
    }
    digest.write_length(files.len());
    for file in files {
        digest.write_stream(&mut file?)?;
    }
    digest.write_framed(LAYER_BUILDER_HASH.as_bytes());
    write_key_folding_table(&mut digest);
    Ok(digest.finish())
}

fn parent_is_layered(dictionary: &Dictionary) -> bool {
    dictionary.has_overlay_words() || dictionary.has_gap()
}

pub(crate) struct ExtDictCache {
    cache: BakedCache,
    baked: &'static [u8],
}

impl ExtDictCache {
    pub(crate) fn find(paths: &[String], parent: BuiltinParent) -> Option<Self> {
        if !runtime_env::ext_cache_enabled() {
            return None;
        }
        let key = cache_key(paths.iter().map(File::open), parent).ok()?;
        let cache = BakedCache::new(CACHE_DIRECTORY, &key);
        let baked = cache.read()?;
        Some(Self { cache, baked })
    }

    pub(crate) fn applies_to(dictionary: &Dictionary) -> bool {
        runtime_env::ext_cache_enabled() && !parent_is_layered(dictionary)
    }

    pub(crate) fn restore(&self, dictionary: &mut Dictionary) -> bool {
        if dictionary.attach_gap_from_baked(self.baked).is_err() {
            return false;
        }
        self.cache.mark_used();
        true
    }

    pub(crate) fn store(files: &[Vec<u8>], parent: BuiltinParent, dictionary: &Dictionary) {
        let Ok(key) = cache_key(files.iter().map(|file| Ok(file.as_slice())), parent) else {
            return;
        };
        if let Some(baked) = dictionary.gap_to_baked() {
            BakedCache::new(CACHE_DIRECTORY, &key).store(&baked);
        }
    }
}
