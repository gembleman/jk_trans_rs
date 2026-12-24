use crate::transfer::lexicon::WordRole;
use std::cell::OnceCell;
use std::fmt::{self, Display};

use super::{
    GAP_BRANCH_CHECKS, GuardContext, LookupGuard, PHRASE_BRANCH_CHECKS, PREFIX_TAIL_CHECK,
    SpanSource, WORD_BRANCH_CHECKS, compound_phrase_key, failing_hard_gap_row_guards,
    failing_hard_guards, headword_pos, lemma_phrase_keys_differ, unusable_gloss_guards,
    word_path_excluded, word_row_positions,
};
use crate::dictionary::{DictSide, Dictionary, EntryRef, RowHandle, TracedWordRow};
use crate::token::{Token, class_of, pos};

#[derive(Clone, Copy, Debug)]
pub struct SelectionQuery<'a> {
    pub span: &'a [Token],
    pub surface: &'a str,
    pub source: Option<SelectionSource>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionSource {
    Base,
    LemmaPhrase,
    Gap,
}

impl SelectionSource {
    pub fn of_row(row: Option<RowHandle>) -> Option<Self> {
        row.map(|row| match row.side() {
            DictSide::Main => Self::Base,
            DictSide::Gap => Self::Gap,
        })
    }
}

impl From<SpanSource> for SelectionSource {
    fn from(source: SpanSource) -> Self {
        match source {
            SpanSource::Base => Self::Base,
            SpanSource::Gap => Self::Gap,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum SelectionBranch {
    Phrase,
    Word,
    LemmaPhrase,
    Gap,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum ModelVeto {
    PredicateRow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum NoRowReason {
    NoRowForHeadwordPos,
    NoGapDictionary,
    SourceUnknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Selection {
    Row { branch: SelectionBranch, row: RowHandle, gloss: String, veto: Option<ModelVeto> },
    HardBlocked(Vec<LookupGuard>),
    NoRow(NoRowReason),
}

impl Display for Selection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Row { branch, row, gloss, veto } => {
                write!(
                    formatter,
                    "sel=row:{}:{}:{}:{gloss}",
                    <&str>::from(branch),
                    row.layer().label(),
                    row.order()
                )?;
                match veto {
                    Some(veto) => write!(formatter, "\tveto={}", <&str>::from(veto)),
                    None => Ok(()),
                }
            }
            Self::HardBlocked(guards) => {
                let names: Vec<&str> = guards.iter().map(<&str>::from).collect();
                write!(formatter, "sel=hard:{}", names.join(","))
            }
            Self::NoRow(reason) => write!(formatter, "sel=none:{}", <&str>::from(reason)),
        }
    }
}

struct BranchRead {
    branch: SelectionBranch,
    row: RowHandle,
    gloss: String,
    blockers: Vec<LookupGuard>,
    veto: Option<ModelVeto>,
}

pub fn would_select(dictionary: &Dictionary, query: SelectionQuery<'_>) -> Selection {
    let SelectionQuery { span, surface, source } = query;
    let (Some(first), Some(last)) = (span.first(), span.last()) else {
        return Selection::NoRow(NoRowReason::NoRowForHeadwordPos);
    };
    let context = GuardContext {
        dictionary,
        span,
        first,
        last,
        word_role: WordRole::Open,
        span_known: OnceCell::new(),
        knows_word: Dictionary::trace_has_word_key,
    };
    let reads: Vec<BranchRead> = match source {
        Some(SelectionSource::Base) => base_reads(&context, surface),
        Some(SelectionSource::LemmaPhrase) => lemma_phrase_read(&context).into_iter().collect(),
        Some(SelectionSource::Gap) => gap_read(&context, surface).into_iter().collect(),
        None => return Selection::NoRow(NoRowReason::SourceUnknown),
    };
    let missing_gap = source == Some(SelectionSource::Gap) && !dictionary.has_gap();
    let no_row = if missing_gap {
        NoRowReason::NoGapDictionary
    } else {
        NoRowReason::NoRowForHeadwordPos
    };
    resolve(reads, no_row)
}

fn resolve(reads: Vec<BranchRead>, no_row: NoRowReason) -> Selection {
    if let Some(open) = reads.iter().find(|read| read.blockers.is_empty()) {
        return Selection::Row {
            branch: open.branch,
            row: open.row,
            gloss: open.gloss.clone(),
            veto: open.veto,
        };
    }
    let blocked = unique(reads.iter().flat_map(|read| read.blockers.iter().copied()));
    if blocked.is_empty() { Selection::NoRow(no_row) } else { Selection::HardBlocked(blocked) }
}

fn unique(blockers: impl Iterator<Item = LookupGuard>) -> Vec<LookupGuard> {
    let mut distinct = Vec::new();
    for blocker in blockers {
        if !distinct.contains(&blocker) {
            distinct.push(blocker);
        }
    }
    distinct
}

fn read_of(
    branch: SelectionBranch,
    entry: &EntryRef<'_>,
    blockers: impl Iterator<Item = LookupGuard>,
    veto: Option<ModelVeto>,
) -> Option<BranchRead> {
    Some(BranchRead {
        branch,
        row: entry.row?,
        gloss: entry.korean.to_owned(),
        blockers: unique(blockers),
        veto,
    })
}

fn base_reads(context: &GuardContext<'_>, surface: &str) -> Vec<BranchRead> {
    [
        phrase_read(context, surface, SelectionBranch::Phrase),
        word_read(context, surface),
        lemma_phrase_read(context),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn phrase_read(
    context: &GuardContext<'_>,
    surface: &str,
    branch: SelectionBranch,
) -> Option<BranchRead> {
    let dictionary = context.dictionary;
    let entry = dictionary.trace_phrase_row_of(surface)?;
    let place_phrase = !context.first.is(pos::NOUN_PROPER) && dictionary.is_place_phrase(surface);
    let phrase_preferred = word_path_excluded(context.first, context.span)
        || dictionary.trace_prefers_phrase(surface, headword_pos(context.span));
    if !place_phrase && !phrase_preferred {
        return None;
    }
    let blockers = failing_hard_guards(&PHRASE_BRANCH_CHECKS, context)
        .chain(failing_hard_guards(&[PREFIX_TAIL_CHECK], context))
        .chain(place_phrase.then_some(LookupGuard::PlacePhrase))
        .chain(unusable_gloss_guards(&entry, surface));
    read_of(branch, &entry, blockers, None)
}

fn word_read(context: &GuardContext<'_>, surface: &str) -> Option<BranchRead> {
    let traced = word_row_positions(context.span)
        .find_map(|pos| context.dictionary.trace_word_row_of(surface, pos))?;
    let blockers = failing_hard_guards(&WORD_BRANCH_CHECKS, context)
        .chain(failing_hard_guards(&[PREFIX_TAIL_CHECK], context))
        .chain(unusable_gloss_guards(&traced.entry, surface));
    read_of(SelectionBranch::Word, &traced.entry, blockers, predicate_row_veto(context, &traced))
}

fn gap_read(context: &GuardContext<'_>, surface: &str) -> Option<BranchRead> {
    let traced = context.dictionary.trace_gap_word_row_of(surface, &context.first.pos)?;
    let blockers = failing_hard_guards(&GAP_BRANCH_CHECKS, context)
        .chain(failing_hard_gap_row_guards(context, &traced.entry))
        .chain(unusable_gloss_guards(&traced.entry, surface));
    read_of(SelectionBranch::Gap, &traced.entry, blockers, predicate_row_veto(context, &traced))
}

fn lemma_phrase_read(context: &GuardContext<'_>) -> Option<BranchRead> {
    if !lemma_phrase_keys_differ(context.span) {
        return None;
    }
    let key: String = context.span.iter().map(compound_phrase_key).collect();
    phrase_read(context, &key, SelectionBranch::LemmaPhrase)
}

fn predicate_row_veto(context: &GuardContext<'_>, traced: &TracedWordRow<'_>) -> Option<ModelVeto> {
    let realised_as_noun = context.last.is(pos::SUFFIX_NOMINAL);
    let predicate_classes = pos::VERB.bits() | pos::ADJECTIVE.bits() | pos::AUX_VERB.bits();
    let predicate_row = class_of(traced.pos) & predicate_classes != 0;
    (predicate_row && !realised_as_noun).then_some(ModelVeto::PredicateRow)
}
