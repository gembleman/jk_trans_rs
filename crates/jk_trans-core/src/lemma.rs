use std::borrow::Borrow;
use std::sync::Arc;

use crate::symbol_table::{GLOSS_SEPARATOR, TAG_SEPARATOR, sense_tag_base, untagged_of};
use crate::symbols::{SymbolId, symbol_of};
use crate::token_text::{TokenText, impl_text_newtype};

const GLOSS_SEPARATOR_LEN: usize = GLOSS_SEPARATOR.len_utf8();
const HEADWORD_SEPARATORS: [char; 2] = [TAG_SEPARATOR, GLOSS_SEPARATOR];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TailKind {
    None,
    Sense,
    Composite,
}

#[derive(Clone)]
pub struct Lemma {
    text: TokenText,
    sym: SymbolId,
    untagged_sym: SymbolId,
    base_len: usize,
    without_gloss_len: u32,
    headword_len: u32,
    tail_kind: TailKind,
}

fn gloss_cut(text: &str) -> usize {
    text.find(GLOSS_SEPARATOR).filter(|&index| index > 0).unwrap_or(text.len())
}

fn headword_cut(text: &str) -> usize {
    text.find(HEADWORD_SEPARATORS).filter(|&index| index > 0).unwrap_or(text.len())
}

fn stored_offset(offset: usize) -> u32 {
    u32::try_from(offset).expect("lemma length exceeds u32")
}

pub fn without_gloss_of(text: &str) -> &str {
    &text[..gloss_cut(text)]
}

pub fn headword_of(text: &str) -> &str {
    &text[..headword_cut(text)]
}

impl Lemma {
    pub(crate) fn indexed_by(text: &str, lookup: &dyn Fn(&str) -> SymbolId) -> Self {
        Self::parsed_by(TokenText::indexed_by(Arc::from(text), lookup), lookup)
    }

    fn parsed(text: TokenText) -> Self {
        Self::parsed_by(text, &symbol_of)
    }

    fn parsed_by(text: TokenText, lookup: &dyn Fn(&str) -> SymbolId) -> Self {
        let base_len = untagged_of(&text).len();
        let tail_kind = match (base_len == text.len(), sense_tag_base(&text)) {
            (true, _) => TailKind::None,
            (false, Some(_)) => TailKind::Sense,
            (false, None) => TailKind::Composite,
        };
        let untagged_sym = match tail_kind {
            TailKind::None => text.sym(),
            TailKind::Sense | TailKind::Composite => lookup(&text[..base_len]),
        };
        let without_gloss_cut = gloss_cut(&text);
        let without_gloss_len = stored_offset(without_gloss_cut);
        let sym = match (text.sym(), tail_kind) {
            (full, TailKind::None) if full.is_none() && without_gloss_cut < text.len() => {
                lookup(&text[..without_gloss_cut])
            }
            (full, _) => full,
        };
        let headword_len = stored_offset(headword_cut(&text));
        Self { text, sym, untagged_sym, base_len, without_gloss_len, headword_len, tail_kind }
    }

    pub fn as_str(&self) -> &str {
        self.text.as_str()
    }

    pub fn text(&self) -> &TokenText {
        &self.text
    }

    pub fn sym(&self) -> SymbolId {
        self.sym
    }

    pub fn arc(&self) -> Arc<str> {
        self.text.arc()
    }

    pub fn same_allocation(&self, other: &TokenText) -> bool {
        self.text.same_allocation(other)
    }

    pub fn untagged_sym(&self) -> SymbolId {
        self.untagged_sym
    }

    pub fn untagged(&self) -> &str {
        &self.text.as_str()[..self.base_len]
    }

    pub fn sense_free(&self) -> &str {
        if self.tail_kind == TailKind::Sense { self.untagged() } else { self.as_str() }
    }

    pub fn sense_tail(&self) -> &str {
        match self.tail_kind {
            TailKind::Sense => &self.text.as_str()[self.base_len..],
            TailKind::None | TailKind::Composite => "",
        }
    }

    pub fn without_gloss(&self) -> &str {
        &self.text.as_str()[..self.without_gloss_len as usize]
    }

    pub fn untagged_without_gloss(&self) -> &str {
        &self.text.as_str()[..self.base_len.min(self.without_gloss_len as usize)]
    }

    pub fn gloss(&self) -> Option<&str> {
        let text = self.text.as_str();
        let cut = self.without_gloss_len as usize;
        (cut < text.len()).then(|| &text[cut + GLOSS_SEPARATOR_LEN..])
    }

    pub fn headword(&self) -> &str {
        &self.text.as_str()[..self.headword_len as usize]
    }

    pub fn tail_kind(&self) -> TailKind {
        self.tail_kind
    }
}

impl Default for Lemma {
    fn default() -> Self {
        Self::parsed(TokenText::default())
    }
}

impl AsRef<str> for Lemma {
    #[inline(always)]
    fn as_ref(&self) -> &str {
        self.text.as_str()
    }
}

impl Borrow<str> for Lemma {
    #[inline(always)]
    fn borrow(&self) -> &str {
        self.text.as_str()
    }
}

impl PartialEq<TokenText> for Lemma {
    fn eq(&self, other: &TokenText) -> bool {
        self.text == *other
    }
}

impl PartialEq<Lemma> for TokenText {
    fn eq(&self, other: &Lemma) -> bool {
        *self == other.text
    }
}

impl From<TokenText> for Lemma {
    fn from(text: TokenText) -> Self {
        Self::parsed(text)
    }
}

impl From<&TokenText> for Lemma {
    fn from(text: &TokenText) -> Self {
        Self::parsed(text.clone())
    }
}

impl From<Arc<str>> for Lemma {
    fn from(text: Arc<str>) -> Self {
        Self::parsed(text.into())
    }
}

impl_text_newtype!(Lemma);

impl From<Lemma> for TokenText {
    fn from(lemma: Lemma) -> Self {
        lemma.text
    }
}

impl From<&Lemma> for TokenText {
    fn from(lemma: &Lemma) -> Self {
        lemma.text.clone()
    }
}

impl From<Lemma> for Arc<str> {
    fn from(lemma: Lemma) -> Self {
        lemma.text.into()
    }
}

impl From<&Lemma> for Arc<str> {
    fn from(lemma: &Lemma) -> Self {
        lemma.text.arc()
    }
}
