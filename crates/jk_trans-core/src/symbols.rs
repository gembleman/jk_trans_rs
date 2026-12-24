use crate::fast_hash::HashMap;
use crate::rules_data::baked_rules_data;
use crate::symbol_table;
use crate::transfer::rules_loaded;

const NONE_INDEX: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SymbolId(u32);

impl SymbolId {
    pub const NONE: SymbolId = SymbolId(NONE_INDEX);

    pub fn is_none(self) -> bool {
        self == Self::NONE
    }

    pub const fn raw(self) -> u32 {
        self.0
    }

    pub const fn from_raw(raw: u32) -> SymbolId {
        SymbolId(raw)
    }
}

#[derive(Clone)]
pub struct LoadedSymbols {
    first: u32,
    texts: Vec<&'static str>,
    ids: HashMap<&'static str, u32>,
}

impl LoadedSymbols {
    pub fn after_compiled(texts: Vec<&'static str>) -> LoadedSymbols {
        let first = baked_rules_data().symbol_texts.len() as u32;
        let ids = texts.iter().enumerate().map(|(offset, text)| (*text, first + offset as u32)).collect();
        LoadedSymbols { first, texts, ids }
    }

    #[inline(never)]
    fn id_of(&self, text: &str) -> SymbolId {
        self.ids.get(text).map_or(SymbolId::NONE, |&id| SymbolId(id))
    }

    pub fn index_of(&self, word: &str) -> Option<u32> {
        compiled_symbol_of(word).or_else(|| self.ids.get(word).copied())
    }

    pub fn symbol_of(&self, word: &str) -> SymbolId {
        self.index_of(word).map_or(SymbolId::NONE, SymbolId::from_raw)
    }

    pub(crate) fn text_of(&self, id: SymbolId) -> &'static str {
        match id.0.checked_sub(self.first) {
            Some(offset) => self.texts.get(offset as usize).copied().unwrap_or(""),
            None => compiled_symbol_text(id),
        }
    }
}

pub fn compiled_symbol_of(text: &str) -> Option<u32> {
    let data = baked_rules_data();
    symbol_table::find(data.symbol_texts, data.symbol_slots, text).map(|index| index as u32)
}

#[track_caller]
pub fn symbol_of(text: &str) -> SymbolId {
    match compiled_symbol_of(text) {
        Some(index) => SymbolId(index),
        None => rules_loaded::loaded_symbols().map_or(SymbolId::NONE, |loaded| loaded.id_of(text)),
    }
}

pub fn compiled_symbol_text(id: SymbolId) -> &'static str {
    baked_rules_data().symbol_texts.get(id.0 as usize).copied().unwrap_or("")
}

#[track_caller]
pub fn symbol_text(id: SymbolId) -> &'static str {
    match baked_rules_data().symbol_texts.get(id.0 as usize) {
        Some(&text) => text,
        None => rules_loaded::loaded_symbols().map_or("", |loaded| loaded.text_of(id)),
    }
}

pub struct SymbolSet {
    sorted: Box<[SymbolId]>,
}

impl SymbolSet {
    pub fn of_words(words: &[&str]) -> Option<SymbolSet> {
        let mut sorted: Vec<SymbolId> = words.iter().map(|word| symbol_of(word)).collect();
        if sorted.iter().any(|id| id.is_none()) {
            return None;
        }
        sorted.sort_unstable();
        sorted.dedup();
        Some(SymbolSet { sorted: sorted.into_boxed_slice() })
    }

    pub fn contains(&self, id: SymbolId) -> bool {
        !id.is_none() && self.sorted.binary_search(&id).is_ok()
    }
}
