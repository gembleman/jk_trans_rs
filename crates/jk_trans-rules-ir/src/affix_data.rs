named_enum! {
    LoanRuleScope {
        Gloss, GlossAny, GlossOnly, Plain
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SuffixShape<'a> {
    Forbidden,
    AsNoun,
    Ending(&'a str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SinoSuffix<'a> {
    pub plain: Option<&'a str>,
    pub open_or_nieun: Option<&'a str>,
    pub shape: SuffixShape<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoanRule<'a> {
    pub scope: LoanRuleScope,
    pub coda: Option<char>,
    pub text: &'a str,
}
