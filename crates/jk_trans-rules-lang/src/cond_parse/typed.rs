use std::collections::HashSet;
use std::hash::Hash;

use jk_trans_rules_ir::store::Store;

use super::{
    ALWAYS_FALSE_MESSAGE, ALWAYS_TRUE_MESSAGE, ClassMembers, ClassPart, EMPTY_VALUE_MESSAGE, FieldShape, Lookup,
    REPEATED_ALTERNATIVE_MESSAGE, REPEATED_CHECK_MESSAGE, SAME_OPERAND_SHAPE_MESSAGE, Tree,
    ValueSpec, check_normalized, check_normalized_set, check_values, class_bits, class_count, class_key, contains_key, contains_literal, contains_text, dead_form_test,
    expand_macro, field_key, same_cond, same_operand_key, slot_filter, solve, span_class_key,
    unknown_key_message, unknown_list_message, value_pats,
};
use crate::cond_ast::{
    ClassCheck, ClassItem, ClassItemKind, ContainsCheck, ContainsValueKind, CountRange, EdgeCheck, EdgeWord,
    FLAG_VALUE, FieldCheck, FieldValue, FieldValueKind, Flag, FlagCheck, SameCheck, SlotOperand, TestAlt,
    TokenCheck,
};

use crate::cst::SourceSpan;
use crate::grammar_base::char_slice;
use crate::repeated_values::{covered_part, repeated_message};
use crate::rewrite_syntax::token_cond::{Cond, Filter, Kind, Operand, SrcRange};

pub(crate) struct Reject {
    pub(crate) message: String,
    pub(crate) span: Option<SourceSpan>,
}

impl Reject {
    fn at(span: SourceSpan, message: String) -> Self {
        Reject { message, span: Some(span) }
    }
}

struct Lowering<'l, 'a> {
    lookup: Lookup<'l, 'a>,
    store: Store<'a>,
}

pub(crate) fn dnf_of_alts<'a>(
    alts: &[TestAlt],
    lookup: Lookup<'_, 'a>,
    store: Store<'a>,
) -> Result<Vec<Vec<Cond<'a>>>, Reject> {
    let tree = Lowering { lookup, store }.alts_tree(alts)?;
    solve(&tree).map_err(|message| Reject { message, span: None })
}

fn source_range(span: SourceSpan) -> SrcRange {
    SrcRange { start: span.start as usize, end: span.end as usize }
}

fn at_span<T>(span: SourceSpan, result: Result<T, String>) -> Result<T, Reject> {
    result.map_err(|message| Reject::at(span, message))
}

fn value_span(value: SourceSpan, check: SourceSpan) -> SourceSpan {
    if value.start == value.end { check } else { value }
}

fn literal(span: SourceSpan, cond: Result<Cond<'_>, Reject>) -> Result<Tree<'_>, Reject> {
    let cond = cond.and_then(|cond| at_span(span, dead_form_test(&cond.kind).map(|()| cond)))?;
    Ok(Tree::Lit(Cond { range: source_range(span), ..cond }))
}

struct ListFaults {
    repeated: &'static str,
    complement: &'static str,
}

const ALL_OF: ListFaults = ListFaults { repeated: REPEATED_CHECK_MESSAGE, complement: ALWAYS_FALSE_MESSAGE };

const ANY_OF: ListFaults =
    ListFaults { repeated: REPEATED_ALTERNATIVE_MESSAGE, complement: ALWAYS_TRUE_MESSAGE };

#[derive(Default)]
struct Distinct<'a> {
    kept: Vec<Tree<'a>>,
    meanings: HashSet<String>,
}

impl<'a> Distinct<'a> {
    fn push(&mut self, next: Tree<'a>, span: SourceSpan, list: &ListFaults) -> Result<(), Reject> {
        if self.meanings.contains(&next.meaning(true)) {
            return Err(Reject::at(span, list.complement.to_string()));
        }
        if !self.meanings.insert(next.meaning(false)) {
            return Err(Reject::at(span, list.repeated.to_string()));
        }
        self.kept.push(next);
        Ok(())
    }
}

fn reject_repeated<'v, V: Eq + Hash + Copy>(
    parts: &[(SourceSpan, Vec<V>)],
    text_of: impl Fn(V) -> &'v str,
) -> Result<(), Reject> {
    match covered_part(parts) {
        Some((span, values)) => Err(Reject::at(*span, repeated_message(text_of(values[0])))),
        None => Ok(()),
    }
}

fn repeated_class_name(items: &[ClassItem]) -> Option<(SourceSpan, &str)> {
    let named = items.iter().filter_map(|item| match &item.kind {
        ClassItemKind::Name(name) => Some(((item.span, name.as_str()), class_bits(name))),
        ClassItemKind::Literal(_) => None,
    });
    covered_part(&named.collect::<Vec<_>>()).map(|(name, _)| *name)
}

fn is_empty_text(value: &FieldValue) -> bool {
    matches!(&value.kind, FieldValueKind::Exact(text) | FieldValueKind::Quoted(text) if text.is_empty())
}

fn edge_cond<'a>(check: &EdgeCheck) -> Cond<'a> {
    let kind = match check.word {
        EdgeWord::Bos | EdgeWord::Eos => Kind::Edge,
        EdgeWord::Vacant => Kind::Vacant,
    };
    Cond::new(kind, check.negated)
}

impl<'a> Lowering<'_, 'a> {
    fn alts_tree(&self, alts: &[TestAlt]) -> Result<Tree<'a>, Reject> {
        let mut terms = Distinct::default();
        for alt in alts {
            terms.push(self.alt_tree(alt)?, alt.span, &ANY_OF)?;
        }
        Ok(Tree::Or(terms.kept))
    }

    fn alt_tree(&self, alt: &TestAlt) -> Result<Tree<'a>, Reject> {
        let mut items = Distinct::default();
        for check in &alt.tests {
            items.push(self.check_tree(check)?, check.span(), &ALL_OF)?;
        }
        Ok(Tree::And(items.kept))
    }

    fn check_tree(&self, check: &TokenCheck) -> Result<Tree<'a>, Reject> {
        match check {
            TokenCheck::Always(_) => Ok(Tree::And(Vec::new())),
            TokenCheck::Group(group) => {
                let inner = self.alts_tree(&group.alts)?;
                Ok(if group.negated { Tree::Not(Box::new(inner)) } else { inner })
            }
            TokenCheck::Macro(call) => expand_macro(self.lookup, &call.name, source_range(call.span), call.negated)
                .map_err(|message| Reject::at(call.span, message)),
            TokenCheck::Flag(flag) => literal(flag.span, self.flag(flag)),
            TokenCheck::Field(field) => literal(field.span, self.field(field)),
            TokenCheck::Contains(contains) => literal(contains.span, self.contains(contains)),
            TokenCheck::Class(class) => literal(class.span, self.class(class)),
            TokenCheck::Same(same) => literal(same.span, at_span(same.span, self.same(same))),
            TokenCheck::Edge(edge) => literal(edge.span, Ok(edge_cond(edge))),
        }
    }

    fn value_specs(&self, value: &FieldValue) -> Vec<ValueSpec<'a>> {
        match &value.kind {
            FieldValueKind::Exact(text) => vec![ValueSpec::Bare(self.store.text(text))],
            FieldValueKind::Prefix(text) => vec![ValueSpec::Prefix(self.store.text(text))],
            FieldValueKind::PrefixAndSuffix => vec![ValueSpec::PrefixAndSuffix],
            FieldValueKind::Suffix(text) => vec![ValueSpec::Suffix(self.store.text(text))],
            FieldValueKind::List { name, suffix } => {
                vec![ValueSpec::List { name: self.store.text(name), suffix: *suffix }]
            }
            FieldValueKind::Quoted(text) => vec![ValueSpec::Bare(self.store.text(text))],
        }
    }

    fn flag(&self, check: &FlagCheck) -> Result<Cond<'a>, Reject> {
        match check.flag {
            Flag::Adj => return Ok(Cond::new(Kind::Adjacent, check.negated)),
            Flag::El => return Ok(Cond::new(Kind::Stretch, check.negated)),
            Flag::Ek => {}
        }
        let value = FieldValue { span: check.span, kind: FieldValueKind::Exact(FLAG_VALUE.to_string()) };
        let spelled = FieldCheck {
            span: check.span,
            negated: check.negated,
            key: check.flag.key().to_string(),
            values: vec![value],
        };
        self.field(&spelled)
    }

    fn field(&self, check: &FieldCheck) -> Result<Cond<'a>, Reject> {
        let only_exact = |only: &str| {
            matches!(
                check.values.as_slice(),
                [FieldValue { kind: FieldValueKind::Exact(value) | FieldValueKind::Quoted(value), .. }]
                    if value == only
            )
        };
        let key = field_key(&check.key, only_exact).ok_or_else(|| unknown_key_message(&check.key));
        let key = at_span(check.span, key)?;
        let shape = FieldShape::of(&check.key, key);
        let several = check.values.len() > 1;
        let mut groups = Vec::new();
        for value in &check.values {
            let span = value_span(value.span, check.span);
            for spec in self.value_specs(value) {
                let pats = at_span(span, value_pats(spec, shape, self.lookup))?;
                if several && is_empty_text(value) {
                    return Err(Reject::at(span, EMPTY_VALUE_MESSAGE.to_string()));
                }
                groups.push((span, pats));
            }
        }
        for (span, pats) in &groups {
            at_span(*span, check_values(key, pats, self.lookup))?;
        }
        let parts: Vec<_> = groups
            .iter()
            .map(|(span, pats)| (*span, pats.iter().map(|pat| (pat.text, pat.mode as u8)).collect()))
            .collect();
        reject_repeated(&parts, |(text, _)| text)?;
        let pats = groups.into_iter().flat_map(|(_, pats)| pats).collect();
        Ok(Cond::new(Kind::Field(key, pats), check.negated))
    }

    fn contains(&self, check: &ContainsCheck) -> Result<Cond<'a>, Reject> {
        let key = at_span(check.span, contains_key(&check.key))?;
        let mut parts: Vec<(SourceSpan, Vec<&'a str>)> = Vec::new();
        for value in &check.values {
            let span = value_span(value.span, check.span);
            let mut texts = Vec::new();
            match &value.kind {
                ContainsValueKind::Quoted(text) => self.contains_literal(text, span, &mut texts)?,
                ContainsValueKind::List(name) => self.contains_list(name, span, &mut texts)?,
                ContainsValueKind::Text(text) => self.contains_text(text, span, &mut texts)?,
            }
            at_span(span, texts.iter().try_for_each(|text| check_normalized(key, text)))?;
            parts.push((span, texts));
        }
        reject_repeated(&parts, |text| text)?;
        let texts = parts.into_iter().flat_map(|(_, texts)| texts).collect();
        Ok(Cond::new(Kind::Contains(key, texts), check.negated))
    }

    fn contains_list(&self, name: &str, span: SourceSpan, texts: &mut Vec<&'a str>) -> Result<(), Reject> {
        let words = self.lookup.words(name).ok_or_else(|| unknown_list_message(name));
        texts.extend(at_span(span, words)?);
        Ok(())
    }

    fn contains_text(&self, text: &str, span: SourceSpan, texts: &mut Vec<&'a str>) -> Result<(), Reject> {
        let text = at_span(span, contains_text(text))?;
        texts.push(self.store.text(text));
        Ok(())
    }

    fn contains_literal(&self, text: &str, span: SourceSpan, texts: &mut Vec<&'a str>) -> Result<(), Reject> {
        let text = at_span(span, contains_literal(text))?;
        texts.push(self.store.text(text));
        Ok(())
    }

    fn class(&self, check: &ClassCheck) -> Result<Cond<'a>, Reject> {
        let (key, span) = match check.slice {
            Some(range) => {
                let key = at_span(check.span, span_class_key(&check.key))?;
                (key, Some(at_span(check.span, char_slice(range.from, range.to))?))
            }
            None => (at_span(check.span, class_key(&check.key))?, None),
        };
        let mut members = ClassMembers::default();
        for item in &check.classes {
            if let ClassItemKind::Literal(text) = &item.kind {
                at_span(item.span, check_normalized_set(key, text))?;
                let characters: Vec<_> = text.chars().map(|c| (item.span, vec![c])).collect();
                if let Some((span, repeated)) = covered_part(&characters) {
                    return Err(Reject::at(*span, repeated_message(&repeated[0].to_string())));
                }
            }
        }
        if let Some(name) = repeated_class_name(&check.classes) {
            return Err(Reject::at(name.0, repeated_message(name.1)));
        }
        for item in &check.classes {
            let part = match &item.kind {
                ClassItemKind::Name(name) => ClassPart::Name(self.store.text(name)),
                ClassItemKind::Literal(text) => ClassPart::Literal(self.store.text(text)),
            };
            at_span(item.span, members.add(part))?;
        }
        let (mut min, mut max) = (1usize, usize::MAX);
        if let Some(CountRange { from, to }) = check.count {
            (min, max) = at_span(check.span, class_count(from, to))?;
        }
        let kind = Kind::Class { key, mask: members.mask, set: members.set, min, max, span };
        Ok(Cond::new(kind, check.negated))
    }

    fn same(&self, check: &SameCheck) -> Result<Cond<'a>, String> {
        same_cond(self.operand(&check.left)?, self.operand(&check.right)?, check.negated)
    }

    fn operand(&self, slot: &SlotOperand) -> Result<Operand, String> {
        let key = same_operand_key(&slot.key)?;
        let span = slot.slice.map(|range| char_slice(range.from, range.to)).transpose()?;
        let mut filters = Vec::new();
        for name in &slot.filters {
            let filter = name.parse::<Filter>().map_err(|_| SAME_OPERAND_SHAPE_MESSAGE.to_string())?;
            filters.push(slot_filter(filter)?);
        }
        Ok(Operand { key, span, filters, len: slot.len })
    }
}
