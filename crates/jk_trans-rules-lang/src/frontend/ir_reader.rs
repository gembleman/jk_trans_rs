use super::*;

pub struct Reader<'r, 'a> {
    pub(super) ir: &'r ir::RewriteIR<'a>,
}

impl<'r, 'a> Reader<'r, 'a> {
    pub fn new(ir: &'r ir::RewriteIR<'a>) -> Self {
        Reader { ir }
    }
}

impl<'a> Reader<'_, 'a> {
    pub fn text(&self, id: StrId) -> &'a str {
        &self.ir.pool[id.start as usize..(id.start + id.len) as usize]
    }

    pub(super) fn filters(&self, filters: SliceId<ir::FilterKind>) -> Vec<tc::Filter> {
        self.ir.slice(filters).to_vec()
    }

    pub(super) fn pats(&self, values: SliceId<ir::CompareIR>) -> Vec<tc::Pat<'a>> {
        let pat = |value: &ir::CompareIR| tc::Pat::new(self.text(value.text), value.mode);
        self.ir.slice(values).iter().map(pat).collect()
    }

    pub(super) fn operand(&self, operand: &ir::OperandIR) -> tc::Operand {
        tc::Operand { key: operand.key, span: operand.span, filters: self.filters(operand.filters), len: operand.len }
    }

    pub(super) fn kind(&self, pred: &ir::PredicateIR) -> tc::Kind<'a> {
        match *pred {
            ir::PredicateIR::Compare { key, values } => tc::Kind::Field(tc::Key::Text(key), self.pats(values)),
            ir::PredicateIR::Contains { key, needles } => tc::Kind::Contains(key, self.ir.slice(needles).iter().map(|&needle| self.text(needle)).collect()),
            ir::PredicateIR::Class { key, mask, set, min, max, span } => tc::Kind::Class {
                key,
                mask,
                set: self.text(set),
                min: min as usize,
                max: max.map_or(usize::MAX, |max| max as usize),
                span,
            },
            ir::PredicateIR::Same(left, right) => {
                tc::Kind::Same(Box::new(tc::OperandPair { left: self.operand(&left), right: self.operand(&right) }))
            }
            ir::PredicateIR::Adjacent => tc::Kind::Adjacent,
            ir::PredicateIR::Stretch => tc::Kind::Stretch,
            ir::PredicateIR::MissingToken => tc::Kind::Edge,
            ir::PredicateIR::Vacant => tc::Kind::Vacant,
            ir::PredicateIR::EndsKanji { values } => tc::Kind::Field(tc::Key::EndsKanji, self.pats(values)),
            ir::PredicateIR::Ni { values } => tc::Kind::Field(tc::Key::Ni, self.pats(values)),
            ir::PredicateIR::Dict { exact, values } => {
                let key = if exact { tc::Key::DictExact } else { tc::Key::Dict };
                tc::Kind::Field(key, self.pats(values))
            }
            ir::PredicateIR::SemClass { values } => tc::Kind::Field(tc::Key::SemClass, self.pats(values)),
            ir::PredicateIR::SemClassSuffix { values } => tc::Kind::Field(tc::Key::SemClassSuffix, self.pats(values)),
            ir::PredicateIR::SemClassSurface { values } => tc::Kind::Field(tc::Key::SemClassSurface, self.pats(values)),
            ir::PredicateIR::NounClass { values } => tc::Kind::Field(tc::Key::NounClass, self.pats(values)),
            ir::PredicateIR::NounFacet { values } => tc::Kind::Field(tc::Key::NounFacet, self.pats(values)),
            ir::PredicateIR::JoinedNounFacet { values } => tc::Kind::Field(tc::Key::JoinedNounFacet, self.pats(values)),
            ir::PredicateIR::WlspCode { values } => tc::Kind::Field(tc::Key::WlspCode, self.pats(values)),
            ir::PredicateIR::Government { values } => tc::Kind::Field(tc::Key::Government, self.pats(values)),
            ir::PredicateIR::Mark { values } => tc::Kind::Field(tc::Key::Mark, self.pats(values)),
            ir::PredicateIR::FormKind { values } => tc::Kind::Field(tc::Key::FormKind, self.pats(values)),
            ir::PredicateIR::OriginSurface { values } => tc::Kind::Field(tc::Key::OriginSurface, self.pats(values)),
            ir::PredicateIR::Extern { values } => tc::Kind::Field(tc::Key::Extern, self.pats(values)),
        }
    }

    pub(super) fn conds(&self, conds: SliceId<ir::CondIR>) -> Vec<tc::Cond<'a>> {
        let range = |range: ir::CondRange| tc::SrcRange { start: range.start as usize, end: range.end as usize };
        self.ir.slice(conds).iter().map(|cond| tc::Cond { kind: self.kind(&cond.pred), neg: cond.neg, range: range(cond.range) }).collect()
    }

    pub fn terms(&self, terms: SliceId<ir::TermIR>) -> Vec<Vec<tc::Cond<'a>>> {
        self.ir.slice(terms).iter().map(|term| self.conds(term.conds)).collect()
    }

    pub fn slots(&self, slots: SliceId<ir::SlotIR>) -> Vec<rs::Slot<'a>> {
        self.ir.slice(slots).iter().map(|slot| rs::Slot::new(slot.quant, self.terms(slot.terms))).collect()
    }
}
