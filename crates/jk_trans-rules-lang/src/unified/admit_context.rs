use super::admit::Admitted;
use super::error::UnifiedError;
use super::hir::{ExternDecl, FactDecl, File, Item, ScanDecl};

pub(crate) enum ContextItem<'a> {
    Extern(&'a ExternDecl),
    Fact(&'a FactDecl),
    Scan(&'a ScanDecl),
    Module,
}

fn reject(item: &Item, errors: &mut Vec<UnifiedError>) {
    let message = format!("{}: the context phase uses only extern·fact·scan·mod", <&str>::from(item));
    errors.push(UnifiedError::at(item.head(), message));
}

pub(crate) fn admit_context<'a>(file: &'a File) -> Admitted<ContextItem<'a>> {
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for item in &file.items {
        match item {
            Item::Extern(decl) => items.push(ContextItem::Extern(decl)),
            Item::Fact(decl) => items.push(ContextItem::Fact(decl)),
            Item::Scan(decl) => items.push(ContextItem::Scan(decl)),
            Item::Module(decl) => {
                if decl.is_stable() {
                    reject(item, &mut errors);
                } else {
                    items.push(ContextItem::Module);
                }
            }
            Item::ChainBlock(_)
            | Item::RustStep(_)
            | Item::List(_)
            | Item::Class(_)
            | Item::Cond(_)
            | Item::Pat(_)
            | Item::Map(_)
            | Item::Fork(_)
            | Item::Shape(_)
            | Item::Rule(_)
            | Item::Guards(_)
            | Item::Table(_)
            | Item::TextTable(_) => reject(item, &mut errors),
        }
    }
    Admitted { items, errors }
}
