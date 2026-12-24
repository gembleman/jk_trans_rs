use super::hir::Clause;
use super::lexer::{find_top, first_word, top_mask};
use crate::act_grammar::{TargetList, target_list};
use crate::census;
use crate::syntax::find_out;

const ARROW: &str = "=>";
const ARROW_SEPARATOR: &str = " => ";
const UNFINISHED_ARROW: &str = " =>";
const GUARD_KEYWORD: &str = " if ";
const MARK_WORD: &str = "mark";

pub(super) enum ClausePlan {
    Mark,
    Line(Clause),
}

pub(super) enum ClauseError {
    NoArrow,
    ArrowSpacing,
    NoRefList,
    NoAction,
    SecondArrow,
    EmptyGuard,
}

impl ClauseError {
    pub(super) fn message(&self) -> &'static str {
        match self {
            ClauseError::NoArrow => "an action line is `ref => action` or `mark ref mark`",
            ClauseError::ArrowSpacing => "put a space on both sides of `=>`",
            ClauseError::NoRefList => "before `=>` is a ref list or `ref if cond`",
            ClauseError::NoAction => "no action after `=>`",
            ClauseError::SecondArrow => "more than one ` => ` in a line",
            ClauseError::EmptyGuard => "no condition after `if`",
        }
    }
}

pub(super) struct ClauseCut<'a> {
    pub head: &'a str,
    pub act: &'a str,
}

pub(super) struct ActHead<'a> {
    pub refs: &'a str,
    pub list: TargetList,
    pub guard: Option<&'a str>,
}

fn is_mark_clause(clause: &str) -> bool {
    first_word(clause) == MARK_WORD && clause.split_whitespace().count() > 1
}

fn top_level_arrow(clause: &str) -> bool {
    top_mask(clause).is_ok_and(|mask| find_top(clause, &mask, ARROW).is_some())
}

fn spaced_arrow(text: &str) -> Option<usize> {
    find_out(text, ARROW_SEPARATOR)
}

pub(super) fn has_spaced_arrow(text: &str) -> bool {
    spaced_arrow(text).is_some()
}

pub(super) fn classify(clause: &Clause) -> Result<ClausePlan, ClauseError> {
    if is_mark_clause(&clause.text) {
        census::act(census::ACT_ORIGIN, "clause_mark");
        return Ok(ClausePlan::Mark);
    }
    census::origin(&census::CLAUSE_ORIGIN, &clause.text);
    if !top_level_arrow(&clause.text) {
        return Err(ClauseError::NoArrow);
    }
    census::act(census::ACT_ORIGIN, "clause_arrow");
    Ok(ClausePlan::Line(clause.clone()))
}

fn no_action() -> ClauseError {
    census::act(census::ACT_BUILD, "clause_error_no_action");
    ClauseError::NoAction
}

pub(super) fn cut_arrowed_clause(body: &str) -> Result<ClauseCut<'_>, ClauseError> {
    let Some(at) = spaced_arrow(body) else {
        return Err(if body.ends_with(UNFINISHED_ARROW) { no_action() } else { ClauseError::ArrowSpacing });
    };
    let act = body[at + ARROW_SEPARATOR.len()..].trim_start();
    if act.is_empty() {
        return Err(no_action());
    }
    if has_spaced_arrow(act) {
        census::act(census::ACT_BUILD, "clause_error_second_arrow");
        return Err(ClauseError::SecondArrow);
    }
    Ok(ClauseCut { head: body[..at].trim_end(), act })
}

fn ref_list(refs: &str) -> Option<TargetList> {
    let list = target_list(refs);
    list.is_ref_list().then_some(list)
}

pub(super) fn cut_act_head(head: &str) -> Result<ActHead<'_>, ClauseError> {
    let guarded = find_out(head, GUARD_KEYWORD).and_then(|at| {
        let refs = head[..at].trim_end();
        ref_list(refs).map(|list| (refs, list, head[at + GUARD_KEYWORD.len()..].trim()))
    });
    match guarded {
        Some((_, _, "")) => Err(ClauseError::EmptyGuard),
        Some((refs, list, guard)) => Ok(ActHead { refs, list, guard: Some(guard) }),
        None => ref_list(head).map(|list| ActHead { refs: head, list, guard: None }).ok_or(ClauseError::NoRefList),
    }
}
