use jk_trans_rules_ir::limits::{MAX_RUN_CHOICE_DEPTH, MAX_VARIANTS};
use jk_trans_rules_ir::value_text::outside_quotes;

use crate::census;
use crate::syntax::{SyntaxError, split_words_out};
use crate::table_parse::{Piece, error_at};
use crate::table_rules::{ADJACENT_PREFIX, PEEK_PREFIX};

const ARM_SEPARATOR: char = '|';
const STEP_SEPARATOR: char = ';';
const LABEL_MARK: char = '#';
const ARM_OPEN: char = '[';
const ARM_CLOSE: char = ']';
const GROUP_OPEN: char = '(';
const GROUP_CLOSE: char = ')';
const REPEAT_OPEN: char = '{';
const OPTIONAL_REPEAT: &str = "{0,1}";
const ABSENT_LABEL: &str = "none";
const LABEL_JOIN: &str = ".";
const CLIP_CHARS: usize = 40;
const TAG_PREFIXES: [&str; 2] = [ADJACENT_PREFIX, PEEK_PREFIX];

const WINDOW_SHAPE: &str = "a Tokens(…) cell and a column alternative are `[cond ; cond …]` (with a name, `#name [cond ; cond …]`)";
const RUN_GROUP_MIXED: &str =
    "mixing `;` and `|` in one group is ambiguous: write column alternatives as `([a ; b] | [c])`, and a step after token alternatives as `((a | b) ; c)`";
const RUN_GROUP_REPEAT: &str = "the only repeat for a column group is `{0,1}` (an optional column). Use `{n,m}` only for a single token repeat";
const RUN_GROUP_TAG: &str = "`adj`·`peek`·`joined`·`until`·`has`·`ends` go on an inner step, not on a column group";
const RUN_GROUP_EMPTY: &str =
    "empty column alternative without a name. Write an empty alternative with a name as `#name []`, and write an optional column with `{0,1}` after the group (absent is the last alternative)";
const RUN_CELL_EMPTY: &str = "empty window. An alternative of a `Tokens(…)` cell needs at least one step (an empty alternative `#name []` is used only inside a column group)";
const RUN_WINDOW_EMPTY: &str = "this alternative expands to a window with no steps. Put a step outside the group or remove the empty alternative";
const RUN_GROUP_SINGLE: &str = "put `{0,1}` on a column group with only one alternative (write an always-present column without a group)";
const RUN_GROUP_LABELS: &str = "the column alternatives of this row must all have a `#name` or none";
const RUN_GROUP_LABEL_WORD: &str = "a column alternative name must be an [A-Za-z0-9_] word (it becomes the row ID tail)";

pub fn id_word(word: Piece, message: &str) -> Result<String, SyntaxError> {
    let lowered = word.text.to_ascii_lowercase();
    if lowered.is_empty() || !lowered.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(error_at(word, message));
    }
    Ok(lowered)
}

pub fn tag_error(mut error: SyntaxError, tag: Option<&str>) -> SyntaxError {
    if let Some(tag) = tag {
        error.message.push_str(&format!(" (alternative {tag})"));
    }
    error
}

enum RunItem<'p> {
    Step(Piece<'p>),
    Choice(RunChoice<'p>),
}

struct RunChoice<'p> {
    arms: Vec<RunArm<'p>>,
    optional: bool,
}

struct RunArm<'p> {
    label: Option<String>,
    at: Piece<'p>,
    items: Vec<RunItem<'p>>,
}

impl RunChoice<'_> {
    fn is_recorded(&self) -> bool {
        self.arms.len() > 1 || self.optional
    }

    fn count(&self) -> usize {
        let arms = self.arms.iter().map(|arm| count_run(&arm.items)).fold(0, usize::saturating_add);
        arms.saturating_add(usize::from(self.optional))
    }
}

fn choice_depth(choice: &RunChoice) -> usize {
    let arm_depth = |arm: &RunArm| arm.items.iter().map(item_depth).max().unwrap_or(0);
    1 + choice.arms.iter().map(arm_depth).max().unwrap_or(0)
}

fn item_depth(item: &RunItem) -> usize {
    match item {
        RunItem::Step(_) => 0,
        RunItem::Choice(choice) => choice_depth(choice),
    }
}

fn count_run(items: &[RunItem]) -> usize {
    let count = |item: &RunItem| match item {
        RunItem::Step(_) => 1,
        RunItem::Choice(choice) => choice.count(),
    };
    items.iter().map(count).fold(1, usize::saturating_mul)
}

struct Group<'p> {
    tagged: bool,
    inner: Piece<'p>,
    tail: Piece<'p>,
}

fn strip_tags(part: Piece) -> (bool, Piece) {
    let (mut tagged, mut body) = (false, part);
    while let Some(rest) = TAG_PREFIXES.iter().find_map(|prefix| body.strip_prefix(prefix)) {
        (tagged, body) = (true, rest);
    }
    (tagged, body)
}

fn matching_close(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (index, c) in outside_quotes(text) {
        match c {
            GROUP_OPEN | ARM_OPEN => depth += 1,
            GROUP_CLOSE | ARM_CLOSE => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return (c == GROUP_CLOSE).then_some(index);
        }
    }
    None
}

fn holds_run(inner: Piece) -> Result<bool, SyntaxError> {
    let arms = inner.text.starts_with(ARM_OPEN) || inner.text.starts_with(LABEL_MARK);
    Ok(arms || inner.split_top(STEP_SEPARATOR)?.len() > 1)
}

fn split_group(part: Piece) -> Result<Option<Group>, SyntaxError> {
    let (tagged, body) = strip_tags(part);
    if !body.text.starts_with(GROUP_OPEN) {
        return Ok(None);
    }
    let Some(close) = matching_close(body.text) else { return Ok(None) };
    let inner = body.slice(1, close).trim();
    let tail = body.slice(close + 1, body.text.len()).trim();
    Ok(holds_run(inner)?.then_some(Group { tagged, inner, tail }))
}

fn repeat_is_optional(tail: Piece) -> Result<bool, SyntaxError> {
    if tail.text.is_empty() {
        return Ok(false);
    }
    let compact: String = tail.text.split_whitespace().collect();
    if compact == OPTIONAL_REPEAT {
        return Ok(true);
    }
    Err(error_at(tail, RUN_GROUP_REPEAT))
}

fn parse_items(run: Piece, depth: usize) -> Result<Vec<RunItem>, SyntaxError> {
    run.split_top(STEP_SEPARATOR)?.into_iter().map(|part| parse_item(part, depth)).collect()
}

fn parse_item(part: Piece, depth: usize) -> Result<RunItem, SyntaxError> {
    let Some(group) = split_group(part)? else { return Ok(RunItem::Step(part)) };
    if depth >= MAX_RUN_CHOICE_DEPTH {
        return Err(error_at(part, format!("column groups are nested too deeply (max {MAX_RUN_CHOICE_DEPTH} levels)")));
    }
    let inner_depth = depth + 1;
    if group.tagged || !(group.tail.text.is_empty() || group.tail.text.starts_with(REPEAT_OPEN)) {
        return Err(error_at(part, RUN_GROUP_TAG));
    }
    let optional = repeat_is_optional(group.tail)?;
    let inner = group.inner;
    let bracketed = inner.text.starts_with(ARM_OPEN) || inner.text.starts_with(LABEL_MARK);
    let arms = if bracketed {
        let arm = |arm| parse_group_arm(arm, inner_depth);
        inner.split_top(ARM_SEPARATOR)?.into_iter().map(arm).collect::<Result<Vec<_>, _>>()?
    } else {
        if inner.split_top(ARM_SEPARATOR)?.len() > 1 {
            return Err(error_at(inner, RUN_GROUP_MIXED));
        }
        if !optional {
            return Err(error_at(part, RUN_GROUP_REPEAT));
        }
        vec![RunArm { label: None, at: inner, items: parse_items(inner, inner_depth)? }]
    };
    if arms.len() == 1 && !optional {
        return Err(error_at(part, RUN_GROUP_SINGLE));
    }
    Ok(RunItem::Choice(RunChoice { arms, optional }))
}

fn parse_arm(arm: Piece, depth: usize) -> Result<RunArm, SyntaxError> {
    let (label, body) = match arm.text.starts_with(LABEL_MARK) {
        true => {
            let (word, rest) = arm.slice(1, arm.text.len()).split_word();
            (Some(id_word(word, RUN_GROUP_LABEL_WORD)?), rest)
        }
        false => (None, arm),
    };
    if !(body.text.starts_with(ARM_OPEN) && body.text.ends_with(ARM_CLOSE)) {
        return Err(error_at(arm, WINDOW_SHAPE));
    }
    let run = body.slice(1, body.text.len() - 1);
    let items = if run.text.trim().is_empty() { Vec::new() } else { parse_items(run, depth)? };
    Ok(RunArm { label, at: arm, items })
}

fn parse_group_arm(arm: Piece, depth: usize) -> Result<RunArm, SyntaxError> {
    let parsed = parse_arm(arm, depth)?;
    if parsed.items.is_empty() && parsed.label.is_none() {
        return Err(error_at(arm, RUN_GROUP_EMPTY));
    }
    Ok(parsed)
}

fn parse_cell_arm(arm: Piece) -> Result<RunArm, SyntaxError> {
    let parsed = parse_arm(arm, 1)?;
    if parsed.items.is_empty() {
        return Err(error_at(arm, RUN_CELL_EMPTY));
    }
    Ok(parsed)
}

fn parse_cell(cell: Piece) -> Result<RunChoice, SyntaxError> {
    let arms = cell.split_top(ARM_SEPARATOR)?.into_iter().map(parse_cell_arm).collect::<Result<Vec<_>, _>>()?;
    Ok(RunChoice { arms, optional: false })
}

#[derive(Clone)]
struct Pick {
    label: Option<String>,
}

#[derive(Clone, Default)]
struct Outcome<'p> {
    steps: Vec<Piece<'p>>,
    picks: Vec<Pick>,
}

impl<'p> Outcome<'p> {
    fn joined(&self, next: &Outcome<'p>) -> Outcome<'p> {
        let steps = self.steps.iter().chain(&next.steps).copied().collect();
        let picks = self.picks.iter().chain(&next.picks).cloned().collect();
        Outcome { steps, picks }
    }

    fn append(&mut self, next: &Outcome<'p>) {
        self.steps.extend_from_slice(&next.steps);
        self.picks.extend(next.picks.iter().cloned());
    }
}

fn arm_outcomes<'p>(arm: &RunArm<'p>, recorded: bool) -> Vec<Outcome<'p>> {
    let own = recorded.then(|| Pick { label: arm.label.clone() });
    let mut outcomes = run_outcomes(&arm.items);
    if let Some(own) = own {
        for outcome in &mut outcomes {
            outcome.picks.insert(0, own.clone());
        }
    }
    outcomes
}

fn choice_outcomes<'p>(bases: Vec<Outcome<'p>>, choice: &RunChoice<'p>) -> Vec<Outcome<'p>> {
    let recorded = choice.is_recorded();
    let mut tails: Vec<Outcome<'p>> = choice.arms.iter().flat_map(|arm| arm_outcomes(arm, recorded)).collect();
    if choice.optional {
        tails.push(Outcome { steps: Vec::new(), picks: vec![Pick { label: Some(ABSENT_LABEL.to_string()) }] });
    }
    let mut outcomes = Vec::with_capacity(bases.len().saturating_mul(tails.len()));
    for mut base in bases {
        if let Some((last, others)) = tails.split_last() {
            outcomes.extend(others.iter().map(|tail| base.joined(tail)));
            base.append(last);
            outcomes.push(base);
        }
    }
    outcomes
}

fn run_outcomes<'p>(items: &[RunItem<'p>]) -> Vec<Outcome<'p>> {
    items.iter().fold(vec![Outcome::default()], |mut outcomes, item| match item {
        RunItem::Step(step) => {
            for outcome in &mut outcomes {
                outcome.steps.push(*step);
            }
            outcomes
        }
        RunItem::Choice(choice) => choice_outcomes(outcomes, choice),
    })
}

#[derive(Default)]
struct LabelTally<'p> {
    labelled: usize,
    first_unlabelled: Option<Piece<'p>>,
}

impl<'p> LabelTally<'p> {
    fn count_choice(&mut self, choice: &RunChoice<'p>) {
        for arm in &choice.arms {
            if choice.is_recorded() {
                match arm.label {
                    Some(_) => self.labelled += 1,
                    None => self.first_unlabelled = self.first_unlabelled.or(Some(arm.at)),
                }
            }
            self.count_run(&arm.items);
        }
    }

    fn count_run(&mut self, items: &[RunItem<'p>]) {
        for item in items {
            if let RunItem::Choice(choice) = item {
                self.count_choice(choice);
            }
        }
    }
}

fn clip(text: &str) -> String {
    let head: String = text.chars().take(CLIP_CHARS).collect();
    if head.len() < text.len() { format!("{head}…") } else { head }
}

#[derive(Clone)]
pub struct WindowVariant<'p> {
    pub column: usize,
    pub at: Piece<'p>,
    pub steps: Vec<Piece<'p>>,
}

#[derive(Clone, Default)]
pub struct RowVariant<'p> {
    windows: Vec<WindowVariant<'p>>,
    picks: Vec<Pick>,
}

impl<'p> RowVariant<'p> {
    pub fn window(&self, column: usize) -> Option<&WindowVariant<'p>> {
        self.windows.iter().find(|window| window.column == column)
    }

    fn step_texts(&self) -> Vec<Vec<String>> {
        let normal = |step: &Piece| {
            let words: Vec<&str> = split_words_out(step.text).into_iter().map(|(_, word)| word).collect();
            words.join(" ")
        };
        self.windows.iter().map(|window| window.steps.iter().map(normal).collect()).collect()
    }
}

pub struct RowVariants<'p> {
    pub variants: Vec<RowVariant<'p>>,
    labelled: bool,
}

impl RowVariants<'_> {
    fn name(&self, index: usize) -> String {
        if !self.labelled {
            return (index + 1).to_string();
        }
        let labels: Vec<&str> = self.variants[index].picks.iter().filter_map(|pick| pick.label.as_deref()).collect();
        labels.join(LABEL_JOIN)
    }

    pub fn suffix(&self, index: usize) -> Option<String> {
        (self.variants.len() > 1).then(|| self.name(index))
    }
}

fn labelled_row(parsed: &[(Piece, RunChoice)]) -> Result<bool, SyntaxError> {
    let mut tally = LabelTally::default();
    for (_, choice) in parsed {
        tally.count_choice(choice);
    }
    match (tally.labelled, tally.first_unlabelled) {
        (1.., Some(arm)) => Err(error_at(arm, format!("{RUN_GROUP_LABELS} (unnamed alternative: {})", clip(arm.text)))),
        (labelled, _) => Ok(labelled > 0),
    }
}

pub fn check_expansion(at: Piece, total: usize) -> Result<(), SyntaxError> {
    if total <= MAX_VARIANTS {
        return Ok(());
    }
    Err(error_at(at, format!("this row expands to {total} or more alternatives (max {MAX_VARIANTS}). Split the row")))
}

fn check_limit(parsed: &[(Piece, RunChoice)]) -> Result<(), SyntaxError> {
    let total = parsed.iter().map(|(_, choice)| choice.count()).fold(1, usize::saturating_mul);
    match parsed.first() {
        Some((cell, _)) => check_expansion(*cell, total),
        None => Ok(()),
    }
}

fn check_distinct(cell: Piece, row: &RowVariants) -> Result<(), SyntaxError> {
    let texts: Vec<Vec<Vec<String>>> = row.variants.iter().map(RowVariant::step_texts).collect();
    for (later, text) in texts.iter().enumerate() {
        if let Some(earlier) = texts[..later].iter().position(|seen| seen == text) {
            let message = format!("alternatives `{}` and `{}` expand to the same step sequence", row.name(earlier), row.name(later));
            return Err(error_at(cell, message));
        }
    }
    Ok(())
}

fn check_steps(row: &RowVariants) -> Result<(), SyntaxError> {
    for (index, variant) in row.variants.iter().enumerate() {
        if let Some(window) = variant.windows.iter().find(|window| window.steps.is_empty()) {
            return Err(error_at(window.at, format!("{RUN_WINDOW_EMPTY} (alternative {})", row.name(index))));
        }
    }
    Ok(())
}

fn record_run_limits(parsed: &[(Piece, RunChoice)], row: &RowVariants) {
    let at = || parsed.first().map_or_else(String::new, |(cell, _)| format!("{}:{}", cell.spot.file, cell.spot.line));
    let depth = parsed.iter().map(|(_, choice)| choice_depth(choice)).max().unwrap_or(0);
    let steps: usize = row.variants.iter().flat_map(|variant| &variant.windows).map(|window| window.steps.len()).sum();
    census::limit(census::RUN_CHOICE_DEPTH, depth, at);
    census::limit(census::RUN_VARIANTS, row.variants.len(), at);
    census::limit(census::RUN_STEPS, steps, at);
}

pub fn row_variants<'p>(cells: &[(usize, Piece<'p>)]) -> Result<RowVariants<'p>, SyntaxError> {
    let mut parsed = Vec::new();
    for &(_, cell) in cells {
        parsed.push((cell, parse_cell(cell)?));
    }
    let labelled = labelled_row(&parsed)?;
    check_limit(&parsed)?;
    let mut variants = vec![RowVariant::default()];
    for (&(column, _), (_, choice)) in cells.iter().zip(&parsed) {
        let recorded = choice.arms.len() > 1;
        let mut expanded = Vec::new();
        for mut base in variants {
            let mut placements = choice
                .arms
                .iter()
                .flat_map(|arm| arm_outcomes(arm, recorded).into_iter().map(move |outcome| (arm, outcome)))
                .peekable();
            while let Some((arm, outcome)) = placements.next() {
                let mut next = if placements.peek().is_some() { base.clone() } else { std::mem::take(&mut base) };
                next.windows.push(WindowVariant { column, at: arm.at, steps: outcome.steps });
                next.picks.extend(outcome.picks);
                expanded.push(next);
            }
        }
        variants = expanded;
    }
    let row = RowVariants { variants, labelled };
    check_steps(&row)?;
    record_run_limits(&parsed, &row);
    if let (Some((cell, _)), true) = (parsed.first(), row.variants.len() > 1) {
        check_distinct(*cell, &row)?;
    }
    Ok(row)
}
