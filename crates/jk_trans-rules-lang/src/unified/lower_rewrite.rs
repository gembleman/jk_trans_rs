use super::act_clause::{ClausePlan, classify};
use super::error::{Result, Span, UnifiedError, not_lowered};
use super::lower_common::SourceMap;
use super::hir::{Arm, BoundError, Clause, ExternDecl, Guard, LookKind, PatBody, PatItem, Purity, Quant, RuleDecl, TextOrigin};
use super::parser::JOIN_WORD;
use super::pattern::conjuncts;
use crate::census;
use jk_trans_rules_ir::limits::{MAX_TREE_LEVELS, MAX_TREE_REPEATS};
use crate::cst::is_module_name;
use crate::rewrite_syntax::Quant as SlotQuant;
use crate::syntax::CtxKind;
use std::ops::Range;

const ANCHOR_KEY: &str = "anchor";
const TEXT_KEY: &str = "text";
const GUARD_KIND: &str = "guard";
pub(super) const TOK_FRAME: (&str, &str) = ("tok", "Tok");
pub(super) const SEG_FRAME: (&str, &str) = ("seg", "Seg");
const GUARD_RETURN: &str = "bool";
const ANALYSIS_PHASE: &str = "analysis";
const NO_ARM: &str = "none";
const ARM_JOINER: &str = " | ";

pub(super) struct PlanName {
    pub text: String,
    pub at: usize,
}

pub(super) struct PlanQuant {
    pub bound: std::result::Result<SlotQuant, BoundError>,
    pub span: Range<usize>,
}

impl PlanQuant {
    fn plain() -> Self {
        PlanQuant { bound: Ok(SlotQuant::One), span: 0..0 }
    }
}

pub(super) struct SlotPlan {
    pub name: Option<PlanName>,
    pub text: String,
    pub quant: PlanQuant,
    pub cond_origin: TextOrigin,
    pub action: Option<Clause>,
}

pub(super) struct ItemPlan {
    pub name: Option<PlanName>,
    pub text: String,
    pub quant: PlanQuant,
    pub cond_origin: TextOrigin,
}

pub(super) struct ContextPlan {
    pub items: Vec<ItemPlan>,
    pub inline: bool,
    pub repeat: bool,
    pub inner: Option<Box<(CtxKind, ContextPlan)>>,
}

pub(super) enum RejectPlan {
    Inline(String),
    Block(CtxKind, ContextPlan),
}

pub(super) struct RulePlan {
    pub name: String,
    pub line: usize,
    pub joined: bool,
    pub anchor: Option<Clause>,
    pub left: Option<ContextPlan>,
    pub right: Option<ContextPlan>,
    pub extras: Vec<(CtxKind, ContextPlan)>,
    pub trees: Vec<(CtxKind, ContextPlan)>,
    pub slots: Vec<SlotPlan>,
    pub rejects: Vec<RejectPlan>,
    pub texts: Vec<Clause>,
    pub acts: Vec<Clause>,
    pub marks: Vec<Clause>,
}

fn arm_cond(body: &PatBody) -> Option<&String> {
    match body {
        PatBody::Test(test) => Some(test),
        PatBody::Bare(word) if word.starts_with('%') || word == NO_ARM => Some(word),
        _ => None,
    }
}

fn arm_text(map: &SourceMap, arm: &Arm, group: Span) -> Result<String> {
    if let (None, [item]) = (&arm.label, arm.items.as_slice())
        && item.name.is_none()
        && !item.anchor
        && item.quant == Quant::ONE
        && item.action.is_none()
        && let Some(text) = arm_cond(&item.body)
    {
        return Ok(text.clone());
    }
    let at = arm.items.first().map_or(group, |item| map.item_span(item));
    Err(not_lowered(at, "a rewrite group arm that is not a single `%name`·`none`·`[test]` item"))
}

fn group_text(map: &SourceMap, arms: &[Arm], at: Span) -> Result<String> {
    let texts = arms.iter().map(|arm| arm_text(map, arm, at)).collect::<Result<Vec<_>>>()?;
    Ok(texts.join(ARM_JOINER))
}

fn cond_of(map: &SourceMap, item: &PatItem) -> Result<String> {
    match &item.body {
        PatBody::Test(test) => Ok(test.clone()),
        PatBody::Bare(word) if word.starts_with('%') => Ok(word.clone()),
        PatBody::Group(arms) => group_text(map, arms, map.item_span(item)),
        _ => Err(not_lowered(map.item_span(item), "group·head item of a rewrite pattern")),
    }
}

fn cond_origin(item: &PatItem) -> TextOrigin {
    match &item.body {
        PatBody::Group(arms) => arms.first().and_then(|arm| arm.items.first()).map_or_else(|| item.body_origin.clone(), cond_origin),
        _ => item.body_origin.clone(),
    }
}

fn plan_name(item: &PatItem) -> Option<PlanName> {
    let (text, span) = item.name.as_ref().zip(item.name_span.as_ref())?;
    Some(PlanName { text: text.clone(), at: span.start })
}

fn plan_quant(item: &PatItem) -> PlanQuant {
    PlanQuant { bound: item.quant.slot_quant(), span: item.quant_span.clone() }
}

fn item_plan(map: &SourceMap, item: &PatItem) -> Result<ItemPlan> {
    let text = cond_of(map, item)?;
    Ok(ItemPlan { name: plan_name(item), text, quant: plan_quant(item), cond_origin: cond_origin(item) })
}

fn is_plain_test(item: &PatItem) -> bool {
    item.name.is_none() && item.quant == Quant::ONE && matches!(item.body, PatBody::Test(_))
}

fn context_plan(map: &SourceMap, items: &[PatItem], one_line_allowed: bool) -> Result<ContextPlan> {
    if let Some(item) = items.iter().find(|item| item.action.is_some()) {
        return Err(UnifiedError::at(map.item_span(item), "a context item cannot take an action"));
    }
    if let Some(item) = items.iter().find(|item| item.anchor) {
        return Err(UnifiedError::at(map.item_span(item), "a context item cannot take an `@` anchor"));
    }
    if let [only] = items
        && one_line_allowed
        && is_plain_test(only)
    {
        let item = ItemPlan { name: None, text: cond_of(map, only)?, quant: PlanQuant::plain(), cond_origin: cond_origin(only) };
        return Ok(ContextPlan { items: vec![item], inline: true, repeat: false, inner: None });
    }
    let items = items.iter().map(|item| item_plan(map, item)).collect::<Result<Vec<_>>>()?;
    Ok(ContextPlan { items, inline: false, repeat: false, inner: None })
}

fn tree_relation(kind: LookKind) -> Option<(CtxKind, bool)> {
    match kind {
        LookKind::Head => Some((CtxKind::Head, false)),
        LookKind::Dep => Some((CtxKind::Dep, false)),
        LookKind::HeadPlus => Some((CtxKind::Head, true)),
        LookKind::DepPlus => Some((CtxKind::Dep, true)),
        _ => None,
    }
}

#[derive(Clone, Copy, Default)]
struct TreeDepth {
    levels: usize,
    repeats: usize,
}

impl TreeDepth {
    fn enter(self, at: Span, repeat: bool) -> Result<TreeDepth> {
        let deeper = TreeDepth { levels: self.levels + 1, repeats: self.repeats + usize::from(repeat) };
        if deeper.levels > MAX_TREE_LEVELS {
            let message = format!("head·dep blocks are nested too deeply (max {MAX_TREE_LEVELS} levels)");
            return Err(UnifiedError::at(at, message));
        }
        if deeper.repeats > MAX_TREE_REPEATS {
            let message = format!("`(head+ …)`·`(dep+ …)` repeat levels are at most {MAX_TREE_REPEATS}");
            return Err(UnifiedError::at(at, message));
        }
        Ok(deeper)
    }
}

fn tree_plan(
    map: &SourceMap,
    at: Span,
    kind: CtxKind,
    repeat: bool,
    items: &[PatItem],
    above: TreeDepth,
) -> Result<(CtxKind, ContextPlan)> {
    let here = above.enter(at, repeat)?;
    let (inner, own) = match items.split_last() {
        Some((last @ PatItem { body: PatBody::Look { kind: look, items: inner_items }, .. }, own)) => {
            let nested_at = map.item_span(last);
            let Some((inner_kind, inner_repeat)) = tree_relation(*look) else {
                return Err(UnifiedError::at(nested_at, "inside a head·dep block only positive `(head …)`·`(dep …)`·`(head+ …)`·`(dep+ …)` blocks can be nested, at the end of an item (negation `!` is used only outside)"));
            };
            (Some(Box::new(tree_plan(map, nested_at, inner_kind, inner_repeat, inner_items, here)?)), own)
        }
        _ => (None, items),
    };
    if repeat && inner.is_none() {
        return Err(UnifiedError::at(at, "a `(head+ …)`·`(dep+ …)` repeat level needs an inner block"));
    }
    let mut plan = context_plan(map, own, false)?;
    plan.repeat = repeat;
    plan.inner = inner;
    Ok((kind, plan))
}

fn tree_levels(plan: &ContextPlan) -> (usize, usize) {
    let (inner_levels, inner_repeats) = plan.inner.as_deref().map_or((0, 0), |(_, inner)| tree_levels(inner));
    (1 + inner_levels, usize::from(plan.repeat) + inner_repeats)
}

fn pattern_depth(items: &[PatItem]) -> usize {
    let nested = |arms: &[Arm]| arms.iter().map(|arm| pattern_depth(&arm.items)).max().unwrap_or(0);
    let depth_of = |item: &PatItem| match &item.body {
        PatBody::Look { items, .. } => 1 + pattern_depth(items),
        PatBody::Group(arms) | PatBody::HeadGroup { arms, .. } => 1 + nested(arms),
        PatBody::Test(_) | PatBody::Bare(_) | PatBody::Head { .. } => 0,
    };
    items.iter().map(depth_of).max().unwrap_or(0)
}

fn record_tree_limits(rule: &RuleDecl, trees: &[(CtxKind, ContextPlan)]) {
    census::limit(census::REWRITE_PATTERN_DEPTH, pattern_depth(&rule.pattern), || rule.name.clone());
    for (_, tree) in trees {
        let (levels, repeats) = tree_levels(tree);
        census::limit(census::REWRITE_TREE_LEVELS, levels, || rule.name.clone());
        census::limit(census::REWRITE_TREE_REPEATS, repeats, || rule.name.clone());
    }
}

type SidePlans = (Option<ContextPlan>, Vec<(CtxKind, ContextPlan)>);

fn side_plans(map: &SourceMap, kind: CtxKind, blocks: &[&[PatItem]]) -> Result<SidePlans> {
    let Some((first, rest)) = blocks.split_first() else { return Ok((None, Vec::new())) };
    let main = context_plan(map, first, rest.is_empty())?;
    let mut extras = Vec::new();
    for items in rest {
        let plan = context_plan(map, items, false)?;
        extras.push((kind, plan));
    }
    Ok((Some(main), extras))
}

fn guard_span(map: &SourceMap, guard: &Guard, otherwise: Span) -> Span {
    match guard {
        Guard::Atom(atom) => map.clause_span(atom),
        Guard::Not(inner) => guard_span(map, inner, otherwise),
        Guard::And(parts) | Guard::Or(parts) => {
            parts.first().map_or(otherwise, |part| guard_span(map, part, otherwise))
        }
    }
}

fn reject_plans(map: &SourceMap, guard: &Guard, rule_at: Span) -> Result<Vec<RejectPlan>> {
    let mut plans = Vec::new();
    for conjunct in conjuncts(guard) {
        let Guard::Not(inner) = conjunct else {
            return Err(not_lowered(guard_span(map, conjunct, rule_at), "a guard other than `!( … )` in rewrite where"));
        };
        let atoms: Vec<&Guard> = match inner.as_ref() {
            Guard::And(parts) => parts.iter().collect(),
            other => vec![other],
        };
        let mut texts = Vec::new();
        for atom in atoms {
            let Guard::Atom(atom) = atom else {
                return Err(not_lowered(guard_span(map, atom, rule_at), "nested guard inside rewrite where"));
            };
            texts.push(atom.text.clone());
        }
        plans.push(RejectPlan::Inline(texts.join(" & ")));
    }
    Ok(plans)
}

struct Attrs {
    joined: bool,
    anchor: Option<Clause>,
    texts: Vec<Clause>,
}

fn read_attrs(map: &SourceMap, rule: &RuleDecl) -> Result<Attrs> {
    let mut attrs = Attrs { joined: false, anchor: None, texts: Vec::new() };
    for attr in &rule.attrs {
        match attr.key.as_str() {
            JOIN_WORD => attrs.joined = true,
            ANCHOR_KEY => {
                if attrs.anchor.replace(attr.value.clone()).is_some() {
                    return Err(UnifiedError::at(map.clause_span(&attr.value), "`anchor` is used only once"));
                }
            }
            TEXT_KEY => attrs.texts.push(attr.value.clone()),
            _ => return Err(not_lowered(map.clause_span(&attr.value), "ops of a rewrite rule")),
        }
    }
    Ok(attrs)
}

pub(super) fn plan_rule(map: &SourceMap, rule: &RuleDecl) -> Result<RulePlan> {
    let line = rule.line;
    if let Some(require) = &rule.require {
        return Err(not_lowered(guard_span(map, require, rule.head), "require of a rewrite rule"));
    }
    let attrs = read_attrs(map, rule)?;
    let mut slots: Vec<SlotPlan> = Vec::new();
    let mut lefts: Vec<&[PatItem]> = Vec::new();
    let mut rights: Vec<&[PatItem]> = Vec::new();
    let mut look_rejects = Vec::new();
    let mut trees = Vec::new();
    let mut anchor: Option<Clause> = None;
    for item in &rule.pattern {
        match &item.body {
            PatBody::Look { kind: LookKind::Behind, items } => {
                lefts.push(items);
            }
            PatBody::Look { kind: LookKind::Ahead, items } => {
                rights.push(items);
            }
            PatBody::Look { kind: LookKind::NotBehind, items } => {
                look_rejects.push(RejectPlan::Block(CtxKind::RejectLeft, context_plan(map, items, false)?));
            }
            PatBody::Look { kind: LookKind::NotAhead, items } => {
                look_rejects.push(RejectPlan::Block(CtxKind::RejectRight, context_plan(map, items, false)?));
            }
            PatBody::Look { kind, items } => {
                let (tree_kind, repeat) = match kind {
                    LookKind::NotHead => (CtxKind::RejectHead, false),
                    LookKind::NotDep => (CtxKind::RejectDep, false),
                    positive => tree_relation(*positive).unwrap_or((CtxKind::Head, false)),
                };
                trees.push(tree_plan(map, map.item_span(item), tree_kind, repeat, items, TreeDepth::default())?);
            }
            _ => {
                if item.anchor {
                    let Some(name) = plan_name(item) else {
                        return Err(UnifiedError::at(map.item_span(item), "an `@` anchor item needs a name"));
                    };
                    if anchor.is_some() {
                        return Err(UnifiedError::at(map.item_span(item), "the `@` anchor is used only once"));
                    }
                    anchor = Some(Clause {
                        text: name.text,
                        origin: TextOrigin { file_at: name.at, breaks: Vec::new() },
                    });
                }
                let planned = item_plan(map, item)?;
                slots.push(SlotPlan {
                    name: planned.name,
                    text: planned.text,
                    quant: planned.quant,
                    cond_origin: planned.cond_origin,
                    action: item.action.clone(),
                });
            }
        }
    }
    let (left, mut extras) = side_plans(map, CtxKind::Left, &lefts)?;
    let (right, right_extras) = side_plans(map, CtxKind::Right, &rights)?;
    extras.extend(right_extras);
    let anchor = match (anchor, attrs.anchor) {
        (Some(_), Some(value)) => return Err(UnifiedError::at(map.clause_span(&value), "an `@` anchor and an `anchor` line are not used together")),
        (Some(name), None) => Some(name),
        (None, Some(value)) => Some(value),
        (None, None) => None,
    };
    let mut rejects = Vec::new();
    if let Some(guard) = &rule.guard {
        rejects.extend(reject_plans(map, guard, rule.head)?);
    }
    rejects.extend(look_rejects);
    let mut acts = Vec::new();
    let mut marks = Vec::new();
    for clause in &rule.actions {
        match classify(clause).map_err(|error| UnifiedError::at(map.clause_span(clause), error.message()))? {
            ClausePlan::Mark => marks.push(clause.clone()),
            ClausePlan::Line(act) => acts.push(act),
        }
    }
    record_tree_limits(rule, &trees);
    Ok(RulePlan {
        name: rule.name.clone(),
        line,
        joined: attrs.joined,
        anchor,
        left,
        right,
        extras,
        trees,
        slots,
        rejects,
        texts: attrs.texts,
        acts,
        marks,
    })
}

pub(super) fn check_extern_frame(decl: &ExternDecl, (name, ty): (&str, &str)) -> Result<()> {
    if matches!(decl.params.as_slice(), [(found, found_ty)] if found == name && found_ty == ty) {
        return Ok(());
    }
    let wrong = decl.params.iter().position(|(found, found_ty)| found != name || found_ty != ty).unwrap_or(1);
    let at = decl.params_at.get(wrong).copied().unwrap_or(decl.at);
    let message = format!("the frame of extern {} is the single `({name}: {ty})`: {}", decl.kind, decl.name);
    Err(UnifiedError::at(at, message))
}

pub(super) fn check_extern_guard(decl: &ExternDecl, phase: &str) -> Result<()> {
    if phase == ANALYSIS_PHASE {
        return Err(UnifiedError::at(decl.head, "the analysis stage does not use extern guard (there is no dictionary)"));
    }
    if decl.kind != GUARD_KIND {
        return Err(not_lowered(decl.head, &format!("extern {} of the {phase} stage", decl.kind)));
    }
    if !is_module_name(&decl.name) {
        return Err(UnifiedError::at(decl.at, format!("an extern guard name is an [a-z0-9_] word and cannot start with a digit: {}", decl.name)));
    }
    check_extern_frame(decl, TOK_FRAME)?;
    if decl.returns.as_deref() != Some(GUARD_RETURN) {
        let returns_at = decl.returns_at.unwrap_or(decl.at);
        return Err(UnifiedError::at(returns_at, format!("the result type of a rewrite extern guard is `{GUARD_RETURN}`: {}", decl.name)));
    }
    if decl.purity != Purity::Pure {
        return Err(UnifiedError::at(decl.purity_at, format!("a rewrite extern guard takes only `pure`: {}", decl.name)));
    }
    Ok(())
}
