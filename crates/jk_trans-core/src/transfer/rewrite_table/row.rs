use super::*;
use crate::rewrite_ir::Side as ContextSide;
use crate::transfer::pattern_trace;

struct TextRead<'a, L: ?Sized> {
    tokens: &'a L,
    slots: &'a [Slot],
    offsets: &'a Offsets,
    left: &'a [Range<usize>],
    right: &'a [Range<usize>],
}

impl<'a, L: Line + ?Sized> ReadBindings<'a> for TextRead<'a, L> {
    fn join(&self, parts: &[TextPart], col: Col) -> Cow<'a, str> {
        let mut text = String::new();
        let mut add = |range: Range<usize>| {
            concat_match_text_into(&mut text, range.map(|index| self.tokens.token(index)), col)
        };
        for part in parts {
            match *part {
                TextPart::Slots(from, to) => {
                    (from..=to).for_each(|slot| add(slot_tokens(self.slots, self.offsets, slot)))
                }
                TextPart::Left(item) => add(self.left[item].clone()),
                TextPart::Right(item) => add(self.right[item].clone()),
            }
        }
        Cow::Owned(text)
    }
}

#[derive(Debug)]
pub struct TextExec {
    pub spec: TextSpec,
    reads: TextReads,
    surface: Option<ReadExpr>,
    lemma: Option<ReadExpr>,
    kana: Option<ReadExpr>,
}

#[derive(Clone, Copy, Debug)]
struct TextReads {
    surface: bool,
    lemma: bool,
    kana: bool,
    left: bool,
    right: bool,
}

pub struct TextValues<'a> {
    surface: Cow<'a, str>,
    lemma: Cow<'a, str>,
    kana: Cow<'a, str>,
}

impl<'a> TextValues<'a> {
    fn read(exec: &TextExec, reads: &impl ReadBindings<'a>) -> Self {
        let read = |expr: &Option<ReadExpr>| {
            expr.as_ref().map_or(Cow::Borrowed(""), |expr| eval_read(expr, reads))
        };
        Self { surface: read(&exec.surface), lemma: read(&exec.lemma), kana: read(&exec.kana) }
    }

    pub fn get(&self, key: Col) -> Option<&str> {
        match key {
            Col::Surface => Some(&self.surface),
            Col::Lemma => Some(&self.lemma),
            Col::LemmaBase => Some(without_gloss_of(&self.lemma)),
            Col::Kana => Some(&self.kana),
            _ => None,
        }
    }
}

impl TextExec {
    pub fn new(spec: TextSpec) -> Self {
        let mut reads = TextReads {
            surface: false, lemma: false, kana: false, left: false, right: false,
        };
        for part in &spec.parts {
            match part {
                TextPart::Left(_) => reads.left = true,
                TextPart::Right(_) => reads.right = true,
                TextPart::Slots(..) => {}
            }
        }
        for cond in spec.alts.iter().flatten() {
            let key = match &cond.kind {
                Kind::Field(Key::Text(key), _) | Kind::Contains(key, _)
                | Kind::Class { key, .. } => *key,
                Kind::Lemma(_) => Col::Lemma,
                Kind::Field(..) | Kind::SemClassIds(..) | Kind::Same(..) | Kind::Form(_) | Kind::Adjacent
                | Kind::Stretch | Kind::Edge | Kind::Vacant | Kind::NounFacet(_) | Kind::Extern(_) => continue,
            };
            match key {
                Col::Surface => reads.surface = true,
                Col::Lemma | Col::LemmaBase => reads.lemma = true,
                Col::Kana => reads.kana = true,
                _ => {}
            }
        }
        let joined = |col| ReadExpr::text_join(&spec.parts, col, spec.strip, spec.trim);
        let surface = reads.surface.then(|| joined(Col::Surface));
        let lemma = reads.lemma.then(|| joined(Col::Lemma));
        let kana = reads.kana.then(|| joined(Col::Kana));
        Self { spec, reads, surface, lemma, kana }
    }
}

#[derive(Debug)]
pub enum GuardTest {
    Alts(Vec<Vec<Cond>>),
    Consumed,
}

#[derive(Debug)]
pub enum GuardSite {
    Slot(usize),
    Context { side: ContextSide, item: usize },
}

impl std::fmt::Display for GuardSite {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GuardSite::Slot(slot) => write!(out, "{slot}"),
            GuardSite::Context { side, item } => {
                let name = match side {
                    ContextSide::Left => "left",
                    ContextSide::Right => "right",
                };
                write!(out, "{name}#{item}")
            }
        }
    }
}

pub struct Guard {
    pub site: GuardSite,
    pub test: GuardTest,
}

impl Guard {
    fn holds<L: Line + ?Sized>(
        &self,
        (row, tokens): (&Row, &L),
        offsets: &Offsets,
        acting: (usize, usize),
    ) -> bool {
        let range = match self.site {
            GuardSite::Slot(slot) => match (slot == acting.0, offsets[slot]) {
                (true, _) => acting.1..acting.1 + 1,
                (false, NONE) => 0..0,
                (false, offset) => offset as usize..offset as usize + 1,
            },
            GuardSite::Context { side, item } => {
                let (range, begin) = row.context_span(tokens, offsets, side, item);
                return match &self.test {
                    GuardTest::Consumed => !range.is_empty(),
                    GuardTest::Alts(alts) if range.is_empty() => hit_at(tokens, alts, begin),
                    GuardTest::Alts(alts) => {
                        range.into_iter().all(|index| hit_at(tokens, alts, index as i64))
                    }
                };
            }
        };
        match &self.test {
            _ if range.is_empty() => false,
            GuardTest::Consumed => true,
            GuardTest::Alts(alts) => range.into_iter().all(|index| hit_at(tokens, alts, index as i64)),
        }
    }
}

pub struct ActCase {
    pub guard: Option<Guard>,
    pub(super) act: Act,
}

pub struct SlotAct {
    pub cases: Vec<ActCase>,
    pub reads_origin: bool,
}

impl SlotAct {
    pub(super) fn pick<L: Line + ?Sized>(
        &self,
        (row, tokens): (&Row, &L),
        offsets: &Offsets,
        acting: (usize, usize),
    ) -> Option<&Act> {
        let holds = |case: &&ActCase| {
            case.guard.as_ref().is_none_or(|guard| guard.holds((row, tokens), offsets, acting))
        };
        self.cases.iter().find(holds).map(|case| &case.act)
    }

    pub(super) fn unguarded(&self) -> &Act {
        &self.cases[0].act
    }
}

pub struct PosGate {
    pub slot: u8,
    pub alts: Box<[u128]>,
    pub reads_vacant: Box<[bool]>,
}

impl PosGate {
    fn index_with<'t>(
        &self,
        len: usize,
        start: usize,
        token_at: &impl Fn(usize) -> &'t Token,
    ) -> usize {
        cell_index_with(len, token_at, start, &self.reads_vacant, SEQUENCE_SKIP)
    }

    fn passes<L: Line + ?Sized>(&self, tokens: &L, start: usize) -> bool {
        let token_at = |index: usize| tokens.token(index);
        let passes = self.passes_with(tokens.len(), start, &token_at);
        if !passes {
            let index = self.index_with(tokens.len(), start, &token_at);
            tokens.observe_cell(index, Probe::GATE, false);
        }
        passes
    }

    fn passes_with<'t>(
        &self,
        len: usize,
        start: usize,
        token_at: &impl Fn(usize) -> &'t Token,
    ) -> bool {
        let index = self.index_with(len, start, token_at);
        index < len && {
            let class = token_at(index).pos.class();
            self.alts.iter().any(|&required| class & required == required)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RowRef {
    pub slot: usize,
    pub col: Col,
}

pub struct RejectAtom {
    pub relative: i32,
    pub sees_vacant: bool,
    pub group: Vec<Cond>,
}

#[derive(Clone, Copy, Default)]
pub struct OriginReads {
    pub runs: bool,
    pub left: bool,
    pub right: bool,
}

impl OriginReads {
    pub fn any(self) -> bool {
        self.runs || self.left || self.right
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MatchStop {
    PosGate,
    Slot(usize),
    Left,
    Right,
    Reject,
    Context,
    Text,
    Lazy,
    Derivation,
}

impl MatchStop {
    pub fn group(self) -> &'static str {
        match self {
            Self::PosGate => "pos_gate",
            Self::Slot(_) => "slot",
            Self::Left => "left",
            Self::Right => "right",
            Self::Reject => "not",
            Self::Context => "context",
            Self::Text => "text",
            Self::Lazy => "lazy_pattern",
            Self::Derivation => "row_derivation",
        }
    }

    pub fn slot(self) -> Option<usize> {
        match self {
            Self::Slot(index) => Some(index),
            _ => None,
        }
    }

    pub fn passed_first_slot(self) -> bool {
        match self {
            Self::PosGate => false,
            Self::Slot(index) => index >= 1,
            _ => true,
        }
    }
}

pub struct TokenKeys {
    pub surface: &'static str,
    pub lemma: &'static str,
    pub pos: &'static str,
    pub form: &'static str,
    pub conjugation: &'static str,
}

pub const OUTPUT_TOKEN_KEYS: TokenKeys =
    TokenKeys { surface: "s", lemma: "l", pos: "p", form: "f", conjugation: "t" };

pub const INPUT_TOKEN_KEYS: TokenKeys =
    TokenKeys { surface: "in_s", lemma: "in_l", pos: "in_p", form: "in_f", conjugation: "in_t" };

pub fn record_token(record: &mut pattern_trace::Record, token: &Token, keys: &TokenKeys) {
    record
        .text(keys.surface, token.surface.as_ref())
        .text(keys.lemma, token.lemma.as_ref())
        .text(keys.pos, token.pos.as_str())
        .display(keys.form, token.form)
        .text(keys.conjugation, token.conjugation_type.as_str());
}

pub struct Row {
    pub id: &'static str,
    pub pos_gate: Box<[PosGate]>,
    pub band: usize,
    pub pass: usize,
    pub left: Side,
    pub slots: Vec<Slot>,
    pub right: Vec<Vec<Cond>>,
    pub right_sees_vacant: bool,
    pub not: Vec<Vec<RejectAtom>>,
    pub ctx: Option<Box<CtxSpec>>,
    pub texts: Vec<TextExec>,
    pub reads: OriginReads,
    pub row_refs: Vec<RowRef>,
    pub acts: Vec<Option<SlotAct>>,
    pub order: Option<OrderSpec>,
    pub lazy: bool,
}

fn probed_hit<L: Line + ?Sized>(tokens: &L, slot: &Slot, at: usize, probe: Probe) -> bool {
    let matched = alts_hit(&slot.alts, At::new(tokens, at));
    tokens.observe_cell(at, probe.shaped(slot.alts.is_empty()), matched);
    matched
}

fn probed_hit_at<L: Line + ?Sized>(tokens: &L, slot: &Slot, index: i64, probe: Probe) -> bool {
    let matched = hit_at(tokens, &slot.alts, index);
    if let Ok(at) = usize::try_from(index) {
        tokens.observe_cell(at, probe.shaped(slot.alts.is_empty()), matched);
    }
    matched
}

struct Reach<'a, L: Line + ?Sized> {
    tokens: &'a L,
    dir: Dir,
    probe: Probe,
}

impl<'a, L: Line + ?Sized> Reach<'a, L> {
    fn new(tokens: &'a L, dir: Dir, probe: Probe) -> Self {
        Self { tokens, dir, probe }
    }

    fn eat(&self, slot: &Slot, from: i64, limit: usize) -> Eaten {
        let skip = CONTEXT_SKIP.unless_reading_vacant(slot.sees_vacant);
        let may_leave_line = slot.quant == Quant::One;
        let len = self.tokens.len() as i64;
        eat(self.tokens, self.dir, skip, from, limit, |at| {
            (may_leave_line || (0 <= at && at < len))
                && probed_hit_at(self.tokens, slot, at, self.probe)
        })
    }
}

fn ctx_run<L: Line + ?Sized>(reach: &Reach<'_, L>, items: &[Slot], edge: i64) -> bool {
    let mut next = edge;
    for walked in 0..items.len() {
        let slot = &items[reach.dir.index(items.len(), walked)];
        if slot.quant.is_lazy() {
            unreachable!("`ctx_walk` matches context columns that hold a lazy repetition");
        }
        let eaten = reach.eat(slot, next, slot.quant.max_cells());
        if slot.quant == Quant::One && eaten.count == 0 {
            return false;
        }
        next = eaten.end;
    }
    true
}

fn ctx_walk<L: Line + ?Sized>(
    reach: &Reach<'_, L>,
    items: &[Slot],
    walked: usize,
    next: i64,
) -> bool {
    let Some(slot) = (walked < items.len())
        .then(|| &items[reach.dir.index(items.len(), walked)]) else { return true };
    let onward = |after: i64| ctx_walk(reach, items, walked + 1, after);
    match slot.quant {
        Quant::One => {
            let eaten = reach.eat(slot, next, 1);
            eaten.count == 1 && onward(eaten.end)
        }
        Quant::Opt | Quant::Greedy | Quant::GreedyBounded(_) => {
            onward(reach.eat(slot, next, slot.quant.max_cells()).end)
        }
        Quant::Lazy | Quant::LazyBounded(_) => {
            let (mut from, mut taken) = (next, 0);
            loop {
                if onward(from) {
                    return true;
                }
                if taken >= slot.quant.max_cells() {
                    return false;
                }
                let eaten = reach.eat(slot, from, 1);
                if eaten.count == 0 {
                    return false;
                }
                from = eaten.end;
                taken += 1;
            }
        }
    }
}

pub fn hit_at<L: Line + ?Sized>(tokens: &L, alts: &[Vec<Cond>], index: i64) -> bool {
    alts_hit(alts, usize::try_from(index).ok().and_then(|i| At::new(tokens, i)))
}

trait CtxMatch {
    fn matches<L: Line + ?Sized>(&self, tokens: &L, start: usize, end: usize) -> bool;
}

fn cells_start_in<L: Line + ?Sized>(tokens: &L, span: &Range<usize>, column: &TreeColumn) -> bool {
    let clipped = ClippedLine { line: tokens, len: span.end };
    let reach = Reach::new(&clipped, Dir::Forward, Probe::tree(column.reject).walking());
    ctx_walk(&reach, &column.items, 0, span.start as i64)
}

fn tree_stop_holds<L: Line + ?Sized>(column: &TreeColumn, tokens: &L, span: &Range<usize>) -> bool {
    cells_start_in(tokens, span, column) && tree_inner_holds(column, tokens, span)
}

fn tree_inner_holds<L: Line + ?Sized>(column: &TreeColumn, tokens: &L, span: &Range<usize>) -> bool {
    column.next.as_ref().is_none_or(|next| tree_path_holds(next, tokens, span.start))
}

fn head_chain_holds<L: Line + ?Sized>(column: &TreeColumn, tokens: &L, anchor: usize) -> bool {
    let mut at = anchor;
    while let Some(span) = tokens.head_span(at) {
        if !cells_start_in(tokens, &span, column) {
            return false;
        }
        if tree_inner_holds(column, tokens, &span) {
            return true;
        }
        if span.start == at {
            return false;
        }
        at = span.start;
    }
    false
}

fn dep_descent_holds<L: Line + ?Sized>(column: &TreeColumn, tokens: &L, anchor: usize) -> bool {
    let Some(spans) = tokens.dependent_spans(anchor) else {
        return false;
    };
    let mut current = spans.into_iter();
    let mut parents = Vec::new();
    loop {
        let Some(span) = current.next() else {
            match parents.pop() {
                Some(parent) => {
                    current = parent;
                    continue;
                }
                None => return false,
            }
        };
        if !cells_start_in(tokens, &span, column) {
            continue;
        }
        if tree_inner_holds(column, tokens, &span) {
            return true;
        }
        if let Some(below) = tokens.dependent_spans(span.start) {
            parents.push(std::mem::replace(&mut current, below.into_iter()));
        }
    }
}

fn tree_path_holds<L: Line + ?Sized>(column: &TreeColumn, tokens: &L, anchor: usize) -> bool {
    match (column.relation, column.repeat) {
        (TreeRelation::Head, false) => tokens.head_span(anchor).is_some_and(|span| tree_stop_holds(column, tokens, &span)),
        (TreeRelation::Head, true) => head_chain_holds(column, tokens, anchor),
        (TreeRelation::Dep, false) => tokens
            .dependent_spans(anchor)
            .is_some_and(|spans| spans.iter().any(|span| tree_stop_holds(column, tokens, span))),
        (TreeRelation::Dep, true) => dep_descent_holds(column, tokens, anchor),
    }
}

fn tree_column_holds<L: Line + ?Sized>(column: &TreeColumn, tokens: &L, anchor: usize) -> bool {
    tree_path_holds(column, tokens, anchor) != column.reject
}

fn cell_fits_somewhere<L: Line + ?Sized>(slot: &Slot, tokens: &L) -> bool {
    let fits = |at: Option<At<L>>| alts_hit(&slot.alts, at);
    fits(None) || (0..tokens.len()).any(|index| fits(At::new(tokens, index)))
}

fn tree_path_possible<L: Line + ?Sized>(column: &TreeColumn, tokens: &L) -> bool {
    column.items.iter().filter(|slot| slot.quant == Quant::One).all(|slot| cell_fits_somewhere(slot, tokens))
        && column.next.as_ref().is_none_or(|next| tree_path_possible(next, tokens))
}

fn tree_columns_hold<L: Line + ?Sized>(columns: &[TreeColumn], tokens: &L, anchor: usize) -> bool {
    if vacant_probe::armed() {
        return columns.iter().all(|column| tree_column_holds(column, tokens, anchor));
    }
    let (possible, impossible): (Vec<_>, Vec<_>) =
        columns.iter().partition(|column| tree_path_possible(column, tokens));
    impossible.iter().all(|column| column.reject)
        && possible.iter().all(|column| tree_column_holds(column, tokens, anchor))
}

impl CtxMatch for CtxSpec {
    fn matches<L: Line + ?Sized>(&self, tokens: &L, start: usize, end: usize) -> bool {
        sides_match(self, tokens, start, end) && tree_columns_hold(&self.tree, tokens, start)
    }
}

fn also_probe(side: ContextSide) -> Probe {
    match side {
        ContextSide::Left => Probe::ALSO_LEFT,
        ContextSide::Right => Probe::ALSO_RIGHT,
    }
}

fn not_probe(side: ContextSide) -> Probe {
    match side {
        ContextSide::Left => Probe::NOT_LEFT,
        ContextSide::Right => Probe::NOT_RIGHT,
    }
}

fn sides_match<L: Line + ?Sized>(spec: &CtxSpec, tokens: &L, start: usize, end: usize) -> bool {
    let run = |side: ContextSide, items: &[Slot], probe: Probe| {
        let (dir, edge) = match side {
            ContextSide::Left => (Dir::Back, start as i64 - 1),
            ContextSide::Right => (Dir::Forward, end as i64),
        };
        if spec.lazy {
            ctx_walk(&Reach::new(tokens, dir, probe.walking()), items, 0, edge)
        } else {
            ctx_run(&Reach::new(tokens, dir, probe), items, edge)
        }
    };
    (spec.left.is_empty() || run(ContextSide::Left, &spec.left, Probe::LEFT))
        && (spec.right.is_empty() || run(ContextSide::Right, &spec.right, Probe::RIGHT))
        && spec.also.iter().all(|&(side, ref items)| run(side, items, also_probe(side)))
        && !spec.not.iter().any(|&(side, ref items)| run(side, items, not_probe(side)))
}

fn eat_cell<L: Line + ?Sized>(tokens: &L, slot: &Slot, pos: usize, limit: usize) -> Eaten {
    let skip = SEQUENCE_SKIP.unless_reading_vacant(slot.sees_vacant);
    eat(tokens, Dir::Forward, skip, pos as i64, limit, |at| {
        let index = at as usize;
        index < tokens.len() && probed_hit(tokens, slot, index, Probe::SEQ)
    })
}

impl Row {
    pub fn reads_lazy_context(&self) -> bool {
        let Some(ctx) = &self.ctx else { return false };
        let guard_sites: Vec<&GuardSite> = self
            .acts
            .iter()
            .flatten()
            .flat_map(|slot_act| &slot_act.cases)
            .filter_map(|case| case.guard.as_ref().map(|guard| &guard.site))
            .collect();
        let guards_on = |wanted: ContextSide| {
            guard_sites.iter().any(|site| matches!(site, GuardSite::Context { side, .. } if *side == wanted))
        };
        let has_lazy = |items: &[Slot]| items.iter().any(|slot| slot.quant.is_lazy());
        let reads_left = self.reads.left || self.texts.iter().any(|text| text.reads.left) || guards_on(ContextSide::Left);
        let reads_right = self.reads.right || self.texts.iter().any(|text| text.reads.right) || guards_on(ContextSide::Right);
        (reads_left && has_lazy(&ctx.left)) || (reads_right && has_lazy(&ctx.right))
    }

    fn pos_gate_passes<L: Line + ?Sized>(&self, tokens: &L, start: usize) -> bool {
        self.pos_gate.iter().all(|gate| gate.passes(tokens, start))
    }

    fn pos_gate_passes_with<'t>(
        &self,
        len: usize,
        start: usize,
        token_at: &impl Fn(usize) -> &'t Token,
    ) -> bool {
        self.pos_gate.iter().all(|gate| gate.passes_with(len, start, token_at))
    }

    pub fn pos_gate_passes_at<'t>(
        &self,
        len: usize,
        start: usize,
        token_at: &impl Fn(usize) -> &'t Token,
    ) -> bool {
        let passes = self.pos_gate_passes_with(len, start, token_at);
        if !passes && vacant_probe::armed() {
            self.observe_gate_reject(len, start, token_at);
        }
        passes
    }

    fn observe_gate_reject<'t>(
        &self,
        len: usize,
        start: usize,
        token_at: &impl Fn(usize) -> &'t Token,
    ) {
        let blocking = self.pos_gate.iter().find(|gate| !gate.passes_with(len, start, token_at));
        let Some(index) = blocking.map(|gate| gate.index_with(len, start, token_at)) else {
            return;
        };
        if index < len {
            let window = || vacant_probe::window_text(len, index, token_at);
            vacant_probe::record(self.id, Probe::GATE, false, token_at(index), window);
        }
    }

    pub fn matches<L: Line + ?Sized>(&self, tokens: &L, start: usize) -> Option<Offsets> {
        if !vacant_probe::armed() {
            return self.matches_unobserved(tokens, start);
        }
        self.matches_pattern(&ProbedLine::new(tokens, self.id), start)
            .filter(|offsets| self.rows_derivable(tokens, offsets))
    }

    pub fn matches_gated<L: Line + ?Sized>(&self, tokens: &L, start: usize) -> Option<Offsets> {
        if vacant_probe::armed() {
            return self.matches(tokens, start);
        }
        self.stages_past_gate(tokens, start)
            .ok()
            .filter(|offsets| self.rows_derivable(tokens, offsets))
    }

    pub fn matches_unobserved<L: Line + ?Sized>(
        &self,
        tokens: &L,
        start: usize,
    ) -> Option<Offsets> {
        self.matches_pattern(tokens, start)
            .filter(|offsets| self.rows_derivable(tokens, offsets))
    }

    pub fn matches_stopped<L: Line + ?Sized>(
        &self,
        tokens: &L,
        start: usize,
    ) -> Result<Offsets, MatchStop> {
        let offsets = if vacant_probe::armed() {
            self.match_stages(&ProbedLine::new(tokens, self.id), start)
        } else {
            self.match_stages(tokens, start)
        }?;
        if self.rows_derivable(tokens, &offsets) { Ok(offsets) } else { Err(MatchStop::Derivation) }
    }

    fn context_span<L: Line + ?Sized>(
        &self,
        tokens: &L,
        offsets: &Offsets,
        side: ContextSide,
        item: usize,
    ) -> (Range<usize>, i64) {
        let Some(ctx) = &self.ctx else { return (0..0, -1) };
        let spans = match side {
            ContextSide::Left => ctx_spans(tokens, &ctx.left, true, pattern_start(offsets) as i64 - 1),
            ContextSide::Right => ctx_spans(tokens, &ctx.right, false, i64::from(offsets[END])),
        };
        spans.get(item).cloned().unwrap_or((0..0, -1))
    }

    fn rows_derivable<L: Line + ?Sized>(&self, tokens: &L, offsets: &Offsets) -> bool {
        self.row_refs.iter().all(|row_ref| {
            let offset = offsets[row_ref.slot];
            offset != NONE
                && crate::ja_head::conj_row_of(col_text(tokens.token(offset as usize), row_ref.col))
                    .is_some()
        })
    }

    fn matches_pattern<L: Line + ?Sized>(&self, tokens: &L, start: usize) -> Option<Offsets> {
        self.match_stages(tokens, start).ok()
    }

    fn match_stages<L: Line + ?Sized>(
        &self,
        tokens: &L,
        start: usize,
    ) -> Result<Offsets, MatchStop> {
        if !self.pos_gate_passes(tokens, start) {
            return Err(MatchStop::PosGate);
        }
        self.stages_past_gate(tokens, start)
    }

    fn stages_past_gate<L: Line + ?Sized>(
        &self,
        tokens: &L,
        start: usize,
    ) -> Result<Offsets, MatchStop> {
        if self.lazy {
            return self.matches_lazy(tokens, start).ok_or(MatchStop::Lazy);
        }
        if self.slots.is_empty() && !self.left_matches(tokens, start) {
            return Err(MatchStop::Left);
        }
        let mut offsets = [NONE; MAX_SLOTS + 1];
        let mut pos = start;
        for (index, slot) in self.slots.iter().enumerate() {
            let eaten = eat_cell(tokens, slot, pos, slot.quant.max_cells());
            if slot.quant == Quant::One && eaten.count == 0 {
                return Err(MatchStop::Slot(index));
            }
            if let Some(first) = eaten.first() {
                offsets[index] = first as u32;
            }
            pos = eaten.end as usize;
            if index == 0 && !self.left_matches(tokens, start) {
                return Err(MatchStop::Left);
            }
        }
        offsets[END] = pos as u32;
        match self.tail_stop(tokens, start, pos, &offsets) {
            Some(stop) => Err(stop),
            None => Ok(offsets),
        }
    }

    fn left_matches<L: Line + ?Sized>(&self, tokens: &L, start: usize) -> bool {
        if self.left.alts.is_empty() {
            return true;
        }
        let adjacent = start as i64 - 1;
        let skip = CONTEXT_SKIP.unless_reading_vacant(self.left.sees_vacant);
        let settled = settle(tokens, adjacent, Dir::Back, skip);
        for skipped in (settled + 1..=adjacent).rev() {
            tokens.observe_cell(skipped as usize, Probe::ANCHOR_SKIP, true);
        }
        let previous = usize::try_from(settled).ok();
        let matched = alts_hit(&self.left.alts, previous.and_then(|i| At::new(tokens, i)));
        if let Some(index) = previous {
            tokens.observe_cell(index, Probe::ANCHOR, matched);
        }
        matched
    }

    fn tail_matches<L: Line + ?Sized>(
        &self,
        tokens: &L,
        start: usize,
        pos: usize,
        offsets: &Offsets,
    ) -> bool {
        self.left_matches(tokens, start) && self.tail_after_left(tokens, start, pos, offsets)
    }

    fn tail_after_left<L: Line + ?Sized>(
        &self,
        tokens: &L,
        start: usize,
        pos: usize,
        offsets: &Offsets,
    ) -> bool {
        self.tail_stop(tokens, start, pos, offsets).is_none()
    }

    fn tail_stop<L: Line + ?Sized>(
        &self,
        tokens: &L,
        start: usize,
        pos: usize,
        offsets: &Offsets,
    ) -> Option<MatchStop> {
        if !self.right.is_empty() && !self.right_hits(tokens, pos) {
            return Some(MatchStop::Right);
        }
        let rejected = self.not.iter().any(|item| {
            item.iter().all(|atom| {
                let skip = CONTEXT_SKIP.unless_reading_vacant(atom.sees_vacant);
                let index = settle_offset(tokens, start, pos, atom.relative, skip);
                let target = usize::try_from(index).ok();
                let hit = group_hit(&atom.group, target.and_then(|i| At::new(tokens, i)));
                if let Some(at) = target {
                    tokens.observe_cell(at, Probe::ROW_NOT.shaped(atom.group.is_empty()), hit);
                }
                hit
            })
        });
        if rejected {
            return Some(MatchStop::Reject);
        }
        if let Some(ctx) = &self.ctx
            && !ctx.matches(tokens, start, pos)
        {
            return Some(MatchStop::Context);
        }
        (!self.texts.is_empty() && !self.texts_hit(tokens, start, pos, offsets))
            .then_some(MatchStop::Text)
    }

    fn right_hits<L: Line + ?Sized>(&self, tokens: &L, pos: usize) -> bool {
        let skip = CONTEXT_SKIP.unless_reading_vacant(self.right_sees_vacant);
        let at = settle_forward(tokens, pos, skip);
        let hit = alts_hit(&self.right, At::new(tokens, at));
        tokens.observe_cell(at, Probe::EDGE_RIGHT, hit);
        hit
    }

    fn texts_hit<L: Line + ?Sized>(
        &self,
        tokens: &L,
        start: usize,
        end: usize,
        offsets: &Offsets,
    ) -> bool {
        let (left, right) = match &self.ctx {
            Some(ctx) => (
                if self.texts.iter().any(|text| text.reads.left) {
                    ctx_ranges(tokens, &ctx.left, true, start as i64 - 1)
                } else {
                    Vec::new()
                },
                if self.texts.iter().any(|text| text.reads.right) {
                    ctx_ranges(tokens, &ctx.right, false, end as i64)
                } else {
                    Vec::new()
                },
            ),
            None => (Vec::new(), Vec::new()),
        };
        let reads = TextRead { tokens, slots: &self.slots, offsets, left: &left, right: &right };
        self.texts.iter().all(|exec| {
            let values = TextValues::read(exec, &reads);
            alts_text_hit(&exec.spec.alts, &values)
        })
    }

    fn matches_lazy<L: Line + ?Sized>(&self, tokens: &L, start: usize) -> Option<Offsets> {
        let mut offsets = [NONE; MAX_SLOTS + 1];
        self.lazy_from(tokens, start, 0, start, &mut offsets).then_some(offsets)
    }

    fn lazy_from<L: Line + ?Sized>(
        &self,
        tokens: &L,
        start: usize,
        index: usize,
        mut pos: usize,
        offsets: &mut Offsets,
    ) -> bool {
        let Some(slot) = self.slots.get(index) else {
            offsets[END] = pos as u32;
            return self.tail_matches(tokens, start, pos, offsets);
        };
        offsets[index] = NONE;
        if !slot.quant.is_lazy() {
            let eaten = eat_cell(tokens, slot, pos, slot.quant.max_cells());
            if slot.quant == Quant::One && eaten.count == 0 {
                return false;
            }
            if let Some(first) = eaten.first() {
                offsets[index] = first as u32;
            }
            return self.lazy_from(tokens, start, index + 1, eaten.end as usize, offsets);
        }
        let skip = SEQUENCE_SKIP.unless_reading_vacant(slot.sees_vacant);
        let first = settle_forward(tokens, pos, skip);
        let mut taken = 0;
        loop {
            offsets[index] = if taken == 0 { NONE } else { first as u32 };
            if self.lazy_from(tokens, start, index + 1, pos, offsets) {
                return true;
            }
            let Some(eaten) = (taken < slot.quant.max_cells())
                .then(|| eat_cell(tokens, slot, pos, 1))
                .filter(|eaten| eaten.count == 1) else {
                offsets[index] = NONE;
                return false;
            };
            pos = eaten.end as usize;
            taken += 1;
        }
    }
}
