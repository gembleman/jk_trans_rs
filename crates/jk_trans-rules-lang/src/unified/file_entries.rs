use super::error::{Result, UnifiedError};
use super::hir::NameList;

pub struct SourceLines<'s>(Vec<&'s str>);

impl<'s> SourceLines<'s> {
    pub fn new(source: &'s str) -> Self {
        SourceLines(source.lines().collect())
    }

    fn text(&self, line: usize) -> &'s str {
        self.0.get(line.wrapping_sub(1)).copied().unwrap_or("")
    }

    pub fn indent_of(&self, line: usize) -> usize {
        let text = self.text(line);
        text.len() - text.trim_start().len()
    }

    pub fn column_of(&self, line: usize) -> usize {
        self.indent_of(line) + 1
    }
}

pub fn reject_stable_module(decl: &NameList) -> Result<()> {
    if decl.is_stable() {
        let message = format!("only mod·table items come directly under a file: `{}`", decl.keyword.text);
        return Err(UnifiedError::at(decl.head(), message));
    }
    Ok(())
}
