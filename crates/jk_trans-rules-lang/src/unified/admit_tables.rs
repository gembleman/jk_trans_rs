use super::admit::Admitted;
use super::hir::{ExternDecl, File, Item, NameList, ShapeDecl, TableDecl};
use super::lower::reject_item;
use jk_trans_rules_ir::reader::Phase;

pub(crate) enum TablesItem<'a> {
    Shape(&'a ShapeDecl),
    Table(&'a TableDecl),
    Module(&'a NameList),
    Extern(&'a ExternDecl),
}

pub(crate) fn admit_tables(file: &File) -> Admitted<TablesItem<'_>> {
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for item in &file.items {
        match item {
            Item::Shape(shape) => items.push(TablesItem::Shape(shape)),
            Item::Table(table) => items.push(TablesItem::Table(table)),
            Item::Module(decl) => items.push(TablesItem::Module(decl)),
            Item::Extern(decl) => items.push(TablesItem::Extern(decl)),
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
            | Item::Rule(_)
            | Item::Guards(_)
            | Item::TextTable(_) => reject_item(item, Phase::Tables.name(), &mut errors),
        }
    }
    Admitted { items, errors }
}
