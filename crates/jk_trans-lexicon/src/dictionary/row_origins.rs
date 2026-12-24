#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceLine<'a> {
    pub file: &'a str,
    pub line: usize,
}

#[derive(Clone, Copy, Debug)]
struct RowOrigin {
    file: u32,
    line: u32,
}

#[derive(Clone, Debug)]
pub struct RowOrigins {
    first_order: u32,
    files: Vec<Box<str>>,
    rows: Vec<RowOrigin>,
}

impl RowOrigins {
    pub(super) fn starting_at(first_order: u32) -> Self {
        Self { first_order, files: vec![Box::from("")], rows: Vec::new() }
    }

    pub(super) fn begin_file(&mut self, name: &str) {
        self.files.push(name.into());
    }

    pub(super) fn record(&mut self, order: u32, line: usize) {
        debug_assert_eq!((order - self.first_order) as usize, self.rows.len());
        let file = u32::try_from(self.files.len() - 1).expect("too many source files");
        let line = u32::try_from(line).expect("source file has too many lines");
        self.rows.push(RowOrigin { file, line });
    }

    pub(super) fn get(&self, order: u32) -> Option<SourceLine<'_>> {
        let origin = self.rows.get(order.checked_sub(self.first_order)? as usize)?;
        Some(SourceLine { file: &self.files[origin.file as usize], line: origin.line as usize })
    }
}
