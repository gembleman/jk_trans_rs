use crate::rules_data::baked_rules_data;
use crate::symbols::{SymbolId, symbol_of, symbol_text};

pub struct MapRef(usize);

impl MapRef {
    pub fn get(&self, word: &str) -> Option<&'static str> {
        self.get_sym(symbol_of(word))
    }

    pub fn get_sym(&self, id: SymbolId) -> Option<&'static str> {
        if id.is_none() {
            return None;
        }
        let (_, keys, values) = baked_rules_data().maps[self.0];
        let at = keys.binary_search(&id.raw()).ok()?;
        Some(values[at])
    }

    pub fn entries(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let (_, keys, values) = baked_rules_data().maps[self.0];
        keys.iter().zip(values).map(|(&key, &value)| (symbol_text(SymbolId::from_raw(key)), value))
    }
}

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../generated/skeleton/maps.rs"));
