use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::rewrite_ir::{
    ActionIR, AnchorIR, CaptureRef, CompareIR, CompareMode, CondIR, EditId,
    EditPlanIR, FieldValueIR, FilterKind, GuardIR, OperandIR, PredicateIR, ReadExprIR, ReadSource, RewriteIR, RuleIR, SliceId, SlotActionIR,
    SlotId, StrId,
    SpanIR, TermIR, TextPartIR, TextValueIR, WriteBase,
};

const ANCHOR_LIST_SEPARATOR: &str = "|";

pub fn rewrite(ir: &RewriteIR) -> String {
    let mut out = String::new();
    let (mut slots, mut actions, mut rejects, mut marks) = (0usize, 0usize, 0usize, 0usize);
    for (number, rule) in ir.rules.iter().enumerate() {
        let view = RuleDump { ir, base: rule.slots.start };
        view.rule(&mut out, number, rule);
        slots += rule.slots.len as usize;
        actions += ir.slice(rule.actions).iter().flatten().count();
        rejects += ir.slice(rule.rejects).len();
        marks += ir.slice(rule.actions).iter().flatten().map(|act| act.marks.len as usize).sum::<usize>();
    }
    let _ = writeln!(out, "total rules={} slots={} actions={} rejects={} marks={}", ir.rules.len(), slots, actions, rejects, marks);
    out
}

pub fn fingerprint(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn hashes_tsv(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut text = String::from("\u{feff}file\tbytes\tsha256\n");
    for (name, bytes) in files {
        let _ = writeln!(text, "{name}\t{}\t{}", bytes.len(), fingerprint(bytes));
    }
    text.into_bytes()
}

struct RuleDump<'r, 'a> {
    ir: &'r RewriteIR<'a>,
    base: u32,
}

impl RuleDump<'_, '_> {
    fn rule(&self, out: &mut String, number: usize, rule: &RuleIR) {
        let ir = self.ir;
        let _ = writeln!(
            out,
            "rule {number} id={:?} block={} stage={:?} band={} join={} pass={} order={}",
            ir.text(rule.id),
            rule.block_id.map_or("?".to_string(), |block| format!("{:?}", ir.text(block))),
            rule.stage,
            rule.band,
            rule.join,
            rule.pass,
            rule.source_order
        );
        match rule.anchor {
            AnchorIR::Scan => out.push_str("  anchor scan\n"),
            AnchorIR::Indexed { field, slot, members } => {
                let _ = writeln!(out, "  anchor {field:?} slot={} values={:?}", self.slot(slot), self.anchor_members(members));
            }
        }
        let _ = writeln!(out, "  left {}", self.terms(rule.left));
        for (at, slot) in ir.slice(rule.slots).iter().enumerate() {
            let _ = writeln!(out, "  slot {at} {:?} {}", slot.quant, self.terms(slot.terms));
        }
        let _ = writeln!(out, "  right {}", self.terms(rule.right));
        for reject in ir.slice(rule.rejects) {
            let atoms: Vec<String> = ir.slice(reject.atoms).iter().map(|atom| format!("{}:{}", atom.at.0, self.conds(atom.conds))).collect();
            let _ = writeln!(out, "  reject {}", atoms.join(" & "));
        }
        if let Some(ctx) = rule.ctx {
            let _ = writeln!(out, "  ctx lazy={}", ctx.lazy);
            for column in ir.slice(ctx.columns) {
                let next = column.next.map(|next| format!(" next={next}")).unwrap_or_default();
                let repeat = if column.repeat { " repeat" } else { "" };
                let _ = writeln!(out, "    column {:?} reject={}{next}{repeat}", column.side, column.reject);
                for (at, item) in ir.slice(column.items).iter().enumerate() {
                    let _ = writeln!(out, "      item {at} {:?} {}", item.quant, self.terms(item.terms));
                }
            }
        }
        for text in ir.slice(rule.texts) {
            let parts: Vec<String> = ir.slice(text.parts).iter().map(|part| self.part(part)).collect();
            let _ = writeln!(out, "  text {} trim={:?} strip={:?} {}", parts.join(","), ir.text(text.trim), ir.text(text.strip), self.terms(text.terms));
        }
        for (at, act) in ir.slice(rule.actions).iter().enumerate() {
            if let Some(act) = act {
                let _ = writeln!(out, "  act {at} {}", self.slot_action(act));
            }
        }
        if let Some(order) = rule.order {
            let perm: Vec<String> = ir.slice(order.perm).iter().map(|&slot| self.slot(slot).to_string()).collect();
            let _ = writeln!(out, "  order {}..{} perm=[{}]", self.slot(order.from), self.slot(order.to), perm.join(" "));
        }
    }

    fn slot_action(&self, act: &SlotActionIR) -> String {
        let marks: Vec<String> = self.ir.slice(act.marks).iter().map(|mark| format!("{mark:?}")).collect();
        let guard = match act.guard {
            None => String::new(),
            Some(GuardIR::Cond { slot, terms }) => format!("if {}: {} ", self.slot(slot), self.terms(terms)),
            Some(GuardIR::Consumed { slot }) => format!("if consumed {} ", self.slot(slot)),
            Some(GuardIR::ContextCond { side, item, terms }) => format!("if {side:?}#{item}: {} ", self.terms(terms)),
            Some(GuardIR::ContextTaken { side, item }) => format!("if consumed {side:?}#{item} "),
        };
        let mut text = format!("{guard}{} marks=[{}]", self.action(&act.action), marks.join(","));
        for later in self.ir.slice(act.later) {
            text.push_str(" ; ");
            text.push_str(&self.slot_action(later));
        }
        text
    }

    fn slot(&self, id: SlotId) -> i64 {
        i64::from(id.0) - i64::from(self.base)
    }

    fn anchor_members(&self, members: SliceId<StrId>) -> String {
        let words: Vec<String> = self
            .ir
            .slice(members)
            .iter()
            .map(|&member| {
                let word = self.ir.text(member);
                if word.contains(ANCHOR_LIST_SEPARATOR) { format!("{word:?}") } else { word.to_string() }
            })
            .collect();
        words.join(ANCHOR_LIST_SEPARATOR)
    }

    fn terms(&self, terms: SliceId<TermIR>) -> String {
        let terms = self.ir.slice(terms);
        if terms.is_empty() {
            return "none".to_string();
        }
        let items: Vec<String> = terms.iter().map(|term| format!("({})", self.conds(term.conds))).collect();
        items.join(" | ")
    }

    fn conds(&self, conds: SliceId<CondIR>) -> String {
        let items: Vec<String> = self.ir.slice(conds).iter().map(|cond| format!("{}{}", if cond.neg { "!" } else { "" }, self.pred(&cond.pred))).collect();
        items.join(" & ")
    }

    fn values(&self, values: SliceId<CompareIR>) -> String {
        let items: Vec<String> = self
            .ir
            .slice(values)
            .iter()
            .map(|value| {
                let mode = match value.mode {
                    CompareMode::Equal => "eq",
                    CompareMode::Prefix => "prefix",
                    CompareMode::Suffix => "suffix",
                    CompareMode::Exact => "exact",
                };
                format!("{mode}{:?}", self.ir.text(value.text))
            })
            .collect();
        format!("[{}]", items.join(" "))
    }

    fn span(span: Option<SpanIR>) -> String {
        let bound = |bound: Option<i32>| bound.map_or(String::new(), |number| number.to_string());
        span.map_or(String::new(), |span| format!("[{}:{}]", bound(span.from), bound(span.to)))
    }

    fn filters(&self, filters: SliceId<FilterKind>) -> String {
        self.ir.slice(filters).iter().map(|filter| format!("|{filter:?}")).collect()
    }

    fn operand(&self, operand: &OperandIR) -> String {
        format!("{:?}{}{}{}", operand.key, Self::span(operand.span), self.filters(operand.filters), if operand.len { ".len" } else { "" })
    }

    fn pred(&self, pred: &PredicateIR) -> String {
        match *pred {
            PredicateIR::Compare { key, values } => format!("{key:?}{}", self.values(values)),
            PredicateIR::Contains { key, needles } => {
                let items: Vec<String> = self.ir.slice(needles).iter().map(|&needle| format!("{:?}", self.ir.text(needle))).collect();
                format!("{key:?}~[{}]", items.join(" "))
            }
            PredicateIR::Class { key, mask, set, min, max, span } => {
                let max = max.map_or("..".to_string(), |max| max.to_string());
                format!("{key:?}{}:class(mask={mask:#x} set={:?} len={min}..{max})", Self::span(span), self.ir.text(set))
            }
            PredicateIR::Same(left, right) => format!("{}=={}", self.operand(&left), self.operand(&right)),
            PredicateIR::Adjacent => "Adjacent".to_string(),
            PredicateIR::Stretch => "Stretch".to_string(),
            PredicateIR::MissingToken => "MissingToken".to_string(),
            PredicateIR::Vacant => "Vacant".to_string(),
            PredicateIR::EndsKanji { values } => format!("EndsKanji{}", self.values(values)),
            PredicateIR::Ni { values } => format!("Ni{}", self.values(values)),
            PredicateIR::Dict { exact, values } => format!("{}{}", if exact { "DictExact" } else { "Dict" }, self.values(values)),
            PredicateIR::SemClass { values } => format!("SemClass{}", self.values(values)),
            PredicateIR::SemClassSuffix { values } => format!("SemClassSuffix{}", self.values(values)),
            PredicateIR::SemClassSurface { values } => format!("SemClassSurface{}", self.values(values)),
            PredicateIR::NounClass { values } => format!("NounClass{}", self.values(values)),
            PredicateIR::NounFacet { values } => format!("NounFacet{}", self.values(values)),
            PredicateIR::JoinedNounFacet { values } => format!("JoinedNounFacet{}", self.values(values)),
            PredicateIR::WlspCode { values } => format!("WlspCode{}", self.values(values)),
            PredicateIR::Government { values } => format!("Government{}", self.values(values)),
            PredicateIR::Mark { values } => format!("Mark{}", self.values(values)),
            PredicateIR::FormKind { values } => format!("FormKind{}", self.values(values)),
            PredicateIR::OriginSurface { values } => format!("OriginSurface{}", self.values(values)),
            PredicateIR::Extern { values } => format!("Extern{}", self.values(values)),
        }
    }

    fn part(&self, part: &TextPartIR) -> String {
        match *part {
            TextPartIR::Slots { from, to } => format!("s{}..{}", self.slot(from), self.slot(to)),
            TextPartIR::Context { side, item } => format!("{side:?}{item}"),
        }
    }

    fn capture(&self, at: CaptureRef) -> String {
        match at {
            CaptureRef::Slot(slot) => format!("slot{}", self.slot(slot)),
            CaptureRef::Context { side, item } => format!("{side:?}{item}"),
            CaptureRef::RelativeToken(distance) => format!("token{:+}", distance.0),
        }
    }

    fn source(&self, source: ReadSource) -> String {
        match source {
            ReadSource::SelfToken => "self".to_string(),
            ReadSource::Named(at) => self.capture(at),
            ReadSource::LastMerged => "last".to_string(),
        }
    }

    fn text_value(&self, value: TextValueIR) -> String {
        match value {
            TextValueIR::Keep => "keep".to_string(),
            TextValueIR::Literal(text) => format!("{:?}", self.ir.text(text)),
            TextValueIR::Template(pieces) => {
                let items: Vec<String> = self.ir.slice(pieces).iter().map(|piece| self.read(piece)).collect();
                format!("tpl[{}]", items.join(" "))
            }
        }
    }

    fn read(&self, expr: &ReadExprIR) -> String {
        match *expr {
            ReadExprIR::Literal(text) => format!("{:?}", self.ir.text(text)),
            ReadExprIR::SelfSurface => "$s".to_string(),
            ReadExprIR::SelfKana => "$k".to_string(),
            ReadExprIR::Field { at, col, span, filters } => format!("${}.{col:?}{}{}", self.capture(at), Self::span(span), self.filters(filters)),
        }
    }

    fn field_value(&self, value: FieldValueIR) -> String {
        match value {
            FieldValueIR::Keep => "keep".to_string(),
            FieldValueIR::Set(text) => format!("{:?}", self.ir.text(text)),
            FieldValueIR::ByForm { prefix, yes, no } => format!("by_form({:?},{:?},{:?})", self.ir.text(prefix), self.ir.text(yes), self.ir.text(no)),
            FieldValueIR::Ref { at, col } => format!("${}.{col:?}", self.capture(at)),
            FieldValueIR::RefGodan { at } => format!("${}.ConjType|Godan", self.capture(at)),
            FieldValueIR::RefRow { at, col } => format!("${}.{col:?}|Row", self.capture(at)),
        }
    }

    fn edit(&self, plan: &EditPlanIR) -> String {
        let write = match plan.write {
            WriteBase::Clone => "clone".to_string(),
            WriteBase::Fresh { goshu } => format!("fresh({:?})", self.ir.text(goshu)),
        };
        format!(
            "edit(s={} p={} l={} t={} f={} k={} r={} write={write} orth={:?})",
            self.text_value(plan.surface),
            self.field_value(plan.pos),
            self.text_value(plan.lemma),
            self.field_value(plan.conj_type),
            self.field_value(plan.form),
            self.text_value(plan.kana),
            plan.reading.map_or("keep".to_string(), |text| format!("{:?}", self.ir.text(text))),
            plan.orth
        )
    }

    fn action(&self, action: &ActionIR) -> String {
        let edit = |id: EditId| self.edit(&self.ir.edits[id.0 as usize]);
        match *action {
            ActionIR::Keep => "keep".to_string(),
            ActionIR::Blank { moved, from } => format!("blank(moved={moved} from={})", self.source(from)),
            ActionIR::Edit(id) => edit(id),
            ActionIR::Copy { from, edit: plan } => format!("copy(from={} {})", self.capture(from), plan.map_or("no-edit".to_string(), edit)),
            ActionIR::Merge { last, base, edit: plan } => format!("merge(last={} base={} {})", self.slot(last), self.source(base), edit(plan)),
            ActionIR::Split { pieces, .. } => {
                let items: Vec<String> = self.ir.slice(pieces).iter().map(|plan| self.edit(plan)).collect();
                format!("split[{}]", items.join(" ; "))
            }
        }
    }
}
