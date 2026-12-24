use std::borrow::Cow;
use std::collections::HashSet;

use crate::form_set::FormSet;
use crate::value_text::{ValueFault, split_outside_quotes, written_value};

const ANY: &str = "*";
const LINE_END: &str = "END";
const TOKEN_SEPARATOR: &str = " ";
const CELL_SEPARATOR: &str = "/";
const ALTERNATIVE_SEPARATOR: &str = "|";
const AFTER_SEPARATOR: &str = ";";
const SUFFIX_MARK: char = '*';
const TRIGGER_LEMMA_MARK: char = '=';
const FORM_KIND_SEPARATOR: char = ':';
const NEGATION_MARK: char = '!';
const SEM_CLASS_MARK: &str = "sc=";
const CELL_COUNT: usize = 5;
const NEGATES_DECLARED: &str = "yes";
const EMPTY_ALTERNATIVE_MESSAGE: &str = "there is an empty alternative (write any value as `*`)";
const AFTER_LINE_END_MESSAGE: &str = "`END` is the end of the line, so no token can follow it";
const EMPTY_SUFFIX_MESSAGE: &str = "the suffix comparison value is empty";

#[derive(Debug)]
pub struct ForkFault<'a> {
    pub at: &'a str,
    pub message: String,
}

type Parsed<'a, T> = Result<T, ForkFault<'a>>;

fn fault<'a, T>(at: &'a str, message: impl Into<String>) -> Parsed<'a, T> {
    Err(ForkFault { at, message: message.into() })
}

#[derive(Debug, PartialEq)]
pub struct Cell<T> {
    pub negated: bool,
    pub alternatives: Vec<T>,
}

impl<T> Cell<T> {
    pub fn accepts(&self, matches: impl Fn(&T) -> bool) -> bool {
        self.alternatives.is_empty() || self.alternatives.iter().any(matches) != self.negated
    }
}

#[derive(Debug, Clone)]
pub struct Spelled<'a> {
    pub at: &'a str,
    pub text: Cow<'a, str>,
}

impl PartialEq for Spelled<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SurfaceTerm<'a> {
    Whole(Spelled<'a>),
    Suffix(Spelled<'a>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum LemmaTerm<'a> {
    Word(Spelled<'a>),
    Trigger { index: usize, at: &'a str },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FormTerm<'a> {
    pub at: &'a str,
    pub forms: FormSet,
}

#[derive(Debug, PartialEq)]
pub struct TokenCells<'a> {
    pub pos: Cell<&'a str>,
    pub form: Cell<FormTerm<'a>>,
    pub surface: Cell<SurfaceTerm<'a>>,
    pub lemma: Cell<LemmaTerm<'a>>,
    pub sem_class: Cell<&'a str>,
}

#[derive(Debug, PartialEq)]
pub enum AfterTerm<'a> {
    LineEnd,
    Token(TokenCells<'a>),
}

fn distinct<'a>(text: &'a str, separator: &'a str) -> Parsed<'a, Vec<&'a str>> {
    let mut spelled: HashSet<&str> = HashSet::new();
    let mut parts = Vec::new();
    for part in split_outside_quotes(text, separator) {
        if part.is_empty() {
            return fault(part, EMPTY_ALTERNATIVE_MESSAGE);
        }
        if !spelled.insert(part) {
            return fault(part, overlap_message(part));
        }
        parts.push(part);
    }
    Ok(parts)
}

fn overlap_message(part: &str) -> String {
    format!("alternative `{part}` overlaps")
}

fn keep_distinct<'a, T: PartialEq>(
    parts: Vec<&'a str>,
    term: impl Fn(&'a str) -> Parsed<'a, T>,
) -> Parsed<'a, Vec<T>> {
    let mut terms: Vec<T> = Vec::with_capacity(parts.len());
    for part in parts {
        let found = term(part)?;
        if terms.contains(&found) {
            return fault(part, overlap_message(part));
        }
        terms.push(found);
    }
    Ok(terms)
}

fn cell<'a, T: PartialEq>(text: &'a str, term: impl Fn(&'a str) -> Parsed<'a, T>) -> Parsed<'a, Cell<T>> {
    let (negated, body) = text.strip_prefix(NEGATION_MARK).map_or((false, text), |body| (true, body));
    if body == ANY {
        return if negated { fault(text, "`!*` is always false") } else { Ok(Cell { negated, alternatives: Vec::new() }) };
    }
    let alternatives = keep_distinct(distinct(body, ALTERNATIVE_SEPARATOR)?, term)?;
    Ok(Cell { negated, alternatives })
}

fn form_term(text: &str) -> Parsed<'_, FormTerm<'_>> {
    let forms = match text.split_once(FORM_KIND_SEPARATOR) {
        Some((category, kind)) => FormSet::of_category_kind(category, kind),
        None => FormSet::exact(text),
    };
    if forms.is_empty() { fault(text, format!("unknown conjugated form `{text}`")) } else { Ok(FormTerm { at: text, forms }) }
}

fn spelled<'a>(raw: &'a str, empty_message: &str) -> Parsed<'a, Spelled<'a>> {
    let text = match written_value(raw) {
        Ok(read) => read.text,
        Err(error) if error.fault == ValueFault::Empty => return fault(raw, empty_message),
        Err(error) => return Err(ForkFault { message: error.fault.message(), at: &raw[error.range] }),
    };
    if text.is_empty() {
        return fault(raw, empty_message);
    }
    Ok(Spelled { at: raw, text })
}

fn surface_term(text: &str) -> Parsed<'_, SurfaceTerm<'_>> {
    match text.strip_prefix(SUFFIX_MARK) {
        Some("") => fault(text, EMPTY_SUFFIX_MESSAGE),
        Some(suffix) => spelled(suffix, EMPTY_SUFFIX_MESSAGE).map(SurfaceTerm::Suffix),
        None if text.starts_with(TRIGGER_LEMMA_MARK) => fault(text, "a spelling cannot start with `=`"),
        None => spelled(text, EMPTY_ALTERNATIVE_MESSAGE).map(SurfaceTerm::Whole),
    }
}

fn lemma_term(text: &str) -> Parsed<'_, LemmaTerm<'_>> {
    match text.strip_prefix(TRIGGER_LEMMA_MARK).map(str::parse::<usize>) {
        Some(Ok(index)) if text[TRIGGER_LEMMA_MARK.len_utf8()..] == index.to_string() => {
            Ok(LemmaTerm::Trigger { index, at: text })
        }
        Some(_) => fault(text, "a trigger token number is written after `=`"),
        None => spelled(text, EMPTY_ALTERNATIVE_MESSAGE).map(LemmaTerm::Word),
    }
}

fn sem_class_cell(text: &str) -> Parsed<'_, Cell<&str>> {
    let negated = text.starts_with(NEGATION_MARK);
    let body = text.strip_prefix(NEGATION_MARK).unwrap_or(text);
    if body == ANY {
        return cell(text, Ok);
    }
    let Some(names) = body.strip_prefix(SEM_CLASS_MARK) else {
        return fault(text, format!("a sense class cell starts with `{SEM_CLASS_MARK}`"));
    };
    if names == ANY || names.starts_with(NEGATION_MARK) {
        return fault(names, format!("only class names are written after `{SEM_CLASS_MARK}`"));
    }
    cell(names, Ok).map(|named| Cell { negated, ..named })
}

fn token_cells(text: &str) -> Parsed<'_, TokenCells<'_>> {
    if text.is_empty() {
        return fault(text, "tokens are separated by one blank");
    }
    let mut cells: Vec<&str> = split_outside_quotes(text, CELL_SEPARATOR).collect();
    if cells.len() > CELL_COUNT {
        return fault(text, format!("more than {CELL_COUNT} token shape cells"));
    }
    if let Some(empty) = cells.iter().find(|cell| cell.is_empty()) {
        return fault(empty, "there is an empty cell (write any value as `*`)");
    }
    cells.resize(CELL_COUNT, ANY);
    Ok(TokenCells {
        pos: cell(cells[0], Ok)?,
        form: cell(cells[1], form_term)?,
        surface: cell(cells[2], surface_term)?,
        lemma: cell(cells[3], lemma_term)?,
        sem_class: sem_class_cell(cells[4])?,
    })
}

pub fn token_sequence(field: &str) -> Parsed<'_, Vec<TokenCells<'_>>> {
    split_outside_quotes(field, TOKEN_SEPARATOR).map(token_cells).collect()
}

fn after_term(text: &str) -> Parsed<'_, AfterTerm<'_>> {
    if text == LINE_END { Ok(AfterTerm::LineEnd) } else { token_cells(text).map(AfterTerm::Token) }
}

fn after_sequence(text: &str) -> Parsed<'_, Vec<AfterTerm<'_>>> {
    let mut terms = Vec::new();
    for part in split_outside_quotes(text, TOKEN_SEPARATOR) {
        if matches!(terms.last(), Some(AfterTerm::LineEnd)) {
            return fault(part, AFTER_LINE_END_MESSAGE);
        }
        terms.push(after_term(part)?);
    }
    Ok(terms)
}

pub fn after_sequences(field: &str) -> Parsed<'_, Vec<Vec<AfterTerm<'_>>>> {
    keep_distinct(distinct(field, AFTER_SEPARATOR)?, after_sequence)
}

pub fn exempt_ops(field: &str) -> Parsed<'_, Vec<&str>> {
    distinct(field, ALTERNATIVE_SEPARATOR)
}

pub fn negates(field: &str) -> Parsed<'_, bool> {
    if field == NEGATES_DECLARED { Ok(true) } else { fault(field, format!("only `{NEGATES_DECLARED}` is used")) }
}
