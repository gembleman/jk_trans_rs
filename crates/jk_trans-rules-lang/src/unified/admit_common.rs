use super::admit::Admitted;
use super::hir::{CondDecl, File, Item, ListDecl, NameList, PatDecl};
use super::lower::{reject_item, reject_kind};
use jk_trans_rules_ir::reader::Phase;

const ALLOWED_ITEMS: &str = "use·mod·list·cond·pat";

pub(crate) enum CommonItem<'a> {
    Module(&'a NameList),
    List(&'a ListDecl),
    Cond(&'a CondDecl),
    Pat(&'a PatDecl),
}

pub(crate) fn admit_common(file: &File) -> Admitted<CommonItem<'_>> {
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for item in &file.items {
        match item {
            Item::Class(_) | Item::Map(_) | Item::Fork(_) => {
                reject_kind(item, Phase::Common.name(), ALLOWED_ITEMS, &mut errors)
            }
            Item::Module(decl) => items.push(CommonItem::Module(decl)),
            Item::List(decl) => items.push(CommonItem::List(decl)),
            Item::Cond(decl) => items.push(CommonItem::Cond(decl)),
            Item::Pat(decl) => items.push(CommonItem::Pat(decl)),
            Item::ChainBlock(_)
            | Item::RustStep(_)
            | Item::Extern(_)
            | Item::Fact(_)
            | Item::Scan(_)
            | Item::Shape(_)
            | Item::Rule(_)
            | Item::Guards(_)
            | Item::Table(_)
            | Item::TextTable(_) => reject_item(item, Phase::Common.name(), &mut errors),
        }
    }
    Admitted { items, errors }
}
