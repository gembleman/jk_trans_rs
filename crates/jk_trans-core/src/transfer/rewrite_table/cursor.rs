use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Back,
    Forward,
}

impl Dir {
    pub const fn beyond(self, at: i64) -> i64 {
        match self {
            Dir::Back => at - 1,
            Dir::Forward => at + 1,
        }
    }

    pub const fn index(self, len: usize, walked: usize) -> usize {
        match self {
            Dir::Back => len - 1 - walked,
            Dir::Forward => walked,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Skip {
    Nothing,
    VacantSlots,
    Unspoken,
}

pub const CONTEXT_SKIP: Skip = Skip::VacantSlots;
pub const SEQUENCE_SKIP: Skip = Skip::Nothing;

impl Skip {
    pub const fn unless_reading_vacant(self, reads_vacant: bool) -> Skip {
        if reads_vacant { Skip::Nothing } else { self }
    }

    fn passes(self, token: &Token) -> bool {
        match self {
            Skip::Nothing => false,
            Skip::VacantSlots => is_vacant_slot(token),
            Skip::Unspoken => is_unspoken(token),
        }
    }
}

pub fn is_vacant_slot(token: &Token) -> bool {
    token.is_slot() && token.is_vacant()
}

fn is_unspoken(token: &Token) -> bool {
    token.is_slot() || token.is_vacant()
}

pub fn next_live(tokens: &[Token], from: usize, skip: Skip) -> Option<usize> {
    let len = tokens.len();
    let at = settle_with(len, &|index| &tokens[index], from as i64, Dir::Forward, skip);
    (at < len as i64).then_some(at as usize)
}

pub fn prev_live(tokens: &[Token], before: usize, skip: Skip) -> Option<usize> {
    let len = tokens.len();
    let last = before.min(len) as i64 - 1;
    let at = settle_with(len, &|index| &tokens[index], last, Dir::Back, skip);
    usize::try_from(at).ok()
}

#[inline(always)]
pub fn settle_with<'t>(
    len: usize,
    token_at: &impl Fn(usize) -> &'t Token,
    at: i64,
    dir: Dir,
    skip: Skip,
) -> i64 {
    let mut at = at;
    if skip != Skip::Nothing {
        while let Ok(index) = usize::try_from(at)
            && index < len
            && skip.passes(token_at(index))
        {
            at = dir.beyond(at);
        }
    }
    at
}

#[inline(always)]
pub fn settle<L: Line + ?Sized>(tokens: &L, at: i64, dir: Dir, skip: Skip) -> i64 {
    settle_with(tokens.len(), &|index| tokens.token(index), at, dir, skip)
}

#[inline(always)]
pub fn settle_forward<L: Line + ?Sized>(tokens: &L, at: usize, skip: Skip) -> usize {
    settle(tokens, at as i64, Dir::Forward, skip) as usize
}

pub fn settle_offset<L: Line + ?Sized>(
    tokens: &L,
    start: usize,
    end: usize,
    relative: i32,
    skip: Skip,
) -> i64 {
    let raw = start as i64 + i64::from(relative);
    if relative >= 0 && raw < end as i64 {
        return raw;
    }
    let (dir, edge, steps) = if relative < 0 {
        (Dir::Back, start as i64 - 1, i64::from(relative).abs() - 1)
    } else {
        (Dir::Forward, end as i64, raw - end as i64)
    };
    let len = tokens.len() as i64;
    let mut at = settle(tokens, edge, dir, skip);
    let mut left = steps;
    while left > 0 {
        let exhausted = match dir {
            Dir::Back => at < 0,
            Dir::Forward => at >= len,
        };
        if exhausted {
            return at + left * dir.beyond(0);
        }
        at = settle(tokens, dir.beyond(at), dir, skip);
        left -= 1;
    }
    at
}

pub struct Eaten {
    pub begin: i64,
    pub end: i64,
    pub count: usize,
}

impl Eaten {
    pub fn first(&self) -> Option<usize> {
        (self.count > 0).then_some(self.begin as usize)
    }
}

#[inline(always)]
pub fn eat<L: Line + ?Sized>(
    tokens: &L,
    dir: Dir,
    skip: Skip,
    from: i64,
    limit: usize,
    mut accepts: impl FnMut(i64) -> bool,
) -> Eaten {
    let begin = settle(tokens, from, dir, skip);
    let (mut end, mut count) = (from, 0);
    while count < limit {
        let at = settle(tokens, end, dir, skip);
        if !accepts(at) {
            break;
        }
        end = dir.beyond(at);
        count += 1;
    }
    Eaten { begin, end, count }
}

pub fn cell_index_with<'t>(
    len: usize,
    token_at: &impl Fn(usize) -> &'t Token,
    start: usize,
    cells_read_vacant: &[bool],
    base: Skip,
) -> usize {
    if base == Skip::Nothing {
        return start + cells_read_vacant.len().saturating_sub(1);
    }
    let mut at = start as i64;
    for (walked, &reads_vacant) in cells_read_vacant.iter().enumerate() {
        let from = if walked == 0 { at } else { Dir::Forward.beyond(at) };
        let skip = base.unless_reading_vacant(reads_vacant);
        at = settle_with(len, token_at, from, Dir::Forward, skip);
    }
    at as usize
}
