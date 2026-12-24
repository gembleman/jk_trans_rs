use std::ops::Range;

use crate::rewrite_ir::{
    ActionIR, AnchorIR, CaptureRef, EditId, EditPlanIR, FieldValueIR, GuardIR, ReadExprIR, ReadSource,
    RewriteIR, RuleIR, SlotActionIR, SlotId, TextPartIR, TextValueIR,
};
use crate::rewrite_syntax::MAX_SLOTS;

const MAX_CONTEXT_ITEM: u32 = u8::MAX as u32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureUse {
    SlotOnly,
    SlotOrContext,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FieldUse {
    Plain,
    ConjugationType,
}

struct RuleScope<'r, 'a> {
    ir: RewriteIR<'a>,
    rule: &'a str,
    slots: Range<u32>,
    errors: &'r mut Vec<String>,
}

impl RuleScope<'_, '_> {
    fn fail(&mut self, what: &str) {
        self.errors.push(format!("rule {}: {what}", self.rule));
    }

    fn own_slot(&mut self, slot: SlotId, role: &str) {
        if !self.slots.contains(&slot.0) {
            let message = format!("slot {} of {role} is outside the rule's slot range {:?}", slot.0, self.slots);
            self.fail(&message);
        }
    }

    fn capture(&mut self, capture: CaptureRef, usage: CaptureUse, role: &str) {
        match capture {
            CaptureRef::Slot(slot) => self.own_slot(slot, role),
            CaptureRef::Context { item, .. } if usage == CaptureUse::SlotOrContext => {
                if item > MAX_CONTEXT_ITEM {
                    self.fail(&format!("context item {item} of {role} exceeds {MAX_CONTEXT_ITEM}"));
                }
            }
            other => self.fail(&format!("reference {other:?} cannot be used in {role}")),
        }
    }

    fn read_source(&mut self, source: ReadSource) {
        if let ReadSource::Named(capture) = source {
            self.capture(capture, CaptureUse::SlotOnly, "read source");
        }
    }

    fn text_value(&mut self, value: TextValueIR) {
        let TextValueIR::Template(pieces) = value else { return };
        let ir = self.ir;
        for piece in ir.slice(pieces) {
            if let ReadExprIR::Field { at, .. } = piece {
                self.capture(*at, CaptureUse::SlotOrContext, "text assembly reference");
            }
        }
    }

    fn field_value(&mut self, value: FieldValueIR, usage: FieldUse) {
        match value {
            FieldValueIR::Ref { at, .. } => self.capture(at, CaptureUse::SlotOnly, "field reference"),
            FieldValueIR::RefGodan { at } => {
                if usage != FieldUse::ConjugationType {
                    self.fail("godan conversion is used only for conjugation type values");
                }
                self.capture(at, CaptureUse::SlotOnly, "godan reference");
            }
            FieldValueIR::RefRow { at, .. } => {
                if usage != FieldUse::ConjugationType {
                    self.fail("row conversion is used only for conjugation type values");
                }
                self.capture(at, CaptureUse::SlotOnly, "row reference");
            }
            FieldValueIR::Keep | FieldValueIR::Set(_) | FieldValueIR::ByForm { .. } => {}
        }
    }

    fn form_value(&mut self, value: FieldValueIR) {
        if matches!(value, FieldValueIR::RefGodan { .. } | FieldValueIR::RefRow { .. }) {
            self.fail("godan and row conversions cannot be used in conjugated form values");
        }
        self.field_value(value, FieldUse::Plain);
    }

    fn edit_plan(&mut self, plan: &EditPlanIR) {
        for value in [plan.surface, plan.lemma, plan.kana] {
            self.text_value(value);
        }
        self.field_value(plan.pos, FieldUse::Plain);
        self.field_value(plan.conj_type, FieldUse::ConjugationType);
        self.form_value(plan.form);
    }

    fn edit(&mut self, id: EditId) {
        let ir = self.ir;
        self.edit_plan(&ir.edits[id.0 as usize]);
    }

    fn action(&mut self, action: &ActionIR) {
        match *action {
            ActionIR::Keep => {}
            ActionIR::Blank { from, .. } => self.read_source(from),
            ActionIR::Edit(id) => self.edit(id),
            ActionIR::Copy { from, edit } => {
                self.capture(from, CaptureUse::SlotOnly, "copy source");
                if let Some(id) = edit {
                    self.edit(id);
                }
            }
            ActionIR::Merge { last, base, edit } => {
                self.own_slot(last, "merge end");
                self.read_source(base);
                self.edit(edit);
            }
            ActionIR::Split { last, pieces } => {
                self.own_slot(last, "split end");
                let ir = self.ir;
                for plan in ir.slice(pieces) {
                    self.edit_plan(plan);
                }
            }
        }
    }

    fn slot_action(&mut self, slot_action: &SlotActionIR) {
        let ir = self.ir;
        self.action(&slot_action.action);
        match slot_action.guard {
            Some(GuardIR::Cond { slot, .. }) => self.own_slot(slot, "action condition"),
            Some(GuardIR::Consumed { slot }) => self.own_slot(slot, "action condition (consumed)"),
            Some(GuardIR::ContextCond { .. } | GuardIR::ContextTaken { .. }) => {}
            None => {}
        }
        for later in ir.slice(slot_action.later) {
            self.slot_action(later);
        }
    }

    fn rule(&mut self, rule: &RuleIR) {
        let ir = self.ir;
        if rule.slots.len as usize > MAX_SLOTS {
            self.fail(&format!("{} slots exceed the maximum of {MAX_SLOTS}", rule.slots.len));
        }
        if rule.actions.len > rule.slots.len {
            self.fail(&format!("{} actions are more than {} slots", rule.actions.len, rule.slots.len));
        }
        if let AnchorIR::Indexed { slot, .. } = rule.anchor {
            self.own_slot(slot, "anchor");
        }
        for text in ir.slice(rule.texts) {
            for part in ir.slice(text.parts) {
                if let TextPartIR::Slots { from, to } = *part {
                    self.own_slot(from, "text condition start");
                    self.own_slot(to, "text condition end");
                }
            }
        }
        for slot_action in ir.slice(rule.actions).iter().flatten() {
            self.slot_action(slot_action);
        }
        if let Some(order) = rule.order {
            self.own_slot(order.from, "order start");
            self.own_slot(order.to, "order end");
            for slot in ir.slice(order.perm) {
                self.own_slot(*slot, "order permutation");
            }
        }
    }
}

pub(crate) fn check_rule_ownership(ir: &RewriteIR<'_>, errors: &mut Vec<String>) {
    for rule in ir.rules {
        let range = rule.slots.start..rule.slots.start + rule.slots.len;
        let mut scope = RuleScope { ir: *ir, rule: ir.text(rule.id), slots: range, errors: &mut *errors };
        scope.rule(rule);
    }
}
