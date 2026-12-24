use std::collections::BTreeSet;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use sha2::{Digest, Sha256};

pub const LOCK_FILE: &str = "data/korean/weights.lock";
pub const STORE_VARIABLE: &str = "JK_TRANS_WEIGHTS_DIR";

const LOCK_HEADER: &str = "path\tsha256\tbytes";
const STORE_FOLDER: &str = "jk_trans_weights";
const STORE_EXTENSION: &str = "tsv";
const SHA256_HEX_LENGTH: usize = 64;
const READ_CHUNK_BYTES: usize = 1 << 20;

pub struct LockEntry {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

static VERIFIED_STORE_FILES: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn is_logical_path(path: &str) -> bool {
    !path.contains(['\\', ':'])
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

fn is_sha256_hex(text: &str) -> bool {
    let is_lower_hex = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    text.len() == SHA256_HEX_LENGTH && text.bytes().all(is_lower_hex)
}

fn parse_decimal(text: &str) -> Option<u64> {
    let canonical = text == "0" || !text.starts_with('0');
    if canonical && text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

fn parse_entry(line: &str) -> Result<LockEntry, &'static str> {
    let cells: Vec<&str> = line.split('\t').collect();
    let [path, sha256, bytes] = cells.as_slice() else {
        return Err("the columns are not the three path, sha256, bytes");
    };
    if !is_logical_path(path) {
        return Err("path is not a slash-separated repository-relative path");
    }
    if !is_sha256_hex(sha256) {
        return Err("sha256 is not 64 lowercase hex digits");
    }
    let bytes = parse_decimal(bytes).ok_or("bytes is not a decimal number without leading zeros")?;
    Ok(LockEntry {
        path: (*path).to_owned(),
        sha256: (*sha256).to_owned(),
        bytes,
    })
}

pub fn parse_lock(text: &str) -> Result<Vec<LockEntry>, String> {
    let mut lines = text.strip_suffix('\n').unwrap_or(text).split('\n');
    if lines.next() != Some(LOCK_HEADER) {
        return Err(format!("{LOCK_FILE}: the first line must be {LOCK_HEADER:?} (UTF-8, LF)"));
    }
    let mut entries: Vec<LockEntry> = Vec::new();
    for (index, line) in lines.enumerate() {
        let number = index + 2;
        let entry = parse_entry(line)
            .map_err(|reason| format!("{LOCK_FILE}:{number}: {reason}: {line:?}"))?;
        if entries.last().is_some_and(|previous| previous.path >= entry.path) {
            return Err(format!(
                "{LOCK_FILE}:{number}: path {:?} duplicates the previous line or is out of sort order",
                entry.path
            ));
        }
        entries.push(entry);
    }
    Ok(entries)
}

pub fn lock_path(root: &Path) -> PathBuf {
    root.join(LOCK_FILE)
}

pub fn read_lock(root: &Path) -> Result<Vec<LockEntry>, String> {
    let path = lock_path(root);
    match crate::data_source::read_file_text(&path) {
        Ok(text) => parse_lock(text),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("{}: could not read the lock file: {error}", path.display())),
    }
}

pub fn find_entry(root: &Path, logical: &str) -> Result<Option<LockEntry>, String> {
    Ok(read_lock(root)?.into_iter().find(|entry| entry.path == logical))
}

pub fn lexical_absolute(path: &Path) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(path)
        .map_err(|error| format!("{}: could not make an absolute path: {error}", path.display()))?;
    let mut cleaned = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                cleaned.pop();
            }
            Component::CurDir => {}
            other => cleaned.push(other.as_os_str()),
        }
    }
    Ok(cleaned)
}

fn explicit_store(dir: &Path) -> Result<PathBuf, String> {
    if dir.is_absolute() && dir.is_dir() {
        return Ok(dir.to_owned());
    }
    Err(format!("{STORE_VARIABLE}={}: must be the absolute path of an existing folder", dir.display()))
}

fn ancestor_store(root: &Path) -> Result<PathBuf, String> {
    let absolute = lexical_absolute(root)?;
    absolute
        .ancestors()
        .skip(1)
        .map(|ancestor| ancestor.join(STORE_FOLDER))
        .find(|candidate| candidate.is_dir())
        .ok_or_else(|| {
            format!(
                "{STORE_FOLDER} folder not found ({STORE_VARIABLE} is unset and it is not above {} either)",
                absolute.display()
            )
        })
}

pub fn store_dir(root: &Path) -> Result<PathBuf, String> {
    match std::env::var_os(STORE_VARIABLE) {
        Some(value) => explicit_store(Path::new(&value)),
        None => ancestor_store(root),
    }
}

fn sha256_of(path: &Path) -> Result<String, String> {
    let read_error = |error: std::io::Error| format!("failed to read {}: {error}", path.display());
    let mut file = File::open(path).map_err(read_error)?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0u8; READ_CHUNK_BYTES];
    loop {
        match file.read(&mut chunk) {
            Ok(0) => return Ok(hex::encode(hasher.finalize())),
            Ok(count) => hasher.update(&chunk[..count]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(read_error(error)),
        }
    }
}

fn check_store_file(path: &Path, entry: &LockEntry) -> Result<(), String> {
    let metadata = std::fs::metadata(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => format!("file is not in the weights store: {}", path.display()),
        _ => format!("could not read information of {}: {error}", path.display()),
    })?;
    if metadata.len() != entry.bytes {
        return Err(format!("size of {}, {} bytes, differs from the lock", path.display(), metadata.len()));
    }
    let actual = sha256_of(path)?;
    if actual != entry.sha256 {
        return Err(format!("sha256 {actual} of {} differs from the lock", path.display()));
    }
    Ok(())
}

fn is_verified(path: &Path) -> bool {
    VERIFIED_STORE_FILES.lock().unwrap_or_else(PoisonError::into_inner).contains(path)
}

fn remember_verified(path: &Path) {
    VERIFIED_STORE_FILES.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_owned());
}

fn verified_store_file(root: &Path, entry: &LockEntry) -> Result<PathBuf, String> {
    let fail = |reason: String| {
        format!(
            "{}: {reason} (sha256 {}, {} bytes). put the file in {STORE_VARIABLE} or the parent folder {STORE_FOLDER}/",
            entry.path, entry.sha256, entry.bytes
        )
    };
    let path = store_dir(root)
        .map_err(&fail)?
        .join(format!("{}.{STORE_EXTENSION}", entry.sha256));
    if is_verified(&path) {
        return Ok(path);
    }
    check_store_file(&path, entry).map_err(&fail)?;
    remember_verified(&path);
    Ok(path)
}

pub fn locked_path(root: &Path, logical: &str) -> Result<Option<PathBuf>, String> {
    match find_entry(root, logical)? {
        Some(entry) => verified_store_file(root, &entry).map(Some),
        None => Ok(None),
    }
}

pub fn source_path(root: &Path, logical: &str) -> Result<PathBuf, String> {
    Ok(locked_path(root, logical)?.unwrap_or_else(|| root.join(logical)))
}

pub fn violations(root: &Path) -> Vec<String> {
    match read_lock(root) {
        Ok(entries) => {
            entries.iter().filter_map(|entry| verified_store_file(root, entry).err()).collect()
        }
        Err(message) => vec![message],
    }
}
