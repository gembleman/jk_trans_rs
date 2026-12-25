use fnv::FnvHasher;
use std::hash::Hasher;
use std::path::Path;

#[derive(Default)]
pub struct SourceHasher {
    state: FnvHasher,
}

impl SourceHasher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn part(&mut self, bytes: &[u8]) {
        self.state.write(&(bytes.len() as u64).to_le_bytes());
        self.state.write(bytes);
    }

    pub fn finish(&self) -> u64 {
        self.state.finish()
    }
}

pub fn hash_input(hasher: &mut SourceHasher, root: &Path, path: &Path) {
    let relative = path.to_str().expect("input path is UTF-8").replace('\\', "/");
    let absolute = root.join(path);
    if absolute.is_dir() {
        hasher.part(relative.as_bytes());
        hasher.part(b"directory");
        let mut entries: Vec<_> = std::fs::read_dir(&absolute)
            .unwrap_or_else(|error| panic!("{}: {error}", absolute.display()))
            .map(|entry| entry.expect("input directory entry is readable").file_name())
            .collect();
        entries.sort();
        for entry in entries {
            hash_input(hasher, root, &path.join(entry));
        }
    } else {
        let bytes = std::fs::read(&absolute)
            .unwrap_or_else(|error| panic!("{}: {error}", absolute.display()));
        hash_file(hasher, &relative, &bytes);
    }
}

pub fn hash_file(hasher: &mut SourceHasher, relative: &str, bytes: &[u8]) {
    hasher.part(relative.as_bytes());
    hasher.part(b"file");
    hasher.part(bytes);
}
