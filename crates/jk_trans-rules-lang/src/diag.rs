use crate::session::CompileSession;
use crate::syntax::SyntaxError;
use crate::unified::{FileError, Place};
use jk_trans_rules_ir::generate_ir::Origin as RuleOrigin;
use annotate_snippets::{Annotation, AnnotationKind, Element, Level, Origin, Renderer, Snippet};
use serde::Serialize;
use std::collections::HashMap;
use std::fmt::Write;
use std::ops::Range;
use std::path::Path;

#[derive(Clone, Debug, Serialize)]
pub struct Span {
    pub file: String,
    #[serde(skip_serializing_if = "is_whole_file")]
    pub line: usize,
    pub column: Option<usize>,
    pub field: String,
    pub offset: Option<usize>,
    pub len: usize,
    pub note: String,
    #[serde(skip)]
    pub file_only: bool,
}

fn is_whole_file(line: &usize) -> bool {
    *line == 0
}

impl Span {
    fn at(file: &str, line: usize, column: Option<usize>) -> Self {
        let file = file.to_string();
        let (field, note) = (String::new(), String::new());
        Span { file, line, column, field, offset: None, len: 0, note, file_only: false }
    }

    fn file_only(file: &str) -> Self {
        Span { file_only: true, ..Self::at(file, 0, None) }
    }

    fn excerpt_in<'a>(&self, sources: &[(&str, &'a str)]) -> Option<(&'a str, Range<usize>)> {
        if self.file_only {
            return None;
        }
        let (_, text) = sources.iter().find(|(path, _)| *path == self.file)?;
        Some((text, byte_range(text, self)?))
    }

    fn annotation<'a>(&self, primary: bool, range: Range<usize>) -> Annotation<'a> {
        let (kind, label) = if primary {
            (AnnotationKind::Primary, self.field.clone())
        } else {
            let label = format!("{} {}", self.field, self.note).trim().to_string();
            (AnnotationKind::Context, label)
        };
        kind.span(range).label(label)
    }

    fn unplaced(&self, primary: bool) -> Element<'_> {
        if primary && self.file_only {
            return Origin::path(&self.file).into();
        }
        if primary {
            let origin = Origin::path(&self.file).line(self.line);
            return match self.column {
                Some(column) => origin.char_column(column).into(),
                None => origin.into(),
            };
        }
        let note = format!("related {}:{} {} {}", self.file, self.line, self.field, self.note);
        Level::NOTE.message(note.trim_end().to_string()).into()
    }
}

#[derive(Default)]
struct Placed<'a> {
    excerpts: Vec<(&'a str, &'a str, Vec<Annotation<'a>>)>,
    unplaced: Vec<Element<'a>>,
}

impl<'a> Placed<'a> {
    fn add(&mut self, span: &'a Span, primary: bool, sources: &[(&str, &'a str)]) {
        let Some((text, range)) = span.excerpt_in(sources) else {
            self.unplaced.push(span.unplaced(primary));
            return;
        };
        let annotation = span.annotation(primary, range);
        match self.excerpts.iter_mut().find(|(path, _, _)| *path == span.file) {
            Some((_, _, annotations)) => annotations.push(annotation),
            None => self.excerpts.push((&span.file, text, vec![annotation])),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, PartialEq, Eq, Debug, strum::IntoStaticStr)]
pub enum ProofStatus {
    Proven,
    ConcreteCounterexample,
    AbstractCounterexample,
    AssumesContract,
    Unknown(String),
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub proof_status: ProofStatus,
    pub primary_span: Option<Span>,
    pub related_spans: Vec<Span>,
    pub rule_id: Option<String>,
    pub message: String,
    pub assumptions: Vec<String>,
}

#[derive(Serialize)]
struct DiagnosticJson<'a> {
    code: &'static str,
    severity: &'static str,
    proof_status: &'static str,
    unknown_reason: Option<&'a str>,
    primary_span: Option<&'a Span>,
    related_spans: &'a [Span],
    rule_id: Option<&'a str>,
    message: &'a str,
    assumptions: &'a [String],
}

#[derive(Clone, Copy)]
pub struct RowSite<'a> {
    pub id: &'a str,
    pub file: &'a str,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, Default)]
pub struct IdColumns(HashMap<(String, u32), u32>);

impl IdColumns {
    pub fn record(&mut self, file: &str, line: usize, column: usize) {
        self.0.insert((file.to_string(), line as u32), column as u32 + 1);
    }

    pub fn column_of(&self, origin: RuleOrigin<'_>) -> u32 {
        self.0.get(&(origin.file.to_string(), origin.line)).copied().unwrap_or(origin.column)
    }

    pub fn at_line(&self, file: &str, line: usize) -> Option<usize> {
        self.0.get(&(file.to_string(), line as u32)).map(|column| *column as usize)
    }

    pub fn site<'a>(&self, id: &'a str, origin: RuleOrigin<'a>) -> RowSite<'a> {
        RowSite { id, file: origin.file, line: origin.line, column: self.column_of(origin) }
    }

    pub fn span(&self, origin: RuleOrigin<'_>, len: usize) -> (usize, usize) {
        (self.column_of(origin) as usize - 1, len)
    }
}

impl RowSite<'_> {
    fn id_span(&self, field: &str, note: &str) -> Span {
        let column = Some(self.column as usize);
        let span = Span::at(self.file, self.line as usize, column);
        Span { field: field.to_string(), len: self.id.len(), note: note.to_string(), ..span }
    }
}

fn split_located(text: &str) -> Option<(&str, usize, &str)> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(found) = text[at..].find(':') {
        let colon = at + found;
        let digits = bytes[colon + 1..].iter().take_while(|byte| byte.is_ascii_digit()).count();
        let end = colon + 1 + digits;
        if digits > 0 && text[end..].starts_with(": ") {
            return Some((&text[..colon], text[colon + 1..end].parse().ok()?, &text[end + 2..]));
        }
        at = colon + 1;
    }
    None
}

fn parsed_span(head: &str, number: usize) -> Span {
    let file_and_line = head.rsplit_once(':');
    match file_and_line.and_then(|(file, line)| Some((file, line.parse().ok()?))) {
        Some((file, line)) => Span::at(file, line, Some(number)),
        None => Span::at(head, number, None),
    }
}

impl From<String> for Diagnostic {
    fn from(text: String) -> Self {
        Self::syntax(&text)
    }
}

impl From<SyntaxError> for Diagnostic {
    fn from(error: SyntaxError) -> Self {
        if error.line == 0 {
            return Self::plain_at(&error.file, 0, None, 0, &error.message);
        }
        let field = error.field.as_deref().unwrap_or("");
        Self::syntax_at(&error.file, error.line, Some(error.column), error.len, field, &error.message)
    }
}

impl From<FileError> for Diagnostic {
    fn from(error: FileError) -> Self {
        match error.place {
            Place::At(span) => {
                Self::plain_at(&error.path, span.line, Some(span.column + 1), span.len, &error.message)
            }
            Place::File => Self::plain_at(&error.path, 0, None, 0, &error.message),
        }
    }
}

pub fn all_of<E: Into<Diagnostic>>(errors: Vec<E>) -> Vec<Diagnostic> {
    errors.into_iter().map(Into::into).collect()
}

pub fn report<E: Into<Diagnostic>>(root: &Path, errors: Vec<E>) -> String {
    report_reading(&CompileSession::reader(root), errors)
}

pub fn report_reading<E: Into<Diagnostic>>(read: &dyn Fn(&str) -> Result<String, String>, errors: Vec<E>) -> String {
    let shown = |error: E| error.into().human_reading(|path| read(path).ok());
    errors.into_iter().map(shown).collect::<Vec<_>>().join("\n")
}

impl Diagnostic {
    pub fn syntax(text: &str) -> Self {
        let Some((head, number, rest)) = split_located(text) else {
            return Self::message_only(text);
        };
        Self { primary_span: Some(parsed_span(head, number)), ..Self::message_only(rest) }
    }

    fn message_only(message: &str) -> Self {
        Self {
            code: "syntax",
            severity: Severity::Error,
            proof_status: ProofStatus::Proven,
            primary_span: None,
            related_spans: Vec::new(),
            rule_id: None,
            message: message.to_string(),
            assumptions: Vec::new(),
        }
    }

    fn plain_at(file: &str, line: usize, column: Option<usize>, len: usize, message: &str) -> Self {
        if line == 0 {
            return Self { primary_span: Some(Span::file_only(file)), ..Self::message_only(message) };
        }
        Self::syntax_at(file, line, column, len, "", message)
    }

    pub fn shown_span(&self) -> Option<&Span> {
        self.primary_span.as_ref().filter(|span| !span.file_only)
    }

    pub fn proven_row(code: &'static str, site: RowSite<'_>, field: &str, message: String) -> Self {
        Self {
            code,
            severity: Severity::Error,
            proof_status: ProofStatus::Proven,
            primary_span: Some(site.id_span(field, "")),
            related_spans: Vec::new(),
            rule_id: Some(site.id.to_string()),
            message,
            assumptions: Vec::new(),
        }
    }

    pub fn shadow_row(code: &'static str, earlier: RowSite<'_>, later: RowSite<'_>) -> Self {
        let message = format!("unreachable row: earlier row {} takes all input of this row first", earlier.id);
        let mut diagnostic = Self::proven_row(code, later, "", message);
        diagnostic.related_spans.push(earlier.id_span("", "this row takes it first"));
        diagnostic
    }

    pub fn syntax_at(file: &str, line: usize, column: Option<usize>, len: usize, field: &str, message: &str) -> Self {
        let span = Span::at(file, line, column);
        let primary_span = Some(Span { field: field.to_string(), len, ..span });
        Self { primary_span, ..Self::message_only(message) }
    }

    fn title(&self) -> String {
        let mut title = String::new();
        if let Some(id) = &self.rule_id {
            let _ = write!(title, "{id}: ");
        }
        title.push_str(&self.message);
        title
    }

    fn level(&self) -> Level<'static> {
        match self.severity {
            Severity::Error => Level::ERROR,
            Severity::Warning => Level::WARNING,
            Severity::Info => Level::INFO,
        }
    }

    fn proof_note(&self) -> String {
        match &self.proof_status {
            ProofStatus::Unknown(reason) => format!("proof status: Unknown ({reason})"),
            status => format!("proof status: {}", <&str>::from(status)),
        }
    }

    fn trailing_notes(&self) -> impl Iterator<Item = String> + '_ {
        let proof = (self.code != "syntax").then(|| self.proof_note());
        let assumed = self.assumptions.iter().map(|assumption| format!("assumption: {assumption}"));
        proof.into_iter().chain(assumed)
    }

    pub fn human_reading(&self, read: impl Fn(&str) -> Option<String>) -> String {
        let span = self.primary_span.as_ref();
        let text = span.and_then(|span| read(&span.file));
        let cited = span.zip(text.as_deref()).map(|(span, text)| (span.file.as_str(), text));
        self.human(cited.as_slice())
    }

    pub fn human(&self, sources: &[(&str, &str)]) -> String {
        let shown = self.primary_span.as_ref();
        if self.code == "syntax" && shown.is_none() {
            return self.message.clone();
        }
        let mut placed = Placed::default();
        if let Some(span) = shown {
            placed.add(span, true, sources);
        }
        for span in &self.related_spans {
            placed.add(span, false, sources);
        }
        let excerpts = placed.excerpts.into_iter().map(|(path, text, annotations)| {
            Snippet::source(text).path(path).annotations(annotations)
        });
        let title = self.level().primary_title(self.title()).id(self.code);
        let mut group = title.elements(excerpts).elements(placed.unplaced);
        for note in self.trailing_notes() {
            group = group.element(Level::NOTE.message(note));
        }
        Renderer::plain().render(&[group])
    }

    pub fn json(&self) -> String {
        let unknown_reason = match &self.proof_status {
            ProofStatus::Unknown(reason) => Some(reason.as_str()),
            _ => None,
        };
        let view = DiagnosticJson {
            code: self.code,
            severity: self.severity.into(),
            proof_status: (&self.proof_status).into(),
            unknown_reason,
            primary_span: self.primary_span.as_ref(),
            related_spans: &self.related_spans,
            rule_id: self.rule_id.as_deref(),
            message: &self.message,
            assumptions: &self.assumptions,
        };
        serde_json::to_string(&view).expect("diagnostic fields are plain strings and numbers")
    }
}

fn byte_range(text: &str, span: &Span) -> Option<Range<usize>> {
    let start = text.split_inclusive('\n').take(span.line.checked_sub(1)?).map(str::len).sum::<usize>();
    let line = text[start..].split('\n').next().filter(|_| start < text.len())?;
    let line = line.strip_suffix('\r').unwrap_or(line);
    let Some(column) = span.column else {
        return Some(start..start + line.len());
    };
    let from = line.floor_char_boundary(column.saturating_sub(1));
    let to = line.ceil_char_boundary(from + span.len);
    Some(start + from..start + to)
}
