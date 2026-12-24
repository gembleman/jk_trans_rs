use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::rc::Rc;

use jk_trans_rules_ir::mod_edge::{EdgeSite, FileLink, ModEdge, path_components};
use jk_trans_rules_ir::path_key::PathKey;
use jk_trans_rules_ir::reader::{Imports, InputFormat, Reader, ReaderSpec, module_path};

use crate::cst::is_module_name;
use crate::session::CompileSession;
use crate::source_store::{Descent, PathKind, SourceStore, TreeWalk, WalkedTree};
use crate::syntax::SyntaxErrors;
use crate::unified::hir::{File, Item, Word};
use crate::unified::{FileError, Span, UnifiedError, file_syntax_errors};
use crate::uses::UseDecl;

const RULES_SUFFIX: &str = ".rules";
const COMPONENT_MESSAGE: &str = "a mod name is [a-z0-9_] words joined by `::` and cannot start with a digit";
const ORPHAN_MESSAGE: &str = "rule file that is in no mod";
const MISSING_MESSAGE: &str = "rule file is missing";
const RAW_INPUT_MESSAGE: &str = "not a rule file read by following mod";
const IMPORT_MESSAGE: &str = "this rule bundle is not imported with `use`";

#[derive(Clone, Copy)]
pub struct SourceTree<'a> {
    root: &'a Path,
    label_prefix: &'a str,
    root_file: Option<&'a str>,
}

impl<'a> SourceTree<'a> {
    pub fn at(root: &'a Path) -> Self {
        SourceTree { root, label_prefix: "", root_file: None }
    }

    pub fn prefixed(prefix: &'a str) -> Self {
        SourceTree { root: Path::new(prefix), label_prefix: prefix, root_file: None }
    }

    pub fn rooted_at_file(path: &'a str) -> Self {
        SourceTree { root: Path::new(""), label_prefix: "", root_file: Some(path) }
    }

    fn root_of(&self, reader: Reader) -> &'a str {
        self.root_file.unwrap_or(reader.root())
    }

    fn label(&self, relative: &str) -> String {
        format!("{}{relative}", self.label_prefix)
    }
}

pub struct SourceNode {
    pub relative: String,
    pub label: String,
    pub depth: u8,
    pub text: &'static str,
    pub file: Rc<File>,
}

pub struct SourceEdge {
    pub parent: u32,
    pub child: Option<u32>,
    pub declared: ModEdge,
}

pub struct SourceGraph {
    pub reader: Reader,
    pub nodes: Vec<SourceNode>,
    pub edges: Vec<SourceEdge>,
}

#[derive(Clone, Copy)]
pub struct Child<'g> {
    pub node: u32,
    pub path: &'g str,
    pub site: EdgeSite,
}

pub enum Step<T> {
    Own(T),
    Child(u32),
}

impl SourceEdge {
    fn file_child(&self) -> Option<Child<'_>> {
        match (&self.declared, self.child) {
            (ModEdge::File { path, site, .. }, Some(node)) => Some(Child { node, path, site: *site }),
            _ => None,
        }
    }
}

fn source_key(relative: &str) -> PathKey {
    PathKey::of(Path::new(relative))
}

impl SourceGraph {
    pub fn labelled_files(&self) -> Vec<(String, Rc<File>)> {
        self.nodes.iter().map(|node| (node.label.clone(), Rc::clone(&node.file))).collect()
    }

    pub fn node(&self, index: u32) -> &SourceNode {
        &self.nodes[index as usize]
    }

    pub fn children_of(&self, parent: u32) -> impl Iterator<Item = Child<'_>> {
        self.edges.iter().filter(move |edge| edge.parent == parent).filter_map(SourceEdge::file_child)
    }

    pub fn in_declaration_order<T>(
        &self,
        node: u32,
        own: Vec<T>,
        line_of: impl Fn(&T) -> usize,
    ) -> Vec<Step<T>> {
        let mut children = self.children_of(node).peekable();
        let mut steps = Vec::new();
        for item in own {
            let line = line_of(&item);
            while let Some(child) = children.next_if(|child| (child.site.line as usize) < line) {
                steps.push(Step::Child(child.node));
            }
            steps.push(Step::Own(item));
        }
        steps.extend(children.map(|child| Step::Child(child.node)));
        steps
    }
}

fn walked<'t>(reader: Reader, tree: &'t SourceTree<'t>) -> Result<Walker<'t>, Vec<FileError>> {
    let spec = reader.spec();
    if spec.input != InputFormat::Rules {
        let error = UnifiedError::whole_file(RAW_INPUT_MESSAGE).in_file(&tree.label(tree.root_of(reader)));
        return Err(vec![error]);
    }
    let mut walker = Walker::new(spec, tree);
    walker.visit_root().map_err(|error| vec![error])?;
    walker.report_orphans();
    Ok(walker)
}

pub fn walk(reader: Reader, tree: &SourceTree<'_>) -> Result<SourceGraph, Vec<FileError>> {
    walked(reader, tree)?.finish()
}

pub(crate) fn load_graph(reader: Reader, tree: &SourceTree<'_>) -> Result<SourceGraph, SyntaxErrors> {
    walk(reader, tree).map_err(file_syntax_errors)
}

pub fn require_member(
    reader: Reader,
    tree: &SourceTree<'_>,
    relative: &str,
) -> Result<(), Vec<FileError>> {
    let mut walker = walked(reader, tree)?;
    if !walker.accounts_for(&source_key(relative)) {
        let error = walker.unnamed_file_error(relative);
        walker.errors.push(error);
    }
    walker.finish().map(|_| ())
}

pub fn edges_of(file: &File) -> Vec<ModEdge> {
    let mut edges = Vec::new();
    for (item_index, item) in file.items.iter().enumerate() {
        match item {
            Item::Module(decl) => {
                let link = if decl.is_stable() { FileLink::Stable } else { FileLink::Mod };
                edges.extend(decl.names.iter().map(|word| ModEdge::File {
                    link,
                    path: word.text.clone(),
                    site: site_of(item_index, decl.line, word),
                }));
            }
            Item::RustStep(decl) => edges.push(ModEdge::RustSteps {
                names: decl.names.iter().map(|word| word.text.clone()).collect(),
                site: site_of(item_index, decl.line, &decl.keyword),
            }),
            _ => {}
        }
    }
    edges
}

fn site_of(item_index: usize, line: usize, word: &Word) -> EdgeSite {
    EdgeSite {
        item_index: saturating(item_index),
        line: saturating(line),
        column: saturating(word.column + 1),
        width: saturating(word.text.len().max(1)),
    }
}

fn saturating(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn error_at(site: &EdgeSite, label: &str, message: impl Into<String>) -> FileError {
    let column = site.column.saturating_sub(1) as usize;
    let span = Span { line: site.line as usize, column, len: site.width as usize };
    UnifiedError::at(span, message).in_file(label)
}

fn import_error(import: &UseDecl, label: &str) -> FileError {
    UnifiedError::at(import.keyword, IMPORT_MESSAGE).in_file(label)
}

fn orphan_error(label: &str) -> FileError {
    UnifiedError::whole_file(ORPHAN_MESSAGE).in_file(label)
}

fn too_deep(depth: usize, max_depth: u8) -> String {
    format!("mod depth {depth}: this rule bundle is read only up to {max_depth} (root=0)")
}

fn unreadable(error: &io::Error) -> String {
    format!("cannot read: {error}")
}

struct Walker<'t> {
    spec: ReaderSpec,
    tree: &'t SourceTree<'t>,
    store: Rc<SourceStore>,
    nodes: Vec<SourceNode>,
    edges: Vec<SourceEdge>,
    attempted: BTreeSet<PathKey>,
    named: BTreeSet<PathKey>,
    orphaned: BTreeSet<PathKey>,
    errors: Vec<FileError>,
}

impl<'t> Walker<'t> {
    fn new(spec: ReaderSpec, tree: &'t SourceTree<'t>) -> Self {
        Walker {
            spec,
            tree,
            store: CompileSession::store(),
            nodes: Vec::new(),
            edges: Vec::new(),
            attempted: BTreeSet::new(),
            named: BTreeSet::new(),
            orphaned: BTreeSet::new(),
            errors: Vec::new(),
        }
    }

    fn read(&self, relative: &str) -> io::Result<&'static str> {
        self.store.read_file(&self.tree.root.join(relative))
    }

    fn accounts_for(&self, key: &PathKey) -> bool {
        [&self.attempted, &self.named, &self.orphaned].iter().any(|known| known.contains(key))
    }

    fn unnamed_file_error(&self, relative: &str) -> FileError {
        let label = self.tree.label(relative);
        let path = self.tree.root.join(relative);
        match self.store.kind_of(&path) {
            Err(message) => UnifiedError::whole_file(message).in_file(&label),
            Ok(PathKind::File) => orphan_error(&label),
            Ok(_) => UnifiedError::whole_file(MISSING_MESSAGE).in_file(&label),
        }
    }

    fn visit_root(&mut self) -> Result<(), FileError> {
        let relative = self.tree.root_of(self.spec.reader).to_string();
        self.attempted.insert(source_key(&relative));
        let text = self.read(&relative).map_err(|error| {
            UnifiedError::whole_file(unreadable(&error)).in_file(&self.tree.label(&relative))
        })?;
        self.enter(relative, 0, text).map(|_| ())
    }

    fn enter(
        &mut self,
        relative: String,
        depth: usize,
        text: &'static str,
    ) -> Result<u32, FileError> {
        let label = self.tree.label(&relative);
        let file = CompileSession::parse(&label, text)?;
        let head = self.spec.head;
        if file.header.phase != head {
            let found = file.header.phase.name();
            let message = format!("phase must be {}: {found}", head.name());
            return Err(UnifiedError::at(file.header.head, message).in_file(&label));
        }
        if let Some(import) = self.rejected_import(&file) {
            return Err(import_error(import, &label));
        }
        let index = saturating(self.nodes.len());
        let declared = edges_of(&file);
        let depth = u8::try_from(depth).unwrap_or(u8::MAX);
        self.nodes.push(SourceNode { relative, label, depth, text, file });
        for edge in declared {
            let child = self.follow(index, &edge);
            self.edges.push(SourceEdge { parent: index, child, declared: edge });
        }
        Ok(index)
    }

    fn rejected_import<'f>(&self, file: &'f File) -> Option<&'f UseDecl> {
        match self.spec.imports {
            Imports::Header => None,
            Imports::Forbidden => file.uses.first(),
        }
    }

    fn follow(&mut self, parent: u32, edge: &ModEdge) -> Option<u32> {
        let ModEdge::File { path, site, .. } = edge else { return None };
        let node = &self.nodes[parent as usize];
        let (label, parent_relative) = (node.label.clone(), node.relative.clone());
        let depth = usize::from(node.depth) + path_components(path).count();
        let relative = module_path(&parent_relative, path);
        let key = source_key(&relative);
        self.named.insert(key.clone());
        let rejection = if !path_components(path).all(is_module_name) {
            Some(COMPONENT_MESSAGE.to_string())
        } else if depth > usize::from(self.spec.max_depth) {
            Some(too_deep(depth, self.spec.max_depth))
        } else {
            None
        };
        if let Some(message) = rejection {
            self.errors.push(error_at(site, &label, message));
            return None;
        }
        if !self.attempted.insert(key) {
            self.errors.push(error_at(site, &label, format!("the same file is read twice: {relative}")));
            return None;
        }
        let text = match self.read(&relative) {
            Ok(text) => text,
            Err(error) => {
                let message = format!("{relative}: {}", unreadable(&error));
                self.errors.push(error_at(site, &label, message));
                return None;
            }
        };
        match self.enter(relative, depth, text) {
            Ok(index) => Some(index),
            Err(error) => {
                self.errors.push(error);
                None
            }
        }
    }

    fn report_orphans(&mut self) {
        if self.spec.max_depth == 0 || self.tree.root_file.is_some() {
            return;
        }
        let listed = match self.listed_children() {
            Ok(listed) => listed,
            Err(error) => {
                self.errors.push(error);
                return;
            }
        };
        for path in listed.files {
            let key = source_key(&path);
            if key.ends_with(RULES_SUFFIX) && !self.accounts_for(&key) {
                self.errors.push(orphan_error(&self.tree.label(&path)));
                self.orphaned.insert(key);
            }
        }
        let directory_depth = source_key(self.spec.reader.directory()).depth();
        for path in listed.unentered_directories {
            let depth = source_key(&path).depth() - directory_depth;
            let label = self.tree.label(&path);
            let message = too_deep(depth, self.spec.max_depth);
            self.errors.push(UnifiedError::whole_file(message).in_file(&label));
        }
    }

    fn listed_children(&self) -> Result<WalkedTree, FileError> {
        let directory = self.spec.reader.directory();
        let path = self.tree.root.join(directory);
        let directory_label = self.tree.label(directory);
        let kind = self.store.kind_of(&path).map_err(|message| {
            UnifiedError::whole_file(message).in_file(&directory_label)
        })?;
        if kind == PathKind::Absent {
            return Ok(WalkedTree::default());
        }
        let over_deep_level = Descent::Levels(usize::from(self.spec.max_depth));
        let walk = TreeWalk { descent: over_deep_level, skipped_directories: &[] };
        let walked = self.store.files_under(self.tree.root, directory, &walk);
        walked.map_err(|failure| failure.positioned(self.tree.label_prefix))
    }

    fn finish(self) -> Result<SourceGraph, Vec<FileError>> {
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        Ok(SourceGraph { reader: self.spec.reader, nodes: self.nodes, edges: self.edges })
    }
}
