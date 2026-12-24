use crate::ja_form::CForm;
use super::*;
use crate::token::{CType, Lemma, Pos, TokenText};
use std::sync::Arc;
use super::band_plan::{branch_plan, grammar_plan};
use super::boundary::CompactTokens;
use super::rewrite_syntax::band_order::{GrammarRust, Step};

pub mod broken_tail;
pub mod colloquial;
mod excess_front;
pub mod idiom;
pub mod katakana_run;
pub mod word_interior;
pub mod names;
pub mod normalize;
pub mod restore;
pub mod restore_particle;
pub mod retag;
pub mod retag_tto;
pub mod stretch;
pub mod stretched_kana;

pub use self::restore::*;
pub use self::{
    broken_tail::*, colloquial::*, idiom::*, names::*, normalize::*, retag::*, stretch::*,
};
use self::{katakana_run::*, retag_tto::*, stretched_kana::*, word_interior::*};

type MatchKeys = (TokenText, Lemma, Pos, CType, CForm, bool, bool);

#[derive(Default)]
struct MatchKeySnapshot(Vec<MatchKeys>);

impl MatchKeySnapshot {
    fn refresh_if_stale(&mut self, tokens: &[Token]) {
        if match_keys_unchanged(&self.0, tokens) {
            return;
        }
        let key = |t: &Token| {
            (
                t.surface.clone(),
                t.lemma.clone(),
                t.pos,
                t.conjugation_type,
                t.form,
                t.mark.elongated,
                t.mark.long_mark,
            )
        };
        self.0.clear();
        self.0.extend(tokens.iter().map(key));
    }
}

fn match_keys_unchanged(before: &[MatchKeys], tokens: &[Token]) -> bool {
    let same = |(key, t): (&MatchKeys, &Token)| {
        key.0.same_allocation(&t.surface)
            && key.1.same_allocation(t.lemma.text())
            && key.2 == t.pos
            && key.3 == t.conjugation_type
            && key.4 == t.form
            && key.5 == t.mark.elongated
            && key.6 == t.mark.long_mark
    };
    before.len() == tokens.len() && before.iter().zip(tokens).all(same)
}

fn run_rust_step(step: GrammarRust, tokens: &mut SlottedTokens, document: &NormalizedDocument, dictionary: &Dictionary) {
    match step {
        GrammarRust::SpellExcessTail => crate::analysis::verb_excess::spell_excess_tail(tokens.split_for_edit().0),
        GrammarRust::FrontExcess => excess_front::front_excess(tokens, document),
        GrammarRust::MergeKatakanaFragments => merge_katakana_fragments(tokens, document, dictionary),
        GrammarRust::RejoinWordFinalLongMark => rejoin_word_final_long_mark(tokens, document, dictionary),
        GrammarRust::MergeStretchedKana => merge_stretched_kana(tokens, document, dictionary),
        GrammarRust::MarkStutterFragments => stutter::mark_stutter_fragments(tokens, document),
        GrammarRust::RetagTto => retag_tto(tokens, document, dictionary),
        GrammarRust::RetagKanaNameRuns => retag_kana_name_runs(tokens, document, dictionary),
        GrammarRust::MergeBellyIppai => merge_belly_ippai(tokens, document),
        GrammarRust::MergeBrokenCopulaMarks => merge_broken_copula_marks(tokens, document, dictionary),
        GrammarRust::RetagKatakanaSymbols => retag_katakana_symbols(tokens, document),
    }
}

fn run_branch_stage(tokens: &mut SlottedTokens, document: &NormalizedDocument, dictionary: &Dictionary) {
    let mut candidates: Option<rewrite_table::GrammarCandidates> = None;
    let mut branch_tree = rewrite_table::branch_tree::BranchTreeCache::default();
    for step in branch_plan() {
        match *step {
            Step::Band(band) => {
                let which = (rewrite_table::BandTable::Branch, band);
                rewrite_table::grammar_band(
                    tokens,
                    document,
                    dictionary,
                    which,
                    &mut candidates,
                    &mut branch_tree,
                )
            }
            Step::Stable(_) => unreachable!("Stable is only for analysis tables"),
            Step::Rust(rust) => match rust {},
        }
    }
}

pub fn grammar_tokens(document: &NormalizedDocument, dictionary: &Dictionary) -> GrammarTokens {
    let mut tokens = grammar_normalize_tokens(&document.tokens, dictionary);
    let mut candidates: Option<rewrite_table::GrammarCandidates> = None;
    let mut unread_tree = rewrite_table::branch_tree::BranchTreeCache::default();
    let mut snapshot = MatchKeySnapshot::default();
    for step in grammar_plan() {
        match *step {
            Step::Band(band) => {
                let which = (rewrite_table::BandTable::Grammar, band);
                rewrite_table::grammar_band(
                    &mut tokens,
                    document,
                    dictionary,
                    which,
                    &mut candidates,
                    &mut unread_tree,
                )
            }
            Step::Stable(_) => unreachable!("Stable is only for analysis tables"),
            Step::Rust(rust) => {
                let watching = candidates.is_some();
                if watching {
                    snapshot.refresh_if_stale(&tokens);
                }
                run_rust_step(rust, &mut tokens, document, dictionary);
                if watching && !match_keys_unchanged(&snapshot.0, &tokens) {
                    candidates = None;
                }
            }
        }
    }
    run_branch_stage(&mut tokens, document, dictionary);
    mark_words_inside_longer_word(&mut tokens, document, dictionary);
    crate::transfer::humble_pronoun::mark_humble_pronouns(&mut tokens);
    tokens.assert_covers(document);
    tokens.assert_slotted(document);
    let compact = CompactTokens::from_slotted(tokens);
    compact.assert_consistent(document);
    let compact_schedule = ResidualSchedule::compact(document, &compact);
    compact_schedule.assert_each_residual_once_in_order(document);
    let mut grammar = GrammarTokens::from_compact(compact, compact_schedule);
    crate::transfer::grammar::nominal_chain::settle_hou_person(&mut grammar, document, dictionary);
    crate::transfer::sense_settle::settle_senses(&mut grammar, document);
    grammar
}
