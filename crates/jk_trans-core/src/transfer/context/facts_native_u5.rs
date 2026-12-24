use super::facts::{ContextSegNative, FactData};
use super::symbol_mask::SymbolMask;
use super::*;

thread_local! {
    static SHIFT_TAIL_REST: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

fn is_terminal_symbol_mask(mask: SymbolMask) -> bool {
    let only_terminal_symbols =
        mask.intersects(SymbolMask::HAS_ANY_CHAR) && mask.contains(SymbolMask::ONLY_TERMINAL_SYMBOLS);
    mask.intersects(SymbolMask::HAS_STRICT_TERMINAL) || only_terminal_symbols
}

fn shift_tail_follows(env: &FactData, comma_index: usize) -> bool {
    env.segments.get(comma_index + 1).is_some_and(|segment| {
        SHIFT_TAIL_REST.with_borrow_mut(|rest| {
            rest.clear();
            for token in &env.tokens[segment.span.start..] {
                rest.push_str(token.surface.as_ref());
            }
            crate::analysis::begins_with_shift_tail(rest)
        })
    })
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    let (segment, mask) = (&env.segments[at], env.symbols[at]);
    match native {
        ContextSegNative::SymbolHasQuestion => mask.intersects(SymbolMask::HAS_QUESTION),
        ContextSegNative::SymbolOnlySkippable => mask.contains(SymbolMask::ONLY_SKIPPABLE),
        ContextSegNative::SymbolOnlyLengthening => mask.contains(SymbolMask::ONLY_LENGTHENING),
        ContextSegNative::SymbolOnlyEllipsis => mask.contains(SymbolMask::ONLY_ELLIPSIS),
        ContextSegNative::SymbolTerminalMask => is_terminal_symbol_mask(mask),
        ContextSegNative::SymbolLiteralNewline => is_literal_newline_span(env.tokens, &segment.span),
        ContextSegNative::SymbolShiftTailFollows => shift_tail_follows(env, at),
        _ => unreachable!("segment native {native:?} is not a u5 native"),
    }
}
