use std::ops::Range;

pub(crate) struct CharView<'t> {
    text: &'t str,
    chars: Vec<(usize, char)>,
}

impl<'t> CharView<'t> {
    pub(crate) fn new(text: &'t str) -> Self {
        let mut chars = Vec::with_capacity(text.chars().count());
        chars.extend(text.char_indices());
        Self { text, chars }
    }

    pub(crate) fn len(&self) -> usize {
        self.chars.len()
    }

    pub(crate) fn byte_at(&self, index: usize) -> usize {
        self.chars.get(index).map_or(self.text.len(), |&(byte, _)| byte)
    }

    pub(crate) fn char_at(&self, index: usize) -> Option<char> {
        self.chars.get(index).map(|&(_, character)| character)
    }

    pub(crate) fn expect_char_at(&self, index: usize) -> char {
        self.chars[index].1
    }

    pub(crate) fn chars_in(&self, range: Range<usize>) -> impl Iterator<Item = char> + '_ {
        self.chars[range].iter().map(|&(_, character)| character)
    }

    pub(crate) fn chars_from(&self, from: usize) -> impl Iterator<Item = char> + '_ {
        self.chars_in(from..self.len())
    }

    pub(crate) fn slice(&self, from: usize, to: usize) -> &'t str {
        &self.text[self.byte_at(from)..self.byte_at(to)]
    }

    pub(crate) fn run_start(&self, from: usize, accepts: impl Fn(char) -> bool) -> usize {
        let mut start = from;
        while start > 0 && accepts(self.chars[start - 1].1) {
            start -= 1;
        }
        start
    }

    pub(crate) fn run_end(&self, from: usize, accepts: impl Fn(char) -> bool) -> usize {
        let mut end = from;
        while end < self.chars.len() && accepts(self.chars[end].1) {
            end += 1;
        }
        end
    }
}
