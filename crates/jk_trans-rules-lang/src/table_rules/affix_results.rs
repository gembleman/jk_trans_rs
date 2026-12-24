use super::{NO_TEXT, constructor, expect_args, parse_named, parse_optional_quoted, parse_quoted};
use crate::syntax::SyntaxError;
use crate::table_parse::{Piece, error_at};
use jk_trans_rules_ir::affix_data::{LoanRule, LoanRuleScope, SinoSuffix, SuffixShape};
use jk_trans_rules_ir::store::Store;

const SAME_AS_PLAIN: &str = "=";
const AS_NOUN: &str = "=";
const CODA_JAMO: [char; 7] = ['ㄱ', 'ㄴ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅅ', 'ㅇ'];

pub(super) fn parse_sino_suffix<'s>(store: Store<'s>, piece: Piece) -> Result<SinoSuffix<'s>, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text != "Suffix" {
        return Err(error_at(built.name, "unknown SinoSuffix (allowed: Suffix)"));
    }
    expect_args(&built, 3)?;
    let plain = parse_optional_quoted(store, built.args[0])?;
    let open_or_nieun = if built.args[1].text == SAME_AS_PLAIN {
        plain
    } else {
        Some(parse_quoted(store, built.args[1])?)
    };
    let shape = match built.args[2].text {
        NO_TEXT => SuffixShape::Forbidden,
        AS_NOUN => SuffixShape::AsNoun,
        _ => SuffixShape::Ending(parse_quoted(store, built.args[2])?),
    };
    Ok(SinoSuffix { plain, open_or_nieun, shape })
}

pub(super) fn parse_loan_rule<'s>(store: Store<'s>, piece: Piece) -> Result<LoanRule<'s>, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text != "Rule" {
        return Err(error_at(built.name, "unknown LoanRule (allowed: Rule)"));
    }
    expect_args(&built, 3)?;
    let scope = parse_named(built.args[0], &LoanRuleScope::ALL, LoanRuleScope::name, "scope")?;
    let coda = match built.args[1].text {
        NO_TEXT => None,
        jamo => {
            let mut chars = jamo.chars();
            match (chars.next(), chars.next()) {
                (Some(found), None) if CODA_JAMO.contains(&found) => Some(found),
                _ => return Err(error_at(built.args[1], "batchim is one of ㄱㄴㄹㅁㅂㅅㅇ or `-`")),
            }
        }
    };
    let text = parse_optional_quoted(store, built.args[2])?.unwrap_or_default();
    Ok(LoanRule { scope, coda, text })
}
