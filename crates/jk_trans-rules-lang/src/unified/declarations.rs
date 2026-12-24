use super::admit_declarations::{Admission, DeclarationItem, FileLevel, admit_declarations};
use jk_trans_rules_ir::class_ir::{ClassDef, ClassProgram, ForkDef, ForkProgram, MapDef, MapProgram};

use super::declared::{Declared, faults};
use super::error::{FileError, UnifiedError};
use super::lower_class;
use super::parse_file;
use crate::cst;
use crate::diag::{self, Diagnostic};
use crate::frontend::{self, CommonLists};
use crate::session::CompileSession;
use crate::sources::{SourceNode, SourceTree, walk};
use crate::syntax::SyntaxError;
use crate::uses;
use jk_trans_rules_ir::reader::Reader;
use std::rc::Rc;

const DECLARATION_READERS: [Reader; 2] = [Reader::Classes, Reader::Maps];

#[derive(Debug, Default)]
pub struct DeclarationDefs {
    classes: Vec<Declared<ClassDef>>,
    maps: Vec<Declared<MapDef>>,
    forks: Vec<Declared<ForkDef>>,
    fork_classes: Vec<Declared<String>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Declarations {
    pub classes: ClassProgram,
    pub maps: MapProgram,
    pub forks: ForkProgram,
}

impl DeclarationDefs {
    pub fn extend(&mut self, other: DeclarationDefs) {
        self.classes.extend(other.classes);
        self.maps.extend(other.maps);
        self.forks.extend(other.forks);
        self.fork_classes.extend(other.fork_classes);
    }

    pub fn finish(self) -> Result<Declarations, Vec<FileError>> {
        let errors = faults(&self.classes, &self.maps, &self.forks, &self.fork_classes);
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(Declarations {
            classes: ClassProgram::from_defs(self.classes.into_iter().map(|declared| declared.def).collect()),
            maps: MapProgram { maps: self.maps.into_iter().map(|declared| declared.def).collect() },
            forks: ForkProgram { forks: self.forks.into_iter().map(|declared| declared.def).collect() },
        })
    }
}

pub(crate) fn lower_declarations(
    path: &str,
    items: &[DeclarationItem<'_>],
    imported: &CommonLists,
) -> Result<DeclarationDefs, Vec<FileError>> {
    let mut errors: Vec<UnifiedError> = Vec::new();
    let lowered = lower_class::lower(items, imported, &mut errors);
    if errors.is_empty() {
        let classes = lowered.classes.into_iter().map(|declared| declared.in_file(path)).collect();
        let maps = lowered.maps.into_iter().map(|declared| declared.in_file(path)).collect();
        let forks = lowered.forks.into_iter().map(|declared| declared.in_file(path)).collect();
        let fork_classes = lowered.fork_classes.into_iter().map(|declared| declared.in_file(path)).collect();
        return Ok(DeclarationDefs { classes, maps, forks, fork_classes });
    }
    Err(errors.into_iter().map(|error| error.in_file(path)).collect())
}

pub fn declare_source(path: &str, source: &str) -> Result<Declarations, Vec<FileError>> {
    let file = parse_file(source).map_err(|error| vec![error.in_file(path)])?;
    let admission = Admission::of(Reader::Maps, FileLevel::Module);
    let items = admit_declarations(&file, admission).map_err(|error| vec![error.in_file(path)])?;
    let imported = CommonLists::default();
    let defs = lower_declarations(path, &items, &imported)?;
    let failed = |message: String| vec![UnifiedError::whole_file(message).in_file(path)];
    check_imports(path, source, &imported).map_err(|error| failed(error.to_string()))?;
    defs.finish()
}

fn check_imports(path: &str, text: &str, imported: &CommonLists) -> Result<(), SyntaxError> {
    let view = uses::FileView { file: path, text, module: None };
    uses::check(&[view], imported.registry())
}

fn common_lists(tree: &SourceTree<'_>, read_labels: &mut Vec<String>) -> Result<CommonLists, Vec<Diagnostic>> {
    let modules = cst::load_modules(Reader::Common, tree).map_err(|errors| diag::all_of(errors.0))?;
    read_labels.extend(modules.files.iter().map(|file| file.path.clone()));
    frontend::declared_lists(&modules).map_err(diag::all_of)
}

fn lower_checked(
    source: &SourceNode,
    admission: Admission,
    imported: &CommonLists,
) -> Result<DeclarationDefs, Vec<Diagnostic>> {
    let path = source.label.as_str();
    let admitted = admit_declarations(&source.file, admission);
    let items = admitted.map_err(|error| vec![Diagnostic::from(error.in_file(path))])?;
    let defs = lower_declarations(path, &items, imported).map_err(diag::all_of)?;
    check_imports(path, source.text, imported).map_err(|error| vec![Diagnostic::from(error)])?;
    Ok(defs)
}

pub fn load_declarations(tree: &SourceTree<'_>) -> Result<Declarations, Vec<Diagnostic>> {
    compute_declarations(tree).map(|(declarations, _)| declarations)
}

pub fn load_declarations_under(
    data_dir: &str,
    read: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Rc<Declarations>, Vec<Diagnostic>> {
    CompileSession::declarations(data_dir, read, |recording| {
        let (declarations, read_labels) = compute_declarations(&SourceTree::prefixed(data_dir))?;
        for label in &read_labels {
            recording(label).map_err(|reason| vec![Diagnostic::syntax(&reason)])?;
        }
        Ok(declarations)
    })
}

fn compute_declarations(tree: &SourceTree<'_>) -> Result<(Declarations, Vec<String>), Vec<Diagnostic>> {
    let mut read_labels = Vec::new();
    let imported = common_lists(tree, &mut read_labels)?;
    let mut all = DeclarationDefs::default();
    let mut errors = Vec::new();
    for reader in DECLARATION_READERS {
        let graph = match walk(reader, tree) {
            Ok(graph) => graph,
            Err(found) => {
                errors.extend(diag::all_of(found));
                continue;
            }
        };
        for (index, node) in graph.nodes.iter().enumerate() {
            let level = if index == 0 { FileLevel::Root } else { FileLevel::Module };
            match lower_checked(node, Admission::of(reader, level), &imported) {
                Ok(defs) => all.extend(defs),
                Err(found) => errors.extend(found),
            }
            read_labels.push(node.label.clone());
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let declarations = all.finish().map_err(diag::all_of)?;
    Ok((declarations, read_labels))
}
