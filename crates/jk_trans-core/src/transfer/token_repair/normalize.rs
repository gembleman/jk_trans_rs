use super::*;
use crate::analysis::elongation::PROLONGED_SOUND_MARK;
use crate::transfer::band_plan::{lexical_plan, lexical_rust_steps};
use crate::transfer::rewrite_table::cursor::{Skip, settle_forward};
use crate::transfer::rewrite_syntax::band_order::{LexicalRust, Step};
use crate::transfer::token_origins::EditKind;

pub struct LexicalRetag {
    pub token: Token,
    pub receiver: Option<usize>,
}

enum Claim {
    Row { row: u16, start: u32, kind: EditKind },
    Into(usize),
}

struct Normalized {
    token: Token,
    claim: Option<Claim>,
}

impl Normalized {
    fn unchanged(token: &Token) -> Self {
        Self { token: token.clone(), claim: None }
    }

    fn without_stretch_of(mut self, source: &Token) -> Self {
        if source.mark.elongated && self.token.mark.elongated
            && self.token.surface == source.surface
            && let Some(base) = elongation_base(&source.surface)
        {
            self.token.mark.big_vowel = strip_elongation(&source.surface).is_none();
            self.token.mark.long_mark = source.surface.contains(PROLONGED_SOUND_MARK);
            self.token.surface = base.into();
        }
        self
    }

    fn with_long_mark_of(mut self, tokens: &[NormalizedToken], index: usize) -> Self {
        let source = &tokens[index].token;
        if spells_lemma_stretch(source, || next_spoken(tokens, index))
            && self.token.pos == source.pos
            && self.token.lemma == source.lemma
        {
            self.token.mark.long_mark = true;
        }
        self
    }
}

fn next_spoken(tokens: &[NormalizedToken], index: usize) -> Option<&Token> {
    let at = settle_forward(tokens, index + 1, Skip::Unspoken);
    tokens.get(at).map(|item| &item.token)
}

fn source_writes_long_mark(tokens: &[NormalizedToken], index: usize) -> bool {
    let source = &tokens[index].token;
    (source.mark.elongated && source.surface.contains(PROLONGED_SOUND_MARK))
        || spells_lemma_stretch(source, || next_spoken(tokens, index))
}

fn carry_long_mark_to_edited(
    grammar: &mut SlottedTokens,
    row_group: &[(u16, u32, usize, EditKind)],
    long_marks: &[bool],
) {
    let edited_kind = |entry: &&(u16, u32, usize, EditKind)| entry.3 == EditKind::Edited;
    let mut edited = row_group.iter().filter(edited_kind).map(|entry| entry.2);
    let (Some(receiver), None) = (edited.next(), edited.next()) else { return };
    let blanked_long_mark =
        row_group.iter().any(|&(_, _, at, kind)| kind == EditKind::Blanked && long_marks[at]);
    if blanked_long_mark {
        grammar.tokens[receiver].mark.long_mark = true;
    }
}

pub fn grammar_normalize_tokens(tokens: &[NormalizedToken], dictionary: &Dictionary) -> SlottedTokens {
    let restored = restore_particle::restore_dropped_particles(tokens, dictionary);
    let tokens = restored.as_deref().unwrap_or(tokens);
    let line = rewrite_table::LexicalLine::new(tokens, dictionary);
    let lexical_hits = rewrite_table::collect_hits(&line);
    let mut row_edits: Vec<(u16, u32, usize, EditKind)> = Vec::new();
    let mut receivers: Vec<(usize, usize)> = Vec::new();
    let long_marks: Vec<bool> =
        (0..tokens.len()).map(|index| source_writes_long_mark(tokens, index)).collect();
    let normalized: Vec<Token> = (0..tokens.len())
        .map(|index| {
            let item = normalize_token(tokens, index, dictionary, &line, &lexical_hits)
                .without_stretch_of(&tokens[index].token)
                .with_long_mark_of(tokens, index);
            match item.claim {
                Some(Claim::Row { row, start, kind }) => row_edits.push((row, start, index, kind)),
                Some(Claim::Into(receiver)) => receivers.push((index, receiver)),
                None => {}
            }
            item.token
        })
        .collect();
    let mut grammar = SlottedTokens::in_document_order(normalized);
    row_edits.sort_unstable_by_key(|&(row, start, index, _)| (row, start, index));
    for row_group in row_edits.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        carry_long_mark_to_edited(&mut grammar, row_group, &long_marks);
        grammar.absorb_row(row_group.iter().map(|&(_, _, index, kind)| (index, kind)));
    }
    for (from, receiver) in receivers {
        if !grammar[receiver].is_vacant() {
            grammar.absorb(from, receiver);
            grammar.tokens[receiver].mark.long_mark |= long_marks[from];
        }
    }
    grammar
}

fn normalize_token(
    tokens: &[NormalizedToken],
    index: usize,
    dictionary: &Dictionary,
    line: &rewrite_table::LexicalLine,
    lexical_hits: &[rewrite_table::Hit],
) -> Normalized {
    let rust = |step| match step {
        LexicalRust::NanteKotoNai => nante_koto_nai_retag(tokens, index),
        LexicalRust::FormalNounRetag => formal_noun_retag(tokens, index),
        LexicalRust::RepeatedNounConcur => repeated_noun_concur_retag(tokens, index),
        LexicalRust::StageDirectionRenyou => stage_direction_renyou_retag(tokens, index, dictionary),
    };
    let hit = if rewrite_table::has_hit_at(lexical_hits, index) {
        lexical_plan().iter().find_map(|step| match *step {
            Step::Band(band) => rewrite_table::first_hit(line, lexical_hits, index, band).map(row_hit),
            Step::Rust(step) => rust(step).map(rust_retag),
            Step::Stable(_) => unreachable!("Stable is only for analysis tables"),
        })
    } else {
        lexical_rust_steps().iter().find_map(|&step| rust(step).map(rust_retag))
    };
    hit.unwrap_or_else(|| Normalized::unchanged(&tokens[index].token))
}

fn row_hit(applied: rewrite_table::AppliedHit) -> Normalized {
    Normalized {
        token: applied.token,
        claim: Some(Claim::Row { row: applied.row, start: applied.start, kind: applied.kind }),
    }
}

fn rust_retag(retag: LexicalRetag) -> Normalized {    Normalized { token: retag.token, claim: retag.receiver.map(Claim::Into) }
}
