use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use jk_trans_rules_data::rules_data;
use jk_trans_rules_ir::skeleton_files::{
    SKELETON_DIR, SkeletonFile, skeleton_signature, split_hash_line,
};

const CLASSES_FILE: &str = SkeletonFile::Classes.file_name();
const UNUSABLE_FOLDER_EXIT: u8 = 2;
const MISMATCH_EXIT: u8 = 1;

enum Failure {
    Unreadable { path: PathBuf, error: std::io::Error },
    NoHashLine { path: PathBuf },
    FilesDisagree { declared: u64, computed: u64 },
    EmbeddedDiffers { on_disk: u64, embedded: u64 },
}

impl Failure {
    fn exit_code(&self) -> ExitCode {
        let code = match self {
            Self::Unreadable { .. } | Self::NoHashLine { .. } => UNUSABLE_FOLDER_EXIT,
            Self::FilesDisagree { .. } | Self::EmbeddedDiffers { .. } => MISMATCH_EXIT,
        };
        ExitCode::from(code)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, error } => {
                write!(f, "jk_trans-skeleton-check: cannot read {}: {error}", path.display())
            }
            Self::NoHashLine { path } => write!(
                f,
                "jk_trans-skeleton-check: {} does not end with the SKELETON_HASH line",
                path.display()
            ),
            Self::FilesDisagree { declared, computed } => write!(
                f,
                "jk_trans-skeleton-check: {SKELETON_DIR}/{CLASSES_FILE} declares {declared:#018x} but \
                 the skeleton files hash to {computed:#018x}; the folder mixes files of different \
                 rules builds"
            ),
            Self::EmbeddedDiffers { on_disk, embedded } => write!(
                f,
                "jk_trans-skeleton-check: {SKELETON_DIR} hashes to {on_disk:#018x} but the rules data \
                 built into this binary carries {embedded:#018x}; the rules-data build script did \
                 not write the skeleton these rules data came from"
            ),
        }
    }
}

fn read_skeleton_file(dir: &Path, file: SkeletonFile) -> Result<String, Failure> {
    let path = dir.join(file.file_name());
    std::fs::read_to_string(&path).map_err(|error| Failure::Unreadable { path, error })
}

fn on_disk_hash(dir: &Path) -> Result<u64, Failure> {
    let classes = read_skeleton_file(dir, SkeletonFile::Classes)?;
    let Some((classes_body, declared)) = split_hash_line(&classes) else {
        return Err(Failure::NoHashLine { path: dir.join(CLASSES_FILE) });
    };
    let computed = skeleton_signature(|file| match file {
        SkeletonFile::Classes => Ok(Cow::Borrowed(classes_body)),
        _ => read_skeleton_file(dir, file).map(Cow::Owned),
    })?;
    if computed != declared {
        return Err(Failure::FilesDisagree { declared, computed });
    }
    Ok(computed)
}

fn check(root: &Path) -> Result<u64, Failure> {
    let on_disk = on_disk_hash(&root.join(SKELETON_DIR))?;
    let embedded = rules_data().skeleton_hash;
    if on_disk != embedded {
        return Err(Failure::EmbeddedDiffers { on_disk, embedded });
    }
    Ok(on_disk)
}

fn main() -> ExitCode {
    let root = std::env::args_os().nth(1).map_or_else(|| PathBuf::from("."), PathBuf::from);
    match check(&root) {
        Ok(hash) => {
            println!("jk_trans-skeleton-check: {SKELETON_DIR} matches the rules data ({hash:#018x})");
            ExitCode::SUCCESS
        }
        Err(failure) => {
            eprintln!("{failure}");
            failure.exit_code()
        }
    }
}
