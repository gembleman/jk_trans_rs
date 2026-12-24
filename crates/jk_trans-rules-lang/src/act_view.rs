use crate::act_ast::{FormCut, TextSpan};
use jk_trans_rules_ir::value_text::{Chunk, QUOTE, QuoteError, ValueFault, chunks, content_chars};
use std::ops::Range;

const COMMA: char = ',';
pub(crate) const DOLLAR: char = '$';
pub(crate) const WORD_GAP: char = ' ';
pub(crate) const OPEN_PAREN: char = '(';
pub(crate) const CLOSE_PAREN: char = ')';
const FORM_QUESTION: char = '?';
pub(crate) const FORM_COLON: char = ':';

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CharKind {
    Syntax,
    Literal,
}

pub(crate) struct ViewMap {
    text: String,
    literal: Vec<bool>,
    origin: Vec<u32>,
    reach: Vec<u32>,
}

impl ViewMap {
    pub(crate) fn builder() -> Self {
        ViewMap { text: String::new(), literal: Vec::new(), origin: Vec::new(), reach: Vec::new() }
    }

    pub(crate) fn push(&mut self, c: char, raw: Range<usize>, kind: CharKind) {
        self.text.push(c);
        let len = c.len_utf8();
        for step in 0..len {
            self.literal.push(kind == CharKind::Literal);
            self.origin.push((raw.start + step) as u32);
            let reach = if step + 1 == len { raw.end } else { raw.start + step + 1 };
            self.reach.push(reach as u32);
        }
    }

    pub(crate) fn finish(mut self, raw_end: usize) -> Self {
        self.origin.push(raw_end as u32);
        self
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    fn literal(&self) -> &[bool] {
        &self.literal
    }

    pub(crate) fn whole(&self) -> TextSpan {
        TextSpan::of(0, self.text.len())
    }

    pub(crate) fn run(&self, span: TextSpan) -> Run<'_> {
        Run::whole(self).sub(span.range())
    }

    pub(crate) fn raw_range(&self, span: TextSpan) -> TextSpan {
        let (from, len) = (span.start as usize, span.len());
        let start = self.origin[from];
        if len == 0 {
            return TextSpan { start, end: start };
        }
        let last = from + len - 1;
        let opens = self.literal[from] && (from == 0 || !self.literal[from - 1]);
        let closes =
            self.literal[last] && (last + 1 == self.text.len() || !self.literal[last + 1]);
        TextSpan { start: start - u32::from(opens), end: self.reach[last] + u32::from(closes) }
    }
}

pub(crate) struct Lexed {
    pub(crate) view: ViewMap,
    pub(crate) unclosed: Option<usize>,
    pub(crate) empty_pair: Option<usize>,
    pub(crate) bad_escape: Option<QuoteError>,
}

pub(crate) fn lex(trimmed: &str, base: usize) -> Lexed {
    let mut view = ViewMap::builder();
    let mut last: Option<char> = None;
    let mut gap: Option<usize> = None;
    let mut unclosed: Option<usize> = None;
    let mut empty_pair: Option<usize> = None;
    let mut bad_escape: Option<QuoteError> = None;
    for (index, chunk) in chunks(trimmed) {
        match chunk {
            Chunk::Quoted { len, closed } => {
                if let Some(from) = gap.take()
                    && !matches!(last, Some(COMMA | OPEN_PAREN))
                {
                    view.push(WORD_GAP, base + from..base + from + 1, CharKind::Syntax);
                    last = Some(WORD_GAP);
                }
                if !closed {
                    unclosed = Some(base + index);
                } else if len == 2 * QUOTE.len_utf8() {
                    empty_pair.get_or_insert(base + index);
                }
                let from = index + QUOTE.len_utf8();
                let to = index + len - if closed { QUOTE.len_utf8() } else { 0 };
                for read in content_chars(&trimmed[from..to]) {
                    match read {
                        Ok((raw, c)) => {
                            let raw = base + from + raw.start..base + from + raw.end;
                            view.push(c, raw, CharKind::Literal);
                            last = Some(QUOTE);
                        }
                        Err(error) => {
                            bad_escape.get_or_insert(error.shifted(base + from));
                        }
                    }
                }
            }
            Chunk::Bare(c) if c.is_whitespace() => {
                gap.get_or_insert(index);
            }
            Chunk::Bare(c) => {
                if let Some(from) = gap.take()
                    && !(matches!(last, Some(COMMA | OPEN_PAREN)) || c == COMMA || c == CLOSE_PAREN)
                {
                    view.push(WORD_GAP, base + from..base + from + 1, CharKind::Syntax);
                }
                view.push(c, base + index..base + index + c.len_utf8(), CharKind::Syntax);
                last = Some(c);
            }
        }
    }
    Lexed { view: view.finish(base + trimmed.len()), unclosed, empty_pair, bad_escape }
}

#[derive(Clone, Copy)]
pub(crate) struct Run<'v> {
    pub(crate) text: &'v str,
    literal: &'v [bool],
    pub(crate) base: usize,
}

impl<'v> Run<'v> {
    pub(crate) fn whole(view: &'v ViewMap) -> Self {
        Run { text: view.text(), literal: view.literal(), base: 0 }
    }

    pub(crate) fn masked(self, masks: &[TextSpan], scratch: &'v mut Vec<bool>) -> Run<'v> {
        scratch.clear();
        scratch.extend_from_slice(self.literal);
        for mask in masks {
            scratch[mask.range()].fill(true);
        }
        Run { literal: scratch.as_slice(), ..self }
    }

    pub(crate) fn span(&self) -> TextSpan {
        TextSpan::of(self.base, self.base + self.text.len())
    }

    pub(crate) fn sub(&self, range: Range<usize>) -> Run<'v> {
        Run {
            text: &self.text[range.clone()],
            literal: &self.literal[range.clone()],
            base: self.base + range.start,
        }
    }

    pub(crate) fn tail(&self, start: usize) -> Run<'v> {
        self.sub(start..self.text.len())
    }

    pub(crate) fn is(&self, word: &str) -> bool {
        self.text == word && !self.literal.contains(&true)
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.text.starts_with(prefix) && !self.literal[..prefix.len()].contains(&true)
    }

    fn strip_prefix(&self, prefix: &str) -> Option<Run<'v>> {
        self.starts_with(prefix).then(|| self.tail(prefix.len()))
    }

    fn strip_suffix(&self, suffix: char) -> Option<Run<'v>> {
        let at = self.text.len().checked_sub(suffix.len_utf8())?;
        (self.text.ends_with(suffix) && !self.literal[at]).then(|| self.sub(0..at))
    }

    pub(crate) fn call(&self, open: &str) -> Option<Run<'v>> {
        self.strip_prefix(open)?.strip_suffix(CLOSE_PAREN)
    }

    fn find_text(&self, pattern: &str) -> Option<usize> {
        self.text
            .match_indices(pattern)
            .map(|(at, _)| at)
            .find(|&at| !self.literal[at..at + pattern.len()].contains(&true))
    }

    fn find(&self, c: char) -> Option<usize> {
        self.find_text(c.encode_utf8(&mut [0; 4]))
    }

    pub(crate) fn split_once(&self, c: char) -> Option<(Run<'v>, Run<'v>)> {
        let at = self.find(c)?;
        Some((self.sub(0..at), self.tail(at + c.len_utf8())))
    }

    pub(crate) fn split(&self, separator: &str) -> Vec<Run<'v>> {
        let mut pieces = Vec::new();
        let mut rest = *self;
        while let Some(at) = rest.find_text(separator) {
            pieces.push(rest.sub(0..at));
            rest = rest.tail(at + separator.len());
        }
        pieces.push(rest);
        pieces
    }

    pub(crate) fn has_bare_equals(&self) -> bool {
        self.text != "=" && self.starts_with("=")
    }

    pub(crate) fn mixed_piece(&self, neutral: &[Range<usize>]) -> Option<(ValueFault, TextSpan)> {
        let mut before: Option<bool> = None;
        for (at, c) in self.text.char_indices() {
            if neutral.iter().any(|range| range.contains(&at)) {
                before = None;
                continue;
            }
            let literal = self.literal[at];
            let found = TextSpan::of(self.base + at, self.base + at + c.len_utf8());
            if !literal && c.is_whitespace() {
                return Some((ValueFault::Whitespace, found));
            }
            if before.is_some_and(|quoted| quoted != literal) {
                return Some((ValueFault::BareQuote, found));
            }
            before = Some(literal);
        }
        None
    }

    pub(crate) fn loose_paren(&self) -> Option<TextSpan> {
        let at = [OPEN_PAREN, CLOSE_PAREN].into_iter().filter_map(|paren| self.find(paren)).min()?;
        Some(TextSpan::of(self.base + at, self.base + at + 1))
    }

    pub(crate) fn literal_mix(&self) -> (bool, bool) {
        (self.literal.contains(&true), self.literal.contains(&false))
    }

    pub(crate) fn syntax_prefix_len(&self) -> usize {
        self.literal.iter().position(|&literal| literal).unwrap_or(self.text.len())
    }

    pub(crate) fn syntax_head(&self) -> Run<'v> {
        self.sub(0..self.syntax_prefix_len())
    }

    pub(crate) fn dollars(&self) -> Vec<usize> {
        self.text
            .match_indices(DOLLAR)
            .map(|(at, _)| at)
            .filter(|&at| !self.literal[at])
            .collect()
    }

    pub(crate) fn form_cut(&self) -> Option<FormCut> {
        let question = self.find(FORM_QUESTION)?;
        let colon = self.tail(question + FORM_QUESTION.len_utf8()).find(FORM_COLON);
        Some(FormCut {
            question: question as u32,
            colon: colon.map(|colon| (question + FORM_QUESTION.len_utf8() + colon) as u32),
        })
    }
}
