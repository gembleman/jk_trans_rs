mod binary;
mod cells;
mod text;

use crate::table_schema::{ModelSchema, Row, TableSchema};
use crate::feature_index::{FeatureId, FeatureIndex};
use crate::fast_hash::HashMap;
use cells::{Cells, RowCells};

const MODEL_COLUMN: usize = 0;
const CLASS_COLUMN: usize = 1;
const KEY_COLUMN: usize = 2;
const WEIGHT_COLUMN: usize = 3;

const MODEL_CLASS: &str = "*";
const BINARY_CLASS: &str = "1";
const BIAS_KEY: &str = "@bias";
const KIND_KEY: &str = "@kind";
const THRESHOLD_KEY: &str = "@threshold";
const VETO_KEY: &str = "@veto";
const RESERVED_PREFIX: char = '@';
const BINARY_KIND: &str = "binary";
const MULTICLASS_KIND: &str = "multiclass";
const MIN_MULTICLASS_CLASSES: usize = 2;
const UNSET: f64 = f64::NAN;

const WEIGHT_REASON: &str = "weight is not a finite number";
const NEGATIVE_ZERO_BIAS_REASON: &str = "@bias is -0.0 (signed zero is not allowed)";
const ZERO_WEIGHT_REASON: &str = "feature weight is 0 (no row means 0)";
const DUPLICATE_REASON: &str = "the same (model, class, key) appears earlier";
const KIND_REASON: &str = "@kind value must be binary or multiclass";
const MODEL_KEY_REASON: &str = "the key of a class * row must be one of @kind, @threshold, @veto";
const RESERVED_KEY_REASON: &str = "the only key starting with @ allowed here is @bias";
const MULTICLASS_VETO_REASON: &str = "@veto is not allowed in a multiclass model";
const UNKNOWN_CLASS_REASON: &str = "class not found";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelKind {
    Binary,
    Multiclass,
}

impl ModelKind {
    fn name(self) -> &'static str {
        match self {
            Self::Binary => BINARY_KIND,
            Self::Multiclass => MULTICLASS_KIND,
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::Binary, Self::Multiclass].into_iter().find(|kind| kind.name() == text)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BinaryScore {
    pub logit: f64,
    pub positive: bool,
}

#[derive(Clone, Debug)]
pub struct Prediction {
    pub class: usize,
    pub probabilities: Vec<f64>,
}

#[derive(Clone, Copy)]
struct Origin {
    file: &'static str,
    model: &'static str,
}

impl Origin {
    fn error(self, reason: &str) -> String {
        format!("{}: model {}: {reason}", self.file, self.model)
    }
}

struct Weights {
    classes: Vec<&'static str>,
    bias: Vec<f64>,
    index: FeatureIndex,
    cells: Cells,
}

impl Weights {
    fn row_id(&self, id: FeatureId) -> RowCells<'_> {
        self.row_at(id.index())
    }

    fn row_at(&self, index: usize) -> RowCells<'_> {
        self.cells.row(index, self.classes.len())
    }
}

#[derive(Default)]
struct ModelRows {
    kind: Option<ModelKind>,
    threshold: Option<f64>,
    veto: Option<f64>,
}

type ModelGroup<'r> = (&'static str, Vec<&'r Row<'static>>);

fn finite_weight(row: &Row<'static>) -> Result<f64, String> {
    row.cell(WEIGHT_COLUMN)
        .parse::<f64>()
        .ok()
        .filter(|weight| weight.is_finite())
        .ok_or_else(|| row.cell_error(WEIGHT_COLUMN, WEIGHT_REASON))
}

fn is_negative_zero(weight: f64) -> bool {
    weight == 0.0 && weight.is_sign_negative()
}

fn is_model_row(row: &Row<'static>) -> bool {
    row.cell(CLASS_COLUMN) == MODEL_CLASS
}

fn group_by_model<'r>(rows: &'r [Row<'static>]) -> Vec<ModelGroup<'r>> {
    let mut group_of: HashMap<&'static str, usize> = HashMap::default();
    let mut groups: Vec<ModelGroup<'r>> = Vec::new();
    for row in rows {
        let name = row.cell(MODEL_COLUMN);
        let group = *group_of.entry(name).or_insert_with(|| {
            groups.push((name, Vec::new()));
            groups.len() - 1
        });
        groups[group].1.push(row);
    }
    groups
}

fn read_model_rows(rows: &[&Row<'static>]) -> Result<ModelRows, String> {
    let mut model = ModelRows::default();
    for row in rows.iter().copied().filter(|row| is_model_row(row)) {
        let repeated = match row.cell(KEY_COLUMN) {
            KIND_KEY => {
                let kind = ModelKind::parse(row.cell(WEIGHT_COLUMN))
                    .ok_or_else(|| row.cell_error(WEIGHT_COLUMN, KIND_REASON))?;
                model.kind.replace(kind).is_some()
            }
            THRESHOLD_KEY => model.threshold.replace(finite_weight(row)?).is_some(),
            VETO_KEY => model.veto.replace(finite_weight(row)?).is_some(),
            _ => return Err(row.cell_error(KEY_COLUMN, MODEL_KEY_REASON)),
        };
        if repeated {
            return Err(row.error(DUPLICATE_REASON));
        }
    }
    Ok(model)
}

fn class_order(rows: &[&Row<'static>]) -> Vec<&'static str> {
    let mut classes: Vec<&'static str> = Vec::new();
    for row in rows.iter().copied().filter(|row| !is_model_row(row)) {
        let class = row.cell(CLASS_COLUMN);
        if !classes.contains(&class) {
            classes.push(class);
        }
    }
    classes
}

fn read_weights(
    origin: Origin,
    rows: &[&Row<'static>],
    classes: Vec<&'static str>,
    kind: ModelKind,
) -> Result<Weights, String> {
    let width = classes.len();
    let mut bias = vec![UNSET; width];
    let mut row_of_key: HashMap<&'static str, usize> = HashMap::default();
    let key_capacity = if width == 1 {
        rows.len()
    } else {
        let mut previous_key = None;
        rows.iter().copied().filter(|row| !is_model_row(row)).filter_map(|row| {
            let key = row.cell(KEY_COLUMN);
            (key != BIAS_KEY).then_some(key)
        }).filter(|&key| previous_key.replace(key) != Some(key)).count()
    };
    row_of_key.reserve(key_capacity);
    let mut cells = Vec::with_capacity(rows.len());
    for row in rows.iter().copied().filter(|row| !is_model_row(row)) {
        let class_name = row.cell(CLASS_COLUMN);
        let Some(class) = classes.iter().position(|&known| known == class_name) else {
            return Err(row.cell_error(CLASS_COLUMN, UNKNOWN_CLASS_REASON));
        };
        let key = row.cell(KEY_COLUMN);
        let weight = finite_weight(row)?;
        let slot = if key == BIAS_KEY {
            if is_negative_zero(weight) {
                return Err(row.cell_error(WEIGHT_COLUMN, NEGATIVE_ZERO_BIAS_REASON));
            }
            &mut bias[class]
        } else if key.starts_with(RESERVED_PREFIX) {
            return Err(row.cell_error(KEY_COLUMN, RESERVED_KEY_REASON));
        } else {
            if weight == 0.0 {
                return Err(row.cell_error(WEIGHT_COLUMN, ZERO_WEIGHT_REASON));
            }
            let next = row_of_key.len();
            let index = *row_of_key.entry(key).or_insert(next);
            if cells.len() < (index + 1) * width {
                cells.resize((index + 1) * width, UNSET);
            }
            &mut cells[index * width + class]
        };
        if !slot.is_nan() {
            return Err(row.error(DUPLICATE_REASON));
        }
        *slot = weight;
    }
    if let Some(missing) = bias.iter().position(|value| value.is_nan()) {
        return Err(origin.error(&format!("class {} has no reserved row {BIAS_KEY}", classes[missing])));
    }
    let mut keys: Vec<&'static str> = row_of_key.keys().copied().collect();
    keys.sort_unstable();
    let sorted_rows = keys.iter().map(|key| {
        let start = row_of_key[key] * width;
        &cells[start..start + width]
    });
    let cells = match kind {
        ModelKind::Binary => Cells::dense_from_rows(sorted_rows),
        ModelKind::Multiclass => Cells::sparse_from_rows(width, sorted_rows)
            .map_err(|reason| origin.error(&reason))?,
    };
    let index = FeatureIndex::build(&keys).map_err(|reason| origin.error(&reason))?;
    Ok(Weights { classes, bias, index, cells })
}

fn read_model(origin: Origin, rows: &[&Row<'static>]) -> Result<Model, String> {
    let values = read_model_rows(rows)?;
    let kind = values
        .kind
        .ok_or_else(|| origin.error(&format!("no reserved row {MODEL_CLASS} {KIND_KEY}")))?;
    let classes = class_order(rows);
    if classes.is_empty() {
        return Err(origin.error("no class rows"));
    }
    let weights = read_weights(origin, rows, classes, kind)?;
    match kind {
        ModelKind::Binary => {
            BinaryModel::build(origin, weights, values.threshold, values.veto).map(Model::Binary)
        }
        ModelKind::Multiclass => {
            if values.veto.is_some() {
                return Err(origin.error(MULTICLASS_VETO_REASON));
            }
            MulticlassModel::build(origin, weights, values.threshold).map(Model::Multiclass)
        }
    }
}

pub struct BinaryModel {
    weights: Weights,
    threshold: f64,
    veto: Option<f64>,
}

impl BinaryModel {
    fn build(
        origin: Origin,
        weights: Weights,
        threshold: Option<f64>,
        veto: Option<f64>,
    ) -> Result<Self, String> {
        let threshold = threshold.ok_or_else(|| {
            origin.error(&format!("no reserved row {MODEL_CLASS} {THRESHOLD_KEY}"))
        })?;
        if weights.classes != [BINARY_CLASS] {
            return Err(origin.error(&format!(
                "a binary model must have exactly one class, {BINARY_CLASS}: {:?}",
                weights.classes
            )));
        }
        Ok(Self { weights, threshold, veto })
    }

    pub fn feature_index(&self) -> &FeatureIndex {
        &self.weights.index
    }

    pub fn veto(&self) -> Option<f64> {
        self.veto
    }

    pub fn score_ids(&self, ids: impl IntoIterator<Item = FeatureId>) -> BinaryScore {
        self.score_terms(ids.into_iter().map(|id| {
            if id.is_missing() { 0.0 } else { self.weight(id) }
        }))
    }

    pub fn score<'a>(&self, keys: impl IntoIterator<Item = &'a str>) -> BinaryScore {
        self.score_terms(keys.into_iter().map(|key| {
            self.weights.index.get(key).map_or(0.0, |id| self.weight(id))
        }))
    }

    fn weight(&self, id: FeatureId) -> f64 {
        self.weights.row_id(id).map(|(_, weight)| weight).next().unwrap_or(0.0)
    }

    fn score_terms(&self, terms: impl Iterator<Item = f64>) -> BinaryScore {
        let logit = terms.fold(self.weights.bias[0], |sum, term| sum + term);
        BinaryScore { logit, positive: logit > self.threshold }
    }
}

pub struct MulticlassModel {
    weights: Weights,
}

impl MulticlassModel {
    fn build(origin: Origin, weights: Weights, threshold: Option<f64>) -> Result<Self, String> {
        if threshold.is_some() {
            return Err(
                origin.error(&format!("a multiclass model cannot have a {THRESHOLD_KEY} row"))
            );
        }
        if weights.classes.len() < MIN_MULTICLASS_CLASSES {
            return Err(origin.error(&format!(
                "a multiclass model needs at least {MIN_MULTICLASS_CLASSES} classes: {:?}",
                weights.classes
            )));
        }
        Ok(Self { weights })
    }

    pub fn classes(&self) -> &[&'static str] {
        &self.weights.classes
    }

    pub fn feature_index(&self) -> &FeatureIndex {
        &self.weights.index
    }

    pub fn predict_ids(&self, ids: impl IntoIterator<Item = FeatureId>) -> Prediction {
        predicted(self.sum_rows(ids.into_iter().filter(|id| !id.is_missing())))
    }

    pub fn scores<'a>(&self, keys: impl IntoIterator<Item = &'a str>) -> Vec<f64> {
        self.sum_rows(keys.into_iter().filter_map(|key| self.weights.index.get(key)))
    }

    pub fn predict<'a>(&self, keys: impl IntoIterator<Item = &'a str>) -> Prediction {
        predicted(self.scores(keys))
    }

    fn sum_rows(&self, ids: impl Iterator<Item = FeatureId>) -> Vec<f64> {
        let mut scores = self.weights.bias.clone();
        for id in ids {
            for (class, weight) in self.weights.row_id(id) {
                scores[class] += weight;
            }
        }
        scores
    }
}

pub enum Model {
    Binary(BinaryModel),
    Multiclass(MulticlassModel),
}

impl Model {
    fn kind(&self) -> ModelKind {
        match self {
            Self::Binary(_) => ModelKind::Binary,
            Self::Multiclass(_) => ModelKind::Multiclass,
        }
    }

    fn weights(&self) -> &Weights {
        match self {
            Self::Binary(model) => &model.weights,
            Self::Multiclass(model) => &model.weights,
        }
    }
}

pub struct LinearModels {
    file: &'static str,
    models: HashMap<&'static str, Model>,
}

impl LinearModels {
    pub fn load(schema: &'static ModelSchema) -> Result<Self, String> {
        let file = schema.table.file;
        match crate::data_source::model_source(file, schema.announces_override) {
            crate::data_source::ModelSource::Packed(bytes) => Self::from_binary(file, bytes),
            crate::data_source::ModelSource::Text(text) => Self::from_text(&schema.table, text),
        }
    }

    pub fn from_text(schema: &'static TableSchema, text: &'static str) -> Result<Self, String> {
        let rows = schema.rows(text)?;
        let mut models: HashMap<&'static str, Model> = HashMap::default();
        for (name, group) in group_by_model(&rows) {
            let origin = Origin { file: schema.file, model: name };
            models.insert(name, read_model(origin, &group)?);
        }
        Ok(Self { file: schema.file, models })
    }

    pub fn get(&self, name: &str) -> Option<&Model> {
        self.models.get(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.models.keys().copied()
    }

    pub fn binary(&self, name: &str) -> Result<&BinaryModel, String> {
        match self.get(name) {
            Some(Model::Binary(model)) => Ok(model),
            found => Err(self.unreadable(name, ModelKind::Binary, found)),
        }
    }

    pub fn multiclass(&self, name: &str) -> Result<&MulticlassModel, String> {
        match self.get(name) {
            Some(Model::Multiclass(model)) => Ok(model),
            found => Err(self.unreadable(name, ModelKind::Multiclass, found)),
        }
    }

    fn unreadable(&self, name: &str, wanted: ModelKind, found: Option<&Model>) -> String {
        match found {
            None => format!("{}: no model {name}", self.file),
            Some(model) => format!(
                "{}: model {name}: {KIND_KEY} is {} but it is being read as {}",
                self.file,
                model.kind().name(),
                wanted.name()
            ),
        }
    }
}

fn predicted(scores: Vec<f64>) -> Prediction {
    Prediction { class: argmax(&scores), probabilities: softmax(scores) }
}

fn argmax(scores: &[f64]) -> usize {
    (1..scores.len()).fold(0, |best, index| if scores[index] > scores[best] { index } else { best })
}

fn softmax(mut scores: Vec<f64>) -> Vec<f64> {
    let top = scores[argmax(&scores)];
    for score in &mut scores {
        *score = (*score - top).exp();
    }
    let total: f64 = scores.iter().sum();
    for score in &mut scores {
        *score /= total;
    }
    scores
}
