use super::error::UnifiedError;
use super::hir::{ClassDecl, File, ForkDecl, Item, ListDecl, MapDecl};
use jk_trans_rules_ir::reader::Reader;

pub(crate) enum DeclarationItem<'a> {
    List(&'a ListDecl),
    Class(&'a ClassDecl),
    Map(&'a MapDecl),
    Fork(&'a ForkDecl),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileLevel {
    Root,
    Module,
}

#[derive(Clone, Copy)]
pub(crate) struct Admission {
    modules: bool,
    maps: bool,
}

impl Admission {
    pub(crate) fn of(reader: Reader, level: FileLevel) -> Self {
        Admission { modules: level == FileLevel::Root, maps: reader == Reader::Maps }
    }
}

fn reject(item: &Item) -> UnifiedError {
    let message = format!("a declaration file uses only mod·list·class·map·fork ({})", <&str>::from(item));
    UnifiedError::at(item.head(), message)
}

fn maps_only(item: &Item) -> UnifiedError {
    UnifiedError::at(item.head(), "map·fork are used only in the maps file")
}

pub(crate) fn admit_declarations<'a>(
    file: &'a File,
    admission: Admission,
) -> Result<Vec<DeclarationItem<'a>>, UnifiedError> {
    let mut items = Vec::new();
    for item in &file.items {
        match item {
            Item::List(decl) => items.push(DeclarationItem::List(decl)),
            Item::Class(decl) => items.push(DeclarationItem::Class(decl)),
            Item::Map(decl) if admission.maps => items.push(DeclarationItem::Map(decl)),
            Item::Fork(decl) if admission.maps => items.push(DeclarationItem::Fork(decl)),
            Item::Map(_) | Item::Fork(_) => return Err(maps_only(item)),
            Item::Module(decl) if admission.modules && !decl.is_stable() => {}
            Item::Module(_) => return Err(reject(item)),
            Item::ChainBlock(_)
            | Item::RustStep(_)
            | Item::Cond(_)
            | Item::Pat(_)
            | Item::Extern(_)
            | Item::Fact(_)
            | Item::Scan(_)
            | Item::Shape(_)
            | Item::Rule(_)
            | Item::Guards(_)
            | Item::Table(_)
            | Item::TextTable(_) => return Err(reject(item)),
        }
    }
    Ok(items)
}
