use jk_trans_rules_ir::rewrite_ir::{
    ActionIR, CommonBody, CondIR, EditId, EditPlanIR, GuardIR, RewriteIR, RuleIR, SliceId,
    SlotActionIR, SlotIR, TermIR,
};

pub struct Reached<'a> {
    pub conds: Vec<&'a [CondIR]>,
    pub edits: Vec<&'a EditPlanIR>,
}

struct Walk<'r, 'a> {
    ir: &'r RewriteIR<'a>,
    reached: Reached<'a>,
}

impl<'r, 'a> Walk<'r, 'a> {
    fn new(ir: &'r RewriteIR<'a>) -> Self {
        Self { ir, reached: Reached { conds: Vec::new(), edits: Vec::new() } }
    }

    fn terms(&mut self, terms: SliceId<TermIR>) {
        for term in self.ir.slice(terms) {
            self.reached.conds.push(self.ir.slice(term.conds));
        }
    }

    fn slots(&mut self, slots: SliceId<SlotIR>) {
        for slot in self.ir.slice(slots) {
            self.terms(slot.terms);
        }
    }

    fn edit(&mut self, id: EditId) {
        let edits: &'a [EditPlanIR] = self.ir.edits;
        self.reached.edits.push(&edits[id.0 as usize]);
    }

    fn action(&mut self, act: &SlotActionIR) {
        match act.guard {
            Some(GuardIR::Cond { terms, .. } | GuardIR::ContextCond { terms, .. }) => {
                self.terms(terms);
            }
            Some(GuardIR::Consumed { .. } | GuardIR::ContextTaken { .. }) | None => {}
        }
        match act.action {
            ActionIR::Edit(id)
            | ActionIR::Merge { edit: id, .. }
            | ActionIR::Copy { edit: Some(id), .. } => self.edit(id),
            ActionIR::Split { pieces, .. } => self.reached.edits.extend(self.ir.slice(pieces)),
            ActionIR::Keep | ActionIR::Blank { .. } | ActionIR::Copy { edit: None, .. } => {}
        }
        for later in self.ir.slice(act.later) {
            self.action(later);
        }
    }
}

pub fn of_rule<'a>(ir: &RewriteIR<'a>, rule: &RuleIR) -> Reached<'a> {
    let mut walk = Walk::new(ir);
    walk.terms(rule.left);
    walk.slots(rule.slots);
    walk.terms(rule.right);
    for reject in ir.slice(rule.rejects) {
        for atom in ir.slice(reject.atoms) {
            walk.reached.conds.push(ir.slice(atom.conds));
        }
    }
    if let Some(context) = rule.ctx {
        for column in ir.slice(context.columns) {
            walk.slots(column.items);
        }
    }
    for text in ir.slice(rule.texts) {
        walk.terms(text.terms);
    }
    for act in ir.slice(rule.actions).iter().flatten() {
        walk.action(act);
    }
    walk.reached
}

pub fn of_common_body<'a>(ir: &RewriteIR<'a>, body: CommonBody) -> Reached<'a> {
    let mut walk = Walk::new(ir);
    match body {
        CommonBody::List { .. } => {}
        CommonBody::Cond { terms } => walk.terms(terms),
        CommonBody::Pattern { slots } => walk.slots(slots),
    }
    walk.reached
}
