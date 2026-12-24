use std::sync::OnceLock;

pub use jk_trans_rules_ir::rules_data::RulesData;

use crate::semantic_class::SKELETON_HASH;

static RULES_DATA: OnceLock<RulesData> = OnceLock::new();

#[derive(Debug)]
pub enum InstallError {
    SkeletonMismatch { data_hash: u64, skeleton_hash: u64 },
    AlreadyInstalled,
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SkeletonMismatch { data_hash, skeleton_hash } => write!(
                f,
                "the rules data (skeleton hash {data_hash:#018x}) and the root skeleton ({skeleton_hash:#018x}) come from different rules builds"
            ),
            Self::AlreadyInstalled => f.write_str("the rules data is already installed"),
        }
    }
}

pub fn install_rules_data(data: RulesData) -> Result<(), InstallError> {
    if data.skeleton_hash != SKELETON_HASH {
        return Err(InstallError::SkeletonMismatch {
            data_hash: data.skeleton_hash,
            skeleton_hash: SKELETON_HASH,
        });
    }
    RULES_DATA.set(data).map_err(|_| InstallError::AlreadyInstalled)
}

pub fn baked_rules_data() -> &'static RulesData {
    RULES_DATA
        .get()
        .expect("the rules data is read before it is installed")
}
