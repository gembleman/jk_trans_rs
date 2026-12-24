use std::fmt;

use crate::data_table::{self, DataTable};
use crate::dictionary::Dictionary;
use crate::effects::{self, boundary};
use crate::fast_hash::HashMap;
use crate::linear_model::LinearModels;
use crate::symbol_table::sense_tag_base;
use crate::table_schema::{VERB_SENSE_CLASSES, VERB_SENSE_READING, VERB_SENSE_WEIGHTS};
use crate::token::{LexicalChoice, Token};
use crate::transfer::lexicon::peek_chosen_sense_entry;
use crate::transfer::normalize::NormalizedToken;
use crate::verb_sense::{Sentence, TargetLemmas, TargetPos};

const LEMMA_COLUMN: usize = 0;
const CLASS_COLUMN: usize = 1;
const KEY_COLUMN: usize = 2;
const KOREAN_COLUMN: usize = 3;
const DEFAULT_COLUMN: usize = 4;
const POS_COLUMN: usize = 5;

const WRITTEN_COLUMN: usize = 1;
const ALLOWED_COLUMN: usize = 2;
const ALLOWED_SEPARATOR: char = ',';

const NO_KEY: &str = "-";
const PROBE_GRAMMAR_TOKEN: usize = 0;
const PROBABILITY_SCALE: f64 = 10_000.0;

const DUPLICATE_CLASS_REASON: &str = "an earlier row has the same (lemma, class)";
const DEFAULT_KEY_REASON: &str = "the key of the default class must be -";
const CHOSEN_KEY_REASON: &str = "the key of a non-default class must have the form `lemma_한글` and its lemma must equal the lemma of the table";
const LEMMA_POS_REASON: &str = "all classes of one lemma must have the same part of speech";
const READING_LEMMA_REASON: &str = "lemma is not in the class table";
const DUPLICATE_READING_REASON: &str = "an earlier row has the same (lemma, written)";

#[derive(Debug, PartialEq, Eq)]
pub struct SenseClass {
    pub lemma: &'static str,
    pub name: &'static str,
    pub key: Option<&'static str>,
    pub korean: &'static str,
    pub pos: TargetPos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Probability(u16);

impl Probability {
    pub(crate) fn of(value: f64) -> Self {
        Self((value.clamp(0.0, 1.0) * PROBABILITY_SCALE).round() as u16)
    }
}

impl fmt::Display for Probability {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:.4}", f64::from(self.0) / PROBABILITY_SCALE)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SensePrediction {
    pub token: usize,
    pub class: &'static SenseClass,
    pub probability: Probability,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unrealized {
    Collocation,
    Bypass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Withdrawal {
    pub grammar_token: usize,
    pub reason: Unrealized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SenseState {
    Default,
    TailRule,
    LostMerge,
    LostLemma,
    Chosen { grammar_token: usize },
    Withdrawn { reason: Unrealized },
}

#[derive(Clone, Copy, Debug)]
pub struct SenseSettlement {
    pub prediction: SensePrediction,
    pub state: SenseState,
}

impl SenseSettlement {
    pub fn chosen(&self) -> Option<(usize, &'static str)> {
        match (self.state, self.prediction.class.key) {
            (SenseState::Chosen { grammar_token }, Some(key)) => Some((grammar_token, key)),
            _ => None,
        }
    }
}

pub struct SenseModels {
    linear: LinearModels,
    classes: HashMap<&'static str, Vec<SenseClass>>,
    readings: Readings,
    lemma_order: Vec<&'static str>,
    targets: TargetLemmas,
}

struct AllowedClasses(Vec<bool>);

type Readings = HashMap<&'static str, HashMap<&'static str, AllowedClasses>>;

impl AllowedClasses {
    fn parse(group: &[SenseClass], cell: &str) -> Result<Self, String> {
        let mut allowed = vec![false; group.len()];
        for name in cell.split(ALLOWED_SEPARATOR) {
            let Some(at) = group.iter().position(|class| class.name == name) else {
                return Err(format!("allowed class {name:?} is not in the class table of that lemma"));
            };
            if std::mem::replace(&mut allowed[at], true) {
                return Err(format!("allowed class {name:?} appears twice"));
            }
        }
        Ok(Self(allowed))
    }

    fn choose(&self, probabilities: &[f64]) -> Option<(usize, f64)> {
        let allowed = || {
            probabilities.iter().copied().enumerate().filter(|&(class, _)| self.0.get(class) == Some(&true))
        };
        let total: f64 = allowed().map(|(_, probability)| probability).sum();
        let (class, best) = allowed().reduce(|best, next| if next.1 > best.1 { next } else { best })?;
        (total > 0.0).then_some((class, best / total))
    }
}

type ClassGroups = (Vec<&'static str>, HashMap<&'static str, Vec<SenseClass>>);

fn read_class_groups() -> Result<ClassGroups, String> {
    let mut order: Vec<&'static str> = Vec::new();
    let mut groups: HashMap<&'static str, Vec<SenseClass>> = HashMap::default();
    for row in data_table::load_rows(&VERB_SENSE_CLASSES)? {
        let lemma = row.cell(LEMMA_COLUMN);
        let key = row.cell(KEY_COLUMN);
        let key = if data_table::flag_cell(&row, DEFAULT_COLUMN)? {
            if key != NO_KEY {
                return Err(row.cell_error(KEY_COLUMN, DEFAULT_KEY_REASON));
            }
            None
        } else if sense_tag_base(key) == Some(lemma) {
            Some(key)
        } else {
            return Err(row.cell_error(KEY_COLUMN, CHOSEN_KEY_REASON));
        };
        let pos = TargetPos::parse(row.cell(POS_COLUMN))
            .map_err(|reason| row.cell_error(POS_COLUMN, &reason))?;
        let class = SenseClass {
            lemma,
            name: row.cell(CLASS_COLUMN),
            key,
            korean: row.cell(KOREAN_COLUMN),
            pos,
        };
        let group = groups.entry(lemma).or_default();
        if group.iter().any(|known| known.name == class.name) {
            return Err(row.cell_error(CLASS_COLUMN, DUPLICATE_CLASS_REASON));
        }
        if group.iter().any(|known| known.pos != class.pos) {
            return Err(row.cell_error(POS_COLUMN, LEMMA_POS_REASON));
        }
        if group.is_empty() {
            order.push(lemma);
        }
        group.push(class);
    }
    Ok((order, groups))
}

fn in_model_order(
    lemma: &'static str,
    model_classes: &[&'static str],
    mut table_classes: Vec<SenseClass>,
) -> Result<Vec<SenseClass>, String> {
    let defaults: Vec<&SenseClass> = table_classes.iter().filter(|class| class.key.is_none()).collect();
    let one_default_gloss = defaults.windows(2).all(|pair| pair[0].korean == pair[1].korean);
    if defaults.is_empty() || !one_default_gloss {
        return Err(format!(
            "{}: {lemma}: there must be at least one default class and their main reference translations must all be equal",
            VERB_SENSE_CLASSES.file
        ));
    }
    let mut ordered = Vec::with_capacity(model_classes.len());
    for &name in model_classes {
        let Some(at) = table_classes.iter().position(|class| class.name == name) else {
            return Err(format!(
                "{}: {lemma}: model class {name} is not in the class table",
                VERB_SENSE_CLASSES.file
            ));
        };
        ordered.push(table_classes.swap_remove(at));
    }
    match table_classes.first() {
        Some(extra) => Err(format!(
            "{}: {lemma}: class {} is not in model {}",
            VERB_SENSE_CLASSES.file, extra.name, VERB_SENSE_WEIGHTS.file
        )),
        None => Ok(ordered),
    }
}

fn read_readings(classes: &HashMap<&'static str, Vec<SenseClass>>) -> Result<Readings, String> {
    let mut readings: Readings = HashMap::default();
    for row in data_table::load_rows(&VERB_SENSE_READING)? {
        let lemma = row.cell(LEMMA_COLUMN);
        let Some(group) = classes.get(lemma) else {
            return Err(row.cell_error(LEMMA_COLUMN, READING_LEMMA_REASON));
        };
        let allowed = AllowedClasses::parse(group, row.cell(ALLOWED_COLUMN))
            .map_err(|reason| row.cell_error(ALLOWED_COLUMN, &reason))?;
        if readings.entry(lemma).or_default().insert(row.cell(WRITTEN_COLUMN), allowed).is_some() {
            return Err(row.cell_error(WRITTEN_COLUMN, DUPLICATE_READING_REASON));
        }
    }
    Ok(readings)
}

fn load_models() -> Result<SenseModels, String> {
    let linear = LinearModels::load(&VERB_SENSE_WEIGHTS)?;
    let (lemma_order, mut groups) = read_class_groups()?;
    let mut classes: HashMap<&'static str, Vec<SenseClass>> = HashMap::default();
    for &lemma in &lemma_order {
        let model = linear.multiclass(lemma)?;
        let table_classes = groups.remove(lemma).unwrap_or_default();
        classes.insert(lemma, in_model_order(lemma, model.classes(), table_classes)?);
    }
    if let Some(name) = linear.names().find(|name| !classes.contains_key(name)) {
        return Err(format!("{}: class of model {name} is not in table {}", VERB_SENSE_WEIGHTS.file, VERB_SENSE_CLASSES.file));
    }
    let readings = read_readings(&classes)?;
    let entries = classes.iter().filter_map(|(&lemma, group)| Some((lemma, group.first()?.pos)));
    let targets = TargetLemmas::of_entries(entries);
    Ok(SenseModels { linear, classes, readings, lemma_order, targets })
}

pub static MODELS: DataTable<SenseModels> = DataTable::new(load_models);

pub fn chosen_keys_in(class_table_text: &str) -> Vec<String> {
    VERB_SENSE_CLASSES
        .rows(class_table_text)
        .unwrap_or_default()
        .iter()
        .map(|row| row.cell(KEY_COLUMN))
        .filter(|&key| key != NO_KEY)
        .map(str::to_owned)
        .collect()
}

impl SenseModels {
    fn allowed_for(&self, token: &Token) -> Option<&AllowedClasses> {
        self.readings.get(token.lemma.as_str())?.get(&*token.orth_base)
    }

    fn predict(&'static self, tokens: &[&Token]) -> Vec<SensePrediction> {
        let sentence = Sentence::new(tokens);
        (0..tokens.len())
            .filter(|&index| self.targets.holds(tokens[index]))
            .filter_map(|index| {
                let lemma = tokens[index].lemma.as_str();
                let model = self.linear.multiclass(lemma).ok()?;
                let prediction = model.predict_ids(sentence.feature_ids(index, model.feature_index()));
                let (chosen, probability) = match self.allowed_for(tokens[index]) {
                    Some(allowed) => allowed.choose(&prediction.probabilities)?,
                    None => (prediction.class, *prediction.probabilities.get(prediction.class)?),
                };
                let class = self.classes.get(lemma)?.get(chosen)?;
                Some(SensePrediction { token: index, class, probability: Probability::of(probability) })
            })
            .collect()
    }
}

pub fn predict_document(tokens: &[NormalizedToken]) -> Vec<SensePrediction> {
    let models = MODELS.get();
    if !tokens.iter().any(|normalized| models.targets.holds(&normalized.token)) {
        return Vec::new();
    }
    let view: Vec<&Token> = tokens.iter().map(|normalized| &normalized.token).collect();
    models.predict(&view)
}

fn probe_token(class: &SenseClass, key: &'static str) -> Token {
    let mut probe = Token::new(class.lemma, class.pos.probe(), class.lemma);
    probe.lemma = key.into();
    probe.mark.set_lexical_choice(Some(LexicalChoice::new(key, PROBE_GRAMMAR_TOKEN)));
    probe
}

pub fn check_against(dictionary: &Dictionary) -> Result<(), String> {
    MODELS.check()?;
    let models = MODELS.get();
    let mut missing: Vec<String> = Vec::new();
    for lemma in &models.lemma_order {
        for class in &models.classes[lemma] {
            let Some(key) = class.key else { continue };
            if crate::symbols::symbol_of(key).is_none() {
                missing.push(format!(
                    "{}: {lemma} {}: choice key {key} is not in the symbol table",
                    VERB_SENSE_CLASSES.file, class.name
                ));
            }
            if peek_chosen_sense_entry(dictionary, &probe_token(class, key)).is_none() {
                missing.push(format!(
                    "{}: {lemma} {}: choice key {key} has no tail dictionary row",
                    VERB_SENSE_CLASSES.file, class.name
                ));
            }
        }
    }
    if missing.is_empty() { Ok(()) } else { Err(missing.join("\n")) }
}

pub fn begin_use_log(on: bool) {
    boundary::begin_uses(on);
}

pub fn record_use(choice: LexicalChoice) {
    effects::emit_sense_use(choice);
}

pub fn use_log_len() -> usize {
    boundary::uses_len()
}

pub fn truncate_use_log(len: usize) {
    boundary::truncate_uses(len);
}

pub fn take_uses() -> Vec<LexicalChoice> {
    boundary::take_uses()
}
