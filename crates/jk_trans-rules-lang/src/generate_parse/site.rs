use crate::unified::hir::TextOrigin;
use std::ops::Range;
use std::rc::Rc;

pub struct LineStarts(Vec<usize>);

impl LineStarts {
    pub fn of(text: &str) -> Rc<Self> {
        let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        Rc::new(LineStarts(starts))
    }

    fn position(&self, offset: usize) -> (usize, usize) {
        let line = self.0.partition_point(|&start| start <= offset).max(1);
        (line, offset - self.0[line - 1] + 1)
    }
}

#[derive(Clone)]
pub struct Site {
    origin: TextOrigin,
    starts: Rc<LineStarts>,
}

impl Site {
    pub fn new(origin: TextOrigin, starts: &Rc<LineStarts>) -> Self {
        Site { origin, starts: Rc::clone(starts) }
    }

    pub fn position(&self, text_at: usize) -> (usize, usize) {
        self.starts.position(self.origin.file_offset(text_at))
    }

    pub fn sub(&self, range: Range<usize>) -> Site {
        Site { origin: self.origin.sub(range), starts: Rc::clone(&self.starts) }
    }
}
