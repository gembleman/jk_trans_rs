use super::*;

pub(super) type Located<T> = Result<T, SyntaxError>;

pub(super) fn fail<T>(start: usize, len: usize, message: impl Into<String>) -> Result<T, Spanned> {
    Err(Spanned::new(start, len, message))
}

pub(super) fn lower_error(file: &str, line: usize, range: (usize, usize), message: impl Into<String>) -> SyntaxError {
    SyntaxError::new(file, line, range, message).in_phase(Phase::Lower)
}

pub(super) fn site_error(names: &SourceNames, site: &Site, message: impl Into<String>) -> SyntaxError {
    lower_error(names.file_name(site.file), site.line, (site.column, site.len), message)
}

pub(super) fn cell_error(names: &SourceNames, span: CellSpan, message: impl Into<String>) -> SyntaxError {
    lower_error(names.file_name(span.file()), span.line(), (span.column(), span.len()), message)
}

pub(super) fn inside_cell_error(names: &SourceNames, span: CellSpan, Spanned { start, len, message }: Spanned) -> SyntaxError {
    let (line, column) = span.position(start);
    lower_error(names.file_name(span.file()), line, (column, len), message)
}

pub(super) fn spot(file: &str, line: usize, column: usize, len: usize, message: impl Into<String>) -> SyntaxError {
    SyntaxError::new(file, line, (column, len), message)
}

pub(super) fn ctx_phase(kind: CtxKind) -> Phase {
    match kind {
        CtxKind::RejectLeft | CtxKind::RejectRight | CtxKind::RejectHead | CtxKind::RejectDep => Phase::Not,
        CtxKind::Left => Phase::LeftCtx,
        CtxKind::Right | CtxKind::Head | CtxKind::Dep => Phase::RightCtx,
    }
}

pub(super) fn act_field(from: usize, to: usize) -> String {
    format!("act {}", if from == to { from.to_string() } else { format!("{from}..{to}") })
}
