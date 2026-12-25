use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::HashMap;
use crate::feature_dump::{FeatureSink, collect_id_pair, collect_ids};
use crate::ja_form::JaForm;
use crate::linear_model::{BinaryModel, BinaryScore, LinearModels, binary_model};
use crate::semantic_class::{self, SemClass};
use crate::symbol_table::sense_tag_base;
use crate::table_schema::{
    TEIRU_ASPECT, TEIRU_ASPECT_JUDGED, TEIRU_ASPECT_PASSIVE, TEIRU_ASPECT_PAST,
    TEIRU_ASPECT_WEIGHTS, TEIRU_PAST_WEIGHTS, TEIRU_PRESENT, TEIRU_PRESENT_DOMINANT,
    TEIRU_PRESENT_WEIGHTS,
};
use crate::token::{TeiruPresentSource, Token, pos};
use crate::transfer::normalize::NormalizedToken;
use crate::verb_sense::Sentence;
use std::borrow::Cow;

const LEMMA_COLUMN: usize = 0;
const PROGRESSIVE_COLUMN: usize = 1;
const RESULTATIVE_COLUMN: usize = 2;
const OTHER_COLUMN: usize = 3;
const COUNT_COLUMN: usize = 4;
const MIN_COUNT: u32 = 20;
const MIN_VOICE_COUNT: u32 = 5;
const PAST_COMPLETED_SHARE: f64 = 0.55;
const PAST_PROGRESSIVE_SHARE: f64 = 0.75;
const JUDGED_KEY_COLUMN: usize = 0;
const JUDGED_ASPECT_COLUMN: usize = 1;
const JUDGED_RESULTATIVE: &str = "R";
const JUDGED_COMPLETED: &str = "C";
const JUDGED_PLAIN: [&str; 2] = ["P", "S"];
const JUDGED_MIXED: &str = "M";
const PRESENT_KEY_COLUMN: usize = 0;
const PRESENT_STEM_COLUMN: usize = 1;
const DOMINANT_KEY_COLUMN: usize = 0;
const DOMINANT_VERDICT_COLUMN: usize = 1;
const DOMINANT_PROGRESSIVE: &str = "P";
const DOMINANT_PRESENT: &str = "S";
const KOREAN_WORD_SEPARATOR: char = ' ';
const NO_RESULT_SURFACE_START: char = '留';
const CONTRACTED_TE_LEMMA: &str = "てる";
const IRU_LEMMA: &str = "居る";
const FOLLOWING_PAST_WINDOW: usize = 3;
const PASSIVE_AUX_LEMMAS: [&str; 2] = ["れる", "られる"];

const MODEL_NAME: &str = "teiru_aspect";
const PRESENT_MODEL_NAME: &str = "teiru_present";
const PAST_MODEL_NAME: &str = "teiru_past";
const SITE_KEY_FEATURE: &str = "self";

pub const SAHEN_LIGHT_VERB: &str = "為る";
pub const RESULT_STATE_CLASSES: [SemClass; 2] =
    [SemClass::ProgressiveResultState, SemClass::AspectResultState];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Aspect {
    Resultative,
    Completed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AspectSource {
    Class(SemClass),
    SahenClass(SemClass),
    Counts,
    Judged,
    DerivedClass(SemClass),
    Mark,
}

impl AspectSource {
    pub const fn is_curated(self) -> bool {
        matches!(self, Self::Class(_) | Self::SahenClass(_))
    }
}

pub type LexicalAspect = (Aspect, AspectSource);

const CURATED_CLASSES: [(SemClass, Aspect); 2] = [
    (SemClass::ProgressivePast, Aspect::Completed),
    (SemClass::ProgressiveResultState, Aspect::Resultative),
];
const DERIVED_CLASSES: [(SemClass, Aspect); 2] = [
    (SemClass::AspectPastState, Aspect::Completed),
    (SemClass::AspectResultState, Aspect::Resultative),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TeiruShape {
    TeIru,
    Contracted,
}

impl TeiruShape {
    const fn aux_tokens(self) -> usize {
        match self {
            Self::TeIru => 2,
            Self::Contracted => 1,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::TeIru => "te_iru",
            Self::Contracted => "teru",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CountedVerdict {
    NeverResultative,
    Lexical(Aspect),
}

type JudgedAspects = HashMap<&'static str, Option<Aspect>>;

pub struct TeiruAspectTable {
    counted: HashMap<&'static str, CountedVerdict>,
    judged: JudgedAspects,
}

fn count_at(row: &Row<'static>, column: usize) -> Result<u32, String> {
    row.cell(column)
        .parse()
        .map_err(|_| row.cell_error(column, "sample count is not an integer"))
}

fn counted_verdict(
    total: u32,
    progressive: u32,
    resultative: u32,
    completed: u32,
) -> Option<CountedVerdict> {
    if resultative * 2 > total {
        Some(CountedVerdict::Lexical(Aspect::Resultative))
    } else if completed * 2 > total {
        Some(CountedVerdict::Lexical(Aspect::Completed))
    } else if resultative == 0 && progressive * 2 > total {
        Some(CountedVerdict::NeverResultative)
    } else {
        None
    }
}

fn load_counted() -> Result<HashMap<&'static str, CountedVerdict>, String> {
    let mut counted = HashMap::default();
    for row in &data_table::load_rows(&TEIRU_ASPECT)? {
        let total = count_at(row, COUNT_COLUMN)?;
        if total < MIN_COUNT {
            continue;
        }
        let progressive = count_at(row, PROGRESSIVE_COLUMN)?;
        let resultative = count_at(row, RESULTATIVE_COLUMN)?;
        let completed = count_at(row, OTHER_COLUMN)?;
        if let Some(verdict) = counted_verdict(total, progressive, resultative, completed) {
            counted.insert(row.cell(LEMMA_COLUMN), verdict);
        }
    }
    Ok(counted)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PassiveVerdict {
    Resultative,
    Progressive,
}

fn load_passive() -> Result<HashMap<&'static str, PassiveVerdict>, String> {
    let mut passive = HashMap::default();
    for row in &data_table::load_rows(&TEIRU_ASPECT_PASSIVE)? {
        let total = count_at(row, COUNT_COLUMN)?;
        if total < MIN_VOICE_COUNT {
            continue;
        }
        let verdict = if count_at(row, RESULTATIVE_COLUMN)? * 2 > total {
            PassiveVerdict::Resultative
        } else if count_at(row, PROGRESSIVE_COLUMN)? * 2 > total {
            PassiveVerdict::Progressive
        } else {
            continue;
        };
        passive.insert(row.cell(LEMMA_COLUMN), verdict);
    }
    Ok(passive)
}

pub static PASSIVE: DataTable<HashMap<&'static str, PassiveVerdict>> = DataTable::new(load_passive);

pub fn passive_verdict(content: &[Token]) -> Option<PassiveVerdict> {
    content_key(content).and_then(|key| PASSIVE.get().get(key.as_ref()).copied())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PastVerdict {
    Completed,
    Progressive,
}

fn load_past() -> Result<HashMap<&'static str, PastVerdict>, String> {
    let mut past = HashMap::default();
    for row in &data_table::load_rows(&TEIRU_ASPECT_PAST)? {
        let total = count_at(row, COUNT_COLUMN)?;
        let share = |column| -> Result<f64, String> {
            Ok(f64::from(count_at(row, column)?) / f64::from(total))
        };
        if total >= MIN_VOICE_COUNT && share(OTHER_COLUMN)? > PAST_COMPLETED_SHARE {
            past.insert(row.cell(LEMMA_COLUMN), PastVerdict::Completed);
        } else if total >= MIN_COUNT && share(PROGRESSIVE_COLUMN)? >= PAST_PROGRESSIVE_SHARE {
            past.insert(row.cell(LEMMA_COLUMN), PastVerdict::Progressive);
        }
    }
    Ok(past)
}

static PAST: DataTable<HashMap<&'static str, PastVerdict>> = DataTable::new(load_past);

pub fn is_past_completed(content: &[Token]) -> bool {
    content.last().is_some_and(|last| last.mark.teiru_past_completed)
}

fn load_judged() -> Result<JudgedAspects, String> {
    let mut judged = JudgedAspects::default();
    for row in &data_table::load_rows(&TEIRU_ASPECT_JUDGED)? {
        let verdict = match row.cell(JUDGED_ASPECT_COLUMN) {
            JUDGED_RESULTATIVE => Some(Aspect::Resultative),
            JUDGED_COMPLETED => Some(Aspect::Completed),
            plain if JUDGED_PLAIN.contains(&plain) => None,
            JUDGED_MIXED => continue,
            _ => return Err(row.cell_error(JUDGED_ASPECT_COLUMN, "aspect verdict is not P·R·C·S·M")),
        };
        judged.insert(row.cell(JUDGED_KEY_COLUMN), verdict);
    }
    Ok(judged)
}

fn load_table() -> Result<TeiruAspectTable, String> {
    Ok(TeiruAspectTable { counted: load_counted()?, judged: load_judged()? })
}

pub static TABLE: DataTable<TeiruAspectTable> = DataTable::new(load_table);

type PresentStems = HashMap<&'static str, Vec<&'static str>>;

fn load_present() -> Result<PresentStems, String> {
    let mut present = PresentStems::default();
    for row in &data_table::load_rows(&TEIRU_PRESENT)? {
        let stems = present.entry(row.cell(PRESENT_KEY_COLUMN)).or_default();
        stems.push(row.cell(PRESENT_STEM_COLUMN));
    }
    Ok(present)
}

pub static PRESENT: DataTable<PresentStems> = DataTable::new(load_present);

pub fn is_present_marked(content: &[Token]) -> bool {
    content.last().is_some_and(|last| last.mark.teiru_present.is_some())
}

pub fn is_progressive_dominant(content: &[Token]) -> bool {
    content_key(content).is_some_and(|key| {
        DOMINANT.get().get(key.as_ref()) == Some(&DominantVerdict::Progressive)
    })
}

pub fn present_by_head(content: &[Token], stem_text: &str) -> bool {
    let Some(key) = content_key(content) else {
        return false;
    };
    let head_word = stem_text.rsplit(KOREAN_WORD_SEPARATOR).next().unwrap_or(stem_text);
    PRESENT
        .get()
        .get(key.as_ref())
        .is_some_and(|stems| stems.iter().any(|&stem| stem == stem_text || stem == head_word))
}

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&TEIRU_ASPECT_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, MODEL_NAME)
}

pub static MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_model);

fn load_present_weights() -> Result<LinearModels, String> {
    LinearModels::load(&TEIRU_PRESENT_WEIGHTS)
}

pub static PRESENT_WEIGHTS: DataTable<LinearModels> = DataTable::new(load_present_weights);

fn load_present_model() -> Result<&'static BinaryModel, String> {
    binary_model(&PRESENT_WEIGHTS, PRESENT_MODEL_NAME)
}

pub static PRESENT_MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_present_model);

fn load_past_weights() -> Result<LinearModels, String> {
    LinearModels::load(&TEIRU_PAST_WEIGHTS)
}

pub static PAST_WEIGHTS: DataTable<LinearModels> = DataTable::new(load_past_weights);

fn load_past_model() -> Result<&'static BinaryModel, String> {
    binary_model(&PAST_WEIGHTS, PAST_MODEL_NAME)
}

pub static PAST_MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_past_model);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DominantVerdict {
    Progressive,
    Present,
}

type DominantKeys = HashMap<&'static str, DominantVerdict>;

fn load_dominant() -> Result<DominantKeys, String> {
    let mut dominant = DominantKeys::default();
    for row in &data_table::load_rows(&TEIRU_PRESENT_DOMINANT)? {
        let verdict = match row.cell(DOMINANT_VERDICT_COLUMN) {
            DOMINANT_PROGRESSIVE => DominantVerdict::Progressive,
            DOMINANT_PRESENT => DominantVerdict::Present,
            _ => return Err(row.cell_error(DOMINANT_VERDICT_COLUMN, "dominance verdict is not P·S")),
        };
        dominant.insert(row.cell(DOMINANT_KEY_COLUMN), verdict);
    }
    Ok(dominant)
}

static DOMINANT: DataTable<DominantKeys> = DataTable::new(load_dominant);

pub fn lexical_key(token: &Token) -> &str {
    crate::lemma::without_gloss_of(token.lemma_before_choice())
}

pub fn table_aspect_of(key: &str) -> Option<LexicalAspect> {
    let table = TABLE.get();
    if table.judged.get(key) == Some(&None) && !table.counted.contains_key(key) {
        return None;
    }
    row_aspect_of(key).or_else(|| sense_tag_base(key).and_then(row_aspect_of))
}

fn row_aspect_of(key: &str) -> Option<LexicalAspect> {
    let table = TABLE.get();
    match table.counted.get(key) {
        Some(&CountedVerdict::Lexical(aspect)) => Some((aspect, AspectSource::Counts)),
        _ => {
            let aspect = (*table.judged.get(key)?)?;
            Some((aspect, AspectSource::Judged))
        }
    }
}

fn class_aspect(
    last: &Token,
    classes: &[(SemClass, Aspect)],
    source: fn(SemClass) -> AspectSource,
) -> Option<LexicalAspect> {
    classes.iter().find_map(|&(class, aspect)| {
        semantic_class::first_of(last.lemma.as_ref(), &[class])
            .map(|class| (aspect, source(class)))
    })
}

pub fn is_light_verb_compound_of_class(content: &[Token], class: SemClass) -> bool {
    let Some((last, before_last)) = content.split_last() else {
        return false;
    };
    last.is_lemma(pos::VERB_NON_INDEPENDENT, SAHEN_LIGHT_VERB)
        && before_last
            .last()
            .is_some_and(|host| host.is(pos::NOUN) && semantic_class::has_sym(host.lemma.sym(), class))
}

fn sahen_class_aspect(content: &[Token]) -> Option<LexicalAspect> {
    is_light_verb_compound_of_class(content, SemClass::SahenProgressivePast)
        .then_some((Aspect::Completed, AspectSource::SahenClass(SemClass::SahenProgressivePast)))
}

fn table_verdict(content: &[Token]) -> Option<LexicalAspect> {
    content_key(content).and_then(|key| table_aspect_of(&key))
}

fn mark_aspect(last: &Token) -> Option<LexicalAspect> {
    last.mark.teiru_resultative.then_some((Aspect::Resultative, AspectSource::Mark))
}

pub fn is_model_resultative(content: &[Token]) -> bool {
    content.last().is_some_and(|last| {
        mark_aspect(last).is_some() && !last.surface.starts_with(NO_RESULT_SURFACE_START)
    })
}

pub fn resolve(content: &[Token]) -> Option<LexicalAspect> {
    let last = content.last()?;
    if !last.is(pos::VERB) {
        return None;
    }
    class_aspect(last, &CURATED_CLASSES, AspectSource::Class)
        .or_else(|| sahen_class_aspect(content))
        .or_else(|| table_verdict(content))
        .or_else(|| class_aspect(last, &DERIVED_CLASSES, AspectSource::DerivedClass))
        .or_else(|| mark_aspect(last))
        .filter(|&(aspect, _)| {
            aspect != Aspect::Resultative || !last.surface.starts_with(NO_RESULT_SURFACE_START)
        })
}

fn shape_after<'a>(
    token_at: &impl Fn(usize) -> Option<&'a Token>,
    index: usize,
) -> Option<TeiruShape> {
    let first = token_at(index + 1)?;
    if first.lemma_base() == CONTRACTED_TE_LEMMA {
        return Some(TeiruShape::Contracted);
    }
    let iru = token_at(index + 2)?;
    (first.is_te_de() && iru.is_lemma(pos::VERB, IRU_LEMMA)).then_some(TeiruShape::TeIru)
}

fn active_shape<'a>(
    token_at: &impl Fn(usize) -> Option<&'a Token>,
    index: usize,
) -> Option<(TeiruShape, bool)> {
    let verb = token_at(index)?;
    if !verb.is(pos::VERB) || !verb.form.is(JaForm::Continuative) {
        return None;
    }
    let shape = shape_after(token_at, index)?;
    let tail_start = index + 1 + shape.aux_tokens();
    let past_follows = (tail_start..tail_start + FOLLOWING_PAST_WINDOW)
        .any(|at| token_at(at).is_some_and(Token::is_ta_aux));
    Some((shape, past_follows))
}

pub fn site_shape<'a>(
    token_at: impl Fn(usize) -> Option<&'a Token>,
    index: usize,
) -> Option<TeiruShape> {
    active_shape(&token_at, index).and_then(|(shape, past)| (!past).then_some(shape))
}

pub fn past_site_shape<'a>(
    token_at: impl Fn(usize) -> Option<&'a Token>,
    index: usize,
) -> Option<TeiruShape> {
    active_shape(&token_at, index).and_then(|(shape, past)| past.then_some(shape))
}

fn compound_host<'a>(
    token_at: &impl Fn(usize) -> Option<&'a Token>,
    index: usize,
) -> Option<&'a Token> {
    let verb = token_at(index)?;
    let host = token_at(index.checked_sub(1)?)?;
    let hosted = if verb.lemma_base() == SAHEN_LIGHT_VERB {
        host.is(pos::NOUN)
    } else {
        verb.is(pos::VERB_NON_INDEPENDENT) && host.is(pos::VERB) && host.form.is(JaForm::Continuative)
    };
    hosted.then_some(host)
}

fn is_verb_compound<'a>(
    token_at: &impl Fn(usize) -> Option<&'a Token>,
    index: usize,
) -> bool {
    token_at(index).is_some_and(|verb| verb.lemma_base() != SAHEN_LIGHT_VERB)
        && compound_host(token_at, index).is_some()
}

fn has_verdict_row(key: &str) -> bool {
    table_aspect_of(key).is_some()
        || DOMINANT.get().contains_key(key)
        || PRESENT.get().contains_key(key)
}

pub fn site_start<'a>(token_at: impl Fn(usize) -> Option<&'a Token>, index: usize) -> usize {
    if compound_host(&token_at, index).is_some() { index - 1 } else { index }
}

pub fn site_key<'a>(
    token_at: impl Fn(usize) -> Option<&'a Token>,
    index: usize,
) -> Option<Cow<'a, str>> {
    let verb = token_at(index)?;
    let is_light = verb.lemma_base() == SAHEN_LIGHT_VERB;
    match compound_host(&token_at, index) {
        Some(host) => {
            let second = if is_light { SAHEN_LIGHT_VERB } else { lexical_key(verb) };
            Some(Cow::Owned(format!("{}{second}", lexical_key(host))))
        }
        None if is_light => None,
        None => Some(Cow::Borrowed(lexical_key(verb))),
    }
}

pub fn verdict_key<'a>(
    token_at: impl Fn(usize) -> Option<&'a Token>,
    index: usize,
) -> Option<Cow<'a, str>> {
    let key = site_key(&token_at, index)?;
    if is_verb_compound(&token_at, index) && !has_verdict_row(&key) {
        return token_at(index).map(|verb| Cow::Borrowed(lexical_key(verb)));
    }
    Some(key)
}

pub fn content_key(content: &[Token]) -> Option<Cow<'_, str>> {
    let last = content.len().checked_sub(1)?;
    verdict_key(|at| content.get(at), last)
}

pub(crate) struct SiteScore {
    index: usize,
    never_resultative: bool,
    resultative: Option<BinaryScore>,
    present: Option<BinaryScore>,
    dominant: Option<DominantVerdict>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum ScoreReach {
    ReadByMarks,
    All,
}

fn insert_site_features(ids: &mut impl FeatureSink, sentence: &Sentence, index: usize, key: &str) {
    sentence.insert_features(ids, index);
    ids.insert(SITE_KEY_FEATURE, &[key]);
}

fn score_models(
    (resultative, present): (Option<&BinaryModel>, Option<&BinaryModel>),
    sentence: &Sentence,
    index: usize,
    key: &str,
) -> (Option<BinaryScore>, Option<BinaryScore>) {
    let score_one = |model: &BinaryModel| {
        model.score_ids(collect_ids(model.feature_index(), |ids| {
            insert_site_features(ids, sentence, index, key);
        }))
    };
    let (Some(first), Some(second)) = (resultative, present) else {
        return (resultative.map(score_one), present.map(score_one));
    };
    let (first_ids, second_ids) =
        collect_id_pair(first.feature_index(), second.feature_index(), |ids| {
            insert_site_features(ids, sentence, index, key);
        });
    (Some(first.score_ids(first_ids)), Some(second.score_ids(second_ids)))
}

impl SiteScore {
    fn present_source(&self) -> Option<TeiruPresentSource> {
        match self.dominant {
            Some(DominantVerdict::Present) => Some(TeiruPresentSource::DominantKey),
            Some(DominantVerdict::Progressive) => None,
            None => self
                .present
                .is_some_and(|score| score.positive)
                .then_some(TeiruPresentSource::Model),
        }
    }
}

pub(crate) fn score_sites(
    sentence: &Sentence,
    view: &[&Token],
    sites: &[usize],
    reach: ScoreReach,
) -> Vec<SiteScore> {
    if sites.is_empty() {
        return Vec::new();
    }
    let aspect_model = MODEL.get();
    let present_model = PRESENT_MODEL.get();
    let dominant = DOMINANT.get();
    let counted = &TABLE.get().counted;
    sites
        .iter()
        .filter_map(|&index| {
            let key = verdict_key(|at| view.get(at).copied(), index)?;
            let never_resultative =
                matches!(counted.get(key.as_ref()), Some(CountedVerdict::NeverResultative));
            let dominant = dominant.get(key.as_ref()).copied();
            let all = reach == ScoreReach::All;
            let models = (
                (all || !never_resultative).then_some(*aspect_model),
                (all || dominant.is_none()).then_some(*present_model),
            );
            let (resultative, present) = score_models(models, sentence, index, &key);
            Some(SiteScore { index, never_resultative, resultative, present, dominant })
        })
        .collect()
}

pub fn passive_site_shape<'a>(
    token_at: impl Fn(usize) -> Option<&'a Token>,
    index: usize,
) -> Option<TeiruShape> {
    let verb = token_at(index)?;
    let voice = token_at(index + 1)?;
    let passive = verb.is(pos::VERB)
        && voice.is(pos::AUX_VERB)
        && PASSIVE_AUX_LEMMAS.contains(&voice.lemma_base())
        && voice.form.is(JaForm::Continuative);
    if !passive {
        return None;
    }
    let shape = shape_after(&token_at, index + 1)?;
    let tail_start = index + 2 + shape.aux_tokens();
    let past_follows = (tail_start..tail_start + FOLLOWING_PAST_WINDOW)
        .any(|at| token_at(at).is_some_and(Token::is_ta_aux));
    (!past_follows).then_some(shape)
}

pub(crate) fn sites(tokens: &[NormalizedToken]) -> Vec<usize> {
    (0..tokens.len())
        .filter(|&index| {
            site_shape(|at| tokens.get(at).map(|normalized| &normalized.token), index).is_some()
        })
        .collect()
}

pub(crate) fn past_sites(tokens: &[NormalizedToken]) -> Vec<usize> {
    (0..tokens.len())
        .filter(|&index| {
            past_site_shape(|at| tokens.get(at).map(|normalized| &normalized.token), index)
                .is_some()
        })
        .collect()
}

pub(crate) fn completed_past_sites(
    sentence: &Sentence,
    view: &[&Token],
    sites: &[usize],
) -> Vec<usize> {
    let completed = |index: usize| {
        let key = site_key(|at| view.get(at).copied(), index)
            .unwrap_or_else(|| Cow::Borrowed(lexical_key(view[index])));
        match PAST.get().get(key.as_ref()) {
            Some(verdict) => *verdict == PastVerdict::Completed,
            None => {
                let model = PAST_MODEL.get();
                let ids = collect_ids(model.feature_index(), |ids| {
                    insert_site_features(ids, sentence, index, &key);
                });
                !model.score_ids(ids).positive
            }
        }
    };
    sites.iter().copied().filter(|&index| completed(index)).collect()
}

pub(crate) fn mark_completed_past(tokens: &mut [NormalizedToken], sites: Vec<usize>) {
    for index in sites {
        tokens[index].token.mark.teiru_past_completed = true;
    }
}

fn score_document(tokens: &[NormalizedToken]) -> Vec<SiteScore> {
    let found = sites(tokens);
    if found.is_empty() {
        return Vec::new();
    }
    let view: Vec<&Token> = tokens.iter().map(|normalized| &normalized.token).collect();
    score_sites(&Sentence::new(&view), &view, &found, ScoreReach::All)
}

pub(crate) fn mark_sites(tokens: &mut [NormalizedToken], scores: Vec<SiteScore>) {
    for site in scores {
        let mark = &mut tokens[site.index].token.mark;
        mark.teiru_resultative |=
            site.resultative.is_some_and(|score| score.positive) && !site.never_resultative;
        mark.teiru_present = site.present_source();
    }
}

pub struct SiteLogits {
    pub key: String,
    pub resultative: f64,
    pub present: f64,
}

pub fn site_logits(tokens: &[NormalizedToken]) -> HashMap<usize, SiteLogits> {
    score_document(tokens)
        .into_iter()
        .filter_map(|site| {
            let key = verdict_key(|at| tokens.get(at).map(|normalized| &normalized.token), site.index)?;
            let logits = SiteLogits {
                key: key.into_owned(),
                resultative: site.resultative?.logit,
                present: site.present?.logit,
            };
            Some((site.index, logits))
        })
        .collect()
}
