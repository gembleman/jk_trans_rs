use crate::census;
use crate::repeated_values::repeated_message;
use crate::syntax::{Spanned, SyntaxError};
use crate::syntax::column;
use jk_trans_rules_ir::value_text::{quoted_texts, split_outside_quotes, written_value};
use std::collections::HashSet;

pub(crate) const RESERVED_MARK_MESSAGE: &str = "U+E000 cannot be used in a condition (it is reserved as the literal end mark)";
pub(crate) const CELL_SEPARATOR_MESSAGE: &str = "a value cannot contain ` ; ` (the separator inside a cell)";
pub(crate) const QUOTED_PATTERN_MESSAGE: &str = "a quoted pattern reference cannot be used (remove the quotes and write `%name`)";
pub(crate) const CLASS_LITERAL_SPACE_MESSAGE: &str = "a character set literal cannot contain spaces";
pub(crate) const QUOTED_SPACE_MESSAGE: &str = "a condition value cannot contain spaces";
pub(crate) const SAME_EQUALS_MESSAGE: &str = "a column comparison puts `$` on both sides, as in `$s==$l` (an unquoted value cannot start with `=`)";
pub(crate) const EMPTY_LIST_MEMBER_MESSAGE: &str = "an empty value in a list (before or after `|`, or empty quotes) cannot be used";

fn err<T>(start: usize, len: usize, message: &str) -> Result<T, Spanned> {
    Err(Spanned::new(start, len, message))
}

pub(crate) fn quoted_operator_form(c: char) -> Option<&'static str> {
    match c {
        '|' => Some("quoted_pipe"),
        '^' => Some("quoted_caret"),
        '$' => Some("quoted_dollar"),
        '@' => Some("quoted_at"),
        '%' => Some("quoted_percent"),
        _ => None,
    }
}

pub(crate) fn note_quoted_forms(text: &str) {
    for segment in quoted_texts(text) {
        segment.chars().filter_map(quoted_operator_form).for_each(census::form);
    }
}

fn empty_member_span(at: usize, word: &str) -> (usize, usize) {
    if word.trim().is_empty() { (at.saturating_sub(1), 1) } else { (at, word.len()) }
}

pub fn lower_list(text: &str) -> Result<Vec<String>, Spanned> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut words = Vec::new();
    let mut seen = HashSet::new();
    for word in split_outside_quotes(text, "|") {
        let at = column(text, word);
        let trimmed = word.trim();
        let refused_empty = || {
            let (start, len) = empty_member_span(at, word);
            err(start, len, EMPTY_LIST_MEMBER_MESSAGE)
        };
        if trimmed.is_empty() {
            return refused_empty();
        }
        let member = written_value(trimmed).map_err(|error| {
            let start = column(text, trimmed) + error.range.start;
            Spanned::new(start, error.range.len(), error.fault.message())
        })?;
        note_quoted_forms(trimmed);
        if member.text.is_empty() {
            return refused_empty();
        }
        if !seen.insert(member.text.clone()) {
            return err(at, word.len(), &repeated_message(word.trim()));
        }
        words.push(member.text.into_owned());
    }
    Ok(words)
}

pub fn merge_adjacent(ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &(from, to) in ranges {
        match out.last_mut() {
            Some(last) if last.1 + 1 == from => last.1 = to,
            _ => out.push((from, to)),
        }
    }
    out
}

pub fn empty_line_message(name: Option<&str>) -> String {
    match name {
        Some(name) => format!("{name} is empty in this row"),
        None => "a line with an action is empty in this row".to_string(),
    }
}

pub const QUANTIFIED_ALTERNATIVE_MESSAGE: &str = "`?` and `*` repeats cannot be put on pattern alternatives (`%A | %B`)";

pub const NAMED_ALTERNATIVE_MESSAGE: &str = "a named context item cannot use pattern alternatives (a context item name refers to one item)";

pub fn empty_block_message(head: &str) -> String {
    format!("the {head} block is empty because all its items are none in this row")
}
pub const EMPTY_ALTERNATIVE: &str = "none";

pub const LONE_NONE_MESSAGE: &str = "`none` is used only as one variant of pattern alternatives (`%A | none`)";

pub const ALTERNATIVE_SHAPE_MESSAGE: &str = "pattern alternatives take the form `%A | %B` (a `|` standing alone between names)";

pub const DUPLICATE_NONE_MESSAGE: &str = "duplicate pattern alternative `none`";

pub const MIXED_ALTERNATIVE_MESSAGE: &str = "every word of pattern alternatives must be a pattern name (`%name`) or `none` (they cannot be mixed with conditions)";

pub const DUPLICATE_ALTERNATIVE_MESSAGE: &str = "duplicate pattern alternative name";

pub const DANGLING_BAR_MESSAGE: &str = "no pattern name after `|`";

#[derive(Clone, Copy, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum LeadPick {
    With,
    Without,
}

impl LeadPick {
    pub const ALL: [LeadPick; 2] = [LeadPick::With, LeadPick::Without];
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AltSite {
    Slot(usize),
    Item(usize, usize),
}

pub fn check_cell(file: &str, no: usize, span: (usize, usize), cell: &str) -> Result<(), SyntaxError> {
    if cell.contains(['\t', '\n', '\r']) {
        return Err(SyntaxError::new(file, no, span, format!("a value cannot contain tabs or line breaks: {cell:?}")));
    }
    Ok(())
}
