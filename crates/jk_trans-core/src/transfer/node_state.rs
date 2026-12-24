use super::normalize::{NormalizedDocument, NormalizedSpan};
use super::reading::CoverSource;
use super::{NodeTag, PlanNode, PlanNodeKind, Token, Translation, fail_reason};
use crate::ja_form::FormNature;
use crate::token::pos;

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum FailureType {
    NoLexeme,
    SuspectAnalysis,
    UnsupportedGrammar,
    Competition,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum NodeMark {
    SuspectAnalysis,
    FusedMorpheme,
    UnknownWord,
    BareLemma,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeStatus {
    Resolved,
    ResolvedRewritten,
    Covered(CoverSource),
    Unread(FailureType),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NodeState {
    pub index: usize,
    pub tokens: (usize, usize),
    pub source: (usize, usize),
    pub status: NodeStatus,
    pub content: bool,
    pub shown_japanese: bool,
    pub mark: Option<NodeMark>,
}

impl NodeState {
    pub fn trace_line(&self) -> String {
        let detail = match self.status {
            NodeStatus::Resolved => "resolved".to_owned(),
            NodeStatus::ResolvedRewritten => "resolved_rewritten".to_owned(),
            NodeStatus::Covered(source) => format!("covered {source:?}"),
            NodeStatus::Unread(failure) => format!("unread {}", <&str>::from(failure)),
        };
        let mark = self.mark.map_or(String::new(), |mark| format!(" mark {}", <&str>::from(mark)));
        format!("#node {} {}..{} {detail}{mark}", self.index, self.tokens.0, self.tokens.1)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FallbackSpan {
    pub start: usize,
    pub end: usize,
    pub failure: Option<FailureType>,
}

pub struct NodeFacts {
    unknown_word: bool,
    dictionary_word: bool,
    pub content: bool,
}

impl NodeFacts {
    pub fn of(node: &PlanNode) -> Self {
        let unknown_word = match node.kind() {
            PlanNodeKind::Word { .. } => node.is_unknown_word(),
            PlanNodeKind::Nominal(chain) => chain.words.iter().any(|word| word.unknown),
            PlanNodeKind::Predicate(chain) => !chain.unknown.is_empty(),
            _ => false,
        };
        let dictionary_word = matches!(node.kind(), PlanNodeKind::Word { .. }) && node.tag() == NodeTag::Word;
        let content = !node.kind().is_blank_or_punct();
        Self { unknown_word, dictionary_word, content }
    }

    pub fn mark(&self, tokens: &[Token], span: &NormalizedSpan) -> Option<NodeMark> {
        let covered = &tokens[span.start..span.end];
        if fail_reason::analysis_suspect(tokens, span) {
            Some(NodeMark::SuspectAnalysis)
        } else if covered.iter().any(|token| token.form.nature() == FormNature::Fused) {
            Some(NodeMark::FusedMorpheme)
        } else if self.unknown_word {
            Some(NodeMark::UnknownWord)
        } else if self.dictionary_word && covered.iter().any(|token| token.is(pos::VERB) || token.is(pos::ADJECTIVE)) {
            Some(NodeMark::BareLemma)
        } else {
            None
        }
    }

    pub fn failure(
        &self,
        generator_missed: bool,
        fallback: Option<FailureType>,
        suspect: impl FnOnce() -> bool,
    ) -> FailureType {
        if generator_missed {
            FailureType::UnsupportedGrammar
        } else if let Some(failure) = fallback {
            failure
        } else if self.unknown_word {
            FailureType::NoLexeme
        } else if suspect() {
            FailureType::SuspectAnalysis
        } else {
            FailureType::Other
        }
    }
}

pub fn node_status(
    shown_japanese: bool,
    cover: Option<CoverSource>,
    failure: impl FnOnce() -> FailureType,
) -> NodeStatus {
    if shown_japanese {
        return NodeStatus::Unread(failure());
    }
    match cover {
        Some(source) => source.stays_unread().map_or(NodeStatus::Covered(source), NodeStatus::Unread),
        None => NodeStatus::Resolved,
    }
}

pub fn fallback_failure_at(fallbacks: &[FallbackSpan], token: usize) -> Option<FailureType> {
    fallbacks.iter().find(|span| span.start <= token && token < span.end).and_then(|span| span.failure)
}

fn overlaps(source: (usize, usize), rewritten: &std::ops::Range<usize>) -> bool {
    if rewritten.is_empty() {
        source.0 <= rewritten.start && rewritten.start <= source.1
    } else {
        source.0 < rewritten.end && rewritten.start < source.1
    }
}

impl Translation {
    pub fn mark_rewritten(&mut self, document: &NormalizedDocument, base: &NormalizedDocument) {
        let retry_made = |rewrite: &&crate::rewrite::Rewrite| {
            !base.rewrites.iter().any(|known| known.kind == rewrite.kind && known.original == rewrite.original)
        };
        let made: Vec<_> = document.rewrites.iter().filter(retry_made).collect();
        if made.is_empty() {
            return;
        }
        let touched = |state: &NodeState| made.iter().any(|rewrite| overlaps(state.source, &rewrite.analysis));
        for state in &mut self.node_states {
            if state.content && state.status == NodeStatus::Resolved && touched(state) {
                state.status = NodeStatus::ResolvedRewritten;
            }
        }
    }
}
