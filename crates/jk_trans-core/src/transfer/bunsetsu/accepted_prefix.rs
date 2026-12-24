use super::Spelling;
use crate::dictionary::{DictSide, RowHandle};
use crate::transfer::normalize::NormalizedSpan;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcceptedPrefix {
    pub row: RowHandle,
    pub len: u8,
    pub spelling: Spelling,
    pub word_entry: bool,
}

const MEASURED_CARRIER_BYTES: usize = 36;

const _: () =
    assert!(std::mem::size_of::<AcceptedPrefix>() == MEASURED_CARRIER_BYTES);

impl AcceptedPrefix {
    pub fn accepted(
        row: Option<RowHandle>,
        tokens: usize,
        spelling: Spelling,
        word_entry: bool,
    ) -> Option<Self> {
        let len = u8::try_from(tokens).ok()?;
        Some(Self { row: row?, len, spelling, word_entry })
    }

    pub fn survives(&self, born_at: usize, content: &NormalizedSpan) -> bool {
        content.start == born_at && content.end >= born_at + usize::from(self.len)
    }

    pub fn is_gap_row_over(&self, content: &NormalizedSpan) -> bool {
        self.row.side() == DictSide::Gap
            && content.end.saturating_sub(content.start) == usize::from(self.len)
    }

    pub fn replaces_realisation_lookup(&self) -> bool {
        self.row.side() == DictSide::Main && self.word_entry && self.spelling == Spelling::Written
    }
}
