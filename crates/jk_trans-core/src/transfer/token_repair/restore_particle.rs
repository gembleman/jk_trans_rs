use std::slice;

use jk_trans_rules_ir::lexicon_rules::CollocCondSet;

use super::*;
use crate::token::pos;
use crate::transfer::band_plan::lexical_plan;
use crate::transfer::context::punct::TERMINAL_MARK_CHARS;
use crate::transfer::grammar::nominal_chain::is_dative_personal;
use crate::transfer::lexicon::{CollocationNounKeys, CollocationVerbKeys};
use crate::transfer::rewrite_syntax::band_order::Step;
use crate::transfer::token_origins::EditKind;

pub const DROP_RESTORED_PARTICLE: [&str; 2] = ["restored_particle", "restored_particle"];

const PAUSE_DOTS: [char; 2] = ['…', '.'];

#[derive(Clone, Copy)]
enum DroppedParticle {
    Object,
    Subject,
}

impl DroppedParticle {
    const IN_PREFERENCE_ORDER: [Self; 2] = [Self::Object, Self::Subject];

    fn spelling(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Object => ("を", "ヲ", "オ"),
            Self::Subject => ("が", "ガ", "ガ"),
        }
    }

    fn written_over(self, comma: &Token) -> Token {
        let (surface, kana, pron) = self.spelling();
        let mut particle = comma.clone();
        tag_dropped_mark(&mut particle, DROP_RESTORED_PARTICLE);
        particle.surface = surface.into();
        particle.mecab_surface = None;
        particle.lemma = surface.into();
        particle.pos = pos!("助詞-格助詞");
        particle.kana = kana.into();
        particle.lemma_kana = kana.into();
        particle.pron = pron.into();
        particle.goshu = "和";
        particle.orth_base = surface.into();
        particle
    }
}

fn opens_sentence(before: &Token) -> bool {
    before.is(pos::SUPPLEMENTARY_SYMBOL)
        && (is_opening_punctuation(&before.surface)
            || before.surface.chars().all(|mark| {
                TERMINAL_MARK_CHARS.contains(mark) || PAUSE_DOTS.contains(&mark)
            }))
}

fn paused_argument_at(tokens: &[NormalizedToken], comma: usize) -> bool {
    let noun = &tokens[comma - 1].token;
    tokens[comma].token.is(pos::COMMA)
        && tokens[comma + 1].token.is(pos::VERB)
        && (noun.is(pos::NOUN_COMMON_GENERAL)
            || noun.is(pos::NOUN_SURU_CAPABLE)
            || noun.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
            || noun.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
        && !is_dative_personal(noun)
        && (comma == 1 || opens_sentence(&tokens[comma - 2].token))
}

fn collocation_listed(
    tokens: &[NormalizedToken],
    comma: usize,
    particle: DroppedParticle,
    dictionary: &Dictionary,
) -> bool {
    let verb_keys = CollocationVerbKeys::new(&tokens[comma + 1].token);
    let verbs = verb_keys.lookup();
    let (surface, ..) = particle.spelling();
    CollocationNounKeys::new(slice::from_ref(&tokens[comma - 1].token)).heads().any(|head| {
        dictionary.collocation(&head.nouns(), surface, &verbs, CollocCondSet::NONE).is_some()
    })
}

fn lexical_row_takes(
    line: &rewrite_table::LexicalLine,
    hits: &[rewrite_table::Hit],
    comma: usize,
) -> bool {
    let row_at = |index| {
        lexical_plan().iter().find_map(|step| match *step {
            Step::Band(band) => rewrite_table::first_hit(line, hits, index, band),
            Step::Rust(_) | Step::Stable(_) => None,
        })
    };
    let Some(particle) = row_at(comma).filter(|hit| hit.kind == EditKind::Blanked) else {
        return false;
    };
    [comma - 1, comma + 1].into_iter().all(|index| {
        row_at(index).is_some_and(|hit| (hit.row, hit.start) == (particle.row, particle.start))
    })
}

pub fn restore_dropped_particles(
    tokens: &[NormalizedToken],
    dictionary: &Dictionary,
) -> Option<Vec<NormalizedToken>> {
    let mut open: Vec<usize> = (1..tokens.len().saturating_sub(1))
        .filter(|&comma| paused_argument_at(tokens, comma))
        .collect();
    let mut restored: Option<Vec<NormalizedToken>> = None;
    for particle in DroppedParticle::IN_PREFERENCE_ORDER {
        open.retain(|&comma| {
            let listed = collocation_listed(tokens, comma, particle, dictionary);
            if listed {
                restored.get_or_insert_with(|| tokens.to_vec())[comma].token =
                    particle.written_over(&tokens[comma].token);
            }
            !listed
        });
        if open.is_empty() {
            break;
        }
        let mut trial = restored.as_deref().unwrap_or(tokens).to_vec();
        for &comma in &open {
            trial[comma].token = particle.written_over(&tokens[comma].token);
        }
        let line = rewrite_table::LexicalLine::new(&trial, dictionary);
        let hits = rewrite_table::collect_hits(&line);
        open.retain(|&comma| {
            let taken = lexical_row_takes(&line, &hits, comma);
            if taken {
                restored.get_or_insert_with(|| tokens.to_vec())[comma].token =
                    trial[comma].token.clone();
            }
            !taken
        });
    }
    restored
}
