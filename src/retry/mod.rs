mod context;
mod diagnostics;
mod judge;
mod passes;
mod split;

use crate::Translation;

pub(super) use jk_trans_core::adopt_policy::{remaining_japanese, shown_japanese};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Residue {
    Plain,
    WithKanaGuess,
}

impl Residue {
    pub(super) fn of(self, translation: &Translation) -> usize {
        let remaining = remaining_japanese(translation);
        match self {
            Self::Plain => remaining,
            Self::WithKanaGuess => remaining + translation.reading.kana_guess_weight(),
        }
    }
}

