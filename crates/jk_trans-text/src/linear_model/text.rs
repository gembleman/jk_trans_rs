use std::fmt::Write;

use super::*;

impl LinearModels {
    pub fn to_text(&self) -> Result<String, String> {
        let mut text = String::from("model\tclass\tkey\tweight\n");
        let mut names: Vec<_> = self.models.keys().copied().collect();
        names.sort_unstable();
        for name in names {
            let model = &self.models[name];
            writeln!(text, "{name}\t{MODEL_CLASS}\t{KIND_KEY}\t{}", model.kind().name()).unwrap();
            if let Model::Binary(binary) = model {
                writeln!(text, "{name}\t{MODEL_CLASS}\t{THRESHOLD_KEY}\t{}", binary.threshold).unwrap();
                if let Some(veto) = binary.veto {
                    writeln!(text, "{name}\t{MODEL_CLASS}\t{VETO_KEY}\t{veto}").unwrap();
                }
            }
            let weights = model.weights();
            for (class, bias) in weights.classes.iter().zip(&weights.bias) {
                writeln!(text, "{name}\t{class}\t{BIAS_KEY}\t{bias}").unwrap();
            }
            weights.index.visit_keys(|index, key| {
                for (class, weight) in weights.row_at(index) {
                    writeln!(text, "{name}\t{}\t{key}\t{weight}", weights.classes[class]).unwrap();
                }
            }).ok_or_else(|| format!("{}: model {name}: could not restore the feature key", self.file))?;
        }
        Ok(text)
    }
}
