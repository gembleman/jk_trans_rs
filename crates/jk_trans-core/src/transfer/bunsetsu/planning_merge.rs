use crate::token::{CopulaForm, joined_surface, pos};
use crate::transfer::token_repair::janai_tail_excluded;
use crate::semantic_class::{self, SemClass};
use super::*;

fn gapped_janai_tail_ok(tokens: &[Token], current: &Bunsetsu) -> bool {
    let first = &tokens[current.span.start];
    let negative = (first.is(pos::ADJECTIVE) && semantic_class::has_untagged(&first.lemma, SemClass::NonexistenceAdjective))
        || (first.is(pos::VERB)
            && first.lemma.as_ref() == "有る"
            && first.surface.as_ref() == "あり"
            && tokens
                .get(current.span.start + 1)
                .is_some_and(|mase| mase.is_masu() && mase.surface.starts_with("ませ")));
    if !negative {
        return false;
    }
    let tail = joined_surface(&tokens[current.span.start..current.span.end]);
    let stretched = tokens
        .get(current.span.end)
        .is_some_and(|next| next.surface.chars().next().is_some_and(|c| "ぁぃぅぇぉァィゥェォっッ".contains(c)));
    !(stretched || janai_tail_excluded(&tail))
}

pub fn merge_gapped_janai(tokens: &[Token], origins: Origins, segments: &mut Vec<Bunsetsu>) {
    let mut index = 1;
    while index < segments.len() {
        let previous = &segments[index - 1];
        let current = &segments[index];
        if previous.event().is_some() {
            index += 1;
            continue;
        }
        let ja = &tokens[previous.span.end - 1];
        let ends_ja = ja.surface.as_ref() == "じゃ" && (ja.is(pos::AUX_VERB) || ja.is(pos::CASE_PARTICLE));
        let mergeable = previous.kind == BunsetsuKind::Nominal
            && previous.merged_from.is_none()
            && current.kind == BunsetsuKind::Predicate
            && current.merged_from.is_none()
            && previous.span.end == current.span.start
            && !previous.function.is_empty()
            && ends_ja
            && gapped_janai_tail_ok(tokens, current)
            && origins.gap_before(current.span.start);
        if mergeable {
            let end = current.span.end;
            let previous = &mut segments[index - 1];
            previous.span = NormalizedSpan::new(previous.span.start, end);
            previous.function = NormalizedSpan::new(previous.content.end, end);
            previous.rule_id = SegRule::CopulaAux;
            segments.remove(index);
        } else {
            index += 1;
        }
    }
}

pub fn merge_orphan_da_to(tokens: &[Token], origins: Origins, segments: &mut Vec<Bunsetsu>) {
    let mut index = 1;
    while index < segments.len() {
        let orphan = &segments[index];
        let previous = &segments[index - 1];
        let mergeable = orphan.kind == BunsetsuKind::Independent
            && orphan.rule_id == SegRule::OrphanFunction
            && previous.kind == BunsetsuKind::Predicate
            && previous.merged_from.is_none()
            && origins.adjoins(&previous.span, &orphan.span)
            && orphan.span.end - orphan.span.start == 2
            && tokens[orphan.span.start].is_copula(CopulaForm::Plain)
            && tokens[orphan.span.start + 1].is_enumeration_to()
            && origins.run_is_joined(orphan.span.start..orphan.span.end)
            && tokens.get(orphan.span.end).is_none_or(|next| {
                is_punctuation(next)
                    || (next.is(pos::VERB)
                        && semantic_class::has_sym(next.lemma.sym(), SemClass::QuoteVerbOrphan))
            });
        if mergeable {
            let end = orphan.span.end;
            let previous = &mut segments[index - 1];
            previous.span = NormalizedSpan::new(previous.span.start, end);
            previous.function = NormalizedSpan::new(previous.content.end, end);
            segments.remove(index);
        } else {
            index += 1;
        }
    }
}
