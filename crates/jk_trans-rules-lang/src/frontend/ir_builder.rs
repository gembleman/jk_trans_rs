use super::*;

pub(super) type Converted<T> = Result<T, String>;

fn range_ir(range: tc::SrcRange) -> Converted<ir::CondRange> {
    let to_u32 = |value: usize| u32::try_from(value).map_err(|_| format!("byte offset in a condition exceeds u32: {value}"));
    Ok(ir::CondRange { start: to_u32(range.start)?, end: to_u32(range.end)? })
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) base: u32,
    pub(super) count: usize,
}

impl Frame {
    fn absolute(self, local: usize) -> Converted<ir::SlotId> {
        if local >= self.count {
            return Err(format!("slot number is outside the pattern: {local}"));
        }
        Ok(ir::SlotId(self.base + local as u32))
    }

    pub(super) fn slot(self, local: i32) -> Converted<ir::SlotId> {
        usize::try_from(local).map_err(|_| format!("slot number is outside the pattern: {local}")).and_then(|local| self.absolute(local))
    }
}

#[derive(Default)]
pub struct Builder {
    pub ir: OwnedRewriteIR,
    strings: HashMap<String, StrId>,
}

impl Builder {
    pub fn new() -> Self {
        Builder { ir: OwnedRewriteIR::default(), strings: HashMap::new() }
    }

    pub fn text(&mut self, text: &str) -> StrId {
        if let Some(&id) = self.strings.get(text) {
            return id;
        }
        let id = self.ir.push_text(text);
        self.strings.insert(text.to_string(), id);
        id
    }

    pub(super) fn filters(&mut self, filters: &[tc::Filter]) -> SliceId<ir::FilterKind> {
        self.ir.alloc(filters.to_vec())
    }

    fn compare(&mut self, pat: &tc::Pat) -> ir::CompareIR {
        ir::CompareIR { mode: pat.mode, text: self.text(pat.text) }
    }

    fn compares(&mut self, pats: &[tc::Pat]) -> SliceId<ir::CompareIR> {
        let values = pats.iter().map(|pat| self.compare(pat)).collect::<Vec<_>>();
        self.ir.alloc(values)
    }

    pub(super) fn operand(&mut self, operand: &tc::Operand) -> ir::OperandIR {
        ir::OperandIR { key: operand.key, span: operand.span, filters: self.filters(&operand.filters), len: operand.len }
    }

    pub(super) fn pred(&mut self, kind: &tc::Kind) -> Converted<ir::PredicateIR> {
        Ok(match kind {
            tc::Kind::Field(key, pats) => {
                let values = self.compares(pats);
                match *key {
                    tc::Key::Text(key) => ir::PredicateIR::Compare { key, values },
                    tc::Key::Ni => ir::PredicateIR::Ni { values },
                    tc::Key::EndsKanji => ir::PredicateIR::EndsKanji { values },
                    tc::Key::Dict => ir::PredicateIR::Dict { exact: false, values },
                    tc::Key::DictExact => ir::PredicateIR::Dict { exact: true, values },
                    tc::Key::OriginSurface => ir::PredicateIR::OriginSurface { values },
                    tc::Key::SemClass => ir::PredicateIR::SemClass { values },
                    tc::Key::SemClassSuffix => ir::PredicateIR::SemClassSuffix { values },
                    tc::Key::SemClassSurface => ir::PredicateIR::SemClassSurface { values },
                    tc::Key::NounClass => ir::PredicateIR::NounClass { values },
                    tc::Key::NounFacet => ir::PredicateIR::NounFacet { values },
                    tc::Key::JoinedNounFacet => ir::PredicateIR::JoinedNounFacet { values },
                    tc::Key::WlspCode => ir::PredicateIR::WlspCode { values },
                    tc::Key::Government => ir::PredicateIR::Government { values },
                    tc::Key::Mark => ir::PredicateIR::Mark { values },
                    tc::Key::FormKind => ir::PredicateIR::FormKind { values },
                    tc::Key::Extern => ir::PredicateIR::Extern { values },
                }
            }
            tc::Kind::Same(pair) => ir::PredicateIR::Same(self.operand(&pair.left), self.operand(&pair.right)),
            tc::Kind::Class { key, mask, set, min, max, span } => ir::PredicateIR::Class {
                key: *key,
                mask: *mask,
                set: self.text(set),
                min: u64::try_from(*min).map_err(|_| format!("character count lower bound exceeds u64: {min}"))?,
                max: if *max == usize::MAX {
                    None
                } else {
                    Some(u64::try_from(*max).map_err(|_| format!("character count upper bound exceeds u64: {max}"))?)
                },
                span: *span,
            },
            tc::Kind::Contains(key, needles) => {
                let ids: Vec<StrId> = needles.iter().map(|needle| self.text(needle)).collect();
                ir::PredicateIR::Contains { key: *key, needles: self.ir.alloc(ids) }
            }
            tc::Kind::Extern(_) => return Err("the Extern(id) condition is for execution after loading, so it cannot be lowered to IR".to_string()),
            tc::Kind::Adjacent => ir::PredicateIR::Adjacent,
            tc::Kind::Stretch => ir::PredicateIR::Stretch,
            tc::Kind::Edge => ir::PredicateIR::MissingToken,
            tc::Kind::Vacant => ir::PredicateIR::Vacant,
            tc::Kind::Form(_) => return Err("the rule parser does not create inflected form set conditions".to_owned()),
            tc::Kind::NounFacet(_) => return Err("the rule parser does not create semantic facet number conditions".to_owned()),
            tc::Kind::Lemma(_) => return Err("the rule parser does not create lemma header conditions".to_owned()),
            tc::Kind::SemClassIds(..) => return Err("the rule parser does not create semantic class conditions lowered to numbers".to_owned()),
        })
    }

    pub fn conds(&mut self, conds: &[tc::Cond]) -> Converted<SliceId<ir::CondIR>> {
        let items = conds
            .iter()
            .map(|cond| Ok(ir::CondIR { pred: self.pred(&cond.kind)?, neg: cond.neg, range: range_ir(cond.range)? }))
            .collect::<Converted<Vec<_>>>()?;
        Ok(self.ir.alloc(items))
    }

    pub fn terms(&mut self, alts: &[Vec<tc::Cond>]) -> Converted<SliceId<ir::TermIR>> {
        let items = alts.iter().map(|alt| Ok(ir::TermIR { conds: self.conds(alt)? })).collect::<Converted<Vec<_>>>()?;
        Ok(self.ir.alloc(items))
    }

    pub fn slots(&mut self, slots: &[rs::Slot]) -> Converted<SliceId<ir::SlotIR>> {
        let items = slots.iter().map(|slot| Ok(ir::SlotIR { quant: slot.quant, terms: self.terms(&slot.alts)? })).collect::<Converted<Vec<_>>>()?;
        Ok(self.ir.alloc(items))
    }

    pub(super) fn place(frame: Frame, place: rs::Place) -> Converted<ir::CaptureRef> {
        Ok(match place {
            rs::Place::Slot(local) => ir::CaptureRef::Slot(frame.slot(local)?),
            rs::Place::Left(item) => ir::CaptureRef::Context { side: ir::Side::Left, item: u32::from(item) },
            rs::Place::Right(item) => ir::CaptureRef::Context { side: ir::Side::Right, item: u32::from(item) },
        })
    }

    fn text_value(&mut self, frame: Frame, text: cp::Text) -> Converted<ir::TextValueIR> {
        Ok(match text {
            cp::Text::Keep => ir::TextValueIR::Keep,
            cp::Text::Lit(text) => ir::TextValueIR::Literal(self.text(text)),
            cp::Text::Tpl(pieces) => {
                let mut items = Vec::with_capacity(pieces.len());
                for piece in pieces {
                    items.push(match *piece {
                        cp::Piece::Lit(text) => ir::ReadExprIR::Literal(self.text(text)),
                        cp::Piece::Surface => ir::ReadExprIR::SelfSurface,
                        cp::Piece::Kana => ir::ReadExprIR::SelfKana,
                        cp::Piece::Ref(place, col, span, filters) => ir::ReadExprIR::Field {
                            at: Self::place(frame, place)?,
                            col,
                            span,
                            filters: self.filters(filters),
                        },
                    });
                }
                ir::TextValueIR::Template(self.ir.alloc(items))
            }
        })
    }

    fn field_value(&mut self, frame: Frame, field: cp::FieldSpec) -> Converted<ir::FieldValueIR> {
        Ok(match field {
            cp::FieldSpec::Keep => ir::FieldValueIR::Keep,
            cp::FieldSpec::Set(text) => ir::FieldValueIR::Set(self.text(text)),
            cp::FieldSpec::ByForm { prefix, yes, no } => ir::FieldValueIR::ByForm { prefix: self.text(prefix), yes: self.text(yes), no: self.text(no) },
            cp::FieldSpec::Ref(local, col) => ir::FieldValueIR::Ref { at: ir::CaptureRef::Slot(frame.slot(local)?), col },
            cp::FieldSpec::RefGodan(local) => ir::FieldValueIR::RefGodan { at: ir::CaptureRef::Slot(frame.slot(local)?) },
            cp::FieldSpec::RefRow(local, col) => ir::FieldValueIR::RefRow { at: ir::CaptureRef::Slot(frame.slot(local)?), col },
        })
    }

    fn edit_plan(&mut self, frame: Frame, spec: &cp::EditSpec) -> Converted<ir::EditPlanIR> {
        let orth = match (spec.inherit, spec.no_orth) {
            (false, false) => ir::OrthPolicy::Default,
            (true, false) => ir::OrthPolicy::Inherit,
            (false, true) => ir::OrthPolicy::Clear,
            (true, true) => return Err("inherit and no_orth are both present".to_string()),
        };
        let write = match spec.fresh {
            None => ir::WriteBase::Clone,
            Some(goshu) => ir::WriteBase::Fresh { goshu: self.text(goshu) },
        };
        Ok(ir::EditPlanIR {
            surface: self.text_value(frame, spec.surface)?,
            pos: self.field_value(frame, spec.pos)?,
            lemma: self.text_value(frame, spec.lemma)?,
            conj_type: self.field_value(frame, spec.conj_type)?,
            form: self.field_value(frame, spec.form)?,
            kana: self.text_value(frame, spec.kana)?,
            reading: spec.reading.map(|text| self.text(text)),
            write,
            orth,
        })
    }

    fn edit(&mut self, frame: Frame, spec: &cp::EditSpec) -> Converted<ir::EditId> {
        let plan = self.edit_plan(frame, spec)?;
        Ok(ir::EditId(self.ir.push(plan)))
    }

    fn named(frame: Frame, local: Option<i32>, default: ir::ReadSource) -> Converted<ir::ReadSource> {
        Ok(match local {
            None => default,
            Some(local) => ir::ReadSource::Named(ir::CaptureRef::Slot(frame.slot(local)?)),
        })
    }

    pub(super) fn action(&mut self, frame: Frame, act: &cp::ActSpec) -> Converted<ir::ActionIR> {
        Ok(match act {
            cp::ActSpec::Keep => ir::ActionIR::Keep,
            cp::ActSpec::Blank { moved, from } => ir::ActionIR::Blank { moved: *moved, from: Self::named(frame, *from, ir::ReadSource::SelfToken)? },
            cp::ActSpec::Edit(spec) => ir::ActionIR::Edit(self.edit(frame, spec)?),
            cp::ActSpec::Copy { relative, edit } => {
                let from = ir::CaptureRef::Slot(frame.slot(*relative)?);
                let edit = edit.as_deref().map(|spec| self.edit(frame, spec)).transpose()?;
                ir::ActionIR::Copy { from, edit }
            }
            cp::ActSpec::Merge { last, base, edit } => ir::ActionIR::Merge {
                last: frame.absolute(*last)?,
                base: Self::named(frame, *base, ir::ReadSource::LastMerged)?,
                edit: self.edit(frame, edit)?,
            },
            cp::ActSpec::Split { last, pieces } => {
                let plans = pieces.iter().map(|piece| self.edit_plan(frame, piece)).collect::<Converted<Vec<_>>>()?;
                ir::ActionIR::Split { last: frame.absolute(*last)?, pieces: self.ir.alloc(plans) }
            }
        })
    }

    pub(super) fn direct_action(&mut self, slots: SliceId<ir::SlotIR>, act: &cp::ActSpec, marks: &[rs::Mark], guard: Option<&GuardSpec>) -> Converted<ir::SlotActionIR> {
        let frame = Frame { base: slots.start, count: slots.len as usize };
        let guard = guard.map(|guard| self.guard(frame, guard)).transpose()?;
        Ok(ir::SlotActionIR { action: self.action(frame, act)?, marks: self.ir.alloc(marks.to_vec()), guard, later: SliceId::new(0, 0) })
    }

    fn guard(&mut self, frame: Frame, guard: &GuardSpec) -> Converted<ir::GuardIR> {
        Ok(match (guard.site, &guard.test) {
            (GuardSite::Slot(slot), GuardTest::Consumed) => ir::GuardIR::Consumed { slot: frame.absolute(slot)? },
            (GuardSite::Slot(slot), GuardTest::Alts(alts)) => ir::GuardIR::Cond { slot: frame.absolute(slot)?, terms: self.terms(alts)? },
            (GuardSite::Context(side, item), GuardTest::Consumed) => ir::GuardIR::ContextTaken { side, item: item as u32 },
            (GuardSite::Context(side, item), GuardTest::Alts(alts)) => ir::GuardIR::ContextCond { side, item: item as u32, terms: self.terms(alts)? },
        })
    }

    pub fn direct_order(&mut self, slots: SliceId<ir::SlotIR>, from: usize, to: usize, perm: &[usize]) -> Converted<ir::OrderIR> {
        let frame = Frame { base: slots.start, count: slots.len as usize };
        let perm = perm.iter().map(|&slot| frame.absolute(slot)).collect::<Converted<Vec<_>>>()?;
        Ok(ir::OrderIR { from: frame.absolute(from)?, to: frame.absolute(to)?, perm: self.ir.alloc(perm) })
    }
}
