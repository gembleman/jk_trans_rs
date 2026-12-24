use super::*;

#[derive(Clone, Copy)]
pub(super) struct CellSpan<'t> {
    pub(super) cell: &'t RuleCell,
    pub(super) start: usize,
    pub(super) end: usize,
}

impl<'t> From<&'t RuleCell> for CellSpan<'t> {
    fn from(cell: &'t RuleCell) -> Self {
        CellSpan { cell, start: 0, end: cell.len() }
    }
}

impl<'t> CellSpan<'t> {
    pub(super) fn text(self) -> &'t str {
        &self.cell.text[self.start..self.end]
    }

    pub(super) fn len(self) -> usize {
        self.end - self.start
    }

    pub(super) fn position(self, offset: usize) -> (usize, usize) {
        self.cell.position(self.start + offset)
    }

    pub(super) fn line(self) -> usize {
        self.position(0).0
    }

    pub(super) fn column(self) -> usize {
        self.position(0).1
    }

    pub(super) fn file(self) -> SourceId {
        SourceId(self.cell.file)
    }

    pub(super) fn key(self) -> (u32, u32, usize, usize) {
        (self.cell.file, self.cell.id, self.start, self.end)
    }

    pub(super) fn part(self, part: &str) -> CellSpan<'t> {
        let offset = part.as_ptr() as usize - self.cell.text.as_ptr() as usize;
        assert!(offset >= self.start && offset + part.len() <= self.end, "piece is outside the parent range");
        CellSpan { cell: self.cell, start: offset, end: offset + part.len() }
    }
}

pub(super) trait AsSpan {
    fn span(&self) -> CellSpan<'_>;
}

impl AsSpan for RuleCell {
    fn span(&self) -> CellSpan<'_> {
        CellSpan::from(self)
    }
}

impl AsSpan for ActCell {
    fn span(&self) -> CellSpan<'_> {
        CellSpan::from(&self.cell)
    }
}
