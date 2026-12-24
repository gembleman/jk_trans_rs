use jk_trans_text::kanji_char::is_unified_kanji;
use super::*;
use super::word_stages::WordScan;
use crate::transfer::table_eval::columns::{EnumIn, FactsIn, TokensIn};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, expect_column};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    NOMINAL_WORD_REF, NominalWordRow, NominalWordRowIn,
};
use jk_trans_rules_ir::generate_schema::{NominalEmit, NominalGuard, NominalRun};
use jk_trans_lexicon::sino_headwords;
use jk_trans_rules_ir::table_ref::col;

expect_column!(NominalWordRow::WINDOW: col::PrefixTokens);

const HALL_NAME_LOOKBACK: usize = 3;

fn is_all_han(token: &Token) -> bool {
    token.surface.chars().all(is_unified_kanji)
}

fn last_chars(text: &str, count: usize) -> Option<&str> {
    let (start, _) = text.char_indices().rev().nth(count.checked_sub(1)?)?;
    Some(&text[start..])
}

fn forms_suffixed_headword(stem: &Token, suffix: &Token, stem_korean: &str) -> bool {
    let suffix_surface = suffix.surface.as_ref();
    let Some(readings) = sino_word_spellings(suffix_surface) else { return false };
    let Some(korean_word) = stem_korean.split_whitespace().next_back() else { return false };
    let attested = |spelling: &str| {
        let Some(tail) = last_chars(spelling, korean_word.chars().count()) else { return false };
        let surface = format!("{tail}{suffix_surface}");
        let pairs = |reading: &String| {
            sino_headwords::is_attested(&surface, &format!("{korean_word}{reading}"))
        };
        readings.iter().any(pairs)
    };
    [stem.surface.as_str(), stem.lemma_base_untagged()].into_iter().any(attested)
}

fn guard_holds(guard: NominalGuard, scan: &WordScan<'_>, previous: Option<&NominalWord>) -> bool {
    let offset = scan.offset;
    match guard {
        NominalGuard::PreviousFilled => previous.is_some_and(|word| !word.korean.is_empty()),
        NominalGuard::PreviousSinoKind => {
            previous.is_some_and(|word| matches!(word.kind, WordKind::SinoFallback | WordKind::SinoNameChunk))
        }
        NominalGuard::PreviousHasJapanese => {
            previous.is_some_and(|word| crate::analysis::count_japanese_chars(&word.korean) > 0)
        }
        NominalGuard::HallName => {
            offset >= 1 && is_hall_name(&scan.tokens[offset.saturating_sub(HALL_NAME_LOOKBACK)..=offset])
        }
        NominalGuard::PreviousTokenAllHan => offset >= 1 && is_all_han(&scan.tokens[offset - 1]),
        NominalGuard::PreviousDurationKorean => previous.is_some_and(|word| {
            semantic_class::ends_with_class(&word.korean, SemClass::DurationTimeKorean)
        }),
        NominalGuard::SuffixedHeadword => {
            let [.., stem, suffix] = &scan.tokens[..=offset] else { return false };
            previous.is_some_and(|word| forms_suffixed_headword(stem, suffix, &word.korean))
        }
    }
}

fn run_nominal_word_table(
    scan: &WordScan<'_>,
    words: &mut Vec<NominalWord>,
    run: NominalRun,
) -> Option<usize> {
    let tokens = scan.tokens.get(scan.offset..)?;
    let before = scan.offset.checked_sub(1).map(|at| &scan.tokens[at]);
    let previous = words.last();
    let guard = |guard: NominalGuard| guard_holds(guard, scan, previous);
    let no_class = |_: &str| false;
    let input = NominalWordRowIn {
        run: EnumIn::Value(run),
        window: TokensIn::of(tokens),
        before,
        when: FactsIn { lemma: None, head: None, fact: &guard, class: &no_class },
    };
    let ShapeLookup::Selected(Chosen { row, consumed }) =
        table_eval::select(NOMINAL_WORD_REF, &input)
    else {
        return None;
    };
    let entry = row.out();
    match entry.emit {
        NominalEmit::Word => words.push(NominalWord::plain(entry.text, entry.rule)),
        NominalEmit::Append => {
            if let Some(previous) = words.last_mut() {
                previous.push_text(entry.text);
            }
        }
        NominalEmit::AppendOnce => {
            if let Some(previous) = words.last_mut()
                && !previous.korean.ends_with(entry.text)
            {
                previous.push_text(entry.text);
            }
        }
    }
    Some(consumed)
}

pub fn opening_rows(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    run_nominal_word_table(scan, words, NominalRun::Opening)
}

pub fn attach_rows(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    run_nominal_word_table(scan, words, NominalRun::Attach)
}

pub fn after_noun_rows(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    run_nominal_word_table(scan, words, NominalRun::AfterNoun)
}
