use super::{Gaps, Marks, cond_hit};
use crate::token::Token;
use crate::token::joined_surface;
use jk_trans_rules_ir::table_ir::fixed::{AtomIR, BoundaryMark, JoinMode, StepIR, TestIR};

fn step_allows(step: &StepIR, tokens: &[Token], gaps: &Gaps, index: usize) -> bool {
    tokens.get(index).is_some_and(|token| cond_hit(&step.cond, Some(token))) && gaps.allows(step.adjacent, index)
}

fn run_text_hit(mode: JoinMode, texts: &[&str], joined: &str) -> bool {
    match mode {
        JoinMode::Run | JoinMode::Until => texts.contains(&joined),
        JoinMode::Has => texts.iter().any(|text| joined.contains(*text)),
        JoinMode::Ends => texts.iter().any(|text| joined.ends_with(*text)),
    }
}

fn repeat_run(step: &StepIR, tokens: &[Token], gaps: &Gaps, at: usize) -> Option<usize> {
    let mut count = 0;
    while count < usize::from(step.max) && step_allows(step, tokens, gaps, at + count) {
        count += 1;
    }
    if count < usize::from(step.min) {
        return None;
    }
    if let Some(join) = step.join {
        let joined = joined_surface(&tokens[at..at + count]);
        if !run_text_hit(join.mode, join.texts, &joined) {
            return None;
        }
    }
    Some(count)
}

fn until_run(step: &StepIR, texts: &[&str], tokens: &[Token], gaps: &Gaps, at: usize) -> Option<usize> {
    let mut joined = joined_surface(tokens.get(..at)?).into_owned();
    for count in 0..usize::from(step.max) {
        let token = tokens.get(at + count)?;
        joined.push_str(token.surface.as_ref());
        if count + 1 >= usize::from(step.min) && texts.contains(&joined.as_str()) {
            return gaps.allows(step.adjacent, at + count).then_some(count + 1);
        }
        if !step_allows(step, tokens, gaps, at + count) {
            return None;
        }
    }
    None
}

fn ends_line_alone(step: &StepIR) -> bool {
    step.cond.terms.iter().any(|term| matches!(term, [AtomIR { negated: false, test: TestIR::NoToken }]))
}

fn peek_width(step: &StepIR, tokens: &[Token], at: usize) -> Option<usize> {
    match tokens.get(at) {
        Some(token) => cond_hit(&step.cond, Some(token)).then_some(1),
        None => ends_line_alone(step).then_some(0),
    }
}

fn separated_at(tokens: &[Token], gaps: &Gaps, at: usize) -> bool {
    tokens.get(at).is_some() && gaps.gap_before(at)
}

fn mark_holds(
    mark: BoundaryMark,
    at: usize,
    tokens: &[Token],
    gaps: &Gaps,
    marks: &Marks,
) -> bool {
    match mark {
        BoundaryMark::Adjacent => !separated_at(tokens, gaps, at),
        BoundaryMark::Separated => separated_at(tokens, gaps, at),
        BoundaryMark::ContentEnd => marks.boundary_at(at).content_end,
        BoundaryMark::InsideFunction => !marks.boundary_at(at).content_end,
        BoundaryMark::SegmentStart(None) => {
            let here = marks.boundary_at(at);
            here.segment_start.is_some() || here.segment_end
        }
        BoundaryMark::SegmentStart(Some(kind)) => marks.boundary_at(at).segment_start == Some(kind),
        BoundaryMark::CueBefore(sentence_cue) => marks.cue_before(at, sentence_cue),
        BoundaryMark::NoCueBefore(sentence_cue) => !marks.cue_before(at, sentence_cue),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ZeroWidthMarks {
    Assumed,
    Checked,
}

pub(super) fn window_len(steps: &[StepIR], tokens: &[Token], gaps: &Gaps, marks: &Marks) -> Option<usize> {
    let consumed = walk_window(steps, tokens, gaps, marks, ZeroWidthMarks::Assumed)?;
    if steps.iter().any(|step| !step.peek && step.mark.is_some()) {
        walk_window(steps, tokens, gaps, marks, ZeroWidthMarks::Checked)
    } else {
        Some(consumed)
    }
}

fn walk_window(
    steps: &[StepIR],
    tokens: &[Token],
    gaps: &Gaps,
    marks: &Marks,
    zero_width: ZeroWidthMarks,
) -> Option<usize> {
    let mut at = 0;
    let mut consumed = 0;
    for step in steps {
        let marked = || step.mark.is_some_and(|mark| mark_holds(mark, at, tokens, gaps, marks));
        if step.peek {
            let width = match peek_width(step, tokens, at) {
                Some(width) => width,
                None if marked() => 0,
                None => return None,
            };
            at += width;
            continue;
        }
        if step.mark.is_some() {
            if zero_width == ZeroWidthMarks::Checked && !marked() {
                return None;
            }
            continue;
        }
        let matched = match step.join {
            Some(join) if join.mode == JoinMode::Until => until_run(step, join.texts, tokens, gaps, at)?,
            _ => repeat_run(step, tokens, gaps, at)?,
        };
        at += matched;
        consumed = at;
    }
    Some(consumed)
}
