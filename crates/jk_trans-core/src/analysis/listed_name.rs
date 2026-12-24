use std::ops::Range;

use crate::kana_names::{is_name_before_honorific, is_proven_name};
use crate::token::{pos, PosClass};
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};

use super::honorific_split::continues_predicate;

const NAME_HOST_PARTICLES: PosClass =
    pos::CASE_PARTICLE.union(pos::BINDING_PARTICLE).union(pos::ADVERBIAL_PARTICLE);

const PARTICLE_HOSTS: PosClass =
    pos::NOUN.union(pos::PRONOUN).union(pos::SUFFIX).union(pos::CONJUNCTION);

const NAME_LIKE_WORDS: PosClass = pos::NOUN.union(pos::PRONOUN).union(pos::ADJECTIVAL_NOUN);

pub(super) fn is_word_with_honorific(
    document: &NormalizedDocument,
    name: &Range<usize>,
    honorific: &Range<usize>,
) -> bool {
    let tokens = &document.tokens;
    let Some(at) = tokens.iter().position(|item| item.source_range == *name) else { return false };
    let after_prefix = at.checked_sub(1).is_some_and(|before| {
        tokens[before].token.is(pos::PREFIX) && tokens[before].source_range.end == name.start
    });
    tokens[at].token.is(NAME_LIKE_WORDS)
        && tokens.get(at + 1).is_some_and(|next| next.source_range == *honorific)
        && !after_prefix
}

pub(super) fn is_common_word(
    text: &str,
    document: &NormalizedDocument,
    name: &Range<usize>,
    honorific: &Range<usize>,
) -> bool {
    let tokens = &document.tokens;
    let whole = name.start..honorific.end;
    let Some(at) = tokens.iter().position(|item| item.source_range == whole) else { return false };
    let heads_compound = tokens.get(at + 1).is_some_and(|next| {
        next.source_range.start == whole.end
            && next.token.is(pos::NOUN_COMMON)
            && !next.token.is(pos::ADVERBIAL_CAPABLE)
    });
    tokens[at].token.is(pos::NOUN_COMMON)
        && (heads_compound || !is_proven_name(&text[name.clone()], &text[honorific.clone()]))
}

pub(super) fn is_one_token(document: &NormalizedDocument, name: &Range<usize>) -> bool {
    document.tokens.iter().any(|item| item.source_range == *name)
}

fn is_nominalized_verb(verb: &NormalizedToken, rest: &[NormalizedToken], honorific: &Range<usize>) -> bool {
    let [nominalizer, copula, ..] = rest else { return false };
    verb.source_range.end > honorific.start
        && verb.token.is(pos::VERB)
        && nominalizer.token.is(pos::NOMINALIZING_PARTICLE)
        && nominalizer.source_range.end == honorific.end
        && continues_predicate(&copula.token)
}

fn starts_name_after_particle(trial: &NormalizedDocument, head: &NormalizedToken, name: &Range<usize>, has_tail: bool) -> bool {
    let Some(at) = trial.tokens.iter().position(|item| item.source_range.end == name.start) else {
        return false;
    };
    let last = &trial.tokens[at];
    if last.source_range.start < head.source_range.start {
        return last.token.is(pos::CONJUNCTION);
    }
    if last.source_range.start > head.source_range.start {
        return has_tail && last.token.is(pos::FINAL_PARTICLE);
    }
    let Some(before) = at.checked_sub(1) else { return false };
    let (host, split) = (&trial.tokens[before].token, &trial.tokens[at].token);
    let splits_full_name = head.token.is(pos::NOUN_PROPER_PERSON)
        && host.is(pos::NOUN_PROPER_PERSON_SURNAME);
    let ends_clause = has_tail && split.is(pos::FINAL_PARTICLE) && host.is_predicate_word();
    let marks_noun = split.is(NAME_HOST_PARTICLES) && host.is(PARTICLE_HOSTS);
    (marks_noun || ends_clause) && !splits_full_name
}

pub(super) fn cuts_read_words(
    original: &NormalizedDocument,
    trial: &NormalizedDocument,
    name: &Range<usize>,
    honorific: &Range<usize>,
) -> bool {
    let tokens = &original.tokens;
    let first = tokens.partition_point(|item| item.source_range.end <= name.start);
    let after = tokens.partition_point(|item| item.source_range.start < honorific.start);
    let (words, rest) = tokens[first..].split_at(after - first);
    let [head, tail @ ..] = words else { return false };
    if words.last().is_some_and(|last| is_nominalized_verb(last, rest, honorific)) {
        return true;
    }
    if words.last().is_some_and(|last| last.source_range.end > honorific.start) {
        return false;
    }
    let before_adverb = rest.first().is_some_and(|item| item.token.is(pos::ADVERB));
    let before_suffix = rest.first().is_some_and(|item| item.token.is(pos::SUFFIX));
    let tail_is_particles = tail.iter().all(|item| item.token.is(pos::PARTICLE));
    if head.source_range.start < name.start {
        let is_adverb_pair = tail.is_empty() && head.token.is(pos::ADVERB) && before_adverb;
        return is_adverb_pair
            || (tail_is_particles && !starts_name_after_particle(trial, head, name, !tail.is_empty()));
    }
    let is_bound_word = tail.is_empty()
        && (head.token.is_koto_noun() || (head.token.is(pos::VERB_NON_INDEPENDENT) && !before_suffix));
    let repeats_particle = words.windows(2).any(|pair| pair[0].token.surface == pair[1].token.surface);
    let is_particle_run = tail_is_particles && head.token.is(pos::PARTICLE) && before_adverb && !repeats_particle;
    is_bound_word || is_particle_run
}

pub(super) fn is_marked_name_before_adverb(
    text: &str,
    original: &NormalizedDocument,
    name: &Range<usize>,
    honorific: &Range<usize>,
) -> bool {
    let tokens = &original.tokens;
    let Some(adverb) = tokens.iter().position(|item| item.source_range.start == honorific.start) else {
        return false;
    };
    let Some(marker) = adverb.checked_sub(1).map(|at| &tokens[at]) else { return false };
    let marker_start = marker.source_range.start;
    tokens[adverb].token.is(pos::ADVERB)
        && marker.token.is(NAME_HOST_PARTICLES)
        && marker_start > name.start
        && is_name_before_honorific(&text[name.start..marker_start])
        && !is_proven_name(&text[name.clone()], &text[honorific.clone()])
}
