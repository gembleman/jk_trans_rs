use std::collections::hash_map::DefaultHasher;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::MecabError;

const TRANSPORT_EXTENSION: &str = "xz";
const CACHE_ROOT: [&str; 2] = ["jk_trans", "dict"];
const PROBE_PREFIX: &str = ".jk_trans-write-probe-";
const PARTIAL_SUFFIX: &str = ".partial";
const PATH_DIGEST_HEX_DIGITS: usize = 16;
const SOURCE_CHANGED: &str = "dictionary file changed while being copied";

#[derive(Clone, Copy, PartialEq, Eq)]
struct SourceIdentity {
    length: u64,
    modified: SystemTime,
}

pub fn openable_path(dictionary: &Path) -> Result<PathBuf, MecabError> {
    if !is_transport(dictionary)
        || is_already_expanded(dictionary)
        || folder_is_writable(dictionary)
    {
        return Ok(dictionary.to_path_buf());
    }
    let Some(directory) = user_cache_directory() else {
        return Ok(dictionary.to_path_buf());
    };
    mirror_into(dictionary, &directory)
}

fn is_transport(path: &Path) -> bool {
    path.extension() == Some(OsStr::new(TRANSPORT_EXTENSION))
}

fn is_already_expanded(dictionary: &Path) -> bool {
    mecab_rs::__private::files::expanded_cache_path(dictionary).is_ok_and(|expanded| expanded.is_file())
}

pub fn folder_is_writable(file: &Path) -> bool {
    file.parent().is_some_and(|folder| {
        tempfile::Builder::new().prefix(PROBE_PREFIX).tempfile_in(folder).is_ok()
    })
}

pub fn user_cache_directory() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CACHE_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
    }?;
    Some(CACHE_ROOT.iter().fold(base, |path, part| path.join(part)))
}

fn mirror_into(dictionary: &Path, directory: &Path) -> Result<PathBuf, MecabError> {
    let identity = source_identity(dictionary).map_err(|error| cache_error(dictionary, error))?;
    let prefix = mirror_prefix(dictionary)?;
    let name = mirror_name(&prefix, identity);
    let target = directory.join(&name);
    if !target.is_file() {
        fs::create_dir_all(directory).map_err(|error| cache_error(directory, error))?;
        let source = fs::File::open(dictionary).map_err(|error| cache_error(dictionary, error))?;
        match copy_atomically(source, dictionary, directory, &name, identity) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(cache_error(&target, error)),
        }
    }
    remove_stale_mirrors(directory, &prefix, &name);
    Ok(target)
}

fn source_identity(dictionary: &Path) -> io::Result<SourceIdentity> {
    let metadata = fs::metadata(dictionary)?;
    Ok(SourceIdentity {
        length: metadata.len(),
        modified: metadata.modified()?,
    })
}

fn mirror_prefix(dictionary: &Path) -> Result<String, MecabError> {
    let stem = dictionary
        .file_stem()
        .ok_or_else(|| cache_error(dictionary, "no file name"))?;
    let mut path_digest = DefaultHasher::new();
    dictionary.as_os_str().hash(&mut path_digest);
    Ok(format!(
        "{}-{:0width$x}-",
        stem.to_string_lossy(),
        path_digest.finish(),
        width = PATH_DIGEST_HEX_DIGITS,
    ))
}

fn mirror_name(prefix: &str, identity: SourceIdentity) -> String {
    format!(
        "{prefix}{}-{}.{TRANSPORT_EXTENSION}",
        identity.length,
        nanos_since_epoch(identity.modified),
    )
}

fn remove_stale_mirrors(directory: &Path, prefix: &str, current: &str) {
    let Some(current_identity) = mirror_identity(current, prefix) else {
        return;
    };
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let is_stale = !name.ends_with(PARTIAL_SUFFIX)
            && mirror_identity(name, prefix).is_some_and(|identity| identity != current_identity);
        if is_stale && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn mirror_identity<'a>(file_name: &'a str, prefix: &str) -> Option<&'a str> {
    let identity = file_name.strip_prefix(prefix)?.split('.').next()?;
    let (length, nanos) = identity.split_once('-')?;
    (is_decimal(length) && is_decimal(nanos.strip_prefix('-').unwrap_or(nanos))).then_some(identity)
}

fn is_decimal(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn nanos_since_epoch(time: SystemTime) -> i128 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_nanos() as i128,
        Err(before) => -(before.duration().as_nanos() as i128),
    }
}

fn copy_atomically(
    mut source: fs::File,
    source_path: &Path,
    directory: &Path,
    name: &str,
    identity: SourceIdentity,
) -> io::Result<()> {
    let mut temporary = tempfile::Builder::new()
        .prefix(&format!("{name}."))
        .suffix(PARTIAL_SUFFIX)
        .tempfile_in(directory)?;
    let copied = io::copy(&mut source, temporary.as_file_mut())?;
    if copied != identity.length || source_identity(source_path)? != identity {
        return Err(io::Error::other(SOURCE_CHANGED));
    }
    temporary
        .persist_noclobber(directory.join(name))
        .map_err(|error| error.error)?;
    Ok(())
}

fn cache_error(path: &Path, reason: impl std::fmt::Display) -> MecabError {
    MecabError::new(format!("cannot prepare the dictionary cache ({}): {reason}", path.display()))
}
