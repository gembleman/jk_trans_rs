use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Cell {
    Slot(usize),
    Left,
    Right,
    Not(usize),
}

pub(super) struct Piece {
    pub(super) f: F,
    pub(super) cell: Cell,
    pub(super) cond: Option<CondRange>,
}

pub(super) struct Ctx<'v> {
    pub(super) left: &'v [SlotIR],
    pub(super) right: &'v [SlotIR],
    pub(super) not: Vec<(bool, &'v [SlotIR])>,
    pub(super) tree: bool,
    pub(super) extra: bool,
}

pub(super) struct Rule<'v> {
    pub(super) view: &'v RewriteIR<'v>,
    pub(super) rule: &'v RuleIR,
    pub(super) id: &'v str,
    pub(super) band: usize,
    pub(super) slots: &'v [SlotIR],
    pub(super) actions: &'v [Option<SlotActionIR>],
    pub(super) ctx: Option<Ctx<'v>>,
    pub(super) anchor: RuleAnchor<'v, AnchorField>,
}

pub fn anchor_of<'v>(view: &RewriteIR<'v>, rule: &RuleIR) -> RuleAnchor<'v, AnchorField> {
    match rule.anchor {
        AnchorIR::Scan => RuleAnchor::Scan,
        AnchorIR::Indexed { field, slot, members } => RuleAnchor::Indexed {
            key: field,
            slot: (slot.0 - rule.slots.start) as usize,
            values: view.slice(members).iter().map(|&member| view.text(member)).collect(),
        },
    }
}

fn view_slot_anchor<'v>(view: &RewriteIR<'v>, slot: &SlotIR) -> Option<(AnchorField, Vec<&'v str>)> {
    [(AnchorField::Surface, TextKey::Surface), (AnchorField::Lemma, TextKey::Lemma)]
        .into_iter()
        .find_map(|(field, key)| slot_key_values(view, slot, key).map(|values| (field, values)))
}

pub(super) fn slot_key_values<'v>(view: &RewriteIR<'v>, slot: &SlotIR, key: TextKey) -> Option<Vec<&'v str>> {
    let terms = view.slice(slot.terms);
    if terms.is_empty() {
        return None;
    }
    let mut values: Vec<&str> = Vec::new();
    for term in terms {
        let pats = view
            .slice(term.conds)
            .iter()
            .filter_map(|cond| match cond.pred {
                PredicateIR::Compare { key: found, values } if !cond.neg && found == key && view.slice(values).iter().all(|pat| pat.mode == CompareMode::Equal) => Some(values),
                _ => None,
            })
            .min_by_key(|values| values.len)?;
        for pat in view.slice(pats) {
            let text = view.text(pat.text);
            if !values.contains(&text) {
                values.push(text);
            }
        }
    }
    Some(values)
}

fn is_function_pos_slot(view: &RewriteIR, slot: &SlotIR) -> bool {
    let function_pos_cond = |cond: &CondIR| match cond.pred {
        PredicateIR::Compare { key: TextKey::Pos, values } => !cond.neg && view.slice(values).iter().all(|pat| is_function_pos(view.text(pat.text))),
        _ => false,
    };
    let terms = view.slice(slot.terms);
    !terms.is_empty() && terms.iter().all(|term| view.slice(term.conds).iter().any(function_pos_cond))
}

pub fn anchor_derivable(view: &RewriteIR, rule: &RuleIR) -> bool {
    let candidates = view
        .slice(rule.slots)
        .iter()
        .take_while(|slot| slot.quant == QuantIR::One)
        .enumerate()
        .filter_map(|(index, slot)| {
            let (key, values) = view_slot_anchor(view, slot)?;
            Some(AnchorCandidate { key, slot: index, values, function_pos: is_function_pos_slot(view, slot) })
        })
        .collect();
    let RuleAnchor::Indexed { key, slot, values } = anchor_of(view, rule) else { return false };
    most_selective_anchor(candidates).is_some_and(|derived| derived.key == key && derived.slot == slot && derived.values == values)
}

impl<'v> Rule<'v> {
    pub(super) fn new(view: &'v RewriteIR<'v>, rule: &'v RuleIR) -> Self {
        let anchor = anchor_of(view, rule);
        let ctx = rule.ctx.map(|ctx| {
            let mut spec = Ctx { left: &[], right: &[], not: Vec::new(), tree: false, extra: false };
            for column in view.slice(ctx.columns) {
                let items = view.slice(column.items);
                match (column.reject, column.side) {
                    (_, ColumnSide::Head | ColumnSide::Dep) => spec.tree = true,
                    (true, side) => spec.not.push((side == ColumnSide::Left, items)),
                    (false, ColumnSide::Left) if spec.left.is_empty() => spec.left = items,
                    (false, ColumnSide::Right) if spec.right.is_empty() => spec.right = items,
                    (false, _) => spec.extra = true,
                }
            }
            spec
        });
        Rule { view, rule, id: view.text(rule.id), band: rule.band as usize, slots: view.slice(rule.slots), actions: view.slice(rule.actions), ctx, anchor }
    }
}

pub(super) fn sorted_values(mut texts: Vec<String>) -> String {
    texts.sort_unstable();
    texts.dedup();
    texts.join("|")
}

fn operand_name(view: &RewriteIR, operand: &OperandIR) -> String {
    format!("Operand {{ key: {:?}, span: {:?}, filters: {:?}, len: {} }}", operand.key, operand.span, view.slice(operand.filters), operand.len)
}

pub(super) fn opaque_name(view: &RewriteIR, pred: &PredicateIR) -> String {
    match *pred {
        PredicateIR::Contains { key, needles } => {
            let texts = view.slice(needles).iter().map(|&needle| view.text(needle).to_string()).collect();
            format!("{key:?}~{}", sorted_values(texts))
        }
        PredicateIR::Compare { key, values } => {
            let texts = view
                .slice(values)
                .iter()
                .map(|pat| {
                    let text = view.text(pat.text);
                    match pat.mode {
                        CompareMode::Equal => text.to_string(),
                        CompareMode::Prefix => format!("^{text}"),
                        CompareMode::Suffix => format!("{text}$"),
                        CompareMode::Exact => format!("={text}"),
                    }
                })
                .collect();
            format!("{key:?}={}", sorted_values(texts))
        }
        PredicateIR::Class { key, mask, set, min, max, span } => {
            let max = max.map_or(usize::MAX, |max| max as usize);
            format!("Class {{ key: {key:?}, mask: {mask}, set: {:?}, min: {min}, max: {max}, span: {span:?} }}", view.text(set))
        }
        PredicateIR::Same(left, right) => format!("Same({}, {})", operand_name(view, &left), operand_name(view, &right)),
        other => format!("{other:?}"),
    }
}
