use std::borrow::Cow;
use std::ops::Range;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QuoteFamily {
    pub ascii: char,
    pub open: char,
    pub close: char,
}

pub const QUOTE_FAMILIES: [QuoteFamily; 2] = [
    QuoteFamily { ascii: '"', open: '「', close: '」' },
    QuoteFamily { ascii: '\'', open: '『', close: '』' },
];

pub const ASCII_QUOTES: [char; 2] = [QUOTE_FAMILIES[0].ascii, QUOTE_FAMILIES[1].ascii];

pub const DIRECTIONAL_LEN: usize = QUOTE_FAMILIES[0].open.len_utf8();

impl QuoteFamily {
    pub fn of_ascii(mark: char) -> Option<Self> {
        QUOTE_FAMILIES.into_iter().find(|family| family.ascii == mark)
    }

    pub fn of_directional(mark: char) -> Option<Self> {
        QUOTE_FAMILIES.into_iter().find(|family| family.open == mark || family.close == mark)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceMark {
    pub mark: char,
    pub written_ascii: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct QuoteSites {
    offsets: Vec<usize>,
}

impl QuoteSites {
    pub fn new(mut offsets: Vec<usize>) -> Self {
        offsets.sort_unstable();
        Self { offsets }
    }

    fn written_ascii_at(&self, offset: usize) -> bool {
        self.offsets.binary_search(&offset).is_ok()
    }

    pub fn written<'a>(&self, analysis: &'a str, range: Range<usize>) -> Cow<'a, str> {
        let fragment = analysis.get(range.clone()).unwrap_or("");
        if self.offsets.is_empty() {
            return Cow::Borrowed(fragment);
        }
        let restored = |(at, character): (usize, char)| {
            QuoteFamily::of_directional(character)
                .filter(|_| self.written_ascii_at(range.start + at))
                .map_or(character, |family| family.ascii)
        };
        let written: String = fragment.char_indices().map(restored).collect();
        if written == fragment { Cow::Borrowed(fragment) } else { Cow::Owned(written) }
    }

    pub fn marks_of(&self, source: &str) -> Vec<SourceMark> {
        source
            .char_indices()
            .filter(|&(_, character)| QuoteFamily::of_directional(character).is_some())
            .map(|(at, mark)| SourceMark { mark, written_ascii: self.written_ascii_at(at) })
            .collect()
    }
}
