use crate::cst::{FileItem, ModKind, ModuleFile, Modules, SourceId};
use crate::syntax::SyntaxError;
use crate::unified::RewriteRuleInput;

pub struct SourceNames<'a> {
    entries: Vec<(SourceId, &'a str)>,
}

impl<'a> SourceNames<'a> {
    pub fn file_name(&self, file: SourceId) -> &'a str {
        self.entries.iter().find(|(id, _)| *id == file).expect("source not in this walk").1
    }

    pub fn position(&self, error: &SyntaxError) -> (usize, usize) {
        let file = self.entries.iter().position(|(_, name)| *name == error.file).unwrap_or(usize::MAX);
        (file, error.line)
    }
}

pub enum WalkItem<'a> {
    File(&'a FileItem),
    Rule(&'a RewriteRuleInput),
}

pub struct Walk<'a> {
    pub names: SourceNames<'a>,
    pub items: Vec<WalkItem<'a>>,
}

pub struct WalkError<'a> {
    pub partial: Walk<'a>,
    pub error: SyntaxError,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Placement {
    Root,
    Child,
}

struct Merge<'a> {
    modules: &'a Modules,
    names: SourceNames<'a>,
    items: Vec<WalkItem<'a>>,
}

fn root_only_step_error(module: &ModuleFile) -> Option<SyntaxError> {
    module
        .parsed
        .items
        .iter()
        .find_map(|item| match item {
            FileItem::Rust(name) => Some((name, "a `rust` line goes only in the root file of a table")),
            FileItem::Guard(name) => Some((name, "an `extern` line goes only in the root file of a table")),
            FileItem::Mod(name, ModKind::Stable) => Some((name, "a `stable` line goes only in the root file of a table")),
            FileItem::Mod(name, kind) if kind.selects() => Some((name, "`select` goes only on a `mod` line of the root file of a table")),
            _ => None,
        })
        .map(|(name, message)| {
            let site = &name.site;
            SyntaxError::new(&module.path, site.line, (site.column, site.len), message)
        })
}

impl<'a> Merge<'a> {
    fn push_rules_before(&mut self, rules: &'a [RewriteRuleInput], next: &mut usize, line: usize) {
        while let Some(rule) = rules.get(*next)
            && rule.line < line
        {
            self.items.push(WalkItem::Rule(rule));
            *next += 1;
        }
    }

    fn expand(&mut self, index: usize, place: Placement) -> Result<(), SyntaxError> {
        let module = &self.modules.files[index];
        if place == Placement::Child
            && let Some(error) = root_only_step_error(module)
        {
            return Err(error);
        }
        self.names.entries.push((SourceId(index as u32), &module.path));
        let rules = module.rewrite.as_ref().map_or(&[][..], |rewrite| &rewrite.rules[..]);
        let mut children = module.children.iter();
        let mut next_rule = 0;
        for item in &module.parsed.items {
            self.push_rules_before(rules, &mut next_rule, item.head_line());
            let marks = place == Placement::Root;
            match item {
                FileItem::Stage(_) => self.items.push(WalkItem::File(item)),
                FileItem::Rust(_) | FileItem::Guard(_) if marks => self.items.push(WalkItem::File(item)),
                FileItem::Rust(_) | FileItem::Guard(_) => {}
                FileItem::Mod(..) => {
                    if marks {
                        self.items.push(WalkItem::File(item));
                    }
                    if let Some(&child) = children.next() {
                        self.expand(child, Placement::Child)?;
                    }
                }
            }
        }
        let failure = module.parsed.failure.clone();
        let rules_end = failure.as_ref().map_or(usize::MAX, |error| error.line);
        self.push_rules_before(rules, &mut next_rule, rules_end);
        failure.map_or(Ok(()), Err)
    }
}

pub fn walk_modules(modules: &Modules) -> Result<Walk<'_>, Box<WalkError<'_>>> {
    let mut merge = Merge { modules, names: SourceNames { entries: Vec::new() }, items: Vec::new() };
    let result = merge.expand(0, Placement::Root);
    let partial = Walk { names: merge.names, items: merge.items };
    match result {
        Ok(()) => Ok(partial),
        Err(error) => Err(Box::new(WalkError { partial, error })),
    }
}
