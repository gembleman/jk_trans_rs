use crate::data_table::{self, DataTable};
use crate::fast_hash::HashSet;
use crate::table_schema::KATAKANA_FRAGMENTS;
use crate::token::Token;

const PIECE_COLUMN: usize = 0;
const POS_COLUMN: usize = 1;

pub struct KatakanaFragments {
    pieces: HashSet<(&'static str, &'static str)>,
    surfaces: HashSet<&'static str>,
}

fn load_table() -> Result<KatakanaFragments, String> {
    let rows = data_table::load_rows(&KATAKANA_FRAGMENTS)?;
    let pieces = rows.iter().map(|row| (row.cell(PIECE_COLUMN), row.cell(POS_COLUMN))).collect();
    let surfaces = rows.iter().map(|row| row.cell(PIECE_COLUMN)).collect();
    Ok(KatakanaFragments { pieces, surfaces })
}

pub static TABLE: DataTable<KatakanaFragments> = DataTable::new(load_table);

pub fn is_fragment(token: &Token) -> bool {
    TABLE.get().pieces.contains(&(token.surface.as_ref(), token.pos.as_str()))
}

pub fn is_fragment_surface(token: &Token) -> bool {
    TABLE.get().surfaces.contains(token.surface.as_ref())
}
