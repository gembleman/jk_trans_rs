use std::sync::LazyLock;

use jk_trans_rules_ir::rewrite_ir::CompareMode;

use jk_trans_text::data_source::embedded_text;
use jk_trans_text::table_schema;

pub use table_schema::UNIDIC_HEAD_INVENTORY;

pub const POS_KIND: &str = "pos";
pub const CONJUGATION_TYPE_KIND: &str = "ctype";
pub const CONJUGATION_FORM_KIND: &str = "cform";
pub const DICTIONARY_SOURCE: &str = "dict";

pub const GODAN_PAIR_MAP: &str = "godan_pair";
pub const KANA_CONJ_TYPE_MAP: &str = "kana_conj_type";
pub const HEAD_MAPS: [(&str, &str); 2] = [(CONJUGATION_TYPE_KIND, "ja_head_ctype"), (POS_KIND, "ja_head_pos")];

const SEGMENT_SEPARATOR: char = '-';

pub type KeySet = std::collections::BTreeSet<String>;

fn head_key(row: &table_schema::Row<'_>) -> String {
    format!("{} {}", row.cell(0), row.cell(1))
}

pub fn head_key_set(rows: &[table_schema::Row<'_>]) -> KeySet {
    rows.iter().map(head_key).collect()
}

pub struct HeadInventory {
    pub keys: KeySet,
}

static SHARED: LazyLock<Result<HeadInventory, String>> = LazyLock::new(HeadInventory::load);

fn starts_at_segment(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|rest| {
        rest.is_empty() || prefix.ends_with(SEGMENT_SEPARATOR) || rest.starts_with(SEGMENT_SEPARATOR)
    })
}

impl HeadInventory {
    pub fn shared() -> Result<&'static Self, String> {
        SHARED.as_ref().map_err(Clone::clone)
    }

    pub fn load() -> Result<Self, String> {
        let rows = UNIDIC_HEAD_INVENTORY.rows(embedded_text(UNIDIC_HEAD_INVENTORY.file))?;
        let form_rows = table_schema::JA_FORM.rows(embedded_text(table_schema::JA_FORM.file))?;
        if let Some(row) = form_rows.iter().find(|row| row.cell(2) != DICTIONARY_SOURCE) {
            return Err(row.cell_error(2, "source must be dict"));
        }
        Ok(Self { keys: head_key_set(&rows) })
    }

    pub fn has(&self, kind: &str, value: &str) -> bool {
        self.keys.contains(&format!("{kind} {value}"))
    }

    pub fn matches(&self, kind: &str, text: &str, mode: CompareMode) -> bool {
        let mut values = self.values(kind);
        match mode {
            CompareMode::Exact => values.any(|value| value == text),
            CompareMode::Suffix => values.any(|value| value.ends_with(text)),
            CompareMode::Equal | CompareMode::Prefix => values.any(|value| starts_at_segment(value, text)),
        }
    }

    fn values<'k>(&'k self, kind: &'k str) -> impl Iterator<Item = &'k str> {
        self.keys.iter().filter_map(move |key| key.strip_prefix(kind)?.strip_prefix(' '))
    }
}

pub fn unlisted_message(kind: &str, value: &str) -> String {
    format!("value is not in {}: {kind} `{value}`", UNIDIC_HEAD_INVENTORY.file)
}

#[derive(Clone, Copy, Default)]
pub struct MapHeads {
    pub key: Option<&'static str>,
    pub value: Option<&'static str>,
}

pub fn map_heads(name: &str) -> MapHeads {
    let listed = HEAD_MAPS.iter().find(|(_, map)| *map == name).map(|(kind, _)| *kind);
    match name {
        GODAN_PAIR_MAP => MapHeads { key: Some(CONJUGATION_TYPE_KIND), value: Some(CONJUGATION_TYPE_KIND) },
        KANA_CONJ_TYPE_MAP => MapHeads { key: None, value: Some(CONJUGATION_TYPE_KIND) },
        _ => MapHeads { key: listed, value: None },
    }
}

pub fn check_listed(kind: Option<&str>, value: &str) -> Result<(), String> {
    match kind {
        Some(kind) if !HeadInventory::shared()?.has(kind, value) => Err(unlisted_message(kind, value)),
        _ => Ok(()),
    }
}
