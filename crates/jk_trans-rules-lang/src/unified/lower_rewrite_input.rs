use super::act_clause::{ClauseError, cut_act_head, cut_arrowed_clause, has_spaced_arrow};
use super::error::{Result, Span, UnifiedError, not_lowered};
use crate::act_ast::ParsedAction;
use crate::act_grammar::{TargetList, parse_action, target_list};
use crate::census;
use jk_trans_rules_ir::census_switch;
use super::hir::{Clause, File, Fragment, TextOrigin};
use super::admit::Admitted;
use super::admit_rewrite::{RewriteItem, admit_rewrite};
use super::lower_common::{SourceMap, bound_error};
use super::lower_rewrite::{ContextPlan, ItemPlan, PlanQuant, RejectPlan, RulePlan, SlotPlan, check_extern_guard, plan_rule};
use super::parser::JOIN_WORD;
use jk_trans_rules_ir::value_text::outside_quotes;
use std::rc::Rc;

use crate::rewrite_syntax::Quant as SlotQuant;
use crate::syntax::{CtxKind, find_out, is_ident, split_atom, split_name, word_rest};

const REJECT_JOINER: &str = " & ";
const COMMENT_MARK: &str = "#";
const TRIM_OPTION: &str = "trim";
const STRIP_OPTION: &str = "strip";
const TREE_PHASE: &str = "branch";

#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub text_at: u32,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug)]
pub struct RuleCell {
    pub file: u32,
    pub id: u32,
    pub text: String,
    pub line: usize,
    pub column: usize,
    pub segments: Vec<Segment>,
}

fn narrow(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

impl RuleCell {
    pub fn position(&self, offset: usize) -> (usize, usize) {
        let passed = self.segments.partition_point(|segment| segment.text_at as usize <= offset);
        match passed.checked_sub(1).map(|last| self.segments[last]) {
            Some(segment) => (segment.line as usize, segment.column as usize + offset - segment.text_at as usize),
            None => (self.line, self.column + offset),
        }
    }

    fn segments_within(&self, offset: usize, len: usize) -> Vec<Segment> {
        let shift = narrow(offset);
        self.segments
            .iter()
            .filter(|segment| (offset + 1..=offset + len).contains(&(segment.text_at as usize)))
            .map(|segment| Segment { text_at: segment.text_at - shift, ..*segment })
            .collect()
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    fn span(&self) -> Span {
        let first = self.text.split('\n').next().unwrap_or("");
        Span { line: self.line, column: self.column, len: first.len().max(1) }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

pub struct ActCell {
    pub cell: RuleCell,
    pub(crate) parsed: ParsedAction,
}

impl ActCell {
    fn read(cell: RuleCell) -> Self {
        let parsed = census_switch::paused(|| parse_action(&cell.text));
        ActCell { cell, parsed }
    }
}

pub struct RewriteSlotInput {
    pub name: Option<RuleCell>,
    pub cond: RuleCell,
    pub quant: SlotQuant,
    pub act: Option<ActCell>,
}

pub struct RewriteCtxItemInput {
    pub name: Option<RuleCell>,
    pub cond: RuleCell,
    pub quant: SlotQuant,
}

pub struct RewriteCtxInput {
    pub kind: CtxKind,
    pub kw: RuleCell,
    pub items: Vec<RewriteCtxItemInput>,
    pub repeat: bool,
    pub inner: bool,
}

pub enum RewriteLineInput {
    Slot(RewriteSlotInput),
    Act { refs: RuleCell, list: TargetList, guard: Option<RuleCell>, act: ActCell },
    Left { value: RuleCell },
    Right { value: RuleCell },
    Reject { value: RuleCell },
    Text { refs: RuleCell, list: TargetList, trim: Option<RuleCell>, strip: Option<RuleCell>, cond: RuleCell },
    Anchor { refs: RuleCell, over: Option<RuleCell> },
    Mark { refs: RuleCell, name: RuleCell },
    Ctx(RewriteCtxInput),
}

pub struct RewriteRuleInput {
    pub line: usize,
    pub id: RuleCell,
    pub join: Option<RuleCell>,
    pub lines: Vec<RewriteLineInput>,
}

pub(crate) struct RewriteFile {
    pub rules: Vec<RewriteRuleInput>,
    pub file: Rc<File>,
}

struct CellMaker<'m, 's> {
    file: u32,
    map: &'m SourceMap<'s>,
    head_line: usize,
    region: (usize, usize),
    used: Vec<(usize, usize)>,
    ids: &'m mut u32,
}

impl CellMaker<'_, '_> {
    fn next_id(&mut self) -> u32 {
        let id = *self.ids;
        *self.ids += 1;
        id
    }

    fn head_range(&self) -> (usize, usize) {
        (self.map.line_start(self.head_line), self.map.line_end(self.head_line))
    }

    fn free_at(&self, search: (usize, usize), needle: &str) -> Option<usize> {
        if needle.is_empty() {
            return None;
        }
        self.map.text[search.0..search.1].match_indices(needle).map(|(at, _)| search.0 + at).find(|&start| {
            let end = start + needle.len();
            !self.used.iter().any(|&(from, to)| start < to && end > from)
        })
    }

    fn place(&mut self, text: &str, needle: &str, search: (usize, usize)) -> RuleCell {
        let id = self.next_id();
        let (line, column) = match self.free_at(search, needle) {
            Some(start) => {
                self.used.push((start, start + needle.len()));
                self.map.position(start)
            }
            None => (self.head_line, self.map.indent_of(self.head_line)),
        };
        RuleCell { file: self.file, id, text: text.to_string(), line, column, segments: Vec::new() }
    }

    fn cell(&mut self, text: &str) -> RuleCell {
        self.place(text, text, self.region)
    }

    fn head_cell(&mut self, text: &str) -> RuleCell {
        self.place(text, text, self.head_range())
    }

    fn at(&mut self, text: &str, at: usize) -> RuleCell {
        let id = self.next_id();
        let (line, column) = self.map.position(at);
        RuleCell { file: self.file, id, text: text.to_string(), line, column, segments: Vec::new() }
    }

    fn located(&mut self, text: &str, fragment: Fragment) -> RuleCell {
        let id = self.next_id();
        let (line, column) = self.map.position(fragment.origin.file_at);
        let segments = fragment
            .origin
            .breaks
            .iter()
            .map(|line_break| {
                let (line, column) = self.map.position(line_break.file_at);
                Segment { text_at: narrow(fragment.text_at + line_break.text_at), line: narrow(line), column: narrow(column) }
            })
            .collect();
        RuleCell { file: self.file, id, text: text.to_string(), line, column, segments }
    }

    fn condition(&mut self, text: &str, origin: &TextOrigin) -> RuleCell {
        self.located(text, Fragment { text_at: 0, text, origin })
    }

    fn clause(&mut self, clause: &Clause) -> RuleCell {
        self.reserve(clause.fragment(0));
        self.located(&clause.text, clause.fragment(0))
    }

    fn reserve(&mut self, fragment: Fragment) {
        let breaks = &fragment.origin.breaks;
        debug_assert_eq!(fragment.text.matches('\n').count(), breaks.len());
        let file_ats = std::iter::once(fragment.origin.file_at).chain(breaks.iter().map(|line_break| line_break.file_at));
        for (line, file_at) in fragment.text.split('\n').zip(file_ats) {
            debug_assert_eq!(self.map.text.get(file_at..file_at + line.len()), Some(line));
            self.used.push((file_at, file_at + line.len()));
        }
    }

    fn quant(&self, planned: &PlanQuant) -> Result<SlotQuant> {
        planned.bound.map_err(|bound| bound_error(self.map, bound, &planned.span))
    }

    fn hinted(&mut self, text: &str, hint: &str) -> RuleCell {
        self.place(text, hint, self.region)
    }

    fn keyword(&mut self, word: &str) -> RuleCell {
        let id = self.next_id();
        let found = self.region_lines().find_map(|line| {
            let start = self.map.line_start(line) + self.map.indent_of(line);
            let text = &self.map.text[start..self.map.line_end(line)];
            let spaced = text.strip_prefix(word).is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace));
            (spaced && !self.used.iter().any(|&(from, to)| start < to && start + word.len() > from)).then_some(start)
        });
        let (line, column) = match found {
            Some(start) => {
                self.used.push((start, start + word.len()));
                self.map.position(start)
            }
            None => (self.head_line, self.map.indent_of(self.head_line)),
        };
        RuleCell { file: self.file, id, text: word.to_string(), line, column, segments: Vec::new() }
    }

    fn region_lines(&self) -> std::ops::RangeInclusive<usize> {
        self.map.position(self.region.0).0..=self.map.position(self.region.1.saturating_sub(1)).0
    }

    fn piece(&mut self, base: &RuleCell, part: &str) -> RuleCell {
        let offset = part.as_ptr() as usize - base.text.as_ptr() as usize;
        let (line, column) = base.position(offset);
        let segments = base.segments_within(offset, part.len());
        RuleCell { file: self.file, id: self.next_id(), text: part.to_string(), line, column, segments }
    }
}

fn split_last_word(text: &str) -> Option<(&str, &str)> {
    (!text.is_empty()).then(|| {
        let gap = outside_quotes(text).filter(|(_, c)| c.is_whitespace()).last();
        gap.map_or(("", text), |(at, c)| (&text[..at], &text[at + c.len_utf8()..]))
    })
}

struct RuleBuilder<'m, 's> {
    cells: CellMaker<'m, 's>,
    lines: Vec<RewriteLineInput>,
}

fn fail<T>(at: &RuleCell, message: &str) -> Result<T> {
    Err(UnifiedError::at(at.span(), message))
}

impl RuleBuilder<'_, '_> {
    fn anchor_line(&mut self, value: &Clause) -> Result<()> {
        let base = self.cells.clause(value);
        if base.text.is_empty() {
            return fail(&base, "no anchor value");
        }
        let (refs, over) = match split_atom(&base.text) {
            Some((refs, over)) => (refs.trim_end(), Some(over.trim_start())),
            None => (base.text.as_str(), None),
        };
        if over.is_some_and(str::is_empty) {
            return fail(&base, "the anchor value `s=value` is missing");
        }
        let refs = self.cells.piece(&base, refs);
        let over = over.map(|over| self.cells.piece(&base, over));
        self.lines.push(RewriteLineInput::Anchor { refs, over });
        Ok(())
    }

    fn text_line(&mut self, value: &Clause) -> Result<()> {
        let base = self.cells.clause(value);
        let Some((head, cond)) = split_atom(&base.text) else {
            return fail(&base, "text is `text ref [trim(chars)] [strip(chars)]: cond`");
        };
        let (head, cond) = (head.trim(), cond.trim());
        if cond.is_empty() {
            return fail(&base, "no text condition");
        }
        let (mut rest, mut trim, mut strip): (&str, Option<&str>, Option<&str>) =
            (head, None, None);
        while let Some((front, last)) = split_last_word(rest) {
            let option = |name: &str| last.strip_prefix(name).and_then(|inner| inner.strip_prefix('(')).and_then(|inner| inner.strip_suffix(')'));
            if let Some(chars) = option(TRIM_OPTION) {
                if trim.replace(chars).is_some() {
                    return fail(&base, "duplicate trim");
                }
            } else if let Some(chars) = option(STRIP_OPTION) {
                if strip.replace(chars).is_some() {
                    return fail(&base, "duplicate strip");
                }
            } else {
                break;
            }
            rest = front.trim_end();
        }
        if rest.is_empty() {
            return fail(&base, "no text reference");
        }
        let list = target_list(rest);
        let refs = self.cells.piece(&base, rest);
        let trim = trim.map(|chars| self.cells.piece(&base, chars));
        let strip = strip.map(|chars| self.cells.piece(&base, chars));
        let cond = self.cells.piece(&base, cond);
        self.lines.push(RewriteLineInput::Text { refs, list, trim, strip, cond });
        Ok(())
    }

    fn mark_line(&mut self, clause: &Clause) -> Result<()> {
        let base = self.cells.clause(clause);
        let (_, rest) = word_rest(&base.text);
        let Some((refs, name)) = rest.rsplit_once(char::is_whitespace) else {
            return fail(&base, "mark is `mark ref mark`");
        };
        let refs = self.cells.piece(&base, refs.trim());
        let name = self.cells.piece(&base, name);
        self.lines.push(RewriteLineInput::Mark { refs, name });
        Ok(())
    }

    fn act_clause(&mut self, clause: &Clause) -> Result<()> {
        let base = self.cells.clause(clause);
        let cut = match cut_arrowed_clause(&base.text) {
            Ok(cut) => cut,
            Err(error) => return fail(&base, error.message()),
        };
        let head = self.cells.piece(&base, cut.head);
        let act = ActCell::read(self.cells.piece(&base, cut.act));
        self.act_line(&head, act)
    }

    fn act_line(&mut self, head_cell: &RuleCell, act: ActCell) -> Result<()> {
        let act_head = match cut_act_head(&head_cell.text) {
            Ok(act_head) => act_head,
            Err(error) => return fail(head_cell, error.message()),
        };
        let guard = act_head.guard.map(|guard| self.cells.piece(head_cell, guard));
        let refs = self.cells.piece(head_cell, act_head.refs);
        let form = if guard.is_some() { "clause_line_act_guard" } else { "clause_line_act" };
        self.lines.push(RewriteLineInput::Act { refs, list: act_head.list, guard, act });
        census::act(census::ACT_BUILD, form);
        Ok(())
    }

    fn slot_line(&mut self, head_cell: &RuleCell, act: Option<ActCell>, quant: SlotQuant) -> Result<()> {
        let (name, cond) = split_name(&head_cell.text);
        if let Some(name) = name
            && !is_ident(name)
        {
            return fail(head_cell, "a name is a non-reserved word of letters, digits and _ (it cannot start with a digit)");
        }
        if cond.is_empty() {
            return fail(head_cell, "no slot condition");
        }
        let name = name.map(|name| self.cells.piece(head_cell, name));
        let cond = self.cells.piece(head_cell, cond);
        self.lines.push(RewriteLineInput::Slot(RewriteSlotInput { name, cond, quant, act }));
        Ok(())
    }

    fn slot(&mut self, slot: &SlotPlan) -> Result<()> {
        let cond = self.cells.condition(&slot.text, &slot.cond_origin);
        let act = slot.action.as_ref().map(|action| ActCell::read(self.cells.clause(action)));
        if act.is_some() {
            census::act(census::ACT_BUILD, if slot.name.is_some() { "slot_action_named" } else { "slot_action_unnamed" });
        }
        if let Some(act) = &act
            && has_spaced_arrow(&act.cell.text)
        {
            census::act(census::ACT_BUILD, "slot_error_second_arrow");
            return fail(&act.cell, ClauseError::SecondArrow.message());
        }
        let quant = self.cells.quant(&slot.quant)?;
        let Some(name) = &slot.name else {
            let had_action = act.is_some();
            let lined = self.slot_line(&cond, act, quant);
            if had_action && lined.is_ok() {
                census::act(census::ACT_BUILD, "slot_line_slot");
            }
            return lined;
        };
        if !is_ident(&name.text) {
            return fail(&cond, "a name is a non-reserved word of letters, digits and _ (it cannot start with a digit)");
        }
        if cond.text.is_empty() {
            return fail(&cond, "no slot condition");
        }
        let name = Some(self.cells.at(&name.text, name.at));
        self.lines.push(RewriteLineInput::Slot(RewriteSlotInput { name, cond, quant, act }));
        Ok(())
    }

    fn context_item(&mut self, kind: CtxKind, item: &ItemPlan) -> Result<RewriteCtxItemInput> {
        let whole = self.cells.condition(&item.text, &item.cond_origin);
        let quant = self.cells.quant(&item.quant)?;
        let (name, cond) = match &item.name {
            Some(name) => (Some(self.cells.at(&name.text, name.at)), whole),
            None => {
                let (name, cond) = split_name(&whole.text);
                (name.map(|name| self.cells.piece(&whole, name)), self.cells.piece(&whole, cond))
            }
        };
        if let Some(name) = &name {
            if !is_ident(&name.text) {
                return fail(name, "a name is a non-reserved word of letters, digits and _ (it cannot start with a digit)");
            }
            if kind.is_reject() {
                return fail(name, "an item of a reject block cannot be named (nothing refers to it)");
            }
            if kind.is_tree() {
                return fail(name, "an item of a head·dep block cannot be named (tokens of another phrase cannot be referred to)");
            }
        }
        if cond.text.is_empty() {
            return fail(&cond, "a context item has no condition");
        }
        if has_spaced_arrow(&cond.text) {
            return fail(&cond, "a context item cannot take an action (`=>` cannot be used)");
        }
        Ok(RewriteCtxItemInput { name, cond, quant })
    }

    fn context(&mut self, kind: CtxKind, context: &ContextPlan) -> Result<()> {
        self.context_step(kind, context, false)
    }

    fn context_step(&mut self, kind: CtxKind, context: &ContextPlan, inner: bool) -> Result<()> {
        if context.inline {
            let item = &context.items[0];
            let value = self.cells.condition(&item.text, &item.cond_origin);
            self.lines.push(match kind {
                CtxKind::Left => RewriteLineInput::Left { value },
                _ => RewriteLineInput::Right { value },
            });
            return Ok(());
        }
        let head = <&str>::from(kind);
        let keyword = head.split_whitespace().next().unwrap_or(head);
        let kw = self.cells.keyword(keyword);
        if context.items.is_empty() && context.inner.is_none() {
            return fail(&kw, &format!("the {head} block is empty (it needs at least one item)"));
        }
        let mut items = Vec::new();
        for item in &context.items {
            items.push(self.context_item(kind, item)?);
        }
        let repeat = context.repeat;
        self.lines.push(RewriteLineInput::Ctx(RewriteCtxInput { kind, kw, items, repeat, inner }));
        if let Some(step) = &context.inner {
            self.context_step(step.0, &step.1, true)?;
        }
        Ok(())
    }

    fn reject(&mut self, reject: &RejectPlan) -> Result<()> {
        match reject {
            RejectPlan::Inline(text) => {
                let first = text.split(REJECT_JOINER).next().unwrap_or(text);
                let value = self.cells.hinted(text, first);
                self.lines.push(RewriteLineInput::Reject { value });
                Ok(())
            }
            RejectPlan::Block(kind, context) => self.context(*kind, context),
        }
    }
}

fn context_texts(context: &Option<ContextPlan>) -> impl Iterator<Item = &str> {
    context.iter().flat_map(|context| context.items.iter().map(|item| item.text.as_str()))
}

fn context_chain_texts(context: &ContextPlan) -> Vec<&str> {
    let mut texts: Vec<&str> = context.items.iter().map(|item| item.text.as_str()).collect();
    if let Some(step) = &context.inner {
        texts.extend(context_chain_texts(&step.1));
    }
    texts
}

fn body_texts(plan: &RulePlan) -> Vec<&str> {
    let mut texts: Vec<&str> = plan.anchor.iter().map(|clause| clause.text.as_str()).collect();
    texts.extend(context_texts(&plan.left));
    for slot in &plan.slots {
        texts.push(slot.text.as_str());
        texts.extend(slot.action.as_ref().map(|action| action.text.as_str()));
    }
    texts.extend(context_texts(&plan.right));
    for (_, context) in plan.extras.iter().chain(&plan.trees) {
        texts.extend(context_chain_texts(context));
    }
    for reject in &plan.rejects {
        match reject {
            RejectPlan::Inline(text) => texts.push(text.as_str()),
            RejectPlan::Block(_, context) => texts.extend(context.items.iter().map(|item| item.text.as_str())),
        }
    }
    texts.extend(plan.texts.iter().map(|clause| clause.text.as_str()));
    texts
}

fn reject_trailing_comment(builder: &mut RuleBuilder, plan: &RulePlan) -> Result<()> {
    let tail = plan.acts.iter().chain(&plan.marks).map(|clause| clause.text.as_str());
    for text in body_texts(plan).into_iter().chain(tail) {
        if find_out(text, COMMENT_MARK).is_some() {
            let cell = builder.cells.cell(text);
            return fail(&cell, "trailing comments are not used (write a comment on its own line)");
        }
    }
    Ok(())
}

fn check_tree_phase(at: Span, plan: &RulePlan, phase: &str) -> Result<()> {
    if plan.trees.is_empty() || phase == TREE_PHASE {
        return Ok(());
    }
    Err(UnifiedError::at(at, format!("`(head …)`·`(dep …)` contexts are used only in the {TREE_PHASE} stage: {phase}")))
}

fn build_rule(map: &SourceMap, file: u32, ids: &mut u32, plan: &RulePlan, region: (usize, usize)) -> Result<RewriteRuleInput> {
    let cells = CellMaker { file, map, head_line: plan.line, region, used: Vec::new(), ids };
    let mut builder = RuleBuilder { cells, lines: Vec::new() };
    reject_trailing_comment(&mut builder, plan)?;
    let id = builder.cells.head_cell(&plan.name);
    let join = plan.joined.then(|| builder.cells.head_cell(JOIN_WORD));
    if let Some(value) = &plan.anchor {
        builder.anchor_line(value)?;
    }
    if let Some(context) = &plan.left {
        builder.context(CtxKind::Left, context)?;
    }
    for slot in &plan.slots {
        builder.slot(slot)?;
    }
    if let Some(context) = &plan.right {
        builder.context(CtxKind::Right, context)?;
    }
    for (kind, context) in plan.extras.iter().chain(&plan.trees) {
        builder.context(*kind, context)?;
    }
    for reject in &plan.rejects {
        builder.reject(reject)?;
    }
    for value in &plan.texts {
        builder.text_line(value)?;
    }
    for line in &plan.acts {
        builder.act_clause(line)?;
    }
    for clause in &plan.marks {
        builder.mark_line(clause)?;
    }
    Ok(RewriteRuleInput { line: plan.line, id, join, lines: builder.lines })
}

pub(super) fn lower_rewrite_file(source: &str, file_index: u32, file: &File) -> std::result::Result<Vec<RewriteRuleInput>, Vec<UnifiedError>> {
    let phase = file.header.phase.name();
    if file.header.phase.rewrite_stage().is_none() {
        return Err(vec![not_lowered(file.header.head, &format!("{phase} phase"))]);
    }
    let map = SourceMap::new(source);
    let Admitted { items, mut errors } = admit_rewrite(file, map.end_line());
    let mut rules = Vec::new();
    let mut ids = 0u32;
    for item in items {
        match item {
            RewriteItem::Module | RewriteItem::RustStep => {}
            RewriteItem::Rule { rule, before } => {
                let last = map.last_code_line(rule.line, before);
                let region = (map.line_start(rule.line), map.line_end(last));
                let built = plan_rule(&map, rule).and_then(|plan| {
                    check_tree_phase(rule.head, &plan, phase)?;
                    build_rule(&map, file_index, &mut ids, &plan, region)
                });
                match built {
                    Ok(input) => rules.push(input),
                    Err(error) => errors.push(error),
                }
            }
            RewriteItem::Extern(decl) => {
                if let Err(error) = check_extern_guard(decl, phase) {
                    errors.push(error);
                }
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(rules)
}
