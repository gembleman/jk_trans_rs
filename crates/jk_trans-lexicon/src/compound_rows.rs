use crate::lexicon_data::COMPOUND_ROWS;
use jk_trans_rules_ir::lexicon_rules::CompoundRow;
use jk_trans_text::tsv_rows::{row_error, split_token};

pub use jk_trans_rules_ir::lexicon_rules::CompoundKind as Kind;

const RULES_FILE: &str = "data/rules/lexicon/compound.rules";

#[derive(Debug)]
pub struct Row {
    pub head_spec: String,
    pub tail_spec: String,
    pub lemma: String,
    pub reading: String,
    pub kind: Kind,
    pub form: String,
    pub bonus: i64,
    pub goshu: String,
}

fn convert(
    number: usize,
    row: &CompoundRow<'_>,
    expand_head: &impl Fn(&str) -> String,
) -> Result<Row, String> {
    let fail = |message: String| row_error(RULES_FILE, number, &message);
    let head_spec = expand_head(row.head);
    if head_spec.split('+').any(|token| {
        let (surfaces, _) = split_token(token);
        surfaces.split('|').any(str::is_empty)
    }) {
        return Err(fail(format!("the preceding token column has an empty surface ({head_spec:?})")));
    }
    let tail_parts: Vec<&str> = row.tail.split(':').collect();
    if tail_parts.len() != 3 || tail_parts[2].split('|').any(str::is_empty) {
        return Err(fail(format!(
            "the following token must have the form allowed-pos:allowed-headwords:surface ({:?})",
            row.tail
        )));
    }
    let word = &row.word;
    Ok(Row {
        head_spec,
        tail_spec: row.tail.to_owned(),
        lemma: word.lemma.to_owned(),
        reading: word.reading.to_owned(),
        kind: word.kind,
        form: word.form.to_owned(),
        bonus: word.bonus,
        goshu: word.goshu.to_owned(),
    })
}

pub fn build(
    rows: &[CompoundRow<'_>],
    expand_head: impl Fn(&str) -> String,
) -> Result<Vec<Row>, String> {
    rows.iter()
        .enumerate()
        .map(|(index, row)| convert(index + 1, row, &expand_head))
        .collect()
}

pub fn rows() -> Result<Vec<Row>, String> {
    build(COMPOUND_ROWS, str::to_owned)
}
