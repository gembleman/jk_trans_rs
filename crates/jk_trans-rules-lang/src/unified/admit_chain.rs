use super::error::{UnifiedError, not_lowered};
use super::hir::{ChainBlockDecl, File, Item};
use super::lower::reject_item;
use jk_trans_rules_ir::reader::{FileRole, Phase};

const NO_CHILD_MESSAGE: &str = "a chain stage has no sub-files";

pub(crate) fn admit_chain(
    role: FileRole,
    file: &File,
) -> Result<Vec<&ChainBlockDecl>, Vec<UnifiedError>> {
    match role {
        FileRole::Root => {}
        FileRole::Child => return Err(vec![not_lowered(file.header.head, NO_CHILD_MESSAGE)]),
    }
    let mut admitted = Vec::new();
    let mut errors = Vec::new();
    for item in &file.items {
        match item {
            Item::ChainBlock(block) => admitted.push(block),
            Item::Module(_)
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
            | Item::Table(_)
            | Item::TextTable(_) => reject_item(item, Phase::Chain.name(), &mut errors),
        }
    }
    if errors.is_empty() {
        Ok(admitted)
    } else {
        Err(errors)
    }
}
