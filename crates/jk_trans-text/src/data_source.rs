use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::digest::{Digest, content_digest};
use crate::weights_store;

const DATA_DIR_VARIABLE: &str = "JK_TRANS_DATA_DIR";

macro_rules! runtime_files {
    ($($kind:ident $name:ident = $path:literal;)+) => {
        pub mod file {
            $(pub const $name: &str = $path;)+
        }

        runtime_files! { @collect [] [] $($kind $name;)+ }
    };
    (@collect [$($runtime:ident,)*] [$($model:ident,)*]) => {
        pub static RUNTIME_FILES: &[&str] = &[$(file::$runtime,)*];
        static MODEL_FILES: &[&str] = &[$(file::$model,)*];
    };
    (
        @collect [$($runtime:ident,)*] [$($model:ident,)*]
        model_runtime $name:ident; $($rest:tt)*
    ) => {
        runtime_files! { @collect [$($runtime,)* $name,] [$($model,)* $name,] $($rest)* }
    };
    (
        @collect [$($runtime:ident,)*] [$($model:ident,)*]
        embedded_runtime $name:ident; $($rest:tt)*
    ) => {
        runtime_files! { @collect [$($runtime,)* $name,] [$($model,)*] $($rest)* }
    };
    (
        @collect [$($runtime:ident,)*] [$($model:ident,)*]
        packed_runtime $name:ident; $($rest:tt)*
    ) => {
        runtime_files! { @collect [$($runtime,)* $name,] [$($model,)*] $($rest)* }
    };
    (
        @collect [$($runtime:ident,)*] [$($model:ident,)*]
        runtime $name:ident; $($rest:tt)*
    ) => {
        runtime_files! { @collect [$($runtime,)* $name,] [$($model,)*] $($rest)* }
    };
    (
        @collect [$($runtime:ident,)*] [$($model:ident,)*]
        embedded $name:ident; $($rest:tt)*
    ) => {
        runtime_files! { @collect [$($runtime,)*] [$($model,)*] $($rest)* }
    };
    (
        @collect [$($runtime:ident,)*] [$($model:ident,)*]
        path_only $name:ident; $($rest:tt)*
    ) => {
        runtime_files! { @collect [$($runtime,)*] [$($model,)*] $($rest)* }
    };
}

include!("../../jk_trans-data/src/runtime_files.in");

static DATA_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();

static ROOT_ONLY: AtomicBool = AtomicBool::new(false);

pub fn data_dir() -> Option<&'static Path> {
    DATA_DIR.get_or_init(|| std::env::var_os(DATA_DIR_VARIABLE).map(PathBuf::from)).as_deref()
}

pub fn bind_data_dir_root_only(root: &Path) -> Result<(), String> {
    match DATA_DIR.get_or_init(|| Some(root.to_owned())) {
        Some(dir) if same_directory(dir, root) => {
            ROOT_ONLY.store(true, Ordering::Relaxed);
            Ok(())
        }
        Some(dir) => Err(bound_elsewhere(&dir.display().to_string(), root)),
        None => Err(bound_elsewhere("embedded tables", root)),
    }
}

fn bound_elsewhere(bound: &str, root: &Path) -> String {
    format!("table root is already bound to {bound}: differs from {}", root.display())
}

fn same_directory(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

pub type EmbeddedProvider = fn(&str) -> Option<&'static str>;
pub type PackedModelProvider = fn(&str) -> Option<&'static [u8]>;

enum EmbeddedSource {
    Provider(EmbeddedProvider, Option<PackedModelProvider>),
    SourceTree(PathBuf),
}

static EMBEDDED: OnceLock<EmbeddedSource> = OnceLock::new();

pub fn install_embedded(provider: EmbeddedProvider) {
    EMBEDDED.get_or_init(|| EmbeddedSource::Provider(provider, None));
}

pub fn install_embedded_models(provider: EmbeddedProvider, packed: PackedModelProvider) {
    EMBEDDED.get_or_init(|| EmbeddedSource::Provider(provider, Some(packed)));
}

pub enum ModelSource {
    Packed(&'static [u8]),
    Text(&'static str),
}

pub fn model_source(file: &'static str) -> ModelSource {
    if let Some(text) = override_text(file) {
        return ModelSource::Text(text);
    }
    if let Some(EmbeddedSource::Provider(_, Some(provider))) = EMBEDDED.get()
        && let Some(bytes) = provider(file)
    {
        return ModelSource::Packed(bytes);
    }
    ModelSource::Text(embedded_text(file))
}

pub fn install_source_tree(root: &Path) {
    let _ = DATA_DIR.set(None);
    EMBEDDED.get_or_init(|| EmbeddedSource::SourceTree(root.to_owned()));
}

pub fn embedded_text(file: &str) -> &'static str {
    let source = EMBEDDED
        .get()
        .unwrap_or_else(|| panic!("{file}: no embedded table provider is registered (install_embedded)"));
    match source {
        EmbeddedSource::Provider(provider, packed) => {
            provider(file)
                .or_else(|| packed.and_then(|provider| packed_text(file, provider)))
                .unwrap_or_else(|| panic!("{file}: file is not in the embedded table provider"))
        }
        EmbeddedSource::SourceTree(root) => source_tree_text(root, file),
    }
}

static PACKED_TEXTS: Mutex<BTreeMap<&'static str, &'static str>> = Mutex::new(BTreeMap::new());

fn packed_text(file: &str, provider: PackedModelProvider) -> Option<&'static str> {
    let bytes = provider(file)?;
    let file = RUNTIME_FILES.iter().copied().find(|&path| path == file)?;
    let mut texts = PACKED_TEXTS.lock().unwrap_or_else(PoisonError::into_inner);
    Some(*texts.entry(file).or_insert_with(|| {
        let text = crate::linear_model::LinearModels::from_binary(file, bytes)
            .and_then(|models| models.to_text())
            .unwrap_or_else(|error| panic!("{error}"));
        Box::leak(text.into_boxed_str())
    }))
}

fn source_tree_served(root: &Path, file: &str) -> ServedFile {
    let path =
        weights_store::source_path(root, file).unwrap_or_else(|message| panic!("{message}"));
    let text = read_file_text(&path)
        .unwrap_or_else(|error| panic!("{}: could not read the source tree table: {error}", path.display()));
    ServedFile { path, text }
}

fn source_tree_text(root: &Path, file: &str) -> &'static str {
    source_tree_served(root, file).text
}

static INTERNED: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

pub fn interned(text: String) -> &'static str {
    let mut texts = INTERNED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&known) = texts.get(text.as_str()) {
        return known;
    }
    let text: &'static str = text.leak();
    texts.insert(text);
    text
}

pub fn table_text(relative: &'static str, embedded: &'static str) -> &'static str {
    override_text(relative).unwrap_or(embedded)
}

pub fn selected_table_text(relative: &'static str) -> &'static str {
    match pinned_table(relative) {
        Some(pinned) => pinned.text,
        None => override_text(relative).unwrap_or_else(|| embedded_text(relative)),
    }
}

static ANNOUNCED_OVERRIDES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

fn announce_override(relative: &'static str, path: &Path) {
    if ROOT_ONLY.load(Ordering::Relaxed) || !MODEL_FILES.contains(&relative) {
        return;
    }
    let mut announced = ANNOUNCED_OVERRIDES.lock().unwrap_or_else(PoisonError::into_inner);
    if announced.insert(relative) {
        eprintln!("{DATA_DIR_VARIABLE} override: {}", path.display());
    }
}

fn is_absence_outside_bound_root(error: &std::io::Error) -> bool {
    error.kind() == ErrorKind::NotFound && !ROOT_ONLY.load(Ordering::Relaxed)
}

fn unreadable_override(shown: &Path, detail: &str) -> Option<ServedFile> {
    if ROOT_ONLY.load(Ordering::Relaxed) {
        panic!(
            "{}: could not read the table of the bound root (the embedded table is not substituted): {detail}",
            shown.display()
        );
    }
    eprintln!("{DATA_DIR_VARIABLE}: failed to read {}, using the embedded table: {detail}", shown.display());
    None
}

fn override_path(dir: &Path, relative: &str) -> Result<PathBuf, String> {
    if ROOT_ONLY.load(Ordering::Relaxed) {
        weights_store::source_path(dir, relative)
    } else {
        Ok(dir.join(relative))
    }
}

pub type FileReader = fn(&Path) -> std::io::Result<&'static str>;

static FILE_READER: OnceLock<FileReader> = OnceLock::new();

pub fn install_file_reader(reader: FileReader) {
    let installed = FILE_READER.get_or_init(|| reader);
    assert!(
        std::ptr::fn_addr_eq(*installed, reader),
        "a different table file reader function is already installed"
    );
}

pub fn read_file_text(path: &Path) -> std::io::Result<&'static str> {
    match FILE_READER.get() {
        Some(reader) => reader(path),
        None => std::fs::read_to_string(path).map(interned),
    }
}

#[derive(Clone, Debug)]
struct ServedFile {
    path: PathBuf,
    text: &'static str,
}

#[derive(Clone, Debug)]
pub enum TableOrigin {
    Embedded,
    Served { path: PathBuf, digest: Digest },
}

#[derive(Debug)]
pub struct PinnedTable {
    pub origin: TableOrigin,
    pub text: &'static str,
}

impl PinnedTable {
    fn served(served: ServedFile) -> Self {
        let digest = content_digest(served.text.as_bytes());
        Self { origin: TableOrigin::Served { path: served.path, digest }, text: served.text }
    }
}

pub const PINNED_TABLES: &[&str] =
    &[file::WLSP_CATEGORY, file::WLSP_NOUN, file::NOUN_FACET_RANGES, file::ANCHOR_FREQ];

static PINNED: [OnceLock<PinnedTable>; PINNED_TABLES.len()] =
    [const { OnceLock::new() }; PINNED_TABLES.len()];

fn pin(slot: usize) -> &'static PinnedTable {
    PINNED[slot].get_or_init(|| resolve_table(PINNED_TABLES[slot]))
}

pub fn pinned_table(relative: &str) -> Option<&'static PinnedTable> {
    PINNED_TABLES.iter().position(|&table| table == relative).map(pin)
}

pub fn pinned_tables() -> impl Iterator<Item = (&'static str, &'static PinnedTable)> {
    PINNED_TABLES.iter().enumerate().map(|(slot, &table)| (table, pin(slot)))
}

fn resolve_table(relative: &'static str) -> PinnedTable {
    if let Some(served) = override_served(relative) {
        return PinnedTable::served(served);
    }
    match EMBEDDED.get() {
        Some(EmbeddedSource::SourceTree(root)) => {
            PinnedTable::served(source_tree_served(root, relative))
        }
        _ => PinnedTable { origin: TableOrigin::Embedded, text: embedded_text(relative) },
    }
}

fn override_text(relative: &'static str) -> Option<&'static str> {
    override_served(relative).map(|served| served.text)
}

fn override_served(relative: &'static str) -> Option<ServedFile> {
    let dir = data_dir()?;
    let path = match override_path(dir, relative) {
        Ok(path) => path,
        Err(message) => return unreadable_override(&dir.join(relative), &message),
    };
    match read_file_text(&path) {
        Ok(text) => {
            announce_override(relative, &path);
            Some(ServedFile { path, text })
        }
        Err(error) if is_absence_outside_bound_root(&error) => None,
        Err(error) => unreadable_override(&path, &error.to_string()),
    }
}
