use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use jk_trans_text::digest::{Digest, content_digest};

use crate::source_store::{SourceStore, route_dependency_reads};
use crate::unified::{Declarations, FileError, UnifiedError};
use crate::unified::hir::File;
use crate::unified::parse_file;

struct ParsedSource {
    digest: Digest,
    file: Rc<File>,
}

pub type SourceReader<'a> = &'a dyn Fn(&str) -> Result<String, String>;

struct ReadSource {
    path: String,
    digest: Digest,
}

struct LoadedDeclarations {
    reads: Vec<ReadSource>,
    declarations: Rc<Declarations>,
}

impl ReadSource {
    fn of(path: &str, text: &str) -> Self {
        Self { path: path.to_string(), digest: content_digest(text.as_bytes()) }
    }

    fn unchanged(&self, read: SourceReader<'_>) -> bool {
        read(&self.path).is_ok_and(|text| content_digest(text.as_bytes()) == self.digest)
    }
}

impl LoadedDeclarations {
    fn still_current(&self, read: SourceReader<'_>) -> bool {
        self.reads.iter().all(|source| source.unchanged(read))
    }
}

#[derive(Default)]
pub struct CompileSession {
    store: Rc<SourceStore>,
    parsed: RefCell<HashMap<String, ParsedSource>>,
    declarations: RefCell<HashMap<String, LoadedDeclarations>>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Rc<CompileSession>>> = const { RefCell::new(None) };
}

struct Installed {
    owns: bool,
}

impl Drop for Installed {
    fn drop(&mut self) {
        if self.owns {
            ACTIVE.with(|active| active.borrow_mut().take());
        }
    }
}

impl CompileSession {
    fn started() -> Self {
        Self { store: Rc::new(SourceStore::rooted_at_current_dir()), ..Self::default() }
    }

    pub fn scope<R>(run: impl FnOnce() -> R) -> R {
        route_dependency_reads();
        let owns = ACTIVE.with(|active| {
            let mut active = active.borrow_mut();
            let vacant = active.is_none();
            if vacant {
                *active = Some(Rc::new(CompileSession::started()));
            }
            vacant
        });
        let _installed = Installed { owns };
        run()
    }

    pub fn store() -> Rc<SourceStore> {
        let active = ACTIVE.with(|active| active.borrow().clone());
        active.map(|session| Rc::clone(&session.store)).unwrap_or_default()
    }

    pub fn reader(root: &Path) -> impl Fn(&str) -> Result<String, String> + '_ {
        move |path| Self::store().read(root, path)
    }

    pub fn parse(path: &str, source: &str) -> Result<Rc<File>, FileError> {
        let active = ACTIVE.with(|active| active.borrow().clone());
        let parsed = match active {
            Some(session) => session.parse_once(path, source),
            None => parse_file(source).map(Rc::new),
        };
        parsed.map_err(|error| error.in_file(path))
    }

    pub fn declarations<E>(
        data_dir: &str,
        read: SourceReader<'_>,
        load: impl FnOnce(SourceReader<'_>) -> Result<Declarations, E>,
    ) -> Result<Rc<Declarations>, E> {
        let active = ACTIVE.with(|active| active.borrow().clone());
        match active {
            Some(session) => session.declarations_once(data_dir, read, load),
            None => load(read).map(Rc::new),
        }
    }

    fn declarations_once<E>(
        &self,
        data_dir: &str,
        read: SourceReader<'_>,
        load: impl FnOnce(SourceReader<'_>) -> Result<Declarations, E>,
    ) -> Result<Rc<Declarations>, E> {
        if let Some(known) = self.current_declarations(data_dir, read) {
            return Ok(known);
        }
        let reads = RefCell::new(Vec::new());
        let recording = |path: &str| -> Result<String, String> {
            let text = read(path)?;
            reads.borrow_mut().push(ReadSource::of(path, &text));
            Ok(text)
        };
        let declarations = Rc::new(load(&recording)?);
        let loaded = LoadedDeclarations {
            reads: reads.into_inner(),
            declarations: Rc::clone(&declarations),
        };
        self.declarations.borrow_mut().insert(data_dir.to_string(), loaded);
        Ok(declarations)
    }

    fn current_declarations(
        &self,
        data_dir: &str,
        read: SourceReader<'_>,
    ) -> Option<Rc<Declarations>> {
        let cache = self.declarations.borrow();
        let known = cache.get(data_dir)?;
        known.still_current(read).then(|| Rc::clone(&known.declarations))
    }

    fn parse_once(&self, path: &str, source: &str) -> Result<Rc<File>, UnifiedError> {
        let digest = content_digest(source.as_bytes());
        if let Some(known) = self.parsed.borrow().get(path).filter(|known| known.digest == digest) {
            return Ok(Rc::clone(&known.file));
        }
        let file = Rc::new(parse_file(source)?);
        let parsed = ParsedSource { digest, file: Rc::clone(&file) };
        self.parsed.borrow_mut().insert(path.to_string(), parsed);
        Ok(file)
    }
}
