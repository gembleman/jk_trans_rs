use std::borrow::Cow;

use jk_trans_rules_ir::generate_schema::EnumValue;

use super::ir::Frame;

#[derive(Clone)]
pub enum Arg<'f, 's> {
    Enum(EnumValue),
    Frames(&'f [Frame]),
    Bool(bool),
    Text(Cow<'s, str>),
}

pub trait EntryIn<'f, 's> {
    const TABLE: usize;
    type Args: AsRef<[Arg<'f, 's>]>;

    fn args(self) -> Self::Args;
}

pub trait PredicateEntry<'f, 's>: EntryIn<'f, 's> {}

pub trait EndingEntry<'f, 's>: EntryIn<'f, 's> {}
