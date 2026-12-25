use crate::mecab::{BoundaryKind, CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError};
use crate::token::{Token, pos};
use crate::transfer::normalize::NormalizedToken;

const OBJECT_PARTICLE: &str = "を";
const NEGATIVE_VOLITION: &str = "まい";
const DESIRE_CONTINUATIVE: &str = "たく";
const VIOLENT_COMPOUND_ENDING: &str = "たくる";
const NEGATION: &str = "ない";
const MIN_HOST_CHARS: usize = 2;

fn swallowed_tail(
    word: &Token,
    next: Option<&Token>,
    after_object: bool,
) -> Option<&'static str> {
    let surface = word.surface.as_ref();
    let ends_clause = next
        .is_none_or(|token| token.is(pos::FINAL_PARTICLE) || token.is(pos::SUPPLEMENTARY_SYMBOL));
    if after_object
        && ends_clause
        && surface.ends_with(NEGATIVE_VOLITION)
        && (word.is(pos::ADJECTIVE) || word.is(pos::NOUN))
    {
        return Some(NEGATIVE_VOLITION);
    }
    let desires = surface.ends_with(DESIRE_CONTINUATIVE)
        && word.is(pos::VERB)
        && word.lemma.as_ref().ends_with(VIOLENT_COMPOUND_ENDING)
        && next.is_some_and(|token| token.lemma.as_ref() == NEGATION);
    desires.then_some(DESIRE_CONTINUATIVE)
}

fn tail_cuts(tokens: &[NormalizedToken]) -> Vec<usize> {
    tokens
        .iter()
        .enumerate()
        .filter_map(|(at, word)| {
            let after_object = at.checked_sub(1).is_some_and(|before| {
                tokens[before].token.is_surface(pos::CASE_PARTICLE, OBJECT_PARTICLE)
            });
            let next = tokens.get(at + 1).map(|following| &following.token);
            let tail = swallowed_tail(&word.token, next, after_object)?;
            word.source_range.end.checked_sub(tail.len())
        })
        .collect()
}

fn reads_verb_then_auxiliary(tokens: &[NormalizedToken], cut: usize) -> bool {
    tokens.windows(2).any(|pair| {
        pair[1].source_range.start == cut
            && pair[1].token.is(pos::AUX_VERB)
            && pair[0].token.is(pos::VERB)
            && pair[0].token.surface.chars().count() >= MIN_HOST_CHARS
    })
}

pub(super) fn fused_tail_boundaries(
    analyzer: &MecabAnalyzer,
    text: &str,
    base: &[LatticeConstraint],
    known: Option<CostedDocument>,
) -> Result<(Vec<LatticeConstraint>, Option<CostedDocument>), MecabError> {
    let may_fuse = (text.contains(OBJECT_PARTICLE) && text.contains(NEGATIVE_VOLITION))
        || text.contains(DESIRE_CONTINUATIVE);
    if !may_fuse {
        return Ok((Vec::new(), known));
    }
    let original = match known {
        Some(costed) => costed,
        None => analyzer.analyze_costed_with_constraints(text, base)?,
    };
    let mut adopted = Vec::new();
    let mut latest = None;
    let cuts = tail_cuts(&original.document.tokens);
    for cut in cuts.into_iter().filter(|&cut| text.is_char_boundary(cut)) {
        let boundary = LatticeConstraint::Boundary(cut, BoundaryKind::Token);
        let constraints: Vec<LatticeConstraint> =
            base.iter().chain(&adopted).chain([&boundary]).cloned().collect();
        let trial = analyzer.analyze_costed_with_constraints(text, &constraints)?;
        if reads_verb_then_auxiliary(&trial.document.tokens, cut) {
            adopted.push(boundary);
            latest = Some(trial);
        }
    }
    Ok((adopted, Some(latest.unwrap_or(original))))
}
