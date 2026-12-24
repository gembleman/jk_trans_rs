use crate::Token;
use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::HashMap;
use crate::table_schema::PLACE_PRONOUN;

const ANY_SURFACE: &str = "*";

pub type PlacePronouns = HashMap<&'static str, Vec<PlacePronoun>>;

pub struct PlacePronoun {
    surface: Option<&'static str>,
    pub korean: &'static str,
    pub series: &'static str,
}

pub static PLACE_PRONOUNS: DataTable<PlacePronouns> = DataTable::new(load_place_pronouns);

fn load_place_pronouns() -> Result<PlacePronouns, String> {
    let mut places = PlacePronouns::default();
    for row in data_table::load_rows(&PLACE_PRONOUN)? {
        places.entry(row.cell(0)).or_default().push(place_pronoun_of(&row)?);
    }
    Ok(places)
}

fn place_pronoun_of(row: &Row<'static>) -> Result<PlacePronoun, String> {
    Ok(PlacePronoun {
        surface: Some(row.cell(1)).filter(|surface| *surface != ANY_SURFACE),
        korean: row.cell(2),
        series: series_cell(row, 3)?,
    })
}

fn series_cell(row: &Row<'static>, index: usize) -> Result<&'static str, String> {
    match row.cell(index) {
        series @ ("ko" | "so" | "a" | "do" | "-") => Ok(series),
        _ => Err(row.cell_error(index, "one of ko·so·a·do·-")),
    }
}

pub fn place_of(head: &Token) -> Option<&'static PlacePronoun> {
    let places = PLACE_PRONOUNS.get();
    places
        .get(head.lemma.as_str())?
        .iter()
        .find(|place| place.surface.is_none_or(|surface| surface == head.surface.as_ref()))
}
