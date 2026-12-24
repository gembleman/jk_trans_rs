use crate::conjugate::{PredKind, Stem};
use crate::data_table::{self, DataTable, Row};
use crate::table_schema::LEXICAL_NEGATION;
use crate::transfer::grammar::predicate_chain::stem::mark_lexical_negation;

const PARTICLE_SLOT: &str = "{particle}";
const SLOT_BRACES: [char; 2] = ['{', '}'];
const LEMMA_CELL: usize = 0;
const INPUT_KIND_CELL: usize = 1;
const KO_STEM_CELL: usize = 2;
const OUTPUT_KIND_CELL: usize = 3;

struct LexicalNegation {
    lemma: &'static str,
    input_kind: PredKind,
    ko_stem: &'static str,
    output_kind: PredKind,
}

static ROWS: DataTable<Vec<LexicalNegation>> = DataTable::new(load_rows);

fn load_rows() -> Result<Vec<LexicalNegation>, String> {
    data_table::load_unique_rows(
        &LEXICAL_NEGATION,
        row_of,
        |earlier, value| earlier.lemma == value.lemma && earlier.input_kind == value.input_kind,
        LEMMA_CELL,
        "an earlier row has the same lemma and input_kind",
    )
}

fn kind_of(row: &Row<'static>, cell: usize) -> Result<PredKind, String> {
    row.cell(cell)
        .parse::<PredKind>()
        .map_err(|_| row.cell_error(cell, "PredKind name (Action·Descriptive·Existence·Copula)"))
}

fn ko_stem_of(row: &Row<'static>) -> Result<&'static str, String> {
    let ko_stem = row.cell(KO_STEM_CELL);
    if ko_stem.replace(PARTICLE_SLOT, "").contains(SLOT_BRACES) {
        let reason = format!("only {PARTICLE_SLOT} is used as a brace slot");
        return Err(row.cell_error(KO_STEM_CELL, &reason));
    }
    Ok(ko_stem)
}

fn row_of(row: &Row<'static>) -> Result<LexicalNegation, String> {
    Ok(LexicalNegation {
        lemma: row.cell(LEMMA_CELL),
        input_kind: kind_of(row, INPUT_KIND_CELL)?,
        ko_stem: ko_stem_of(row)?,
        output_kind: kind_of(row, OUTPUT_KIND_CELL)?,
    })
}

fn row_of_kind(
    stem: &Stem,
    lemma_matches: impl Fn(&LexicalNegation) -> bool,
) -> Option<&'static LexicalNegation> {
    ROWS.get().iter().find(|row| row.input_kind == stem.kind && lemma_matches(row))
}

#[track_caller]
pub fn negated_stem(stem: &Stem, particle: Option<&str>) -> Option<Stem> {
    if stem.is_lexical_negated() {
        return None;
    }
    let row = row_of_kind(stem, |row| stem.has_compound_source_lemma(row.lemma))
        .or_else(|| row_of_kind(stem, |row| stem.has_source_lemma(&[row.lemma])))?;
    let text = row.ko_stem.replace(PARTICLE_SLOT, particle.unwrap_or_default());
    let negated = mark_lexical_negation(Stem::new(text, row.output_kind));
    Some(negated.lexical_negated(row.lemma))
}

pub fn check() -> Result<(), String> {
    ROWS.check()
}
