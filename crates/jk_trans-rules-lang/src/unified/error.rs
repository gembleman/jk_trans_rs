use std::fmt;

use crate::syntax::SyntaxError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub column: usize,
    pub len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    File,
    At(Span),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnifiedError {
    pub place: Place,
    pub message: String,
}

impl UnifiedError {
    pub fn at(span: Span, message: impl Into<String>) -> Self {
        UnifiedError { place: Place::At(span), message: message.into() }
    }

    pub fn whole_file(message: impl Into<String>) -> Self {
        UnifiedError { place: Place::File, message: message.into() }
    }

    pub fn in_file(self, path: &str) -> FileError {
        FileError { path: path.to_string(), place: self.place, message: self.message }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileError {
    pub path: String,
    pub place: Place,
    pub message: String,
}

impl FileError {
    pub(crate) fn into_syntax(self) -> SyntaxError {
        match self.place {
            Place::At(span) => SyntaxError::new(&self.path, span.line, (span.column, span.len), self.message),
            Place::File => SyntaxError::file_wide(&self.path, self.message),
        }
    }
}

impl fmt::Display for UnifiedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.place {
            Place::At(span) => write!(f, "{}:{}: {}", span.line, span.column + 1, self.message),
            Place::File => f.write_str(&self.message),
        }
    }
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.place {
            Place::At(span) => write!(f, "{}:{}:{}: {}", self.path, span.line, span.column + 1, self.message),
            Place::File => write!(f, "{}: {}", self.path, self.message),
        }
    }
}

impl From<UnifiedError> for String {
    fn from(error: UnifiedError) -> Self {
        error.to_string()
    }
}

impl From<FileError> for String {
    fn from(error: FileError) -> Self {
        error.to_string()
    }
}

impl std::error::Error for UnifiedError {}

impl std::error::Error for FileError {}

pub type Result<T> = std::result::Result<T, UnifiedError>;

pub fn not_lowered(span: Span, what: &str) -> UnifiedError {
    UnifiedError::at(span, format!("{what}: not lowered yet (L0 only parses, no runtime)"))
}
