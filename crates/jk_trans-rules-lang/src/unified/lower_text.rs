use super::admit::Admitted;
use super::admit_text::{TextItem, admit_text};
use super::error::UnifiedError;
use super::file_entries::reject_stable_module;
use super::hir::{CondDecl, File, TextTableDecl};

pub enum TextEntry {
    Table(TextTableDecl),
    Cond(CondDecl),
}

impl TextEntry {
    pub fn line(&self) -> usize {
        match self {
            TextEntry::Table(table) => table.line,
            TextEntry::Cond(cond) => cond.line,
        }
    }
}

pub fn lower_text_file(file: &File) -> std::result::Result<Vec<TextEntry>, Vec<UnifiedError>> {
    let Admitted { items, mut errors } = admit_text(file);
    let mut entries = Vec::new();
    for item in items {
        match item {
            TextItem::TextTable(table) => entries.push(TextEntry::Table(table.clone())),
            TextItem::Cond(cond) => entries.push(TextEntry::Cond(cond.clone())),
            TextItem::Module(decl) => errors.extend(reject_stable_module(decl).err()),
        }
    }
    if errors.is_empty() { Ok(entries) } else { Err(errors) }
}
