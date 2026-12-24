use jk_trans_rules_ir::value_text::outside_quotes;

const RESERVED_NAMES: &[&str] = &[
    "rewrite", "stage", "mod", "use", "join", "left", "right", "anchor", "reject", "mark", "text", "list", "cond", "pattern", "adj", "ek", "el", "BOS",
    "EOS", "VACANT", "skip", "_", "copy", "blank", "retag", "token", "merge", "split", "lemma", "fresh", "inherit", "no_orth", "moved", "keep", "order",
    "none",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, strum::IntoStaticStr)]
pub enum CtxKind {
    #[strum(serialize = "left")]
    Left,
    #[strum(serialize = "right")]
    Right,
    #[strum(serialize = "reject left")]
    RejectLeft,
    #[strum(serialize = "reject right")]
    RejectRight,
    #[strum(serialize = "head")]
    Head,
    #[strum(serialize = "dep")]
    Dep,
    #[strum(serialize = "reject head")]
    RejectHead,
    #[strum(serialize = "reject dep")]
    RejectDep,
}

impl CtxKind {
    pub fn is_reject(self) -> bool {
        matches!(self, CtxKind::RejectLeft | CtxKind::RejectRight | CtxKind::RejectHead | CtxKind::RejectDep)
    }

    pub fn is_tree(self) -> bool {
        matches!(self, CtxKind::Head | CtxKind::Dep | CtxKind::RejectHead | CtxKind::RejectDep)
    }

    pub fn is_left(self) -> bool {
        matches!(self, CtxKind::Left | CtxKind::RejectLeft)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommonKind {
    List,
    Cond,
    Pattern,
}

#[derive(Clone)]
pub struct Spanned {
    pub start: usize,
    pub len: usize,
    pub message: String,
}

impl Spanned {
    pub fn new(start: usize, len: usize, message: impl Into<String>) -> Self {
        Spanned { start, len, message: message.into() }
    }

    pub fn shifted(self, by: usize) -> Self {
        Spanned { start: self.start + by, ..self }
    }

    pub fn respanned(self, start: usize, len: usize) -> Self {
        Spanned { start, len, ..self }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SyntaxError {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub len: usize,
    pub message: String,
    pub field: Option<String>,
    pub phase: Phase,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Unphased,
    Lower,
    TextCheck,
    Parse,
    Not,
    LeftCtx,
    RightCtx,
    Act,
    Mark,
    Anchor,
    Text,
    Left,
    Right,
    Row,
}

impl SyntaxError {
    pub fn new(file: &str, line: usize, (start, len): (usize, usize), message: impl Into<String>) -> Self {
        SyntaxError {
            file: file.to_string(),
            line,
            column: start + 1,
            len,
            message: message.into(),
            field: None,
            phase: Phase::Unphased,
        }
    }

    pub fn file_wide(file: &str, message: impl Into<String>) -> Self {
        SyntaxError { column: 0, ..Self::new(file, 0, (0, 0), message) }
    }

    pub fn in_phase(mut self, phase: Phase) -> Self {
        self.phase = phase;
        self
    }

    pub fn in_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }
}

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            0 => write!(f, "{}: {}", self.file, self.message),
            line => write!(f, "{}:{line}:{}: {}", self.file, self.column, self.message),
        }
    }
}

impl From<SyntaxError> for String {
    fn from(error: SyntaxError) -> Self {
        error.to_string()
    }
}

#[derive(Clone, Default)]
pub struct SyntaxErrors(pub Vec<SyntaxError>);

impl SyntaxErrors {
    pub fn collect<T>(&mut self, result: Result<T, impl Into<SyntaxErrors>>) -> Option<T> {
        result.map_err(|error| self.0.extend(error.into().0)).ok()
    }

    pub fn into_result(self) -> Result<(), SyntaxErrors> {
        if self.0.is_empty() { Ok(()) } else { Err(self) }
    }
}

impl From<SyntaxError> for SyntaxErrors {
    fn from(error: SyntaxError) -> Self {
        SyntaxErrors(vec![error])
    }
}

impl std::fmt::Display for SyntaxErrors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (at, error) in self.0.iter().enumerate() {
            if at > 0 {
                f.write_str("\n")?;
            }
            error.fmt(f)?;
        }
        Ok(())
    }
}

impl From<SyntaxErrors> for String {
    fn from(errors: SyntaxErrors) -> Self {
        errors.to_string()
    }
}

pub fn line_span(source: &str, range: &std::ops::Range<usize>) -> (usize, (usize, usize)) {
    let before = &source[..range.start];
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    (before.matches('\n').count() + 1, (range.start - line_start, range.len()))
}

pub fn column(raw: &str, part: &str) -> usize {
    part.as_ptr() as usize - raw.as_ptr() as usize
}

pub fn word_rest(text: &str) -> (&str, &str) {
    match text.split_once(char::is_whitespace) {
        Some((head, rest)) => (head, rest.trim_start()),
        None => (text, &text[text.len()..]),
    }
}

pub fn find_out(text: &str, pat: &str) -> Option<usize> {
    outside_quotes(text).map(|(index, _)| index).find(|&index| text[index..].starts_with(pat))
}

pub fn split_words_out(text: &str) -> Vec<(usize, &str)> {
    let mut words = Vec::new();
    let mut from = 0;
    let gaps = outside_quotes(text).filter(|(_, c)| c.is_whitespace());
    for (index, c) in gaps.chain(std::iter::once((text.len(), ' '))) {
        if index > from {
            words.push((from, &text[from..index]));
        }
        from = index + c.len_utf8();
    }
    words
}

pub fn split_atom(atom: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    for (index, c) in outside_quotes(atom) {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ':' if depth == 0 => return Some((&atom[..index], &atom[index + 1..])),
            _ => {}
        }
    }
    None
}

pub fn is_ident(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|first| first.is_alphabetic() || first == '_') && chars.all(|c| c.is_alphanumeric() || c == '_') && !RESERVED_NAMES.contains(&text)
}

pub fn split_name(head: &str) -> (Option<&str>, &str) {
    match head.split_once(':') {
        Some((name, after)) if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') && (after.is_empty() || after.starts_with(char::is_whitespace)) => {
            (Some(name), after.trim_start())
        }
        _ => (None, head),
    }
}
