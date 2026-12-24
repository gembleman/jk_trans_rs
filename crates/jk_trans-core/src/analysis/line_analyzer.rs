use crate::mecab::{CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError};
use crate::rewrite::Splice;
use crate::transfer::normalize::NormalizedDocument;

use super::youon_constraints;

pub(super) struct Trial {
    pub(super) text: String,
    pub(super) costed: CostedDocument,
}

pub(super) struct LineAnalyzer<'a> {
    analyzer: &'a MecabAnalyzer,
}

impl<'a> LineAnalyzer<'a> {
    pub(super) fn new(analyzer: &'a MecabAnalyzer) -> Self {
        Self { analyzer }
    }

    pub(super) fn candidate(
        &self,
        current: &str,
        splices: &[Splice<'_>],
    ) -> Result<Trial, MecabError> {
        let (text, constraints) = input_of(current, splices, &[])?;
        self.analyzer
            .analyze_costed_with_constraints(&text, &constraints)
            .map(|costed| Trial { text, costed })
    }

    pub(super) fn candidate_document(
        &self,
        current: &str,
        splices: &[Splice<'_>],
        extra: &[LatticeConstraint],
    ) -> Result<(String, NormalizedDocument), MecabError> {
        let (text, constraints) = input_of(current, splices, extra)?;
        self.analyzer
            .analyze_document_with_constraints(&text, &constraints)
            .map(|document| (text, document))
    }
}

fn input_of(
    current: &str,
    splices: &[Splice<'_>],
    extra: &[LatticeConstraint],
) -> Result<(String, Vec<LatticeConstraint>), MecabError> {
    let text = spliced_text(current, splices).ok_or_else(splice_mismatch)?;
    let mut constraints = youon_constraints(&text);
    constraints.extend_from_slice(extra);
    Ok((text, constraints))
}

fn splice_mismatch() -> MecabError {
    MecabError::new("splice mismatch")
}

fn spliced_text(current: &str, splices: &[Splice<'_>]) -> Option<String> {
    let mut text = String::with_capacity(current.len());
    let mut last = 0usize;
    for splice in splices {
        current.get(splice.start..splice.end)?;
        text.push_str(current.get(last..splice.start)?);
        text.push_str(splice.with);
        last = splice.end;
    }
    text.push_str(current.get(last..)?);
    Some(text)
}
