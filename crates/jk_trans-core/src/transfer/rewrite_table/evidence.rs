use super::*;

pub struct RuleHit {
    pub index: usize,
    pub row: usize,
    pub slot: usize,
    pub band: usize,
    pub span: u32,
}

pub fn lexical_rule_ids() -> Vec<&'static str> {
    rule_rows("lexical")
}

pub fn elongation_marks(tokens: &[NormalizedToken]) -> Vec<bool> {
    super::super::token_repair::elongation_marks(tokens)
}

pub fn lexical_hits(tokens: &[NormalizedToken], dictionary: &Dictionary) -> Vec<RuleHit> {
    let line = LexicalLine::new(tokens, dictionary);
    let rows = &table().rows;
    collect_hits(&line)
        .iter()
        .map(|hit| RuleHit {
            index: hit.index as usize,
            row: usize::from(hit.row),
            slot: usize::from(hit.slot),
            band: rows[usize::from(hit.row)].band,
            span: hit.span,
        })
        .collect()
}
