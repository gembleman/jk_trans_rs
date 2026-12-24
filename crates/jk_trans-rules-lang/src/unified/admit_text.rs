use super::admit::Admitted;
use super::error::UnifiedError;
use super::hir::{CondDecl, File, Item, NameList, TextTableDecl};

pub(crate) enum TextItem<'a> {
    TextTable(&'a TextTableDecl),
    Cond(&'a CondDecl),
    Module(&'a NameList),
}

pub(crate) fn admit_text(file: &File) -> Admitted<TextItem<'_>> {
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for item in &file.items {
        match item {
            Item::TextTable(table) => items.push(TextItem::TextTable(table)),
            Item::Cond(cond) => items.push(TextItem::Cond(cond)),
            Item::Module(decl) => items.push(TextItem::Module(decl)),
            Item::ChainBlock(_)
            | Item::RustStep(_)
            | Item::List(_)
            | Item::Class(_)
            | Item::Pat(_)
            | Item::Map(_)
            | Item::Fork(_)
            | Item::Fact(_)
            | Item::Scan(_)
            | Item::Shape(_)
            | Item::Extern(_)
            | Item::Rule(_)
            | Item::Guards(_)
            | Item::Table(_) => errors.push(UnifiedError::at(
                item.head(),
                format!("the text stage uses only mod·table·cond: {}", <&str>::from(item)),
            )),
        }
    }
    Admitted { items, errors }
}
