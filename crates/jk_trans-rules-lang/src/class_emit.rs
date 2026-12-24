use std::collections::BTreeMap;
use std::fmt::Write;

use jk_trans_rules_ir::class_ir::{CLASS_WORDS, ClassProgram, ClassTable, ForkProgram, MapProgram};
use jk_trans_text::symbol_table::{self, GLOSS_SEPARATOR};

use crate::rust_text::RustSplit;
use crate::unified::names::is_declaration_name;

pub(crate) const MAX_CLASSES: usize = CLASS_WORDS * CLASS_WORD_BITS;
const CLASS_WORD_BITS: usize = 128;
const PRESENT_WORD_BITS: usize = 64;

pub fn register_words(classes: &ClassProgram, maps: &MapProgram, register: &mut dyn FnMut(&str)) {
    for word in classes.words() {
        register(word);
    }
    for map in &maps.maps {
        for (key, _) in &map.entries {
            register(key);
        }
    }
}

pub fn variant_name(class: &str) -> String {
    class
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| format!("{}{}", first.to_ascii_uppercase(), chars.as_str()))
        })
        .collect()
}

pub(crate) fn is_class_name(name: &str) -> bool {
    let lowercase_first = name.starts_with(|c: char| c.is_ascii_lowercase());
    lowercase_first && is_declaration_name(name) && !name.bytes().any(|b| b.is_ascii_uppercase())
}

fn symbol_index(texts: &[&str], word: &str) -> Option<u32> {
    texts.binary_search(&word).ok().map(|at| at as u32)
}

pub fn class_table_source(table: &ClassTable) -> RustSplit {
    let mut skeleton = String::new();
    skeleton.push_str("#[derive(Clone, Copy, Debug, Eq, PartialEq)]\npub enum SemClass {\n");
    for name in &table.names {
        let _ = writeln!(skeleton, "    {},", variant_name(name));
    }
    skeleton.push_str("}\n\nimpl SemClass {\n    pub fn from_name(name: &str) -> Option<Self> {\n        Some(match name {\n");
    for name in &table.names {
        let _ = writeln!(skeleton, "            {name:?} => Self::{},", variant_name(name));
    }
    skeleton.push_str("            _ => return None,\n        })\n    }\n}\n\n");
    let by_index: Vec<String> = table.names.iter().map(|name| format!("SemClass::{}", variant_name(name))).collect();
    skeleton.push_str("impl SemClass {\n    pub fn from_index(index: u32) -> Option<Self> {\n        CLASS_BY_INDEX.get(index as usize).copied()\n    }\n}\n\n");
    let _ = writeln!(skeleton, "static CLASS_BY_INDEX: [SemClass; {}] = [{}];", table.names.len(), by_index.join(", "));
    let _ = writeln!(skeleton, "pub(crate) static CLASS_NAMES: [&str; {}] = {:?};", table.names.len(), table.names);
    let mut data = String::new();
    let _ = writeln!(data, "pub(crate) static CLASS_PRESENT: [u64; {}] = {:?};", table.present.len(), table.present);
    let _ = writeln!(data, "pub(crate) static CLASS_SYMBOLS: [u32; {}] = {:?};", table.symbols.len(), table.symbols);
    let _ = writeln!(
        data,
        "pub(crate) static CLASS_SENSE_MASK: [u128; jk_trans_rules_ir::class_ir::CLASS_WORDS] = {:?};",
        table.sense_mask
    );
    let _ = writeln!(
        data,
        "pub(crate) static CLASS_BITS: [[u128; jk_trans_rules_ir::class_ir::CLASS_WORDS]; {}] = {:?};",
        table.bits.len(),
        table.bits
    );
    RustSplit { skeleton, data }
}

fn gloss_head(text: &str) -> Option<&str> {
    let has_tail = symbol_table::untagged_of(text).len() != text.len();
    let cut = text.find(GLOSS_SEPARATOR).filter(|&index| index > 0)?;
    (!has_tail).then(|| &text[..cut])
}

fn inherit_from_parent(
    rows: &mut BTreeMap<u32, [u128; CLASS_WORDS]>,
    texts: &[&str],
    index_of: &dyn Fn(&str) -> Option<u32>,
    sense_mask: &[u128; CLASS_WORDS],
    parent_of: fn(&str) -> Option<&str>,
) {
    let inherited: Vec<(u32, [u128; CLASS_WORDS])> = texts
        .iter()
        .enumerate()
        .filter_map(|(id, text)| {
            let base = index_of(parent_of(text)?)?;
            let mut bits = *rows.get(&base)?;
            for (word, sense) in bits.iter_mut().zip(sense_mask) {
                *word &= !sense;
            }
            Some((id as u32, bits))
        })
        .collect();
    for (id, bits) in inherited {
        let row = rows.entry(id).or_default();
        for (word, extra) in row.iter_mut().zip(bits) {
            *word |= extra;
        }
    }
}

fn inherit_untagged_classes(
    rows: &mut BTreeMap<u32, [u128; CLASS_WORDS]>,
    texts: &[&str],
    index_of: &dyn Fn(&str) -> Option<u32>,
    sense_mask: &[u128; CLASS_WORDS],
) {
    inherit_from_parent(rows, texts, index_of, sense_mask, gloss_head);
    inherit_from_parent(rows, texts, index_of, sense_mask, symbol_table::sense_tag_base);
}

pub fn compile_classes(program: &ClassProgram, texts: &[&str]) -> ClassTable {
    compile_classes_by(program, texts, &|word: &str| symbol_index(texts, word))
}

pub fn compile_classes_by(
    program: &ClassProgram,
    texts: &[&str],
    index_of: &dyn Fn(&str) -> Option<u32>,
) -> ClassTable {
    let mut rows: BTreeMap<u32, [u128; CLASS_WORDS]> = BTreeMap::new();
    for (class, def) in program.classes.iter().enumerate() {
        for member in &def.members {
            let id = index_of(member.as_str()).expect("every class word is registered as a symbol");
            rows.entry(id).or_default()[class / CLASS_WORD_BITS] |= 1u128 << (class % CLASS_WORD_BITS);
        }
    }
    let mut sense_mask = [0u128; CLASS_WORDS];
    for (class, _) in program.classes.iter().enumerate().filter(|(_, def)| def.sense) {
        sense_mask[class / CLASS_WORD_BITS] |= 1u128 << (class % CLASS_WORD_BITS);
    }
    inherit_untagged_classes(&mut rows, texts, index_of, &sense_mask);
    let mut present = vec![0u64; texts.len().div_ceil(PRESENT_WORD_BITS)];
    for id in rows.keys() {
        present[*id as usize / PRESENT_WORD_BITS] |= 1u64 << (*id as usize % PRESENT_WORD_BITS);
    }
    ClassTable {
        names: program.classes.iter().map(|class| class.name.clone()).collect(),
        symbols: rows.keys().copied().collect(),
        bits: rows.values().copied().collect(),
        present,
        sense_mask,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct MapTable {
    pub name: String,
    pub keys: Vec<u32>,
    pub values: Vec<String>,
}

impl MapTable {
    pub fn get<'a>(&'a self, texts: &[&str], word: &str) -> Option<&'a str> {
        let id = symbol_index(texts, word)?;
        let at = self.keys.binary_search(&id).ok()?;
        Some(self.values[at].as_str())
    }
}

pub fn compile_maps(program: &MapProgram, texts: &[&str]) -> Vec<MapTable> {
    let mut tables = Vec::new();
    for map in &program.maps {
        let mut rows: BTreeMap<u32, &str> = BTreeMap::new();
        for (key, value) in &map.entries {
            let id = symbol_index(texts, key).expect("every map key is registered as a symbol");
            rows.insert(id, value.as_str());
        }
        tables.push(MapTable {
            name: map.name.clone(),
            keys: rows.keys().copied().collect(),
            values: rows.values().map(|value| value.to_string()).collect(),
        });
    }
    tables
}

pub fn maps_rust_source(tables: &[MapTable]) -> RustSplit {
    let mut data = String::from("pub(crate) static MAP_BODIES: &[(&str, &[u32], &[&str])] = &[\n");
    for table in tables {
        let _ = writeln!(data, "    ({:?}, &{:?}, &{:?}),", table.name, table.keys, table.values);
    }
    data.push_str("];\n");
    let mut skeleton = String::new();
    for (index, table) in tables.iter().enumerate() {
        let _ = writeln!(skeleton, "pub static {}: MapRef = MapRef({index});", table.name.to_ascii_uppercase());
    }
    RustSplit { skeleton, data }
}

fn optional_source(value: &Option<String>) -> String {
    match value {
        Some(text) => format!("Some({text:?})"),
        None => "None".to_string(),
    }
}

pub fn forks_rust_source(program: &ForkProgram) -> String {
    let mut out = String::from("pub(crate) static FORK_SOURCES: &[jk_trans_rules_ir::class_ir::ForkSource] = &[\n");
    for fork in &program.forks {
        let _ = writeln!(
            out,
            "    jk_trans_rules_ir::class_ir::ForkSource {{ id: {:?}, trigger: {:?}, after: {:?}, alt: {:?}, exempt_ops: {}, before: {}, negates: {} }},",
            fork.name,
            fork.trigger,
            fork.after,
            fork.alt,
            optional_source(&fork.exempt_ops),
            optional_source(&fork.before),
            optional_source(&fork.negates)
        );
    }
    out.push_str("];\n");
    out
}
