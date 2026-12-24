use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::cst::is_module_name;
use crate::session::CompileSession;
use crate::syntax::{CommonKind, SyntaxError};
use crate::unified::{FileError, Span};
use jk_trans_rules_ir::reader::Phase;
use jk_trans_rules_ir::value_text::outside_quotes;

pub const MAX_USE_WIDTH: usize = 100;
pub(crate) const USE_WORD: &str = "use";
const FIX_USES_HINT: &str = "jk_trans-rules fix-uses <file>";

#[derive(Clone, Debug, PartialEq)]
pub struct UseName {
    pub sigil: char,
    pub name: String,
    pub place: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UseItems {
    Names(Vec<UseName>),
    Glob(Span),
}

#[derive(Clone, Debug, PartialEq)]
pub struct UseDecl {
    pub keyword: Span,
    pub first_line: usize,
    pub last_line: usize,
    pub module: String,
    pub module_place: Span,
    pub items: UseItems,
}

pub fn sigil_of(kind: CommonKind) -> char {
    if kind == CommonKind::List { '@' } else { '%' }
}

fn is_complete(first_body: &str) -> bool {
    !first_body.contains('{') || first_body.ends_with('}')
}

struct Joined {
    text: String,
    starts: Vec<(usize, usize)>,
}

impl Joined {
    fn new(lines: &[(usize, &str)]) -> Joined {
        let mut text = String::new();
        let mut starts = Vec::new();
        for (number, raw) in lines {
            starts.push((text.len(), *number));
            text.push_str(raw);
            text.push('\n');
        }
        Joined { text, starts }
    }

    fn place(&self, offset: usize, len: usize) -> Span {
        let (start, line) = self.starts.iter().rev().find(|(start, _)| *start <= offset).copied().unwrap_or((0, 0));
        Span { line, column: offset - start, len }
    }
}

fn at(file: &str, place: Span, message: impl Into<String>) -> SyntaxError {
    SyntaxError::new(file, place.line, (place.column, place.len), message)
}

pub(crate) fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct DeclText<'a> {
    file: &'a str,
    joined: Joined,
}

struct ModulePath<'t> {
    segments: Vec<(usize, &'t str)>,
    items_at: usize,
}

impl DeclText<'_> {
    fn fail(&self, offset: usize, len: usize, message: &str) -> SyntaxError {
        let last_offset = self.joined.text.len().saturating_sub(1);
        at(self.file, self.joined.place(offset.min(last_offset), len), message)
    }

    fn module_path(&self) -> Result<ModulePath<'_>, SyntaxError> {
        let text = self.joined.text.as_str();
        let mut pos = text.len() - text.trim_start().len() + USE_WORD.len();
        pos += text[pos..].len() - text[pos..].trim_start().len();
        let mut segments: Vec<(usize, &str)> = Vec::new();
        loop {
            let start = pos;
            pos += text[pos..].chars().take_while(|c| is_name_char(*c)).map(char::len_utf8).sum::<usize>();
            if start == pos {
                return Err(self.fail(start, 1, "expected a module name (`use common::module::{@name, %name}` or `use common::module::*`)"));
            }
            segments.push((start, &text[start..pos]));
            if !text[pos..].starts_with("::") {
                return Err(self.fail(pos, 1, "expected `::` (`use common::module::{@name, %name}` or `use common::module::*`)"));
            }
            pos += 2;
            if text[pos..].starts_with(['{', '*']) {
                break;
            }
        }
        Ok(ModulePath { segments, items_at: pos })
    }

    fn check_module_path(&self, segments: &[(usize, &str)]) -> Result<(), SyntaxError> {
        let (first_start, first) = segments[0];
        let common = Phase::Common.name();
        if first != common {
            return Err(self.fail(first_start, first.len(), &format!("`use` imports only `{common}::…` modules: {first}")));
        }
        for (start, segment) in &segments[1..] {
            if !is_module_name(segment) {
                return Err(self.fail(*start, segment.len(), "a module name is a [a-z0-9_] word and cannot start with a digit"));
            }
        }
        Ok(())
    }

    fn module_place(&self, segments: &[(usize, &str)]) -> Span {
        let (first_start, _) = segments[0];
        let (last_start, last) = segments[segments.len() - 1];
        self.joined.place(first_start, last_start + last.len() - first_start)
    }

    fn items(&self, items_at: usize) -> Result<UseItems, SyntaxError> {
        if self.joined.text[items_at..].starts_with('*') {
            self.glob_item(items_at)
        } else {
            self.braced_names(items_at).map(UseItems::Names)
        }
    }

    fn glob_item(&self, star: usize) -> Result<UseItems, SyntaxError> {
        if !self.joined.text[star + 1..].trim().is_empty() {
            return Err(self.fail(star + 1, 1, "nothing may follow `*`"));
        }
        Ok(UseItems::Glob(self.joined.place(star, 1)))
    }

    fn braced_names(&self, open: usize) -> Result<Vec<UseName>, SyntaxError> {
        let text = self.joined.text.as_str();
        let close = text.trim_end().len() - 1;
        if !text[..=close].ends_with('}') || close <= open {
            return Err(self.fail(open, 1, "no `}` closing `{`"));
        }
        let mut names = Vec::new();
        let mut piece_start = open + 1;
        let pieces: Vec<&str> = text[open + 1..close].split(',').collect();
        for (index, piece) in pieces.iter().enumerate() {
            let trimmed = piece.trim();
            let offset = piece_start + (piece.len() - piece.trim_start().len());
            piece_start += piece.len() + 1;
            if !trimmed.is_empty() {
                names.push(self.use_name(offset, trimmed)?);
                continue;
            }
            let trailing_comma = index > 0 && index + 1 == pieces.len();
            if !trailing_comma {
                let message = if pieces.len() == 1 { "no name to import" } else { "doubled comma or empty name" };
                return Err(self.fail(offset.max(open + 1), 1, message));
            }
        }
        Ok(names)
    }

    fn use_name(&self, offset: usize, trimmed: &str) -> Result<UseName, SyntaxError> {
        let mut chars = trimmed.chars();
        let sigil = chars.next().unwrap_or(' ');
        let name = chars.as_str();
        if !matches!(sigil, '@' | '%') || name.is_empty() || !name.chars().all(is_name_char) {
            return Err(self.fail(offset, trimmed.len(), "a name has the form `@LIST` (list) or `%COND` (cond·pattern)"));
        }
        Ok(UseName { sigil, name: name.to_string(), place: self.joined.place(offset, trimmed.len()) })
    }
}

fn parse_decl(file: &str, lines: &[(usize, &str)]) -> Result<UseDecl, SyntaxError> {
    let decl = DeclText { file, joined: Joined::new(lines) };
    let path = decl.module_path()?;
    decl.check_module_path(&path.segments)?;
    let module = path.segments.iter().map(|(_, segment)| *segment).collect::<Vec<_>>().join("::");
    let module_place = decl.module_place(&path.segments);
    let items = decl.items(path.items_at)?;
    let (first_line, first_raw) = lines[0];
    let keyword = Span { line: first_line, column: indent_of(first_raw), len: USE_WORD.len() };
    let last_line = lines[lines.len() - 1].0;
    Ok(UseDecl { keyword, first_line, last_line, module, module_place, items })
}

pub struct Header {
    pub stage_line: usize,
    pub decls: Vec<UseDecl>,
}

const UNCLOSED_MESSAGE: &str = "no `}` closing `{`";
const COMMENT_IN_USE_MESSAGE: &str = "comments are not allowed inside use";
const COMMENT_MARK: char = '#';

fn indent_of(raw: &str) -> usize {
    raw.len() - raw.trim_start().len()
}

fn closing_index(lines: &[(usize, &str)]) -> Option<usize> {
    if is_complete(lines[0].1.trim()) {
        return Some(0);
    }
    lines.iter().skip(1).position(|(_, raw)| raw.trim().ends_with('}')).map(|at| at + 1)
}

fn reject_comments(file: &str, source: &[&str], first: usize, last: usize) -> Result<(), SyntaxError> {
    for number in first + 1..=last {
        let raw = source[number - 1];
        let body = raw.trim();
        if body.starts_with(COMMENT_MARK) {
            return Err(SyntaxError::new(file, number, (indent_of(raw), body.len()), COMMENT_IN_USE_MESSAGE));
        }
    }
    Ok(())
}

pub fn read_item(file: &str, source: &[&str], numbers: &[usize]) -> Result<UseDecl, SyntaxError> {
    let numbered: Vec<(usize, &str)> =
        numbers.iter().map(|&number| (number, source[number - 1])).collect();
    let lines = numbered.as_slice();
    let closing = closing_index(lines);
    let last = closing.map_or(source.len(), |index| lines[index].0);
    reject_comments(file, source, lines[0].0, last)?;
    let Some(closing) = closing else {
        let (number, raw) = lines[0];
        return Err(SyntaxError::new(file, number, (indent_of(raw), raw.trim().len()), UNCLOSED_MESSAGE));
    };
    parse_decl(file, &lines[..=closing])
}

pub fn read_header(file: &str, text: &str) -> Result<Header, SyntaxError> {
    let parsed = CompileSession::parse(file, text).map_err(FileError::into_syntax)?;
    Ok(Header { stage_line: parsed.header.line, decls: parsed.uses.clone() })
}

#[derive(Default, Clone)]
pub struct Registry {
    homes: HashMap<(char, String), String>,
    modules: BTreeSet<String>,
}

impl Registry {
    pub fn add_module(&mut self, module: &str) {
        self.modules.insert(module.to_string());
    }

    pub fn add_name(&mut self, sigil: char, name: &str, module: &str) {
        self.homes.insert((sigil, name.to_string()), module.to_string());
    }

    fn home(&self, sigil: char, name: &str) -> Option<&str> {
        self.homes.get(&(sigil, name.to_string())).map(String::as_str)
    }
}

pub struct FileView<'a> {
    pub file: &'a str,
    pub text: &'a str,
    pub module: Option<&'a str>,
}

pub(crate) struct Reference {
    pub(crate) sigil: char,
    pub(crate) name: String,
    place: Span,
}

pub(crate) fn references(text: &str, decls: &[UseDecl]) -> Vec<Reference> {
    let mut found = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        if raw.trim_start().starts_with('#') || decls.iter().any(|decl| (decl.first_line..=decl.last_line).contains(&number)) {
            continue;
        }
        for (at, c) in outside_quotes(raw) {
            if !matches!(c, '@' | '%') {
                continue;
            }
            let name: String = raw[at + 1..].chars().take_while(|c| is_name_char(*c)).collect();
            if !name.is_empty() {
                found.push(Reference { sigil: c, place: Span { line: number, column: at, len: 1 + name.len() }, name });
            }
        }
    }
    found
}

fn check_decl(view: &FileView, decl: &UseDecl, registry: &Registry) -> Result<(), SyntaxError> {
    if !registry.modules.contains(&decl.module) {
        return Err(at(view.file, decl.module_place, format!("no such module: {}", decl.module)));
    }
    if view.module == Some(decl.module.as_str()) {
        return Err(at(view.file, decl.module_place, format!("a module does not import itself: {}", decl.module)));
    }
    let UseItems::Names(names) = &decl.items else { return Ok(()) };
    let mut seen: HashSet<(char, &str)> = HashSet::new();
    for name in names {
        if !seen.insert((name.sigil, name.name.as_str())) {
            return Err(at(view.file, name.place, format!("the same name is imported twice: {}{}", name.sigil, name.name)));
        }
        match registry.home(name.sigil, &name.name) {
            Some(home) if home == decl.module => {}
            Some(home) => {
                let message = format!("{} has no {}{} (it is in {home})", decl.module, name.sigil, name.name);
                return Err(at(view.file, name.place, message));
            }
            None => {
                let (other, kind) = if name.sigil == '@' { ('%', "cond·pattern") } else { ('@', "list") };
                let message = match registry.home(other, &name.name) {
                    Some(_) => format!("wrong sigil: {} is a {kind} name, so write it as `{other}{}`", name.name, name.name),
                    None => format!("no such name in {}: {}{}", decl.module, name.sigil, name.name),
                };
                return Err(at(view.file, name.place, message));
            }
        }
    }
    Ok(())
}

struct Edge<'a> {
    from: &'a str,
    to: &'a str,
    file: &'a str,
    place: Span,
}

fn find_cycle<'a>(node: &'a str, edges: &[Edge<'a>], stack: &mut Vec<&'a str>, done: &mut HashSet<&'a str>) -> Option<(Vec<&'a str>, usize)> {
    if done.contains(node) {
        return None;
    }
    stack.push(node);
    for (index, edge) in edges.iter().enumerate().filter(|(_, edge)| edge.from == node) {
        if stack.contains(&edge.to) {
            let from = stack.iter().position(|module| *module == edge.to).unwrap_or(0);
            let mut cycle: Vec<&str> = stack[from..].to_vec();
            cycle.push(edge.to);
            return Some((cycle, index));
        }
        if let Some(found) = find_cycle(edge.to, edges, stack, done) {
            return Some(found);
        }
    }
    stack.pop();
    done.insert(node);
    None
}

fn check_cycles(files: &[FileView], headers: &[Header]) -> Result<(), SyntaxError> {
    let mut edges = Vec::new();
    for (view, header) in files.iter().zip(headers) {
        let Some(module) = view.module else { continue };
        for decl in &header.decls {
            edges.push(Edge { from: module, to: decl.module.as_str(), file: view.file, place: decl.module_place });
        }
    }
    let mut done = HashSet::new();
    for edge in &edges {
        if let Some((cycle, index)) = find_cycle(edge.from, &edges, &mut Vec::new(), &mut done) {
            let closing = &edges[index];
            return Err(at(closing.file, closing.place, format!("common modules import each other: {}", cycle.join(" -> "))));
        }
    }
    Ok(())
}

fn check_references(view: &FileView, header: &Header, registry: &Registry) -> Result<(), SyntaxError> {
    let mut explicit: HashSet<(char, &str)> = HashSet::new();
    let mut globs: Vec<(&str, Span, bool)> = Vec::new();
    let mut used_names: HashSet<(char, String)> = HashSet::new();
    for decl in &header.decls {
        match &decl.items {
            UseItems::Names(names) => explicit.extend(names.iter().map(|name| (name.sigil, name.name.as_str()))),
            UseItems::Glob(place) => globs.push((decl.module.as_str(), *place, false)),
        }
    }
    for reference in references(view.text, &header.decls) {
        let Some(home) = registry.home(reference.sigil, &reference.name) else { continue };
        if view.module == Some(home) {
            continue;
        }
        let key = (reference.sigil, reference.name.as_str());
        if explicit.contains(&key) {
            used_names.insert((reference.sigil, reference.name.clone()));
        } else if let Some(glob) = globs.iter_mut().find(|glob| glob.0 == home) {
            glob.2 = true;
        } else {
            let (sigil, name) = (reference.sigil, &reference.name);
            let message = format!("name not imported: {sigil}{name} — add `use {home}::{{{sigil}{name}}}` at the top of the file (right after the phase line) ({FIX_USES_HINT})");
            return Err(at(view.file, reference.place, message));
        }
    }
    for decl in &header.decls {
        if let UseItems::Names(names) = &decl.items
            && let Some(name) = names.iter().find(|name| !used_names.contains(&(name.sigil, name.name.clone())))
        {
            return Err(at(view.file, name.place, format!("imported name is not used: {}{} ({FIX_USES_HINT})", name.sigil, name.name)));
        }
    }
    if let Some((module, place, _)) = globs.iter().find(|glob| !glob.2) {
        return Err(at(view.file, *place, format!("no name from `use {module}::*` is used ({FIX_USES_HINT})")));
    }
    Ok(())
}

pub fn check(files: &[FileView], registry: &Registry) -> Result<(), SyntaxError> {
    let mut headers = Vec::new();
    for view in files {
        headers.push(read_header(view.file, view.text)?);
    }
    for (view, header) in files.iter().zip(&headers) {
        for decl in &header.decls {
            check_decl(view, decl, registry)?;
        }
        let mut modules: HashSet<&str> = HashSet::new();
        if let Some(twice) = header.decls.iter().find(|decl| !modules.insert(decl.module.as_str())) {
            return Err(at(view.file, twice.module_place, format!("the same module is imported twice: {}", twice.module)));
        }
    }
    check_cycles(files, &headers)?;
    for (view, header) in files.iter().zip(&headers) {
        check_references(view, header, registry)?;
    }
    Ok(())
}

type Needed = BTreeMap<Vec<String>, BTreeSet<(char, String)>>;

fn needed(view: &FileView, header: &Header, registry: &Registry) -> Needed {
    let mut needed = Needed::new();
    for reference in references(view.text, &header.decls) {
        let Some(home) = registry.home(reference.sigil, &reference.name) else { continue };
        if view.module != Some(home) {
            needed.entry(home.split("::").map(str::to_string).collect()).or_default().insert((reference.sigil, reference.name));
        }
    }
    needed
}

pub fn render(module: &str, names: &[(char, &str)]) -> String {
    let items: Vec<String> = names.iter().map(|(sigil, name)| format!("{sigil}{name}")).collect();
    let one_line = format!("use {module}::{{{}}}", items.join(", "));
    if one_line.chars().count() <= MAX_USE_WIDTH {
        return format!("{one_line}\n");
    }
    let mut out = format!("use {module}::{{\n");
    for item in items {
        out.push_str(&format!("    {item},\n"));
    }
    out.push_str("}\n");
    out
}

fn canonical_block(needed: &Needed) -> String {
    let mut block = String::new();
    for (segments, names) in needed {
        let lists = names.iter().filter(|(sigil, _)| *sigil == '@');
        let conds = names.iter().filter(|(sigil, _)| *sigil == '%');
        let ordered: Vec<(char, &str)> = lists.chain(conds).map(|(sigil, name)| (*sigil, name.as_str())).collect();
        block.push_str(&render(&segments.join("::"), &ordered));
    }
    block
}

pub fn fix_text(view: &FileView, registry: &Registry) -> Result<String, SyntaxError> {
    let header = read_header(view.file, view.text)?;
    let stage_line = header.stage_line;
    let block = canonical_block(&needed(view, &header, registry));
    let lines: Vec<&str> = view.text.split_inclusive('\n').collect();
    let in_use = |number: usize| header.decls.iter().any(|decl| (decl.first_line..=decl.last_line).contains(&number));
    let mut out = String::new();
    let mut inserted = false;
    let insert_at = header.decls.first().map(|decl| decl.first_line);
    let blank_after_stage = lines.get(stage_line).is_some_and(|line| line.trim().is_empty());
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        if Some(number) == insert_at {
            out.push_str(&block);
            inserted = true;
        }
        if in_use(number) {
            continue;
        }
        let dropped_blank = insert_at.is_some() && block.is_empty() && line.trim().is_empty() && index > 0 && in_use(number - 1);
        if dropped_blank {
            continue;
        }
        out.push_str(line);
        if !inserted && insert_at.is_none() && !block.is_empty() {
            let after_blank = number == stage_line + 1 && blank_after_stage;
            let after_stage_only = number == stage_line && !blank_after_stage;
            if after_blank {
                out.push_str(&block);
                out.push('\n');
                inserted = true;
            } else if after_stage_only {
                out.push('\n');
                out.push_str(&block);
                out.push('\n');
                inserted = true;
            }
        }
    }
    Ok(out)
}
