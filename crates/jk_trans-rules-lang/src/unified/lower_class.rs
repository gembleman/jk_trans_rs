use std::collections::BTreeMap;

use jk_trans_rules_ir::class_ir::{ClassDef, ForkDef, MapDef};
use jk_trans_rules_ir::limits::{MAX_CLASS_LIST_WORDS, MAX_CLASS_MEMBERS, MAX_LIST_DEPTH, MAX_MAP_ENTRIES};
use jk_trans_rules_ir::value_text::{
    QUOTE, QuoteFault, ValueFault, quoted_len, split_outside_quotes, written_value,
};

use super::fork_check::{self, checked_classes};
use super::error::{Result, Span, UnifiedError, not_lowered};
use super::admit_declarations::DeclarationItem;
use super::declared::{Declared, Site};
use super::hir::{ClassDecl, ForkDecl, ListDecl, MapDecl, SourceText};
use crate::census;
use crate::frontend::CommonLists;
use crate::head_inventory::{check_listed, map_heads};
use crate::repeated_values::{covered_part, repeated_message};
use crate::rule_literals::{unnormalized_error, unnormalized_headword_detail};

const TEXT_TYPE: &str = "Text";
const LIST_REFERENCE: char = '@';
const FORK_FIELDS: [&str; 6] =
    [fork_check::TRIGGER, fork_check::AFTER, fork_check::ALT, fork_check::EXEMPT_OPS, fork_check::BEFORE, fork_check::NEGATES];

pub(super) struct Lowered {
    pub classes: Vec<Declared<ClassDef>>,
    pub maps: Vec<Declared<MapDef>>,
    pub forks: Vec<Declared<ForkDef>>,
    pub fork_classes: Vec<Declared<String>>,
}

struct Lists<'a> {
    values: BTreeMap<&'a str, &'a ListDecl>,
    imported: &'a CommonLists,
}

impl<'a> Lists<'a> {
    fn of(
        items: &[DeclarationItem<'a>],
        imported: &'a CommonLists,
        errors: &mut Vec<UnifiedError>,
    ) -> Self {
        let mut values = BTreeMap::new();
        for decl in items.iter().filter_map(|item| match item {
            DeclarationItem::List(decl) => Some(*decl),
            _ => None,
        }) {
            if values.insert(decl.name.as_str(), decl).is_some() {
                errors.push(UnifiedError::at(decl.at, format!("list `{}` is declared twice in the same file", decl.name)));
            }
            if imported.words(&decl.name).is_some() {
                let name = &decl.name;
                let message = format!("list `{name}`: common has a list of the same name, so it is unclear which one `@{name}` means");
                errors.push(UnifiedError::at(decl.at, message));
            }
        }
        Lists { values, imported }
    }

    fn words(&self, name: &str, at: Span, depth: usize) -> Result<Vec<String>> {
        if depth > MAX_LIST_DEPTH {
            return Err(UnifiedError::at(at, format!("list {name}: @ references are too deep or cyclic")));
        }
        census::limit(census::CLASS_LIST_DEPTH, depth, || name.to_string());
        let words = match (self.values.get(name), self.imported.words(name)) {
            (Some(decl), _) => self.declared_words(name, decl, at, depth)?,
            (None, Some(words)) => {
                check_size(words.len(), MAX_CLASS_LIST_WORDS, at, || format!("list {name}"))?;
                words.to_vec()
            }
            (None, None) => {
                let message = format!("@{name}: no such list (declare `list {name}` in the same file or import it with `use common::module::{{@{name}}}`)");
                return Err(UnifiedError::at(at, message));
            }
        };
        census::limit(census::CLASS_LIST_WORDS, words.len(), || name.to_string());
        Ok(words)
    }

    fn declared_words(
        &self,
        name: &str,
        decl: &ListDecl,
        at: Span,
        depth: usize,
    ) -> Result<Vec<String>> {
        let mut parts = Vec::new();
        let mut size = 0;
        for part in split_outside_quotes(&decl.values.text, "|") {
            let part = part.trim();
            let part_at = decl.values.span(part);
            let words = self.expand(part, part_at, depth + 1)?;
            size += words.len();
            check_size(size, MAX_CLASS_LIST_WORDS, at, || format!("list {name}"))?;
            parts.push((part_at, words));
        }
        joined_words(parts, || format!("list {name}"))
    }

    fn expand(&self, token: &str, at: Span, depth: usize) -> Result<Vec<String>> {
        match token.strip_prefix(LIST_REFERENCE) {
            Some(name) => self.words(name, at, depth),
            None => Ok(vec![word_value(token, at)?]),
        }
    }
}

fn check_size(size: usize, limit: usize, at: Span, owner: impl FnOnce() -> String) -> Result<()> {
    if size > limit {
        return Err(UnifiedError::at(at, format!("{}: too many words (max {limit})", owner())));
    }
    Ok(())
}

fn joined_words(parts: Vec<(Span, Vec<String>)>, owner: impl FnOnce() -> String) -> Result<Vec<String>> {
    if let Some((part_at, words)) = covered_part(&parts) {
        return Err(UnifiedError::at(*part_at, format!("{}: {}", owner(), repeated_message(&words[0]))));
    }
    Ok(parts.into_iter().flat_map(|(_, words)| words).collect())
}

fn word_value(token: &str, at: Span) -> Result<String> {
    let read = written_value(token).map_err(|error| {
        let place = match error.fault {
            ValueFault::Quote(QuoteFault::Unclosed) => at,
            ValueFault::Quote(_) => Span { column: at.column + error.range.start, len: error.range.len(), ..at },
            _ => at,
        };
        UnifiedError::at(place, format!("word `{token}`: {}", error.fault.message()))
    })?;
    Ok(read.text.into_owned())
}

fn word_tokens(source: &SourceText) -> Result<Vec<&str>> {
    let mut tokens = Vec::new();
    let mut rest = source.text.trim_start();
    while !rest.is_empty() {
        let end = token_end(rest, source)?;
        tokens.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    Ok(tokens)
}

fn token_end(text: &str, source: &SourceText) -> Result<usize> {
    let quoted_part = if text.starts_with(QUOTE) {
        quoted_len(text).ok_or_else(|| UnifiedError::at(source.span(text), "unclosed quote"))?
    } else {
        0
    };
    let after = &text[quoted_part..];
    Ok(quoted_part + after.find(char::is_whitespace).unwrap_or(after.len()))
}

fn class_members(decl: &ClassDecl, lists: &Lists<'_>) -> Result<Vec<String>> {
    let mut parts = Vec::new();
    let mut size = 0;
    let mut unnormalized = None;
    for token in word_tokens(&decl.members)? {
        let at = decl.members.span(token);
        let token_words = lists.expand(token, at, 0)?;
        if unnormalized.is_none() {
            let detail = token_words.iter().find_map(|member| unnormalized_headword_detail(member));
            unnormalized = detail.map(|detail| (at, detail));
        }
        size += token_words.len();
        check_size(size, MAX_CLASS_MEMBERS, at, || format!("class {}", decl.name))?;
        parts.push((at, token_words));
    }
    let members = joined_words(parts, || format!("class {}", decl.name))?;
    census::limit(census::CLASS_MEMBERS, members.len(), || decl.name.clone());
    if members.is_empty() {
        return Err(UnifiedError::at(decl.at, format!("class {}: no words", decl.name)));
    }
    if let Some((at, detail)) = unnormalized {
        return Err(UnifiedError::at(at, format!("class {}: {}", decl.name, unnormalized_error(&detail))));
    }
    Ok(members)
}

fn single_word(text: &str, at: Span, lists: &Lists<'_>) -> Result<String> {
    let words = lists.expand(text.trim(), at, 0)?;
    match words.as_slice() {
        [word] => Ok(word.clone()),
        _ => Err(UnifiedError::at(at, format!("`{}`: must be a single word", text.trim()))),
    }
}

fn listed_head(kind: Option<&str>, value: &str, at: Span) -> Result<()> {
    check_listed(kind, value).map_err(|message| UnifiedError::at(at, message))
}

fn map_def(decl: &MapDecl, lists: &Lists<'_>, key_sites: &mut Vec<Site>) -> Result<MapDef> {
    for (ty, at) in [(&decl.key_type, decl.key_type_at), (&decl.value_type, decl.value_type_at)] {
        if ty != TEXT_TYPE {
            return Err(not_lowered(at, &format!("type {ty} of map {} (only Text is accepted)", decl.name)));
        }
    }
    let heads = map_heads(&decl.name);
    let mut entries = Vec::new();
    let sites = decl.keys_at.iter().zip(&decl.values_at);
    for ((keys, value), (&keys_at, &value_at)) in decl.entries.iter().zip(sites) {
        let value = single_word(value, value_at, lists)?;
        listed_head(heads.value, &value, value_at)?;
        for part in split_outside_quotes(keys, "|") {
            let part = part.trim();
            let offset = part.as_ptr() as usize - keys.as_ptr() as usize;
            let at = Span { column: keys_at.column + offset, len: part.len().max(1), ..keys_at };
            let keys = lists.expand(part, at, 0)?;
            keys.iter().try_for_each(|key| listed_head(heads.key, key, at))?;
            let would_be = entries.len().saturating_add(keys.len());
            check_size(would_be, MAX_MAP_ENTRIES, at, || format!("map {}", decl.name))?;
            key_sites.extend(std::iter::repeat_n(Site::at(at, part.len()), keys.len()));
            entries.extend(keys.into_iter().map(|key| (key, value.clone())));
        }
    }
    census::limit(census::MAP_ENTRIES, entries.len(), || decl.name.clone());
    Ok(MapDef { name: decl.name.clone(), entries })
}

fn fork_field<'a>(decl: &'a ForkDecl, name: &str) -> Option<&'a str> {
    decl.fields.iter().find(|field| field.key == name).map(|field| field.value.as_str())
}

fn required_fork_field(decl: &ForkDecl, name: &str) -> Result<String> {
    match fork_field(decl, name) {
        Some(value) if !value.is_empty() => Ok(value.to_string()),
        _ => Err(UnifiedError::at(decl.at, format!("fork {}: missing cell `{name}`", decl.name))),
    }
}

fn fork_def(decl: &ForkDecl) -> Result<(ForkDef, Vec<Declared<String>>)> {
    let mut seen: Vec<&str> = Vec::new();
    for field in &decl.fields {
        let (key, at) = (&field.key, field.key_at);
        if !FORK_FIELDS.contains(&key.as_str()) {
            return Err(UnifiedError::at(at, format!("fork {}: unknown cell `{key}` ({})", decl.name, FORK_FIELDS.join("|"))));
        }
        if seen.contains(&key.as_str()) {
            return Err(UnifiedError::at(at, format!("fork {}: duplicate cell `{key}`", decl.name)));
        }
        if field.value.is_empty() {
            return Err(UnifiedError::at(at, format!("fork {}: empty cell `{key}`", decl.name)));
        }
        seen.push(key);
    }
    let def = ForkDef {
        name: decl.name.clone(),
        trigger: required_fork_field(decl, fork_check::TRIGGER)?,
        after: required_fork_field(decl, fork_check::AFTER)?,
        alt: required_fork_field(decl, fork_check::ALT)?,
        exempt_ops: fork_field(decl, fork_check::EXEMPT_OPS).map(str::to_string),
        before: fork_field(decl, fork_check::BEFORE).map(str::to_string),
        negates: fork_field(decl, fork_check::NEGATES).map(str::to_string),
    };
    Ok((def, checked_classes(decl)?))
}

pub(super) fn lower(
    items: &[DeclarationItem<'_>],
    imported: &CommonLists,
    errors: &mut Vec<UnifiedError>,
) -> Lowered {
    let lists = Lists::of(items, imported, errors);
    let mut lowered = Lowered { classes: Vec::new(), maps: Vec::new(), forks: Vec::new(), fork_classes: Vec::new() };
    for item in items {
        match item {
            DeclarationItem::Class(decl) => match class_members(decl, &lists) {
                Ok(members) => {
                    let parents = decl.parents.iter().zip(&decl.parents_at);
                    let parts = parents.map(|(parent, &at)| Site::at(at, parent.len())).collect();
                    let def = ClassDef { name: decl.name.clone(), parents: decl.parents.clone(), members, sense: decl.sense };
                    lowered.classes.push(Declared { def, name: Site::at(decl.at, decl.name.len()), parts });
                }
                Err(error) => errors.push(error),
            },
            DeclarationItem::Map(decl) => {
                let mut parts = Vec::new();
                match map_def(decl, &lists, &mut parts) {
                    Ok(def) => lowered.maps.push(Declared { def, name: Site::at(decl.at, decl.name.len()), parts }),
                    Err(error) => errors.push(error),
                }
            }
            DeclarationItem::Fork(decl) => match fork_def(decl) {
                Ok((def, classes)) => {
                    lowered.forks.push(Declared { def, name: Site::at(decl.at, decl.name.len()), parts: Vec::new() });
                    lowered.fork_classes.extend(classes);
                }
                Err(error) => errors.push(error),
            },
            DeclarationItem::List(decl) => {
                if let Err(error) = lists.words(&decl.name, decl.at, 0) {
                    errors.push(error);
                }
            }
        }
    }
    lowered
}
