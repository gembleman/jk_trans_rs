use super::admit::Admitted;
use super::hir::{File, Item, NameList, TableDecl};
use super::lower::reject_item;
use jk_trans_rules_ir::reader::Phase;

pub(crate) enum GenerateItem<'a> {
    Table(&'a TableDecl),
    Module(&'a NameList),
}

pub(crate) fn admit_generate(file: &File) -> Admitted<GenerateItem<'_>> {
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for item in &file.items {
        match item {
            Item::Table(table) => items.push(GenerateItem::Table(table)),
            Item::Module(decl) => items.push(GenerateItem::Module(decl)),
            Item::ChainBlock(_)
            | Item::RustStep(_)
            | Item::List(_)
            | Item::Class(_)
            | Item::Cond(_)
            | Item::Pat(_)
            | Item::Map(_)
            | Item::Fork(_)
            | Item::Fact(_)
            | Item::Scan(_)
            | Item::Shape(_)
            | Item::Extern(_)
            | Item::Rule(_)
            | Item::Guards(_)
            | Item::TextTable(_) => reject_item(item, Phase::Generate.name(), &mut errors),
        }
    }
    Admitted { items, errors }
}
