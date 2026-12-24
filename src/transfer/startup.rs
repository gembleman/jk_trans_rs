use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::dictionary::Dictionary;
use crate::transfer::{rules_loaded, validate_loaded_tables, validate_tables_against};

#[derive(Clone, Debug, PartialEq, Eq)]
enum RulesSource {
    Env,
    Dir(PathBuf),
}

struct Startup {
    source: RulesSource,
    outcome: Result<(), String>,
}

static STARTUP: OnceLock<Startup> = OnceLock::new();

pub struct Started(());

impl Started {
    pub fn check_builtin(&self, dictionary: &mut Dictionary) -> Result<(), String> {
        rules_loaded::reload_collocations(dictionary)?;
        validate_tables_against(dictionary)
    }
}

pub fn start() -> Result<Started, String> {
    once(RulesSource::Env, || rules_loaded::load_from_env().and_then(|()| validate_loaded_tables()))
}

pub fn start_from_dir(root: &Path) -> Result<Started, String> {
    once(RulesSource::Dir(root.to_path_buf()), || {
        rules_loaded::load_from_dir(root).and_then(|()| validate_loaded_tables())
    })
}

fn once(source: RulesSource, run: impl FnOnce() -> Result<(), String>) -> Result<Started, String> {
    let startup = STARTUP.get_or_init(|| Startup { source: source.clone(), outcome: run() });
    if startup.source != source {
        return Err(format!(
            "rules were already started from {:?}. A process uses only one rule source (requested {source:?})",
            startup.source
        ));
    }
    startup.outcome.clone().map(|()| Started(()))
}
