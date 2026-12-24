use crate::rust_text::{list, text};
use crate::table_emit;
use jk_trans_rules_ir::chain_ir::{
    Apply, Arm, Body, Bool, ChainGroup, Compare, Count, Done, DoneEnding, EditOp, Ending, Family, FamilyRow, Hook,
    Join, LayerSpec, Length, Let, Measured, ModalQuery, NoteSpec, Outcome, Pattern, Place, Region, Rest, RuleId, Stage,
    StemOp, StemRef, Stmt, Subject, Term, TokenTest, With,
};
use jk_trans_rules_ir::chain_ir::{BoolSlot, FieldSlot, SlotFn, SpanSlot};
use jk_trans_rules_ir::chain_ops::{self, Decl, Lhs, Var};
use std::fmt::Debug;

const CHAIN: &str = "chain";
const OPS: &str = "jk_trans_rules_ir::chain_ops";

fn variant(kind: &str, value: impl Debug) -> String {
    format!("{CHAIN}::{kind}::{value:?}")
}

fn slot_fn(kind: &str, found: &impl SlotFn) -> String {
    let fields = found.fields();
    if fields.is_empty() {
        return format!("{CHAIN}::{kind}::{}", found.ident());
    }
    let body: Vec<String> = fields
        .iter()
        .map(|(field, slot)| format!("{field}: {}", field_slot(slot)))
        .collect();
    format!("{CHAIN}::{kind}::{} {{ {} }}", found.ident(), body.join(", "))
}

fn field_slot(found: &FieldSlot) -> String {
    match found {
        FieldSlot::Bool(BoolSlot(slot)) => format!("{CHAIN}::BoolSlot({slot})"),
        FieldSlot::Span(SpanSlot(slot)) => format!("{CHAIN}::SpanSlot({slot})"),
        FieldSlot::Stem(stem) => stem_ref(stem),
    }
}

fn stem_ref(found: &StemRef) -> String {
    match found {
        StemRef::Current => format!("{CHAIN}::StemRef::Current"),
        StemRef::Local(slot) => format!("{CHAIN}::StemRef::Local({slot})"),
    }
}

fn term(found: &Term) -> String {
    match found {
        Term::Int(value) => format!("{CHAIN}::Term::Int({value})"),
        Term::CompoundStart(slot) => format!("{CHAIN}::Term::CompoundStart({slot})"),
        Term::SpanLen(slot) => format!("{CHAIN}::Term::SpanLen({slot})"),
        Term::Cursor | Term::FunctionStart | Term::FunctionLength => variant("Term", found),
    }
}

fn subject(found: &Subject) -> String {
    match found {
        Subject::ContentLast
        | Subject::ContentSecondLast
        | Subject::HeadSingle
        | Subject::PrevContentLast
        | Subject::PrevNominalGaContentLast
        | Subject::NextContentFirst
        | Subject::NextContentLast
        | Subject::NextFunctionFirst
        | Subject::NextNextContentFirst
        | Subject::PrevOrContentLast
        | Subject::AspectHost => variant("Subject", found),
        Subject::At(offset) => format!("{CHAIN}::Subject::At({offset})"),
        Subject::All(offset) => format!("{CHAIN}::Subject::All({offset})"),
        Subject::Any(offset) => format!("{CHAIN}::Subject::Any({offset})"),
        Subject::Before(count) => format!("{CHAIN}::Subject::Before({count})"),
        Subject::After(count) => format!("{CHAIN}::Subject::After({count})"),
        Subject::AtSpanEnd { slot, back } => format!("{CHAIN}::Subject::AtSpanEnd {{ slot: {slot}, back: {back} }}"),
        Subject::AfterSpan { slot, ahead } => format!("{CHAIN}::Subject::AfterSpan {{ slot: {slot}, ahead: {ahead} }}"),
    }
}

fn measured(found: &Measured) -> String {
    match found {
        Measured::Content => variant("Measured", found),
        Measured::Slice(offset) => format!("{CHAIN}::Measured::Slice({offset})"),
    }
}

fn compare(found: &Compare) -> String {
    format!(
        "{CHAIN}::Compare {{ left: {}, cmp: {}, right: {} }}",
        list(found.left, term),
        variant("Cmp", found.cmp),
        list(found.right, term)
    )
}

fn length(found: &Length) -> String {
    format!(
        "{CHAIN}::Length {{ of: {}, cmp: {}, n: {} }}",
        measured(&found.of),
        variant("Cmp", found.cmp),
        found.n
    )
}

fn token_test(found: &TokenTest) -> String {
    format!("{CHAIN}::TokenTest {{ on: {}, cond: {} }}", subject(&found.on), table_emit::cond(&found.cond))
}

fn boolean(found: &Bool) -> String {
    let wrap = |name: &str, inner: String| format!("{CHAIN}::Bool::{name}({inner})");
    match found {
        Bool::Or(items) => wrap("Or", list(items, boolean)),
        Bool::And(items) => wrap("And", list(items, boolean)),
        Bool::Not(inner) => wrap("Not", format!("&{}", boolean(inner))),
        Bool::Flag(flag) => wrap("Flag", variant("Flag", flag)),
        Bool::ContextFact(side, fact) => wrap("ContextFact", format!("{}, {fact}", variant("FactSide", side))),
        Bool::Polarity(value) => wrap("Polarity", variant("Polarity", value)),
        Bool::Tense(value) => wrap("Tense", variant("Tense", value)),
        Bool::SourceTense(value) => wrap("SourceTense", variant("Tense", value)),
        Bool::ReadingTense(value) => wrap("ReadingTense", variant("Tense", value)),
        Bool::StemKind(source, value) => wrap("StemKind", format!("{}, {}", stem_ref(source), variant("PredKind", value))),
        Bool::Last(value) => wrap("Last", variant("Tag", value)),
        Bool::StemAux(value) => wrap("StemAux", variant("Aux", value)),
        Bool::StemText(source, value) => wrap("StemText", format!("{}, {}", stem_ref(source), text(value))),
        Bool::StemSourceLemma(value) => wrap("StemSourceLemma", text(value)),
        Bool::KotoAt(kind, length) => wrap("KotoAt", format!("{}, {length}", variant("KotoKind", kind))),
        Bool::KotoKindAt(kind, offset) => wrap("KotoKindAt", format!("{}, {offset}", variant("KotoKind", kind))),
        Bool::LemmaIs(on, names) => wrap("LemmaIs", format!("{}, {}", subject(on), list(names, |name| text(name)))),
        Bool::HeadForm(value) => wrap("HeadForm", table_emit::form_set(*value)),
        Bool::ConstructionAt(value) => wrap("ConstructionAt", variant("ConstructionOp", value)),
        Bool::ConstructionEndingAt(value) => wrap("ConstructionEndingAt", variant("ConstructionOp", value)),
        Bool::Compare(value) => wrap("Compare", compare(value)),
        Bool::Length(value) => wrap("Length", length(value)),
        Bool::Local(slot) => wrap("Local", slot.to_string()),
        Bool::Token(value) => wrap("Token", token_test(value)),
        Bool::TokenIs(on, pred) => wrap("TokenIs", format!("{}, {}", subject(on), variant("TokenPred", pred))),
        Bool::NextVerbClass(value) => wrap("NextVerbClass", variant("SemanticClass", value)),
        Bool::ModalSpanFound(query) => wrap("ModalSpanFound", modal_query(query)),
        Bool::SpanPolite(slot) => wrap("SpanPolite", slot.to_string()),
        Bool::AuxOp(names) => wrap("AuxOp", list(names, |name| text(name))),
    }
}

fn modal_query(found: &ModalQuery) -> String {
    format!("{CHAIN}::ModalQuery {{ kind: {}, slice: {} }}", variant("ModalKind", found.kind), found.slice)
}

fn hook(found: &Hook) -> String {
    let path = format!("{CHAIN}::Hook");
    match found {
        Hook::DemandBase { window } => format!("{path}::DemandBase {{ window: {window} }}"),
        Hook::ModalSpan(query) => format!("{path}::ModalSpan({})", modal_query(query)),
        Hook::Inflection(function) => format!("{path}::Inflection({})", variant("InflFn", function)),
        Hook::TeAux => format!("{path}::TeAux"),
        Hook::TeAuxStem => format!("{path}::TeAuxStem"),
        Hook::Progressive => format!("{path}::Progressive"),
        Hook::IndirectHead => format!("{path}::IndirectHead"),
    }
}

fn join(found: &Join) -> String {
    match found {
        Join::Quote(slot) => format!("{CHAIN}::Join::Quote({slot})"),
        Join::Adnominal(slot) => format!("{CHAIN}::Join::Adnominal({slot})"),
        Join::A | Join::Go | Join::Eu | Join::Text | Join::AdnominalNonPast => variant("Join", found),
    }
}

fn family_row<F: Family>(row: FamilyRow<F>) -> String {
    format!("{CHAIN}::FamilyRow::new({})", row.index())
}

fn layer(found: &LayerSpec) -> String {
    let path = format!("{CHAIN}::LayerSpec");
    match found {
        LayerSpec::Permission | LayerSpec::Progressive => format!("{path}::{found:?}"),
        LayerSpec::Appearance { join: how } => format!("{path}::Appearance {{ join: {} }}", join(how)),
        LayerSpec::AppearanceLooks { join: how } => format!("{path}::AppearanceLooks {{ join: {} }}", join(how)),
        LayerSpec::Necessity { row, form } => {
            format!("{path}::Necessity {{ row: {}, form: {} }}", family_row(*row), variant("NecessityForm", form))
        }
        LayerSpec::Ability { row } => format!("{path}::Ability {{ row: {} }}", family_row(*row)),
        LayerSpec::Desire { row } => format!("{path}::Desire {{ row: {} }}", family_row(*row)),
        LayerSpec::Conjecture { row } => format!("{path}::Conjecture {{ row: {} }}", family_row(*row)),
        LayerSpec::Phrase { join: how, text: words, kind } => {
            format!("{path}::Phrase {{ join: {}, text: {}, kind: {} }}", join(how), text(words), variant("PredKind", kind))
        }
        LayerSpec::PhraseSameKind { join: how, text: words } => {
            format!("{path}::PhraseSameKind {{ join: {}, text: {} }}", join(how), text(words))
        }
        LayerSpec::KotoExistence { join: how, text: words, kind } => format!(
            "{path}::KotoExistence {{ join: {}, text: {}, kind: {} }}",
            join(how),
            text(words),
            variant("PredKind", kind)
        ),
        LayerSpec::ExistencePhrase { join: how, text: words } => {
            format!("{path}::ExistencePhrase {{ join: {}, text: {} }}", join(how), text(words))
        }
        LayerSpec::Guess { join: how, kind } => {
            format!("{path}::Guess {{ join: {}, kind: {} }}", join(how), variant("PredKind", kind))
        }
        LayerSpec::PhraseAs { op, join: how, text: words, kind } => format!(
            "{path}::PhraseAs {{ op: {}, join: {}, text: {}, kind: {} }}",
            variant("PhraseOp", op),
            join(how),
            text(words),
            variant("PredKind", kind)
        ),
        LayerSpec::Become { join: how, text: words, kind } => {
            format!("{path}::Become {{ join: {}, text: {}, kind: {} }}", join(how), text(words), variant("PredKind", kind))
        }
        LayerSpec::Honorific { join: how, text: words } => {
            format!("{path}::Honorific {{ join: {}, text: {} }}", join(how), text(words))
        }
        LayerSpec::TeAux { kind } => format!("{path}::TeAux {{ kind: {} }}", variant("TeAuxName", kind)),
        LayerSpec::NegateCopula { join: how, text: words, kind } => format!(
            "{path}::NegateCopula {{ join: {}, text: {}, kind: {} }}",
            join(how),
            text(words),
            variant("PredKind", kind)
        ),
    }
}

fn stem_op(found: &StemOp) -> String {
    let path = format!("{CHAIN}::StemOp");
    match found {
        StemOp::Negate(base) => format!("{path}::Negate({})", stem_ref(base)),
        StemOp::Baked => format!("{path}::Baked"),
        StemOp::Potential(base) => format!("{path}::Potential({})", stem_ref(base)),
        StemOp::Past(base) => format!("{path}::Past({})", stem_ref(base)),
        StemOp::Same(base) => format!("{path}::Same({})", stem_ref(base)),
        StemOp::Prefix { base, text: words } => {
            format!("{path}::Prefix {{ base: {}, text: {} }}", stem_ref(base), text(words))
        }
        StemOp::Call(function, base) => {
            format!("{path}::Call({}, {})", slot_fn("StemFn", function), stem_ref(base))
        }
        StemOp::Select { when, then, otherwise } => format!(
            "{path}::Select {{ when: {}, then: &{}, otherwise: &{} }}",
            boolean(when),
            stem_op(then),
            stem_op(otherwise)
        ),
        StemOp::Literal { text: words, kind, regular } => format!(
            "{path}::Literal {{ text: {}, kind: {}, regular: {regular} }}",
            text(words),
            variant("PredKind", kind)
        ),
        StemOp::Layer { base, regular, layer: spec, closed, inherit, lexical_negated, asks } => format!(
            "{path}::Layer {{ base: {}, regular: {regular}, layer: {}, closed: {closed}, inherit: {inherit}, \
             lexical_negated: {lexical_negated}, asks: {asks} }}",
            stem_ref(base),
            layer(spec)
        ),
    }
}

fn let_stmt(found: &Let) -> String {
    let path = format!("{CHAIN}::Let");
    match found {
        Let::Stem(op) => format!("{path}::Stem({})", stem_op(op)),
        Let::Bool(cond) => format!("{path}::Bool({})", boolean(cond)),
        Let::CompoundTail => format!("{path}::CompoundTail"),
        Let::Hook(found) => format!("{path}::Hook({})", hook(found)),
    }
}

fn ending(found: &Ending) -> String {
    let path = format!("{CHAIN}::Ending");
    match found {
        Ending::Frame(name) => format!("{path}::Frame({})", variant("FrameName", name)),
        Ending::Relation(rel) => format!("{path}::Relation({})", variant("Rel", rel)),
        Ending::RelationFinal(rel) => format!("{path}::RelationFinal({})", variant("Rel", rel)),
        Ending::Quotative(mood) => format!("{path}::Quotative({})", variant("QuoteMood", mood)),
        Ending::QuoteAdnominal(mood) => format!("{path}::QuoteAdnominal({})", variant("QuoteMood", mood)),
        Ending::Call(function) => format!("{path}::Call({})", variant("EndingFn", function)),
        Ending::JiParticle(particle) => format!("{path}::JiParticle({})", variant("JiParticle", particle)),
        Ending::RelationFocus(rel, focus) => {
            format!("{path}::RelationFocus({}, {})", variant("Rel", rel), variant("Focus", focus))
        }
        Ending::EmbeddedQuestion(slot) => format!("{path}::EmbeddedQuestion({slot})"),
        Ending::EmbeddedQuestionProspective { also } => {
            format!("{path}::EmbeddedQuestionProspective {{ also: {also} }}")
        }
        Ending::PurposeRa(josa) => format!("{path}::PurposeRa({})", text(josa)),
        Ending::NounClause(focus) => format!("{path}::NounClause({})", variant("Focus", focus)),
        Ending::FixedWord(word) => format!("{path}::FixedWord({})", text(word)),
        Ending::FinalizedIfNextFinal(inner) => format!("{path}::FinalizedIfNextFinal(&{})", ending(inner)),
        Ending::EmbeddedQuestionTail(slot) => format!("{path}::EmbeddedQuestionTail({slot})"),
        Ending::ReasonQuote(adnominal) => format!("{path}::ReasonQuote({adnominal})"),
        Ending::AuxMood(mood, inner) => {
            format!("{path}::AuxMood({}, &{})", variant("AuxMoodName", mood), ending(inner))
        }
        Ending::FinalShade(shade, inner) => {
            format!("{path}::FinalShade({}, &{})", variant("FinalShadeName", shade), ending(inner))
        }
    }
}

fn with(found: &With) -> String {
    match found {
        With::Polite => format!("{CHAIN}::With::Polite"),
        With::NotPolite => format!("{CHAIN}::With::NotPolite"),
        With::NegativeUnlessLexical => format!("{CHAIN}::With::NegativeUnlessLexical"),
        With::StativeAdnominalTense => format!("{CHAIN}::With::StativeAdnominalTense"),
        With::PoliteLocal(slot) => format!("{CHAIN}::With::PoliteLocal({slot})"),
        With::CurrentTense => format!("{CHAIN}::With::CurrentTense"),
        With::SourceTense => format!("{CHAIN}::With::SourceTense"),
        With::PastLocal(slot) => format!("{CHAIN}::With::PastLocal({slot})"),
        With::PastFolded => format!("{CHAIN}::With::PastFolded"),
        With::Polarity(value) => format!("{CHAIN}::With::Polarity({})", variant("Polarity", value)),
        With::Tense(value) => format!("{CHAIN}::With::Tense({})", variant("Tense", value)),
    }
}

fn place(found: &Place) -> String {
    let path = format!("{CHAIN}::Place");
    match found {
        Place::At(index) => format!("{path}::At({index})"),
        Place::Cursor | Place::FunctionLength => format!("{path}::{found:?}"),
        Place::CursorPlus(count) => format!("{path}::CursorPlus({count})"),
        Place::CursorPlusSpan(slot) => format!("{path}::CursorPlusSpan({slot})"),
    }
}

fn note(found: &NoteSpec) -> String {
    format!(
        "{CHAIN}::NoteSpec {{ start: {}, end: {}, label: {} }}",
        place(&found.start),
        place(&found.end),
        text(found.label)
    )
}

fn done_ending(found: &DoneEnding) -> String {
    let path = format!("{CHAIN}::DoneEnding");
    match found {
        DoneEnding::Fresh { ending: inner, rule, plain, withs } => format!(
            "{path}::Fresh {{ ending: {}, rule: {}, plain: {plain}, withs: {} }}",
            ending(inner),
            text(rule),
            list(withs, with)
        ),
        DoneEnding::Ready(slot) => format!("{path}::Ready({slot})"),
    }
}

fn done(found: &Done) -> String {
    format!(
        "{CHAIN}::Done {{ stem: {}, ending: {}, notes: {} }}",
        stem_ref(&found.stem),
        done_ending(&found.ending),
        list(found.notes, note)
    )
}

fn count(found: &Count) -> String {
    match found {
        Count::Fixed(value) => format!("{CHAIN}::Count::Fixed({value})"),
        Count::SpanLen(slot) => format!("{CHAIN}::Count::SpanLen({slot})"),
    }
}

fn edit(found: &EditOp) -> String {
    let path = format!("{CHAIN}::EditOp");
    match found {
        EditOp::Stem(source) => format!("{path}::Stem({})", stem_ref(source)),
        EditOp::Polarity(value) => format!("{path}::Polarity({})", variant("Polarity", value)),
        EditOp::Tense(value) => format!("{path}::Tense({})", variant("Tense", value)),
        EditOp::CompletedAspect => format!("{path}::CompletedAspect"),
        EditOp::Polite(value) => format!("{path}::Polite({value})"),
        EditOp::AllowHearsayCopula(value) => format!("{path}::AllowHearsayCopula({value})"),
        EditOp::AllowBareCopula(value) => format!("{path}::AllowBareCopula({value})"),
        EditOp::HeadIsPotentialLike(value) => format!("{path}::HeadIsPotentialLike({value})"),
        EditOp::Rule(rule, tag) => {
            let rule = match rule {
                RuleId::Text(value) => format!("{CHAIN}::RuleId::Text({})", text(value)),
                RuleId::Const(value) => format!("{CHAIN}::RuleId::Const({})", variant("RuleConst", value)),
            };
            format!("{path}::Rule({rule}, {})", variant("Tag", tag))
        }
        EditOp::Other(value) => format!("{path}::Other({})", text(value)),
    }
}

fn apply(found: &Apply) -> String {
    format!(
        "{CHAIN}::Apply {{ consumed: {}, edits: {}, label: {} }}",
        count(&found.consumed),
        list(found.edits, edit),
        text(found.label)
    )
}

fn region(found: &Region) -> String {
    format!("{CHAIN}::Region {{ lets: {}, result: {} }}", list(found.lets, let_stmt), outcome(&found.result))
}

fn outcome(found: &Outcome) -> String {
    let path = format!("{CHAIN}::Outcome");
    match found {
        Outcome::Done(inner) => format!("{path}::Done({})", done(inner)),
        Outcome::Apply(inner) => format!("{path}::Apply({})", apply(inner)),
        Outcome::Fail => format!("{path}::Fail"),
        Outcome::NoMatch => format!("{path}::NoMatch"),
        Outcome::Pass => format!("{path}::Pass"),
        Outcome::Try(function) => format!("{path}::Try({})", slot_fn("StageFn", function)),
        Outcome::Frame(slot) => format!("{path}::Frame({})", variant("FrameSlot", slot)),
        Outcome::Extern(function) => format!("{path}::Extern({})", slot_fn("ExternFn", function)),
        Outcome::If(branch) => format!(
            "{path}::If(&{CHAIN}::Branch {{ cond: {}, then: {}, otherwise: {} }})",
            boolean(&branch.cond),
            region(&branch.then),
            region(&branch.otherwise)
        ),
    }
}

fn pattern(found: &Pattern) -> String {
    format!("{CHAIN}::Pattern {{ from: {}, items: {}, rest: {} }}", found.from, found.items, found.rest)
}

fn stmt(found: &Stmt) -> String {
    let path = format!("{CHAIN}::Stmt");
    match found {
        Stmt::Bind(shape) => format!("{path}::Bind({})", pattern(shape)),
        Stmt::When(cond) => format!("{path}::When({})", boolean(cond)),
        Stmt::Let(inner) => format!("{path}::Let({})", let_stmt(inner)),
    }
}

fn arm(found: &Arm) -> String {
    format!(
        "{CHAIN}::Arm {{ pattern: {}, guards: {}, lets: {}, result: {} }}",
        pattern(&found.pattern),
        list(found.guards, boolean),
        list(found.lets, let_stmt),
        outcome(&found.result)
    )
}

fn stage(found: &Stage) -> String {
    format!(
        "{CHAIN}::Stage {{ name: {}, pattern: {}, steps: {}, result: {} }}",
        text(found.name),
        pattern(&found.pattern),
        list(found.steps, stmt),
        outcome(&found.result)
    )
}

fn rest(found: &Rest) -> String {
    match found {
        Rest::Direct(result) => format!("{CHAIN}::Rest::Direct({})", outcome(result)),
        Rest::Cases(arms) => format!("{CHAIN}::Rest::Cases({})", list(arms, arm)),
        Rest::Stages(stages) => format!("{CHAIN}::Rest::Stages({})", list(stages, stage)),
    }
}

fn body(found: &Body) -> String {
    format!("{CHAIN}::Body {{ pre: {}, rest: {} }}", list(found.pre, stmt), rest(&found.rest))
}

fn group(found: &ChainGroup) -> String {
    format!(
        "{CHAIN}::ChainGroup {{ id: {}, function: {}, body: {} }}",
        text(found.id),
        text(found.function),
        body(&found.body)
    )
}

pub fn rust_source(groups: &[ChainGroup]) -> String {
    let mut out = format!(
        "use jk_trans_rules_ir::chain_ir as {CHAIN};\nuse jk_trans_rules_ir::rewrite_syntax::token_cond as cond;\nuse jk_trans_rules_ir::table_ir as ir;\n\n#[allow(dead_code)]\npub static RULE_GROUPS: &[{CHAIN}::ChainGroup] = &[\n"
    );
    for found in groups {
        out.push_str(&format!("    {},\n", group(found)));
    }
    out.push_str("];\n");
    out
}

fn ops_var(found: &Var) -> String {
    format!("{OPS}::Var::{found:?}")
}

fn ops_term(found: &chain_ops::Term) -> String {
    match found {
        chain_ops::Term::Empty => format!("{OPS}::Term::Empty"),
        chain_ops::Term::Var(var) => format!("{OPS}::Term::Var({})", ops_var(var)),
        chain_ops::Term::Op(name, inner) => format!("{OPS}::Term::Op({}, {})", text(name), list(inner, ops_term)),
    }
}

fn ops_lhs(found: &Lhs) -> String {
    match found {
        Lhs::Empty => format!("{OPS}::Lhs::Empty"),
        Lhs::Whole => format!("{OPS}::Lhs::Whole"),
        Lhs::Vars(vars) => format!("{OPS}::Lhs::Vars({})", list(vars, ops_var)),
    }
}

fn ops_decl(found: &Decl) -> String {
    format!(
        "{OPS}::Decl {{ line: {}, group: {}, done: {}, lhs: {}, rhs: {} }}",
        found.line,
        text(found.group),
        found.done,
        ops_lhs(&found.lhs),
        list(found.rhs, ops_term)
    )
}

pub fn ops_source(decls: &[Decl]) -> String {
    let rows: Vec<String> = decls.iter().map(|found| format!("    {},\n", ops_decl(found))).collect();
    format!("&[\n{}]\n", rows.concat())
}
