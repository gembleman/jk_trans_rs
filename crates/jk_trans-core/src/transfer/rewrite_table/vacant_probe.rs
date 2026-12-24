use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Range;

use super::matcher::Line;
use crate::dictionary::Dictionary;
use crate::effects::{self, boundary};
use crate::runtime_env;
use crate::token::{Token, pos};

pub(crate) const EXAMPLES_PER_KEY: usize = 2;
pub(crate) const EXAMPLE_ATTEMPTS_PER_KEY: u64 = 16;
const WINDOW_RADIUS: usize = 5;
const WINDOW_OPEN: char = '⟦';
const WINDOW_CLOSE: char = '⟧';
const BYTE_ORDER_MARK: char = '\u{feff}';
const HEADER_PREFIX: &str = "rule\trole\ttraversal\tpolarity\tcell\tmatched\tkind\tcount";

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum CellRole {
    Seq,
    Anchor,
    AnchorSkip,
    EdgeRight,
    RowNot,
    Left,
    Right,
    AlsoLeft,
    AlsoRight,
    NotLeft,
    NotRight,
    Tree,
    Gate,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Polarity {
    Positive,
    Negative,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Traversal {
    Scan,
    Walk,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum CellShape {
    Wildcard,
    Conditional,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum VacantKind {
    VacantSlot,
    VacantMark,
    VacantOther,
    SourceSpace,
}

impl VacantKind {
    fn of(token: &Token) -> Option<Self> {
        match (token.is_vacant(), token.is_slot()) {
            (true, true) => Some(Self::VacantSlot),
            (true, false) if token.is(pos::SUPPLEMENTARY_SYMBOL) => Some(Self::VacantMark),
            (true, false) => Some(Self::VacantOther),
            (false, true) => Some(Self::SourceSpace),
            (false, false) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Probe {
    role: CellRole,
    polarity: Polarity,
    traversal: Traversal,
    shape: CellShape,
}

impl Probe {
    const fn of(role: CellRole, polarity: Polarity) -> Self {
        Self { role, polarity, traversal: Traversal::Scan, shape: CellShape::Conditional }
    }

    pub const SEQ: Self = Self::of(CellRole::Seq, Polarity::Positive);
    pub const ANCHOR: Self = Self::of(CellRole::Anchor, Polarity::Positive);
    pub const ANCHOR_SKIP: Self = Self::of(CellRole::AnchorSkip, Polarity::Positive);
    pub const EDGE_RIGHT: Self = Self::of(CellRole::EdgeRight, Polarity::Positive);
    pub const ROW_NOT: Self = Self::of(CellRole::RowNot, Polarity::Negative);
    pub const LEFT: Self = Self::of(CellRole::Left, Polarity::Positive);
    pub const RIGHT: Self = Self::of(CellRole::Right, Polarity::Positive);
    pub const ALSO_LEFT: Self = Self::of(CellRole::AlsoLeft, Polarity::Positive);
    pub const ALSO_RIGHT: Self = Self::of(CellRole::AlsoRight, Polarity::Positive);
    pub const NOT_LEFT: Self = Self::of(CellRole::NotLeft, Polarity::Negative);
    pub const NOT_RIGHT: Self = Self::of(CellRole::NotRight, Polarity::Negative);
    pub const GATE: Self = Self::of(CellRole::Gate, Polarity::Positive);

    pub const fn tree(reject: bool) -> Self {
        Self::of(CellRole::Tree, if reject { Polarity::Negative } else { Polarity::Positive })
    }

    pub const fn walking(self) -> Self {
        Self { traversal: Traversal::Walk, ..self }
    }

    pub const fn shaped(self, wildcard: bool) -> Self {
        let shape = if wildcard { CellShape::Wildcard } else { CellShape::Conditional };
        Self { shape, ..self }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Key {
    row: &'static str,
    probe: Probe,
    matched: bool,
    kind: VacantKind,
}

#[derive(Default)]
pub struct Entry {
    pub(crate) count: u64,
    pub(crate) examples: Vec<String>,
}

type Tally = BTreeMap<Key, Entry>;

pub fn armed() -> bool {
    runtime_env::vacant_ctx_report().is_some()
}

pub fn record(
    row: &'static str,
    probe: Probe,
    matched: bool,
    token: &Token,
    window: impl FnOnce() -> String,
) {
    let Some(kind) = VacantKind::of(token) else { return };
    effects::emit_vacant_probe(Key { row, probe, matched, kind }, window);
}

pub fn window_text<'t>(len: usize, index: usize, token_at: impl Fn(usize) -> &'t Token) -> String {
    let around = index.saturating_sub(WINDOW_RADIUS)..(index + WINDOW_RADIUS + 1).min(len);
    let mut text = String::new();
    for at in around {
        let surface = token_at(at).surface.as_str();
        if at == index {
            text.push(WINDOW_OPEN);
            text.push_str(surface);
            text.push(WINDOW_CLOSE);
        } else {
            text.push_str(surface);
        }
    }
    text.replace(['\t', '\r', '\n'], " ")
}

pub struct ProbedLine<'a, L: Line + ?Sized> {
    line: &'a L,
    row: &'static str,
}

impl<'a, L: Line + ?Sized> ProbedLine<'a, L> {
    pub fn new(line: &'a L, row: &'static str) -> Self {
        Self { line, row }
    }
}

impl<L: Line + ?Sized> Line for ProbedLine<'_, L> {
    fn len(&self) -> usize {
        self.line.len()
    }

    fn token(&self, index: usize) -> &Token {
        self.line.token(index)
    }

    fn range(&self, index: usize) -> Range<usize> {
        self.line.range(index)
    }

    fn dictionary(&self) -> Option<&Dictionary> {
        self.line.dictionary()
    }

    fn stretched(&self, index: usize) -> bool {
        self.line.stretched(index)
    }

    fn original_surface(&self, index: usize) -> Option<&str> {
        self.line.original_surface(index)
    }

    fn head_span(&self, index: usize) -> Option<Range<usize>> {
        self.line.head_span(index)
    }

    fn dependent_spans(&self, index: usize) -> Option<Vec<Range<usize>>> {
        self.line.dependent_spans(index)
    }

    fn observe_cell(&self, index: usize, probe: Probe, matched: bool) {
        let len = self.line.len();
        if index < len {
            let token = self.line.token(index);
            record(self.row, probe, matched, token, || {
                window_text(len, index, |at| self.line.token(at))
            });
        }
    }
}

fn render(tally: &Tally) -> String {
    let mut text = String::from(BYTE_ORDER_MARK);
    text.push_str(HEADER_PREFIX);
    for number in 1..=EXAMPLES_PER_KEY {
        write!(text, "\texample{number}").expect("writing to a String does not fail");
    }
    text.push('\n');
    for (Key { row, probe, matched, kind }, entry) in tally {
        let (role, polarity) = (<&str>::from(probe.role), <&str>::from(probe.polarity));
        let (traversal, shape) = (<&str>::from(probe.traversal), <&str>::from(probe.shape));
        let kind = <&str>::from(*kind);
        write!(text, "{row}\t{role}\t{traversal}\t{polarity}\t{shape}\t{matched}\t{kind}")
            .expect("writing to a String does not fail");
        write!(text, "\t{}", entry.count).expect("writing to a String does not fail");
        for slot in 0..EXAMPLES_PER_KEY {
            text.push('\t');
            text.push_str(entry.examples.get(slot).map_or("", String::as_str));
        }
        text.push('\n');
    }
    text
}

pub fn report() {
    let Some(path) = runtime_env::vacant_ctx_report() else { return };
    if let Err(error) = std::fs::write(path, render(&boundary::merged_vacant_tally())) {
        eprintln!("jk_trans: {}: {error}", path.display());
    }
}
