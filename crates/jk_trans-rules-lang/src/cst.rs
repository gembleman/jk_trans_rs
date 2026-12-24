use crate::sources::{SourceGraph, SourceTree, load_graph};
use crate::syntax::{SyntaxError, SyntaxErrors};
use crate::syntax::{column, find_out, word_rest};
use crate::unified::hir::{ExternDecl, File, Item, NameList, Word};
use crate::unified::{CommonFile, RewriteFile};
use jk_trans_rules_ir::reader::Reader;
use jk_trans_rules_ir::rewrite_syntax as rs;
use jk_trans_rules_ir::rewrite_syntax::band_order::Selection;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourceId(pub u32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceSpan {
    pub source: SourceId,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModKind {
    Stable,
    Plain(Selection),
}

impl ModKind {
    pub fn selection(self) -> Selection {
        match self {
            ModKind::Stable => Selection::FileOrder,
            ModKind::Plain(selection) => selection,
        }
    }

    pub fn selects(self) -> bool {
        self.selection() != Selection::FileOrder
    }
}

#[derive(Clone)]
pub struct Site {
    pub file: SourceId,
    pub line: usize,
    pub column: usize,
    pub len: usize,
}

#[derive(Clone)]
pub struct Named {
    pub head_line: usize,
    pub text: String,
    pub site: Site,
}

#[derive(Clone)]
pub enum FileItem {
    Stage(Named),
    Mod(Named, ModKind),
    Rust(Named),
    Guard(Named),
}

impl FileItem {
    pub fn head_line(&self) -> usize {
        match self {
            FileItem::Stage(named) | FileItem::Mod(named, _) | FileItem::Rust(named) | FileItem::Guard(named) => named.head_line,
        }
    }
}

pub(crate) fn is_row_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

fn fail_word(file: &str, no: usize, raw: &str, piece: &str, message: &str) -> SyntaxError {
    SyntaxError::new(file, no, (column(raw, piece), piece.len()), message)
}

struct Scan<'a> {
    file: SourceId,
    items: Vec<FileItem>,
    stage: Option<&'a str>,
    extern_guards: Vec<&'a str>,
}

const SELECT_OUTSIDE_TABLE_MESSAGE: &str =
    "`select` is used only on `mod` lines of lexical and analysis tables (grammar applies them one after another within a band)";
const MOD_PATH_MESSAGE: &str = "a mod name is [a-z0-9_] words joined by `::` and cannot start with a digit";
const MOD_PATH_OUTSIDE_TABLE_MESSAGE: &str = "a `::` path mod is used only in lexical, analysis and grammar files";
const MODULE_PATH_SEPARATOR: &str = "::";
const RUST_OUTSIDE_TABLE_MESSAGE: &str =
    "`rust` is used only in lexical, analysis and grammar tables (a `phase` line must come first)";
pub fn is_module_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') && !name.starts_with(|c: char| c.is_ascii_digit())
}

pub fn is_module_path(name: &str) -> bool {
    name.split(MODULE_PATH_SEPARATOR).all(is_module_name)
}

pub fn band_name(mod_path: &str) -> &str {
    mod_path.rsplit(MODULE_PATH_SEPARATOR).next().unwrap_or(mod_path)
}

fn scan_rewrite(file: SourceId, path: &str, text: &str, parsed: &File) -> ParsedFile {
    let lines: Vec<&str> = text.lines().collect();
    let mut scan = Scan::new(file);
    let failure = scan.rewrite_items(path, &lines, parsed).err();
    scan.finish(failure)
}

fn trailing_comment(file: &str, no: usize, raw: &str, body: &str, at: usize) -> SyntaxError {
    SyntaxError::new(file, no, (column(raw, body) + at, 1), "trailing comments are not used (write a comment on its own line)")
}

fn after_extern_keywords(body: &str) -> &str {
    word_rest(word_rest(body).1).1
}

fn is_name_edge(c: char) -> bool {
    c.is_whitespace() || c == '('
}

fn name_at(text: &str, name: &str) -> Option<usize> {
    text.match_indices(name).map(|(at, _)| at).find(|&at| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        before.is_none_or(is_name_edge) && after.is_none_or(is_name_edge)
    })
}

fn extern_name<'a>(lines: &[&'a str], decl: &ExternDecl) -> Option<(usize, &'a str, &'a str)> {
    let first = decl.line.wrapping_sub(1);
    let found = lines.iter().enumerate().skip(first).find_map(|(index, &raw)| {
        let body = raw.trim();
        let rest = if index == first { after_extern_keywords(body) } else { body };
        let at = name_at(rest, &decl.name)?;
        Some((index + 1, raw, &rest[at..at + decl.name.len()]))
    });
    found.or_else(|| {
        let &raw = lines.get(first)?;
        let body = raw.trim();
        let rest = after_extern_keywords(body);
        Some((decl.line, raw, rest.get(..decl.name.len()).unwrap_or(rest)))
    })
}

fn top_lines(file: &str, lines: &[&str], first: usize, end: usize) -> Result<(), SyntaxError> {
    for no in first..end.min(lines.len() + 1) {
        top_level_line(file, no, lines[no - 1])?;
    }
    Ok(())
}

fn top_level_line(file: &str, no: usize, raw: &str) -> Result<(), SyntaxError> {
    let body = raw.trim();
    if body.is_empty() || body.starts_with('#') {
        return Ok(());
    }
    if let Some(at) = find_out(body, "#") {
        return Err(trailing_comment(file, no, raw, body, at));
    }
    let head = word_rest(body).0;
    match head {
        "mod" | "stable" | "rust" => Ok(()),
        _ => Err(fail_word(file, no, raw, head, &format!("unknown top-level item: {head:?}"))),
    }
}

pub struct ParsedFile {
    pub items: Vec<FileItem>,
    pub failure: Option<SyntaxError>,
}

impl<'a> Scan<'a> {
    fn new(file: SourceId) -> Self {
        Scan { file, items: Vec::new(), stage: None, extern_guards: Vec::new() }
    }

    fn finish(self, failure: Option<SyntaxError>) -> ParsedFile {
        ParsedFile { items: self.items, failure }
    }

    fn named(&self, head_line: usize, no: usize, raw: &str, text: &str) -> Named {
        let site = Site { file: self.file, line: no, column: column(raw, text), len: text.len() };
        Named { head_line, text: text.to_string(), site }
    }

    fn named_word(&self, head_line: usize, word: &Word) -> Named {
        let site = Site { file: self.file, line: head_line, column: word.column, len: word.text.len() };
        Named { head_line, text: word.text.clone(), site }
    }

    fn rewrite_items(&mut self, path: &str, lines: &[&'a str], file: &File) -> Result<(), SyntaxError> {
        let Some(&header) = lines.get(file.header.line.wrapping_sub(1)) else { return Ok(()) };
        let name = word_rest(header.trim()).1;
        self.stage = Some(name);
        self.items.push(FileItem::Stage(self.named(file.header.line, file.header.line, header, name)));
        for (index, item) in file.items.iter().enumerate() {
            let end = file.items.get(index + 1).map_or(lines.len() + 1, Item::line);
            match item {
                Item::Module(decl) | Item::RustStep(decl) => {
                    top_lines(path, lines, decl.line, decl.line + 1)?;
                    match item {
                        Item::Module(_) => self.module_item(path, decl)?,
                        _ => self.rust_item(path, decl)?,
                    }
                    top_lines(path, lines, decl.line + 1, end)?;
                }
                Item::Extern(decl) => self.extern_guard(path, lines, decl)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn extern_guard(&mut self, path: &str, lines: &[&'a str], decl: &ExternDecl) -> Result<(), SyntaxError> {
        let Some((no, raw, name)) = extern_name(lines, decl) else { return Ok(()) };
        if self.extern_guards.contains(&name) {
            return Err(fail_word(path, no, raw, name, &format!("duplicate extern guard: {name}")));
        }
        self.extern_guards.push(name);
        self.items.push(FileItem::Guard(self.named(decl.line, no, raw, name)));
        Ok(())
    }

    fn mod_kind(&self, path: &str, decl: &NameList) -> Result<ModKind, SyntaxError> {
        let fail = |word: &Word, message: &str| word.error(path, decl.line, message);
        match (&decl.select, decl.is_stable()) {
            (None, true) => Ok(ModKind::Stable),
            (None, false) => Ok(ModKind::Plain(Selection::FileOrder)),
            (Some(word), true) => Err(fail(word, "`select` is not used on a `stable` line")),
            (Some(word), false) if !matches!(self.stage, Some("lexical" | "analysis")) => {
                Err(fail(word, SELECT_OUTSIDE_TABLE_MESSAGE))
            }
            (Some(word), false) => {
                let unknown = || fail(word, &format!("the select policy is `longest`: `{}`", word.text));
                Selection::from_keyword(&word.text).map(ModKind::Plain).ok_or_else(unknown)
            }
        }
    }

    fn module_item(&mut self, path: &str, decl: &NameList) -> Result<(), SyntaxError> {
        let fail = |word: &Word, message: &str| word.error(path, decl.line, message);
        if decl.is_stable() && self.stage != Some("analysis") {
            return Err(fail(&decl.keyword, "a `stable` line is used only in analysis tables"));
        }
        let kind = self.mod_kind(path, decl)?;
        if kind == ModKind::Stable && let Some(extra) = decl.names.get(1) {
            return Err(fail(extra, "a `stable` line takes one name only"));
        }
        if kind.selects() && let Some(extra) = decl.names.get(1) {
            return Err(fail(extra, "a `mod` line with `select` takes one name only"));
        }
        for (index, module) in decl.names.iter().enumerate() {
            let name = module.text.as_str();
            if !is_module_path(name) {
                return Err(fail(module, MOD_PATH_MESSAGE));
            }
            if name.contains(MODULE_PATH_SEPARATOR) && !matches!(self.stage, Some("lexical" | "analysis" | "grammar" | "branch")) {
                return Err(fail(module, MOD_PATH_OUTSIDE_TABLE_MESSAGE));
            }
            let earlier = || decl.names[..index].iter().any(|earlier| earlier.text == name);
            if earlier() || self.items.iter().any(|item| matches!(item, FileItem::Mod(known, _) if known.text == name)) {
                return Err(fail(module, &format!("duplicate mod: {name}")));
            }
        }
        for module in &decl.names {
            self.items.push(FileItem::Mod(self.named_word(decl.line, module), kind));
        }
        Ok(())
    }

    fn rust_item(&mut self, path: &str, decl: &NameList) -> Result<(), SyntaxError> {
        let fail = |word: &Word, message: &str| word.error(path, decl.line, message);
        let Some(stage) = self.stage.and_then(rs::Stage::from_name) else {
            return Err(fail(&decl.keyword, RUST_OUTSIDE_TABLE_MESSAGE));
        };
        for (index, step) in decl.names.iter().enumerate() {
            let name = step.text.as_str();
            if !stage.rust_step_names().contains(&name) {
                let known = stage.rust_step_names().join("·");
                let message = format!("not a Rust step name of stage {}: {name} (possible: {known})", stage.name());
                return Err(fail(step, &message));
            }
            let earlier = || decl.names[..index].iter().any(|earlier| earlier.text == name);
            if earlier() || self.items.iter().any(|item| matches!(item, FileItem::Rust(known) if known.text == name)) {
                return Err(fail(step, &format!("duplicate rust step: {name}")));
            }
        }
        for step in &decl.names {
            self.items.push(FileItem::Rust(self.named_word(decl.line, step)));
        }
        Ok(())
    }

}

pub struct ModuleFile {
    pub path: String,
    pub text: String,
    pub module: String,
    pub(crate) children: Vec<usize>,
    pub(crate) common: Option<CommonFile>,
    pub(crate) rewrite: Option<RewriteFile>,
    pub(crate) parsed: ParsedFile,
}

impl ModuleFile {
    pub fn rewrite_phase(&self) -> Option<&str> {
        self.rewrite.as_ref().map(|rewrite| rewrite.file.header.phase.name())
    }

    pub fn rewrite_rule_ids(&self) -> impl Iterator<Item = (usize, &str)> {
        self.rewrite.iter().flat_map(|rewrite| rewrite.rules.iter().map(|rule| (rule.id.line, rule.id.text.as_str())))
    }
}

pub struct Modules {
    pub files: Vec<ModuleFile>,
    pub reader: Reader,
    stage: Option<String>,
}

impl Modules {
    pub fn stage(&self) -> Option<String> {
        self.stage.clone()
    }
}

fn declared_stage(path: &str, parsed: &ParsedFile) -> Result<Option<Named>, SyntaxError> {
    match parsed.items.first() {
        Some(FileItem::Stage(head)) => Ok(Some(head.clone())),
        _ if parsed.failure.is_none() => {
            let message = "no `phase` line (the first item of a file is a `phase` line)";
            Err(match parsed.items.first() {
                Some(FileItem::Mod(item, _) | FileItem::Rust(item) | FileItem::Guard(item)) => {
                    SyntaxError::new(path, item.site.line, (item.site.column, item.site.len), message)
                }
                _ => SyntaxError::file_wide(path, message),
            })
        }
        _ => Ok(None),
    }
}

struct ReadFile {
    stage: Option<Named>,
    parsed: ParsedFile,
    common: Option<CommonFile>,
    rewrite: Option<RewriteFile>,
}

fn common_stage(file: SourceId, common: &CommonFile) -> Named {
    let stage = &common.stage;
    Named {
        head_line: stage.line,
        text: stage.name.clone(),
        site: Site { file, line: stage.line, column: stage.column, len: stage.len },
    }
}

fn read_file(reader: Reader, index: usize, path: &str, text: &str) -> Result<ReadFile, SyntaxErrors> {
    let id = SourceId(index as u32);
    if reader == Reader::Common {
        let common = crate::unified::lower_common_source(path, text)?;
        let parsed = ParsedFile { items: Vec::new(), failure: None };
        return Ok(ReadFile { stage: Some(common_stage(id, &common)), parsed, common: Some(common), rewrite: None });
    }
    let rewrite = crate::unified::lower_rewrite_source(path, index as u32, text)?;
    let parsed = scan_rewrite(id, path, text, &rewrite.file);
    Ok(ReadFile { stage: declared_stage(path, &parsed)?, parsed, common: None, rewrite: Some(rewrite) })
}

fn module_file(graph: &SourceGraph, index: u32, reader: Reader) -> Result<(ModuleFile, Option<String>), SyntaxErrors> {
    let node = graph.node(index);
    let ReadFile { stage, parsed, common, rewrite } = read_file(reader, index as usize, &node.label, node.text)?;
    let file = ModuleFile {
        path: node.label.clone(),
        text: node.text.to_string(),
        module: String::new(),
        children: graph.children_of(index).map(|child| child.node as usize).collect(),
        common,
        rewrite,
        parsed,
    };
    Ok((file, stage.map(|stage| stage.text)))
}

fn name_modules(graph: &SourceGraph, files: &mut [ModuleFile], root_stage: Option<&str>) {
    let Some(root) = files.first_mut() else { return };
    root.module = root_stage.unwrap_or_default().to_string();
    for index in 0..files.len() {
        for child in graph.children_of(index as u32) {
            files[child.node as usize].module = format!("{}::{}", files[index].module, child.path);
        }
    }
}

pub fn load_modules(reader: Reader, tree: &SourceTree<'_>) -> Result<Modules, SyntaxErrors> {
    let graph = load_graph(reader, tree)?;
    let mut files = Vec::with_capacity(graph.nodes.len());
    let mut root_stage = None;
    let mut errors = SyntaxErrors::default();
    for index in 0..graph.nodes.len() {
        let Some((file, stage)) = errors.collect(module_file(&graph, index as u32, reader)) else { continue };
        files.push(file);
        if index == 0 {
            root_stage = stage;
        }
    }
    errors.into_result()?;
    name_modules(&graph, &mut files, root_stage.as_deref());
    Ok(Modules { files, reader, stage: root_stage })
}
