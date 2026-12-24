use crate::ja_form::{CForm, FormSet};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use super::band_plan;
use super::ledger;
use super::lexicon::lemma_phrase_token_span_lengths;
use super::line::Line as DocumentLine;
use super::normalize::{NormalizedDocument, NormalizedToken};
use super::rule_log::{self, RuleEvent};
use super::rules_loaded::common_view;
use super::token_origins::{EditKind, SlottedTokens, RowEdit};
use super::rewrite_syntax::token_cond::class_value_hit;
use super::rewrite_syntax::fixed::{
    Col, Cond, CtxSpec, Key, Kind, LemmaPat, LemmaTest, MAX_SLOTS, Mark, OrderSpec, Pat, PatMode, Place, Quant, Side,
    Slot, Stage, TextPart, TextSpec, TreeColumn, TreeRelation,
};
use super::rewrite_syntax::{self};
use crate::dictionary::Dictionary;
use crate::fast_hash::HashMap;
use crate::lemma::without_gloss_of;
use crate::rewrite_ir::{CommonBody, CommonKindIR, StrId};
use crate::rule_lemma_reading;
use crate::semantic_class;
use crate::symbols::{SymbolId, SymbolSet, symbol_of, symbol_text};
use jk_trans_text::kana_char::{hiragana_to_katakana, is_kana_spelling};
use crate::token::{CType, HouSense, HouSource, Lemma, RetagMark, Token, TokenText};

pub mod analysis_band;
pub mod branch_tree;
pub mod cursor;
pub mod grammar_band;
pub mod guards;
pub mod matcher;
pub mod row;
pub mod row_sieve;
pub mod scan_index;
pub mod table;
pub mod vacant_probe;

pub use analysis_band::{AnalysisCandidates, analysis_band};
pub use grammar_band::GrammarCandidates;
pub use grammar_band::{BandTable, grammar_band};
pub use matcher::{LexicalLine, class_cond_hit, contains_hit, field_hit, wlsp_code_hit};

use branch_tree::{BranchTreeCache, BranchTreeView};
use cursor::{
    CONTEXT_SKIP, Dir, Eaten, SEQUENCE_SKIP, cell_index_with, eat, is_vacant_slot, settle, settle_forward,
    settle_offset,
};
use matcher::{
    At, ClippedLine, CondHit, END, GrammarLine, Line, NONE, Offsets, Origin, alts_hit, alts_text_hit, alts_token_hit, col_text,
    concat_match_text_into, ctx_ranges, ctx_spans, group_hit, pattern_start, shape_read, slot_tokens,
    surface_for_match,
};
use row::{ActCase, Guard, GuardSite, GuardTest, OriginReads, PosGate, RejectAtom, Row, RowRef, SlotAct, TextExec, TextValues, hit_at};
use row_sieve::NeighbourGate;
use scan_index::{RowVisit, ScanIndex, TokenRows};
use vacant_probe::{Probe, ProbedLine};
use table::{
    Anchors, BandCandidates, RowAnchor, Table, TableBuilder, analysis_table,
    branch_table, collect_candidates, grammar_table, log_rewrite, table,
};
pub use table::{check_tables, dump_tables, rule_rows};

pub mod dump;
pub mod evidence;
pub mod ir_compile;
pub mod read_expr;

use read_expr::{ReadBindings, ReadExpr, ReadMeasure, eval_read};

macro_rules! common_lists_table {
    ($($variant:ident => $name:literal,)*) => {
        #[derive(Clone, Copy)]
        pub enum CommonList {
            $($variant,)*
        }

        impl CommonList {
            const COUNT: usize = [$(Self::$variant),*].len();
            const ALL: [Self; Self::COUNT] = [$(Self::$variant),*];

            fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }
        }
    };
}

common_lists_table! {
    UnitsAskedWithNani => "UNITS_ASKED_WITH_NANI",
    StativeIchidanVerbs => "STATIVE_ICHIDAN_VERBS",
    PersonCounterCompoundSuffixes => "PERSON_COUNTER_COMPOUND_SUFFIXES",
    PersonCountDigitSuffixes => "PERSON_COUNT_DIGIT_SUFFIXES",
    PeopleCounterLemmas => "PEOPLE_COUNTER_LEMMAS",
    PeopleQuantityBeyondWlsp => "PEOPLE_QUANTITY_BEYOND_WLSP",
    VoiceAux => "VOICE_AUX",
    AspectTransparentAux => "ASPECT_TRANSPARENT_AUX",
    DeicticAdverbSurfaces => "DEICTIC_ADVERB_SURFACES",
    NaQuoteStative => "NA_QUOTE_STATIVE",
    FirstPersonSelfTerms => "FIRST_PERSON_SELF_TERMS",
    RequestBenefactiveVerbs => "REQUEST_BENEFACTIVE_VERBS",
    NaideBenefactiveVerbs => "NAIDE_BENEFACTIVE_VERBS",
    TeAuxImperativeVerbs => "TE_AUX_IMPERATIVE_VERBS",
    SahenLightVerbs => "SAHEN_LIGHT_VERBS",
    ToneParticleSurfaces => "TONE_PARTICLE_SURFACES",
    ConnectiveParticles => "CONNECTIVE_PARTICLES",
    RareruPassiveExtentTails => "RARERU_PASSIVE_EXTENT_TAILS",
    PassiveAux => "PASSIVE_AUX",
    CausativeAux => "CAUSATIVE_AUX",
    TaiThoughtVerbs => "TAI_THOUGHT_VERBS",
    JaContractedSurfaces => "JA_CONTRACTED_SURFACES",
    NaiColloquialSurfaces => "NAI_COLLOQUIAL_SURFACES",
    NaiAruLemmas => "NAI_ARU_LEMMAS",
    KakawaruLemmas => "KAKAWARU_LEMMAS",
    NaruSuruLemmas => "NARU_SURU_LEMMAS",
    EasyHardSuffixes => "EASY_HARD_SUFFIXES",
    ExhaustiveAuxVerbs => "EXHAUSTIVE_AUX_VERBS",
    ExistVerbs => "EXIST_VERBS",
    CompoundV2Suffixes => "COMPOUND_V2_SUFFIXES",
    PersonHonorificSuffixes => "PERSON_HONORIFIC_SUFFIXES",
    HonorificTitleSuffixes => "HONORIFIC_TITLE_SUFFIXES",
    PetNameSuffixes => "PET_NAME_SUFFIXES",
    OrphanBridgeMarks => "ORPHAN_BRIDGE_MARKS",
    HumblePronounSources => "HUMBLE_PRONOUN_SOURCES",
    HumblePlainForms => "HUMBLE_PLAIN_FORMS",
    HumbleForms => "HUMBLE_FORMS",
    SinoExcludeFallback => "SINO_EXCLUDE_FALLBACK",
    SinoExcludeLastResort => "SINO_EXCLUDE_LAST_RESORT",
    SinoExcludeWagoName => "SINO_EXCLUDE_WAGO_NAME",
    SinoExcludeNameContext => "SINO_EXCLUDE_NAME_CONTEXT",
    KoreanPlaceAnchors => "KOREAN_PLACE_ANCHORS",
    KoreanPlaceSuffixes => "KOREAN_PLACE_SUFFIXES",
    KoreanPlaceLooseSuffixes => "KOREAN_PLACE_LOOSE_SUFFIXES",
    KoreanPlaceCapitals => "KOREAN_PLACE_CAPITALS",
    KoreanPlaceCapitalFollows => "KOREAN_PLACE_CAPITAL_FOLLOWS",
    KoreanPlaceContexts => "KOREAN_PLACE_CONTEXTS",
    KoreanPlaceContextSuffixes => "KOREAN_PLACE_CONTEXT_SUFFIXES",
    KoreanPlaceTailSuffixes => "KOREAN_PLACE_TAIL_SUFFIXES",
    AdverbToManner => "ADVERB_TO_MANNER",
    GreetingPhraseKorean => "GREETING_PHRASE_KOREAN",
}

impl CommonList {
    pub fn contains(self, word: &str) -> bool {
        self.resolved().contains_symbol(symbol_of(word), word)
    }

    pub fn contains_exact(self, text: &TokenText) -> bool {
        self.resolved().contains_symbol(text.sym(), text.as_str())
    }

    pub fn contains_untagged(self, text: &Lemma) -> bool {
        self.resolved().contains_symbol(text.untagged_sym(), text.untagged())
    }

    pub fn words(self) -> &'static [&'static str] {
        &self.resolved().words
    }

    fn resolved(self) -> &'static ResolvedList {
        &resolved_lists()[self as usize]
    }
}

struct ResolvedList {
    words: Vec<&'static str>,
    ids: Option<SymbolSet>,
}

impl ResolvedList {
    fn of(words: Vec<&'static str>) -> Self {
        let ids = SymbolSet::of_words(&words);
        Self { words, ids }
    }

    fn contains_symbol(&self, id: SymbolId, word: &str) -> bool {
        match &self.ids {
            Some(ids) => {
                debug_assert!(id.is_none() || symbol_text(id) == word);
                ids.contains(id)
            }
            None => self.words.contains(&word),
        }
    }
}

fn resolved_lists() -> &'static [ResolvedList; CommonList::ALL.len()] {
    static LISTS: OnceLock<[ResolvedList; CommonList::ALL.len()]> = OnceLock::new();
    LISTS.get_or_init(|| {
        let common = common_view();
        let lists = common_lists();
        CommonList::ALL.map(|list| {
            let ids = lists.get(list.name()).copied().unwrap_or(&[]);
            ResolvedList::of(ids.iter().map(|&id| common.ir.text(id)).collect())
        })
    })
}

fn common_lists() -> &'static HashMap<&'static str, &'static [StrId]> {
    static LISTS: OnceLock<HashMap<&'static str, &'static [StrId]>> = OnceLock::new();
    LISTS.get_or_init(|| {
        let common = common_view();
        let mut lists = HashMap::default();
        for decl in common.decls {
            if let (CommonKindIR::List, CommonBody::List { words }) = (decl.kind, decl.body) {
                lists.insert(common.ir.text(decl.name), common.ir.slice(words));
            }
        }
        lists
    })
}

pub fn validate_common_lists() -> Result<(), String> {
    let lists = common_lists();
    match CommonList::ALL.iter().find(|list| !lists.contains_key(list.name())) {
        Some(list) => Err(format!(
            "data/rules/common: the common list @{} read by Rust is not declared",
            list.name()
        )),
        None => Ok(()),
    }
}

type StrMap<V> = HashMap<&'static str, V>;

#[derive(Clone, Copy, Debug)]
enum Field {
    Keep,
    Set(&'static str),
    ByForm { prefix: &'static str, yes: &'static str, no: &'static str },
    Ref { relative: i32, col: Col },
    RefGodan { relative: i32 },
    RefRow { relative: i32, col: Col },
}

#[derive(Clone, Copy, Debug)]
enum FormEdit {
    Keep,
    Set(CForm),
    ByForm { when: FormSet, yes: CForm, no: CForm },
    Ref { relative: i32 },
}

impl FormEdit {
    fn apply(self, form: CForm, origin: Option<&Origin>) -> CForm {
        match self {
            Self::Keep => form,
            Self::Set(value) => value,
            Self::ByForm { when, yes, no } => if form.is_in(when) { yes } else { no },
            Self::Ref { relative } => origin.expect("a reference action receives the original token table").token(relative).form,
        }
    }
}

impl Field {
    fn apply(self, slot: &mut &'static str, origin: Option<&Origin>) {
        match self {
            Self::Keep => {}
            Self::Set(value) => *slot = value,
            Self::ByForm { prefix, yes, no } => {
                *slot = if slot.starts_with(prefix) { yes } else { no };
            }
            Self::Ref { relative, col } => {
                let token = origin.expect("a reference action receives the original token table").token(relative);
                *slot = match col {
                    Col::Pos => token.pos.as_str(),
                    Col::ConjType => token.conjugation_type.as_str(),
                    other => unreachable!("the reference cell of a p or t value is the same as the key (the parser checks this): {other:?}"),
                };
            }
            Self::RefGodan { relative } => {
                let ty = origin
                    .expect("a reference action receives the original token table")
                    .token(relative)
                    .conjugation_type
                    .as_str();
                *slot = crate::ja_head::godan_of(ty);
            }
            Self::RefRow { relative, col } => {
                let stem = origin
                    .expect("a reference action receives the original token table")
                    .text(Place::Slot(relative), col);
                *slot = crate::ja_head::conj_row_of(&stem)
                    .expect("Row::matches filters out matches whose row cannot be derived");
            }
        }
    }
}

#[derive(Debug)]
enum Text {
    Keep,
    Read(ReadExpr),
}

#[derive(Debug)]
struct LiteralLemma {
    lemma: Lemma,
    readings: Vec<Arc<str>>,
}

impl LiteralLemma {
    fn new(lemma: Lemma) -> Self {
        let readings = rule_lemma_reading::readings_of(lemma.untagged_without_gloss())
            .iter()
            .map(|reading| Arc::from(*reading))
            .collect();
        Self { lemma, readings }
    }

    fn reading_after(&self, previous: &Arc<str>) -> Option<Arc<str>> {
        match self.readings.as_slice() {
            [only] => Some(Arc::clone(only)),
            readings => readings.iter().find(|&reading| reading == previous).cloned(),
        }
    }
}

#[derive(Debug)]
enum LemmaText {
    Prebuilt(LiteralLemma),
    Computed(Text),
}

impl LemmaText {
    fn computed(&self) -> Option<&Text> {
        match self {
            Self::Prebuilt(_) => None,
            Self::Computed(text) => Some(text),
        }
    }

    fn eval(&self, original: &Lemma, reads: &ActionRead) -> Lemma {
        match self {
            Self::Prebuilt(literal) => literal.lemma.clone(),
            Self::Computed(text) => text.eval(original, reads),
        }
    }

    fn dictionary_reading(&self, previous: &Arc<str>) -> Option<Arc<str>> {
        match self {
            Self::Prebuilt(literal) => literal.reading_after(previous),
            Self::Computed(_) => None,
        }
    }
}

fn text_reads_kana(text: &Text) -> bool {
    matches!(text, Text::Read(expr) if expr.reads_kana())
}

struct ActionRead<'a, 'o> {
    surface: &'a str,
    kana: &'a str,
    origin: Option<&'o Origin<'a>>,
}

impl<'a> ReadBindings<'a> for ActionRead<'a, '_> {
    fn action_surface(&self) -> &'a str {
        self.surface
    }

    fn action_kana(&self) -> &'a str {
        self.kana
    }

    fn capture(&self, place: Place, col: Col) -> Cow<'a, str> {
        self.origin.expect("a reference action receives the original token table").text(place, col)
    }
}

impl Text {
    fn eval<T: Clone + for<'t> From<&'t str>>(&self, original: &T, reads: &ActionRead) -> T {
        match self {
            Self::Keep => original.clone(),
            Self::Read(expr) => T::from(&*eval_read(expr, reads)),
        }
    }

    fn eval_plain(&self, original: &Arc<str>, reads: &ActionRead) -> Arc<str> {
        match self {
            Self::Keep => original.clone(),
            Self::Read(expr) => eval_read(expr, reads).as_ref().into(),
        }
    }
}

#[derive(Debug)]
struct Edit {
    surface: Text,
    pos: Field,
    lemma: LemmaText,
    conj_type: Field,
    form: FormEdit,
    kana: Text,
    reading: Option<Arc<str>>,
    joins_kana: bool,
    plan: EditPlan,
}

fn unchanged_base_reading(previous: &Lemma, written: &Token) -> Option<Arc<str>> {
    let unchanged = written.lemma.untagged_without_gloss() == previous.untagged_without_gloss();
    unchanged.then(|| Arc::clone(&written.lemma_kana))
}

fn kana_base_reading(written: &Lemma) -> Option<Arc<str>> {
    let base = written.untagged_without_gloss();
    is_kana_spelling(base).then(|| base.chars().map(hiragana_to_katakana).collect::<String>().into())
}

impl Edit {
    fn written_lemma_kana(&self, previous: &Lemma, written: &Token, merged: Option<&MergedText>) -> Arc<str> {
        self.reading
            .clone()
            .or_else(|| unchanged_base_reading(previous, written))
            .or_else(|| kana_base_reading(&written.lemma))
            .or_else(|| self.lemma.dictionary_reading(&written.lemma_kana))
            .or_else(|| merged.and_then(|merged| merged.compound_reading(&written.lemma)))
            .unwrap_or_default()
    }
}

#[derive(Debug)]
struct EditPlan {
    read_source: ReadSource,
    write_base: WriteBase,
    self_text: SelfText,
    orth: OrthPolicy,
    goshu: GoshuPolicy,
    marks: MarkPolicy,
}

#[derive(Debug, Clone, Copy)]
enum ReadSource {
    ActionTarget,
    Named(i32),
    LastMerged,
}

impl ReadSource {
    fn token<'a>(
        self,
        target: &'a Token,
        last_merged: Option<&'a Token>,
        origin: Option<&Origin<'a>>,
    ) -> &'a Token {
        match self {
            Self::ActionTarget => target,
            Self::Named(relative) => origin.expect("a named read source receives the original token table").token(relative),
            Self::LastMerged => last_merged.expect("only merge gives the last merged token"),
        }
    }

    fn place(self) -> Option<Place> {
        match self {
            Self::Named(relative) => Some(Place::Slot(relative)),
            Self::ActionTarget | Self::LastMerged => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum BlankPolicy {
    PreserveConjugation,
    ClearConjugation,
}

#[derive(Debug, Clone, Copy)]
struct BlankPlan {
    read_source: ReadSource,
    conjugation: BlankPolicy,
    moved_comma: bool,
    marks: MarkPolicy,
}

impl BlankPlan {
    fn apply<'a>(&self, target: &'a Token, origin: Option<&Origin<'a>>) -> Token {
        let read = self.read_source.token(target, None, origin);
        let mut clone = read.clone();
        match self.conjugation {
            BlankPolicy::PreserveConjugation => {}
            BlankPolicy::ClearConjugation => {
                (clone.conjugation_type, clone.form) = (CType::EMPTY, CForm::EMPTY)
            }
        }
        clone.vacate();
        clone.mark.moved_comma |= self.moved_comma;
        self.marks.apply(target, read, &mut clone);
        clone
    }
}

#[derive(Debug, Clone, Copy)]
enum EvidenceSource {
    ActionTargetBeforeEdit,
}

#[derive(Debug, Clone, Copy)]
enum NoEvidence {
    PreserveCurrent,
}

#[derive(Debug, Clone, Copy)]
enum DropPolicy {
    None,
    Tag { tags: [&'static str; 2], evidence: EvidenceSource, on_no_evidence: NoEvidence },
}

#[derive(Debug, Clone, Copy)]
struct MarkPolicy {
    retag: Option<RetagMark>,
    moved_comma: bool,
    kana_name: bool,
    collocation: bool,
    elongated: bool,
    hou: Option<(HouSense, HouSource)>,
    drop: DropPolicy,
}

impl MarkPolicy {
    fn elongated_after(&self, carried: bool, read: &Token, written: &Token) -> bool {
        let same_identity = written.lemma == read.lemma && written.pos == read.pos;
        self.elongated || (carried && same_identity)
    }

    fn apply(&self, target: &Token, read: &Token, written: &mut Token) {
        let elongated = self.elongated_after(written.mark.elongated, read, written);
        let mark = &mut written.mark;
        mark.elongated = elongated;
        mark.big_vowel &= elongated;
        if self.retag.is_some() {
            mark.retag = self.retag;
        }
        if self.moved_comma {
            mark.moved_comma = true;
        }
        if self.kana_name {
            mark.kana_name = true;
        }
        if self.collocation {
            mark.collocation = true;
        }
        if let Some((sense, source)) = self.hou {
            mark.set_hou(sense, source);
        }
        let DropPolicy::Tag { tags, evidence, on_no_evidence } = self.drop else { return };
        let evidence = match evidence {
            EvidenceSource::ActionTargetBeforeEdit => target,
        };
        let mut probe = evidence.clone();
        probe.mark.drop = None;
        super::token_repair::tag_dropped_mark(&mut probe, tags);
        if probe.mark.drop.is_some() {
            (mark.drop, mark.drop_mark, mark.drop_len) =
                (probe.mark.drop, probe.mark.drop_mark, probe.mark.drop_len);
            return;
        }
        match on_no_evidence {
            NoEvidence::PreserveCurrent => {}
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum WriteBase {
    CloneReadSource,
    Fresh,
}

#[derive(Debug, Clone, Copy)]
enum SelfText {
    ReadSourceToken,
    MergedRange,
}

#[derive(Debug, Clone, Copy)]
enum OrthPolicy {
    PreserveWriteBase,
    Clear,
}

#[derive(Debug, Clone, Copy)]
enum GoshuPolicy {
    FromWriteBase,
    Set(&'static str),
}

impl EditPlan {
    fn read_token<'a>(
        &self,
        target: &'a Token,
        last_merged: Option<&'a Token>,
        origin: Option<&Origin<'a>>,
    ) -> &'a Token {
        self.read_source.token(target, last_merged, origin)
    }

    fn write_base(&self, read: &Token) -> Token {
        let mut base = match self.write_base {
            WriteBase::CloneReadSource => read.clone(),
            WriteBase::Fresh => Token::default(),
        };
        if let GoshuPolicy::Set(goshu) = self.goshu {
            base.goshu = goshu;
        }
        base
    }
}

#[derive(Debug)]
enum Act {
    Keep,
    Blank(BlankPlan),
    Edit(Box<Edit>),
    Copy(Box<Edit>),
    Merge { last: usize, edit: Box<Edit> },
    Split { last: usize, pieces: Vec<Edit> },
}

pub struct Hit {
    index: u32,
    row: u16,
    slot: u8,
    start: u32,
    span: u32,
}

pub struct AppliedHit {
    pub token: Token,
    pub row: u16,
    pub start: u32,
    pub kind: EditKind,
}

const FIXED_IDIOM_ROW_PREFIX: &str = "idiom_table.fixed.";
const LONGER_PHRASE_SCAN_TOKENS: usize = 8;

fn yields_to_longer_phrase(row: &Row, line: &LexicalLine, offsets: &Offsets, start: usize) -> bool {
    if !row.id.starts_with(FIXED_IDIOM_ROW_PREFIX) {
        return false;
    }
    let Some(dictionary) = line.dictionary() else { return false };
    let window = line.tokens().iter().skip(start).take(LONGER_PHRASE_SCAN_TOKENS).map(|view| &view.token);
    let lengths = dictionary.phrase_span_lengths(window.clone().map(|token| token.surface.as_ref()))
        | lemma_phrase_token_span_lengths(dictionary, window);
    let first_longer = match_span(offsets, start) + 1;
    lengths.checked_shr(first_longer).is_some_and(|longer| longer != 0)
}

pub fn collect_hits(line: &LexicalLine) -> Vec<Hit> {
    let table = table();
    let mut hits = Vec::new();
    let sieve = table.line_sieve(line.tokens().iter().map(|view| &view.token));
    let mut try_row = |row_no: u16, start: usize| {
        if sieve.as_ref().is_some_and(|sieve| !table.sieve_admits(row_no, (sieve, start))) {
            return;
        }
        let row = &table.rows[usize::from(row_no)];
        let Some(offsets) = row.matches_gated(line, start) else { return };
        if yields_to_longer_phrase(row, line, &offsets, start) {
            return;
        }
        for (slot, slot_act) in row.acts.iter().enumerate() {
            let Some(slot_act) = slot_act else { continue };
            for index in slot_tokens(&row.slots, &offsets, slot) {
                if slot_act.pick((row, line), &offsets, (slot, index)).is_none() {
                    continue;
                }
                hits.push(Hit {
                    index: index as u32,
                    row: row_no,
                    slot: slot as u8,
                    start: start as u32,
                    span: match_span(&offsets, start),
                });
            }
        }
    };
    for (j, view) in line.tokens().iter().enumerate() {
        for &RowVisit { row, slot } in &*table.token_rows(&view.token) {
            let Some(start) = j.checked_sub(usize::from(slot)) else { continue };
            try_row(row, start);
        }
        if line.stretched(j) {
            for &row_no in &table.stretch_scan {
                try_row(row_no, j);
            }
        }
    }
    hits.sort_by_key(|hit| (hit.index, hit.row, hit.slot));
    hits
}

fn match_span(offsets: &Offsets, start: usize) -> u32 {
    offsets[END] - start as u32
}

fn longer_hit<'h>(best: &'h Hit, candidate: &'h Hit) -> &'h Hit {
    if candidate.span > best.span { candidate } else { best }
}

pub fn has_hit_at(hits: &[Hit], index: usize) -> bool {
    let from = hits.partition_point(|hit| (hit.index as usize) < index);
    hits.get(from).is_some_and(|hit| hit.index as usize == index)
}

pub fn first_hit(
    line: &LexicalLine,
    hits: &[Hit],
    index: usize,
    band: usize,
) -> Option<AppliedHit> {
    let from = hits.partition_point(|hit| (hit.index as usize) < index);
    let rows = &table().rows;
    let mut in_band = hits[from..]
        .iter()
        .take_while(|hit| hit.index as usize == index)
        .filter(|hit| rows[usize::from(hit.row)].band == band);
    let chosen = if band_plan::band_selection(Stage::Lexical, band).is_longest() {
        in_band.reduce(longer_hit)
    } else {
        in_band.next()
    };
    chosen.map(|hit| {
        log_rewrite("lexical", &table().rows[usize::from(hit.row)], index);
        apply(line, hit)
    })
}

fn apply(line: &LexicalLine, hit: &Hit) -> AppliedHit {
    let token = &line.tokens()[hit.index as usize].token;
    let row = &table().rows[usize::from(hit.row)];
    let slot_act = row.acts[usize::from(hit.slot)].as_ref().expect("a Hit remains only in a slot that has an action");
    let offsets = slot_act.reads_origin.then(|| {
        row.matches_unobserved(line, hit.start as usize)
            .expect("a row that left a Hit matches again in the same column")
    });
    let origin = offsets.as_ref().map(|offsets| Origin::new(line, row, offsets, usize::from(hit.slot)));
    let acting = (usize::from(hit.slot), hit.index as usize);
    let act = match &offsets {
        Some(offsets) => slot_act.pick((row, line), offsets, acting),
        None => Some(slot_act.unguarded()),
    };
    let act = act.expect("a Hit remains only for an action whose condition matched");
    let token = act_token(act, token, origin.as_ref());
    AppliedHit { kind: edit_kind(act, &token), token, row: hit.row, start: hit.start }
}

fn edit_kind(act: &Act, produced: &Token) -> EditKind {
    match act {
        Act::Keep => EditKind::Kept,
        Act::Blank(_) => EditKind::Blanked,
        Act::Copy(_) | Act::Edit(_) if produced.is_vacant() => EditKind::Blanked,
        Act::Copy(_) | Act::Edit(_) => EditKind::Edited,
        Act::Merge { .. } | Act::Split { .. } => unreachable!("merge and split exist only in analysis stage tables"),
    }
}

fn act_token(act: &Act, token: &Token, origin: Option<&Origin>) -> Token {
    match act {
        Act::Keep => token.clone(),
        Act::Blank(blank) => blank.apply(token, origin),
        Act::Copy(edit) | Act::Edit(edit) => apply_edit(token, None, None, edit, origin),
        Act::Merge { .. } | Act::Split { .. } => unreachable!("merge and split exist only in analysis stage tables"),
    }
}

struct MergedText<'a> {
    surface: &'a str,
    kana: &'a str,
    lemma_bases: &'a str,
    surface_reading: &'a str,
    lemma_reading: &'a str,
}

impl MergedText<'_> {
    fn compound_reading(&self, written: &Lemma) -> Option<Arc<str>> {
        let base = written.untagged_without_gloss();
        let reading = if base == self.surface {
            self.surface_reading
        } else if base == self.lemma_bases {
            self.lemma_reading
        } else {
            ""
        };
        (!reading.is_empty()).then(|| Arc::from(reading))
    }
}

fn apply_edit<'a>(
    target: &'a Token,
    last_merged: Option<&'a Token>,
    merged: Option<MergedText<'a>>,
    edit: &Edit,
    origin: Option<&Origin<'a>>,
) -> Token {
    let read = edit.plan.read_token(target, last_merged, origin);
    let base = edit.plan.write_base(read);
    let (surface, kana) = match (edit.plan.self_text, &merged) {
        (SelfText::MergedRange, Some(merged)) => (merged.surface, merged.kana),
        (SelfText::MergedRange, None) => unreachable!("only merge gives the text of the merged range"),
        (SelfText::ReadSourceToken, _) => (read.surface.as_ref(), read.kana.as_ref()),
    };
    let mut clone = edited(read, base, (surface, kana), merged.as_ref(), edit, origin);
    edit.plan.marks.apply(target, read, &mut clone);
    clone
}

fn edited(
    token: &Token,
    base: Token,
    (surface, kana): (&str, &str),
    merged: Option<&MergedText>,
    edit: &Edit,
    origin: Option<&Origin>,
) -> Token {
    let mut clone = base;
    let reads = ActionRead { surface, kana, origin };
    clone.surface = edit.surface.eval(&token.surface, &reads);
    let previous_lemma = std::mem::replace(&mut clone.lemma, edit.lemma.eval(&token.lemma, &reads));
    clone.lemma_kana = edit.written_lemma_kana(&previous_lemma, &clone, merged);
    clone.kana = edit.kana.eval_plain(&token.kana, &reads);
    let (mut pos, mut conj_type) = (token.pos.as_str(), token.conjugation_type.as_str());
    edit.pos.apply(&mut pos, origin);
    edit.conj_type.apply(&mut conj_type, origin);
    let form = edit.form.apply(token.form, origin);
    clone.pos = if pos == token.pos.as_str() { token.pos } else { crate::token::Pos::of(pos) };
    clone.conjugation_type =
        if conj_type == token.conjugation_type.as_str() {
            token.conjugation_type
        } else {
            CType::of(conj_type)
        };
    clone.form = form;
    match edit.plan.orth {
        OrthPolicy::Clear => clone.orth_base = "".into(),
        OrthPolicy::PreserveWriteBase => {}
    }
    clone
}

fn act_places(act: &Act, out: &mut Vec<Place>) {
    fn edit_places(edit: &Edit, out: &mut Vec<Place>) {
        out.extend(edit.plan.read_source.place());
        for text in [Some(&edit.surface), edit.lemma.computed(), Some(&edit.kana)].into_iter().flatten() {
            if let Text::Read(expr) = text {
                expr.capture_places(out);
            }
        }
        for field in [edit.pos, edit.conj_type] {
            match field {
                Field::Ref { relative, .. }
                | Field::RefGodan { relative }
                | Field::RefRow { relative, .. } => {
                    out.push(Place::Slot(relative))
                }
                Field::Keep | Field::Set(_) | Field::ByForm { .. } => {}
            }
        }
        if let FormEdit::Ref { relative } = edit.form {
            out.push(Place::Slot(relative));
        }
    }
    match act {
        Act::Keep => {}
        Act::Blank(blank) => out.extend(blank.read_source.place()),
        Act::Edit(edit) | Act::Copy(edit) | Act::Merge { edit, .. } => edit_places(edit, out),
        Act::Split { pieces, .. } => pieces.iter().for_each(|piece| edit_places(piece, out)),
    }
}

fn act_row_refs(act: &Act, at: usize, out: &mut Vec<RowRef>) {
    let mut edit_refs = |edit: &Edit| {
        if let Field::RefRow { relative, col } = edit.conj_type
            && let Ok(slot) = usize::try_from(at as i64 + i64::from(relative))
        {
            out.push(RowRef { slot, col });
        }
    };
    match act {
        Act::Keep | Act::Blank(_) => {}
        Act::Edit(edit) | Act::Copy(edit) | Act::Merge { edit, .. } => edit_refs(edit),
        Act::Split { pieces, .. } => pieces.iter().for_each(edit_refs),
    }
}

fn retag_mark(mark: Mark) -> Option<RetagMark> {
    Some(match mark {
        Mark::MoveVerb => RetagMark::MoveVerb,
        Mark::DerivedNominal => RetagMark::DerivedNominal,
        Mark::Cognition => RetagMark::Cognition,
        Mark::SaidVerb => RetagMark::SaidVerb,
        Mark::RenyouNoun => RetagMark::RenyouNoun,
        Mark::Colloquial => RetagMark::Colloquial,
        Mark::Polite => RetagMark::Polite,
        Mark::ReSuDesu => RetagMark::ReSuDesu,
        Mark::OldManJa => RetagMark::OldManJa,
        Mark::DeSuru => RetagMark::DeSuru,
        Mark::EmbeddedNegation => RetagMark::EmbeddedNegation,
        Mark::IndirectQuestion => RetagMark::IndirectQuestion,
        Mark::CauseTe => RetagMark::CauseTe,
        Mark::ElongationTilde => RetagMark::ElongationTilde,
        Mark::Literary => RetagMark::Literary,
        Mark::PostpositionFrame => RetagMark::PostpositionFrame,
        Mark::ShopHost => RetagMark::ShopHost,
        Mark::PersonHost => RetagMark::PersonHost,
        Mark::AlternationClose => RetagMark::AlternationClose,
        Mark::StatedNoun => RetagMark::StatedNoun,
        Mark::Wondering => RetagMark::Wondering,
        Mark::MovedComma | Mark::KanaName | Mark::Collocation | Mark::Elongated
        | Mark::HouPerson | Mark::HouSide | Mark::HouUnknown
        | Mark::DropMeiwaku | Mark::DropTto | Mark::DropMergeTail => return None,
    })
}

fn hou_sense_mark(marks: &[Mark]) -> Option<HouSense> {
    marks.iter().find_map(|mark| match mark {
        Mark::HouPerson => Some(HouSense::Person),
        Mark::HouSide => Some(HouSense::Side),
        Mark::HouUnknown => Some(HouSense::Unknown),
        _ => None,
    })
}

fn drop_tags(mark: Mark) -> Option<[&'static str; 2]> {
    match mark {
        Mark::DropMeiwaku => Some(super::token_repair::restore_particle::DROP_RESTORED_PARTICLE),
        Mark::DropTto => Some(super::token_repair::DROP_TTO),
        Mark::DropMergeTail => Some(super::token_repair::DROP_MERGE_TAIL),
        _ => None,
    }
}
