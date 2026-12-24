use super::admit::Admitted;
use super::hir::{ExternDecl, File, Item, RuleDecl};
use super::lower::reject_item;

pub(crate) enum RewriteItem<'a> {
    Module,
    RustStep,
    Rule { rule: &'a RuleDecl, before: usize },
    Extern(&'a ExternDecl),
}

pub(crate) fn admit_rewrite(file: &File, end_line: usize) -> Admitted<RewriteItem<'_>> {
    let phase = file.header.phase.name();
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for (index, item) in file.items.iter().enumerate() {
        let before = file.items.get(index + 1).map_or(end_line, Item::line);
        match item {
            Item::Module(_) => items.push(RewriteItem::Module),
            Item::RustStep(_) => items.push(RewriteItem::RustStep),
            Item::Rule(rule) => items.push(RewriteItem::Rule { rule, before }),
            Item::Extern(decl) => items.push(RewriteItem::Extern(decl)),
            Item::ChainBlock(_)
            | Item::List(_)
            | Item::Class(_)
            | Item::Cond(_)
            | Item::Pat(_)
            | Item::Map(_)
            | Item::Fork(_)
            | Item::Fact(_)
            | Item::Scan(_)
            | Item::Shape(_)
            | Item::Guards(_)
            | Item::Table(_)
            | Item::TextTable(_) => reject_item(item, phase, &mut errors),
        }
    }
    Admitted { items, errors }
}
