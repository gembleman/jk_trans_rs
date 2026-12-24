use jk_trans_lexicon::dictionary_baked::BAKED_VERSION;
pub use jk_trans_text::digest::{DIGEST_BYTES, Digest, DigestBuilder};
use memmap2::Mmap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

const CACHE_EXTENSION: &str = "bin";
const TEMPORARY_EXTENSION: &str = "tmp";
const UNUSED_ENTRY_AGE: Duration = Duration::from_secs(24 * 60 * 60);
const DIRECTORY_BYTES_KEPT: u64 = 2 << 30;
const STALE_TEMPORARY_AGE: Duration = Duration::from_secs(600);
const EXECUTABLE_UNREADABLE: &str = "the running executable cannot be digested";
const NO_CACHE_DIRECTORY: &str = "the cache file has no parent directory";

pub trait FormatDigest: Sized {
    fn for_format(format_tag: &str) -> Self;
    fn write_executable(&mut self) -> io::Result<()>;
}

impl FormatDigest for DigestBuilder {
    fn for_format(format_tag: &str) -> Self {
        let mut digest = Self::new();
        digest.write_framed(format_tag.as_bytes());
        digest.write(&BAKED_VERSION.to_le_bytes());
        digest
    }

    fn write_executable(&mut self) -> io::Result<()> {
        self.write(&executable_digest()?);
        Ok(())
    }
}

fn stream_digest(body: &mut impl Read) -> io::Result<Digest> {
    let mut digest = DigestBuilder::new();
    digest.write_stream(body)?;
    Ok(digest.finish())
}

pub fn executable_digest() -> io::Result<Digest> {
    static DIGEST: OnceLock<Option<Digest>> = OnceLock::new();
    let digest = *DIGEST.get_or_init(|| read_executable_digest().ok());
    digest.ok_or_else(|| io::Error::other(EXECUTABLE_UNREADABLE))
}

fn read_executable_digest() -> io::Result<Digest> {
    stream_digest(&mut File::open(std::env::current_exe()?)?)
}

fn verified_body_length(entry: &mut impl Read, entry_length: u64) -> Option<usize> {
    let body_length = entry_length.checked_sub(DIGEST_BYTES as u64)?;
    let expected = stream_digest(&mut entry.by_ref().take(body_length)).ok()?;
    let mut trailer = Digest::default();
    entry.read_exact(&mut trailer).ok()?;
    if expected != trailer {
        return None;
    }
    usize::try_from(body_length).ok()
}

fn map_entry(file: &File) -> Option<Mmap> {
    unsafe { Mmap::map(file) }.ok()
}

fn touch(file: &Path) {
    let _ = File::options()
        .write(true)
        .open(file)
        .and_then(|opened| opened.set_modified(SystemTime::now()));
}

struct StoredFile {
    path: PathBuf,
    modified: SystemTime,
    bytes: u64,
}

impl StoredFile {
    fn at(path: PathBuf) -> Option<Self> {
        let metadata = fs::metadata(&path).ok()?;
        Some(Self { modified: metadata.modified().ok()?, bytes: metadata.len(), path })
    }

    fn older_than(&self, limit: Duration) -> bool {
        self.modified.elapsed().is_ok_and(|age| age > limit)
    }
}

fn temporary_prefix(file: &Path) -> OsString {
    let mut prefix = file.file_name().unwrap_or_default().to_os_string();
    prefix.push(".");
    prefix
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|actual| actual == extension)
}

fn prune(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut cached = Vec::new();
    for file in entries.flatten().filter_map(|entry| StoredFile::at(entry.path())) {
        if has_extension(&file.path, CACHE_EXTENSION) {
            cached.push(file);
        } else if has_extension(&file.path, TEMPORARY_EXTENSION)
            && file.older_than(STALE_TEMPORARY_AGE)
        {
            let _ = fs::remove_file(&file.path);
        }
    }
    cached.sort_by_key(|file| std::cmp::Reverse(file.modified));
    let mut bytes_kept = 0;
    for (position, file) in cached.iter().enumerate() {
        bytes_kept += file.bytes;
        let latest = position == 0;
        if !latest && (bytes_kept > DIRECTORY_BYTES_KEPT || file.older_than(UNUSED_ENTRY_AGE)) {
            let _ = fs::remove_file(&file.path);
        }
    }
}

pub struct BakedCache {
    file: PathBuf,
}

impl BakedCache {
    pub fn new(directory_name: &str, key: &[u8]) -> Self {
        let file = std::env::temp_dir()
            .join(directory_name)
            .join(hex::encode(key))
            .with_extension(CACHE_EXTENSION);
        Self { file }
    }

    pub fn read(&self) -> Option<&'static [u8]> {
        let mut file = File::open(&self.file).ok()?;
        let entry_length = file.metadata().ok()?.len();
        let body_length = verified_body_length(&mut file, entry_length)?;
        let mapping: &'static Mmap = Box::leak(Box::new(map_entry(&file)?));
        mapping.get(..body_length)
    }

    pub fn read_owned(&self) -> Option<Vec<u8>> {
        let mut bytes = fs::read(&self.file).ok()?;
        let body_length = verified_body_length(&mut bytes.as_slice(), bytes.len() as u64)?;
        bytes.truncate(body_length);
        Some(bytes)
    }

    pub fn mark_used(&self) {
        touch(&self.file);
        self.prune_directory();
    }

    pub fn store(&self, baked: &[u8]) {
        if self.write_atomically(baked).is_ok() {
            self.prune_directory();
        }
    }

    fn write_atomically(&self, baked: &[u8]) -> io::Result<()> {
        let directory = self.file.parent().ok_or_else(|| io::Error::other(NO_CACHE_DIRECTORY))?;
        fs::create_dir_all(directory)?;
        let mut temporary = tempfile::Builder::new()
            .prefix(&temporary_prefix(&self.file))
            .suffix(&format!(".{TEMPORARY_EXTENSION}"))
            .tempfile_in(directory)?;
        temporary.write_all(baked)?;
        temporary.write_all(&stream_digest(&mut &*baked)?)?;
        temporary.persist(&self.file).map_err(|error| error.error)?;
        Ok(())
    }

    fn prune_directory(&self) {
        if let Some(directory) = self.file.parent() {
            prune(directory);
        }
    }
}
