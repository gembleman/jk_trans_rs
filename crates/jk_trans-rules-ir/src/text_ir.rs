use crate::char_class::CharClass;
use crate::generate_ir::Origin;

#[derive(Clone, Copy, Debug)]
pub enum CharSetIR<'a> {
    Class(CharClass),
    Chars(&'a str),
    Except(&'a CharSetIR<'a>, &'a CharSetIR<'a>),
}

impl CharSetIR<'_> {
    pub fn contains(&self, character: char) -> bool {
        match self {
            CharSetIR::Class(class) => class.contains(character),
            CharSetIR::Chars(chars) => chars.contains(character),
            CharSetIR::Except(kept, removed) => kept.contains(character) && !removed.contains(character),
        }
    }

    pub fn members(&self) -> Option<Vec<char>> {
        match self {
            CharSetIR::Class(_) => None,
            CharSetIR::Chars(chars) => Some(chars.chars().collect()),
            CharSetIR::Except(kept, removed) => {
                let kept = kept.members()?;
                Some(kept.into_iter().filter(|character| !removed.contains(*character)).collect())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepeatIR {
    pub min: u8,
    pub max: Option<u8>,
}

impl RepeatIR {
    pub const ONCE: RepeatIR = RepeatIR { min: 1, max: Some(1) };
    pub const OPTIONAL: RepeatIR = RepeatIR { min: 0, max: Some(1) };

    pub fn fixed(self) -> Option<usize> {
        (self.max == Some(self.min)).then_some(self.min as usize)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum AtomKindIR<'a> {
    Text(&'a str),
    Set(CharSetIR<'a>),
    Call(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct AtomIR<'a> {
    pub kind: AtomKindIR<'a>,
    pub repeat: RepeatIR,
}

impl AtomIR<'_> {
    pub fn fixed_chars(&self) -> Option<usize> {
        match self.kind {
            AtomKindIR::Text(text) => Some(text.chars().count()),
            AtomKindIR::Set(_) => self.repeat.fixed(),
            AtomKindIR::Call(_) => None,
        }
    }

    pub fn first_chars(&self) -> Option<Vec<char>> {
        if self.repeat.min == 0 {
            return None;
        }
        match self.kind {
            AtomKindIR::Text(text) => text.chars().next().map(|first| vec![first]),
            AtomKindIR::Set(set) => set.members(),
            AtomKindIR::Call(_) => None,
        }
    }

    pub fn call_table(&self) -> Option<usize> {
        match self.kind {
            AtomKindIR::Call(table) => Some(table),
            AtomKindIR::Text(_) | AtomKindIR::Set(_) => None,
        }
    }

    pub fn is_optional(&self) -> bool {
        self.repeat.min == 0
    }
}

pub fn fixed_chars(atoms: &[AtomIR]) -> Option<usize> {
    atoms.iter().map(AtomIR::fixed_chars).sum()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowIR {
    pub min: u8,
    pub max: u8,
}

impl WindowIR {
    pub const EXACT: WindowIR = WindowIR { min: 0, max: 0 };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ahead,
    Behind(WindowIR),
}

#[derive(Clone, Copy, Debug)]
pub struct CondIR<'a> {
    pub name: &'a str,
    pub alts: &'a [&'a [LookIR<'a>]],
}

#[derive(Clone, Copy, Debug)]
pub enum LookIR<'a> {
    Peek { negated: bool, direction: Direction, atoms: &'a [AtomIR<'a>] },
    Cond { negated: bool, cond: &'a CondIR<'a> },
}

#[derive(Clone, Copy, Debug)]
pub enum ElementIR<'a> {
    Take(AtomIR<'a>),
    Look(LookIR<'a>),
}

#[derive(Clone, Copy, Debug)]
pub enum ResultPartIR<'a> {
    Text(&'a str),
    Call(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct RowIR<'a> {
    pub id: &'a str,
    pub origin: Origin<'a>,
    pub elements: &'a [ElementIR<'a>],
    pub result: &'a [ResultPartIR<'a>],
}

impl RowIR<'_> {
    pub fn first_chars(&self) -> Option<Vec<char>> {
        self.elements
            .iter()
            .find_map(|element| match element {
                ElementIR::Take(atom) => Some(atom.first_chars()),
                ElementIR::Look(_) => None,
            })
            .flatten()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum TableRoleIR<'a> {
    Top { log_kind: &'a str, gate: &'a [&'a str] },
    Part,
}

#[derive(Clone, Copy, Debug)]
pub struct TextTableIR<'a> {
    pub id: &'a str,
    pub origin: Origin<'a>,
    pub role: TableRoleIR<'a>,
    pub rows: &'a [RowIR<'a>],
}

pub mod fixed {
    pub use super::*;

    pub type CharSetIR = super::CharSetIR<'static>;
    pub type AtomKindIR = super::AtomKindIR<'static>;
    pub type AtomIR = super::AtomIR<'static>;
    pub type LookIR = super::LookIR<'static>;
    pub type ElementIR = super::ElementIR<'static>;
    pub type RowIR = super::RowIR<'static>;
    pub type TextTableIR = super::TextTableIR<'static>;
}
