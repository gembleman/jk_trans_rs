#[macro_use]
extern crate jk_trans_core;

pub use jk_trans_lexicon::gloss_shape;
pub use jk_trans_text::fast_hash;
pub use jk_trans_text::rewrite::{OPS_ORIGINAL_HEADER, Rewrite};
pub use jk_trans_core::feature_dump;
pub(crate) use jk_trans_lexicon::{conjugate, dictionary, document_names, layer};
pub(crate) use jk_trans_text::{nfkc, rewrite, table_schema};
pub(crate) use jk_trans_core::hangul;
pub(crate) use jk_trans_core::baked_cache;
mod ext_dict_cache;
mod layer_bake_cache;
mod markup_alternatives;
mod markup_project;
pub(crate) use jk_trans_core::adopt_policy;
pub(crate) use jk_trans_core::analysis;
pub use jk_trans_core::case_frame;
pub use jk_trans_core::hou_person;
pub use jk_trans_core::tatte_reading;
pub use jk_trans_core::te_link;
pub use jk_trans_core::comma_modifier;
pub use jk_trans_core::de_role;
pub use jk_trans_core::to_role;
pub use jk_trans_core::genitive_particle;
pub use jk_trans_core::rareru_ability;
pub use jk_trans_core::transfer::event_ledger;
pub use jk_trans_core::transfer::gloss_sites;
pub use jk_trans_core::transfer::site_stats;
pub use jk_trans_core::verb_sense;
pub(crate) use jk_trans_core::data_table;
pub(crate) use jk_trans_core::ja_form;
pub(crate) use jk_trans_core::hada_verb;
pub(crate) use jk_trans_core::kana;
pub(crate) use jk_trans_core::last_resort;
pub(crate) use jk_trans_core::mecab;
pub(crate) use jk_trans_core::ops;
mod retry;
pub(crate) use jk_trans_core::runtime_env;
pub(crate) use jk_trans_core::rules_data;
pub(crate) use jk_trans_rules_ir::rewrite_ir;
pub(crate) use jk_trans_core::rank_fork;
pub(crate) use jk_trans_core::semantic_class;
pub(crate) use jk_trans_core::symbol_map;
pub(crate) use jk_trans_core::symbols;
pub(crate) use jk_trans_core::lemma;
pub(crate) use jk_trans_core::token;
pub(crate) mod transfer;
pub(crate) use jk_trans_core::noun_class;
pub(crate) use jk_trans_core::sense_choice;
pub(crate) use jk_trans_core::gloss_choice;
pub mod chinese_line;
pub(crate) use jk_trans_core::verb_government;
pub(crate) use jk_trans_core::verb_transitivity;

use ext_dict_cache::{BuiltinParent, ExtDictCache};
use gloss_choice::GlossModel;
use jk_trans_core::own_error::{self, OwnErrorModel};
use jk_trans_dict_build::{LayerError, LayerSources, bake_layers, layer_hash};
use jk_trans_core::markup::{self, MarkedLine};
use markup_alternatives::Alternatives;
use jk_trans_lexicon::lex_record::{self, GlossSitesScope, Recording};
use jk_trans_lexicon::proper_noun::ProperNounTable;
use layer_bake_cache::LayerBakeCache;
use rayon::prelude::{IndexedParallelIterator, ParallelIterator, ParallelSlice, ParallelSliceMut};
use std::sync::atomic::{AtomicU64, Ordering};

pub use adopt_policy::AdoptDumpReport;
pub use dictionary::{Dictionary, DictionaryError, EntryRef};
pub use document_names::{DocumentNames, NameSighting, SightingKind};
pub use nfkc::normalize_key as normalize_dictionary_key;
pub use kana::learned::read_katakana_word;
pub use kana::{
    LoanScope, sounds_like_transliteration, transliterate_kana, transliterate_loanword,
};
pub use mecab::{MecabAnalyzer, MecabError, discover_dictionary_path, dictionary_files};
pub use last_resort::{LastResortReport, LastResortRun};
pub use lemma::Lemma;
pub use token::{CType, Pos, Token, TokenText};
pub use ops::{CORE_OPS, ops_count};
pub use transfer::{
    BunsetsuFailure, CENSUS_KINDS, ChainOutcome, Census, CoverOutputRun, CoverSource, FailReason, FailureType,
    FallbackReason,
    LEDGER_KINDS, LedgerSummary, NodeMark, NodeState, NodeStatus, Options,
    OpsAlternative, OpsVerdict, PUNCT_REASONS, PoliteStyle, PunctReport, RULE_STAGES, ReadingEvent, ReadingLedger, RuleEvent,
    RuleInfo, Translation, chain_ops_alternatives, rule_catalog,
};

pub use transfer::DEAD_END_LINE_PREFIX;
pub use transfer::startup::{self, Started};
pub use transfer::pattern_trace;
pub use transfer::scope::ScopeView;
pub use transfer::hou_sites::HouSite;
pub use transfer::kara_sites::KaraSite;
pub use transfer::omission_sites::OmissionSite;
pub use transfer::benefactive_frame::BenefactiveFrame;
pub use transfer::teiru_sites::TeiruSite;
pub use jk_trans_core::transfer::tracked_text::WitnessTable;
pub use transfer::{DecisionCandidate, DecisionPoint, parse_forced_decision, set_forced_decisions};
pub use transfer::band_plan::band_name as static_band_name;
pub use transfer::rewrite_ir_static::baked_stage_view;
pub use rules_data::{RulesData, install_rules_data};

pub struct BakedDictionary {
    pub full: &'static [u8],
    pub full_digest: jk_trans_text::digest::Digest,
    pub layer_hash: u64,
    pub word_sources: &'static [&'static str],
}

static BAKED_DICTIONARY: std::sync::OnceLock<BakedDictionary> = std::sync::OnceLock::new();

pub fn install_baked_dictionary(baked: BakedDictionary) {
    BAKED_DICTIONARY.get_or_init(|| baked);
}

pub(crate) fn baked_dictionary() -> &'static BakedDictionary {
    BAKED_DICTIONARY
        .get()
        .unwrap_or_else(|| panic!("built-in dictionary is not registered (install_baked_dictionary)"))
}

pub fn builtin_word_sources() -> &'static [&'static str] {
    baked_dictionary().word_sources
}

pub fn full_dictionary() -> Result<Dictionary, String> {
    full_dictionary_bytes().map(Dictionary::full)
}

fn full_dictionary_bytes() -> Result<&'static [u8], String> {
    static UNDER_DATA_DIR: std::sync::OnceLock<Result<&'static [u8], String>> =
        std::sync::OnceLock::new();
    match jk_trans_text::data_source::data_dir() {
        Some(dir) => UNDER_DATA_DIR
            .get_or_init(|| baked_under_root(dir).map_err(data_dir_bake_error))
            .clone(),
        None => Ok(baked_dictionary().full),
    }
}

fn data_dir_bake_error(message: String) -> String {
    format!("JK_TRANS_DATA_DIR: failed to bake the dictionary layers: {message}")
}

#[derive(Clone, Copy)]
pub enum DictionaryBase {
    Builtin,
    Empty,
}

fn builtin_parent(base: DictionaryBase) -> Result<BuiltinParent, String> {
    match (base, jk_trans_text::data_source::data_dir()) {
        (DictionaryBase::Empty, _) => Ok(BuiltinParent::Absent),
        (DictionaryBase::Builtin, None) => Ok(BuiltinParent::Embedded(baked_dictionary().full_digest)),
        (DictionaryBase::Builtin, Some(_)) => full_dictionary_bytes().map(BuiltinParent::Rebaked),
    }
}

pub(crate) fn full_dictionary_at(root: &std::path::Path) -> Result<Dictionary, String> {
    baked_under_root(root).map(Dictionary::full)
}

pub(crate) fn full_dictionary_from_root_layers(
    root: &std::path::Path,
) -> Result<Dictionary, String> {
    let sources = LayerSources::read(root).map_err(|error| error.to_string())?;
    baked_from_layers(&sources).map(Dictionary::full)
}

fn baked_under_root(root: &std::path::Path) -> Result<&'static [u8], String> {
    match LayerSources::read(root) {
        Ok(sources) => baked_from_layers(&sources),
        Err(LayerError::Missing(_)) => Ok(baked_dictionary().full),
        Err(error) => Err(error.to_string()),
    }
}

fn baked_from_layers(sources: &LayerSources) -> Result<&'static [u8], String> {
    let baked = baked_dictionary();
    if !runtime_env::dict_rebuild() && layer_hash(sources) == baked.layer_hash {
        return Ok(baked.full);
    }
    let cache = LayerBakeCache::open(sources);
    if let Some(restored) = cache.as_ref().and_then(|cache| cache.restore()) {
        return Ok(restored);
    }
    let output = bake_layers(sources)?;
    if let Some(cache) = &cache {
        cache.store(&output.baked);
    }
    Ok(Box::leak(output.baked.into_boxed_slice()))
}

pub fn rewrite_table_dump(kind: &str) -> Result<String, String> {
    transfer::rewrite_table::dump_tables(kind)
}

use transfer::normalize::NormalizedDocument;
use transfer::{GrammarTokens, grammar_tokens, translate_document};
pub use transfer::normalize::NormalizedToken;

static NEXT_TRANSLATOR_ID: AtomicU64 = AtomicU64::new(1);

const BATCHES_PER_THREAD: usize = 8;

const MAX_LINES_PER_BATCH: usize = 8;

pub struct Translator {
    id: u64,
    analyzer: MecabAnalyzer,
    dictionary: Dictionary,
    options: Options,
}

const EXT_DICT_PATHS_VAR: &str = "JK_TRANS_EXT_DICT";

const EXT_DICT_MODE_VAR: &str = "JK_TRANS_EXT_DICT_MODE";

#[derive(Clone, Copy)]
enum ExtDictMode {
    Fill,
    Gap,
    Override,
}

impl ExtDictMode {
    fn from_env() -> Result<Self, String> {
        match std::env::var(EXT_DICT_MODE_VAR).unwrap_or_default().as_str() {
            "fill" => Ok(Self::Fill),
            "" | "gap" => Ok(Self::Gap),
            "override" => Ok(Self::Override),
            other => Err(format!(
                "{EXT_DICT_MODE_VAR} must be fill, gap or override: {other}"
            )),
        }
    }
}

const EXT_DICT_DEFAULT_FILE: &str = "ext_dict.tsv";

const EXT_DICT_OFF: &str = "off";

fn default_external_dictionary() -> Option<String> {
    let executable = std::env::current_exe().ok()?;
    let directory = executable.parent()?;
    [directory.join(EXT_DICT_DEFAULT_FILE), directory.join("dic").join(EXT_DICT_DEFAULT_FILE)]
        .into_iter()
        .find(|candidate| candidate.is_file())
        .map(|candidate| candidate.to_string_lossy().into_owned())
}

fn missing_sidecar(variable: &str, file: &str, off: &str) -> String {
    format!(
        "{variable} is not set and there is no {file} next to the exe: set {variable} to a path or turn it off with {variable}={off}"
    )
}

fn external_error(path: &str, error: impl std::fmt::Display) -> String {
    format!("cannot read dictionary ({path}): {error}")
}

fn read_external_file(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| external_error(path, error))
}

fn load_external_bytes(
    dictionary: &mut Dictionary,
    mode: ExtDictMode,
    path: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|error| external_error(path, error))?;
    match mode {
        ExtDictMode::Fill => dictionary.load_user_tsv_fill(text).map(|_| ()),
        ExtDictMode::Gap => dictionary.load_user_tsv_gap(text).map(|_| ()),
        ExtDictMode::Override => dictionary.load_user_tsv(text).map(|_| ()),
    }
    .map_err(|error| external_error(path, error))
}

enum ExternalDictionaries {
    Off,
    Gap { paths: Vec<String>, parent: BuiltinParent, cache: Option<ExtDictCache> },
    Rows { mode: ExtDictMode, paths: Vec<String> },
}

fn read_external_dictionaries(base: DictionaryBase) -> Result<ExternalDictionaries, String> {
    let builtin_parent = builtin_parent(base)?;
    let configured = match std::env::var(EXT_DICT_PATHS_VAR) {
        Ok(value) => value,
        Err(std::env::VarError::NotPresent) => default_external_dictionary().ok_or_else(|| {
            missing_sidecar(EXT_DICT_PATHS_VAR, EXT_DICT_DEFAULT_FILE, EXT_DICT_OFF)
        })?,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err(format!("{EXT_DICT_PATHS_VAR} is not UTF-8"));
        }
    };
    let paths: Vec<String> = configured
        .split(';')
        .filter(|path| !path.is_empty() && *path != EXT_DICT_OFF)
        .map(str::to_owned)
        .collect();
    if paths.is_empty() {
        return Ok(ExternalDictionaries::Off);
    }
    match ExtDictMode::from_env()? {
        ExtDictMode::Gap => {
            let cache = ExtDictCache::find(&paths, builtin_parent);
            Ok(ExternalDictionaries::Gap { paths, parent: builtin_parent, cache })
        }
        mode => Ok(ExternalDictionaries::Rows { mode, paths }),
    }
}

fn load_external_dictionaries(
    dictionary: &mut Dictionary,
    external: ExternalDictionaries,
) -> Result<(), String> {
    match external {
        ExternalDictionaries::Off => Ok(()),
        ExternalDictionaries::Gap { paths, parent, cache } => {
            load_external_gap(dictionary, &paths, parent, cache)
        }
        ExternalDictionaries::Rows { mode, paths } => {
            for path in paths {
                let bytes = read_external_file(&path)?;
                load_external_bytes(dictionary, mode, &path, &bytes)?;
            }
            Ok(())
        }
    }
}

fn load_external_gap(
    dictionary: &mut Dictionary,
    paths: &[String],
    parent: BuiltinParent,
    cache: Option<ExtDictCache>,
) -> Result<(), String> {
    let cacheable = ExtDictCache::applies_to(dictionary);
    if cacheable && cache.is_some_and(|cache| cache.restore(dictionary)) {
        return Ok(());
    }
    let files = paths.iter().map(|path| read_external_file(path)).collect::<Result<Vec<_>, _>>()?;
    for (path, bytes) in paths.iter().zip(&files) {
        load_external_bytes(dictionary, ExtDictMode::Gap, path, bytes)?;
    }
    if cacheable {
        ExtDictCache::store(&files, parent, dictionary);
    }
    Ok(())
}

const PROPER_NOUNS_PATH_VAR: &str = "JK_TRANS_PROPER_NOUNS";

const PROPER_NOUNS_DEFAULT_FILE: &str = "proper_nouns.gpn";

const PROPER_NOUNS_OFF: &str = "off";

fn default_proper_nouns() -> Option<std::path::PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let candidate = executable.parent()?.join(PROPER_NOUNS_DEFAULT_FILE);
    candidate.is_file().then_some(candidate)
}

fn load_proper_nouns(dictionary: &mut Dictionary) -> Result<(), String> {
    let path = match std::env::var_os(PROPER_NOUNS_PATH_VAR) {
        Some(value) if value == PROPER_NOUNS_OFF => return Ok(()),
        Some(value) => std::path::PathBuf::from(value),
        None => default_proper_nouns().ok_or_else(|| {
            missing_sidecar(PROPER_NOUNS_PATH_VAR, PROPER_NOUNS_DEFAULT_FILE, PROPER_NOUNS_OFF)
        })?,
    };
    let table = ProperNounTable::open(&path)
        .map_err(|error| format!("cannot open the proper noun table ({error})"))?;
    dictionary.set_proper_nouns(Some(table));
    Ok(())
}

const GLOSS_CHOICE_PATH_VAR: &str = "JK_TRANS_GLOSS_CHOICE";

const GLOSS_CHOICE_DEFAULT_FILE: &str = "gloss_choice.bin";

const GLOSS_CHOICE_OFF: &str = "off";

fn default_gloss_choice() -> Option<std::path::PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let candidate = executable.parent()?.join(GLOSS_CHOICE_DEFAULT_FILE);
    candidate.is_file().then_some(candidate)
}

fn read_gloss_choice() -> Result<Option<GlossModel>, String> {
    let path = match std::env::var_os(GLOSS_CHOICE_PATH_VAR) {
        Some(value) if value == GLOSS_CHOICE_OFF => return Ok(None),
        Some(value) => std::path::PathBuf::from(value),
        None => default_gloss_choice().ok_or_else(|| {
            missing_sidecar(GLOSS_CHOICE_PATH_VAR, GLOSS_CHOICE_DEFAULT_FILE, GLOSS_CHOICE_OFF)
        })?,
    };
    if gloss_choice::installed() {
        return Ok(None);
    }
    GlossModel::open(&path)
        .map(Some)
        .map_err(|error| format!("cannot open the gloss choice model ({error})"))
}

const OWN_ERROR_PATH_VAR: &str = "JK_TRANS_OWN_ERROR";

const OWN_ERROR_DEFAULT_FILE: &str = "own_error.bin";

const OWN_ERROR_OFF: &str = "off";

fn default_own_error() -> Option<std::path::PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let candidate = executable.parent()?.join(OWN_ERROR_DEFAULT_FILE);
    candidate.is_file().then_some(candidate)
}

fn read_own_error() -> Result<Option<OwnErrorModel>, String> {
    let path = match std::env::var_os(OWN_ERROR_PATH_VAR) {
        Some(value) if value == OWN_ERROR_OFF => return Ok(None),
        Some(value) => std::path::PathBuf::from(value),
        None => default_own_error().ok_or_else(|| {
            missing_sidecar(OWN_ERROR_PATH_VAR, OWN_ERROR_DEFAULT_FILE, OWN_ERROR_OFF)
        })?,
    };
    if own_error::installed() {
        return Ok(None);
    }
    OwnErrorModel::open(&path)
        .map(Some)
        .map_err(|error| format!("cannot open the own error model ({error})"))
}

struct RuntimeLayers {
    external: Result<ExternalDictionaries, String>,
    gloss_choice: Result<Option<GlossModel>, String>,
    own_error: Result<Option<OwnErrorModel>, String>,
}

impl RuntimeLayers {
    fn read(base: DictionaryBase) -> Self {
        std::thread::scope(|scope| {
            let gloss_choice = scope.spawn(read_gloss_choice);
            let own_error = scope.spawn(read_own_error);
            Self {
                external: read_external_dictionaries(base),
                gloss_choice: joined(gloss_choice),
                own_error: joined(own_error),
            }
        })
    }

    fn attach(self, dictionary: &mut Dictionary) -> Result<(), String> {
        load_external_dictionaries(dictionary, self.external?)?;
        load_proper_nouns(dictionary)?;
        if let Some(model) = self.gloss_choice? {
            gloss_choice::install(model);
        }
        if let Some(model) = self.own_error? {
            own_error::install(model);
        }
        Ok(())
    }
}

pub fn load_runtime_layers(
    dictionary: &mut Dictionary,
    base: DictionaryBase,
) -> Result<(), String> {
    RuntimeLayers::read(base).attach(dictionary)
}

pub fn build_translator(
    dictionary_path: Option<std::path::PathBuf>,
    user_dicts: &[std::path::PathBuf],
    options: Options,
    builtin_dictionary: bool,
) -> Result<Translator, String> {
    let base = if builtin_dictionary { DictionaryBase::Builtin } else { DictionaryBase::Empty };
    let (started, layers, analyzer) = std::thread::scope(|scope| {
        let layers = scope.spawn(|| RuntimeLayers::read(base));
        let analyzer = scope.spawn(|| {
            let path = discover_dictionary_path(dictionary_path).map_err(|error| error.to_string())?;
            Ok::<_, String>((MecabAnalyzer::new(&path), path))
        });
        (transfer::startup::start(), joined(layers), joined(analyzer))
    });
    let started = started?;
    let (analyzer, mecab_dictionary) = analyzer?;

    let mut dictionary = if builtin_dictionary {
        let mut full = full_dictionary()?;
        started.check_builtin(&mut full)?;
        full
    } else {
        Dictionary::new()
    };
    layers.attach(&mut dictionary)?;
    for path in user_dicts {
        dictionary
            .load_user_file(path)
            .map_err(|error| format!("cannot read the dictionary ({}): {error}", path.display()))?;
    }
    let mecab_error = |error: MecabError| {
        format!("cannot start MeCab ({}): {error}", mecab_dictionary.display())
    };
    if builtin_dictionary {
        transfer::scope::validate_phrase_ops(&dictionary).map_err(MecabError::new).map_err(mecab_error)?;
    }
    Ok(Translator::new(analyzer.map_err(mecab_error)?, dictionary, options, &started))
}

fn joined<T>(worker: std::thread::ScopedJoinHandle<'_, T>) -> T {
    worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

pub struct PreparedLine {
    translator_id: u64,
    document: NormalizedDocument,
    grammar_tokens: GrammarTokens,
    rule_events: Vec<RuleEvent>,
    discarded_rule_events: Vec<RuleEvent>,
    event_epoch: u32,
    marked: Option<MarkedLine>,
}

impl PreparedLine {
    fn count_imported_events(&self) {
        let events = self.rule_events.len() + self.discarded_rule_events.len();
        transfer::event_ledger::count_imported(self.event_epoch, events);
    }

    pub fn tokens(&self) -> impl Iterator<Item = &Token> {
        self.document.tokens.iter().map(|normalized| &normalized.token)
    }

    pub fn grammar_tokens(&self) -> &[Token] {
        &self.grammar_tokens.tokens
    }

    pub fn normalized_tokens(&self) -> &[NormalizedToken] {
        &self.document.tokens
    }

    pub fn rewrites(&self) -> &[Rewrite] {
        &self.document.rewrites
    }
}

impl Translator {
    pub fn new(
        analyzer: MecabAnalyzer,
        mut dictionary: Dictionary,
        options: Options,
        _started: &transfer::startup::Started,
    ) -> Self {
        transfer::scope::declare_phrase_ops(&mut dictionary);
        Self {
            id: NEXT_TRANSLATOR_ID.fetch_add(1, Ordering::Relaxed),
            analyzer,
            dictionary,
            options,
        }
    }

    pub fn dictionary(&self) -> &Dictionary {
        &self.dictionary
    }

    fn diagnostic_scope(&self) -> transfer::rule_log::DiagnosticScope {
        transfer::rule_log::DiagnosticScope::enter(transfer::rule_log::DiagnosticFlags {
            rule_log: self.options.rule_log,
            check_ops: self.options.rule_log && self.options.check_ops,
            punct_events: self.options.trace || self.options.punct || self.options.ledger,
            text_origin: self.options.trace || self.options.gloss_origin,
            recording: if self.options.gloss_sites { Recording::Full } else { lex_record::recording() },
        })
    }

    fn analyze_constrained(&self, line: &str) -> Result<NormalizedDocument, MecabError> {
        let _scope = self.diagnostic_scope();
        analysis::analyze_constrained(&self.analyzer, &self.dictionary, line)
    }

    pub fn try_analyze(&self, text: &str) -> Result<Vec<Token>, MecabError> {
        let document = self.analyze_constrained(&markup::visible_text(text))?;
        Ok(document
            .tokens
            .into_iter()
            .map(|normalized| normalized.token)
            .collect())
    }

    pub fn try_analyze_raw(&self, text: &str) -> Result<Vec<Token>, MecabError> {
        let _raw = mecab::RawAnalysisScope::enter();
        self.try_analyze(text)
    }

    pub fn try_analyze_ranked(
        &self,
        text: &str,
        rank: usize,
    ) -> Result<(Vec<Token>, Option<i64>), MecabError> {
        let _scope = self.diagnostic_scope();
        let visible = markup::visible_text(text);
        let costed =
            analysis::analyze_constrained_ranked(&self.analyzer, &self.dictionary, &visible, rank)?;
        let tokens = costed.document.tokens.into_iter().map(|normalized| normalized.token).collect();
        Ok((tokens, costed.path_cost))
    }

    pub fn analyze_nbest(&self, text: &str, limit: usize) -> Vec<(Vec<Token>, Option<i64>)> {
        let _memo = mecab::NbestMemoScope::enter(limit);
        (1..=limit).map_while(|rank| self.try_analyze_ranked(text, rank).ok()).collect()
    }

    pub fn analyze(&self, text: &str) -> Vec<Token> {
        self.try_analyze(text)
            .unwrap_or_else(|error| panic!("MeCab morphological analysis failed: {error}"))
    }

    pub fn prepare_line(&self, line: &str) -> Result<PreparedLine, MecabError> {
        let Some(marked) = markup::split(line) else { return self.prepare_visible(line) };
        let prepared = self.prepare_visible(marked.visible())?;
        Ok(PreparedLine { marked: Some(marked), ..prepared })
    }

    fn prepare_visible(&self, visible: &str) -> Result<PreparedLine, MecabError> {
        let _scope = self.diagnostic_scope();
        drop(transfer::rule_log::take());
        drop(transfer::rule_log::take_exploratory());
        let document = self.analyze_constrained(visible)?;
        let grammar_tokens = grammar_tokens(&document, &self.dictionary);
        Ok(PreparedLine {
            translator_id: self.id,
            document,
            grammar_tokens,
            rule_events: transfer::rule_log::take(),
            discarded_rule_events: transfer::rule_log::take_exploratory(),
            event_epoch: transfer::event_ledger::epoch(),
            marked: None,
        })
    }

    pub fn translate_prepared(&self, prepared: &PreparedLine) -> Translation {
        let written = match &prepared.marked {
            Some(marked) => marked.line(),
            None => prepared.document.original_source(),
        };
        if let Some(alternatives) = Alternatives::of(written) {
            return self
                .translate_alternatives_line(&alternatives)
                .map_or_else(|error| panic!("MeCab translation failed: {error}"), |(_, translation)| translation);
        }
        let Some(marked) = &prepared.marked else {
            return self.translate_prepared_visible(prepared);
        };
        if marked.visible().trim().is_empty() {
            return Self::verbatim(marked.line());
        }
        let _ranges = GlossSitesScope::enter(Recording::Ranges);
        let mut translation = self.translate_prepared_visible(prepared).with_last_resort();
        self.return_markup(marked, &mut translation);
        translation
    }

    fn translate_prepared_visible(&self, prepared: &PreparedLine) -> Translation {
        let _scope = self.diagnostic_scope();
        if prepared.translator_id == self.id {
            let mut first = translate_document(
                &prepared.document,
                &prepared.grammar_tokens,
                &self.dictionary,
                &self.options,
            );
            pattern_trace::retain_first_attempt();
            prepared.count_imported_events();
            first.rule_events.splice(0..0, prepared.rule_events.iter().cloned());
            first.discarded_rule_events.splice(0..0, prepared.discarded_rule_events.iter().cloned());
            let analysis_events = &prepared.rule_events;
            let (document, tokens) = (&prepared.document, &prepared.grammar_tokens);
            drop(transfer::rule_log::take_exploratory());
            let retried =
                self.run_retries(document.original_source(), first, document, tokens, analysis_events);
            Self::with_retry_exploration(retried)
        } else {
            drop(transfer::rule_log::take());
            drop(transfer::rule_log::take_exploratory());
            let document = self
                .analyze_constrained(prepared.document.original_source())
                .unwrap_or_else(|error| panic!("MeCab translation failed: {error}"));
            let tokens = grammar_tokens(&document, &self.dictionary);
            let prepared_events = transfer::rule_log::take();
            let prepared_discarded = transfer::rule_log::take_exploratory();
            let mut first = translate_document(&document, &tokens, &self.dictionary, &self.options);
            pattern_trace::retain_first_attempt();
            first.rule_events.splice(0..0, prepared_events.iter().cloned());
            first.discarded_rule_events.splice(0..0, prepared_discarded);
            let retried = self.run_retries(
                prepared.document.original_source(),
                first,
                &document,
                &tokens,
                &prepared_events,
            );
            Self::with_retry_exploration(retried)
        }
    }

    fn with_retry_exploration(mut translation: Translation) -> Translation {
        translation.discarded_rule_events.extend(transfer::rule_log::take_exploratory());
        translation
    }

    pub const LINE_PANIC_REASON: &str = "panic while translating a line";

    pub fn try_translate_line(&self, line: &str) -> Result<Translation, MecabError> {
        self.try_translate_line_analyzed(line).map(|(_, translation)| translation)
    }

    pub fn try_translate_line_analyzed(
        &self,
        line: &str,
    ) -> Result<(Option<PreparedLine>, Translation), MecabError> {
        let session = self.options.trace_patterns.then(pattern_trace::begin_line);
        let (prepared, mut translation) = match Alternatives::of(line) {
            Some(alternatives) => self.translate_alternatives_line(&alternatives)?,
            None => self.translate_single_line(line)?,
        };
        if let Some(session) = session {
            Self::record_final_disposition(&translation);
            pattern_trace::finish_line(session, &mut translation.trace);
        }
        Ok((prepared, translation))
    }

    fn translate_single_line(
        &self,
        line: &str,
    ) -> Result<(Option<PreparedLine>, Translation), MecabError> {
        match markup::split(line) {
            Some(marked) => self.translate_marked_line(marked),
            None => self.translate_plain_line(line),
        }
    }

    fn translate_alternatives_line(
        &self,
        alternatives: &Alternatives<'_>,
    ) -> Result<(Option<PreparedLine>, Translation), MecabError> {
        let (first_line, second_line) = alternatives.variants();
        let (prepared, first) = self.translate_single_line(&first_line)?;
        let second = match second_line {
            Some(line) => Some(self.translate_single_line(&line)?.1),
            None => None,
        };
        let second_text = &second.as_ref().unwrap_or(&first).text;
        match alternatives.combine(&first.text, second_text) {
            Some(text) => Ok((prepared, Translation { text, gloss_sites: None, ..first })),
            None => Ok((None, Self::verbatim(alternatives.line()))),
        }
    }

    fn translate_plain_line(
        &self,
        line: &str,
    ) -> Result<(Option<PreparedLine>, Translation), MecabError> {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.translate_line_unguarded(line)
        })) {
            Ok(result) => {
                let (prepared, translation) = result?;
                Ok((prepared, translation.with_last_resort()))
            }
            Err(_) => Ok((None, Self::panic_fallback(line))),
        }
    }

    fn translate_marked_line(
        &self,
        marked: MarkedLine,
    ) -> Result<(Option<PreparedLine>, Translation), MecabError> {
        if marked.visible().trim().is_empty() {
            return Ok((None, Self::verbatim(marked.line())));
        }
        let _ranges = GlossSitesScope::enter(Recording::Ranges);
        let (prepared, mut translation) = self.translate_plain_line(marked.visible())?;
        self.return_markup(&marked, &mut translation);
        let prepared = prepared.map(|prepared| PreparedLine { marked: Some(marked), ..prepared });
        Ok((prepared, translation))
    }

    fn return_markup(&self, marked: &MarkedLine, translation: &mut Translation) {
        match translation.fallback {
            Some(FallbackReason::Verbatim) => translation.text = marked.line().to_owned(),
            Some(FallbackReason::Panic) => translation.text = markup_project::between_tags(marked),
            None => markup_project::restore(marked, translation),
        }
        if !self.options.gloss_sites {
            translation.gloss_sites = None;
        }
    }

    fn record_final_disposition(translation: &Translation) {
        pattern_trace::record(|record| {
            let fallback = translation.fallback.map_or("-", <&str>::from);
            let outcome = if translation.fallback.is_some() {
                pattern_trace::Outcome::Fallback
            } else {
                pattern_trace::Outcome::Confirmed
            };
            record
                .phase(pattern_trace::Phase::Retry)
                .event("final")
                .result(outcome)
                .attempt("survivor", pattern_trace::surviving_attempt())
                .text("fallback", fallback)
                .number("last_resort_runs", translation.last_resort.runs.len());
        });
    }

    fn verbatim(line: &str) -> Translation {
        Translation {
            text: line.to_owned(),
            fallback: Some(FallbackReason::Verbatim),
            ..Translation::default()
        }
    }

    fn panic_fallback(line: &str) -> Translation {
        transfer::reset_line_state();
        Translation {
            text: line.to_owned(),
            fallback: Some(FallbackReason::Panic),
            ..Translation::default()
        }
        .with_last_resort()
    }

    pub fn set_document_names(&mut self, names: Option<DocumentNames>) {
        self.dictionary.set_document_names(names);
    }

    pub fn name_sightings(&self, line: &str) -> Result<Vec<NameSighting>, MecabError> {
        if line.trim().is_empty() {
            return Ok(Vec::new());
        }
        let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let prepared = self.prepare_line(line)?;
            let runs = prepared.grammar_tokens.joined_runs(&prepared.document);
            let sightings = |run| transfer::grammar::nominal_chain::name_sightings(&self.dictionary, run);
            Ok(runs.flat_map(sightings).collect())
        }));
        transfer::reset_line_state();
        found.unwrap_or_else(|_| {
            eprintln!("jk_trans: panic while collecting names, line skipped: {line}");
            Ok(Vec::new())
        })
    }

    fn translate_line_unguarded(
        &self,
        line: &str,
    ) -> Result<(Option<PreparedLine>, Translation), MecabError> {
        if line.trim().is_empty() || chinese_line::is_chinese_line(line) {
            return Ok((None, Self::verbatim(line)));
        }
        transfer::stage_counts::begin_line();
        let (prepared, translation) = self.analyzer.reusing_line_analyses(|| {
            let prepared = self.prepare_visible(line)?;
            let translation = self.translate_prepared_visible(&prepared);
            Ok::<_, MecabError>((prepared, translation))
        })?;
        transfer::stage_counts::end_line(line);
        Ok((Some(prepared), translation))
    }

    pub fn translate_line(&self, line: &str) -> Translation {
        self.try_translate_line(line)
            .unwrap_or_else(|error| panic!("MeCab translation failed: {error}"))
    }

    pub fn try_translate_lines(
        &self,
        lines: &[impl AsRef<str> + Sync],
    ) -> Result<Vec<Translation>, MecabError> {
        let mut results = vec![Ok(Translation::default()); lines.len()];
        let chunk = lines
            .len()
            .div_ceil(rayon::current_num_threads().saturating_mul(BATCHES_PER_THREAD).max(1))
            .clamp(1, MAX_LINES_PER_BATCH);
        results
            .par_chunks_mut(chunk)
            .zip(lines.par_chunks(chunk))
            .for_each(|(slots, part)| {
                for (slot, line) in slots.iter_mut().zip(part) {
                    *slot = self.try_translate_line(line.as_ref());
                }
            });
        results.into_iter().collect()
    }
}
