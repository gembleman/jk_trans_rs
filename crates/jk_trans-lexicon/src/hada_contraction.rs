use std::sync::OnceLock;

use crate::fast_hash::HashMap;
use crate::table_schema::HADA_CONTRACTION;

const HADA: &str = "하";

pub fn contracted_negation(stem: &str, suffix: &str) -> Option<String> {
    let aux = negative_aux(suffix)?;
    let root = stem.strip_suffix(HADA)?;
    let form = forms().get(root)?.get(aux)?;
    Some(format!("{root}{form} {aux}"))
}

fn negative_aux(suffix: &str) -> Option<&'static str> {
    match suffix {
        "지 않" => Some("않"),
        "지 못" => Some("못"),
        _ => None,
    }
}

type FormsByAux = HashMap<&'static str, &'static str>;

pub fn check() -> Result<(), String> {
    forms_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

fn forms() -> &'static HashMap<&'static str, FormsByAux> {
    forms_result().as_ref().unwrap_or_else(|error| panic!("{error}"))
}

fn forms_result() -> &'static Result<HashMap<&'static str, FormsByAux>, String> {
    static FORMS: OnceLock<Result<HashMap<&'static str, FormsByAux>, String>> = OnceLock::new();
    FORMS.get_or_init(load_forms)
}

fn load_forms() -> Result<HashMap<&'static str, FormsByAux>, String> {
    let rows = HADA_CONTRACTION.rows(HADA_CONTRACTION.text())?;
    let mut by_root: HashMap<&'static str, FormsByAux> = HashMap::default();
    for row in rows.iter() {
        by_root.entry(row.cell(0)).or_default().insert(row.cell(1), row.cell(2));
    }
    Ok(by_root)
}
