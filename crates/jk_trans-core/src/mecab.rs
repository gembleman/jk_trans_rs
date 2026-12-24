use crate::token::{CType, pos};
use std::borrow::Cow;
use std::env;
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::hash::BuildHasher;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use crate::Token;
use crate::fast_hash::{FixedState, HashMap, HashSet};
use crate::semantic_class::{self, SemClass};
use crate::ja_form::CForm;
use crate::nfkc::{normalize_input_key, normalize_key};
use crate::token::{Lemma, Pos, TokenText, intern};
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};
use crate::transfer::rewrite_table::vacant_probe;
use crate::transfer::rule_log::{self, AnalysisEvents};
use crate::transfer::{pattern_trace, rule_fault, stage_counts};
use jk_trans_rules_ir::census_switch;
use hashbrown::Equivalent;
use mecab_rs::{Dictionary, FeatureId, Node, NodeKind};

mod check_cache;
pub mod dictionary_cache;
pub mod dictionary_files;
pub mod repair;
mod symbol_chunk;
pub use jk_trans_lexicon::word_tsv;

const TRIMMED_BEFORE_FEATURE: [char; 3] = [' ', '\t', '\u{3000}'];

const POS_BUFFER_LEN: usize = 128;
const UTF8_KANA_BYTES: usize = 3;

const FEATURE_CONJUGATION_TYPE: usize = 4;
const FEATURE_CONJUGATION_FORM: usize = 5;
const FEATURE_LEMMA_KANA: usize = 6;
const FEATURE_LEMMA: usize = 7;
const FEATURE_PRON: usize = 9;
const FEATURE_ORTH_BASE: usize = 10;
const FEATURE_GOSHU: usize = 12;
const FEATURE_KANA: usize = 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoundaryKind {
    Token,
    Inside,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LatticeConstraint {
    Boundary(usize, BoundaryKind),
    Feature {
        start: usize,
        end: usize,
        feature: &'static str,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MecabError {
    message: String,
}

impl MecabError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    fn missing_rank(rank: usize) -> Self {
        Self::new(format!("no MeCab path of rank {rank}"))
    }

    fn from_engine(error: mecab_rs::Error) -> Self {
        match error {
            mecab_rs::Error::Io { path, source, .. } => Self::new(format!(
                "cannot open dictionary file ({}): {source}",
                path.display()
            )),
            mecab_rs::Error::Format { file, reason, .. } => Self::new(format!(
                "dictionary file is corrupted ({}): {reason}",
                file.display()
            )),
            mecab_rs::Error::Unsupported(what) => {
                Self::new(format!("setting not supported by the native analyzer: {what}"))
            }
            mecab_rs::Error::NulInText => {
                Self::new("cannot analyze with MeCab: the input has a NUL character")
            }
            mecab_rs::Error::TextTooLong => {
                Self::new("cannot analyze with MeCab: the input is too long")
            }
            mecab_rs::Error::UnsatisfiableConstraint => {
                Self::new("cannot create a node that satisfies the MeCab constraints")
            }
            other => Self::new(other.to_string()),
        }
    }
}

fn engine_constraints<'t>(
    text: &'t str,
    constraints: &[LatticeConstraint],
) -> Result<mecab_rs::Constraints<'t>, MecabError> {
    let mut engine = mecab_rs::Constraints::new(text);
    for constraint in constraints {
        match *constraint {
            LatticeConstraint::Boundary(position, kind) => {
                let kind = match kind {
                    BoundaryKind::Token => mecab_rs::BoundaryKind::Token,
                    BoundaryKind::Inside => mecab_rs::BoundaryKind::Inside,
                };
                engine.boundary(position, kind).map_err(MecabError::from_engine)?;
            }
            LatticeConstraint::Feature { start, end, feature } => {
                if start >= end || end > text.len() || feature.contains('\0') {
                    continue;
                }
                let start = text[..start].trim_end_matches(TRIMMED_BEFORE_FEATURE).len();
                engine.feature(start, end, feature).map_err(MecabError::from_engine)?;
            }
        }
    }
    Ok(engine)
}

impl fmt::Display for MecabError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message.fmt(formatter)
    }
}

impl std::error::Error for MecabError {}

struct TextCache<T> {
    entries: HashSet<T>,
}

impl<T> Default for TextCache<T> {
    fn default() -> Self {
        Self { entries: HashSet::default() }
    }
}

type LemmaCache = TextCache<TokenText>;
type KanaCache = TextCache<Arc<str>>;

const ARC_CACHE_LIMIT: usize = 8192;

impl<T> TextCache<T>
where
    T: Clone + Eq + std::hash::Hash + std::borrow::Borrow<str> + for<'a> From<&'a str>,
{
    fn get(&mut self, value: &str) -> T {
        if let Some(found) = self.entries.get(value) {
            return found.clone();
        }
        let created = T::from(value);
        if self.entries.len() < ARC_CACHE_LIMIT {
            self.entries.insert(created.clone());
        }
        created
    }
}

#[derive(Clone, Debug)]
pub struct CostedDocument {
    pub document: NormalizedDocument,
    pub path_cost: Option<i64>,
    pub events: AnalysisEvents,
}

struct Tagger {
    engine: mecab_rs::Tagger<Arc<Dictionary>>,
    lemma_cache: LemmaCache,
    kana_cache: KanaCache,
    feature_cache: FeatureCache,
}

impl Tagger {
    fn new(dictionary: Arc<Dictionary>, shared: Arc<SharedFeatures>) -> Self {
        Self {
            engine: mecab_rs::Tagger::new(dictionary),
            lemma_cache: LemmaCache::default(),
            kana_cache: KanaCache::default(),
            feature_cache: FeatureCache::new(shared),
        }
    }

    fn analyze_document_with_constraints(
        &mut self,
        text: &str,
        constraints: &[LatticeConstraint],
        rank: usize,
    ) -> Result<CostedDocument, MecabError> {
        let engine_constraints = engine_constraints(text, constraints)?;
        let mut nbest;
        let path = if rank <= 1 {
            self.engine
                .parse_with(&engine_constraints)
                .map_err(MecabError::from_engine)?
        } else {
            nbest = self
                .engine
                .parse_nbest_bounded(&engine_constraints, rank)
                .map_err(MecabError::from_engine)?;
            for _ in 1..rank {
                nbest.next_path().ok_or_else(|| MecabError::missing_rank(rank))?;
            }
            nbest.next_path().ok_or_else(|| MecabError::missing_rank(rank))?
        };
        let path_cost = Some(path.cost());
        let events_mark = rule_log::len();
        let document = Self::document_from_path(
            text,
            path,
            &mut self.lemma_cache,
            &mut self.kana_cache,
            &mut self.feature_cache,
        );
        let events = AnalysisEvents::detach_since(events_mark);
        Ok(CostedDocument { document: document?, path_cost, events })
    }

    fn enumerate_ranked(
        &mut self,
        text: &str,
        constraints: &[LatticeConstraint],
        limit: usize,
    ) -> Option<Vec<RankedDocument>> {
        let engine_constraints = engine_constraints(text, constraints).ok()?;
        let mut nbest = self.engine.parse_nbest_bounded(&engine_constraints, limit).ok()?;
        let mut ranked = Vec::new();
        nbest.next_path()?;
        for _ in 2..=limit {
            let Some(path) = nbest.next_path() else {
                break;
            };
            let cost = path.cost();
            let document = Self::document_from_path(
                text,
                path,
                &mut self.lemma_cache,
                &mut self.kana_cache,
                &mut self.feature_cache,
            );
            ranked.push(document.map(|document| (document, cost)));
        }
        Some(ranked)
    }
}

type RankedDocument = Result<(NormalizedDocument, i64), MecabError>;

pub struct RankCursor<'a> {
    nbest: Result<mecab_rs::NBest<'a, 'a>, MecabError>,
    text: &'a str,
    opened: Vec<RankedDocument>,
    lemma_cache: &'a mut LemmaCache,
    kana_cache: &'a mut KanaCache,
    feature_cache: &'a mut FeatureCache,
}

impl RankCursor<'_> {
    pub fn document(&mut self, rank: usize) -> RankedDocument {
        if rank < 2 {
            return Err(MecabError::missing_rank(rank));
        }
        while self.opened.len() < rank - 1 {
            let entry = self.open_next();
            self.opened.push(entry);
        }
        self.opened[rank - 2].clone()
    }

    fn open_next(&mut self) -> RankedDocument {
        let rank = self.opened.len() + 2;
        let nbest = self.nbest.as_mut().map_err(|error| error.clone())?;
        if self.opened.is_empty() {
            nbest.next_path().ok_or_else(|| MecabError::missing_rank(1))?;
        }
        let path = nbest.next_path().ok_or_else(|| MecabError::missing_rank(rank))?;
        let cost = path.cost();
        let document = Tagger::document_from_path(
            self.text,
            path,
            self.lemma_cache,
            self.kana_cache,
            self.feature_cache,
        )?;
        Ok((document, cost))
    }
}

struct NbestEntry {
    text: String,
    constraints: Vec<LatticeConstraint>,
    ranked: Vec<RankedDocument>,
}

struct NbestMemo {
    limit: usize,
    entry: Option<NbestEntry>,
}

thread_local! {
    static NBEST_MEMO: std::cell::RefCell<Option<NbestMemo>> = const { std::cell::RefCell::new(None) };
}

pub struct NbestMemoScope;

impl NbestMemoScope {
    pub fn enter(limit: usize) -> Self {
        NBEST_MEMO.with(|memo| *memo.borrow_mut() = Some(NbestMemo { limit, entry: None }));
        Self
    }
}

impl Drop for NbestMemoScope {
    fn drop(&mut self) {
        NBEST_MEMO.with(|memo| *memo.borrow_mut() = None);
    }
}

thread_local! {
    static RAW_ANALYSIS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct RawAnalysisScope;

impl RawAnalysisScope {
    pub fn enter() -> Self {
        RAW_ANALYSIS.with(|raw| raw.set(true));
        Self
    }
}

impl Drop for RawAnalysisScope {
    fn drop(&mut self) {
        RAW_ANALYSIS.with(|raw| raw.set(false));
    }
}

fn raw_analysis() -> bool {
    RAW_ANALYSIS.with(std::cell::Cell::get)
}

const LINE_ANALYSES_KEY_LIMIT_BYTES: usize = 16 * 1024;

struct LineAnalysis {
    rank: usize,
    text: Box<str>,
    constraints: Box<[LatticeConstraint]>,
    costed: CostedDocument,
}

struct LineAnalyses {
    analyzer: usize,
    kept: Vec<LineAnalysis>,
    kept_key_bytes: usize,
}

thread_local! {
    static LINE_ANALYSES: std::cell::RefCell<Option<LineAnalyses>> =
        const { std::cell::RefCell::new(None) };
}

struct RestoreLineAnalyses {
    outer: Option<LineAnalyses>,
}

impl Drop for RestoreLineAnalyses {
    fn drop(&mut self) {
        LINE_ANALYSES.with(|current| *current.borrow_mut() = self.outer.take());
    }
}

fn analysis_leaves_no_record() -> bool {
    !raw_analysis()
        && !rule_log::enabled()
        && !pattern_trace::enabled()
        && !stage_counts::enabled()
        && !vacant_probe::armed()
        && !census_switch::enabled()
}

impl NbestEntry {
    fn answer(&self, rank: usize) -> Result<CostedDocument, MecabError> {
        match rank.checked_sub(2).and_then(|index| self.ranked.get(index)) {
            Some(Ok((document, cost))) => {
                Ok(CostedDocument {
                    document: document.clone(),
                    path_cost: Some(*cost),
                    events: AnalysisEvents::default(),
                })
            }
            Some(Err(error)) => Err(error.clone()),
            None => Err(MecabError::missing_rank(rank)),
        }
    }
}

fn memoized_limit() -> Option<usize> {
    NBEST_MEMO.with(|memo| memo.borrow().as_ref().map(|memo| memo.limit))
}

fn memoized_answer(
    text: &str,
    constraints: &[LatticeConstraint],
    rank: usize,
) -> Option<Result<CostedDocument, MecabError>> {
    NBEST_MEMO.with(|memo| {
        let memo = memo.borrow();
        let entry = memo.as_ref()?.entry.as_ref()?;
        (entry.text == text && entry.constraints == constraints).then(|| entry.answer(rank))
    })
}

fn memoize(text: &str, constraints: &[LatticeConstraint], ranked: Vec<RankedDocument>) {
    NBEST_MEMO.with(|memo| {
        if let Some(memo) = memo.borrow_mut().as_mut() {
            memo.entry = Some(NbestEntry {
                text: text.to_owned(),
                constraints: constraints.to_vec(),
                ranked,
            });
        }
    });
}

struct PathWalk<'a> {
    text: &'a str,
    byte_offset: usize,
    saw_bos: bool,
    saw_eos: bool,
    tokens: Vec<NormalizedToken>,
    source_gaps: Vec<Range<usize>>,
    lemma_cache: &'a mut LemmaCache,
    kana_cache: &'a mut KanaCache,
    feature_cache: &'a mut FeatureCache,
}

fn split_ten_bun(start: usize, end: usize) -> [NormalizedToken; 2] {
    let middle = start + "十".len();
    [
        NormalizedToken {
            token: Token {
                surface: "十".into(),
                lemma: "十".into(),
                pos: pos!("名詞-数詞"),
                kana: "ジュウ".into(),
                ..Token::default()
            },
            source_range: start..middle,
        },
        NormalizedToken {
            token: Token {
                surface: "分".into(),
                lemma: "分".into(),
                pos: pos!("名詞-普通名詞-助数詞可能"),
                kana: "フン".into(),
                ..Token::default()
            },
            source_range: middle..end,
        },
    ]
}

impl PathWalk<'_> {
    fn visit(&mut self, node: Node<'_, '_>) -> Result<(), MecabError> {
        match node.kind() {
            NodeKind::Bos => self.visit_bos(&node),
            NodeKind::Eos => self.visit_eos(&node),
            _ if !self.saw_bos || self.saw_eos => Err(MecabError::new(
                "MeCab real token is outside the BOS/EOS nodes",
            )),
            _ => self.visit_token(&node),
        }
    }

    fn visit_bos(&mut self, node: &Node<'_, '_>) -> Result<(), MecabError> {
        if self.saw_bos
            || !self.tokens.is_empty()
            || self.byte_offset != 0
            || node.length() != 0
            || node.length_with_space() != 0
        {
            return Err(MecabError::new(
                "MeCab BOS node does not match the start of the best path",
            ));
        }
        self.saw_bos = true;
        Ok(())
    }

    fn visit_eos(&mut self, node: &Node<'_, '_>) -> Result<(), MecabError> {
        if !self.saw_bos || self.saw_eos || node.length() != 0 || node.length_with_space() != 0 {
            return Err(MecabError::new(
                "MeCab EOS node is not at a valid best path end",
            ));
        }
        self.saw_eos = true;
        Ok(())
    }

    fn token_range(&self, node: &Node<'_, '_>) -> Result<Range<usize>, MecabError> {
        let length = node.length();
        let length_with_space = node.length_with_space();
        if length == 0 || length_with_space < length {
            return Err(MecabError::new(format!(
                "invalid MeCab token length/rlength: {length}/{length_with_space}"
            )));
        }
        let end = self.byte_offset.checked_add(length_with_space).ok_or_else(|| {
            MecabError::new("MeCab token byte range overflowed")
        })?;
        let start = end.checked_sub(length).ok_or_else(|| {
            MecabError::new("MeCab token start byte range underflowed")
        })?;
        if start < self.byte_offset {
            return Err(MecabError::new(format!(
                "MeCab token rlength is smaller than the end of the previous token: {} > {start}",
                self.byte_offset
            )));
        }
        if end > self.text.len() {
            return Err(MecabError::new(format!(
                "MeCab token byte range is outside the input: {start}..{end} / {}",
                self.text.len()
            )));
        }
        Ok(start..end)
    }

    fn record_gap(&mut self, start: usize) -> Result<(), MecabError> {
        let source_gap = self.byte_offset..start;
        if !source_gap.is_empty() {
            self.text.get(source_gap.clone()).ok_or_else(|| {
                MecabError::new(format!(
                    "MeCab residual range is not on a UTF-8 boundary: {}..{}",
                    source_gap.start, source_gap.end
                ))
            })?;
            self.source_gaps.push(source_gap);
        }
        Ok(())
    }

    fn visit_token(&mut self, node: &Node<'_, '_>) -> Result<(), MecabError> {
        let Range { start, end } = self.token_range(node)?;
        let token = token_from_node(
            node,
            self.lemma_cache,
            self.kana_cache,
            self.feature_cache,
        )?;
        self.record_gap(start)?;
        let source_surface = self.text.get(start..end).ok_or_else(|| {
            MecabError::new(format!(
                "MeCab token byte range is not on a UTF-8 boundary: {start}..{end}"
            ))
        })?;
        if normalize_key(source_surface) != token.surface.as_ref() {
            return Err(MecabError::new(format!(
                "MeCab token surface differs from the source text: {source_surface:?} != {:?}",
                token.surface
            )));
        }
        let chunk = (node.kind() == NodeKind::Unknown)
            .then(|| symbol_chunk::split_symbol_chunk(source_surface, start..end, &token.surface))
            .flatten();
        if let Some(pieces) = chunk {
            self.tokens.extend(pieces);
        } else if token.surface.as_ref() == "十分"
            && (token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::ADVERB))
            && follows_motion_te(&self.tokens)
            && is_duration_tail(self.text, end)
        {
            self.tokens.extend(split_ten_bun(start, end));
        } else {
            self.tokens.push(NormalizedToken {
                token,
                source_range: start..end,
            });
        }
        self.byte_offset = end;
        Ok(())
    }

    fn finish(mut self) -> Result<NormalizedDocument, MecabError> {
        if !self.saw_bos || !self.saw_eos {
            return Err(MecabError::new(
                "MeCab best path has no BOS or EOS node",
            ));
        }
        if self.byte_offset < self.text.len() {
            let trailing = self.byte_offset..self.text.len();
            self.text.get(trailing.clone()).ok_or_else(|| {
                MecabError::new(format!(
                    "MeCab trailing residual range is not on a UTF-8 boundary: {}..{}",
                    trailing.start, trailing.end
                ))
            })?;
            self.source_gaps.push(trailing);
        }
        let tokens = if raw_analysis() {
            self.tokens
        } else {
            repair::repair_analysis(self.tokens)
        };
        NormalizedDocument::try_new(self.text, tokens, self.source_gaps).map_err(|error| {
            MecabError::new(format!("invalid analysis document range: {error}"))
        })
    }
}

impl Tagger {
    fn document_from_path<'t, 'x>(
        text: &str,
        path: impl Iterator<Item = Node<'t, 'x>>,
        lemma_cache: &mut LemmaCache,
        kana_cache: &mut KanaCache,
        feature_cache: &mut FeatureCache,
    ) -> Result<NormalizedDocument, MecabError> {
        let mut walk = PathWalk {
            text,
            byte_offset: 0,
            saw_bos: false,
            saw_eos: false,
            tokens: Vec::with_capacity(text.len() / UTF8_KANA_BYTES),
            source_gaps: Vec::new(),
            lemma_cache,
            kana_cache,
            feature_cache,
        };
        for node in path {
            walk.visit(node)?;
        }
        walk.finish()
    }
}

pub struct MecabAnalyzer {
    dictionary: Arc<Dictionary>,
    dictionary_path: PathBuf,
    shared_features: Arc<SharedFeatures>,
    pool: Mutex<Vec<Tagger>>,
}

impl fmt::Debug for MecabAnalyzer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MecabAnalyzer")
            .field("dictionary_path", &self.dictionary_path)
            .finish_non_exhaustive()
    }
}

impl MecabAnalyzer {
    pub fn new(dictionary_path: impl AsRef<Path>) -> Result<Self, MecabError> {
        let dictionary_path = canonical_dictionary(dictionary_path.as_ref())?;
        let openable = dictionary_cache::openable_path(&dictionary_path)?;
        let dictionary = Arc::new(check_cache::open(&openable).map_err(MecabError::from_engine)?);
        let shared_features = Arc::new(SharedFeatures::default());
        let first = Tagger::new(Arc::clone(&dictionary), Arc::clone(&shared_features));
        Ok(Self {
            dictionary,
            dictionary_path,
            shared_features,
            pool: Mutex::new(vec![first]),
        })
    }

    pub fn analyze_document_with_constraints(
        &self,
        text: &str,
        constraints: &[LatticeConstraint],
    ) -> Result<NormalizedDocument, MecabError> {
        Ok(self.analyze_document_ranked(text, constraints, 1)?.document)
    }

    pub fn analyze_costed_with_constraints(
        &self,
        text: &str,
        constraints: &[LatticeConstraint],
    ) -> Result<CostedDocument, MecabError> {
        self.analyze_document_ranked(text, constraints, 1)
    }

    pub fn analyze_document_ranked(
        &self,
        text: &str,
        constraints: &[LatticeConstraint],
        rank: usize,
    ) -> Result<CostedDocument, MecabError> {
        if rank > 1
            && let Some(answer) = self.memoized_rank(text, constraints, rank)?
        {
            return answer;
        }
        let reusable = analysis_leaves_no_record();
        if reusable && let Some(costed) = self.line_analysis(text, constraints, rank) {
            return Ok(costed);
        }
        let faults_before = reusable.then(rule_fault::total);
        let costed = self.with_tagger(|tagger| {
            tagger.analyze_document_with_constraints(text, constraints, rank)
        })??;
        if faults_before.is_some_and(|before| before == rule_fault::total()) {
            self.keep_line_analysis(text, constraints, rank, &costed);
        }
        Ok(costed)
    }

    pub fn reusing_line_analyses<T>(&self, translate_line: impl FnOnce() -> T) -> T {
        let analyses = LineAnalyses {
            analyzer: std::ptr::from_ref(self).addr(),
            kept: Vec::new(),
            kept_key_bytes: 0,
        };
        let outer = LINE_ANALYSES.with(|current| current.borrow_mut().replace(analyses));
        let _restore = RestoreLineAnalyses { outer };
        translate_line()
    }

    fn line_analysis(
        &self,
        text: &str,
        constraints: &[LatticeConstraint],
        rank: usize,
    ) -> Option<CostedDocument> {
        LINE_ANALYSES.with(|current| {
            let current = current.borrow();
            let analyses = current.as_ref().filter(|analyses| self.owns(analyses))?;
            let found = analyses.kept.iter().find(|analysis| {
                *analysis.text == *text && *analysis.constraints == *constraints && analysis.rank == rank
            })?;
            Some(found.costed.clone())
        })
    }

    fn owns(&self, analyses: &LineAnalyses) -> bool {
        analyses.analyzer == std::ptr::from_ref(self).addr()
    }

    fn keep_line_analysis(
        &self,
        text: &str,
        constraints: &[LatticeConstraint],
        rank: usize,
        costed: &CostedDocument,
    ) {
        LINE_ANALYSES.with(|current| {
            let mut current = current.borrow_mut();
            let Some(analyses) = current.as_mut().filter(|analyses| self.owns(analyses)) else { return };
            let key_bytes = text.len() + size_of_val(constraints);
            if analyses.kept_key_bytes + key_bytes > LINE_ANALYSES_KEY_LIMIT_BYTES {
                return;
            }
            analyses.kept_key_bytes += key_bytes;
            analyses.kept.push(LineAnalysis {
                rank,
                text: text.into(),
                constraints: constraints.into(),
                costed: costed.clone(),
            });
        });
    }

    pub fn with_nbest<T>(
        &self,
        text: &str,
        constraints: &[LatticeConstraint],
        max_rank: usize,
        work: impl FnOnce(&mut RankCursor<'_>) -> T,
    ) -> Result<T, MecabError> {
        self.with_tagger(|tagger| {
            let Tagger { engine, lemma_cache, kana_cache, feature_cache } = tagger;
            let nbest = engine_constraints(text, constraints).and_then(|bounds| {
                engine.parse_nbest_bounded(&bounds, max_rank).map_err(MecabError::from_engine)
            });
            let mut cursor =
                RankCursor { nbest, text, opened: Vec::new(), lemma_cache, kana_cache, feature_cache };
            work(&mut cursor)
        })
    }

    fn memoized_rank(
        &self,
        text: &str,
        constraints: &[LatticeConstraint],
        rank: usize,
    ) -> Result<Option<Result<CostedDocument, MecabError>>, MecabError> {
        let Some(limit) = memoized_limit() else {
            return Ok(None);
        };
        if let Some(answer) = memoized_answer(text, constraints, rank) {
            return Ok(Some(answer));
        }
        let ranked = self.with_tagger(|tagger| tagger.enumerate_ranked(text, constraints, limit.max(rank)))?;
        let Some(ranked) = ranked else {
            return Ok(None);
        };
        memoize(text, constraints, ranked);
        Ok(memoized_answer(text, constraints, rank))
    }

    fn with_tagger<T>(&self, work: impl FnOnce(&mut Tagger) -> T) -> Result<T, MecabError> {
        let pooled = {
            let mut pool = self
                .pool
                .lock()
                .map_err(|_| MecabError::new("MeCab tagger pool lock is poisoned"))?;
            pool.pop()
        };
        let mut tagger = match pooled {
            Some(tagger) => tagger,
            None => Tagger::new(Arc::clone(&self.dictionary), Arc::clone(&self.shared_features)),
        };
        let result = work(&mut tagger);
        {
            let mut pool = self
                .pool
                .lock()
                .map_err(|_| MecabError::new("MeCab tagger pool lock is poisoned"))?;
            pool.push(tagger);
        }
        Ok(result)
    }
}

fn follows_motion_te(tokens: &[NormalizedToken]) -> bool {
    tokens.len() >= 2
        && tokens[tokens.len() - 1].token.is_te_de()
        && tokens[tokens.len() - 2].token.is(pos::VERB)
        && semantic_class::has_exact_lemma(&tokens[tokens.len() - 2].token, SemClass::MotionTeVerbLemma)
}

fn is_duration_tail(text: &str, end: usize) -> bool {
    end == text.len() || semantic_class::starts_with_class(&text[end..], SemClass::DurationTail)
}

fn token_from_node(
    node: &Node<'_, '_>,
    lemma_cache: &mut LemmaCache,
    kana_cache: &mut KanaCache,
    feature_cache: &mut FeatureCache,
) -> Result<Token, MecabError> {
    let surface = node.surface();
    match node.feature_id() {
        Some(id) => feature_cache.token_for_id(id, node, lemma_cache, kana_cache),
        None => {
            let facts = feature_cache.facts(node, lemma_cache, kana_cache)?;
            Ok(token_from_facts(&facts, surface, lemma_cache))
        }
    }
}

fn token_from_facts(facts: &FeatureFacts, surface: &str, lemma_cache: &mut LemmaCache) -> Token {
    let key = normalize_key(surface);
    let input_key = normalize_input_key(surface);
    let lemma = match &facts.lemma {
        Some(lemma) => lemma.clone(),
        None => lemma_cache.get(key.as_ref()).into(),
    };
    Token {
        surface: lemma_cache.get(key.as_ref()),
        mecab_surface: (input_key != key).then(|| lemma_cache.get(input_key.as_ref())),
        lemma,
        pos: facts.pos,
        conjugation_type: facts.conjugation_type,
        form: facts.form,
        kana: Arc::clone(&facts.kana),
        lemma_kana: Arc::clone(&facts.lemma_kana),
        pron: Arc::clone(&facts.pron),
        goshu: facts.goshu,
        orth_base: Arc::clone(&facts.orth_base),
        mark: Default::default(),
    }
}

#[derive(Clone)]
struct FeatureFacts {
    pos: Pos,
    conjugation_type: CType,
    form: CForm,
    goshu: &'static str,
    kana: Arc<str>,
    lemma_kana: Arc<str>,
    pron: Arc<str>,
    orth_base: Arc<str>,
    lemma: Option<Lemma>,
}

const FEATURE_CACHE_LIMIT: usize = 65536;
const SHARED_FEATURE_SHARDS: usize = 16;
const SHARED_SHARD_LIMIT: usize = 8192;
const SHARD_HASH_SHIFT: u32 = u64::BITS - SHARED_FEATURE_SHARDS.trailing_zeros();
const LOCAL_SLOTS: usize = 4096;
const LOCAL_HASH_SHIFT: u32 = u64::BITS - LOCAL_SLOTS.trailing_zeros();

#[derive(Hash, PartialEq, Eq)]
struct SharedKey {
    id: FeatureId,
    surface: Box<str>,
}

#[derive(Hash)]
struct SharedProbe<'a> {
    id: FeatureId,
    surface: &'a str,
}

impl Equivalent<SharedKey> for SharedProbe<'_> {
    fn equivalent(&self, key: &SharedKey) -> bool {
        self.id == key.id && *self.surface == *key.surface
    }
}

type ShardMap = hashbrown::HashMap<SharedKey, Arc<FeatureFacts>, FixedState>;

struct SharedFeatures {
    shards: [RwLock<ShardMap>; SHARED_FEATURE_SHARDS],
}

impl Default for SharedFeatures {
    fn default() -> Self {
        Self { shards: std::array::from_fn(|_| RwLock::default()) }
    }
}

impl SharedFeatures {
    fn shard(&self, probe: &SharedProbe<'_>) -> &RwLock<ShardMap> {
        let hash = FixedState::default().hash_one(probe);
        &self.shards[(hash >> SHARD_HASH_SHIFT) as usize]
    }

    fn get(&self, id: FeatureId, surface: &str) -> Option<Arc<FeatureFacts>> {
        let probe = SharedProbe { id, surface };
        let shard = self.shard(&probe).read().unwrap_or_else(PoisonError::into_inner);
        shard.get(&probe).map(Arc::clone)
    }

    fn insert(&self, id: FeatureId, surface: &str, facts: FeatureFacts) -> Arc<FeatureFacts> {
        let probe = SharedProbe { id, surface };
        let mut shard = self.shard(&probe).write().unwrap_or_else(PoisonError::into_inner);
        if let Some(existing) = shard.get(&probe) {
            return Arc::clone(existing);
        }
        let facts = Arc::new(facts);
        if shard.len() < SHARED_SHARD_LIMIT {
            let key = SharedKey { id, surface: surface.into() };
            shard.insert(key, Arc::clone(&facts));
        }
        facts
    }
}

struct LocalSlot {
    key: SharedKey,
    facts: Arc<FeatureFacts>,
}

fn local_slot_index(id: FeatureId, surface: &str) -> usize {
    (FixedState::default().hash_one((id, surface)) >> LOCAL_HASH_SHIFT) as usize
}

struct FeatureCache {
    by_text: HashMap<Box<str>, FeatureFacts>,
    shared: Arc<SharedFeatures>,
    local: Box<[Option<LocalSlot>]>,
    text: String,
}

impl FeatureCache {
    fn new(shared: Arc<SharedFeatures>) -> Self {
        let local = (0..LOCAL_SLOTS).map(|_| None).collect();
        Self { by_text: HashMap::default(), shared, local, text: String::new() }
    }

    fn token_for_id(
        &mut self,
        id: FeatureId,
        node: &Node<'_, '_>,
        lemma_cache: &mut LemmaCache,
        kana_cache: &mut KanaCache,
    ) -> Result<Token, MecabError> {
        let surface = node.surface();
        let index = local_slot_index(id, surface);
        if let Some(slot) = &self.local[index]
            && slot.key.id == id
            && *slot.key.surface == *surface
        {
            return Ok(token_from_facts(&slot.facts, surface, lemma_cache));
        }
        let facts = match self.shared.get(id, surface) {
            Some(facts) => facts,
            None => {
                self.text.clear();
                node.feature().write_to(&mut self.text);
                let created = feature_facts(&self.text, lemma_cache, kana_cache)?;
                self.shared.insert(id, surface, created)
            }
        };
        let token = token_from_facts(&facts, surface, lemma_cache);
        let key = SharedKey { id, surface: surface.into() };
        self.local[index] = Some(LocalSlot { key, facts });
        Ok(token)
    }

    fn facts(
        &mut self,
        node: &Node<'_, '_>,
        lemma_cache: &mut LemmaCache,
        kana_cache: &mut KanaCache,
    ) -> Result<Cow<'_, FeatureFacts>, MecabError> {
        self.text.clear();
        node.feature().write_to(&mut self.text);
        if self.by_text.contains_key(self.text.as_str()) {
            return Ok(Cow::Borrowed(&self.by_text[self.text.as_str()]));
        }
        let created = feature_facts(&self.text, lemma_cache, kana_cache)?;
        if self.by_text.len() < FEATURE_CACHE_LIMIT {
            self.by_text.insert(self.text.as_str().into(), created.clone());
        }
        Ok(Cow::Owned(created))
    }
}

fn feature_facts(
    feature: &str,
    lemma_cache: &mut LemmaCache,
    kana_cache: &mut KanaCache,
) -> Result<FeatureFacts, MecabError> {
    let fields = feature_fields(feature);
    let field = |index: usize| {
        fields
            .get(index)
            .map(|value| value.as_ref())
            .filter(|value| !value.is_empty() && *value != "*")
            .unwrap_or("")
    };
    let mut pos_buffer = [0u8; POS_BUFFER_LEN];
    let mut pos_length = 0usize;
    let mut pos_overflow: Option<String> = None;
    for index in 0..4 {
        let value = field(index);
        if value.is_empty() {
            continue;
        }
        let separator = if pos_length == 0 && pos_overflow.is_none() { "" } else { "-" };
        if let Some(long) = pos_overflow.as_mut() {
            long.push_str(separator);
            long.push_str(value);
        } else if pos_length + separator.len() + value.len() <= pos_buffer.len() {
            pos_buffer[pos_length..pos_length + separator.len()]
                .copy_from_slice(separator.as_bytes());
            pos_length += separator.len();
            pos_buffer[pos_length..pos_length + value.len()].copy_from_slice(value.as_bytes());
            pos_length += value.len();
        } else {
            let mut long = String::from_utf8_lossy(&pos_buffer[..pos_length]).into_owned();
            long.push_str(separator);
            long.push_str(value);
            pos_overflow = Some(long);
        }
    }
    let pos = match pos_overflow.as_deref() {
        Some(long) => Pos::intern(long)?,
        None => Pos::intern(std::str::from_utf8(&pos_buffer[..pos_length]).map_err(|error| {
            MecabError::new(format!("MeCab part of speech is not UTF-8: {error}"))
        })?)?,
    };
    let lemma = match field(FEATURE_LEMMA) {
        "" => None,
        value => Some(lemma_cache.get(normalize_key(value).as_ref()).into()),
    };
    Ok(FeatureFacts {
        pos,
        conjugation_type: CType::intern(field(FEATURE_CONJUGATION_TYPE))?,
        form: CForm::parse(field(FEATURE_CONJUGATION_FORM)).map_err(MecabError::new)?,
        goshu: intern(field(FEATURE_GOSHU))?,
        kana: kana_cache.get(field(FEATURE_KANA)),
        lemma_kana: kana_cache.get(field(FEATURE_LEMMA_KANA)),
        pron: kana_cache.get(field(FEATURE_PRON)),
        orth_base: lemma_cache.get(normalize_key(field(FEATURE_ORTH_BASE)).as_ref()).arc(),
        lemma,
    })
}

fn feature_fields(feature: &str) -> [Cow<'_, str>; 21] {
    const EMPTY: Cow<'static, str> = Cow::Borrowed("");
    let mut fields: [Cow<'_, str>; 21] = [EMPTY; 21];
    let bytes = feature.as_bytes();
    let mut quoted = false;
    let mut has_quote = false;
    let mut start = 0usize;
    let mut index = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' if quoted && bytes.get(i + 1) == Some(&b'"') => {
                has_quote = true;
                i += 1;
            }
            b'"' => {
                has_quote = true;
                quoted = !quoted;
            }
            b',' if !quoted => {
                fields[index] = make_field(&feature[start..i], has_quote);
                index += 1;
                if index == 21 {
                    return fields;
                }
                start = i + 1;
                has_quote = false;
            }
            _ => {}
        }
        i += 1;
    }
    fields[index] = make_field(&feature[start..], has_quote);
    fields
}

fn make_field(raw: &str, has_quote: bool) -> Cow<'_, str> {
    if !has_quote {
        return Cow::Borrowed(raw);
    }
    let mut field = String::with_capacity(raw.len());
    let mut quoted = false;
    let mut chars = raw.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            other => field.push(other),
        }
    }
    Cow::Owned(field)
}

fn canonical_dictionary(path: &Path) -> Result<PathBuf, MecabError> {
    path.canonicalize().map_err(|error| {
        MecabError::new(format!(
            "cannot find the MeCab dictionary path ({}): {error}",
            path.display()
        ))
    })
}

fn dictionary_file_in(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let inside = path.join(dictionary_files::DEFAULT_DICTIONARY_FILE);
    inside.is_file().then_some(inside)
}

fn dictionary_candidates(explicit: Option<PathBuf>) -> Vec<PathBuf> {
    if let Some(path) = explicit.or_else(crate::runtime_env::mecab_dict) {
        return vec![path];
    }
    let file = dictionary_files::DEFAULT_DICTIONARY_FILE;
    let mut candidates = Vec::new();
    candidates.extend(crate::runtime_env::mecab_dicdir());
    if let Ok(executable) = env::current_exe()
        && let Some(directory) = executable.parent()
    {
        candidates.push(directory.join(file));
        candidates.push(directory.join("dic").join(file));
        candidates.push(directory.join("../../dict").join(file));
    }
    candidates
}

pub fn discover_dictionary_path(explicit: Option<PathBuf>) -> Result<PathBuf, MecabError> {
    let candidates = dictionary_candidates(explicit);
    if let Some(found) = candidates.iter().find_map(|candidate| dictionary_file_in(candidate)) {
        return canonical_dictionary(&found);
    }
    let searched = candidates
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(MecabError::new(format!(
        "cannot find the jk_trans dictionary file ({}). set it with --mecab-dict or JK_TRANS_MECAB_DICT (searched: {searched})",
        dictionary_files::DEFAULT_DICTIONARY_FILE
    )))
}
