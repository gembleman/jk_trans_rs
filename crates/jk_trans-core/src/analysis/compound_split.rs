use std::ops::Range;

use super::{is_kana, is_kanji};
use crate::token::pos;
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};

const MIN_SPLIT_CHARS: usize = 2;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Script {
    Kanji,
    Kana,
    Other,
}

impl Script {
    fn of(character: char) -> Self {
        if is_kanji(character) {
            Self::Kanji
        } else if is_kana(character) {
            Self::Kana
        } else {
            Self::Other
        }
    }

    fn is_script_change(self, next: Self) -> bool {
        self != next && self != Self::Other && next != Self::Other
    }
}

fn script_change_offsets(surface: &str) -> Vec<usize> {
    if surface.chars().count() < MIN_SPLIT_CHARS {
        return Vec::new();
    }
    let mut offsets = Vec::new();
    let mut previous: Option<Script> = None;
    for (offset, character) in surface.char_indices() {
        let script = Script::of(character);
        if previous.is_some_and(|before| before.is_script_change(script)) {
            offsets.push(offset);
        }
        previous = Some(script);
    }
    offsets
}

fn is_splittable_class(item: &NormalizedToken) -> bool {
    item.token.is(pos::NOUN_COMMON) || item.token.is(pos::VERB_GENERAL)
}

fn within(inner: &Range<usize>, outer: &(usize, usize)) -> bool {
    outer.0 <= inner.start && inner.end <= outer.1
}

fn lone_splittable_token<'a>(
    document: &'a NormalizedDocument,
    node_source: &(usize, usize),
) -> Option<&'a NormalizedToken> {
    let mut found = None;
    for item in &document.tokens {
        if !within(&item.source_range, node_source) || !is_splittable_class(item) {
            continue;
        }
        let surface = document.source_slice(item.source_range.clone())?;
        if script_change_offsets(surface).is_empty() {
            continue;
        }
        if found.replace(item).is_some() {
            return None;
        }
    }
    found
}

pub struct SplitCandidate {
    pub position: usize,
    pub source_range: Range<usize>,
}

pub fn is_lone_kana(surface: &str) -> bool {
    let mut characters = surface.chars();
    matches!((characters.next(), characters.next()), (Some(first), None) if is_kana(first))
}

pub fn unknown_compound_candidates(
    document: &NormalizedDocument,
    node_sources: &[(usize, usize)],
) -> Vec<SplitCandidate> {
    let mut candidates: Vec<SplitCandidate> = Vec::new();
    for node_source in node_sources {
        let Some(item) = lone_splittable_token(document, node_source) else {
            continue;
        };
        let Some(surface) = document.source_slice(item.source_range.clone()) else {
            continue;
        };
        for offset in script_change_offsets(surface) {
            let position = item.source_range.start + offset;
            if candidates.iter().any(|known| known.position == position) {
                continue;
            }
            candidates.push(SplitCandidate {
                position,
                source_range: item.source_range.clone(),
            });
        }
    }
    candidates
}
