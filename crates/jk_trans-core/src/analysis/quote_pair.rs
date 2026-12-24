use std::borrow::Cow;

use crate::quote_mark::{ASCII_QUOTES, DIRECTIONAL_LEN, QuoteFamily};
use crate::rewrite::{QUOTE_PAIR_KIND, RewriteLog};
use crate::transfer::surface_marks::{is_closing_bracket_punct, is_opening_punctuation};

const ATTRIBUTE_ASSIGNMENT: char = '=';

#[derive(Clone, Copy)]
enum OpenMark {
    Bracket,
    Quote { family: QuoteFamily, at: usize },
}

impl OpenMark {
    fn is_family(self, wanted: QuoteFamily) -> bool {
        matches!(self, Self::Quote { family, .. } if family == wanted)
    }
}

struct Neighbours {
    before: Option<char>,
    after: Option<char>,
}

impl Neighbours {
    fn of(text: &str, at: usize, mark: char) -> Self {
        Self {
            before: text[..at].chars().next_back(),
            after: text[at + mark.len_utf8()..].chars().next(),
        }
    }

    fn is_doubled(&self, mark: char) -> bool {
        self.before == Some(mark) || self.after == Some(mark)
    }

    fn is_word_internal(&self) -> bool {
        self.before.is_some_and(|c| c.is_ascii_alphanumeric())
            && self.after.is_some_and(|c| c.is_ascii_alphanumeric())
    }

    fn can_close(&self) -> bool {
        self.before.is_some_and(|c| !c.is_whitespace())
    }

    fn can_open(&self) -> bool {
        self.after.is_some_and(|c| !c.is_whitespace())
            && !self.before.is_some_and(|c| c.is_ascii_alphanumeric() || c == ATTRIBUTE_ASSIGNMENT)
    }
}

#[derive(Default)]
struct QuotePairs {
    open: Vec<OpenMark>,
    pairs: Vec<(usize, usize)>,
}

impl QuotePairs {
    fn of(text: &str) -> Vec<(usize, usize)> {
        let mut state = Self::default();
        for (at, character) in text.char_indices() {
            state.visit(text, at, character);
        }
        state.pairs
    }

    fn close_bracket(&mut self) {
        if let Some(at) = self.open.iter().rposition(|mark| matches!(mark, OpenMark::Bracket)) {
            self.open.truncate(at);
        }
    }

    fn close_quote(&mut self, stack_at: usize, closer: usize) {
        let Some(OpenMark::Quote { at: opener, .. }) = self.open.get(stack_at).copied() else {
            return;
        };
        let crossing = stack_at + 1 != self.open.len();
        self.open.truncate(stack_at);
        if !crossing && opener + 1 != closer {
            self.pairs.push((opener, closer));
        }
    }

    fn visit(&mut self, text: &str, at: usize, character: char) {
        let mut buffer = [0u8; 4];
        let surface: &str = character.encode_utf8(&mut buffer);
        if is_opening_punctuation(surface) {
            self.open.push(OpenMark::Bracket);
        } else if is_closing_bracket_punct(surface) {
            self.close_bracket();
        } else if let Some(family) = QuoteFamily::of_ascii(character) {
            let neighbours = Neighbours::of(text, at, character);
            if neighbours.is_word_internal() || neighbours.is_doubled(character) {
                return;
            }
            match self.open.iter().rposition(|mark| mark.is_family(family)) {
                Some(stack_at) if neighbours.can_close() => self.close_quote(stack_at, at),
                Some(_) => {}
                None if neighbours.can_open() => {
                    self.open.push(OpenMark::Quote { family, at });
                }
                None => {}
            }
        }
    }
}

pub fn quote_edges(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.match_indices(ASCII_QUOTES).flat_map(|(start, mark)| [start, start + mark.len()])
}

fn directional_marks(text: &str, pairs: &[(usize, usize)]) -> Vec<(usize, char)> {
    let mut marks: Vec<(usize, char)> = pairs
        .iter()
        .flat_map(|&(opener, closer)| {
            let family = text[opener..].chars().next().and_then(QuoteFamily::of_ascii);
            family.into_iter().flat_map(move |family| [(opener, family.open), (closer, family.close)])
        })
        .collect();
    marks.sort_unstable();
    marks
}

pub fn pair_ascii_quotes<'a>(text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    if !text.contains(ASCII_QUOTES) {
        return text;
    }
    let pairs = QuotePairs::of(&text);
    if pairs.is_empty() {
        return text;
    }
    let marks = directional_marks(&text, &pairs);
    let mut paired = String::with_capacity(text.len() + marks.len() * (DIRECTIONAL_LEN - 1));
    let mut copied = 0;
    for &(at, directional) in &marks {
        paired.push_str(&text[copied..at]);
        paired.push(directional);
        copied = at + 1;
    }
    paired.push_str(&text[copied..]);
    for &(at, _) in marks.iter().rev() {
        log.record(QUOTE_PAIR_KIND, at, at + 1, DIRECTIONAL_LEN);
    }
    let paired_at = |at: usize| at + (DIRECTIONAL_LEN - 1) * marks.partition_point(|&(mark_at, _)| mark_at < at);
    for (opener, closer) in pairs {
        log.track_quote_pair(paired_at(opener), paired_at(closer));
    }
    Cow::Owned(paired)
}
