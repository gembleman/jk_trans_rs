use jk_trans_rules_ir::char_class::is_heart_or_note;
use super::*;
use std::collections::HashMap;
use std::sync::LazyLock;

bitflags::bitflags! {
    #[derive(Clone, Copy, Default)]
    pub struct SymbolMask: u32 {
        const HAS_QUESTION = 1 << 0;
        const HAS_EXCLAIM = 1 << 2;
        const HAS_IDEOGRAPHIC_PERIOD = 1 << 3;
        const HAS_SENTENCE_END = 1 << 4;
        const HAS_ASCII_DOT = 1 << 5;
        const HAS_PLAIN_COMMA = 1 << 7;
        const HAS_CLOSER = 1 << 8;
        const HAS_STRICT_TERMINAL = 1 << 9;
        const HAS_ANY_CHAR = 1 << 10;
        const ONLY_SOFT_BREAK = 1 << 11;
        const ONLY_LENGTHENING = 1 << 12;
        const ONLY_SKIPPABLE = 1 << 13;
        const ONLY_ELLIPSIS = 1 << 14;
        const ONLY_DOTS = 1 << 15;
        const ONLY_MIDDLE_DOTS = 1 << 16;
        const ONLY_TERMINAL_SYMBOLS = 1 << 17;
        const ONLY_CLOSING_BRACKETS = 1 << 18;
        const ONLY_BRACKETS = 1 << 19;
        const HAS_EMPHASIS = 1 << 20;
        const SENTENCE_END_OR_DOT = Self::HAS_SENTENCE_END.bits() | Self::HAS_ASCII_DOT.bits();
    }
}

const ONLY_BITS: SymbolMask = SymbolMask::ONLY_SOFT_BREAK
    .union(SymbolMask::ONLY_LENGTHENING)
    .union(SymbolMask::ONLY_SKIPPABLE)
    .union(SymbolMask::ONLY_ELLIPSIS)
    .union(SymbolMask::ONLY_DOTS)
    .union(SymbolMask::ONLY_MIDDLE_DOTS)
    .union(SymbolMask::ONLY_TERMINAL_SYMBOLS)
    .union(SymbolMask::ONLY_CLOSING_BRACKETS)
    .union(SymbolMask::ONLY_BRACKETS);

const LENGTHENING: &str = "っッぁぃぅぇぉァィゥェォー〜~";
const BRACKETS: &str = ")]」』】〉》>”’〕([“‘〔";

const CHAR_SETS: [(SymbolMask, &str); 19] = [
    (SymbolMask::HAS_QUESTION, "?"),
    (SymbolMask::HAS_EXCLAIM, "!"),
    (SymbolMask::HAS_EMPHASIS, "!♪"),
    (SymbolMask::HAS_IDEOGRAPHIC_PERIOD, "。"),
    (SymbolMask::HAS_SENTENCE_END, TERMINAL_MARK_CHARS),
    (SymbolMask::HAS_ASCII_DOT, "."),
    (SymbolMask::HAS_PLAIN_COMMA, "、,"),
    (SymbolMask::HAS_CLOSER, "。!」』)"),
    (SymbolMask::HAS_STRICT_TERMINAL, STRICT_TERMINAL_PUNCT),
    (SymbolMask::ONLY_SOFT_BREAK, "、,…‥"),
    (SymbolMask::ONLY_LENGTHENING, LENGTHENING),
    (SymbolMask::ONLY_SKIPPABLE, "…‥.・っッぁぃぅぇぉァィゥェォー〜~"),
    (SymbolMask::ONLY_ELLIPSIS, "…‥."),
    (SymbolMask::ONLY_DOTS, "…‥.―—─"),
    (SymbolMask::ONLY_MIDDLE_DOTS, "…‥.・"),
    (SymbolMask::ONLY_CLOSING_BRACKETS, CLOSING_BRACKET_ONLY_PUNCT),
    (SymbolMask::ONLY_BRACKETS, BRACKETS),
    (SymbolMask::ONLY_TERMINAL_SYMBOLS, STRICT_TERMINAL_PUNCT),
    (SymbolMask::ONLY_TERMINAL_SYMBOLS, EXTENDED_TERMINAL_SYMBOLS),
];

const ASCII_CHARS: usize = 128;

struct CharMembership {
    ascii: [SymbolMask; ASCII_CHARS],
    other: HashMap<char, SymbolMask>,
}

impl CharMembership {
    fn build() -> Self {
        let mut membership = Self { ascii: [SymbolMask::empty(); ASCII_CHARS], other: HashMap::new() };
        for &(bit, set) in &CHAR_SETS {
            for character in set.chars() {
                match membership.ascii.get_mut(character as usize) {
                    Some(slot) => *slot |= bit,
                    None => *membership.other.entry(character).or_default() |= bit,
                }
            }
        }
        membership
    }

    fn of(&self, character: char) -> SymbolMask {
        match self.ascii.get(character as usize) {
            Some(&bits) => bits,
            None => self.other.get(&character).copied().unwrap_or_default(),
        }
    }
}

static CHAR_MEMBERSHIP: LazyLock<CharMembership> = LazyLock::new(CharMembership::build);

fn mask_of_span(tokens: &[Token], span: &NormalizedSpan) -> SymbolMask {
    let membership = &*CHAR_MEMBERSHIP;
    let mut present = SymbolMask::empty();
    let mut outside = SymbolMask::empty();
    for view in &tokens[span.start..span.end] {
        for character in view.surface.chars() {
            let mut bits = membership.of(character);
            if is_heart_or_note(character) {
                bits |= SymbolMask::ONLY_TERMINAL_SYMBOLS;
            }
            present |= SymbolMask::HAS_ANY_CHAR | bits.difference(ONLY_BITS);
            outside |= ONLY_BITS.difference(bits);
        }
    }
    present | ONLY_BITS.difference(outside)
}

pub fn symbol_masks(tokens: &[Token], segments: &[Bunsetsu]) -> Vec<SymbolMask> {
    segments
        .iter()
        .map(|segment| match segment.kind {
            BunsetsuKind::Symbol => mask_of_span(tokens, &segment.span),
            _ => SymbolMask::default(),
        })
        .collect()
}
