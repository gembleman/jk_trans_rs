use crate::Token;
use crate::data_table::{self, DataTable, Row};
use crate::semantic_class::{self, SemClass};
use crate::table_schema::{COMPOUND_MOTION, DEFAULT_SURFACE};

#[derive(Clone, Copy, PartialEq, Eq)]
enum MotionKey {
    Lemma(&'static str),
    Class(SemClass),
}

impl MotionKey {
    fn matches(self, head: &Token) -> bool {
        match self {
            Self::Lemma(lemma) => head.lemma_before_choice() == lemma,
            Self::Class(class) => semantic_class::has_text(head.lemma.text(), class),
        }
    }
}

struct MotionRow {
    aux: &'static str,
    key: MotionKey,
    surface: &'static str,
    korean: &'static str,
}

const KEY_CELL: usize = 2;

static MOTION_ROWS: DataTable<Vec<MotionRow>> = DataTable::new(load_motion_rows);

fn load_motion_rows() -> Result<Vec<MotionRow>, String> {
    data_table::load_unique_rows(
        &COMPOUND_MOTION,
        motion_row_of,
        |earlier, value| {
            earlier.aux == value.aux && earlier.key == value.key && earlier.surface == value.surface
        },
        KEY_CELL,
        "an earlier row has the same (aux, key_kind, key, surface)",
    )
}

fn motion_row_of(row: &Row<'static>) -> Result<MotionRow, String> {
    let key = match row.cell(1) {
        "lemma" => MotionKey::Lemma(row.cell(2)),
        "class" => MotionKey::Class(
            SemClass::from_name(row.cell(2)).ok_or_else(|| row.cell_error(2, "semantic class name"))?,
        ),
        _ => return Err(row.cell_error(1, "lemma·class")),
    };
    Ok(MotionRow { aux: row.cell(0), key, surface: row.cell(3), korean: row.cell(4) })
}

pub fn korean(aux: &str, head: &Token) -> Option<&'static str> {
    MOTION_ROWS
        .get()
        .iter()
        .find(|row| {
            row.aux == aux
                && row.key.matches(head)
                && (row.surface == DEFAULT_SURFACE || head.surface.as_ref() == row.surface)
        })
        .map(|row| row.korean)
}

pub fn check() -> Result<(), String> {
    MOTION_ROWS.check()
}
