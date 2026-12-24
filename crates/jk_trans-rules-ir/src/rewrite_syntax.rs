pub mod band_order;
pub use band_order::Stage;
pub const SCAN_ANCHOR: &str = "*";

pub const MAX_SLOTS: usize = 12;

pub mod token_cond;
#[allow(unused_imports)]
pub use token_cond::{Cond, Key, Kind, LemmaPat, LemmaTest, Pat, PatMode, alts_see_vacant, conds_see_vacant};

#[derive(Debug)]
pub struct Side<'a> {
    pub sees_vacant: bool,
    pub alts: Vec<Vec<Cond<'a>>>,
}

impl<'a> Side<'a> {
    pub fn new(alts: Vec<Vec<Cond<'a>>>) -> Self {
        Self { sees_vacant: alts_see_vacant(&alts), alts }
    }
}

pub use crate::rewrite_ir::QuantIR as Quant;

pub const MAX_LAZY: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TreeRelation {
    Head,
    Dep,
}

#[derive(Debug)]
pub struct TreeColumn<'a> {
    pub relation: TreeRelation,
    pub reject: bool,
    pub repeat: bool,
    pub items: Vec<Slot<'a>>,
    pub next: Option<Box<TreeColumn<'a>>>,
}

#[derive(Debug, Default)]
pub struct CtxSpec<'a> {
    pub left: Vec<Slot<'a>>,
    pub right: Vec<Slot<'a>>,
    pub not: Vec<(crate::rewrite_ir::Side, Vec<Slot<'a>>)>,
    pub also: Vec<(crate::rewrite_ir::Side, Vec<Slot<'a>>)>,
    pub tree: Vec<TreeColumn<'a>>,
    pub lazy: bool,
}

#[derive(Clone, Debug)]
pub struct Slot<'a> {
    pub quant: Quant,
    pub sees_vacant: bool,
    pub alts: Vec<Vec<Cond<'a>>>,
}

impl<'a> Slot<'a> {
    pub fn new(quant: Quant, alts: Vec<Vec<Cond<'a>>>) -> Self {
        Self { quant, sees_vacant: alts_see_vacant(&alts), alts }
    }
}

pub use crate::rewrite_ir::TextKey as Col;

pub use token_cond::Filter;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Slot(i32),
    Left(u8),
    Right(u8),
}

#[derive(Debug)]
pub struct TextSpec<'a> {
    pub parts: Vec<TextPart>,
    pub trim: &'a str,
    pub strip: &'a str,
    pub alts: Vec<Vec<Cond<'a>>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextPart {
    Slots(usize, usize),
    Left(usize),
    Right(usize),
}

pub use crate::rewrite_ir::MarkKind as Mark;

#[derive(Debug)]
pub struct OrderSpec {
    pub from: usize,
    pub to: usize,
    pub perm: Vec<usize>,
}

pub mod fixed {
    pub use super::*;

    pub type Cond = super::Cond<'static>;
    pub type Kind = super::Kind<'static>;
    pub type Pat = super::Pat<'static>;
    pub type LemmaPat = super::LemmaPat<'static>;
    pub type Side = super::Side<'static>;
    pub type CtxSpec = super::CtxSpec<'static>;
    pub type TreeColumn = super::TreeColumn<'static>;
    pub type Slot = super::Slot<'static>;
    pub type TextSpec = super::TextSpec<'static>;
}

pub const CTX_PREFIX: &str = "seq:";
pub const CTX_SEP: &str = " / ";
