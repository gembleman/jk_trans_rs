use std::borrow::Cow;
use std::iter::{Copied, Enumerate};
use std::slice::Iter;

pub(super) const OFFSET_BYTES: usize = 4;
pub(super) const VALUE_BYTES: usize = 8;
const MAX_SPARSE_CLASSES: usize = u8::MAX as usize;

pub(super) enum Cells {
    Dense(Box<[f64]>),
    Sparse(SparseCells),
}

pub(super) struct SparseCells {
    offsets: Cow<'static, [u8]>,
    classes: Cow<'static, [u8]>,
    values: Cow<'static, [u8]>,
}

pub(super) enum RowCells<'a> {
    Dense(Enumerate<Copied<Iter<'a, f64>>>),
    Sparse(SparseRow<'a>),
}

pub(super) struct SparseRow<'a> {
    classes: Iter<'a, u8>,
    values: Iter<'a, [u8; VALUE_BYTES]>,
}

fn decode_count(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes.try_into().unwrap()) as usize
}

fn decode_value(bytes: &[u8]) -> f64 {
    f64::from_le_bytes(bytes.try_into().unwrap())
}

fn push_offset(offsets: &mut Vec<u8>, stored: usize) -> Result<(), String> {
    let offset = u32::try_from(stored).map_err(|_| "stored cell count exceeds the u32 range".to_owned())?;
    offsets.extend_from_slice(&offset.to_le_bytes());
    Ok(())
}

impl Cells {
    pub(super) fn dense_from_rows<'r>(rows: impl Iterator<Item = &'r [f64]>) -> Self {
        Self::Dense(rows.flatten().map(|&cell| if cell.is_nan() { 0.0 } else { cell }).collect())
    }

    pub(super) fn sparse_from_rows<'r>(
        width: usize,
        rows: impl ExactSizeIterator<Item = &'r [f64]>,
    ) -> Result<Self, String> {
        if width > MAX_SPARSE_CLASSES {
            return Err(format!(
                "a multiclass model may have at most {MAX_SPARSE_CLASSES} classes: {width}"
            ));
        }
        let mut offsets = Vec::with_capacity((rows.len() + 1) * OFFSET_BYTES);
        let mut classes = Vec::new();
        let mut values = Vec::new();
        push_offset(&mut offsets, 0)?;
        for row in rows {
            for (class, value) in row.iter().enumerate().filter(|(_, value)| !value.is_nan()) {
                classes.push(class as u8);
                values.extend_from_slice(&value.to_le_bytes());
            }
            push_offset(&mut offsets, classes.len())?;
        }
        Ok(Self::Sparse(SparseCells {
            offsets: Cow::Owned(offsets),
            classes: Cow::Owned(classes),
            values: Cow::Owned(values),
        }))
    }

    pub(super) fn row(&self, index: usize, width: usize) -> RowCells<'_> {
        match self {
            Self::Dense(cells) => {
                RowCells::Dense(cells[index * width..(index + 1) * width].iter().copied().enumerate())
            }
            Self::Sparse(cells) => RowCells::Sparse(cells.row(index)),
        }
    }
}

impl SparseCells {
    pub(super) fn from_parts(
        width: usize,
        offsets: &'static [u8],
        classes: &'static [u8],
        values: &'static [u8],
    ) -> Option<Self> {
        let cells = Self {
            offsets: Cow::Borrowed(offsets),
            classes: Cow::Borrowed(classes),
            values: Cow::Borrowed(values),
        };
        cells.is_consistent(width).then_some(cells)
    }

    pub(super) fn parts(&self) -> (&[u8], &[u8], &[u8]) {
        (&self.offsets, &self.classes, &self.values)
    }

    fn features(&self) -> usize {
        self.offsets.len() / OFFSET_BYTES - 1
    }

    fn offset(&self, index: usize) -> usize {
        let start = index * OFFSET_BYTES;
        decode_count(&self.offsets[start..start + OFFSET_BYTES])
    }

    fn row(&self, index: usize) -> SparseRow<'_> {
        let start = self.offset(index);
        let end = self.offset(index + 1);
        SparseRow {
            classes: self.classes[start..end].iter(),
            values: self.values[start * VALUE_BYTES..end * VALUE_BYTES].as_chunks().0.iter(),
        }
    }

    fn has_offset_table(&self) -> bool {
        !self.offsets.is_empty() && self.offsets.len().is_multiple_of(OFFSET_BYTES)
    }

    fn has_value_per_class(&self) -> bool {
        self.classes.len().checked_mul(VALUE_BYTES) == Some(self.values.len())
    }

    fn offsets_cover_cells(&self) -> bool {
        self.offset(0) == 0
            && self.offset(self.features()) == self.classes.len()
            && (0..self.features()).all(|index| self.offset(index) <= self.offset(index + 1))
    }

    fn classes_ascend_below(&self, index: usize, width: usize) -> bool {
        let classes = &self.classes[self.offset(index)..self.offset(index + 1)];
        classes.windows(2).all(|pair| pair[0] < pair[1])
            && classes.last().is_none_or(|&last| usize::from(last) < width)
    }

    fn is_consistent(&self, width: usize) -> bool {
        width <= MAX_SPARSE_CLASSES
            && self.has_offset_table()
            && self.has_value_per_class()
            && self.offsets_cover_cells()
            && (0..self.features()).all(|index| self.classes_ascend_below(index, width))
            && self
                .values
                .as_chunks::<VALUE_BYTES>()
                .0
                .iter()
                .all(|value| decode_value(value).is_finite())
    }
}

impl Iterator for RowCells<'_> {
    type Item = (usize, f64);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Dense(cells) => cells.next(),
            Self::Sparse(cells) => cells.next(),
        }
    }
}

impl Iterator for SparseRow<'_> {
    type Item = (usize, f64);

    fn next(&mut self) -> Option<Self::Item> {
        let class = usize::from(*self.classes.next()?);
        Some((class, decode_value(self.values.next()?)))
    }
}
