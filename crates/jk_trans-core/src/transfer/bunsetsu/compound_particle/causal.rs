use super::*;
use crate::noun_class::{self, NounClass};
use crate::transfer::lexicon::is_suru_capable_noun;

const IN_PROGRESS_SUFFIX: &str = "中";
const IN_PROGRESS_RUN: usize = 2;

fn is_activity_head(head: &Token) -> bool {
    is_suru_capable_noun(head)
        || noun_class::token_noun_classes(head)
            .iter()
            .any(|class| matches!(class, NounClass::Activity | NounClass::Event))
}

pub(super) fn ongoing_activity_host(
    tokens: &[Token],
    first: &Bunsetsu,
    origins: Origins<'_>,
) -> bool {
    let content = span_tokens(tokens, &first.content);
    let [.., head, suffix] = content else { return false };
    let run = first.content.end - IN_PROGRESS_RUN..first.content.end;
    suffix.is_lemma(pos::SUFFIX_NOMINAL_ADVERBIAL_CAPABLE, IN_PROGRESS_SUFFIX)
        && is_activity_head(head)
        && origins.run_is_joined(run.clone())
        && origins.run_is_boundary_free(run)
}
