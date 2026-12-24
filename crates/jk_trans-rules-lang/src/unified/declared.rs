use std::collections::{BTreeMap, BTreeSet};
use std::collections::btree_map::Entry;

use jk_trans_rules_ir::class_ir::{ClassDef, ForkDef, MapDef};

use super::error::{FileError, Span, UnifiedError};
use crate::cond_parse::undeclared_class;
use crate::class_emit::{MAX_CLASSES, is_class_name, variant_name};
use crate::rust_ident;

#[derive(Debug, Clone)]
pub(super) struct Site {
    path: String,
    span: Span,
}

impl Site {
    pub(super) fn at(span: Span, len: usize) -> Self {
        Site { path: String::new(), span: Span { len, ..span } }
    }

    fn error(&self, message: String) -> FileError {
        UnifiedError::at(self.span, message).in_file(&self.path)
    }

    fn shown(&self) -> String {
        format!("{}:{}:{}", self.path, self.span.line, self.span.column + 1)
    }
}

#[derive(Debug)]
pub(super) struct Declared<T> {
    pub def: T,
    pub name: Site,
    pub parts: Vec<Site>,
}

impl<T> Declared<T> {
    pub(super) fn in_file(mut self, path: &str) -> Self {
        for site in std::iter::once(&mut self.name).chain(&mut self.parts) {
            site.path = path.to_string();
        }
        self
    }
}

fn report_repeats<'a>(
    uses: impl Iterator<Item = (&'a str, &'a Site)>,
    repeated: impl Fn(&str, String) -> String,
    errors: &mut Vec<FileError>,
) {
    let mut firsts = BTreeMap::new();
    for (name, site) in uses {
        match firsts.entry(name) {
            Entry::Vacant(free) => {
                free.insert(site);
            }
            Entry::Occupied(first) => errors.push(site.error(repeated(name, first.get().shown()))),
        }
    }
}

fn parent_faults(classes: &[Declared<ClassDef>], errors: &mut Vec<FileError>) {
    let parents: BTreeMap<&str, &[String]> =
        classes.iter().map(|class| (class.def.name.as_str(), class.def.parents.as_slice())).collect();
    for class in classes {
        let name = class.def.name.as_str();
        for (parent, site) in class.def.parents.iter().zip(&class.parts) {
            if !parents.contains_key(parent.as_str()) {
                errors.push(site.error(format!("class {name}: parent {parent} is not declared")));
            } else if reaches(&parents, parent, name) {
                errors.push(site.error(format!("class {name}: the parent relation is cyclic")));
            }
        }
    }
}

fn reaches(parents: &BTreeMap<&str, &[String]>, from: &str, to: &str) -> bool {
    let mut pending = vec![from];
    let mut seen = Vec::new();
    while let Some(next) = pending.pop() {
        if next == to {
            return true;
        }
        if !seen.contains(&next) {
            seen.push(next);
            pending.extend(parents.get(next).into_iter().flat_map(|list| list.iter().map(String::as_str)));
        }
    }
    false
}

fn class_name_faults(classes: &[Declared<ClassDef>], errors: &mut Vec<FileError>) {
    if let Some(excess) = classes.get(MAX_CLASSES) {
        let message = format!("more than {MAX_CLASSES} classes ({})", classes.len());
        errors.push(excess.name.error(message));
    }
    let mut variants: BTreeMap<String, &Declared<ClassDef>> = BTreeMap::new();
    for class in classes {
        let name = class.def.name.as_str();
        if !is_class_name(name) {
            let message = format!("class {name}: the name must be [a-z0-9_] starting with a lower-case letter");
            errors.push(class.name.error(message));
            continue;
        }
        let variant = variant_name(name);
        if let Err(reason) = rust_ident::type_name(&variant) {
            errors.push(class.name.error(format!("class {name}: {reason}")));
        }
        match variants.entry(variant) {
            Entry::Vacant(free) => {
                free.insert(class);
            }
            Entry::Occupied(taken) if taken.get().def.name != name => {
                let message = format!(
                    "class {name}: enum name {} overlaps another class (first declared at {})",
                    taken.key(),
                    taken.get().name.shown()
                );
                errors.push(class.name.error(message));
            }
            Entry::Occupied(_) => {}
        }
    }
}

fn map_name_faults(maps: &[Declared<MapDef>], errors: &mut Vec<FileError>) {
    for map in maps.iter().filter(|map| !is_class_name(&map.def.name)) {
        let message = format!("map {}: the name must be [a-z0-9_] starting with a lower-case letter", map.def.name);
        errors.push(map.name.error(message));
    }
}

pub(super) fn faults(
    classes: &[Declared<ClassDef>],
    maps: &[Declared<MapDef>],
    forks: &[Declared<ForkDef>],
    fork_classes: &[Declared<String>],
) -> Vec<FileError> {
    let mut errors = Vec::new();
    let twice = |kind: &'static str| {
        move |name: &str, first: String| format!("{kind} {name}: declared twice (first declared at {first})")
    };
    let names = classes.iter().map(|class| (class.def.name.as_str(), &class.name));
    report_repeats(names, twice("class"), &mut errors);
    class_name_faults(classes, &mut errors);
    parent_faults(classes, &mut errors);
    let names = maps.iter().map(|map| (map.def.name.as_str(), &map.name));
    report_repeats(names, twice("map"), &mut errors);
    map_name_faults(maps, &mut errors);
    for map in maps {
        let keys = map.def.entries.iter().map(|(key, _)| key.as_str()).zip(&map.parts);
        let repeated =
            |key: &str, first: String| format!("map {}: key {key} is duplicated (first written at {first})", map.def.name);
        report_repeats(keys, repeated, &mut errors);
    }
    let names = forks.iter().map(|fork| (fork.def.name.as_str(), &fork.name));
    report_repeats(names, twice("fork"), &mut errors);
    let known: BTreeSet<&str> = classes.iter().map(|class| class.def.name.as_str()).collect();
    let unknown = fork_classes.iter().filter(|class| !known.contains(class.def.as_str()));
    errors.extend(unknown.map(|class| class.name.error(undeclared_class(&class.def))));
    errors
}
