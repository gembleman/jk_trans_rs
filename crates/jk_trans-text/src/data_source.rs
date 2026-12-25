pub use jk_trans_text_base::data_source::*;

struct ListedFile {
    path: &'static str,
    at_runtime: bool,
    is_model: bool,
}

const fn same_path(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }
    true
}

pub(crate) const fn is_model_file(path: &str) -> bool {
    let mut index = 0;
    while index < LISTED_FILES.len() {
        if same_path(LISTED_FILES[index].path.as_bytes(), path.as_bytes()) {
            return LISTED_FILES[index].is_model;
        }
        index += 1;
    }
    false
}

const fn runtime_count(files: &[ListedFile]) -> usize {
    let (mut count, mut index) = (0, 0);
    while index < files.len() {
        if files[index].at_runtime {
            count += 1;
        }
        index += 1;
    }
    count
}

const fn runtime_paths<const COUNT: usize>(files: &[ListedFile]) -> [&'static str; COUNT] {
    let mut paths = [""; COUNT];
    let (mut count, mut index) = (0, 0);
    while index < files.len() {
        if files[index].at_runtime {
            paths[count] = files[index].path;
            count += 1;
        }
        index += 1;
    }
    paths
}

macro_rules! runtime_files {
    ($($kind:ident $name:ident = $path:literal;)+) => {
        pub mod file {
            $(pub const $name: &str = $path;)+
        }

        const LISTED_FILES: &[ListedFile] =
            &[$(ListedFile {
                path: $path,
                at_runtime: runtime_files!(@at_runtime $kind),
                is_model: runtime_files!(@is_model $kind),
            },)+];
    };
    (@at_runtime model_runtime) => { true };
    (@at_runtime embedded_runtime) => { true };
    (@at_runtime packed_runtime) => { true };
    (@at_runtime embedded) => { false };
    (@at_runtime path_only) => { false };
    (@is_model model_runtime) => { true };
    (@is_model embedded_runtime) => { false };
    (@is_model packed_runtime) => { false };
    (@is_model embedded) => { false };
    (@is_model path_only) => { false };
}

include!("../../jk_trans-text-base/src/base_files.in");
include!("../../jk_trans-data/src/runtime_files.in");

pub static RUNTIME_FILES: &[&str] =
    &runtime_paths::<{ runtime_count(LISTED_FILES) }>(LISTED_FILES);
