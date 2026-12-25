use super::cells::{OFFSET_BYTES, SparseCells, VALUE_BYTES};
use super::*;
use crate::feature_index::IndexParts;

const MAGIC_PREFIX: &[u8] = b"GLUAMDL";
const FIRST_VERSION: u8 = 1;
const VERSION: u8 = 4;
const BINARY_TAG: u8 = 0;
const MULTICLASS_TAG: u8 = 1;
const VETOED_BINARY_TAG: u8 = 2;

struct Reader {
    remaining: &'static [u8],
    error: String,
}

impl Reader {
    fn bytes(&mut self, count: usize) -> Result<&'static [u8], String> {
        if count > self.remaining.len() {
            return Err(self.error.clone());
        }
        let (bytes, rest) = self.remaining.split_at(count);
        self.remaining = rest;
        Ok(bytes)
    }

    fn count(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()) as usize)
    }

    fn block(&mut self) -> Result<&'static [u8], String> {
        let count = self.count()?;
        self.bytes(count)
    }

    fn text(&mut self) -> Result<&'static str, String> {
        simdutf8::basic::from_utf8(self.block()?).map_err(|_| self.error.clone())
    }

    fn number(&mut self) -> Result<f64, String> {
        let value = f64::from_le_bytes(self.bytes(8)?.try_into().unwrap());
        if value.is_finite() { Ok(value) } else { Err(self.error.clone()) }
    }

    fn numbers(&mut self, count: usize) -> Result<Vec<f64>, String> {
        if count > self.remaining.len() / 8 {
            return Err(self.error.clone());
        }
        (0..count).map(|_| self.number()).collect()
    }

    fn array(&mut self, count: usize, item_bytes: usize) -> Result<&'static [u8], String> {
        let length = count.checked_mul(item_bytes).ok_or_else(|| self.error.clone())?;
        self.bytes(length)
    }

    fn dense_cells(&mut self, features: usize, width: usize) -> Result<Cells, String> {
        let count = features.checked_mul(width).ok_or_else(|| self.error.clone())?;
        Ok(Cells::Dense(self.numbers(count)?.into_boxed_slice()))
    }

    fn sparse_cells(&mut self, features: usize, width: usize) -> Result<Cells, String> {
        let stored = self.count()?;
        let offsets = self.array(features + 1, OFFSET_BYTES)?;
        let classes = self.array(stored, 1)?;
        let values = self.array(stored, VALUE_BYTES)?;
        SparseCells::from_parts(width, offsets, classes, values)
            .map(Cells::Sparse)
            .ok_or_else(|| self.error.clone())
    }
}

fn put_count(bytes: &mut Vec<u8>, count: usize) -> Result<(), String> {
    let count = u32::try_from(count).map_err(|_| "model binary size exceeds the u32 range".to_owned())?;
    bytes.extend_from_slice(&count.to_le_bytes());
    Ok(())
}

fn put_block(bytes: &mut Vec<u8>, value: &[u8]) -> Result<(), String> {
    put_count(bytes, value.len())?;
    bytes.extend_from_slice(value);
    Ok(())
}

impl LinearModels {
    pub fn to_binary(&self) -> Result<Vec<u8>, String> {
        let mut bytes = MAGIC_PREFIX.to_vec();
        bytes.push(VERSION);
        put_count(&mut bytes, self.models.len())?;
        let mut names: Vec<_> = self.models.keys().copied().collect();
        names.sort_unstable();
        for name in names {
            put_block(&mut bytes, name.as_bytes())?;
            let model = &self.models[name];
            let (kind, threshold, veto) = match model {
                Model::Binary(model) => match model.veto {
                    None => (BINARY_TAG, model.threshold, None),
                    Some(veto) => (VETOED_BINARY_TAG, model.threshold, Some(veto)),
                },
                Model::Multiclass(_) => (MULTICLASS_TAG, 0.0, None),
            };
            let weights = model.weights();
            bytes.push(kind);
            bytes.extend_from_slice(&threshold.to_le_bytes());
            if let Some(veto) = veto {
                bytes.extend_from_slice(&veto.to_le_bytes());
            }
            put_count(&mut bytes, weights.classes.len())?;
            for class in &weights.classes {
                put_block(&mut bytes, class.as_bytes())?;
            }
            for bias in &weights.bias {
                bytes.extend_from_slice(&bias.to_le_bytes());
            }
            let index = weights.index.parts();
            put_count(&mut bytes, index.count)?;
            put_block(&mut bytes, index.fst)?;
            put_block(&mut bytes, index.starts)?;
            put_block(&mut bytes, index.entries)?;
            match &weights.cells {
                Cells::Dense(cells) => {
                    for cell in cells {
                        bytes.extend_from_slice(&cell.to_le_bytes());
                    }
                }
                Cells::Sparse(cells) => {
                    let (offsets, classes, values) = cells.parts();
                    put_count(&mut bytes, classes.len())?;
                    bytes.extend_from_slice(offsets);
                    bytes.extend_from_slice(classes);
                    bytes.extend_from_slice(values);
                }
            }
        }
        Ok(bytes)
    }

    pub fn verify_binary(file: &'static str, bytes: &'static [u8]) -> Result<(), String> {
        let parsed = Self::from_binary(file, bytes)?;
        for (name, model) in &parsed.models {
            model
                .weights()
                .index
                .validate()
                .ok_or_else(|| format!("{file}: model {name}: feature index is corrupted"))?;
        }
        if parsed.to_binary()? != bytes {
            return Err(format!("{file}: rewriting the model binary gives a result different from the original"));
        }
        Ok(())
    }

    pub fn from_binary(file: &'static str, bytes: &'static [u8]) -> Result<Self, String> {
        let mut input = Reader { remaining: bytes, error: format!("{file}: invalid model binary format") };
        let (prefix, version) = (input.bytes(MAGIC_PREFIX.len())?, input.bytes(1)?[0]);
        if prefix != MAGIC_PREFIX {
            return Err(input.error);
        }
        if (FIRST_VERSION..VERSION).contains(&version) {
            return Err(format!(
                "{file}: model binary has an old format (version {version}) and cannot be read. it must be rebuilt"
            ));
        }
        if version != VERSION {
            return Err(input.error);
        }
        let count = input.count()?;
        if count > input.remaining.len() / 29 {
            return Err(input.error);
        }
        let mut models = HashMap::with_capacity_and_hasher(count, Default::default());
        for _ in 0..count {
            let name = input.text()?;
            let kind = input.bytes(1)?[0];
            let threshold = input.number()?;
            let veto = (kind == VETOED_BINARY_TAG).then(|| input.number()).transpose()?;
            let width = input.count()?;
            if name.is_empty() || width == 0 || width > input.remaining.len() / 12 {
                return Err(input.error);
            }
            let mut classes = Vec::with_capacity(width);
            for _ in 0..width {
                let class = input.text()?;
                if class.is_empty() || classes.contains(&class) {
                    return Err(input.error);
                }
                classes.push(class);
            }
            let bias = input.numbers(width)?;
            let features = input.count()?;
            let parts = IndexParts {
                count: features,
                fst: input.block()?,
                starts: input.block()?,
                entries: input.block()?,
            };
            let index = FeatureIndex::from_parts(parts).ok_or_else(|| input.error.clone())?;
            let origin = Origin { file, model: name };
            let model = match kind {
                BINARY_TAG | VETOED_BINARY_TAG => {
                    let cells = input.dense_cells(features, width)?;
                    let weights = Weights { classes, bias, index, cells };
                    Model::Binary(BinaryModel::build(origin, weights, Some(threshold), veto)?)
                }
                MULTICLASS_TAG if threshold == 0.0 => {
                    let cells = input.sparse_cells(features, width)?;
                    let weights = Weights { classes, bias, index, cells };
                    Model::Multiclass(MulticlassModel::build(origin, weights, None)?)
                }
                _ => return Err(input.error),
            };
            if models.insert(name, model).is_some() {
                return Err(input.error);
            }
        }
        if !input.remaining.is_empty() {
            return Err(input.error);
        }
        Ok(Self { file, models })
    }
}
