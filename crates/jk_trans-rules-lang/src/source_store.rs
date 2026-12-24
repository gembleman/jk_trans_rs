use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jk_trans_rules_ir::path_key::{
    PATH_SEPARATOR, PathKey, lexical_clean, name_key, normal_names, os_name_key, relative_below,
    resolve_parents, spelled_path,
};
use jk_trans_rules_ir::reader::{Owner, Reader};
use jk_trans_rules_ir::rewrite_ir::RewriteIR;
use jk_trans_text::data_source::{
    PinnedTable, TableOrigin, install_file_reader, interned, pinned_tables,
};
use jk_trans_text::digest::{Digest, DigestBuilder};

use crate::required_checks::CHECK_LIST_VERSION;
use crate::session::CompileSession;
use crate::unified::{FileError, UnifiedError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum EntryKind {
    File = 0,
    Directory = 1,
    Link = 2,
}

impl EntryKind {
    fn of(file_type: std::fs::FileType) -> Self {
        if file_type.is_symlink() {
            Self::Link
        } else if file_type.is_dir() {
            Self::Directory
        } else {
            Self::File
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameIdentity {
    Folded,
    Os,
}

impl NameIdentity {
    fn key(self, name: &str) -> String {
        match self {
            Self::Folded => name_key(name),
            Self::Os => os_name_key(name),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct DirEntry {
    name: String,
    kind: EntryKind,
    key: String,
}

impl DirEntry {
    fn new(name: String, kind: EntryKind, identity: NameIdentity) -> Self {
        let key = identity.key(&name);
        DirEntry { name, kind, key }
    }
}

const CURRENT_DIR: &str = ".";

fn disk_path(spelled: &str) -> PathBuf {
    PathBuf::from(if spelled.is_empty() { CURRENT_DIR } else { spelled })
}

struct Anchored {
    anchor: String,
    names: Vec<String>,
}

impl Anchored {
    fn shown(&self) -> String {
        child_path(&self.anchor, &self.names.join("/"))
    }
}

enum Resolved {
    Entry { real: PathBuf, kind: EntryKind },
    Absent,
    Refused(Failure),
}

fn refused(message: String) -> Resolved {
    Resolved::Refused(Failure { kind: io::ErrorKind::InvalidInput, message })
}

fn misspelled(spelled: &str, real: &str) -> String {
    format!("{spelled}: case differs from the actual name {real}")
}

fn entry_in(dir: &str, listing: &Listing, wanted: &str) -> Result<Option<DirEntry>, Failure> {
    match listing {
        Listing::Directory(entries) => {
            Ok(entries.iter().find(|entry| entry.key == wanted).cloned())
        }
        Listing::File => Ok(None),
        Listing::Failed(failure) if failure.kind == io::ErrorKind::NotFound => Ok(None),
        Listing::Failed(failure) => {
            Err(Failure { kind: failure.kind, message: unlisted(dir, failure) })
        }
    }
}

#[derive(Default)]
enum TreeScope {
    #[default]
    OwnerOfPath,
    Entered(PathBuf),
}

pub struct EnteredTree {
    store: Rc<SourceStore>,
    previous: TreeScope,
}

impl Drop for EnteredTree {
    fn drop(&mut self) {
        *self.store.rules_tree.borrow_mut() = std::mem::take(&mut self.previous);
        self.store.rekey_staged();
    }
}

struct OwnerScope<'a> {
    store: &'a SourceStore,
    entered: bool,
}

impl Drop for OwnerScope<'_> {
    fn drop(&mut self) {
        if self.entered {
            *self.store.rules_tree.borrow_mut() = TreeScope::OwnerOfPath;
        }
    }
}

fn owning_tree(spelled: &str) -> Option<PathBuf> {
    let path = Path::new(spelled);
    let owned = Reader::file_tree(path).map(|(tree, _)| tree);
    owned.or_else(|| Reader::walk_tree(path).map(|walk| walk.tree))
}

#[derive(Clone, Copy, Debug)]
pub enum Descent {
    Unbounded,
    Levels(usize),
}

impl Descent {
    fn enters_below(self, level: usize) -> bool {
        match self {
            Descent::Unbounded => true,
            Descent::Levels(limit) => level < limit,
        }
    }
}

pub struct TreeWalk<'a> {
    pub descent: Descent,
    pub skipped_directories: &'a [&'a str],
}

#[derive(Default)]
pub struct WalkedTree {
    pub files: Vec<String>,
    pub unentered_directories: Vec<String>,
}


#[derive(Debug)]
pub struct WalkFailure {
    pub directory: String,
    pub message: String,
}

impl WalkFailure {
    pub fn positioned(self, label_prefix: &str) -> FileError {
        let label = format!("{label_prefix}{}", self.directory);
        UnifiedError::whole_file(self.message).in_file(&label)
    }
}

#[derive(Clone, Debug)]
struct Failure {
    kind: io::ErrorKind,
    message: String,
}

impl Failure {
    fn of(error: &io::Error) -> Self {
        Self { kind: error.kind(), message: error.to_string() }
    }

    fn error(&self) -> io::Error {
        io::Error::new(self.kind, self.message.clone())
    }
}

#[derive(Clone)]
enum Observed {
    Text(&'static str),
    Failed(Failure),
}

impl Observed {
    fn of_read(read: io::Result<String>) -> Self {
        match read {
            Ok(text) => Self::Text(interned(text)),
            Err(error) => Self::Failed(Failure::of(&error)),
        }
    }

    fn result(&self) -> io::Result<&'static str> {
        match self {
            Self::Text(text) => Ok(text),
            Self::Failed(failure) => Err(failure.error()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    File,
    Dir,
    Absent,
    StagedOverOtherKind,
    Failed(io::ErrorKind),
}

impl PathKind {
    fn require_known(self, path: &Path) -> Result<Self, String> {
        match self {
            Self::Failed(kind) => Err(format!("{}: cannot read: {kind}", path.display())),
            Self::StagedOverOtherKind => Err(kind_conflict(&path.display().to_string())),
            known => Ok(known),
        }
    }

    fn overlaid_by(self, staged: PathKind) -> PathKind {
        match self {
            PathKind::File | PathKind::Dir if self != staged => PathKind::StagedOverOtherKind,
            _ => staged,
        }
    }
}

fn kind_conflict(shown: &str) -> String {
    format!("{shown}: differs between file and folder on disk and in the uploaded files")
}

fn colliding_spellings(first: &str, second: &str) -> String {
    format!("{first} and {second} differ only in case or `.`/`..` segments and are the same path")
}

fn settled_below(spelled: &str, tree: &Path) -> Option<PathBuf> {
    let below = resolve_parents(&relative_below(Path::new(spelled), tree)?)?;
    normal_names(&below).map(|_| below)
}

fn observe_kind(path: &Path) -> PathKind {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => PathKind::Dir,
        Ok(_) => PathKind::File,
        Err(error) if error.kind() == io::ErrorKind::NotFound => PathKind::Absent,
        Err(error) => PathKind::Failed(error.kind()),
    }
}

#[derive(Clone)]
struct PinnedListing {
    identity: NameIdentity,
    listing: Listing,
}

#[derive(Clone)]
enum Listing {
    Directory(Vec<DirEntry>),
    File,
    Failed(Failure),
}

struct StagedFile {
    spelled: String,
    text: &'static str,
}

#[derive(Default)]
pub struct SourceStore {
    session_root: PathBuf,
    rules_tree: RefCell<TreeScope>,
    staged: RefCell<BTreeMap<PathKey, StagedFile>>,
    disk: RefCell<BTreeMap<PathKey, Observed>>,
    listings: RefCell<BTreeMap<PathKey, PinnedListing>>,
    kinds: RefCell<BTreeMap<PathKey, PathKind>>,
}

fn merged_entries(
    dir: &str,
    disk: Vec<DirEntry>,
    staged: Vec<DirEntry>,
) -> Result<Vec<DirEntry>, String> {
    let mut merged: BTreeMap<String, DirEntry> =
        disk.into_iter().map(|entry| (entry.key.clone(), entry)).collect();
    for entry in staged {
        match merged.entry(entry.key.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(entry);
            }
            Entry::Occupied(known) if known.get().kind != entry.kind => {
                return Err(kind_conflict(&child_path(dir, &known.get().name)));
            }
            Entry::Occupied(_) => {}
        }
    }
    let mut entries: Vec<DirEntry> = merged.into_values().collect();
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(entries)
}

fn child_path(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.to_owned() } else { format!("{}/{name}", dir.trim_end_matches('/')) }
}

fn linked(path: &Path) -> String {
    format!("{}: symbolic links are not read in the rules tree", path.display())
}

fn list_entries(path: &Path, identity: NameIdentity) -> io::Result<Vec<DirEntry>> {
    let mut listed = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let kind = EntryKind::of(entry.file_type()?);
        let name = entry.file_name().to_string_lossy().into_owned();
        listed.push(DirEntry::new(name, kind, identity));
    }
    listed.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(listed)
}

fn distinct_entries(dir: &str, identity: NameIdentity, entries: Vec<DirEntry>) -> Listing {
    if identity == NameIdentity::Os {
        return Listing::Directory(entries);
    }
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in &entries {
        if let Some(first) = seen.insert(&entry.key, &entry.name) {
            let message = colliding_spellings(&child_path(dir, first), &child_path(dir, &entry.name));
            return conflict_listing(message);
        }
    }
    Listing::Directory(entries)
}

fn observe_listing(dir: &str, identity: NameIdentity) -> Listing {
    let path = disk_path(dir);
    let observed = std::fs::metadata(&path).and_then(|metadata| {
        if metadata.is_file() {
            Ok(Listing::File)
        } else {
            list_entries(&path, identity).map(|entries| distinct_entries(dir, identity, entries))
        }
    });
    observed.unwrap_or_else(|error| Listing::Failed(Failure::of(&error)))
}

fn shown_dir(dir: &str) -> &str {
    if dir.is_empty() { CURRENT_DIR } else { dir }
}

fn unlisted(dir: &str, failure: &Failure) -> String {
    format!("{}: cannot read: {}", shown_dir(dir), failure.message)
}

fn listing_failure(dir: &str, failure: &Failure) -> WalkFailure {
    let message = format!("cannot read: {}", failure.message);
    WalkFailure { directory: shown_dir(dir).to_owned(), message }
}

fn conflict_listing(message: String) -> Listing {
    Listing::Failed(Failure { kind: io::ErrorKind::AlreadyExists, message })
}

impl SourceStore {
    pub fn rooted_at_current_dir() -> Self {
        let session_root =
            std::env::current_dir().map(|dir| lexical_clean(&dir)).unwrap_or_default();
        Self { session_root, ..Self::default() }
    }

    pub fn session_relative(&self, path: &Path) -> String {
        let absolute = self.session_root.join(path);
        match relative_below(&absolute, &self.session_root) {
            Some(relative) => spelled_path(&relative),
            None => spelled_path(&absolute),
        }
    }

    pub fn enter_rules_tree(self: &Rc<Self>, tree: &Path) -> EnteredTree {
        let entered = PathBuf::from(self.session_relative(tree));
        let previous = self.rules_tree.replace(TreeScope::Entered(entered));
        self.rekey_staged();
        EnteredTree { store: Rc::clone(self), previous }
    }

    fn is_unentered(&self) -> bool {
        matches!(*self.rules_tree.borrow(), TreeScope::OwnerOfPath)
    }

    fn os_resolved_spelling(&self, typed: &Path) -> Option<String> {
        let real = self.session_root.join(typed).canonicalize().ok()?;
        let root = self.session_root.canonicalize().ok()?;
        relative_below(&real, &root).map(|relative| spelled_path(&relative))
    }

    fn resolved_owned(&self, typed: &Path) -> Option<String> {
        let real = self.os_resolved_spelling(typed)?;
        owning_tree(&real).map(|_| real)
    }

    fn placed_spelling(&self, typed: &Path) -> String {
        let spelled = self.session_relative(typed);
        if !self.is_unentered() || owning_tree(&spelled).is_some() {
            return spelled;
        }
        self.resolved_owned(typed).unwrap_or(spelled)
    }

    pub fn owned_file(&self, typed: &Path) -> Option<(PathBuf, Owner)> {
        Reader::file_tree(typed)
            .or_else(|| Reader::file_tree(Path::new(&self.resolved_owned(typed)?)))
    }

    fn tree_for(&self, spelled: &str) -> Option<PathBuf> {
        match &*self.rules_tree.borrow() {
            TreeScope::Entered(tree) => Some(tree.clone()),
            TreeScope::OwnerOfPath => owning_tree(spelled),
        }
    }

    fn scoped_to(&self, spelled: &str) -> OwnerScope<'_> {
        let owner = if self.is_unentered() { owning_tree(spelled) } else { None };
        let entered = owner.is_some();
        if let Some(tree) = owner {
            *self.rules_tree.borrow_mut() = TreeScope::Entered(tree);
        }
        OwnerScope { store: self, entered }
    }

    fn below_tree(&self, spelled: &str) -> Option<(PathBuf, PathBuf)> {
        let tree = self.tree_for(spelled)?;
        let below = settled_below(spelled, &tree)?;
        Some((tree, below))
    }

    fn key_of_spelled(&self, spelled: &str) -> PathKey {
        match self.below_tree(spelled) {
            Some((tree, below)) => PathKey::in_tree(&spelled_path(&tree), &spelled_path(&below)),
            None => PathKey::outside_tree(spelled),
        }
    }

    fn identity_of(&self, dir: &str) -> NameIdentity {
        match self.below_tree(dir) {
            Some((_, below)) if !below.as_os_str().is_empty() => NameIdentity::Folded,
            _ => NameIdentity::Os,
        }
    }

    fn settled_spelling(&self, spelled: &str) -> String {
        let Some(tree) = self.tree_for(spelled) else { return spelled.to_owned() };
        match settled_below(spelled, &tree) {
            Some(below) => child_path(&spelled_path(&tree), &spelled_path(&below)),
            None => spelled.to_owned(),
        }
    }

    fn rekey_staged(&self) {
        let files = std::mem::take(&mut *self.staged.borrow_mut());
        let mut rekeyed = BTreeMap::new();
        for file in files.into_values() {
            rekeyed.entry(self.key_of_spelled(&file.spelled)).or_insert(file);
        }
        *self.staged.borrow_mut() = rekeyed;
    }

    fn anchored(&self, spelled: &str) -> Option<Anchored> {
        let tree = self.tree_for(spelled)?;
        let below = settled_below(spelled, &tree)?;
        let names = normal_names(&below).filter(|names| !names.is_empty())?;
        Some(Anchored { anchor: spelled_path(&tree), names })
    }

    fn resolve(&self, anchored: &Anchored) -> Resolved {
        let Some((last, parents)) = anchored.names.split_last() else {
            return Resolved::Absent;
        };
        let mut dir = anchored.anchor.clone();
        for name in parents {
            match self.step(&dir, name) {
                Ok(entry) if entry.kind == EntryKind::Directory => {
                    dir = child_path(&dir, &entry.name);
                }
                Ok(_) => return Resolved::Absent,
                Err(stopped) => return stopped,
            }
        }
        match self.step(&dir, last) {
            Ok(entry) => {
                let real = disk_path(&child_path(&dir, &entry.name));
                Resolved::Entry { real, kind: entry.kind }
            }
            Err(stopped) => stopped,
        }
    }

    fn step(&self, dir: &str, name: &str) -> Result<DirEntry, Resolved> {
        let entry = match self.entry_named(dir, name) {
            Ok(Some(entry)) => entry,
            Ok(None) => return Err(Resolved::Absent),
            Err(failure) => return Err(Resolved::Refused(failure)),
        };
        let real = child_path(dir, &entry.name);
        if entry.name != name {
            return Err(refused(misspelled(&child_path(dir, name), &real)));
        }
        if entry.kind == EntryKind::Link {
            return Err(refused(linked(&disk_path(&real))));
        }
        Ok(entry)
    }

    fn entry_named(&self, dir: &str, name: &str) -> Result<Option<DirEntry>, Failure> {
        let key = self.key_of_spelled(dir);
        let wanted = self.identity_of(dir).key(name);
        if self.has_staged_below(&key) {
            return entry_in(dir, &self.listing(dir), &wanted);
        }
        self.pin_listing(&key, dir);
        entry_in(dir, &self.listings.borrow()[&key].listing, &wanted)
    }

    fn has_staged_below(&self, dir: &PathKey) -> bool {
        let staged = self.staged.borrow();
        let mut below = staged.range::<PathKey, _>(dir.first_below()..);
        below.next().is_some_and(|(key, _)| key.is_below(dir))
    }

    fn key_of(&self, path: &Path) -> PathKey {
        self.key_of_spelled(&self.placed_spelling(path))
    }

    pub fn same_entry(&self, first: &Path, second: &Path) -> bool {
        self.key_of(first) == self.key_of(second)
    }

    pub fn stage(&self, files: BTreeMap<String, String>) -> Result<(), String> {
        let mut staged: BTreeMap<PathKey, StagedFile> = BTreeMap::new();
        for (path, text) in files {
            let spelled = self.session_relative(Path::new(&path));
            match staged.entry(self.key_of_spelled(&spelled)) {
                Entry::Vacant(slot) => {
                    slot.insert(StagedFile { spelled, text: interned(text) });
                }
                Entry::Occupied(known) => return Err(colliding_spellings(&known.get().spelled, &spelled)),
            }
        }
        *self.staged.borrow_mut() = staged;
        Ok(())
    }

    pub fn unstage(&self) {
        self.staged.borrow_mut().clear();
    }

    pub fn forget_file(&self, path: &Path) {
        let key = self.key_of(path);
        self.disk.borrow_mut().remove(&key);
        self.kinds.borrow_mut().remove(&key);
    }

    pub fn kind_of(&self, path: &Path) -> Result<PathKind, String> {
        let spelled = self.placed_spelling(path);
        let _scope = self.scoped_to(&spelled);
        let Some(anchored) = self.anchored(&spelled) else {
            let key = self.key_of_spelled(&spelled);
            let disk = self.disk_kind(&key, path);
            return self.overlaid_kind(&key, disk).require_known(path);
        };
        match self.resolve(&anchored) {
            Resolved::Entry { kind: EntryKind::File, .. } => Ok(PathKind::File),
            Resolved::Entry { .. } => Ok(PathKind::Dir),
            Resolved::Absent => Ok(PathKind::Absent),
            Resolved::Refused(failure) => Err(failure.message),
        }
    }

    fn overlaid_kind(&self, key: &PathKey, disk: PathKind) -> PathKind {
        match self.staged_kind(key) {
            Some(staged) => disk.overlaid_by(staged),
            None => disk,
        }
    }

    fn disk_kind(&self, key: &PathKey, path: &Path) -> PathKind {
        if let Some(known) = self.kinds.borrow().get(key) {
            return *known;
        }
        let observed = observe_kind(path);
        self.kinds.borrow_mut().insert(key.clone(), observed);
        observed
    }

    fn staged_kind(&self, key: &PathKey) -> Option<PathKind> {
        if self.staged.borrow().contains_key(key) {
            return Some(PathKind::File);
        }
        self.has_staged_below(key).then_some(PathKind::Dir)
    }

    pub fn read(&self, root: &Path, path: &str) -> Result<String, String> {
        self.read_file(&root.join(path))
            .map(str::to_owned)
            .map_err(|error| error.to_string())
    }

    pub fn read_file(&self, path: &Path) -> io::Result<&'static str> {
        let spelled = self.placed_spelling(path);
        let _scope = self.scoped_to(&spelled);
        let key = self.key_of_spelled(&spelled);
        let observed = match self.anchored(&spelled) {
            Some(anchored) => self.resolved_observation(&key, &anchored),
            None => self.staged_or_disk(&key, path),
        };
        observed.result()
    }

    pub fn read_disk_now_for_write_guard(path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn resolved_observation(&self, key: &PathKey, anchored: &Anchored) -> Observed {
        let failed = |kind, message| Observed::Failed(Failure { kind, message });
        match self.resolve(anchored) {
            Resolved::Entry { real, kind: EntryKind::File } => self.staged_or_disk(key, &real),
            Resolved::Entry { real, .. } => {
                let message = format!("{}: is a folder, not a file", real.display());
                failed(io::ErrorKind::InvalidInput, message)
            }
            Resolved::Absent => {
                failed(io::ErrorKind::NotFound, format!("{}: does not exist", anchored.shown()))
            }
            Resolved::Refused(failure) => Observed::Failed(failure),
        }
    }

    fn staged_or_disk(&self, key: &PathKey, path: &Path) -> Observed {
        let staged = self.staged.borrow().get(key).map(|file| file.text);
        match staged {
            Some(text) => Observed::Text(text),
            None => self.disk_observation(key, path),
        }
    }

    fn disk_observation(&self, key: &PathKey, path: &Path) -> Observed {
        if let Some(known) = self.disk.borrow().get(key) {
            return known.clone();
        }
        let observed = Observed::of_read(std::fs::read_to_string(path));
        self.disk.borrow_mut().insert(key.clone(), observed.clone());
        observed
    }

    fn listing(&self, dir: &str) -> Listing {
        let key = self.key_of_spelled(dir);
        self.pin_listing(&key, dir);
        let pinned = self.listings.borrow()[&key].clone();
        self.with_staged_entries(&key, dir, pinned)
    }

    fn pin_listing(&self, key: &PathKey, dir: &str) {
        if self.listings.borrow().contains_key(key) {
            return;
        }
        let identity = self.identity_of(dir);
        let listing = observe_listing(dir, identity);
        self.listings.borrow_mut().insert(key.clone(), PinnedListing { identity, listing });
    }

    fn with_staged_entries(&self, dir: &PathKey, shown: &str, pinned: PinnedListing) -> Listing {
        let PinnedListing { identity, listing } = pinned;
        let staged = self.staged_entries_in(dir, identity);
        let entries = match listing {
            Listing::Directory(entries) => entries,
            Listing::Failed(failure)
                if failure.kind == io::ErrorKind::NotFound && !staged.is_empty() =>
            {
                Vec::new()
            }
            Listing::File if !staged.is_empty() => return conflict_listing(kind_conflict(shown)),
            unmerged @ (Listing::File | Listing::Failed(_)) => return unmerged,
        };
        merged_entries(shown, entries, staged).map_or_else(conflict_listing, Listing::Directory)
    }

    fn staged_entries_in(&self, dir: &PathKey, identity: NameIdentity) -> Vec<DirEntry> {
        let depth = dir.depth();
        let mut entries = Vec::new();
        let staged = self.staged.borrow();
        let below = staged.range::<PathKey, _>(dir.first_below()..);
        for (_, file) in below.take_while(|(key, _)| key.is_below(dir)) {
            let spelled = self.settled_spelling(&file.spelled);
            let mut rest = spelled.split(PATH_SEPARATOR).skip(depth);
            let Some(name) = rest.next() else { continue };
            let kind = if rest.next().is_some() { EntryKind::Directory } else { EntryKind::File };
            entries.push(DirEntry::new(name.to_owned(), kind, identity));
        }
        entries.sort();
        entries.dedup();
        entries
    }

    pub fn files_under(
        &self,
        root: &Path,
        start: &str,
        walk: &TreeWalk<'_>,
    ) -> Result<WalkedTree, WalkFailure> {
        let start = start.replace('\\', "/");
        let spelled = self.session_relative(&root.join(&start));
        let _scope = self.scoped_to(&spelled);
        let resolved = self.anchored(&spelled).map(|anchored| self.resolve(&anchored));
        if let Some(Resolved::Refused(failure)) = resolved {
            let directory = shown_dir(&start).to_owned();
            return Err(WalkFailure { directory, message: failure.message });
        }
        let mut found = WalkedTree::default();
        self.collect_under(root, &start, 0, walk, &mut found)?;
        Ok(found)
    }

    fn collect_under(
        &self,
        root: &Path,
        dir: &str,
        level: usize,
        walk: &TreeWalk<'_>,
        found: &mut WalkedTree,
    ) -> Result<(), WalkFailure> {
        let entries = match self.listing(&self.session_relative(&root.join(dir))) {
            Listing::File => {
                found.files.push(dir.to_owned());
                return Ok(());
            }
            Listing::Failed(failure) => return Err(listing_failure(dir, &failure)),
            Listing::Directory(entries) => entries,
        };
        for entry in entries {
            let path = child_path(dir, &entry.name);
            let skipped = walk.skipped_directories.contains(&entry.name.as_str());
            match entry.kind {
                EntryKind::File => found.files.push(path),
                EntryKind::Link if !skipped => {
                    let message = linked(&root.join(&path));
                    return Err(WalkFailure { directory: path, message });
                }
                EntryKind::Directory | EntryKind::Link if skipped => {}
                EntryKind::Directory if walk.descent.enters_below(level) => {
                    self.collect_under(root, &path, level + 1, walk, found)?
                }
                EntryKind::Directory | EntryKind::Link => found.unentered_directories.push(path),
            }
        }
        Ok(())
    }

    fn table_input(&self, pinned: &PinnedTable) -> TableInput {
        match &pinned.origin {
            TableOrigin::Embedded => TableInput::Embedded,
            TableOrigin::Served { path, digest } => {
                TableInput::Served { path: self.key_of(path).into_string(), content: *digest }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableInput {
    Embedded,
    Served { path: String, content: Digest },
}

impl TableInput {
    pub fn write(&self, digest: &mut DigestBuilder) {
        match self {
            Self::Embedded => digest.write_framed(b"embedded"),
            Self::Served { path, content } => {
                digest.write_framed(b"served");
                digest.write_framed(path.as_bytes());
                digest.write(content);
            }
        }
    }
}

pub fn dependency_inputs() -> Vec<(&'static str, TableInput)> {
    let store = CompileSession::store();
    pinned_tables().map(|(table, pinned)| (table, store.table_input(pinned))).collect()
}

fn read_through_active_store(path: &Path) -> io::Result<&'static str> {
    CompileSession::store().read_file(path)
}

pub(crate) fn route_dependency_reads() {
    install_file_reader(read_through_active_store);
}

pub fn write_versions(digest: &mut DigestBuilder) {
    digest.write(&CHECK_LIST_VERSION.to_le_bytes());
    digest.write(&RewriteIR::schema_fingerprint().to_le_bytes());
}
