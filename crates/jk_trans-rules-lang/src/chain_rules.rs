use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use jk_trans_rules_ir::chain_ir as ir;
use jk_trans_rules_ir::chain_ops::Decl;
use jk_trans_rules_ir::fact_ir::FactDef;
use jk_trans_rules_ir::generate_schema::{EnumValue, SchemaEnum};
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::table_ir::TableIR;
use jk_trans_rules_ir::value_text::written_value;

use crate::chain_emit;
use crate::chain_ops_decl::declare_ops;
use crate::cond_parse;
use crate::syntax::column;
use crate::syntax::{SyntaxError, SyntaxErrors};
use crate::unified::chain_hir::{
    ApplyCall, ArmForm, CaseStmt, ChainCond, ChainPattern, ChainSpan, ChainStmt, DoneCall, IfStmt, SliceScope,
    StageStmt, WhenStmt,
};
use crate::unified::chain_stmt_hir::{
    HookExpr, LayerExpr, LayerFlag, LayerKind, LetStmt, LetValue, OpsStmt, OutcomeKind, OutcomeWord,
    SelectExpr, StemExpr, UnaryStemOp, Word,
};
use crate::unified::{ChainBlock, lower_chain_source};

mod cond;
mod outcome;
mod tail_rows;

use cond::{CondLowering, SeenTerms, conjuncts};
use outcome::{lower_apply, lower_done};

fn check_schema_name<T: SchemaEnum>(name: &str, all: &[T], what: &str, at: Span) -> Result<T, Fail> {
    all.iter().copied().find(|value| value.name() == name).ok_or_else(|| {
        let known: Vec<&str> = all.iter().map(|value| value.name()).collect();
        Fail::at(at, format!("unknown {what} `{name}` ({})", known.join(" ")))
    })
}

struct Fail {
    message: String,
    span: Option<Span>,
}

impl Fail {
    fn at(span: Span, message: impl Into<String>) -> Self {
        Fail { message: message.into(), span: Some(span) }
    }
}

impl From<String> for Fail {
    fn from(message: String) -> Self {
        Fail { message, span: None }
    }
}

impl From<&str> for Fail {
    fn from(message: &str) -> Self {
        Fail { message: message.to_owned(), span: None }
    }
}

trait Spot<T> {
    fn spot(self, span: Span) -> Result<T, Fail>;
}

impl<T> Spot<T> for Result<T, String> {
    fn spot(self, span: Span) -> Result<T, Fail> {
        self.map_err(|message| Fail::at(span, message))
    }
}

pub struct OrderRow<'a> {
    pub id: &'a str,
    pub class: &'a str,
    pub line: usize,
    pub column: usize,
}

const MATCHER_PREFIX: &str = "match_";

fn matcher_name(id: &str) -> String {
    format!("{MATCHER_PREFIX}{id}")
}

pub fn parse_order<'a>(path: &str, text: &'a str) -> Result<Vec<OrderRow<'a>>, SyntaxError> {
    let mut ids: HashMap<&str, usize> = HashMap::new();
    let mut rows = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let columns: Vec<&str> = trimmed.split_whitespace().collect();
        let at = |word: &str, message: String| SyntaxError::new(path, number, (column(line, word), word.len()), message);
        let [id, class] = columns[..] else {
            let count = columns.len();
            return Err(at(trimmed, format!("there are {count} columns (there must be two, group ID and class): {trimmed}")));
        };
        if !is_word(id) {
            return Err(at(id, format!("group ID `{id}` has characters outside [a-z0-9_]")));
        }
        if !matches!(class, "L" | "H" | "C") {
            return Err(at(class, format!("class `{class}` must be one of L, H, C")));
        }
        if let Some(first) = ids.insert(id, number) {
            return Err(at(id, format!("group ID `{id}` duplicates line {first}")));
        }
        rows.push(OrderRow { id, class, line: number, column: column(line, id) });
    }
    if rows.is_empty() {
        return Err(SyntaxError::file_wide(path, "there is no matcher row"));
    }
    Ok(rows)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Stem,
    Bool,
    Compound,
    Span,
    Infl,
}

const KIND_COUNT: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Binding {
    Token(usize),
    Slice(usize),
    Stem(usize),
    Bool(usize),
    Compound(usize),
    Span(usize),
    Infl(usize),
}

impl Binding {
    fn declared(kind: Kind, slot: usize) -> Binding {
        match kind {
            Kind::Stem => Binding::Stem(slot),
            Kind::Bool => Binding::Bool(slot),
            Kind::Compound => Binding::Compound(slot),
            Kind::Span => Binding::Span(slot),
            Kind::Infl => Binding::Infl(slot),
        }
    }
}

#[derive(Clone, Default)]
struct Scope {
    names: HashMap<String, Binding>,
    slots: [usize; KIND_COUNT],
}

impl Scope {
    fn get(&self, name: &str) -> Option<Binding> {
        self.names.get(name).copied()
    }

    fn bind(&mut self, name: &str, binding: Binding) -> bool {
        self.names.insert(name.to_owned(), binding).is_none()
    }

    fn declare(&mut self, name: &str, kind: Kind) -> Option<usize> {
        let counter = &mut self.slots[kind as usize];
        let slot = *counter;
        *counter += 1;
        self.bind(name, Binding::declared(kind, slot)).then_some(slot)
    }
}

impl ir::LetScope for Scope {
    fn bool_slot(&self, name: &str) -> Option<ir::BoolSlot> {
        match self.get(name) {
            Some(Binding::Bool(slot)) => Some(ir::BoolSlot(slot)),
            _ => None,
        }
    }

    fn span_slot(&self, name: &str) -> Option<ir::SpanSlot> {
        match self.get(name) {
            Some(Binding::Span(slot)) => Some(ir::SpanSlot(slot)),
            _ => None,
        }
    }

    fn stem_ref(&self, name: &str) -> Option<ir::StemRef> {
        match self.get(name) {
            Some(Binding::Stem(slot)) => Some(ir::StemRef::Local(slot)),
            _ => None,
        }
    }
}

fn join_of(name: &str, scope: &Scope) -> Option<ir::Join> {
    match name {
        "A" => Some(ir::Join::A),
        "Go" => Some(ir::Join::Go),
        "Eu" => Some(ir::Join::Eu),
        "Text" => Some(ir::Join::Text),
        "AdnominalNonPast" => Some(ir::Join::AdnominalNonPast),
        _ => {
            let (make, flag): (fn(usize) -> ir::Join, &str) = match name.split_once(':')? {
                ("Quote", flag) => (ir::Join::Quote, flag),
                ("Adnominal", flag) => (ir::Join::Adnominal, flag),
                _ => return None,
            };
            match scope.get(flag) {
                Some(Binding::Bool(slot)) => Some(make(slot)),
                _ => None,
            }
        }
    }
}

fn collect_label_sites(stmts: &[ChainStmt], sites: &mut Vec<(usize, String)>) {
    for stmt in stmts {
        match stmt {
            ChainStmt::Done(call) => {
                let labels = call.rule.iter().map(|rule| rule.text.clone()).chain(outcome::trace_label(call));
                sites.extend(labels.map(|label| (call.span.line, label)));
            }
            ChainStmt::Apply(call) => sites.push((call.span.line, call.label.text.clone())),
            ChainStmt::If(branch) => {
                collect_label_sites(&branch.then_body, sites);
                if let Some(otherwise) = &branch.otherwise {
                    collect_label_sites(&otherwise.body, sites);
                }
            }
            ChainStmt::Case(case) => collect_form_sites(&case.form, sites),
            ChainStmt::Stage(stage) => collect_form_sites(&stage.form, sites),
            ChainStmt::SharedStages(shared) => {
                collect_label_sites(&shared.prelude, sites);
                shared.stages.iter().for_each(|stage| collect_form_sites(&stage.form, sites));
            }
            ChainStmt::Bind(_) | ChainStmt::When(_) | ChainStmt::Let(_) | ChainStmt::Ops(_) | ChainStmt::Outcome(_) => {}
        }
    }
}

fn collect_form_sites(form: &ArmForm, sites: &mut Vec<(usize, String)>) {
    match form {
        ArmForm::Block(body) => collect_label_sites(&body.body, sites),
        ArmForm::Inline(inline) => collect_label_sites(std::slice::from_ref(&inline.result), sites),
    }
}

pub fn label_sites(path: &str, text: &str) -> Result<Vec<(usize, String)>, SyntaxErrors> {
    let blocks = lower_chain_source(path, text)?;
    let mut sites = Vec::new();
    for block in &blocks {
        sites.push((block.line, block.id.clone()));
        collect_label_sites(&block.body, &mut sites);
    }
    Ok(sites)
}

pub fn is_word(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_const_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

type Span = (usize, usize);

const MAX_TOKEN_OFFSET: usize = u8::MAX as usize;

fn bounded_count(count: usize, word: &str) -> Result<usize, String> {
    if count > MAX_TOKEN_OFFSET {
        return Err(format!("the number of `{word}` must be from 0 to {MAX_TOKEN_OFFSET}"));
    }
    Ok(count)
}

fn lower_cond<'s>(
    cond: &ChainCond,
    scope: &Scope,
    names: &dyn cond_parse::Names<'s>,
    context_facts: &[FactDef<'_>],
    store: Store<'s>,
) -> Result<ir::Bool<'s>, Fail> {
    CondLowering { scope, names, context_facts, store }.cond(cond)
}

fn parse_pattern(pattern: &ChainPattern, scope: &mut Scope, from: usize) -> Result<ir::Pattern, Fail> {
    let mut has_rest = false;
    for (index, item) in pattern.items.iter().enumerate() {
        let span = (item.span.column, item.span.len);
        if item.rest && index + 1 != pattern.items.len() {
            return Err(Fail::at(span, format!("`{}..` can come only at the very end of a pattern", item.name)));
        }
        has_rest = item.rest;
        if from + index > MAX_TOKEN_OFFSET {
            return Err(Fail::at(span, format!("a pattern position must be from 0 to {MAX_TOKEN_OFFSET}")));
        }
        let name = item.name.as_str();
        if name == "_" {
            continue;
        }
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') || name == "stem" {
            return Err(Fail::at(span, format!("pattern name `{name}` is not a [a-z0-9_] word or is a reserved word")));
        }
        let binding = if item.rest { Binding::Slice(from + index) } else { Binding::Token(from + index) };
        if !scope.bind(name, binding) {
            return Err(Fail::at(span, format!("name `{name}` is already used")));
        }
    }
    Ok(ir::Pattern { from, items: pattern.items.len() - usize::from(has_rest), rest: has_rest })
}

fn stem_ref(name: &str, scope: &Scope) -> Result<ir::StemRef, String> {
    if name == "stem" {
        return Ok(ir::StemRef::Current);
    }
    if let Some(Binding::Stem(slot)) = scope.get(name) {
        return Ok(ir::StemRef::Local(slot));
    }
    Err(format!("no stem name `{name}` (`stem` or an earlier let)"))
}

type Bound<'s> = (ir::Let<'s>, Kind);

fn fixed<const N: usize>(args: &[Word]) -> [&Word; N] {
    let words: Vec<&Word> = args.iter().collect();
    words.try_into().expect("the grammar fixes the number of let arguments")
}

fn decoded(text: &str, (column, _): Span) -> Result<Cow<'_, str>, Fail> {
    written_value(text).map(|read| read.text).map_err(|error| {
        Fail::at((column + error.range.start, error.range.len()), error.fault.message())
    })
}

fn word_span(word: &Word) -> Span {
    (word.span.column, word.span.len)
}

struct LetSite<'a, 's> {
    end: usize,
    scope: &'a Scope,
    names: &'a dyn cond_parse::Names<'s>,
    context_facts: &'a [FactDef<'a>],
    tables: &'a [TableIR<'a>],
    group: &'a str,
    statement: Span,
    store: Store<'s>,
}

fn parse_let<'s>(
    group: &str,
    stmt: &LetStmt,
    scope: &mut Scope,
    names: &dyn cond_parse::Names<'s>,
    context_facts: &[FactDef<'_>],
    tables: &[TableIR<'_>],
    store: Store<'s>,
) -> Result<ir::Let<'s>, Fail> {
    let end = stmt.span.column + stmt.span.len;
    let statement = (stmt.span.column, stmt.span.len);
    let site = LetSite { end, scope, names, context_facts, tables, group, statement, store };
    let (parsed, kind) = site.binding(&stmt.value)?;
    let name = &stmt.name;
    if !is_word(&name.text) || name.text == "stem" || scope.declare(&name.text, kind).is_none() {
        let message = format!("name `{}` is not a [a-z0-9_] word, is a reserved word or is already used", name.text);
        return Err(Fail::at(word_span(name), message));
    }
    Ok(parsed)
}

impl<'s> LetSite<'_, 's> {
    fn binding(&self, value: &LetValue) -> Result<Bound<'s>, Fail> {
        match value {
            LetValue::CompoundTail => Ok((ir::Let::CompoundTail, Kind::Compound)),
            LetValue::Stem(stem) => Ok((ir::Let::Stem(self.stem_op(stem)?), Kind::Stem)),
            LetValue::Hook(hook) => self.hook(hook),
            LetValue::Cond(cond) => self.boolean(cond),
            LetValue::Select(select) => self.select(select),
        }
    }

    fn cond(&self, cond: &ChainCond) -> Result<ir::Bool<'s>, Fail> {
        lower_cond(cond, self.scope, self.names, self.context_facts, self.store)
    }

    fn boolean(&self, cond: &ChainCond) -> Result<Bound<'s>, Fail> {
        Ok((ir::Let::Bool(self.cond(cond)?), Kind::Bool))
    }

    fn select(&self, select: &SelectExpr) -> Result<Bound<'s>, Fail> {
        let when = self.cond(&select.cond)?;
        let then = self.store.one(self.stem_op(&select.then)?);
        let otherwise = self.store.one(self.stem_op(&select.otherwise)?);
        Ok((ir::Let::Stem(ir::StemOp::Select { when, then, otherwise }), Kind::Stem))
    }

    fn stem(&self, name: &Word) -> Result<ir::StemRef, Fail> {
        stem_ref(&name.text, self.scope).spot(word_span(name))
    }

    fn check_join(&self, join: &Word) -> Result<ir::Join, Fail> {
        join_of(&join.text, self.scope).ok_or_else(|| {
            let known = ir::JOIN_NAMES.join(" ");
            let message = format!("unknown Join `{}` ({known} | Quote:<bool name>)", join.text);
            Fail::at(word_span(join), message)
        })
    }

    fn check_kind(&self, kind: &Word) -> Result<ir::PredKind, Fail> {
        ir::PredKind::from_name(&kind.text).ok_or_else(|| {
            let known = ir::PredKind::names().join(" ");
            Fail::at(word_span(kind), format!("unknown PredKind `{}` ({known})", kind.text))
        })
    }

    fn check_schema<T: SchemaEnum>(&self, word: &Word, all: &[T], what: &str) -> Result<T, Fail> {
        check_schema_name(&word.text, all, what, word_span(word))
    }

    fn tail_row<F: ir::Family>(&self, category: EnumValue, form: EnumValue) -> Result<ir::FamilyRow<F>, Fail> {
        tail_rows::resolve::<F>(self.tables, category, form)
            .map_err(|message| Fail::at(self.statement, format!("group {}: {message}", self.group)))
    }

    fn decoded_word(&self, word: &Word) -> Result<&'s str, Fail> {
        Ok(self.store.text(&decoded(&word.text, word_span(word))?))
    }

    fn stem_op(&self, stem: &StemExpr) -> Result<ir::StemOp<'s>, Fail> {
        Ok(match stem {
            StemExpr::Unary { op, base } => {
                let base = self.stem(base)?;
                match op {
                    UnaryStemOp::Negate => ir::StemOp::Negate(base),
                    UnaryStemOp::Potential => ir::StemOp::Potential(base),
                    UnaryStemOp::Past => ir::StemOp::Past(base),
                    UnaryStemOp::Same => ir::StemOp::Same(base),
                }
            }
            StemExpr::Baked => ir::StemOp::Baked,
            StemExpr::Prefix { base, text } => {
                ir::StemOp::Prefix { base: self.stem(base)?, text: self.decoded_word(text)? }
            }
            StemExpr::Literal { regular, text, kind } => ir::StemOp::Literal {
                text: self.decoded_word(text)?,
                kind: self.check_kind(kind)?,
                regular: *regular,
            },
            StemExpr::Call { function, base } => {
                let function_name = match ir::StemFn::from_name(&function.text, self.scope) {
                    Ok(Some(function_name)) => function_name,
                    Ok(None) => {
                        let known = ir::StemFn::names().join("·");
                        let message = format!("unknown stem function `{}` ({known})", function.text);
                        return Err(Fail::at(word_span(function), message));
                    }
                    Err(missing) => return Err(missing_let(function, missing)),
                };
                ir::StemOp::Call(function_name, self.stem(base)?)
            }
            StemExpr::Layer(layer) => self.layer(layer)?,
        })
    }

    fn check_flags_distinct(&self, layer: &LayerExpr) -> Result<(), Fail> {
        for (at, flag) in layer.flags.iter().enumerate().rev() {
            if layer.flags[at + 1..].contains(flag) {
                let column = layer.base.span.column;
                let message = format!("layer flag `{}` appears twice", flag.word());
                return Err(Fail::at((column, self.end - column), message));
            }
        }
        Ok(())
    }

    fn layer(&self, layer: &LayerExpr) -> Result<ir::StemOp<'s>, Fail> {
        self.check_flags_distinct(layer)?;
        let spec = self.layer_spec(layer)?;
        let base = self.stem(&layer.base)?;
        let has = |flag: LayerFlag| layer.flags.contains(&flag);
        Ok(ir::StemOp::Layer {
            base,
            regular: layer.regular,
            layer: spec,
            closed: has(LayerFlag::Closed),
            inherit: has(LayerFlag::Inherit),
            lexical_negated: has(LayerFlag::LexicalNegated),
            asks: has(LayerFlag::Asks),
        })
    }

    fn layer_spec(&self, layer: &LayerExpr) -> Result<ir::LayerSpec<'s>, Fail> {
        Ok(match layer.kind {
            LayerKind::Permission => ir::LayerSpec::Permission,
            LayerKind::Phrase => {
                let [join, text, kind] = fixed::<3>(&layer.args);
                let join = self.check_join(join)?;
                ir::LayerSpec::Phrase { join, text: self.decoded_word(text)?, kind: self.check_kind(kind)? }
            }
            LayerKind::Necessity => {
                let [necessity, form] = fixed::<2>(&layer.args);
                let necessity = self.check_schema(necessity, ir::Necessity::ALL, "necessity direction")?;
                let form = self.check_schema(form, ir::NecessityForm::ALL, "necessity expression")?;
                let row = self.tail_row::<ir::NecessityTail>(EnumValue::of(necessity), EnumValue::of(form))?;
                ir::LayerSpec::Necessity { row, form }
            }
            LayerKind::PhraseAs => {
                let [op_word, join, text, kind] = fixed::<4>(&layer.args);
                let Some(op) = ir::PhraseOp::from_name(&op_word.text) else {
                    let known = ir::PhraseOp::names().join(" ");
                    let message = format!("unknown phrase_as operator `{}` ({known})", op_word.text);
                    return Err(Fail::at(word_span(op_word), message));
                };
                let join = self.check_join(join)?;
                ir::LayerSpec::PhraseAs { op, join, text: self.decoded_word(text)?, kind: self.check_kind(kind)? }
            }
            LayerKind::Guess => {
                let [join, kind] = fixed::<2>(&layer.args);
                let join = self.check_join(join)?;
                ir::LayerSpec::Guess { join, kind: self.check_kind(kind)? }
            }
            LayerKind::PhraseSameKind => {
                let [join, text] = fixed::<2>(&layer.args);
                let join = self.check_join(join)?;
                ir::LayerSpec::PhraseSameKind { join, text: self.decoded_word(text)? }
            }
            LayerKind::KotoExistence => {
                let [join, text, kind] = fixed::<3>(&layer.args);
                let join = self.check_join(join)?;
                ir::LayerSpec::KotoExistence { join, text: self.decoded_word(text)?, kind: self.check_kind(kind)? }
            }
            LayerKind::ExistencePhrase => {
                let [join, text] = fixed::<2>(&layer.args);
                let join = self.check_join(join)?;
                ir::LayerSpec::ExistencePhrase { join, text: self.decoded_word(text)? }
            }
            LayerKind::Appearance => {
                let [join] = fixed::<1>(&layer.args);
                ir::LayerSpec::Appearance { join: self.check_join(join)? }
            }
            LayerKind::AppearanceLooks => {
                let [join] = fixed::<1>(&layer.args);
                ir::LayerSpec::AppearanceLooks { join: self.check_join(join)? }
            }
            LayerKind::Ability => {
                let [ability, form] = fixed::<2>(&layer.args);
                let ability = self.check_schema(ability, ir::Ability::ALL, "ability direction")?;
                let form = self.check_schema(form, ir::AbilityForm::ALL, "ability expression")?;
                let row = self.tail_row::<ir::AbilityTail>(EnumValue::of(ability), EnumValue::of(form))?;
                ir::LayerSpec::Ability { row }
            }
            LayerKind::Conjecture => {
                let [conjecture, form] = fixed::<2>(&layer.args);
                let conjecture = self.check_schema(conjecture, ir::Conjecture::ALL, "conjecture kind")?;
                let form = self.check_schema(form, ir::ConjectureForm::ALL, "conjecture expression")?;
                let row = self.tail_row::<ir::ConjectureTail>(EnumValue::of(conjecture), EnumValue::of(form))?;
                ir::LayerSpec::Conjecture { row }
            }
            LayerKind::Honorific => {
                let [join, text] = fixed::<2>(&layer.args);
                let join = self.check_join(join)?;
                ir::LayerSpec::Honorific { join, text: self.decoded_word(text)? }
            }
            LayerKind::TeAux => {
                let [kind] = fixed::<1>(&layer.args);
                let Some(kind_name) = ir::TeAuxName::from_name(&kind.text) else {
                    let known = ir::TeAuxName::names().join(" ");
                    let message = format!("unknown te_aux layer kind `{}` ({known})", kind.text);
                    return Err(Fail::at(word_span(kind), message));
                };
                ir::LayerSpec::TeAux { kind: kind_name }
            }
            LayerKind::Progressive => ir::LayerSpec::Progressive,
            LayerKind::Desire => {
                let [desire, form] = fixed::<2>(&layer.args);
                let desire = self.check_schema(desire, ir::Desire::ALL, "desire direction")?;
                let form = self.check_schema(form, ir::DesireForm::ALL, "desire expression")?;
                let row = self.tail_row::<ir::DesireTail>(EnumValue::of(desire), EnumValue::of(form))?;
                ir::LayerSpec::Desire { row }
            }
            LayerKind::Become => {
                let [join, text, kind] = fixed::<3>(&layer.args);
                let join = self.check_join(join)?;
                ir::LayerSpec::Become { join, text: self.decoded_word(text)?, kind: self.check_kind(kind)? }
            }
            LayerKind::NegateCopula => {
                let [join, text, kind] = fixed::<3>(&layer.args);
                let join = self.check_join(join)?;
                ir::LayerSpec::NegateCopula { join, text: self.decoded_word(text)?, kind: self.check_kind(kind)? }
            }
        })
    }

    fn hook(&self, hook: &HookExpr) -> Result<Bound<'s>, Fail> {
        match hook {
            HookExpr::DemandBase { window } => {
                Ok((ir::Let::Hook(ir::Hook::DemandBase { window: usize::from(*window) }), Kind::Stem))
            }
            HookExpr::ModalSpan { kind, slice } => {
                let Some(kind_name) = ir::ModalKind::from_name(&kind.text) else {
                    let known = ir::ModalKind::names().join(" ");
                    let message = format!("unknown modal kind `{}` ({known})", kind.text);
                    return Err(Fail::at(word_span(kind), message));
                };
                let Some(Binding::Slice(offset)) = self.scope.get(&slice.text) else {
                    let message = format!("`{}` is not a span name", slice.text);
                    return Err(Fail::at(word_span(slice), message));
                };
                let query = ir::ModalQuery { kind: kind_name, slice: offset };
                Ok((ir::Let::Hook(ir::Hook::ModalSpan(query)), Kind::Span))
            }
            HookExpr::Infl { name } => {
                let Some(function) = ir::InflFn::from_name(&name.text) else {
                    let known = ir::InflFn::names().join(" ");
                    let message = format!("unknown Inflection function `{}` ({known})", name.text);
                    return Err(Fail::at(word_span(name), message));
                };
                Ok((ir::Let::Hook(ir::Hook::Inflection(function)), Kind::Infl))
            }
            HookExpr::TeAux => Ok((ir::Let::Hook(ir::Hook::TeAux), Kind::Span)),
            HookExpr::TeAuxStem => Ok((ir::Let::Hook(ir::Hook::TeAuxStem), Kind::Stem)),
            HookExpr::IndirectHead => Ok((ir::Let::Hook(ir::Hook::IndirectHead), Kind::Span)),
            HookExpr::Progressive => Ok((ir::Let::Hook(ir::Hook::Progressive), Kind::Span)),
        }
    }
}

struct IfState<'s> {
    line: usize,
    keyword: Span,
    cond: ir::Bool<'s>,
    scope_before: Scope,
    in_else: bool,
    then_lets: Vec<ir::Let<'s>>,
    then_result: Option<ir::Outcome<'s>>,
    else_lets: Vec<ir::Let<'s>>,
    else_result: Option<ir::Outcome<'s>>,
}

impl<'s> IfState<'s> {
    fn render(self, store: Store<'s>) -> ir::Outcome<'s> {
        let region = |lets: Vec<ir::Let<'s>>, result: Option<ir::Outcome<'s>>| ir::Region {
            lets: store.slice(&lets),
            result: result.expect("every branch has a closed result"),
        };
        ir::Outcome::If(store.one(ir::Branch {
            cond: self.cond,
            then: region(self.then_lets, self.then_result),
            otherwise: region(self.else_lets, self.else_result),
        }))
    }
}

struct Head {
    line: usize,
    span: Span,
}

struct Arm<'s> {
    line: usize,
    keyword: Span,
    name: Option<String>,
    pattern: ir::Pattern,
    guards: Vec<ir::Bool<'s>>,
    lets: Vec<ir::Let<'s>>,
    steps: Vec<ir::Stmt<'s>>,
    seen: SeenTerms,
    result: Option<ir::Outcome<'s>>,
}

impl Arm<'_> {
    fn stage_name(&self, path: &str, group: &str) -> Result<String, SyntaxError> {
        let unnamed = || SyntaxError::new(path, self.line, self.keyword, format!("group {group}: stage has no name"));
        self.name.clone().ok_or_else(unnamed)
    }
}

struct Block<'s> {
    id: String,
    head: Head,
    scope: Scope,
    base_scope: Scope,
    pre: Vec<ir::Stmt<'s>>,
    pre_seen: SeenTerms,
    slice: Option<String>,
    arms: Vec<Arm<'s>>,
    direct: Option<ir::Outcome<'s>>,
    bound: bool,
    iff: Vec<IfState<'s>>,
    in_case: bool,
    stage_mode: bool,
    has_body: bool,
    ops: Vec<OpsStmt>,
    store: Store<'s>,
}

impl<'s> Block<'s> {
    fn region_closed(&self) -> bool {
        match self.iff.last() {
            Some(iff) if iff.in_else => iff.else_result.is_some(),
            Some(iff) => iff.then_result.is_some(),
            None if self.in_case => self.arms.last().is_some_and(|arm| arm.result.is_some()),
            None => self.direct.is_some(),
        }
    }

    fn put_result(&mut self, result: ir::Outcome<'s>) {
        match self.iff.last_mut() {
            Some(iff) if iff.in_else => iff.else_result = Some(result),
            Some(iff) => iff.then_result = Some(result),
            None if self.in_case => self.arms.last_mut().expect("in_case").result = Some(result),
            None => self.direct = Some(result),
        }
    }

    fn open_else(&mut self, path: &str, span: ChainSpan) -> Result<(), SyntaxError> {
        let Some(iff) = self.iff.last_mut().filter(|iff| iff.then_result.is_some() && !iff.in_else) else {
            let located = (span.column, span.len);
            return Err(SyntaxError::new(path, span.line, located, "`} else {` is used only right after the done of the first if branch"));
        };
        iff.in_else = true;
        self.scope = iff.scope_before.clone();
        Ok(())
    }

    fn close_if(&mut self, path: &str) -> Result<(), SyntaxError> {
        let iff = self.iff.last().expect("an if is open");
        if !iff.in_else {
            return Err(SyntaxError::new(path, iff.line, iff.keyword, format!("group {}: if has no `}} else {{` branch", self.id)));
        }
        if iff.else_result.is_none() {
            return Err(SyntaxError::new(path, iff.line, iff.keyword, format!("group {}: the else branch of if has no done", self.id)));
        }
        let iff = self.iff.pop().expect("iff");
        self.scope = iff.scope_before.clone();
        self.put_result(iff.render(self.store));
        Ok(())
    }

    fn close_arm(&mut self, path: &str) -> Result<(), SyntaxError> {
        let arm = self.arms.last().expect("in_case");
        if arm.result.is_none() {
            return Err(SyntaxError::new(path, arm.line, arm.keyword, format!("group {}: case or stage has no result", self.id)));
        }
        self.in_case = false;
        Ok(())
    }

    fn into_group(self, path: &str) -> Result<ir::ChainGroup<'s>, SyntaxError> {
        let store = self.store;
        let mut stages: Vec<ir::Stage<'s>> = Vec::new();
        let Head { line: head_line, span: head_span } = self.head;
        let missing_body = SyntaxError::new(path, head_line, head_span, format!("group {}: no done, case or stage", self.id));
        let rest = match self.direct {
            Some(direct) => ir::Rest::Direct(direct),
            None => {
                if !self.stage_mode {
                    self.slice.as_deref().ok_or(missing_body)?;
                } else if self.arms.is_empty() {
                    return Err(missing_body);
                }
                let mut arms = Vec::new();
                let mut names = HashSet::new();
                for arm in self.arms {
                    let no_result = || SyntaxError::new(path, arm.line, arm.keyword, format!("group {}: case or stage has no result", self.id));
                    let name = if self.stage_mode { Some(arm.stage_name(path, &self.id)?) } else { None };
                    if let Some(name) = &name
                        && !names.insert(name.clone())
                    {
                        return Err(SyntaxError::new(path, arm.line, arm.keyword, format!("group {}: duplicate stage name `{name}`", self.id)));
                    }
                    let result = arm.result.ok_or_else(no_result)?;
                    match name {
                        Some(name) => stages.push(ir::Stage {
                            name: store.text(&name),
                            pattern: arm.pattern,
                            steps: store.slice(&arm.steps),
                            result,
                        }),
                        None => arms.push(ir::Arm {
                            pattern: arm.pattern,
                            guards: store.slice(&arm.guards),
                            lets: store.slice(&arm.lets),
                            result,
                        }),
                    }
                }
                if self.stage_mode { ir::Rest::Stages(store.slice(&stages)) } else { ir::Rest::Cases(store.slice(&arms)) }
            }
        };
        let body = ir::Body { pre: store.slice(&self.pre), rest };
        Ok(ir::ChainGroup { id: store.text(&self.id), function: store.text(&matcher_name(&self.id)), body })
    }
}

pub struct BodylessGroup {
    pub id: String,
    pub line: usize,
    pub span: Span,
}

pub struct Program<'s> {
    pub groups: Vec<ir::ChainGroup<'s>>,
    pub ops: Vec<Decl<'s>>,
    pub declared: usize,
    pub bodyless: Vec<BodylessGroup>,
}

impl Program<'_> {
    pub fn rust_source(&self) -> String {
        chain_emit::rust_source(&self.groups)
    }
}

fn open_block<'s>(
    path: &str,
    entry: &ChainBlock,
    order: &[OrderRow],
    seen: &mut HashSet<String>,
    store: Store<'s>,
) -> Result<Block<'s>, SyntaxError> {
    let id = entry.id.as_str();
    let id_span = (entry.id_column, id.len());
    let err = |message: String| SyntaxError::new(path, entry.line, id_span, message);
    if !order.iter().any(|row| row.id == id) {
        return Err(err(format!("group ID `{id}` is not in data/rules/chain.order")));
    }
    if !seen.insert(id.to_owned()) {
        return Err(err(format!("group `{id}` appears twice")));
    }
    Ok(Block {
        id: id.to_owned(),
        head: Head { line: entry.line, span: (entry.head_column, entry.head_len) },
        scope: Scope::default(),
        base_scope: Scope::default(),
        pre: Vec::new(),
        pre_seen: SeenTerms::conjunction(),
        slice: None,
        arms: Vec::new(),
        direct: None,
        bound: false,
        iff: Vec::new(),
        in_case: false,
        stage_mode: false,
        has_body: false,
        ops: Vec::new(),
        store,
    })
}

const OPS_KEYWORD: &str = "ops";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Keyword {
    Bind,
    When,
    If,
    Let,
    Case,
    Stage,
    Done,
    Apply,
    Outcome(OutcomeWord),
}

impl Keyword {
    fn word(self) -> &'static str {
        match self {
            Keyword::Bind => "bind",
            Keyword::When => "when",
            Keyword::If => "if",
            Keyword::Let => "let",
            Keyword::Case => "case",
            Keyword::Stage => "stage",
            Keyword::Done => "done",
            Keyword::Apply => "apply",
            Keyword::Outcome(word) => word.word(),
        }
    }

    fn is_allowed_in_if(self) -> bool {
        matches!(self, Keyword::Let | Keyword::If | Keyword::Done | Keyword::Apply | Keyword::Outcome(_))
    }
}

struct StepLine {
    number: usize,
    column: usize,
    keyword: Keyword,
    in_arm: bool,
    closed: bool,
}

impl StepLine {
    fn keyword_span(&self) -> Span {
        (self.column, self.keyword.word().len())
    }
}

fn outcome_keyword(kind: &OutcomeKind) -> Keyword {
    Keyword::Outcome(kind.head())
}

struct Walk<'a, 's> {
    path: &'a str,
    names: &'a dyn cond_parse::Names<'s>,
    context_facts: &'a [FactDef<'a>],
    tables: &'a [TableIR<'a>],
    block: Block<'s>,
}

impl<'s> Walk<'_, 's> {
    fn row(
        &mut self,
        keyword: Keyword,
        span: ChainSpan,
        step: impl FnOnce(&mut Block<'s>, &StepLine) -> Result<(), Fail>,
    ) -> Result<(), SyntaxError> {
        let block = &mut self.block;
        block.has_body = true;
        let site = StepLine { number: span.line, column: span.column, keyword, in_arm: block.in_case, closed: block.region_closed() };
        check_placement(block, &site).and_then(|()| step(block, &site)).map_err(|fail| {
            let located = fail.span.filter(|&(_, len)| len > 0).unwrap_or(site.keyword_span());
            SyntaxError::new(self.path, site.number, located, fail.message)
        })
    }

    fn stmts(&mut self, stmts: &[ChainStmt]) -> Result<(), SyntaxError> {
        stmts.iter().try_for_each(|stmt| self.stmt(stmt))
    }

    fn stmt(&mut self, stmt: &ChainStmt) -> Result<(), SyntaxError> {
        let (names, facts) = (self.names, self.context_facts);
        match stmt {
            ChainStmt::Bind(bind) => self.row(Keyword::Bind, bind.span, |block, site| step_bind(block, site, &bind.pattern)),
            ChainStmt::When(when) => self.when(when),
            ChainStmt::If(branch) => self.branch(branch),
            ChainStmt::Case(case) => self.case(case),
            ChainStmt::Stage(stage) => self.stage(stage, &[]),
            ChainStmt::SharedStages(shared) => {
                shared.stages.iter().try_for_each(|stage| self.stage(stage, &shared.prelude))
            }
            ChainStmt::Done(call) => self.row(Keyword::Done, call.span, |block, site| step_done(block, site, call)),
            ChainStmt::Apply(call) => self.row(Keyword::Apply, call.span, |block, site| step_apply(block, site, call)),
            ChainStmt::Let(stmt) => {
                let tables = self.tables;
                self.row(Keyword::Let, stmt.span, |block, site| step_let(block, (names, facts, tables), site, stmt))
            }
            ChainStmt::Ops(stmt) => self.ops(stmt),
            ChainStmt::Outcome(stmt) => {
                self.row(outcome_keyword(&stmt.kind), stmt.span, |block, site| step_outcome(block, site, &stmt.kind))
            }
        }
    }

    fn ops(&mut self, stmt: &OpsStmt) -> Result<(), SyntaxError> {
        if self.block.has_body {
            let keyword_span = (stmt.span.column, OPS_KEYWORD.len());
            let message = "ops goes before the body (bind, when, let, case, if, done…), right after the block header";
            return Err(SyntaxError::new(self.path, stmt.span.line, keyword_span, message));
        }
        self.block.ops.push(stmt.clone());
        Ok(())
    }

    fn when(&mut self, when: &WhenStmt) -> Result<(), SyntaxError> {
        let (names, facts) = (self.names, self.context_facts);
        self.row(Keyword::When, when.span, |block, site| step_when(block, names, facts, site, &when.cond))
    }

    fn branch(&mut self, branch: &IfStmt) -> Result<(), SyntaxError> {
        let (names, facts) = (self.names, self.context_facts);
        self.row(Keyword::If, branch.span, |block, site| step_if(block, names, facts, site, &branch.cond))?;
        self.stmts(&branch.then_body)?;
        if let Some(otherwise) = &branch.otherwise {
            self.block.open_else(self.path, otherwise.span)?;
            self.stmts(&otherwise.body)?;
        }
        self.block.close_if(self.path)
    }

    fn case(&mut self, case: &CaseStmt) -> Result<(), SyntaxError> {
        self.row(Keyword::Case, case.span, |block, site| step_case(block, site, &case.scope))?;
        self.arm_body(&case.form, &[])
    }

    fn stage(&mut self, stage: &StageStmt, prelude: &[ChainStmt]) -> Result<(), SyntaxError> {
        self.row(Keyword::Stage, stage.span, |block, site| step_stage(block, site, stage))?;
        self.arm_body(&stage.form, prelude)
    }

    fn arm_body(&mut self, form: &ArmForm, prelude: &[ChainStmt]) -> Result<(), SyntaxError> {
        self.stmts(prelude)?;
        match form {
            ArmForm::Block(body) => self.stmts(&body.body)?,
            ArmForm::Inline(inline) => {
                if let Some(guard) = &inline.guard {
                    self.when(guard)?;
                }
                self.stmt(&inline.result)?;
            }
        }
        self.block.close_arm(self.path)
    }
}

fn read_block<'s>(
    path: &str,
    entry: &ChainBlock,
    block: Block<'s>,
    names: &dyn cond_parse::Names<'s>,
    context_facts: &[FactDef<'_>],
    tables: &[TableIR<'_>],
) -> Result<Block<'s>, SyntaxError> {
    let mut walk = Walk { path, names, context_facts, tables, block };
    walk.stmts(&entry.body)?;
    Ok(walk.block)
}

pub fn load<'s>(
    path: &str,
    source: &str,
    order: &[OrderRow],
    names: &dyn cond_parse::Names<'s>,
    context_facts: &[FactDef<'_>],
    tables: &[TableIR<'_>],
    store: Store<'s>,
) -> Result<Program<'s>, SyntaxErrors> {
    let entries = lower_chain_source(path, source)?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut blocks: Vec<Block<'s>> = Vec::new();
    for entry in &entries {
        let block = open_block(path, entry, order, &mut seen, store)?;
        blocks.push(read_block(path, entry, block, names, context_facts, tables)?);
    }
    let mut groups = Vec::new();
    let mut bodyless = Vec::new();
    let mut ops: Vec<Decl<'s>> = Vec::new();
    for block in blocks {
        declare_ops(path, &block.id, &block.ops, &mut ops, store)?;
        if !block.has_body {
            bodyless.push(BodylessGroup { id: block.id, line: block.head.line, span: block.head.span });
            continue;
        }
        groups.push(block.into_group(path)?);
    }
    Ok(Program { groups, ops, declared: entries.len(), bodyless })
}

pub fn chain_checks(rules_path: &str, order_path: &str, program: &Program, order: &[OrderRow]) -> Vec<SyntaxError> {
    let mut errors = Vec::new();
    for group in &program.bodyless {
        let message = format!("group `{}` is only declared and has no body (write a body or remove the id from {order_path})", group.id);
        errors.push(SyntaxError::new(rules_path, group.line, group.span, message));
    }
    for row in order {
        let has_group = program.groups.iter().any(|group| group.id == row.id);
        if !has_group && !program.bodyless.iter().any(|group| group.id == row.id) {
            let message = format!("id {} has no group in {rules_path}", row.id);
            errors.push(SyntaxError::new(order_path, row.line, (row.column, row.id.len()), message));
        }
    }
    errors
}

fn check_placement(block: &Block, site: &StepLine) -> Result<(), Fail> {
    let keyword = site.keyword;
    if let Some(iff) = block.iff.last() {
        if !keyword.is_allowed_in_if() {
            return Err(format!("inside if only let, if, done, apply and their attribute lines are used (found: {})", keyword.word()).into());
        }
        if site.closed {
            return Err(format!("the done of a {} branch must be followed by `{}`", if iff.in_else { "else" } else { "then" }, if iff.in_else { "}" } else { "} else {" }).into());
        }
    } else if !block.arms.is_empty() && !site.in_arm {
        let expected = if block.stage_mode { Keyword::Stage } else { Keyword::Case };
        if keyword != expected {
            return Err(format!("only {0} can follow a {0} block (found: {1})", expected.word(), keyword.word()).into());
        }
    }
    Ok(())
}

fn step_if<'s>(
    block: &mut Block<'s>,
    names: &dyn cond_parse::Names<'s>,
    context_facts: &[FactDef<'_>],
    site: &StepLine,
    cond: &ChainCond,
) -> Result<(), Fail> {
    if site.closed {
        return Err("if goes before done".into());
    }
    let cond = lower_cond(cond, &block.scope, names, context_facts, block.store)?;
    block.iff.push(IfState {
        line: site.number,
        keyword: site.keyword_span(),
        cond,
        scope_before: block.scope.clone(),
        in_else: false,
        then_lets: Vec::new(),
        then_result: None,
        else_lets: Vec::new(),
        else_result: None,
    });
    Ok(())
}

fn step_bind(block: &mut Block, site: &StepLine, pattern: &ChainPattern) -> Result<(), Fail> {
    if block.bound || !block.arms.is_empty() || site.closed {
        return Err("bind is used only once, at the start of a block".into());
    }
    block.bound = true;
    let pattern = parse_pattern(pattern, &mut block.scope, 0)?;
    block.base_scope = block.scope.clone();
    block.pre.push(ir::Stmt::Bind(pattern));
    Ok(())
}

fn step_when<'s>(
    block: &mut Block<'s>,
    names: &dyn cond_parse::Names<'s>,
    context_facts: &[FactDef<'_>],
    site: &StepLine,
    cond: &ChainCond,
) -> Result<(), Fail> {
    if site.closed {
        return Err("when cannot follow done".into());
    }
    let lowered = lower_cond(cond, &block.scope, names, context_facts, block.store)?;
    let terms = conjuncts(cond, lowered);
    let whens = terms.iter().map(|term| ir::Stmt::When(*term));
    if site.in_arm {
        let arm = block.arms.last_mut().expect("in_arm");
        if !block.stage_mode && !arm.lets.is_empty() {
            return Err("inside case, when goes before let".into());
        }
        arm.seen.add(cond, &lowered)?;
        if block.stage_mode {
            arm.steps.extend(whens);
        } else {
            arm.guards.extend(terms);
        }
    } else {
        block.pre_seen.add(cond, &lowered)?;
        block.pre.extend(whens);
    }
    Ok(())
}

fn step_let<'s>(
    block: &mut Block<'s>,
    (names, context_facts, tables): (&dyn cond_parse::Names<'s>, &[FactDef<'_>], &[TableIR<'_>]),
    site: &StepLine,
    stmt: &LetStmt,
) -> Result<(), Fail> {
    if site.closed {
        return Err("let cannot follow done".into());
    }
    let statement = parse_let(&block.id, stmt, &mut block.scope, names, context_facts, tables, block.store)?;
    if let Some(iff) = block.iff.last_mut() {
        if iff.in_else { iff.else_lets.push(statement) } else { iff.then_lets.push(statement) }
        return Ok(());
    }
    if site.in_arm && block.stage_mode {
        block.arms.last_mut().expect("in_arm").steps.push(ir::Stmt::Let(statement));
    } else if site.in_arm {
        block.arms.last_mut().expect("in_arm").lets.push(statement);
    } else {
        block.pre.push(ir::Stmt::Let(statement));
    }
    Ok(())
}

fn step_case(block: &mut Block, site: &StepLine, scope: &SliceScope) -> Result<(), Fail> {
    if site.in_arm {
        return Err("case cannot be used inside case".into());
    }
    if block.direct.is_some() {
        return Err("case cannot follow done".into());
    }
    if block.stage_mode {
        return Err("case and stage cannot be used together in one group".into());
    }
    let slice = &scope.slice;
    if block.slice.is_none() {
        block.base_scope = block.scope.clone();
    }
    let Some(Binding::Slice(from)) = block.base_scope.get(&slice.text) else {
        return Err(Fail::at(word_span(slice), format!("`{}` is not a span name", slice.text)));
    };
    match &block.slice {
        Some(first) if *first != slice.text => {
            return Err(Fail::at(word_span(slice), format!("there must be a single case span (first was `{first}`)")));
        }
        Some(_) => {}
        None => block.slice = Some(slice.text.clone()),
    }
    block.scope = block.base_scope.clone();
    let pattern = parse_pattern(&scope.pattern, &mut block.scope, from)?;
    block.arms.push(Arm { line: site.number, keyword: site.keyword_span(), name: None, pattern, guards: Vec::new(), lets: Vec::new(), steps: Vec::new(), seen: SeenTerms::conjunction(), result: None });
    block.in_case = true;
    Ok(())
}

fn step_stage(block: &mut Block, site: &StepLine, stage: &StageStmt) -> Result<(), Fail> {
    if site.in_arm {
        return Err("stage cannot be used inside stage".into());
    }
    if block.direct.is_some() {
        return Err("stage cannot follow done".into());
    }
    if block.slice.is_some() {
        return Err("case and stage cannot be used together in one group".into());
    }
    let name = &stage.name;
    if !is_word(&name.text) {
        return Err(Fail::at(word_span(name), format!("stage name `{}` is not a [a-z0-9_] word", name.text)));
    }
    if !block.stage_mode {
        block.base_scope = block.scope.clone();
        block.stage_mode = true;
    }
    block.scope = block.base_scope.clone();
    let pattern = match &stage.scope {
        None => ir::Pattern { from: 0, items: 0, rest: true },
        Some(scope) => {
            let Some(Binding::Slice(from)) = block.base_scope.get(&scope.slice.text) else {
                return Err(Fail::at(word_span(&scope.slice), format!("`{}` is not a span name", scope.slice.text)));
            };
            parse_pattern(&scope.pattern, &mut block.scope, from)?
        }
    };
    block.arms.push(Arm {
        line: site.number,
        keyword: site.keyword_span(),
        name: Some(name.text.clone()),
        pattern,
        guards: Vec::new(),
        lets: Vec::new(),
        steps: Vec::new(),
        seen: SeenTerms::conjunction(),
        result: None,
    });
    block.in_case = true;
    Ok(())
}

fn step_done<'s>(block: &mut Block<'s>, site: &StepLine, call: &DoneCall) -> Result<(), Fail> {
    if site.closed {
        return Err("done is used only once".into());
    }
    let outcome = lower_done(call, &block.scope, block.store)?;
    block.put_result(outcome);
    Ok(())
}

fn step_apply<'s>(block: &mut Block<'s>, site: &StepLine, call: &ApplyCall) -> Result<(), Fail> {
    if site.closed {
        return Err("apply is used only once".into());
    }
    let outcome = lower_apply(call, &block.scope, block.store)?;
    block.put_result(outcome);
    Ok(())
}

fn step_outcome(block: &mut Block, site: &StepLine, kind: &OutcomeKind) -> Result<(), Fail> {
    match kind {
        OutcomeKind::Fail => step_fail(block, site),
        OutcomeKind::NoMatch => step_nomatch(block, site),
        OutcomeKind::Reject => step_reject(block, site),
        OutcomeKind::Pass => step_pass(block, site),
        OutcomeKind::Try(function) => step_try(block, site, function),
        OutcomeKind::Frame(slot) => step_frame(block, site, slot),
        OutcomeKind::Extern(function) => step_extern(block, site, function),
    }
}

fn step_fail(block: &mut Block, site: &StepLine) -> Result<(), Fail> {
    if site.closed {
        return Err("fail is used only once (one of done or apply per branch)".into());
    }
    block.put_result(ir::Outcome::Fail);
    Ok(())
}

fn step_nomatch(block: &mut Block, site: &StepLine) -> Result<(), Fail> {
    if site.closed {
        return Err("nomatch is used only once (one of done, apply or fail per branch)".into());
    }
    block.put_result(ir::Outcome::NoMatch);
    Ok(())
}

fn require_stage(block: &Block, site: &StepLine, what: &str) -> Result<(), Fail> {
    if !block.stage_mode || !site.in_arm {
        return Err(format!("{what} is used only inside stage").into());
    }
    if site.closed {
        return Err(format!("only one {what} per branch (it cannot be used with done, apply or fail)").into());
    }
    Ok(())
}

fn step_reject(block: &mut Block, site: &StepLine) -> Result<(), Fail> {
    require_stage(block, site, "reject")?;
    block.put_result(ir::Outcome::NoMatch);
    Ok(())
}

fn step_pass(block: &mut Block, site: &StepLine) -> Result<(), Fail> {
    require_stage(block, site, "pass")?;
    block.put_result(ir::Outcome::Pass);
    Ok(())
}

fn step_try(block: &mut Block, site: &StepLine, function: &Word) -> Result<(), Fail> {
    require_stage(block, site, "try")?;
    let function_name = match ir::StageFn::from_name(&function.text, &block.scope) {
        Ok(Some(function_name)) => function_name,
        Ok(None) => {
            let known = ir::StageFn::names().join("·");
            let message = format!("unknown try function `{}` ({known})", function.text);
            return Err(Fail::at(word_span(function), message));
        }
        Err(missing) => return Err(missing_let(function, missing)),
    };
    block.put_result(ir::Outcome::Try(function_name));
    Ok(())
}

fn missing_let(function: &Word, missing: ir::LetMissing) -> Fail {
    let message =
        format!("function `{}` needs {} let `{}`", function.text, missing.kind, missing.field);
    Fail::at(word_span(function), message)
}

fn step_frame(block: &mut Block, site: &StepLine, slot: &Word) -> Result<(), Fail> {
    require_stage(block, site, "frame")?;
    let slot = check_schema_name(&slot.text, ir::FrameSlot::ALL, "frame column", word_span(slot))?;
    block.put_result(ir::Outcome::Frame(slot));
    Ok(())
}

fn step_extern(block: &mut Block, site: &StepLine, function: &Word) -> Result<(), Fail> {
    if site.closed {
        return Err("extern is used only once (one of done, apply or fail per branch)".into());
    }
    let function_name = match ir::ExternFn::from_name(&function.text, &block.scope) {
        Ok(Some(function_name)) => function_name,
        Ok(None) => {
            let known = ir::ExternFn::names().join("·");
            let message = format!("unknown extern function `{}` ({known})", function.text);
            return Err(Fail::at(word_span(function), message));
        }
        Err(missing) => return Err(missing_let(function, missing)),
    };
    block.put_result(ir::Outcome::Extern(function_name));
    Ok(())
}
