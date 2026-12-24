use super::{option_text, text};
use jk_trans_rules_ir::affix_data::{LoanRule, SinoSuffix, SuffixShape};

const DATA: &str = "jk_trans_rules_ir::affix_data";

fn shape(found: &SuffixShape) -> String {
    match found {
        SuffixShape::Forbidden => format!("{DATA}::SuffixShape::Forbidden"),
        SuffixShape::AsNoun => format!("{DATA}::SuffixShape::AsNoun"),
        SuffixShape::Ending(found) => format!("{DATA}::SuffixShape::Ending({})", text(found)),
    }
}

pub(super) fn sino_suffix(found: &SinoSuffix) -> String {
    format!(
        "{DATA}::SinoSuffix {{ plain: {}, open_or_nieun: {}, shape: {} }}",
        option_text(found.plain),
        option_text(found.open_or_nieun),
        shape(&found.shape)
    )
}

pub(super) fn loan_rule(found: &LoanRule) -> String {
    let coda = match found.coda {
        Some(jamo) => format!("Some({jamo:?})"),
        None => "None".to_string(),
    };
    format!("{DATA}::LoanRule {{ scope: {DATA}::LoanRuleScope::{}, coda: {coda}, text: {} }}", found.scope.name(), text(found.text))
}
