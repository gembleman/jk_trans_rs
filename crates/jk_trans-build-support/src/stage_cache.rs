use std::path::{Path, PathBuf};

use jk_trans_text::source_hash::{SourceHasher, hash_input};

const SHARED_BUILD_SOURCES: &[&str] = &[
    "Cargo.toml",
    "crates/jk_trans-data/src/runtime_files.in",
    "crates/jk_trans-text-base/src/base_files.in",
    "crates/jk_trans-build-support/src/stage_cache.rs",
];

pub fn rerun_inputs(
    root: &Path,
    paths: impl IntoIterator<Item = impl AsRef<Path>>,
) -> Vec<PathBuf> {
    paths
        .into_iter()
        .map(|path| {
            println!("cargo:rerun-if-changed={}", root.join(path.as_ref()).display());
            path.as_ref().to_owned()
        })
        .collect()
}

fn stage_source_paths<'a>(stage_sources: &'a [&'a str]) -> impl Iterator<Item = &'a str> {
    SHARED_BUILD_SOURCES.iter().chain(stage_sources).copied()
}

pub fn stage_source_hash(root: &Path, stage_sources: &[&str]) -> u64 {
    let mut hasher = SourceHasher::new();
    for path in stage_source_paths(stage_sources) {
        hash_input(&mut hasher, root, Path::new(path));
    }
    hasher.finish()
}

pub fn watched_stage_source_hash(root: &Path, stage_sources: &[&str]) -> u64 {
    rerun_inputs(root, stage_source_paths(stage_sources));
    stage_source_hash(root, stage_sources)
}

pub struct StageCache {
    stamp: PathBuf,
    hash: String,
}

impl StageCache {
    pub fn new(
        root: &Path,
        out_dir: &Path,
        name: &str,
        inputs: &[PathBuf],
        environment: &[&str],
        build_hash: u64,
    ) -> Self {
        let mut hasher = SourceHasher::new();
        hasher.part(&build_hash.to_le_bytes());
        hasher.part(name.as_bytes());
        for variable in environment {
            hasher.part(variable.as_bytes());
            match std::env::var_os(variable) {
                Some(value) => {
                    hasher.part(b"set");
                    hasher.part(value.as_encoded_bytes());
                }
                None => hasher.part(b"unset"),
            }
        }
        let mut inputs = inputs.to_vec();
        inputs.sort();
        inputs.dedup();
        for path in &inputs {
            hash_input(&mut hasher, root, path);
        }
        Self {
            stamp: out_dir.join(format!("{name}.stamp")),
            hash: format!("{:016x}\n", hasher.finish()),
        }
    }

    pub fn is_current(&self, out_dir: &Path, outputs: &[&str]) -> bool {
        std::fs::read_to_string(&self.stamp).is_ok_and(|stamp| stamp == self.hash)
            && outputs.iter().all(|file| out_dir.join(file).is_file())
    }

    pub fn invalidate(&self) {
        match std::fs::remove_file(&self.stamp) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => panic!("{}: {error}", self.stamp.display()),
        }
    }

    pub fn finish(&self) {
        std::fs::write(&self.stamp, &self.hash).expect("stage stamp can be written");
    }
}
