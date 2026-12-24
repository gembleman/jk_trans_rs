use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jk_trans_core::mecab::dictionary_cache::{folder_is_writable, user_cache_directory};
use lzma_rust2::XzReader;

use crate::baked_cache::{Digest, DigestBuilder};

pub(crate) const OFF: &str = "off";

const PACKED_SUFFIX: &str = ".xz";
const LOCK_SUFFIX: &str = ".lock";
const PARTIAL_SUFFIX: &str = ".partial";
const IDENTITY_HEAD_BYTES: u64 = 4 << 10;
const IDENTITY_TAIL_BYTES: u64 = 64 << 10;
const IDENTITY_BYTES: usize = 8;
const IDENTITY_HEX_DIGITS: usize = 2 * IDENTITY_BYTES;
const SEAL_EPOCH_SECONDS: u64 = 946_684_800;
const SEAL_SECONDS_PER_BYTE: u64 = 2;
const WRITE_BUFFER_BYTES: usize = 1 << 20;

#[derive(Clone, Copy)]
pub(crate) enum Sidecar {
    ExtDict,
    ProperNouns,
    GlossChoice,
    OwnError,
}

impl Sidecar {
    pub(crate) const fn variable(self) -> &'static str {
        match self {
            Self::ExtDict => "JK_TRANS_EXT_DICT",
            Self::ProperNouns => "JK_TRANS_PROPER_NOUNS",
            Self::GlossChoice => "JK_TRANS_GLOSS_CHOICE",
            Self::OwnError => "JK_TRANS_OWN_ERROR",
        }
    }

    const fn file_name(self) -> &'static str {
        match self {
            Self::ExtDict => "ext_dict.tsv",
            Self::ProperNouns => "proper_nouns.gpn",
            Self::GlossChoice => "gloss_choice.bin",
            Self::OwnError => "own_error.bin",
        }
    }

    const fn folders(self) -> &'static [&'static str] {
        match self {
            Self::ExtDict => &["", "dic"],
            Self::ProperNouns | Self::GlossChoice | Self::OwnError => &[""],
        }
    }

    pub(crate) fn configured_path(self) -> Result<Option<PathBuf>, String> {
        match std::env::var_os(self.variable()) {
            Some(value) if value == OFF => Ok(None),
            Some(value) => Ok(Some(PathBuf::from(value))),
            None => self.default_path().map(Some),
        }
    }

    pub(crate) fn default_path(self) -> Result<PathBuf, String> {
        let executable = std::env::current_exe().map_err(|error| self.missing(error))?;
        let directory = executable.parent().unwrap_or(Path::new("."));
        let plain: Vec<PathBuf> = self
            .folders()
            .iter()
            .map(|folder| directory.join(folder).join(self.file_name()))
            .collect();
        if let Some(path) = plain.iter().find(|path| path.is_file()) {
            return Ok(path.clone());
        }
        let packed = plain.iter().map(|path| with_suffix(path, PACKED_SUFFIX));
        match packed.into_iter().find(|path| path.is_file()) {
            Some(packed) => unpacked(&packed, self.file_name()),
            None => Err(self.missing("file not found")),
        }
    }

    fn missing(self, reason: impl std::fmt::Display) -> String {
        let (variable, file) = (self.variable(), self.file_name());
        format!(
            "{variable} is not set and there is no {file} or {file}{PACKED_SUFFIX} next to the exe ({reason}): copy {file}{PACKED_SUFFIX} there from the release package, set {variable} to a path or turn it off with {variable}={OFF}"
        )
    }
}

fn unpack_error(packed: &Path, reason: impl std::fmt::Display) -> String {
    format!(
        "cannot unpack {} ({reason}): if the file is damaged, copy it again from the release package; otherwise free disk space or move the program to a folder you can write to",
        packed.display()
    )
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn split_name(file_name: &str) -> (&str, &str) {
    file_name.rsplit_once('.').unwrap_or((file_name, ""))
}

fn short_hex(digest: Digest) -> String {
    digest.iter().take(IDENTITY_BYTES).map(|byte| format!("{byte:02x}")).collect()
}

fn unpacked_name(packed: &Path, file_name: &str) -> io::Result<String> {
    let mut file = File::open(packed)?;
    let length = file.metadata()?.len();
    let mut digest = DigestBuilder::new();
    digest.write_stream(&mut (&mut file).take(IDENTITY_HEAD_BYTES))?;
    file.seek(SeekFrom::Start(length.saturating_sub(IDENTITY_TAIL_BYTES)))?;
    digest.write_stream(&mut file)?;
    let (stem, extension) = split_name(file_name);
    Ok(format!("{stem}.{length:x}-{}.{extension}", short_hex(digest.finish())))
}

fn sealed_time(length: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(SEAL_EPOCH_SECONDS + SEAL_SECONDS_PER_BYTE * length)
}

fn is_sealed(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| {
        metadata.is_file()
            && metadata.modified().is_ok_and(|at| at == sealed_time(metadata.len()))
    })
}

fn unpacked(packed: &Path, file_name: &str) -> Result<PathBuf, String> {
    let name = unpacked_name(packed, file_name).map_err(|error| unpack_error(packed, error))?;
    let beside = packed.with_file_name(&name);
    if is_sealed(&beside) {
        return Ok(beside);
    }
    let directory = writable_directory(packed)?;
    let target = directory.join(&name);
    if !is_sealed(&target) {
        unpack_once(packed, &directory, file_name, &name)
            .map_err(|error| unpack_error(packed, format_args!("{}: {error}", target.display())))?;
    }
    Ok(target)
}

fn writable_directory(packed: &Path) -> Result<PathBuf, String> {
    let folder = packed.parent().unwrap_or(Path::new("."));
    if folder_is_writable(packed) {
        return Ok(folder.to_path_buf());
    }
    let mut install = DigestBuilder::new();
    install.write(folder.as_os_str().as_encoded_bytes());
    let directory = user_cache_directory()
        .ok_or_else(|| unpack_error(packed, "the folder is read-only and there is no user cache"))?
        .join(short_hex(install.finish()));
    fs::create_dir_all(&directory)
        .map_err(|error| unpack_error(packed, format_args!("{}: {error}", directory.display())))?;
    Ok(directory)
}

fn unpack_once(packed: &Path, directory: &Path, file_name: &str, name: &str) -> io::Result<()> {
    let target = directory.join(name);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(with_suffix(&target, LOCK_SUFFIX))?;
    lock.lock()?;
    if is_sealed(&target) {
        return Ok(());
    }
    remove_outdated(directory, file_name, name);
    let temporary = tempfile::Builder::new()
        .prefix(&format!(".{name}."))
        .suffix(PARTIAL_SUFFIX)
        .tempfile_in(directory)?;
    let mut source = XzReader::new(BufReader::new(File::open(packed)?), false);
    let mut writer = BufWriter::with_capacity(WRITE_BUFFER_BYTES, temporary.as_file());
    let length = io::copy(&mut source, &mut writer)?;
    writer.flush()?;
    drop(writer);
    temporary.as_file().set_modified(sealed_time(length))?;
    temporary.as_file().sync_all()?;
    temporary.persist(&target).map_err(|error| error.error)?;
    Ok(())
}

fn remove_outdated(directory: &Path, file_name: &str, current: &str) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if is_outdated(&entry.file_name().to_string_lossy(), file_name, current) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn is_outdated(entry: &str, file_name: &str, current: &str) -> bool {
    let (stem, extension) = split_name(file_name);
    let visible = entry.strip_prefix('.').unwrap_or(entry);
    let Some((identity, tail)) = visible
        .strip_prefix(stem)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.split_once('.'))
    else {
        return false;
    };
    let is_hex = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    identity.split_once('-').is_some_and(|(length, digest)| {
        is_hex(length) && digest.len() == IDENTITY_HEX_DIGITS && is_hex(digest)
    }) && tail.starts_with(extension)
        && (entry.ends_with(PARTIAL_SUFFIX) || !visible.starts_with(current))
}
