use super::*;
use crate::act_ast::TextIssue;
use crate::act_grammar::TargetList;

pub(super) enum ActTarget<'t> {
    SlotLine(usize),
    ActLine(CellSpan<'t>, &'t TargetList),
}

#[derive(PartialEq)]
pub(super) enum GuardTest<'s> {
    Alts(Vec<Vec<tc::Cond<'s>>>),
    Consumed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum GuardSite {
    Slot(usize),
    Context(ir::Side, usize),
}

#[derive(PartialEq)]
pub(super) struct GuardSpec<'s> {
    pub(super) site: GuardSite,
    pub(super) test: GuardTest<'s>,
}

pub(super) struct CaseSpec<'s> {
    pub(super) guard: Option<GuardSpec<'s>>,
    pub(super) act: cp::ActSpec<'s>,
    pub(super) marks: Vec<rs::Mark>,
}

pub(super) type SlotCases<'s> = Vec<CaseSpec<'s>>;

const ORDER_GUARD: &str = "a condition (`if`) cannot be given to the order action";
const REBUILD_RANGE_OVERLAP: &str =
    "the slot range covered by merge or split cannot overlap another action unless it is another variant of the same range";

enum PlanGuard<'s> {
    Consumed(GuardSite),
    Cond { target: Option<GuardSite>, alts: Vec<Vec<tc::Cond<'s>>> },
}

impl<'s> PlanGuard<'s> {
    fn at(&self, own_slot: usize) -> GuardSpec<'s> {
        match self {
            PlanGuard::Consumed(site) => GuardSpec { site: *site, test: GuardTest::Consumed },
            PlanGuard::Cond { target, alts } => GuardSpec { site: target.unwrap_or(GuardSite::Slot(own_slot)), test: GuardTest::Alts(alts.clone()) },
        }
    }

    fn site(&self) -> Option<GuardSite> {
        match self {
            PlanGuard::Consumed(site) => Some(*site),
            PlanGuard::Cond { target, .. } => *target,
        }
    }
}

pub(super) struct GuardCell<'t> {
    span: CellSpan<'t>,
    form: GuardForm<'t>,
}

enum GuardForm<'t> {
    Consumed(CellSpan<'t>),
    Test { target: Option<CellSpan<'t>>, test: CellSpan<'t> },
}

impl GuardCell<'_> {
    fn name(&self) -> Option<&str> {
        match &self.form {
            GuardForm::Consumed(name) => Some(name.text()),
            GuardForm::Test { target, .. } => target.map(|name| name.text()),
        }
    }
}

type ActTargetLine<'t> = (ActTarget<'t>, &'t ActCell, Option<CellSpan<'t>>);

fn act_targets(node: &RewriteRuleInput) -> Vec<ActTargetLine<'_>> {
    let mut targets: Vec<ActTargetLine> = Vec::new();
    let mut line_no = 0;
    for line in &node.lines {
        match line {
            RewriteLineInput::Slot(slot) => {
                if let Some(act) = &slot.act {
                    targets.push((ActTarget::SlotLine(line_no), act, None));
                }
                line_no += 1;
            }
            RewriteLineInput::Act { refs, list, guard, act } => targets.push((ActTarget::ActLine(refs.span(), list), act, guard.as_ref().map(AsSpan::span))),
            _ => {}
        }
    }
    targets
}

pub(super) type ActSpan<'t> = (usize, usize, CellSpan<'t>);

pub(super) struct ActPlan<'t, 's> {
    pub(super) span: CellSpan<'t>,
    guard: Result<Option<PlanGuard<'s>>, SyntaxError>,
    refs_span: CellSpan<'t>,
    act_line: bool,
    pub(super) ranges: Result<Vec<(usize, usize)>, Spanned>,
    pub(super) merged: Vec<(usize, usize)>,
    pub(super) pieces: Vec<(usize, usize)>,
    pub(super) is_merge: bool,
    pub(super) parsed: &'t ParsedAction,
}

pub(super) type ActEntries<'s> = (Vec<SlotCases<'s>>, Option<(usize, usize, Vec<usize>)>);

pub(super) struct ActReading<'t, 's> {
    pub(super) entries: Vec<SlotCases<'s>>,
    pub(super) order: Option<(usize, usize, Vec<usize>)>,
    pub(super) spans: Vec<(usize, usize, CellSpan<'t>)>,
    pub(super) issues: Vec<SyntaxError>,
    pub(super) covered: Vec<bool>,
    pub(super) rebuilt: Vec<(usize, usize)>,
    pub(super) unreadable: Vec<bool>,
}

#[derive(Clone, Copy)]
struct PieceAt<'t> {
    span: CellSpan<'t>,
    from: usize,
    to: usize,
}

impl PieceAt<'_> {
    fn field(self) -> String {
        act_field(self.from, self.to)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ActInputs<'a, 'c, 't> {
    pub(super) node: &'t RewriteRuleInput,
    pub(super) names: &'a Names,
    pub(super) slots: &'a [rs::Slot<'c>],
    pub(super) ctx_blocks: [Option<&'a CtxBlock<'a, 'a>>; 2],
}

impl ActReading<'_, '_> {
    fn rebuild_straddled(&self, from: usize, to: usize) -> bool {
        let crosses_rebuild = self.rebuilt.iter().any(|&(first, last)| (first, last) != (from, to) && first <= to && from <= last);
        crosses_rebuild || self.entries[from + 1..=to].iter().any(|cases| !cases.is_empty())
    }

    fn inside_rebuild(&self, from: usize, to: usize) -> bool {
        self.rebuilt.iter().any(|&(first, last)| from <= last && first < to)
    }
}

impl<'t, 's> Resolver<'_, 't, 's> {
    fn act_unwritable(&self, plan: &ActPlan, pieces: &[(usize, usize)], issue: Option<TextIssue>) -> Option<SyntaxError> {
        let raw = self.text(plan.span).trim();
        let (what, span) = match issue? {
            TextIssue::Separator(span) => {
                census::act(census::ACT_PLAN, "text_issue_separator");
                (format::CELL_SEPARATOR_MESSAGE, span)
            }
            TextIssue::Control(span) => {
                census::act(census::ACT_PLAN, "text_issue_control");
                ("a value cannot contain tabs or line breaks", span)
            }
        };
        let field = pieces.first().map_or_else(|| "act".to_string(), |&(from, to)| act_field(from, to));
        let error = self.piece_shown(plan.span, Some((span.start as usize, span.len())), field, format!("{what}: {raw:?}"));
        Some(error.in_phase(Phase::TextCheck))
    }

    pub(super) fn read_actions(&mut self, node: &'t RewriteRuleInput, names: &Names, slots: &[rs::Slot], ctx: &ContextBlocks) -> (ActEntries<'s>, Vec<ActSpan<'t>>) {
        let inputs = ActInputs { node, names, slots, ctx_blocks: ctx.sides() };
        let planned = self.act_plans(node, names, self.store);
        let primary = ReadPass { store: self.store };
        let reading = self.acts(&inputs, &planned, primary);
        for issue in reading.issues {
            self.note(issue);
        }
        ((reading.entries, reading.order), reading.spans)
    }

    fn guard_cell(&self, names: &Names, guard: CellSpan<'t>) -> GuardCell<'t> {
        let text = guard.text();
        let form = if is_ident(text) && (names.lines.contains_key(text) || names.ctx_items.contains_key(text)) {
            census::act(census::ACT_PLAN, "guard_consumed");
            GuardForm::Consumed(guard)
        } else {
            let (name, cond) = split_name(text);
            census::act(census::ACT_PLAN, if name.is_some() { "guard_named_test" } else { "guard_test" });
            GuardForm::Test { target: name.map(|name| guard.part(name)), test: guard.part(cond) }
        };
        GuardCell { span: guard, form }
    }

    fn plan_guard<'x>(&mut self, names: &Names, guard: GuardCell<'t>, store: Store<'x>) -> Result<PlanGuard<'x>, SyntaxError>
    where
        's: 'x,
    {
        let GuardCell { span, form } = guard;
        match form {
            GuardForm::Consumed(name) => self.guard_site(names, name.text()).map(PlanGuard::Consumed).map_err(|error| self.inside(span, error)),
            GuardForm::Test { target, test } => {
                let _reading = census::reading("guard", test.text());
                let target = target.map(|name| self.guard_site(names, name.text())).transpose().map_err(|error| self.inside(span, error))?;
                let read = self.read_plain(test.text(), GUARD);
                let pattern = pattern_name(None, &read, rs::Quant::One);
                let expansion = expand_slots(&self.lists, store, pattern, &read, test.text(), rs::Quant::One)
                    .map_err(|failure| failure.shifted(test.start - span.start));
                let named_pattern = pattern.is_some_and(|name| self.lists.pattern_slots(name).is_some());
                let parse_error = |this: &Self, failure: cp::Failure| this.piece_shown(span, failure.range, "if".to_string(), failure.message);
                let expanded = self.settle_expansion(rs::Quant::One, expansion, parse_error);
                match &expanded[..] {
                    [slot] if slot.quant == rs::Quant::One && !named_pattern => Ok(PlanGuard::Cond { target, alts: slot.alts.clone() }),
                    _ => Err(self.at(span, "an `if` condition is a condition on one token (`?`, `*` and pattern names cannot be used)")),
                }
            }
        }
    }

    fn guard_site(&self, names: &Names, name: &str) -> Result<GuardSite, Spanned> {
        match names.ctx_items.get(name.trim()) {
            Some(&(side, item)) => Ok(GuardSite::Context(side, item)),
            None => names.single(name).map(GuardSite::Slot),
        }
    }

    fn skipped_by_absent_lead(&self, names: &Names, target: &ActTarget, guard: Option<&GuardCell>) -> bool {
        let guard_name = guard.and_then(|guard| guard.name());
        let own_line_absent = match target {
            ActTarget::SlotLine(k) => names.absent_lines.contains(k),
            ActTarget::ActLine(refs, list) => names.all_absent(self.text(*refs), list),
        };
        let guard_name_absent = guard_name.is_some_and(|name| names.is_absent(name));
        if own_line_absent {
            census::act(census::ACT_PLAN, "skipped_own_line_absent");
        } else if guard_name_absent {
            census::act(census::ACT_PLAN, "skipped_guard_name_absent");
        }
        own_line_absent || guard_name_absent
    }

    fn act_plans<'x>(&mut self, node: &'t RewriteRuleInput, names: &Names, store: Store<'x>) -> Vec<ActPlan<'t, 'x>>
    where
        's: 'x,
    {
        let targets: Vec<(ActTarget<'t>, &'t ActCell, Option<GuardCell<'t>>)> = act_targets(node)
            .into_iter()
            .map(|(target, act, guard)| (target, act, guard.map(|guard| self.guard_cell(names, guard))))
            .filter(|(target, _, guard)| !self.skipped_by_absent_lead(names, target, guard.as_ref()))
            .collect();
        targets
            .into_iter()
            .map(|(target, act, guard)| {
                let span = act.span();
                let guard = guard.map(|guard| self.plan_guard(names, guard, store)).transpose();
                let text = self.text(span);
                census::act(census::ACT_PLAN, if matches!(target, ActTarget::SlotLine(_)) { "created_slot_line" } else { "created_act_line" });
                let (ranges, refs_span, act_line) = match target {
                    ActTarget::SlotLine(k) => {
                        let empty = || Spanned::new(0, text.len().max(1), format::empty_line_message(None));
                        (names.spans[k].map(|range| vec![range]).ok_or_else(empty), span, false)
                    }
                    ActTarget::ActLine(refs, list) => (names.resolve_refs(self.text(refs), list, AbsentItems::Skip), refs, true),
                };
                act_census::cell_planned(span.key(), text, &act.parsed);
                let merged = ranges.as_ref().map_or_else(|_| Vec::new(), |ranges| format::merge_adjacent(ranges));
                let pieces = plan_pieces(&merged, PieceSplit::of_blank(act.parsed.head.blank_target));
                let is_merge = act.parsed.head.is_merge_open();
                ActPlan { span, guard, refs_span, act_line, ranges, merged, pieces, is_merge, parsed: &act.parsed }
            })
            .collect()
    }

    pub(super) fn acts<'x>(&self, inputs: &ActInputs<'_, '_, 't>, plans: &[ActPlan<'t, 'x>], pass: ReadPass<'x>) -> ActReading<'t, 'x>
    where
        's: 'x,
    {
        let slots = inputs.slots;
        let mut reading = ActReading {
            entries: (0..slots.len()).map(|_| Vec::new()).collect(),
            order: None,
            spans: Vec::new(),
            issues: Vec::new(),
            covered: vec![false; slots.len()],
            rebuilt: Vec::new(),
            unreadable: vec![false; slots.len()],
        };
        for plan in plans {
            reading.issues.extend(self.act_unwritable(plan, &plan.pieces, plan.parsed.text_issue));
            self.read_plan(inputs, plan, pass, &mut reading);
        }
        self.attach_marks(inputs.node, inputs.names, &mut reading);
        reading
    }

    fn read_plan<'x>(&self, inputs: &ActInputs<'_, '_, 't>, plan: &ActPlan<'t, 'x>, pass: ReadPass<'x>, reading: &mut ActReading<'t, 'x>)
    where
        's: 'x,
    {
        let act_span = plan.span;
        let guard = match &plan.guard {
            Ok(guard) => guard.as_ref(),
            Err(error) => {
                reading.issues.push(error.clone());
                return;
            }
        };
        let ranges = match &plan.ranges {
            Ok(ranges) => ranges,
            Err(error) => {
                reading.issues.push(self.inside(plan.refs_span, error.clone()));
                return;
            }
        };
        if plan.is_merge && plan.merged.len() != 1 {
            reading.issues.push(self.at(act_span, "merge target slots must be contiguous"));
            return;
        }
        let order = plan.parsed.order_operands().map(|operands| (&self.text(act_span)[operands.span.range()], &operands.list));
        if let Some((inner, list)) = order {
            act_census::order_read(act_span.key(), inner);
            if guard.is_some() {
                reading.issues.push(self.act_piece(act_span, "if", ORDER_GUARD));
                return;
            }
            if let Err(error) = self.read_order(inputs.names, plan, ranges, (inner, list), reading) {
                reading.issues.push(error);
            }
            return;
        }
        let unread_order = plan.parsed.head.is_order_form() && plan.parsed.body.is_err();
        if unread_order && guard.is_some() {
            reading.issues.push(self.act_piece(act_span, "if", ORDER_GUARD));
            return;
        }
        let text = match &plan.parsed.body {
            Ok(syntax) => {
                census::act(census::ACT_PLAN, "store_text");
                census::amount(census::ACT_PLAN, "store_text_bytes", syntax.view.text().len());
                PlanText { syntax, source: pass.store.text(syntax.view.text()), cell: act_span.key() }
            }
            Err(failure) => {
                census::act(census::ACT_PLAN, "lex_failed");
                reading.issues.push(self.inside(act_span, lex_error(*failure)));
                return;
            }
        };
        for &(from, to) in &plan.pieces {
            census::act(census::ACT_PLAN, "piece");
            reading.spans.push((from, to, act_span));
            let consumed = match guard {
                Some(PlanGuard::Consumed(GuardSite::Slot(slot))) => Some(*slot),
                _ => None,
            };
            let scope = ActScope { names: inputs.names, first: from, last: to, merge: plan.is_merge, consumed };
            if let Err(error) = self.read_piece(inputs, plan, (&text, pass), &scope, reading) {
                reading.issues.push(error);
                reading.unreadable[from..=to].fill(true);
            }
        }
    }

    fn read_order(&self, names: &Names, plan: &ActPlan<'t, '_>, ranges: &[(usize, usize)], (inner, list): (&str, &TargetList), reading: &mut ActReading<'t, '_>) -> Located<()> {
        let act_span = plan.span;
        if !plan.act_line {
            return Err(self.at(act_span, "order is used only as an action line (`a, b => order(b, a)`)"));
        }
        let mut sorted_ranges = ranges.to_vec();
        sorted_ranges.sort_unstable();
        let [(from, to)] = format::merge_adjacent(&sorted_ranges)[..] else {
            return Err(self.at(act_span, "order target slots must be contiguous"));
        };
        let listed = names
            .resolve_refs(inner, list, AbsentItems::Resolve)
            .map_err(|error| self.inside(act_span, error.shifted("order(".len())))?;
        let perm: Vec<usize> = listed.iter().flat_map(|&(first, last)| first..=last).collect();
        let mut sorted = perm.clone();
        sorted.sort_unstable();
        if from == to || sorted != (from..=to).collect::<Vec<_>>() {
            return Err(self.at(act_span, "order must list each slot of a left range of two or more slots exactly once (counted by expanded slots)"));
        }
        let field = act_field(from, to);
        if self.stage != rs::Stage::Grammar {
            return Err(self.act_piece(act_span, field, "order is used only in grammar stage tables (grammar)"));
        }
        if reading.order.is_some() {
            return Err(self.act_piece(act_span, field, "only one order per row"));
        }
        reading.spans.push((from, to, act_span));
        reading.order = Some((from, to, perm));
        Ok(())
    }

    fn read_piece<'x>(
        &self,
        inputs: &ActInputs<'_, '_, 't>,
        plan: &ActPlan<'t, 's>,
        (text, pass): (&PlanText<'_, 'x>, ReadPass<'x>),
        scope: &ActScope,
        reading: &mut ActReading<'t, 'x>,
    ) -> Located<()>
    where
        's: 'x,
    {
        let piece = PieceAt { span: plan.span, from: scope.first, to: scope.last };
        let guard = self.piece_guard(inputs, plan, piece, scope)?;
        let rebuild = if self.stage == rs::Stage::Analysis {
            text.rebuild(pass, self.stage, piece.to, scope)
                .map_err(|failure| self.piece_failure(piece, text, scope, failure))?
        } else {
            None
        };
        match rebuild {
            Some(act) => self.read_rebuild(inputs, piece, guard, act, reading),
            None => self.read_slots(inputs, piece, guard, (text, pass), scope, reading),
        }
    }

    fn piece_failure(&self, piece: PieceAt<'t>, text: &PlanText<'_, '_>, scope: &ActScope, failure: ReadFailure) -> SyntaxError {
        match text.audit(self.text(piece.span), scope) {
            Err(error) => self.inside(piece.span, error),
            Ok(()) => self.piece_shown(piece.span, failure.shown, piece.field(), failure.message).in_phase(Phase::Act),
        }
    }

    fn piece_error(&self, piece: PieceAt<'t>, message: &str) -> SyntaxError {
        self.act_piece(piece.span, piece.field(), message)
    }

    fn piece_guard<'p>(&self, inputs: &ActInputs<'_, '_, 't>, plan: &'p ActPlan<'t, 's>, piece: PieceAt<'t>, scope: &ActScope) -> Located<Option<&'p PlanGuard<'s>>> {
        let Ok(Some(guard)) = &plan.guard else { return Ok(None) };
        Self::validate_guard(guard, inputs.slots, inputs.ctx_blocks, scope.names).map_err(|message| self.piece_error(piece, &message))?;
        Ok(Some(guard))
    }

    fn piece_overlap(&self, piece: PieceAt<'t>, guarded: bool, covered: &[bool], clashes_rebuild: impl FnOnce() -> bool) -> Option<SyntaxError> {
        let taken = !guarded && covered[piece.from..=piece.to].iter().any(|&seen| seen);
        let overlap = taken.then(|| self.piece_error(piece, "action slots overlap"));
        overlap.or_else(|| clashes_rebuild().then(|| self.piece_error(piece, REBUILD_RANGE_OVERLAP)))
    }

    fn read_rebuild<'x>(
        &self,
        inputs: &ActInputs<'_, '_, 't>,
        piece: PieceAt<'t>,
        guard: Option<&PlanGuard<'s>>,
        act: cp::ActSpec<'x>,
        reading: &mut ActReading<'t, 'x>,
    ) -> Located<()>
    where
        's: 'x,
    {
        let PieceAt { span, from, to } = piece;
        let slots = inputs.slots;
        let merging = matches!(act, cp::ActSpec::Merge { .. });
        if merging && from == to {
            return Err(self.piece_error(piece, "merge needs two or more slots (one of them a token)"));
        }
        let single = if merging { &slots[from..=from] } else { &slots[from..=to] };
        if single.iter().any(|slot| slot.quant != rs::Quant::One) {
            return Err(self.piece_error(piece, "the split slot and the first merge slot must each be one token (the remaining merge slots may be `?` or `*`)"));
        }
        let guarded = guard.is_some();
        let clashes_rebuild = || reading.rebuild_straddled(from, to);
        let overlap = self.piece_overlap(piece, guarded, &reading.covered, clashes_rebuild);
        let checked = self.check_act_refs(span, &piece.field(), slots, &act, inputs.ctx_blocks, None);
        if overlap.is_none() && checked.is_ok() {
            reading.rebuilt.push((from, to));
            if !guarded {
                reading.covered[from..=to].fill(true);
            }
            let guard = guard.map(|guard| guard.at(from));
            Self::add_case(&mut reading.entries[from], CaseSpec { guard, act, marks: Vec::new() });
        }
        Self::overlap_after_read(overlap, checked, reading)
    }

    fn read_slots<'x>(
        &self,
        inputs: &ActInputs<'_, '_, 't>,
        piece: PieceAt<'t>,
        guard: Option<&PlanGuard<'s>>,
        (text, pass): (&PlanText<'_, 'x>, ReadPass<'x>),
        scope: &ActScope,
        reading: &mut ActReading<'t, 'x>,
    ) -> Located<()>
    where
        's: 'x,
    {
        let PieceAt { from, to, .. } = piece;
        let guarded = guard.is_some();
        let clashes_rebuild = || reading.inside_rebuild(from, to);
        let overlap = self.piece_overlap(piece, guarded, &reading.covered, clashes_rebuild);
        let read = text
            .action(pass, self.stage, scope)
            .map_err(|failure| self.piece_failure(piece, text, scope, failure))
            .and_then(|action| {
                let record_into = overlap.is_none().then_some(&mut reading.entries[..]);
                self.add_slot_cases(inputs, piece, guard, action, scope.consumed, record_into)
            });
        if !guarded && overlap.is_none() && read.is_ok() {
            reading.covered[from..=to].fill(true);
        }
        Self::overlap_after_read(overlap, read, reading)
    }

    fn add_slot_cases<'x>(
        &self,
        inputs: &ActInputs<'_, '_, 't>,
        piece: PieceAt<'t>,
        guard: Option<&PlanGuard<'s>>,
        action: cp::ActSpec<'x>,
        consumed: Option<usize>,
        mut record_into: Option<&mut [SlotCases<'x>]>,
    ) -> Located<()>
    where
        's: 'x,
    {
        let slot_range = piece.from..=piece.to;
        let per_slot = std::iter::repeat_n(action, slot_range.clone().count());
        for (slot, parsed) in slot_range.zip(per_slot) {
            let guard = guard.map(|guard| guard.at(slot));
            if inputs.slots[slot].quant.is_repeat() && matches!(parsed, cp::ActSpec::Copy { .. }) {
                return Err(self.piece_error(piece, "copy cannot be given to a repeat slot (only blank, blank(name), lemma, retag, token)"));
            }
            self.check_act_refs(piece.span, &piece.field(), inputs.slots, &parsed, inputs.ctx_blocks, consumed)?;
            if let Some(entries) = record_into.as_deref_mut() {
                Self::add_case(&mut entries[slot], CaseSpec { guard, act: parsed, marks: Vec::new() });
            }
        }
        Ok(())
    }

    fn validate_guard(guard: &PlanGuard<'s>, slots: &[rs::Slot], ctx_blocks: [Option<&CtxBlock>; 2], names: &Names) -> Result<(), String> {
        match (guard, guard.site()) {
            (PlanGuard::Consumed(_), Some(GuardSite::Slot(slot))) if slots[slot].quant != rs::Quant::Opt && !names.lead_slots.contains(&slot) => {
                Err("`if name` asks whether a `?` slot consumed a token (the slot must be `?`)".to_string())
            }
            (PlanGuard::Cond { .. }, Some(GuardSite::Slot(slot))) if !matches!(slots[slot].quant, rs::Quant::One | rs::Quant::Opt) => {
                Err("the slot of `if name: condition` must consume one token (including `?`)".to_string())
            }
            (_, Some(GuardSite::Context(side, _))) => {
                let block = ctx_blocks[usize::from(side == ir::Side::Right)];
                if block.is_some_and(|block| has_lazy(&block.flat())) {
                    Err("`if` cannot be put on a context column item with a lazy repeat (`*?`, `*N?`)".to_string())
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        }
    }

    fn add_case<'c>(cases: &mut SlotCases<'c>, case: CaseSpec<'c>) {
        let default_at = cases.iter().position(|seen| seen.guard.is_none());
        match (case.guard.is_some(), default_at) {
            (true, Some(at)) => cases.insert(at, case),
            (true, None) => cases.push(case),
            (false, Some(at)) => cases[at] = case,
            (false, None) => cases.push(case),
        }
    }

    fn overlap_after_read(overlap: Option<SyntaxError>, read: Located<()>, reading: &mut ActReading<'_, '_>) -> Located<()> {
        match (overlap, read) {
            (None, read) => read,
            (Some(overlap), Ok(())) => Err(overlap),
            (Some(overlap), Err(error)) => {
                reading.issues.push(overlap);
                Err(error)
            }
        }
    }

    fn attach_marks(&self, node: &'t RewriteRuleInput, names: &Names, reading: &mut ActReading) {
        for line in &node.lines {
            let RewriteLineInput::Mark { refs, name } = line else { continue };
            self.attach_mark_line(refs.span(), name.span(), names, reading);
        }
    }

    fn attach_mark_line(&self, refs: CellSpan<'t>, name: CellSpan<'t>, names: &Names, reading: &mut ActReading) {
        let ranges = match names.resolve(self.text(refs)) {
            Ok(ranges) => ranges,
            Err(error) => {
                reading.issues.push(self.inside(refs, error));
                return;
            }
        };
        let merged = format::merge_adjacent(&ranges);
        let mark = match cp::parse_mark(self.text(name), self.text(name)) {
            Ok(mark) => mark,
            Err(failure) => {
                reading.issues.push(self.mark_error(name, merged[0], failure.message));
                return;
            }
        };
        for (from, to) in merged {
            for slot in from..=to {
                if reading.unreadable[slot] {
                    continue;
                }
                let refused = |message: &str| self.mark_error(name, (from, to), message);
                Self::mark_cases(&mut reading.entries[slot], mark, &mut reading.issues, refused);
            }
        }
    }

    fn mark_error(&self, name: CellSpan<'t>, (from, to): (usize, usize), message: impl Into<String>) -> SyntaxError {
        let field = format!("mark {}", if from == to { from.to_string() } else { format!("{from}..{to}") });
        self.whole_piece(name, field, message).in_phase(Phase::Mark)
    }

    fn mark_cases(cases: &mut SlotCases<'_>, mark: rs::Mark, issues: &mut Vec<SyntaxError>, refused: impl Fn(&str) -> SyntaxError) {
        if cases.is_empty() {
            issues.push(refused("a mark is put on a slot with no action"));
            return;
        }
        for case in cases.iter_mut() {
            match Self::mark_refusal(case, mark) {
                Some(message) => issues.push(refused(message)),
                None => case.marks.push(mark),
            }
        }
    }

    fn mark_refusal(case: &CaseSpec<'_>, mark: rs::Mark) -> Option<&'static str> {
        if matches!(case.act, cp::ActSpec::Keep) {
            Some("a mark cannot be put on a keep action (it does not change the token)")
        } else if case.marks.iter().any(|seen| seen.group() == mark.group()) {
            Some("two marks of the same kind cannot be put on one token (one retag mark, moved_comma, one drop_*, kana_name, collocation, elongated, one of hou_person, hou_side or hou_unknown)")
        } else {
            None
        }
    }

    fn check_act_refs(&self, span: CellSpan<'t>, field: &str, slots: &[rs::Slot], act: &cp::ActSpec, ctx_blocks: [Option<&CtxBlock>; 2], consumed: Option<usize>) -> Located<()> {
        for used in act.refs() {
            match used.place {
                rs::Place::Left(item) | rs::Place::Right(item) => {
                    let block = if matches!(used.place, rs::Place::Left(_)) { ctx_blocks[0] } else { ctx_blocks[1] };
                    let flat = block.map(CtxBlock::flat).unwrap_or_default();
                    if usize::from(item) >= flat.len() {
                        return Err(self.act_piece(span, field, "the reference is outside the context column items"));
                    }
                    if has_lazy(&flat) {
                        return Err(self.act_piece(span, field, "a context column with a lazy repeat (`*?`, `*N?`) cannot be referenced"));
                    }
                }
                rs::Place::Slot(at) => match usize::try_from(at).ok().and_then(|target| slots.get(target)) {
                    None => return Err(self.act_piece(span, field, "the reference position is outside the pattern")),
                    Some(target) if target.quant != rs::Quant::One && usize::try_from(at).ok() != consumed && !(used.text && matches!(used.col, rs::Col::Surface | rs::Col::Lemma | rs::Col::LemmaBase | rs::Col::Kana)) => {
                        return Err(self.act_piece(span, field, "a reference cannot point to an optional or repeat slot ($name.s, l, lb and k values read the matched tokens joined)"));
                    }
                    Some(_) => {}
                },
            }
        }
        Ok(())
    }
}
