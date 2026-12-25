pub use crate::key_mode::KeyMode;
pub use crate::rewrite_syntax::token_cond::TextKey;

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum KeySourceIR {
    SurfaceRun,
    Token(TextKey),
    FirstToken(TextKey),
    FactsLemma,
    Text(KeyMode),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct KeyBucketIR<'a> {
    pub key: &'a str,
    pub start: u32,
    pub len: u32,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct SecondIndexIR<'a> {
    pub key: TextKey,
    pub buckets: &'a [KeyBucketIR<'a>],
    pub rows: &'a [u16],
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct RowIndexIR<'a> {
    pub column: u8,
    pub source: KeySourceIR,
    pub buckets: &'a [KeyBucketIR<'a>],
    pub rows: &'a [u16],
    pub always: &'a [u16],
    pub second: Option<SecondIndexIR<'a>>,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct TableIndexIR<'a> {
    pub rows: Option<RowIndexIR<'a>>,
    pub unique: &'a [(&'a str, u16)],
}

pub mod fixed {
    pub use super::*;

    pub type KeyBucketIR = super::KeyBucketIR<'static>;
    pub type SecondIndexIR = super::SecondIndexIR<'static>;
    pub type RowIndexIR = super::RowIndexIR<'static>;
    pub type TableIndexIR = super::TableIndexIR<'static>;
}
