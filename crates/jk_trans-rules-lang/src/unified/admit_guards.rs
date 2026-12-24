use super::admit::Admitted;
use super::error::UnifiedError;
use super::hir::{File, GuardsDecl, Item};

pub(crate) enum GuardItem<'a> {
    Guards(&'a GuardsDecl),
    Module,
}

fn reject(item: &Item, errors: &mut Vec<UnifiedError>) {
    let message = format!("{}: the guards phase (nominal) uses only guards·mod", <&str>::from(item));
    errors.push(UnifiedError::at(item.head(), message));
}

pub(crate) fn admit_guards<'a>(file: &'a File) -> Admitted<GuardItem<'a>> {
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for item in &file.items {
        match item {
            Item::Guards(decl) => items.push(GuardItem::Guards(decl)),
            Item::Module(decl) if !decl.is_stable() => items.push(GuardItem::Module),
            Item::Module(_)
            | Item::ChainBlock(_)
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
            | Item::Table(_)
            | Item::TextTable(_) => reject(item, &mut errors),
        }
    }
    Admitted { items, errors }
}
