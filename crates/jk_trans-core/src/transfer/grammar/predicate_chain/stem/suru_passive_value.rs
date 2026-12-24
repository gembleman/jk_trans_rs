use super::SuruPassive;
use crate::Token;
use crate::data_table::{self, DataTable, Row};
use crate::semantic_class::{self, SemClass};
use crate::table_schema::SURU_PASSIVE;
use crate::token::PosClass;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PassiveFrame {
    Adverb,
    Ni,
    To,
    SymbolTo,
    Wo,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PassiveKey {
    Surface(&'static str),
    Class(SemClass),
    Pos(PosClass),
}

impl PassiveKey {
    fn matches(self, token: &Token) -> bool {
        match self {
            Self::Surface(surface) => token.surface.as_ref() == surface,
            Self::Class(class) => semantic_class::has_sym(token.surface.sym(), class),
            Self::Pos(class) => token.is(class),
        }
    }
}

struct PassiveRow {
    frame: PassiveFrame,
    key: PassiveKey,
    passive: Option<SuruPassive>,
}

const KEY_CELL: usize = 2;
const STEM_CELL: usize = 3;
const ABSTAIN_STEM: &str = "-";

static PASSIVE_ROWS: DataTable<Vec<PassiveRow>> = DataTable::new(load_passive_rows);

fn load_passive_rows() -> Result<Vec<PassiveRow>, String> {
    data_table::load_unique_rows(
        &SURU_PASSIVE,
        passive_row_of,
        |earlier, value| earlier.frame == value.frame && earlier.key == value.key,
        KEY_CELL,
        "an earlier row has the same (frame, key_kind, key)",
    )
}

fn passive_row_of(row: &Row<'static>) -> Result<PassiveRow, String> {
    let frame = match row.cell(0) {
        "adverb" => PassiveFrame::Adverb,
        "ni" => PassiveFrame::Ni,
        "wo" => PassiveFrame::Wo,
        "to" => PassiveFrame::To,
        "symbol_to" => PassiveFrame::SymbolTo,
        _ => return Err(row.cell_error(0, "adverb·ni·wo·to·symbol_to")),
    };
    let key = match row.cell(1) {
        "surface" => PassiveKey::Surface(row.cell(KEY_CELL)),
        "class" => PassiveKey::Class(
            SemClass::from_name(row.cell(KEY_CELL))
                .ok_or_else(|| row.cell_error(KEY_CELL, "semantic class name"))?,
        ),
        "pos" => PassiveKey::Pos(
            PosClass::of_prefix(row.cell(KEY_CELL))
                .ok_or_else(|| row.cell_error(KEY_CELL, "part of speech name"))?,
        ),
        _ => return Err(row.cell_error(1, "surface·class·pos")),
    };
    if row.cell(STEM_CELL) == ABSTAIN_STEM {
        return Ok(PassiveRow { frame, key, passive: None });
    }
    let previous_text = Some(row.cell(4)).filter(|previous| !previous.is_empty());
    let passive = SuruPassive {
        previous_text,
        attach: flag(row, 5)?,
        drop_previous: flag(row, 6)?,
        honorific: flag(row, 7)?,
        ..SuruPassive::new(row.cell(STEM_CELL))
    };
    Ok(PassiveRow { frame, key, passive: Some(passive) })
}

fn flag(row: &Row<'static>, index: usize) -> Result<bool, String> {
    match row.cell(index) {
        "1" => Ok(true),
        "0" => Ok(false),
        _ => Err(row.cell_error(index, "0 or 1")),
    }
}

pub fn lookup(frame: PassiveFrame, token: &Token) -> Option<SuruPassive> {
    PASSIVE_ROWS
        .get()
        .iter()
        .find(|row| row.frame == frame && row.key.matches(token))
        .and_then(|row| row.passive)
}

pub fn check() -> Result<(), String> {
    PASSIVE_ROWS.check()
}
