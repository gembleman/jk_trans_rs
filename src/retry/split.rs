use crate::analysis::compound_split::{SplitCandidate, is_lone_kana, unknown_compound_candidates};
use crate::token::{Token, pos};
use crate::transfer::lexicon::{lookup_gap_word, peek_content_word};
use crate::transfer::normalize::NormalizedDocument;
use crate::transfer::{FailureType, NodeStatus, is_content_token};
use crate::{Translation, Translator, analysis};

use super::context::{RebuiltDocument, RetryContext, RetryKind, RetryPass};

const SPLIT_ATTEMPT_LIMIT: usize = 4;
const MIN_SPLIT_PIECES: usize = 2;

fn no_lexeme_sources(translation: &Translation) -> Vec<(usize, usize)> {
    translation
        .node_states
        .iter()
        .filter(|node| node.status == NodeStatus::Unread(FailureType::NoLexeme))
        .map(|node| node.source)
        .collect()
}

fn is_lone_kana_content(token: &Token) -> bool {
    (token.is(pos::NOUN) || token.is(pos::VERB) || token.is(pos::ADJECTIVE))
        && is_lone_kana(&token.surface)
}

fn split_pieces<'a>(
    document: &'a NormalizedDocument,
    candidate: &SplitCandidate,
) -> Vec<&'a Token> {
    document
        .tokens
        .iter()
        .filter(|item| {
            candidate.source_range.start <= item.source_range.start
                && item.source_range.end <= candidate.source_range.end
        })
        .map(|item| &item.token)
        .collect()
}

struct AcceptedSplit {
    candidate: SplitCandidate,
    rebuilt: RebuiltDocument,
    pieces: usize,
}

impl AcceptedSplit {
    fn rank(&self) -> (usize, i64) {
        (self.pieces, self.rebuilt.path_cost.unwrap_or(i64::MAX))
    }
}

impl Translator {
    fn every_piece_has_lexeme(&self, pieces: &[&Token]) -> bool {
        pieces.iter().all(|token| {
            !is_content_token(token)
                || peek_content_word(&self.dictionary, token)
                    .or_else(|| lookup_gap_word(&self.dictionary, token))
                    .is_some()
        })
    }

    fn accepted_split(
        &self,
        line: &str,
        base: analysis::RetryRewrites,
        candidate: SplitCandidate,
    ) -> Option<AcceptedSplit> {
        let rewrites = analysis::RetryRewrites { split: Some(candidate.position), ..base };
        let rebuilt = self.rebuild_document(line, rewrites)?;
        let pieces = split_pieces(&rebuilt.document, &candidate);
        let acceptable = pieces.len() >= MIN_SPLIT_PIECES
            && !pieces.iter().any(|token| is_lone_kana_content(token))
            && self.every_piece_has_lexeme(&pieces);
        let pieces = pieces.len();
        acceptable.then_some(AcceptedSplit { candidate, rebuilt, pieces })
    }

    pub(super) fn retry_split(
        &self,
        line: &str,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        let sources = no_lexeme_sources(&first);
        if sources.is_empty() || context.rank_adopted() {
            return first;
        }
        let mut candidates = self.split_candidates(line, &sources, context);
        candidates.truncate(SPLIT_ATTEMPT_LIMIT);
        if candidates.is_empty() {
            return first;
        }
        let Some(anchor) = self.best_token_keys(line, context) else {
            return first;
        };
        let base = context.best_rewrites.unwrap_or_default();
        let mut accepted: Vec<AcceptedSplit> = candidates
            .into_iter()
            .filter_map(|candidate| self.accepted_split(line, base, candidate))
            .collect();
        accepted.sort_by_key(AcceptedSplit::rank);
        let mut best = first;
        for AcceptedSplit { candidate, mut rebuilt, .. } in accepted {
            let rewrites = analysis::RetryRewrites { split: Some(candidate.position), ..base };
            let kind = RetryKind::Split { late_tails: context.late_tails_adopted };
            let pass = RetryPass {
                kind,
                rewrites,
                line,
                anchor: &anchor,
                path_cost: rebuilt.path_cost,
            };
            if self.adopt_pass(&pass, &mut rebuilt, &mut best, context) {
                if self.options.trace {
                    best.trace.push(format!("#retry split {} adopted", candidate.position));
                }
                break;
            }
        }
        best
    }

    fn split_candidates(
        &self,
        line: &str,
        sources: &[(usize, usize)],
        context: &mut RetryContext,
    ) -> Vec<SplitCandidate> {
        self.ensure_best_build(line, context);
        if let Some((document, _)) = context.best_pair() {
            return unknown_compound_candidates(document, sources);
        }
        let Some(rewrites) = context.best_rewrites else {
            return Vec::new();
        };
        match self.rebuild_document(line, rewrites) {
            Some(rebuilt) => unknown_compound_candidates(&rebuilt.document, sources),
            None => Vec::new(),
        }
    }
}
