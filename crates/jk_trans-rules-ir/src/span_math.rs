use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Consumed(NonZeroU32);

impl Consumed {
    pub fn new(n: usize, remaining: usize) -> Option<Self> {
        let count = NonZeroU32::new(u32::try_from(n).ok()?)?;
        (n <= remaining).then_some(Self(count))
    }

    pub fn get(self) -> usize {
        self.0.get() as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenRange {
    from: usize,
    to: usize,
}

impl TokenRange {
    pub fn new(from: usize, to: usize, len: usize) -> Option<Self> {
        (from <= to && to <= len).then_some(Self { from, to })
    }

    pub fn from(self) -> usize {
        self.from
    }

    pub fn to(self) -> usize {
        self.to
    }
}

pub fn ordered_disjoint(ranges: &[TokenRange], floor: usize) -> bool {
    let mut previous_end = floor;
    ranges.iter().all(|range| {
        let ordered = range.from >= previous_end;
        previous_end = range.to;
        ordered
    })
}

pub fn back(end: usize, n: usize, floor: usize) -> Option<usize> {
    end.checked_sub(n).filter(|&start| start >= floor)
}
