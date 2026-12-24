use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;

use jk_trans_rules_ir::fact_ir::{FactDef, FactId, FactTy};
use jk_trans_rules_ir::form_set::FormSet;
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::table_ir::{AtomIR, CondIR, TestIR};
use jk_trans_rules_ir::value_text::split_outside_quotes;
use crate::table_lint::{CONTRADICTORY_CONDITION, cond_contradictory};

use super::{Binding, Fail, MAX_TOKEN_OFFSET, Scope, Span, bounded_count, decoded, ir, word_span};
use crate::cond_parse::{
    ALWAYS_FALSE_MESSAGE, ALWAYS_TRUE_MESSAGE, Names, REPEATED_CHECK_MESSAGE, dnf_of_alts, unknown_form_message,
};
use crate::cst::SourceSpan;
use crate::format::lower_list;
use crate::syntax::column;
use crate::rule_literals::{unnormalized_error, unnormalized_headword_detail};
use crate::rewrite_syntax::token_cond;
use crate::unified::chain_hir::{
    CallArg, ChainCond, ColumnSpan, CompareOp, CompareRhs, Comparison, CondAtom, IndexTerm, Operand,
    PredicateCall, Quantifier, Subject, Term, TokenTest,
};
use crate::unified::chain_stmt_hir::Word;

const CMP_NAMES_HINT: &str = "(== != < <= > >=)";

const UNSUPPORTED_CHAIN_CHECK: &str = "chain token conditions use only the p s l lb k f t is mk words and character classes (BOS, EOS, VACANT, adj, ek, el, d, dx, sc, os and the column comparison $s==$l are not used)";

const SUBJECT_WORDS: [(&str, ir::Subject); 11] = [
    ("content.last", ir::Subject::ContentLast),
    ("content.second_last", ir::Subject::ContentSecondLast),
    ("head_single", ir::Subject::HeadSingle),
    ("prev.content_last", ir::Subject::PrevContentLast),
    ("prev.nominal_ga_content_last", ir::Subject::PrevNominalGaContentLast),
    ("next.content_first", ir::Subject::NextContentFirst),
    ("next.content_last", ir::Subject::NextContentLast),
    ("next.function_first", ir::Subject::NextFunctionFirst),
    ("prev_or_content_last", ir::Subject::PrevOrContentLast),
    ("aspect_host", ir::Subject::AspectHost),
    ("next.next_content_first", ir::Subject::NextNextContentFirst),
];

fn named_subject(word: &str) -> Option<ir::Subject> {
    SUBJECT_WORDS.iter().find(|(name, _)| *name == word).map(|&(_, subject)| subject)
}

#[derive(Clone, Copy)]
enum RelativeError {
    Unknown,
    OffsetRange,
}

impl RelativeError {
    fn message(self, unknown: String) -> String {
        match self {
            RelativeError::Unknown => unknown,
            RelativeError::OffsetRange => offset_range_message(),
        }
    }
}

fn offset_range_message() -> String {
    format!("the index number must be from 0 to {MAX_TOKEN_OFFSET}")
}

fn token_offset(digits: &str) -> Result<usize, RelativeError> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(RelativeError::Unknown);
    }
    let offset = digits.parse::<usize>().map_err(|_| RelativeError::OffsetRange)?;
    if offset > MAX_TOKEN_OFFSET {
        return Err(RelativeError::OffsetRange);
    }
    Ok(offset)
}

type IndexTerms<'a> = [(bool, &'a str)];

fn term_text(term: &Term) -> &str {
    match term {
        Term::Num(text) | Term::Path(text) => text.as_str(),
    }
}

fn index_terms(index: &[IndexTerm]) -> Vec<(bool, &str)> {
    index.iter().map(|IndexTerm { negated, term }| (*negated, term_text(term))).collect()
}

fn cursor_subject(terms: &IndexTerms<'_>) -> Result<ir::Subject, RelativeError> {
    match terms {
        [(false, "cursor")] => Ok(ir::Subject::After(0)),
        [(false, "cursor"), (true, digits)] => token_offset(digits).map(ir::Subject::Before),
        [(false, "cursor"), (false, digits)] => token_offset(digits).map(ir::Subject::After),
        _ => Err(RelativeError::Unknown),
    }
}

fn span_end_subject(scope: &Scope, terms: &IndexTerms<'_>) -> Result<ir::Subject, RelativeError> {
    let [(false, "cursor"), (false, span_end), after @ ..] = terms else {
        return Err(RelativeError::Unknown);
    };
    let name = span_end.strip_suffix(".len").ok_or(RelativeError::Unknown)?;
    let Some(Binding::Span(slot)) = scope.get(name) else {
        return Err(RelativeError::Unknown);
    };
    match after {
        [] => Ok(ir::Subject::AtSpanEnd { slot, back: 0 }),
        [(true, "1")] => Ok(ir::Subject::AtSpanEnd { slot, back: 1 }),
        [(false, ahead)] => Ok(ir::Subject::AfterSpan { slot, ahead: token_offset(ahead)? }),
        _ => Err(RelativeError::Unknown),
    }
}

fn relative_subject(scope: &Scope, terms: &IndexTerms<'_>) -> Result<ir::Subject, RelativeError> {
    match span_end_subject(scope, terms) {
        Err(RelativeError::Unknown) => cursor_subject(terms),
        found => found,
    }
}

fn named_position(scope: &Scope, name: &str) -> Result<ir::Subject, RelativeError> {
    if let Some(subject) = named_subject(name) {
        return Ok(subject);
    }
    match scope.get(name) {
        Some(Binding::Token(offset)) => Ok(ir::Subject::At(offset)),
        _ => Err(RelativeError::Unknown),
    }
}

fn subject_of(scope: &Scope, subject: &Subject) -> Result<ir::Subject, RelativeError> {
    match &subject.index {
        None => named_position(scope, &subject.path),
        Some(index) if subject.path == "token" => relative_subject(scope, &index_terms(index)),
        Some(_) => Err(RelativeError::Unknown),
    }
}

fn term_of(scope: &Scope, word: &str) -> Option<ir::Term> {
    match word {
        "cursor" => return Some(ir::Term::Cursor),
        "function.start" => return Some(ir::Term::FunctionStart),
        "function.length" => return Some(ir::Term::FunctionLength),
        _ => {}
    }
    if let Ok(value) = word.parse::<usize>() {
        return Some(ir::Term::Int(value));
    }
    let (name, field) = word.split_once('.')?;
    match (scope.get(name)?, field) {
        (Binding::Compound(slot), "start") => Some(ir::Term::CompoundStart(slot)),
        (Binding::Span(slot), "len") => Some(ir::Term::SpanLen(slot)),
        _ => None,
    }
}

fn signed<'s>(holds: bool, cond: ir::Bool<'s>, store: Store<'s>) -> ir::Bool<'s> {
    if holds { cond } else { ir::Bool::Not(store.one(cond)) }
}

fn span_of(span: ColumnSpan) -> Span {
    (span.column, span.len)
}

fn source_span_of(span: SourceSpan) -> Span {
    (span.start as usize, (span.end - span.start) as usize)
}

fn compare_cmp(op: CompareOp) -> ir::Cmp {
    match op {
        CompareOp::Eq => ir::Cmp::Eq,
        CompareOp::Ne => ir::Cmp::Ne,
        CompareOp::Ge => ir::Cmp::Ge,
        CompareOp::Le => ir::Cmp::Le,
        CompareOp::Gt => ir::Cmp::Gt,
        CompareOp::Lt => ir::Cmp::Lt,
    }
}

struct IndexText<'a>(&'a [IndexTerm]);

impl fmt::Display for IndexText<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, IndexTerm { negated, term }) in self.0.iter().enumerate() {
            if at > 0 {
                out.write_str(if *negated { "-" } else { "+" })?;
            }
            match term {
                Term::Num(text) | Term::Path(text) => out.write_str(text)?,
            }
        }
        Ok(())
    }
}

fn shown(subject: &Subject) -> Cow<'_, str> {
    match &subject.index {
        None => Cow::Borrowed(subject.path.as_str()),
        Some(index) => Cow::Owned(format!("{}[{}]", subject.path, IndexText(index))),
    }
}

fn form_set_of(cond: &CondIR) -> Result<FormSet, String> {
    let mut union = FormSet::NONE;
    for term in cond.terms {
        let mut conjunction = FormSet::NONE.complement();
        for atom in *term {
            let TestIR::Form(set) = atom.test else {
                return Err("conditions after head.effective_form use only the f and fk words".to_owned());
            };
            conjunction = conjunction.intersection(if atom.negated { set.complement() } else { set });
        }
        union = union.union(conjunction);
    }
    Ok(union)
}

fn chain_test<'s>(kind: &token_cond::Kind<'s>, store: Store<'s>) -> Option<TestIR<'s>> {
    let supported = |key: &token_cond::Key| {
        matches!(key, token_cond::Key::Text(_) | token_cond::Key::Ni | token_cond::Key::Mark)
    };
    if let Some(set) = FormSet::of_condition(kind) {
        return Some(TestIR::Form(set));
    }
    match kind {
        token_cond::Kind::Field(key, patterns) if supported(key) => {
            Some(TestIR::Field { key: *key, patterns: store.slice_from_iter(patterns.iter().cloned()) })
        }
        token_cond::Kind::Contains(key, texts) => Some(TestIR::Contains { key: *key, texts: store.slice(texts) }),
        token_cond::Kind::Class { key, mask, set, min, max, span } => {
            Some(TestIR::Class { key: *key, mask: *mask, set, min: *min, max: *max, span: *span })
        }
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Joint {
    All,
    Any,
}

impl Joint {
    fn under(self, holds: bool) -> Joint {
        match (self, holds) {
            (Joint::All, true) | (Joint::Any, false) => Joint::All,
            (Joint::Any, true) | (Joint::All, false) => Joint::Any,
        }
    }

    fn decided_message(self) -> &'static str {
        match self {
            Joint::All => ALWAYS_FALSE_MESSAGE,
            Joint::Any => ALWAYS_TRUE_MESSAGE,
        }
    }
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
enum TermKey {
    Leaf { holds: bool, meaning: String },
    All(BTreeSet<TermKey>),
    Any(BTreeSet<TermKey>),
}

impl TermKey {
    fn joined(joint: Joint, parts: impl Iterator<Item = TermKey>) -> TermKey {
        let mut keys: BTreeSet<TermKey> = parts.flat_map(|part| part.split(joint)).collect();
        match (keys.len(), joint) {
            (1, _) => keys.pop_first().expect("len 1"),
            (_, Joint::All) => TermKey::All(keys),
            (_, Joint::Any) => TermKey::Any(keys),
        }
    }

    fn split(self, joint: Joint) -> BTreeSet<TermKey> {
        match (self, joint) {
            (TermKey::All(keys), Joint::All) | (TermKey::Any(keys), Joint::Any) => keys,
            (key, _) => BTreeSet::from([key]),
        }
    }

    fn negated(&self) -> TermKey {
        match self {
            TermKey::Leaf { holds, meaning } => TermKey::Leaf { holds: !holds, meaning: meaning.clone() },
            TermKey::All(keys) => TermKey::Any(keys.iter().map(TermKey::negated).collect()),
            TermKey::Any(keys) => TermKey::All(keys.iter().map(TermKey::negated).collect()),
        }
    }
}

fn term_key(cond: &ir::Bool<'_>, holds: bool) -> TermKey {
    let leaf = |meaning| TermKey::Leaf { holds, meaning };
    match cond {
        ir::Bool::Not(inner) => term_key(inner, !holds),
        ir::Bool::And(items) => {
            TermKey::joined(Joint::All.under(holds), items.iter().map(|item| term_key(item, holds)))
        }
        ir::Bool::Or(items) => {
            TermKey::joined(Joint::Any.under(holds), items.iter().map(|item| term_key(item, holds)))
        }
        ir::Bool::Compare(compare) => relation_key(Sum::of(compare.left), compare.cmp, Sum::of(compare.right), holds),
        ir::Bool::Length(length) => length_key(length, holds),
        ir::Bool::LemmaIs(subject, lemmas) => leaf(format!("LemmaIs {subject:?} {:?}", unordered(lemmas))),
        ir::Bool::AuxOp(ops) => leaf(format!("AuxOp {:?}", unordered(ops))),
        ir::Bool::Token(test) => leaf(format!("Token {:?} {:?}", test.on, token_cond_meaning(&test.cond))),
        other => leaf(format!("{other:?}")),
    }
}

fn unordered<T: fmt::Debug>(items: &[T]) -> BTreeSet<String> {
    items.iter().map(|item| format!("{item:?}")).collect()
}

struct Sum {
    parts: Vec<String>,
    constant: i128,
}

impl Sum {
    fn of(terms: &[ir::Term]) -> Sum {
        let mut sum = Sum { parts: Vec::new(), constant: 0 };
        for term in terms {
            match term {
                ir::Term::Int(value) => sum.constant += *value as i128,
                other => sum.parts.push(format!("{other:?}")),
            }
        }
        sum.parts.sort();
        sum
    }
}

fn relation_key(left: Sum, cmp: ir::Cmp, right: Sum, holds: bool) -> TermKey {
    let gap = right.constant - left.constant;
    let (mut left, mut right) = (left.parts, right.parts);
    let (mut equal, mut holds, mut bound) = match cmp {
        ir::Cmp::Eq => (true, holds, gap),
        ir::Cmp::Ne => (true, !holds, gap),
        ir::Cmp::Lt => (false, holds, gap),
        ir::Cmp::Ge => (false, !holds, gap),
        ir::Cmp::Le => (false, holds, gap + 1),
        ir::Cmp::Gt => (false, !holds, gap + 1),
    };
    if !right.is_empty() && (left.is_empty() || right < left) {
        std::mem::swap(&mut left, &mut right);
        holds ^= !equal;
        bound = if equal { -bound } else { 1 - bound };
    }
    let below_one = !equal && right.is_empty() && bound == 1;
    if below_one {
        (equal, bound) = (true, 0);
    }
    let relation = if equal { "=" } else { "<" };
    TermKey::Leaf { holds, meaning: format!("{left:?} {relation} {right:?} + {bound}") }
}

fn length_key(length: &ir::Length, holds: bool) -> TermKey {
    let measured = Sum { parts: vec![format!("{:?}", length.of)], constant: 0 };
    relation_key(measured, length.cmp, Sum { parts: Vec::new(), constant: length.n as i128 }, holds)
}

fn token_cond_meaning(cond: &CondIR<'_>) -> BTreeSet<BTreeSet<(bool, String)>> {
    cond.terms.iter().map(|term| term.iter().map(|atom| (atom.negated, test_meaning(&atom.test))).collect()).collect()
}

fn test_meaning(test: &TestIR<'_>) -> String {
    match test {
        TestIR::Field { key, patterns } => format!("Field {key:?} {:?}", unordered(patterns)),
        TestIR::Contains { key, texts } => format!("Contains {key:?} {:?}", unordered(texts)),
        TestIR::Class { key, mask, set, min, max, span } => {
            format!("Class {key:?} {mask} {:?} {min} {max} {span:?}", set.chars().collect::<BTreeSet<char>>())
        }
        other => format!("{other:?}"),
    }
}

fn written_keys<'c>(
    cond: &'c ChainCond,
    lowered: &ir::Bool<'_>,
    holds: bool,
    joint: Joint,
    written: &mut Vec<(&'c ChainCond, TermKey)>,
) {
    match (cond, lowered) {
        (ChainCond::Group(inner), _) => written_keys(inner, lowered, holds, joint, written),
        (ChainCond::Not(inner), ir::Bool::Not(negated)) => written_keys(inner, negated, !holds, joint, written),
        (ChainCond::And(parts), ir::Bool::And(items)) if Joint::All.under(holds) == joint => {
            parts.iter().zip(*items).for_each(|(part, item)| written_keys(part, item, holds, joint, written));
        }
        (ChainCond::Or(parts), ir::Bool::Or(items)) if Joint::Any.under(holds) == joint => {
            parts.iter().zip(*items).for_each(|(part, item)| written_keys(part, item, holds, joint, written));
        }
        _ => written.extend(term_key(lowered, holds).split(joint).into_iter().map(|key| (cond, key))),
    }
}

pub(super) struct SeenTerms {
    joint: Joint,
    keys: BTreeSet<TermKey>,
    joined_negations: Vec<BTreeSet<TermKey>>,
}

impl SeenTerms {
    pub(super) fn conjunction() -> SeenTerms {
        SeenTerms { joint: Joint::All, keys: BTreeSet::new(), joined_negations: Vec::new() }
    }

    fn disjunction() -> SeenTerms {
        SeenTerms { joint: Joint::Any, keys: BTreeSet::new(), joined_negations: Vec::new() }
    }

    pub(super) fn add(&mut self, cond: &ChainCond, lowered: &ir::Bool<'_>) -> Result<(), Fail> {
        let mut written = Vec::new();
        written_keys(cond, lowered, true, self.joint, &mut written);
        written.into_iter().try_for_each(|(part, key)| {
            self.insert(key).map_err(|message| Fail::at(first_atom_span(part), message))
        })
    }

    fn insert(&mut self, key: TermKey) -> Result<(), &'static str> {
        let negation = key.negated().split(self.joint);
        if !self.keys.insert(key) {
            return Err(REPEATED_CHECK_MESSAGE);
        }
        let decided = negation.is_subset(&self.keys)
            || self.joined_negations.iter().any(|negation| negation.is_subset(&self.keys));
        if negation.len() > 1 {
            self.joined_negations.push(negation);
        }
        if decided {
            return Err(self.joint.decided_message());
        }
        Ok(())
    }
}

pub(super) fn conjuncts<'s>(cond: &ChainCond, lowered: ir::Bool<'s>) -> Vec<ir::Bool<'s>> {
    match (cond, lowered) {
        (ChainCond::And(_), ir::Bool::And(items)) => items.to_vec(),
        (_, whole) => vec![whole],
    }
}

fn first_atom_span(cond: &ChainCond) -> Span {
    match cond {
        ChainCond::Or(parts) | ChainCond::And(parts) => first_atom_span(&parts[0]),
        ChainCond::Not(inner) | ChainCond::Group(inner) => first_atom_span(inner),
        ChainCond::Atom(CondAtom::Token(test)) => span_of(test.span),
        ChainCond::Atom(CondAtom::Compare(compare)) => span_of(compare.span),
        ChainCond::Atom(CondAtom::Call(call)) => span_of(call.span),
    }
}

fn listed_words(list: &Leaf<'_>) -> Result<Vec<(String, Span)>, Fail> {
    let words = lower_list(&list.text).map_err(|error| Fail::at((list.span.0 + error.start, error.len), error.message))?;
    let spans = split_outside_quotes(&list.text, "|").map(|written| {
        let member = written.trim();
        (list.span.0 + column(&list.text, member), member.len())
    });
    Ok(words.into_iter().zip(spans).collect())
}

pub(super) struct CondLowering<'a, 's> {
    pub(super) scope: &'a Scope,
    pub(super) names: &'a dyn Names<'s>,
    pub(super) context_facts: &'a [FactDef<'a>],
    pub(super) store: Store<'s>,
}

impl<'s> CondLowering<'_, 's> {
    pub(super) fn cond(&self, cond: &ChainCond) -> Result<ir::Bool<'s>, Fail> {
        match cond {
            ChainCond::Or(parts) => Ok(ir::Bool::Or(self.parts(parts, SeenTerms::disjunction())?)),
            ChainCond::And(parts) => Ok(ir::Bool::And(self.parts(parts, SeenTerms::conjunction())?)),
            ChainCond::Not(inner) => Ok(ir::Bool::Not(self.store.one(self.cond(inner)?))),
            ChainCond::Group(inner) => self.cond(inner),
            ChainCond::Atom(CondAtom::Token(test)) => self.token_test(test),
            ChainCond::Atom(CondAtom::Compare(compare)) => self.binder().bind_compare(compare),
            ChainCond::Atom(CondAtom::Call(call)) => self.binder().bind_call(call),
        }
    }

    fn binder(&self) -> AtomBinder<'_, 's> {
        AtomBinder { scope: self.scope, context_facts: self.context_facts, store: self.store }
    }

    fn parts(&self, parts: &[ChainCond], mut seen: SeenTerms) -> Result<&'s [ir::Bool<'s>], Fail> {
        let mut items = Vec::new();
        for part in parts {
            let item = self.cond(part)?;
            seen.add(part, &item)?;
            items.push(item);
        }
        Ok(self.store.slice(&items))
    }

    fn token_test(&self, test: &TokenTest) -> Result<ir::Bool<'s>, Fail> {
        let span = span_of(test.span);
        let subject = &test.subject;
        if test.quantifier.is_none() && subject.index.is_none() && subject.path == "head.effective_form" {
            let set = form_set_of(&self.token_cond(test)?).map_err(|reason| Fail::at(span, reason))?;
            return Ok(ir::Bool::HeadForm(set));
        }
        let on = self.token_subject(test, span)?;
        Ok(ir::Bool::Token(ir::TokenTest { on, cond: self.token_cond(test)? }))
    }

    fn token_subject(&self, test: &TokenTest, span: Span) -> Result<ir::Subject, Fail> {
        let subject = &test.subject;
        let bare = subject.index.is_none().then(|| self.scope.get(&subject.path)).flatten();
        if let Some(quantifier) = test.quantifier {
            let Some(Binding::Slice(offset)) = bare else {
                return Err(Fail::at(span, format!("`{}` is not a span name", shown(subject))));
            };
            return Ok(match quantifier {
                Quantifier::All => ir::Subject::All(offset),
                Quantifier::Any => ir::Subject::Any(offset),
            });
        }
        match subject_of(self.scope, subject) {
            Ok(on) => return Ok(on),
            Err(RelativeError::OffsetRange) => {
                return Err(Fail::at((span.0, shown(subject).len()), offset_range_message()));
            }
            Err(RelativeError::Unknown) => {}
        }
        let message = match (&subject.index, bare) {
            (Some(_), _) if subject.path == "token" => {
                format!("unknown relative position `{}` (token[cursor] token[cursor-N] token[cursor+N])", shown(subject))
            }
            (None, Some(Binding::Bool(_))) => "leftover word after the condition `:`".to_string(),
            _ => format!("unknown read or name `{}`", shown(subject)),
        };
        Err(Fail::at(span, message))
    }

    fn token_cond(&self, test: &TokenTest) -> Result<CondIR<'s>, Fail> {
        let terms = dnf_of_alts(&test.alts, self.names, self.store).map_err(|reject| {
            Fail::at(reject.span.map_or(span_of(test.span), source_span_of), reject.message)
        })?;
        let mut rows: Vec<&'s [AtomIR<'s>]> = Vec::new();
        for term in &terms {
            let mut atoms = Vec::new();
            for cond in term {
                let Some(check) = chain_test(&cond.kind, self.store) else {
                    let range = cond.range;
                    return Err(Fail::at((range.start, range.end - range.start), UNSUPPORTED_CHAIN_CHECK));
                };
                atoms.push(AtomIR { negated: cond.neg, test: check });
            }
            rows.push(self.store.slice(&atoms));
        }
        let cond = CondIR { terms: self.store.slice(&rows) };
        if cond_contradictory(&cond) {
            return Err(Fail::at(span_of(test.span), CONTRADICTORY_CONDITION));
        }
        Ok(cond)
    }
}

struct Leaf<'n> {
    text: Cow<'n, str>,
    span: Span,
    subject: Option<&'n Subject>,
}

impl<'n> Leaf<'n> {
    fn of_word(word: &'n Word) -> Self {
        Leaf { text: Cow::Borrowed(word.text.as_str()), span: word_span(word), subject: None }
    }

    fn of_arg(arg: &'n CallArg) -> Self {
        match arg {
            CallArg::Subject { subject, span } => Self::of_subject(subject, *span),
            CallArg::Word(word) => Self::of_word(word),
        }
    }

    fn of_subject(subject: &'n Subject, span: ColumnSpan) -> Self {
        Leaf { text: shown(subject), span: span_of(span), subject: Some(subject) }
    }

    fn of_operand(operand: &'n Operand) -> Self {
        Self::of_subject(&operand.subject, operand.span)
    }

    fn of_sign(operand: &Operand) -> Self {
        let text = if operand.negated { "-" } else { "+" };
        Leaf { text: Cow::Borrowed(text), span: span_of(operand.span), subject: None }
    }
}

struct Tail<'n> {
    whole: Span,
    leaves: Vec<Leaf<'n>>,
}

impl<'n> Tail<'n> {
    fn of_call(call: &'n PredicateCall) -> Self {
        Tail { whole: span_of(call.span), leaves: call.args.iter().map(Leaf::of_arg).collect() }
    }

    fn of_compare(compare: &'n Comparison) -> Self {
        let whole = span_of(compare.span);
        if let Some(extra) = compare.lhs.0.get(1) {
            return Tail { whole, leaves: vec![Leaf::of_sign(extra)] };
        }
        let op = Leaf {
            text: Cow::Borrowed(compare_cmp(compare.op).name()),
            span: span_of(compare.op_span),
            subject: None,
        };
        let mut leaves = vec![op];
        match &compare.rhs {
            CompareRhs::Word(word) => leaves.push(Leaf::of_word(word)),
            CompareRhs::Operands(operands) => {
                leaves.extend(operands.0.first().map(Leaf::of_operand));
                leaves.extend(operands.0.get(1).map(Leaf::of_sign));
            }
        }
        Tail { whole, leaves }
    }

    fn leaf(&self, at: usize, what: &str) -> Result<&Leaf<'n>, Fail> {
        self.leaves.get(at).ok_or_else(|| Fail::at(self.whole, format!("{what} is missing")))
    }

    fn finish(&self, used: usize) -> Result<(), Fail> {
        match self.leaves.get(used) {
            None => Ok(()),
            Some(rest) => Err(Fail::at(rest.span, format!("leftover word after the condition `{}`", rest.text))),
        }
    }

    fn missing_colon(&self, at: usize) -> Fail {
        let next = self.leaves.get(at);
        Fail::at(
            next.map_or(self.whole, |leaf| leaf.span),
            format!("`:` expected (found: {})", next.map_or("end of line", |leaf| &*leaf.text)),
        )
    }
}

struct Head<'n> {
    text: Cow<'n, str>,
    subject: Option<&'n Subject>,
    span: Span,
}

impl<'n> Head<'n> {
    fn of_operand(operand: &'n Operand) -> Self {
        Head { text: shown(&operand.subject), subject: Some(&operand.subject), span: span_of(operand.span) }
    }

    fn of_call(call: &'n PredicateCall) -> Self {
        Head { text: Cow::Borrowed(call.name.as_str()), subject: None, span: call_name_span(call) }
    }
}

fn call_name_span(call: &PredicateCall) -> Span {
    (call.span.column, call.name.len())
}

type Consumed<'s> = (ir::Bool<'s>, usize);

fn cmp_at(tail: &Tail<'_>, at: usize) -> Result<ir::Cmp, Fail> {
    let leaf = tail.leaf(at, "comparison operator")?;
    ir::Cmp::from_name(&leaf.text)
        .ok_or_else(|| Fail::at(leaf.span, format!("unknown comparison operator `{}`{CMP_NAMES_HINT}", leaf.text)))
}

fn int_at(tail: &Tail<'_>, at: usize) -> Result<usize, Fail> {
    let leaf = tail.leaf(at, "integer")?;
    let value = leaf
        .text
        .parse::<usize>()
        .map_err(|_| Fail::at(leaf.span, format!("not an integer: {}", leaf.text)))?;
    bounded_count(value, &leaf.text).map_err(|message| Fail::at(leaf.span, message))
}

fn eq_ne<'t, 'n>(tail: &'t Tail<'n>, allowed: &[&str]) -> Result<(bool, &'t Leaf<'n>), Fail> {
    let op = tail.leaf(0, "`==` or `!=`")?;
    if op.text != "==" && op.text != "!=" {
        return Err(Fail::at(op.span, format!("`==` or `!=` expected (found: {})", op.text)));
    }
    let value = tail.leaf(1, "value")?;
    if !allowed.is_empty() && !allowed.contains(&&*value.text) {
        return Err(Fail::at(value.span, format!("unknown value `{}` ({})", value.text, allowed.join("·"))));
    }
    Ok((op.text == "==", value))
}

fn named_arg<T>(
    tail: &Tail<'_>,
    at: usize,
    label: &str,
    names: fn() -> Vec<&'static str>,
    from_name: fn(&str) -> Option<T>,
) -> Result<T, Fail> {
    let leaf = tail.leaf(at, label)?;
    from_name(&leaf.text)
        .ok_or_else(|| Fail::at(leaf.span, format!("unknown {label} `{}` ({})", leaf.text, names().join("·"))))
}

fn koto_kind(tail: &Tail<'_>, at: usize) -> Result<ir::KotoKind, Fail> {
    named_arg(tail, at, "koto kind", ir::KotoKind::names, ir::KotoKind::from_name)
}

struct AtomBinder<'a, 's> {
    scope: &'a Scope,
    context_facts: &'a [FactDef<'a>],
    store: Store<'s>,
}

impl<'s> AtomBinder<'_, 's> {
    fn bind_compare(&self, compare: &Comparison) -> Result<ir::Bool<'s>, Fail> {
        let Some(first) = compare.lhs.0.first() else {
            return Err(Fail::at(span_of(compare.span), "condition is missing"));
        };
        let head = Head::of_operand(first);
        if term_of(self.scope, &head.text).is_some() {
            return self.compare_arithmetic(compare);
        }
        self.bind_head(&head, &Tail::of_compare(compare))
    }

    fn bind_call(&self, call: &PredicateCall) -> Result<ir::Bool<'s>, Fail> {
        if term_of(self.scope, &call.name).is_some() {
            return self.call_arithmetic(call);
        }
        self.bind_head(&Head::of_call(call), &Tail::of_call(call))
    }

    fn bind_head(&self, head: &Head<'_>, tail: &Tail<'_>) -> Result<ir::Bool<'s>, Fail> {
        let (bound, used) = self.head_atom(head, tail)?;
        tail.finish(used)?;
        Ok(bound)
    }

    fn head_atom(&self, head: &Head<'_>, tail: &Tail<'_>) -> Result<Consumed<'s>, Fail> {
        if let Some(flag) = ir::Flag::from_name(&head.text) {
            return Ok((ir::Bool::Flag(flag), 0));
        }
        if named_subject(&head.text).is_some() {
            return Err(tail.missing_colon(0));
        }
        self.keyword_atom(head, tail)
    }

    fn term_leaf(&self, text: &str, span: Span) -> Result<ir::Term, Fail> {
        let term = term_of(self.scope, text)
            .ok_or_else(|| Fail::at(span, format!("arithmetic term expected (found: {text})")))?;
        if let ir::Term::Int(value) = term {
            bounded_count(value, text).map_err(|message| Fail::at(span, message))?;
        }
        Ok(term)
    }

    fn operand_term(&self, operand: &Operand) -> Result<ir::Term, Fail> {
        self.term_leaf(&shown(&operand.subject), span_of(operand.span))
    }

    fn operand_sum<'n>(&self, operands: &'n [Operand]) -> Result<(Vec<ir::Term>, Option<&'n Operand>), Fail> {
        let mut terms = Vec::new();
        for (at, operand) in operands.iter().enumerate() {
            if at > 0 && operand.negated {
                return Ok((terms, Some(operand)));
            }
            terms.push(self.operand_term(operand)?);
        }
        Ok((terms, None))
    }

    fn compare_arithmetic(&self, compare: &Comparison) -> Result<ir::Bool<'s>, Fail> {
        let (left, subtracted) = self.operand_sum(&compare.lhs.0)?;
        if let Some(minus) = subtracted {
            let message = format!("unknown comparison operator `-`{CMP_NAMES_HINT}");
            return Err(Fail::at(span_of(minus.span), message));
        }
        let right = match &compare.rhs {
            CompareRhs::Word(word) => vec![self.term_leaf(&word.text, word_span(word))?],
            CompareRhs::Operands(operands) => {
                let (terms, subtracted) = self.operand_sum(&operands.0)?;
                if let Some(minus) = subtracted {
                    return Err(Fail::at(span_of(minus.span), "leftover word after the condition `-`"));
                }
                terms
            }
        };
        let cmp = compare_cmp(compare.op);
        Ok(self.compared(&left, cmp, &right))
    }

    fn compared(&self, left: &[ir::Term], cmp: ir::Cmp, right: &[ir::Term]) -> ir::Bool<'s> {
        ir::Bool::Compare(ir::Compare { left: self.store.slice(left), cmp, right: self.store.slice(right) })
    }

    fn term_at(&self, tail: &Tail<'_>, at: usize) -> Result<ir::Term, Fail> {
        match tail.leaves.get(at) {
            Some(leaf) => self.term_leaf(&leaf.text, leaf.span),
            None => Err(Fail::at(tail.whole, "arithmetic term expected (found: end of line)")),
        }
    }

    fn sum_from(
        &self,
        mut terms: Vec<ir::Term>,
        tail: &Tail<'_>,
        mut at: usize,
    ) -> Result<(Vec<ir::Term>, usize), Fail> {
        while tail.leaves.get(at).is_some_and(|leaf| leaf.text == "+") {
            terms.push(self.term_at(tail, at + 1)?);
            at += 2;
        }
        Ok((terms, at))
    }

    fn call_arithmetic(&self, call: &PredicateCall) -> Result<ir::Bool<'s>, Fail> {
        let tail = Tail::of_call(call);
        let first = self.term_leaf(&call.name, call_name_span(call))?;
        let (left, at) = self.sum_from(vec![first], &tail, 0)?;
        let cmp = cmp_at(&tail, at)?;
        let (right, used) = self.sum_from(vec![self.term_at(&tail, at + 1)?], &tail, at + 2)?;
        tail.finish(used)?;
        Ok(self.compared(&left, cmp, &right))
    }

    fn slice_offset(&self, tail: &Tail<'_>, at: usize) -> Result<usize, Fail> {
        let leaf = tail.leaf(at, "span name")?;
        match self.scope.get(&leaf.text) {
            Some(Binding::Slice(offset)) => Ok(offset),
            _ => Err(Fail::at(leaf.span, format!("`{}` is not a span name", leaf.text))),
        }
    }

    fn modal_query(&self, tail: &Tail<'_>) -> Result<ir::ModalQuery, Fail> {
        let kind = named_arg(tail, 0, "modal kind", ir::ModalKind::names, ir::ModalKind::from_name)?;
        let slice = self.slice_offset(tail, 1)?;
        Ok(ir::ModalQuery { kind, slice })
    }

    fn token_subject_at(&self, tail: &Tail<'_>, at: usize) -> Result<ir::Subject, Fail> {
        let leaf = tail.leaf(at, "target token")?;
        let found = match leaf.subject {
            Some(subject) => subject_of(self.scope, subject),
            None => named_position(self.scope, &leaf.text),
        };
        found.map_err(|error| {
            Fail::at(leaf.span, error.message(format!("unknown target token `{}`", leaf.text)))
        })
    }

    fn token_is(&self, tail: &Tail<'_>) -> Result<Consumed<'s>, Fail> {
        let name = tail.leaf(0, "token predicate name")?;
        let Some(pred) = ir::TokenPred::from_name(&name.text) else {
            let known = ir::TokenPred::names().join("·");
            return Err(Fail::at(name.span, format!("unknown token predicate `{}` ({known})", name.text)));
        };
        Ok((ir::Bool::TokenIs(self.token_subject_at(tail, 1)?, pred), 2))
    }

    fn lemma_is(&self, tail: &Tail<'_>) -> Result<Consumed<'s>, Fail> {
        let subject = self.token_subject_at(tail, 0)?;
        let list = tail.leaf(1, "base form list")?;
        let names = listed_words(list)?;
        let unnormalized = |(name, at): &(String, Span)| Some((unnormalized_headword_detail(name)?, *at));
        if let Some((detail, at)) = names.iter().find_map(unnormalized) {
            return Err(Fail::at(at, unnormalized_error(&detail)));
        }
        let stored: Vec<&'s str> = names.iter().map(|(name, _)| self.store.text(name)).collect();
        Ok((ir::Bool::LemmaIs(subject, self.store.slice(&stored)), 2))
    }

    fn aux_op(&self, tail: &Tail<'_>) -> Result<Consumed<'s>, Fail> {
        let list = tail.leaf(0, "te_aux kind")?;
        let names = listed_words(list)?;
        if let Some((unknown, at)) = names.iter().find(|(name, _)| !ir::TE_AUX_OPS.contains(&name.as_str())) {
            let known = ir::TE_AUX_OPS.join("·");
            return Err(Fail::at(*at, format!("unknown te_aux kind `{unknown}` ({known})")));
        }
        let stored: Vec<&'s str> = names.iter().map(|(name, _)| self.store.text(name)).collect();
        Ok((ir::Bool::AuxOp(self.store.slice(&stored)), 1))
    }

    fn stem_field(&self, source: ir::StemRef, field: &str, tail: &Tail<'_>) -> Result<Consumed<'s>, Fail> {
        if field == "text" {
            let (eq, value) = eq_ne(tail, &[])?;
            let read = decoded(&value.text, value.span)?;
            let text = ir::Bool::StemText(source, self.store.text(&read));
            return Ok((signed(eq, text, self.store), 2));
        }
        let wrap = |kind| ir::Bool::StemKind(source, kind);
        self.named_test(tail, ir::PredKind::names(), ir::PredKind::from_name, wrap)
    }

    fn named_test<T>(
        &self,
        tail: &Tail<'_>,
        names: Vec<&'static str>,
        from_name: fn(&str) -> Option<T>,
        wrap: impl FnOnce(T) -> ir::Bool<'s>,
    ) -> Result<Consumed<'s>, Fail> {
        let (eq, value) = eq_ne(tail, &names)?;
        Ok((signed(eq, wrap(from_name(&value.text).expect("checked")), self.store), 2))
    }

    fn context_fact(&self, side: ir::FactSide, name: &str, at: Span) -> Result<ir::Bool<'s>, Fail> {
        let Some(index) = self.context_facts.iter().position(|fact| fact.name == name) else {
            return Err(Fail::at(at, format!("unknown context fact `{name}`")));
        };
        let fact = &self.context_facts[index];
        if fact.ty != FactTy::Bool {
            return Err(Fail::at(at, format!("context fact `{name}` is not a bool fact")));
        }
        Ok(ir::Bool::ContextFact(side, FactId::try_from(index).expect("the number of context facts fits in u16")))
    }

    fn keyword_atom(&self, head: &Head<'_>, tail: &Tail<'_>) -> Result<Consumed<'s>, Fail> {
        let word: &str = &head.text;
        match word {
            "stem.text" | "stem.kind" => self.stem_field(ir::StemRef::Current, &word["stem.".len()..], tail),
            "polarity" => self.named_test(tail, ir::Polarity::names(), ir::Polarity::from_name, ir::Bool::Polarity),
            "tense" => self.named_test(tail, ir::Tense::names(), ir::Tense::from_name, ir::Bool::Tense),
            "source_tense" => {
                self.named_test(tail, ir::Tense::names(), ir::Tense::from_name, ir::Bool::SourceTense)
            }
            "reading_tense" => {
                self.named_test(tail, ir::Tense::names(), ir::Tense::from_name, ir::Bool::ReadingTense)
            }
            "last" => self.named_test(tail, ir::Tag::names(), ir::Tag::from_name, ir::Bool::Last),
            "stem.aux" => self.named_test(tail, ir::Aux::names(), ir::Aux::from_name, ir::Bool::StemAux),
            "construction.at" | "construction.ending_at" => {
                let op = named_arg(tail, 0, "construction kind", ir::ConstructionOp::names, ir::ConstructionOp::from_name)?;
                let bound = if word == "construction.at" {
                    ir::Bool::ConstructionAt(op)
                } else {
                    ir::Bool::ConstructionEndingAt(op)
                };
                Ok((bound, 1))
            }
            "koto.at" => {
                let kind = koto_kind(tail, 0)?;
                Ok((ir::Bool::KotoAt(kind, int_at(tail, 1)?), 2))
            }
            "koto.kind_at" => {
                let kind = koto_kind(tail, 0)?;
                Ok((ir::Bool::KotoKindAt(kind, int_at(tail, 1)?), 2))
            }
            "lemma_is" => self.lemma_is(tail),
            "next.verb_class" => {
                let class = named_arg(tail, 0, "semantic class", ir::SemanticClass::names, ir::SemanticClass::from_name)?;
                Ok((ir::Bool::NextVerbClass(class), 1))
            }
            "head.effective_form" => {
                let (eq, value) = eq_ne(tail, &[])?;
                let set = FormSet::exact(&value.text);
                if set.is_empty() {
                    return Err(Fail::at(value.span, unknown_form_message(&value.text)));
                }
                Ok((signed(eq, ir::Bool::HeadForm(set), self.store), 2))
            }
            "content.length" => {
                let cmp = cmp_at(tail, 0)?;
                let length = ir::Length { of: ir::Measured::Content, cmp, n: int_at(tail, 1)? };
                Ok((ir::Bool::Length(length), 2))
            }
            "all" | "any" => {
                self.slice_offset(tail, 0)?;
                Err(tail.missing_colon(1))
            }
            "stem.source_lemma" => {
                let (eq, value) = eq_ne(tail, &[])?;
                let read = decoded(&value.text, value.span)?;
                let lemma = ir::Bool::StemSourceLemma(self.store.text(&read));
                Ok((signed(eq, lemma, self.store), 2))
            }
            "modal_span" => Ok((ir::Bool::ModalSpanFound(self.modal_query(tail)?), 2)),
            "tok_is" => self.token_is(tail),
            "aux_op" => self.aux_op(tail),
            _ => self.bound_atom(head, tail),
        }
    }

    fn bound_atom(&self, head: &Head<'_>, tail: &Tail<'_>) -> Result<Consumed<'s>, Fail> {
        let word: &str = &head.text;
        for side in [ir::FactSide::Prev, ir::FactSide::Next] {
            if let Some(name) = word.strip_prefix(side.prefix()) {
                return Ok((self.context_fact(side, name, head.span)?, 0));
            }
        }
        if let Some(name) = word.strip_suffix(".length")
            && let Some(Binding::Slice(offset)) = self.scope.get(name)
        {
            let cmp = cmp_at(tail, 0)?;
            let length = ir::Length { of: ir::Measured::Slice(offset), cmp, n: int_at(tail, 1)? };
            return Ok((ir::Bool::Length(length), 2));
        }
        if let Some(subject) = head.subject
            && subject.path == "token"
            && let Some(index) = &subject.index
        {
            return Err(match relative_subject(self.scope, &index_terms(index)) {
                Ok(_) => tail.missing_colon(0),
                Err(error) => Fail::at(
                    head.span,
                    error.message(format!(
                        "unknown relative position `{word}` (token[cursor] token[cursor-N] token[cursor+N])"
                    )),
                ),
            });
        }
        if let Some((name, field)) = word.split_once('.')
            && let Some(Binding::Stem(slot)) = self.scope.get(name)
            && matches!(field, "kind" | "text")
        {
            return self.stem_field(ir::StemRef::Local(slot), field, tail);
        }
        if let Some(name) = word.strip_suffix(".polite")
            && let Some(Binding::Span(slot)) = self.scope.get(name)
        {
            return Ok((ir::Bool::SpanPolite(slot), 0));
        }
        match self.scope.get(word) {
            Some(Binding::Token(_)) => Err(tail.missing_colon(0)),
            Some(Binding::Bool(slot)) => Ok((ir::Bool::Local(slot), 0)),
            _ => Err(Fail::at(head.span, format!("unknown read or name `{word}`"))),
        }
    }
}
