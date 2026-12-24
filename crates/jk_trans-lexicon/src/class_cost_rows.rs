use crate::lexicon_data::CLASS_COST_ROWS;
use jk_trans_rules_ir::lexicon_rules::{ClassCostRow, ClassSurfaces};

#[derive(Debug)]
pub enum SurfaceClass {
    SingleChar { first: char, last: char },
    Listed(Vec<String>),
}

#[derive(Debug)]
pub struct ClassCost {
    pub pos_prefix: String,
    pub surface_class: SurfaceClass,
    pub spared: Vec<char>,
    pub delta: i64,
}

impl ClassCost {
    pub fn matches_pos(&self, feature: &str) -> bool {
        feature == self.pos_prefix
            || feature
                .strip_prefix(self.pos_prefix.as_str())
                .is_some_and(|rest| rest.starts_with(','))
    }

    pub fn surfaces(&self) -> Vec<String> {
        match &self.surface_class {
            SurfaceClass::SingleChar { first, last } => (*first..=*last)
                .filter(|ch| !self.spared.contains(ch))
                .map(String::from)
                .collect(),
            SurfaceClass::Listed(surfaces) => surfaces.clone(),
        }
    }
}

fn cost_of(row: &ClassCostRow<'_>) -> ClassCost {
    let (surface_class, spared) = match row.shift.surfaces {
        ClassSurfaces::Chars { first, last, spared } => {
            (SurfaceClass::SingleChar { first, last }, spared.chars().collect())
        }
        ClassSurfaces::Listed(surfaces) => (
            SurfaceClass::Listed(surfaces.iter().map(|surface| (*surface).to_owned()).collect()),
            Vec::new(),
        ),
    };
    ClassCost {
        pos_prefix: row.pos_prefix.to_owned(),
        surface_class,
        spared,
        delta: row.shift.delta,
    }
}

pub fn rules() -> Vec<ClassCost> {
    CLASS_COST_ROWS.iter().map(cost_of).collect()
}
