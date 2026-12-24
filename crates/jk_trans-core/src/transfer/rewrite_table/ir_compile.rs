use std::cell::RefCell;
use std::sync::Arc;

use crate::fast_hash::HashMap;
use crate::ja_form::{CForm, FormSet};
use crate::noun_facet;
use crate::semantic_class;
use super::guards;
use super::read_expr::ReadExpr;
use super::{
    Act, ActCase, Guard, GuardSite, GuardTest, BlankPlan, BlankPolicy, DropPolicy, Edit, EditPlan, EvidenceSource, Field, FormEdit, GoshuPolicy, MarkPolicy, NoEvidence, OrthPolicy, OriginReads, ReadSource, Row, RowAnchor, SelfText, SlotAct, Table,
    NeighbourGate, TableBuilder, LemmaText, LiteralLemma, Text, TextExec, WriteBase, drop_tags, hou_sense_mark, retag_mark, PosGate, RejectAtom,
};
use crate::token::{HouSource, Lemma, class_of};
use crate::rewrite_ir::{self as ir, AnchorField, AnchorIR, CaptureRef, RewriteIR, SliceId, SlotId};
use crate::symbol_table::{TAG_SEPARATOR, untagged_of};
use crate::symbols::SymbolId;
use crate::token::intern;
use crate::transfer::rewrite_syntax::token_cond::{Operand, OperandPair, SrcRange};
use crate::transfer::rewrite_syntax::fixed::{Col, Cond, CtxSpec, Key, Kind, LemmaPat, LemmaTest, Mark, OrderSpec, Pat, PatMode, Place, Quant, Side, Slot, TextPart, TextSpec, TreeColumn, TreeRelation, alts_see_vacant, conds_see_vacant};

const UNRESOLVED_SLOT: u32 = 0;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum FormTest {
    Spelling(u8),
    Kind,
}

#[derive(Clone, Copy)]
struct EditShape {
    read_source: ReadSource,
    self_text: SelfText,
    clears_orth: bool,
    marks: MarkPolicy,
}

#[derive(Clone, Copy)]
struct Frame {
    base: u32,
}

impl Frame {
    fn local(self, slot: SlotId) -> usize {
        (slot.0 - self.base) as usize
    }

    fn relative(self, at: usize, slot: SlotId) -> i32 {
        self.local(slot) as i32 - at as i32
    }
}

fn slot_of(capture: CaptureRef) -> SlotId {
    match capture {
        CaptureRef::Slot(slot) => slot,
        other => unreachable!("must be a slot reference: {other:?}"),
    }
}

struct Compiler<'v> {
    pool: &'static str,
    ir: &'v RewriteIR<'v>,
    symbols: &'v dyn Fn(&str) -> SymbolId,
    pooled_symbols: RefCell<Vec<u32>>,
    pos_classes: RefCell<HashMap<&'static str, u128>>,
    form_sets: RefCell<HashMap<(FormTest, &'static str), FormSet>>,
    errors: RefCell<Vec<String>>,
}

impl Compiler<'_> {
    fn fail(&self, message: String) {
        self.errors.borrow_mut().push(message);
    }

    fn label_errors_since(&self, from: usize, rule_id: &str) {
        for message in &mut self.errors.borrow_mut()[from..] {
            *message = format!("rule {rule_id}: {message}");
        }
    }

    fn lemma_pat(&self, pat: Pat) -> LemmaPat {
        let own_headword = untagged_of(pat.text).len() == pat.text.len();
        let head = pat.text.strip_suffix(TAG_SEPARATOR).filter(|head| !head.is_empty() && !head.contains(TAG_SEPARATOR));
        let (test, head_sym) = match (pat.mode, head) {
            (PatMode::Equal, _) if own_headword => (LemmaTest::Headword, pat.sym),
            (PatMode::Equal | PatMode::Exact, _) => (LemmaTest::Whole, pat.sym),
            (PatMode::Prefix, Some(head)) => (LemmaTest::HeadwordWithTail, self.symbol(head)),
            (PatMode::Prefix | PatMode::Suffix, _) => (LemmaTest::Affix, pat.sym),
        };
        LemmaPat { pat, test, head_sym }
    }

    fn text(&self, id: ir::StrId) -> &'static str {
        ir::pool_text(self.pool, id)
    }

    fn symbol(&self, text: &str) -> u32 {
        (self.symbols)(text).raw()
    }

    fn pooled_symbol(&self, id: ir::StrId) -> u32 {
        if id.len == 0 {
            return self.symbol(self.text(id));
        }
        let mut pooled = self.pooled_symbols.borrow_mut();
        let slot = &mut pooled[id.start as usize];
        if *slot == UNRESOLVED_SLOT {
            *slot = self.symbol(self.text(id)).wrapping_add(1);
        }
        slot.wrapping_sub(1)
    }

    fn pat(&self, value: &ir::CompareIR) -> Pat {
        let sym = self.pooled_symbol(value.text);
        Pat { text: self.text(value.text), mode: value.mode, sym }
    }

    fn pats(&self, values: SliceId<ir::CompareIR>) -> Vec<Pat> {
        self.ir.slice(values).iter().map(|value| self.pat(value)).collect()
    }

    fn texts(&self, values: SliceId<ir::CompareIR>) -> impl Iterator<Item = &'static str> {
        self.ir.slice(values).iter().map(|value| self.text(value.text))
    }

    fn sem_class_ids(&self, key: Key, values: SliceId<ir::CompareIR>) -> Kind {
        let classes = self.texts(values).filter_map(semantic_class::class_by_name);
        Kind::SemClassIds(key, classes.map(|class| class as u32).collect())
    }

    fn lemma_pats(&self, values: SliceId<ir::CompareIR>) -> Vec<LemmaPat> {
        self.ir.slice(values).iter().map(|value| self.lemma_pat(self.pat(value))).collect()
    }

    fn operand(&self, operand: &ir::OperandIR) -> Operand {
        Operand {
            key: operand.key,
            span: operand.span,
            filters: self.ir.slice(operand.filters).to_vec(),
            len: operand.len,
        }
    }

    fn kind(&self, pred: &ir::PredicateIR) -> Kind {
        let kind = self.spelled_kind(pred);
        self.form_set(&kind).map_or(kind, Kind::Form)
    }

    fn form_set(&self, kind: &Kind) -> Option<FormSet> {
        let union = |pats: &[Pat], test: fn(&Pat) -> FormTest| {
            let sets = pats.iter().map(|pat| self.pat_form_set(test(pat), pat));
            sets.fold(FormSet::NONE, FormSet::union)
        };
        match kind {
            Kind::Field(Key::Text(Col::Form), pats) => {
                Some(union(pats, |pat| FormTest::Spelling(pat.mode as u8)))
            }
            Kind::Field(Key::FormKind, pats) => Some(union(pats, |_| FormTest::Kind)),
            _ => FormSet::of_condition(kind),
        }
    }

    fn pat_form_set(&self, test: FormTest, pat: &Pat) -> FormSet {
        *self.form_sets.borrow_mut().entry((test, pat.text)).or_insert_with(|| match test {
            FormTest::Spelling(_) => FormSet::of_patterns(std::slice::from_ref(pat)),
            FormTest::Kind => FormSet::of_kinds(&[pat.text]),
        })
    }

    fn spelled_kind(&self, pred: &ir::PredicateIR) -> Kind {
        match *pred {
            ir::PredicateIR::Compare { key: Col::Lemma, values } => Kind::Lemma(self.lemma_pats(values)),
            ir::PredicateIR::Compare { key, values } => Kind::Field(Key::Text(key), self.pats(values)),
            ir::PredicateIR::Contains { key, needles } => Kind::Contains(key, self.ir.slice(needles).iter().map(|&needle| self.text(needle)).collect()),
            ir::PredicateIR::Class { key, mask, set, min, max, span } => Kind::Class {
                key,
                mask,
                set: self.text(set),
                min: min as usize,
                max: max.map_or(usize::MAX, |max| max as usize),
                span,
            },
            ir::PredicateIR::Same(left, right) => Kind::Same(Box::new(OperandPair { left: self.operand(&left), right: self.operand(&right) })),
            ir::PredicateIR::Adjacent => Kind::Adjacent,
            ir::PredicateIR::Stretch => Kind::Stretch,
            ir::PredicateIR::MissingToken => Kind::Edge,
            ir::PredicateIR::Vacant => Kind::Vacant,
            ir::PredicateIR::EndsKanji { values } => Kind::Field(Key::EndsKanji, self.pats(values)),
            ir::PredicateIR::Ni { values } => Kind::Field(Key::Ni, self.pats(values)),
            ir::PredicateIR::Dict { exact, values } => Kind::Field(if exact { Key::DictExact } else { Key::Dict }, self.pats(values)),
            ir::PredicateIR::SemClass { values } => self.sem_class_ids(Key::SemClass, values),
            ir::PredicateIR::SemClassSuffix { values } => self.sem_class_ids(Key::SemClassSuffix, values),
            ir::PredicateIR::SemClassSurface { values } => self.sem_class_ids(Key::SemClassSurface, values),
            ir::PredicateIR::NounClass { values } => Kind::Field(Key::NounClass, self.pats(values)),
            ir::PredicateIR::NounFacet { values } => {
                Kind::NounFacet(noun_facet::facet_ids(self.texts(values)))
            }
            ir::PredicateIR::JoinedNounFacet { values } => Kind::Field(Key::JoinedNounFacet, self.pats(values)),
            ir::PredicateIR::WlspCode { values } => Kind::Field(Key::WlspCode, self.pats(values)),
            ir::PredicateIR::Government { values } => Kind::Field(Key::Government, self.pats(values)),
            ir::PredicateIR::Mark { values } => Kind::Field(Key::Mark, self.pats(values)),
            ir::PredicateIR::FormKind { values } => Kind::Field(Key::FormKind, self.pats(values)),
            ir::PredicateIR::OriginSurface { values } => Kind::Field(Key::OriginSurface, self.pats(values)),
            ir::PredicateIR::Extern { values } => Kind::Extern(self.texts(values).map(guards::id_of).collect()),
        }
    }

    fn conds(&self, conds: SliceId<ir::CondIR>) -> Vec<Cond> {
        let cond = |cond: &ir::CondIR| Cond {
            kind: self.kind(&cond.pred),
            neg: cond.neg,
            range: SrcRange { start: cond.range.start as usize, end: cond.range.end as usize },
        };
        let mut conds: Vec<Cond> = self.ir.slice(conds).iter().map(cond).collect();
        conds.sort_by_key(|cond| matches!(cond.kind, Kind::Extern(_)));
        conds
    }

    fn terms(&self, terms: SliceId<ir::TermIR>) -> Vec<Vec<Cond>> {
        self.ir.slice(terms).iter().map(|term| self.conds(term.conds)).collect()
    }

    fn slots(&self, slots: SliceId<ir::SlotIR>) -> Vec<Slot> {
        let slot = |slot: &ir::SlotIR| Slot::new(slot.quant, self.terms(slot.terms));
        self.ir.slice(slots).iter().map(slot).collect()
    }

    fn place(&self, frame: Frame, at: usize, capture: CaptureRef) -> Place {
        match capture {
            CaptureRef::Slot(slot) => Place::Slot(frame.relative(at, slot)),
            CaptureRef::Context { side: ir::Side::Left, item } => Place::Left(item as u8),
            CaptureRef::Context { side: ir::Side::Right, item } => Place::Right(item as u8),
            CaptureRef::RelativeToken(_) => unreachable!("an action reference contains a token distance reference"),
        }
    }

    fn text_value(&self, frame: Frame, at: usize, value: ir::TextValueIR) -> Text {
        match value {
            ir::TextValueIR::Keep => Text::Keep,
            ir::TextValueIR::Literal(text) => Text::Read(ReadExpr::Literal(self.text(text))),
            ir::TextValueIR::Template(pieces) => {
                let mut parts: Vec<ReadExpr> = self.ir.slice(pieces).iter().map(|piece| self.read_expr(frame, at, *piece)).collect();
                Text::Read(if parts.len() == 1 { parts.remove(0) } else { ReadExpr::Concat(parts.into()) })
            }
        }
    }

    fn lemma_value(&self, frame: Frame, at: usize, value: ir::TextValueIR) -> LemmaText {
        match value {
            ir::TextValueIR::Literal(text) => {
                LemmaText::Prebuilt(LiteralLemma::new(Lemma::indexed_by(self.text(text), self.symbols)))
            }
            ir::TextValueIR::Keep | ir::TextValueIR::Template(_) => {
                LemmaText::Computed(self.text_value(frame, at, value))
            }
        }
    }

    fn read_expr(&self, frame: Frame, at: usize, expr: ir::ReadExprIR) -> ReadExpr {
        match expr {
            ir::ReadExprIR::Literal(text) => ReadExpr::Literal(self.text(text)),
            ir::ReadExprIR::SelfSurface => ReadExpr::ActionSurface,
            ir::ReadExprIR::SelfKana => ReadExpr::ActionKana,
            ir::ReadExprIR::Field { at: capture, col, span, filters } => {
                let input = Box::new(ReadExpr::Capture { place: self.place(frame, at, capture), col });
                let filters: Box<[_]> = self.ir.slice(filters).into();
                if span.is_none() && filters.is_empty() {
                    return *input;
                }
                ReadExpr::Shape { input, span, filters }
            }
        }
    }

    fn field_value(&self, frame: Frame, at: usize, value: ir::FieldValueIR) -> Field {
        let pick = |value: ir::StrId| intern(self.text(value)).expect("part-of-speech or conjugation string of the retagging table");
        match value {
            ir::FieldValueIR::Keep => Field::Keep,
            ir::FieldValueIR::Set(value) => Field::Set(pick(value)),
            ir::FieldValueIR::ByForm { prefix, yes, no } => Field::ByForm { prefix: self.text(prefix), yes: pick(yes), no: pick(no) },
            ir::FieldValueIR::Ref { at: capture, col } => Field::Ref { relative: frame.relative(at, slot_of(capture)), col },
            ir::FieldValueIR::RefGodan { at: capture } => Field::RefGodan { relative: frame.relative(at, slot_of(capture)) },
            ir::FieldValueIR::RefRow { at: capture, col } => Field::RefRow { relative: frame.relative(at, slot_of(capture)), col },
        }
    }

    fn form_edit(&self, frame: Frame, at: usize, value: ir::FieldValueIR) -> FormEdit {
        let form = |value: ir::StrId| CForm::parse(self.text(value)).unwrap_or_else(|error| panic!("conjugated form of the retagging table: {error}"));
        match value {
            ir::FieldValueIR::Keep => FormEdit::Keep,
            ir::FieldValueIR::Set(value) => FormEdit::Set(form(value)),
            ir::FieldValueIR::ByForm { prefix, yes, no } => {
                FormEdit::ByForm { when: FormSet::prefixed(self.text(prefix)), yes: form(yes), no: form(no) }
            }
            ir::FieldValueIR::Ref { at: capture, .. } => FormEdit::Ref { relative: frame.relative(at, slot_of(capture)) },
            ir::FieldValueIR::RefGodan { .. } | ir::FieldValueIR::RefRow { .. } => {
                unreachable!("godan and row conversions are used only for conjugation type values (the parser checks this)")
            }
        }
    }

    fn edit(&self, frame: Frame, at: usize, plan: &ir::EditPlanIR, shape: EditShape) -> Edit {
        let surface = self.text_value(frame, at, plan.surface);
        let lemma = self.lemma_value(frame, at, plan.lemma);
        let kana = self.text_value(frame, at, plan.kana);
        let reading = plan.reading.map(|text| Arc::from(self.text(text)));
        let joins_kana = [Some(&surface), lemma.computed(), Some(&kana)]
            .into_iter()
            .flatten()
            .any(super::text_reads_kana);
        Edit {
            joins_kana,
            surface,
            pos: self.field_value(frame, at, plan.pos),
            lemma,
            conj_type: self.field_value(frame, at, plan.conj_type),
            form: self.form_edit(frame, at, plan.form),
            kana,
            reading,
            plan: EditPlan {
                read_source: shape.read_source,
                write_base: match plan.write {
                    ir::WriteBase::Clone => WriteBase::CloneReadSource,
                    ir::WriteBase::Fresh { .. } => WriteBase::Fresh,
                },
                self_text: shape.self_text,
                orth: if shape.clears_orth || plan.orth == ir::OrthPolicy::Clear { OrthPolicy::Clear } else { OrthPolicy::PreserveWriteBase },
                goshu: match plan.write {
                    ir::WriteBase::Clone => GoshuPolicy::FromWriteBase,
                    ir::WriteBase::Fresh { goshu } => GoshuPolicy::Set(intern(self.text(goshu)).expect("goshu string of the retagging table")),
                },
                marks: shape.marks,
            },
        }
    }

    fn base(frame: Frame, at: usize, source: ir::ReadSource) -> Option<i32> {
        match source {
            ir::ReadSource::Named(capture) => Some(frame.relative(at, slot_of(capture))),
            ir::ReadSource::SelfToken | ir::ReadSource::LastMerged => None,
        }
    }

    fn identity_edit(marks: MarkPolicy) -> Edit {
        let plan = EditPlan {
            read_source: ReadSource::ActionTarget,
            write_base: WriteBase::CloneReadSource,
            self_text: SelfText::ReadSourceToken,
            orth: OrthPolicy::PreserveWriteBase,
            goshu: GoshuPolicy::FromWriteBase,
            marks,
        };
        Edit {
            surface: Text::Keep,
            pos: Field::Keep,
            lemma: LemmaText::Computed(Text::Keep),
            conj_type: Field::Keep,
            form: FormEdit::Keep,
            kana: Text::Keep,
            reading: None,
            joins_kana: false,
            plan,
        }
    }

    fn blank(frame: Frame, at: usize, moved_comma: bool, from: ir::ReadSource, marks: MarkPolicy) -> BlankPlan {
        let (read_source, conjugation) = match Self::base(frame, at, from) {
            Some(relative) => (ReadSource::Named(relative), BlankPolicy::ClearConjugation),
            None => (ReadSource::ActionTarget, BlankPolicy::PreserveConjugation),
        };
        BlankPlan { read_source, conjugation, moved_comma, marks }
    }

    fn act(&self, frame: Frame, at: usize, action: &ir::ActionIR, marks: MarkPolicy) -> Act {
        let edit = |id: ir::EditId, shape: EditShape| Box::new(self.edit(frame, at, &self.ir.edits[id.0 as usize], shape));
        let target = EditShape { read_source: ReadSource::ActionTarget, self_text: SelfText::ReadSourceToken, clears_orth: false, marks };
        match *action {
            ir::ActionIR::Keep => Act::Keep,
            ir::ActionIR::Blank { moved, from } => Act::Blank(Self::blank(frame, at, moved, from, marks)),
            ir::ActionIR::Edit(id) => Act::Edit(edit(id, target)),
            ir::ActionIR::Copy { from, edit: plan } => {
                let shape = EditShape { read_source: ReadSource::Named(frame.relative(at, slot_of(from))), ..target };
                Act::Copy(match plan {
                    Some(id) => edit(id, shape),
                    None => {
                        let mut identity = Self::identity_edit(marks);
                        identity.plan.read_source = shape.read_source;
                        Box::new(identity)
                    }
                })
            }
            ir::ActionIR::Merge { last, base, edit: plan } => {
                let base = Self::base(frame, at, base);
                let shape = EditShape {
                    read_source: base.map_or(ReadSource::LastMerged, ReadSource::Named),
                    self_text: SelfText::MergedRange,
                    clears_orth: base.is_none(),
                    marks,
                };
                Act::Merge { last: frame.local(last), edit: edit(plan, shape) }
            }
            ir::ActionIR::Split { last, pieces } => Act::Split {
                last: frame.local(last),
                pieces: self
                    .ir
                    .slice(pieces)
                    .iter()
                    .map(|plan| self.edit(frame, at, plan, EditShape { clears_orth: plan.orth != ir::OrthPolicy::Inherit, ..target }))
                    .collect(),
            },
        }
    }

    fn context_site(side: ir::Side, item: u32) -> GuardSite {
        GuardSite::Context { side, item: item as usize }
    }

    fn guard(&self, frame: Frame, guard: ir::GuardIR) -> Guard {
        match guard {
            ir::GuardIR::Cond { slot, terms } => Guard { site: GuardSite::Slot(frame.local(slot)), test: GuardTest::Alts(self.terms(terms)) },
            ir::GuardIR::Consumed { slot } => Guard { site: GuardSite::Slot(frame.local(slot)), test: GuardTest::Consumed },
            ir::GuardIR::ContextCond { side, item, terms } => Guard { site: Self::context_site(side, item), test: GuardTest::Alts(self.terms(terms)) },
            ir::GuardIR::ContextTaken { side, item } => Guard { site: Self::context_site(side, item), test: GuardTest::Consumed },
        }
    }

    fn slot_act(&self, frame: Frame, at: usize, action: &ir::SlotActionIR, rule_id: &'static str) -> (SlotAct, Vec<Place>) {
        let later = self.ir.slice(action.later);
        let mut cases = Vec::with_capacity(1 + later.len());
        let mut places = Vec::new();
        for case in std::iter::once(action).chain(later) {
            let marks = Self::mark_policy(self.ir.slice(case.marks), rule_id);
            let act = self.act(frame, at, &case.action, marks);
            super::act_places(&act, &mut places);
            cases.push(ActCase { guard: case.guard.map(|guard| self.guard(frame, guard)), act });
        }
        let guarded = cases.iter().any(|case| case.guard.is_some());
        (SlotAct { cases, reads_origin: guarded || !places.is_empty() }, places)
    }

    fn mark_policy(marks: &[Mark], rule_id: &'static str) -> MarkPolicy {
        MarkPolicy {
            retag: marks.iter().find_map(|&mark| retag_mark(mark)),
            moved_comma: marks.contains(&Mark::MovedComma),
            kana_name: marks.contains(&Mark::KanaName),
            collocation: marks.contains(&Mark::Collocation),
            elongated: marks.contains(&Mark::Elongated),
            hou: hou_sense_mark(marks).map(|sense| (sense, HouSource::Rule(rule_id))),
            drop: match marks.iter().find_map(|&mark| drop_tags(mark)) {
                Some(tags) => DropPolicy::Tag { tags, evidence: EvidenceSource::ActionTargetBeforeEdit, on_no_evidence: NoEvidence::PreserveCurrent },
                None => DropPolicy::None,
            },
        }
    }

    fn tree_column(&self, columns: &[ir::ContextColumnIR], column: &ir::ContextColumnIR) -> TreeColumn {
        let relation = if column.side == ir::ColumnSide::Head { TreeRelation::Head } else { TreeRelation::Dep };
        let next = column.next.map(|next| Box::new(self.tree_column(columns, &columns[next as usize])));
        TreeColumn { relation, reject: column.reject, repeat: column.repeat, items: self.slots(column.items), next }
    }

    fn reject_atom(&self, relative: i32, group: Vec<Cond>) -> RejectAtom {
        RejectAtom { relative, sees_vacant: conds_see_vacant(&group), group }
    }

    fn row(&self, rule: &ir::RuleIR) -> (Row, RowAnchor, Vec<NeighbourGate>) {
        let frame = Frame { base: rule.slots.start };
        let rule_id = self.text(rule.id);
        let slots = self.slots(rule.slots);
        let anchor = match rule.anchor {
            AnchorIR::Scan => RowAnchor::Scan,
            AnchorIR::Indexed { field, slot, members } => RowAnchor::Indexed {
                surface: field == AnchorField::Surface,
                slot: frame.local(slot) as u8,
                values: self.ir.slice(members).iter().map(|&member| self.text(member)).collect(),
            },
        };
        let not = self
            .ir
            .slice(rule.rejects)
            .iter()
            .map(|reject| {
                let atoms = self.ir.slice(reject.atoms).iter();
                atoms.map(|atom| self.reject_atom(atom.at.0, self.conds(atom.conds))).collect()
            })
            .collect();
        let ctx = rule.ctx.map(|ctx| {
            let mut spec = CtxSpec { lazy: ctx.lazy, ..Default::default() };
            let columns = self.ir.slice(ctx.columns);
            let chained: Vec<u32> = columns.iter().filter_map(|column| column.next).collect();
            for (index, column) in columns.iter().enumerate() {
                if chained.contains(&(index as u32)) {
                    continue;
                }
                let items = self.slots(column.items);
                match (column.reject, column.side) {
                    (_, ir::ColumnSide::Head | ir::ColumnSide::Dep) => spec.tree.push(self.tree_column(columns, column)),
                    (true, ir::ColumnSide::Left) => spec.not.push((ir::Side::Left, items)),
                    (true, _) => spec.not.push((ir::Side::Right, items)),
                    (false, ir::ColumnSide::Left) if spec.left.is_empty() => spec.left = items,
                    (false, ir::ColumnSide::Left) => spec.also.push((ir::Side::Left, items)),
                    (false, _) if spec.right.is_empty() => spec.right = items,
                    (false, _) => spec.also.push((ir::Side::Right, items)),
                }
            }
            Box::new(spec)
        });
        let texts = self
            .ir
            .slice(rule.texts)
            .iter()
            .map(|text| {
                TextExec::new(TextSpec {
                    parts: self
                        .ir
                        .slice(text.parts)
                        .iter()
                        .map(|part| match *part {
                            ir::TextPartIR::Slots { from, to } => TextPart::Slots(frame.local(from), frame.local(to)),
                            ir::TextPartIR::Context { side: ir::Side::Left, item } => TextPart::Left(item as usize),
                            ir::TextPartIR::Context { side: ir::Side::Right, item } => TextPart::Right(item as usize),
                        })
                        .collect(),
                    trim: self.text(text.trim),
                    strip: self.text(text.strip),
                    alts: self.terms(text.terms),
                })
            })
            .collect();
        let mut reads = OriginReads::default();
        let acts: Vec<Option<SlotAct>> = self
            .ir
            .slice(rule.actions)
            .iter()
            .enumerate()
            .map(|(at, action)| {
                action.as_ref().map(|action| {
                    let (slot_act, places) = self.slot_act(frame, at, action, rule_id);
                    for place in &places {
                        match *place {
                            Place::Slot(relative) => {
                                let target = usize::try_from(at as i64 + i64::from(relative)).ok().and_then(|target| slots.get(target));
                                reads.runs |= target.is_some_and(|target| target.quant != Quant::One);
                            }
                            Place::Left(_) => reads.left = true,
                            Place::Right(_) => reads.right = true,
                        }
                    }
                    slot_act
                })
            })
            .collect();
        let mut row_refs = Vec::new();
        for (at, slot_act) in acts.iter().enumerate() {
            for case in slot_act.iter().flat_map(|slot_act| &slot_act.cases) {
                super::act_row_refs(&case.act, at, &mut row_refs);
            }
        }
        let order = rule.order.map(|order| OrderSpec {
            from: frame.local(order.from),
            to: frame.local(order.to),
            perm: self.ir.slice(order.perm).iter().map(|&slot| frame.local(slot)).collect(),
        });
        let right = self.terms(rule.right);
        let row = Row {
            lazy: slots.iter().any(|slot| slot.quant.is_lazy()),
            pos_gate: self.pos_gate(&slots),
            id: rule_id,
            band: rule.band as usize,
            pass: rule.pass as usize,
            left: Side::new(self.terms(rule.left)),
            slots,
            right_sees_vacant: alts_see_vacant(&right),
            right,
            not,
            ctx,
            texts,
            reads,
            row_refs,
            acts,
            order,
        };
        let neighbours = self.neighbour_gates(&row);
        (row, anchor, neighbours)
    }

    fn neighbour_gates(&self, row: &Row) -> Vec<NeighbourGate> {
        let gate = |side: ir::Side, sees_vacant: bool, alts: &[Vec<Cond>]| {
            self.gating_bits(alts).map(|alts| NeighbourGate { side, sees_vacant, alts })
        };
        let context_gate = |side: ir::Side, items: &[Slot]| {
            let nearest = match side {
                ir::Side::Left => items.last(),
                ir::Side::Right => items.first(),
            };
            let nearest = nearest.filter(|slot| slot.quant == Quant::One)?;
            gate(side, nearest.sees_vacant, &nearest.alts)
        };
        let mut gates = vec![
            gate(ir::Side::Left, row.left.sees_vacant, &row.left.alts),
            gate(ir::Side::Right, row.right_sees_vacant, &row.right),
        ];
        if let Some(ctx) = &row.ctx {
            gates.push(context_gate(ir::Side::Left, &ctx.left));
            gates.push(context_gate(ir::Side::Right, &ctx.right));
            gates.extend(ctx.also.iter().map(|(side, items)| context_gate(*side, items)));
        }
        gates.into_iter().flatten().collect()
    }

    fn gating_bits(&self, alts: &[Vec<Cond>]) -> Option<Vec<u128>> {
        let bits: Vec<u128> = alts.iter().map(|alt| self.alt_pos_bits(alt)).collect();
        (!bits.is_empty() && bits.iter().all(|&bits| bits != 0)).then_some(bits)
    }

    fn pos_class(&self, text: &'static str) -> u128 {
        *self.pos_classes.borrow_mut().entry(text).or_insert_with(|| class_of(text))
    }

    fn pat_pos_bits(&self, pat: &Pat) -> u128 {
        match pat.mode {
            PatMode::Prefix | PatMode::Equal | PatMode::Exact => self.pos_class(pat.text),
            PatMode::Suffix => 0,
        }
    }

    fn cond_pos_bits(&self, cond: &Cond) -> u128 {
        match &cond.kind {
            Kind::Field(Key::Text(Col::Pos), pats) if !cond.neg => {
                pats.iter().map(|pat| self.pat_pos_bits(pat)).reduce(|a, b| a & b).unwrap_or(0)
            }
            _ => 0,
        }
    }

    fn alt_pos_bits(&self, alt: &[Cond]) -> u128 {
        alt.iter().fold(0, |bits, cond| bits | self.cond_pos_bits(cond))
    }

    fn slot_pos_gate(&self, index: usize, leading: &[Slot]) -> Option<PosGate> {
        self.gating_bits(&leading[index].alts).map(|alts| {
            let reads_vacant = leading[..=index].iter().map(|slot| slot.sees_vacant).collect();
            PosGate { slot: index as u8, alts: alts.into_boxed_slice(), reads_vacant }
        })
    }

    fn pos_gate(&self, slots: &[Slot]) -> Box<[PosGate]> {
        let fixed = slots.iter().take_while(|slot| slot.quant == Quant::One).count();
        (0..fixed).filter_map(|index| self.slot_pos_gate(index, &slots[..fixed])).collect()
    }
}

pub fn compile_table_in(
    pool: &'static str,
    view: &RewriteIR<'_>,
    band_count: usize,
    symbols: &dyn Fn(&str) -> SymbolId,
) -> Result<Table, String> {
    let compiler = Compiler {
        pool,
        ir: view,
        symbols,
        pooled_symbols: RefCell::new(vec![UNRESOLVED_SLOT; pool.len()]),
        pos_classes: RefCell::default(),
        form_sets: RefCell::default(),
        errors: RefCell::default(),
    };
    let mut builder = TableBuilder::new(band_count, view.rules.len());
    for rule in view.rules {
        let failed_before = compiler.errors.borrow().len();
        let (row, anchor, neighbours) = compiler.row(rule);
        if row.reads_lazy_context() {
            compiler.fail("references a context column that holds a lazy repetition (`*?`, `*N?`)".to_owned());
        }
        compiler.label_errors_since(failed_before, row.id);
        builder.push(row, anchor, &neighbours);
    }
    let errors = compiler.errors.into_inner();
    if errors.is_empty() { Ok(builder.finish(symbols)) } else { Err(format!("rule IR load error: {}", errors.join("; "))) }
}
