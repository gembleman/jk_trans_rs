use crate::generate_emit;
use crate::rust_ident::EmittedNames;
use crate::rust_text::{RustSplit, list, option_text, text};
use shape_emit::ShapedTable;
use crate::table_index::{RowIndexPlan, SecondIndexPlan, TableIndexPlan, table_index_plan};
use jk_trans_rules_ir::bindings::TableBinding;
use jk_trans_rules_ir::reader::Reader;
use jk_trans_rules_ir::table_index_ir::KeySourceIR;
use jk_trans_rules_ir::form_set::FormSet;
use jk_trans_rules_ir::lexicon_rules::{CollocationEntry, CompoundWord};
use jk_trans_rules_ir::table_data::{LoanGloss, NounHead};
use jk_trans_rules_ir::table_ir::{
    Absorption, AtomIR, BoundaryMark, CaseResult, CellIR, CellShape, ChainFinish, ChainTail, CloseEnding, ColumnIR, CondIR, ConstructionFrame,
    ConstructionMerge, ConstructionRecord,
    CoverForm,
    DeSense, DetachedTail, FallbackEnding, FallbackTail, FixedPhrase, FixedTail, FrameLayer, FrameOutcome, FunctionJosa, Key,
    LayerName,
    NominalWord, Origin, ParticleSense, Pat, PositionIR,
    QuoteForm, QuoteJosa, Realization, ResultIR, RowIR, ScopeJoin, SelectPolicy, StepIR, TableCaps, TableIR, TailEnding, TailForms,
    TailRealization, Tense, TestIR,
};
use jk_trans_rules_ir::table_ir::{KotoWord, NoChainForms, OrphanOutcome, PoliteTail};
use jk_trans_rules_ir::table_ir::CauseSense;

mod affix_results;
pub(crate) mod bake_results;
mod compound_results;
mod data_results;
mod shape_emit;

pub(crate) const TABLES_STATIC: &str = "LOOKUP_TABLES";
pub(crate) const INDEXES_STATIC: &str = "LOOKUP_INDEXES";
const INDEX: &str = "index_ir";
const IR: &str = "ir";
const COND: &str = "cond";
const COND_NO_SYMBOL: u32 = jk_trans_rules_ir::rewrite_syntax::token_cond::NO_SYMBOL;
const SCHEMA: &str = "schema";

thread_local! {
    static EMITTED_SYMBOLS: std::cell::RefCell<std::collections::HashMap<String, u32>> = Default::default();
}

pub(crate) fn install_emitted_symbols(texts: &[&str]) {
    let index = texts.iter().enumerate().map(|(id, text)| ((*text).to_owned(), id as u32)).collect();
    EMITTED_SYMBOLS.with(|symbols| *symbols.borrow_mut() = index);
}

fn emitted_symbol(pat: &Pat) -> u32 {
    if pat.has_symbol() {
        return pat.sym;
    }
    EMITTED_SYMBOLS.with(|symbols| symbols.borrow().get(pat.text).copied().unwrap_or(COND_NO_SYMBOL))
}

pub(crate) fn form_set(set: FormSet) -> String {
    format!("jk_trans_rules_ir::form_set::FormSet::from_bits({:#x})", set.bits())
}

fn origin(origin: &Origin) -> String {
    format!("{IR}::Origin {{ file: {}, line: {}, column: {} }}", text(origin.file), origin.line, origin.column)
}

fn field_key(key: Key) -> String {
    match key {
        Key::Text(text_key) => format!("{COND}::Key::Text({COND}::TextKey::{text_key:?})"),
        predicate_key => format!("{COND}::Key::{predicate_key:?}"),
    }
}

fn atom(atom: &AtomIR) -> String {
    let test = match atom.test {
        TestIR::Field { key, patterns } => {
            let pattern = |pat: &Pat| {
                format!(
                    "{COND}::Pat {{ text: {}, mode: {COND}::PatMode::{:?}, sym: {} }}",
                    text(pat.text),
                    pat.mode,
                    emitted_symbol(pat)
                )
            };
            format!("{IR}::TestIR::Field {{ key: {}, patterns: {} }}", field_key(key), list(patterns, pattern))
        }
        TestIR::Contains { key, texts } => {
            format!("{IR}::TestIR::Contains {{ key: {COND}::TextKey::{key:?}, texts: {} }}", list(texts, |value| text(value)))
        }
        TestIR::Form(set) => format!("{IR}::TestIR::Form({})", form_set(set)),
        TestIR::Class { key, mask, set, min, max, span } => {
            let span = match span {
                Some(slice) => format!("Some({COND}::CharSlice {{ from: {:?}, to: {:?} }})", slice.from, slice.to),
                None => "None".to_owned(),
            };
            format!(
                "{IR}::TestIR::Class {{ key: {COND}::TextKey::{key:?}, mask: {mask}, set: {}, min: {min}, max: {max}, span: {span} }}",
                text(set)
            )
        }
        TestIR::NoToken => format!("{IR}::TestIR::NoToken"),
        TestIR::Fact(value) => format!("{IR}::TestIR::Fact({})", generate_emit::enum_value(&value)),
    };
    format!("{IR}::AtomIR {{ negated: {}, test: {test} }}", atom.negated)
}

pub(crate) fn cond(cond: &CondIR) -> String {
    let term = |term: &&[AtomIR]| list(term, atom);
    format!("{IR}::CondIR {{ terms: {} }}", list(cond.terms, term))
}

fn position(position: &PositionIR) -> String {
    format!("{IR}::PositionIR {{ cond: {}, adjacent: {} }}", cond(&position.cond), position.adjacent)
}

fn step(step: &StepIR) -> String {
    let join = match step.join {
        Some(join) => format!(
            "Some({IR}::JoinIR {{ mode: {IR}::JoinMode::{:?}, texts: {} }})",
            join.mode,
            list(join.texts, |value| text(value))
        ),
        None => "None".to_string(),
    };
    format!(
        "{IR}::StepIR {{ cond: {}, min: {}, max: {}, peek: {}, adjacent: {}, join: {join}, mark: {} }}",
        cond(&step.cond),
        step.min,
        step.max,
        step.peek,
        step.adjacent,
        boundary_mark(step.mark)
    )
}

fn boundary_mark(mark: Option<BoundaryMark>) -> String {
    let path = format!("{IR}::BoundaryMark");
    match mark {
        None => "None".to_string(),
        Some(BoundaryMark::ContentEnd) => format!("Some({path}::ContentEnd)"),
        Some(BoundaryMark::InsideFunction) => format!("Some({path}::InsideFunction)"),
        Some(BoundaryMark::Adjacent) => format!("Some({path}::Adjacent)"),
        Some(BoundaryMark::Separated) => format!("Some({path}::Separated)"),
        Some(BoundaryMark::SegmentStart(None)) => format!("Some({path}::SegmentStart(None))"),
        Some(BoundaryMark::SegmentStart(Some(kind))) => {
            format!("Some({path}::SegmentStart(Some({SCHEMA}::SegKind::{kind:?})))")
        }
        Some(BoundaryMark::CueBefore(cue)) => format!("Some({path}::CueBefore({SCHEMA}::SentenceCue::{cue:?}))"),
        Some(BoundaryMark::NoCueBefore(cue)) => format!("Some({path}::NoCueBefore({SCHEMA}::SentenceCue::{cue:?}))"),
    }
}

fn cell(cell: &CellIR) -> String {
    match cell {
        CellIR::Free => format!("{IR}::CellIR::Free"),
        CellIR::Surface(surfaces) => format!("{IR}::CellIR::Surface({})", list(surfaces, |surface| text(surface))),
        CellIR::Sequence(positions) => format!("{IR}::CellIR::Sequence({})", list(positions, position)),
        CellIR::Window(steps) => format!("{IR}::CellIR::Window({})", list(steps, step)),
        CellIR::Token(found) => format!("{IR}::CellIR::Token({})", cond(found)),
        CellIR::Chain(quantifier, found) => format!("{IR}::CellIR::Chain({IR}::Quantifier::{quantifier:?}, {})", cond(found)),
        CellIR::Frames(elems) => format!("{IR}::CellIR::Frames({})", list(elems, generate_emit::elem)),
        CellIR::Enum(values) => format!("{IR}::CellIR::Enum({})", list(values, generate_emit::enum_value)),
        CellIR::Facts(found) => format!("{IR}::CellIR::Facts({})", cond(found)),
    }
}

fn case_result(found: &CaseResult) -> String {
    let path = format!("{IR}::CaseResult");
    match found {
        CaseResult::NoChange => format!("{path}::NoChange"),
        CaseResult::Role { role, realize } => {
            let realize = match realize {
                Some(found) => format!("Some({SCHEMA}::VerbRealize::{found:?})"),
                None => "None".to_string(),
            };
            format!("{path}::Role {{ role: {SCHEMA}::CaseRole::{role:?}, realize: {realize} }}")
        }
    }
}

fn tail_ending(ending: &TailEnding) -> String {
    let path = format!("{IR}::TailEnding");
    match ending {
        TailEnding::NoNi(particle) => format!("{path}::NoNi({IR}::Particle::{particle:?})"),
        TailEnding::Than(particle, mode) => format!("{path}::Than({IR}::Particle::{particle:?}, {IR}::ThanMode::{mode:?})"),
        TailEnding::Nante => format!("{path}::Nante"),
        TailEnding::Relation(relation) => format!("{path}::Relation({IR}::RelationName::{relation:?})"),
    }
}

fn scope_join(join: &ScopeJoin) -> String {
    let path = format!("{IR}::ScopeJoin");
    match join {
        ScopeJoin::Join(op) => format!("{path}::Join({IR}::OpId({}))", op.0),
        ScopeJoin::AbsorbNeg(op) => format!("{path}::AbsorbNeg({IR}::OpId({}))", op.0),
    }
}

fn realization(found: &Realization) -> String {
    let path = format!("{IR}::Realization");
    match found {
        Realization::Attached { with_coda, without_coda } => {
            format!("{path}::Attached {{ with_coda: {}, without_coda: {} }}", text(with_coda), text(without_coda))
        }
        Realization::Word(word) => format!("{path}::Word({})", text(word)),
    }
}

fn cover_form(found: &CoverForm) -> String {
    let path = format!("{IR}::CoverForm");
    match found {
        CoverForm::Sound => format!("{path}::Sound"),
        CoverForm::Absorbed => format!("{path}::Absorbed"),
        CoverForm::Realized(realized) => format!("{path}::Realized({})", realization(realized)),
    }
}

fn orphan_outcome(found: &OrphanOutcome) -> String {
    let path = format!("{IR}::OrphanOutcome");
    match found {
        OrphanOutcome::Defer => format!("{path}::Defer"),
        OrphanOutcome::Realized(realized) => format!("{path}::Realized({})", realization(realized)),
    }
}

fn tail_realization(found: &TailRealization) -> String {
    let path = format!("{IR}::TailRealization");
    match found {
        TailRealization::Attach { with_coda, without_coda } => {
            format!("{path}::Attach {{ with_coda: {}, without_coda: {} }}", text(with_coda), text(without_coda))
        }
        TailRealization::Replace(word) => format!("{path}::Replace({})", text(word)),
    }
}

fn detached_tail(found: &DetachedTail) -> String {
    let path = format!("{IR}::DetachedTail");
    match found {
        DetachedTail::Forms(spoken) => format!("{path}::Forms({})", tail_forms(spoken)),
        DetachedTail::Formal { spoken, formal } => {
            format!("{path}::Formal {{ spoken: {}, formal: {} }}", tail_forms(spoken), tail_forms(formal))
        }
        DetachedTail::Asked { spoken, formal, asked } => format!(
            "{path}::Asked {{ spoken: {}, formal: {}, asked: {} }}",
            tail_forms(spoken),
            tail_forms(formal),
            tail_forms(asked)
        ),
        DetachedTail::Relation(relation) => format!("{path}::Relation({IR}::RelationName::{relation:?})"),
    }
}

fn fallback_ending(ending: &FallbackEnding) -> String {
    let path = format!("{IR}::FallbackEnding");
    match ending {
        FallbackEnding::Relation(relation) => format!("{path}::Relation({IR}::RelationName::{relation:?})"),
        other => format!("{path}::{other:?}"),
    }
}

fn fallback_tail(found: &FallbackTail) -> String {
    format!(
        "{IR}::FallbackTail {{ ending: {}, tense: {SCHEMA}::Tense::{:?}, polarity: {SCHEMA}::Polarity::{:?}, \
         politeness: {IR}::Politeness::{:?}, aux: {IR}::TailAux::{:?} }}",
        fallback_ending(&found.ending),
        found.tense,
        found.polarity,
        found.politeness,
        found.aux
    )
}

fn layers(layers: &[LayerName]) -> String {
    list(layers, |layer| format!("{IR}::LayerName::{layer:?}"))
}

fn chain_finish(found: &ChainFinish) -> String {
    let source = match found.source {
        Some(flag) => format!("Some({SCHEMA}::TypedFlag::{flag:?})"),
        None => "None".to_string(),
    };
    format!(
        "{IR}::ChainFinish {{ frames: {}, source: {source}, politeness: {IR}::Politeness::{:?}, \
         polarity: {IR}::PolarityPolicy::{:?}, layers: {} }}",
        list(found.frames, generate_emit::elem),
        found.politeness,
        found.polarity,
        layers(found.layers)
    )
}

fn chain_tail(found: &ChainTail) -> String {
    let path = format!("{IR}::ChainTail");
    match found {
        ChainTail::Finish(finish) => format!("{path}::Finish({})", chain_finish(finish)),
        ChainTail::Continue { layers: names, peek } => {
            format!("{path}::Continue {{ layers: {}, peek: {peek} }}", layers(names))
        }
    }
}

fn frame_layer(found: &FrameLayer) -> String {
    match found {
        FrameLayer::Phrase { join, text: phrase, kind } => format!(
            "{IR}::FrameLayer::Phrase {{ join: {SCHEMA}::TailJoin::{join:?}, text: {}, kind: {SCHEMA}::PredKind::{kind:?} }}",
            text(phrase)
        ),
        FrameLayer::NegateCopula { join, text: phrase, kind } => format!(
            "{IR}::FrameLayer::NegateCopula {{ join: {SCHEMA}::TailJoin::{join:?}, text: {}, kind: {SCHEMA}::PredKind::{kind:?} }}",
            text(phrase)
        ),
        FrameLayer::Progressive => format!("{IR}::FrameLayer::Progressive"),
    }
}

fn close_ending(found: CloseEnding) -> String {
    match found {
        CloseEnding::Frames(elems) => format!("{IR}::CloseEnding::Frames({})", list(elems, generate_emit::elem)),
        CloseEnding::Relation(relation) => format!("{IR}::CloseEnding::Relation({IR}::ClauseRel::{relation:?})"),
    }
}

fn close_tense(found: Option<Tense>) -> String {
    match found {
        Some(tense) => format!("Some({SCHEMA}::Tense::{tense:?})"),
        None => "None".to_string(),
    }
}

fn frame_outcome(found: &FrameOutcome) -> String {
    match found {
        FrameOutcome::Layer { layer, regular, past_folded } => format!(
            "{IR}::FrameOutcome::Layer {{ layer: {}, regular: {regular}, past_folded: {past_folded} }}",
            frame_layer(layer)
        ),
        FrameOutcome::Close { ending, tense, fold_tense } => format!(
            "{IR}::FrameOutcome::Close {{ ending: {}, tense: {}, fold_tense: {fold_tense} }}",
            close_ending(*ending),
            close_tense(*tense)
        ),
    }
}

fn construction_frame(found: &ConstructionFrame) -> String {
    format!("{IR}::ConstructionFrame {{ outcome: {}, trace: {} }}", frame_outcome(&found.outcome), text(found.trace))
}

fn construction_merge(found: &ConstructionMerge) -> String {
    let record = match found.record {
        Some(ConstructionRecord::Fixed(record)) => {
            format!("Some({IR}::ConstructionRecord::Fixed({SCHEMA}::MergeRecord::{record:?}))")
        }
        Some(ConstructionRecord::CompoundTail(ending)) => {
            format!("Some({IR}::ConstructionRecord::CompoundTail({IR}::FrameName::{ending:?}))")
        }
        None => "None".to_string(),
    };
    let absorbs = match found.absorbs {
        Some(Absorption { consumed, replacement }) => format!(
            "Some({IR}::Absorption {{ consumed: {IR}::OpId({}), replacement: {IR}::OpId({}) }})",
            consumed.0, replacement.0
        ),
        None => "None".to_string(),
    };
    format!("{IR}::ConstructionMerge {{ segments: {}, record: {record}, absorbs: {absorbs} }}", found.segments)
}

fn quote_josa(josa: &QuoteJosa) -> String {
    format!(
        "{IR}::QuoteJosa {{ with_coda: {}, without_coda: {}, open_with_coda: {}, open_without_coda: {} }}",
        text(josa.with_coda),
        text(josa.without_coda),
        text(josa.open_with_coda),
        text(josa.open_without_coda)
    )
}

fn quote_form(found: &QuoteForm) -> String {
    let path = format!("{IR}::QuoteForm");
    match found {
        QuoteForm::Josa(josa) => format!("{path}::Josa(&{})", quote_josa(josa)),
        QuoteForm::Attached { with_coda, without_coda } => {
            format!("{path}::Attached {{ with_coda: {}, without_coda: {} }}", text(with_coda), text(without_coda))
        }
        QuoteForm::Word(word) => format!("{path}::Word({})", text(word)),
        QuoteForm::Marker => format!("{path}::Marker"),
    }
}

fn particle_sense(found: &ParticleSense) -> String {
    let path = format!("{IR}::ParticleSense");
    match found {
        ParticleSense::Kind(kind) => format!("{path}::Kind({SCHEMA}::ParticleSenseKind::{kind:?})"),
        ParticleSense::Text(value) => format!("{path}::Text({})", text(value)),
        ParticleSense::Enumerate { with_coda, without_coda } => {
            format!("{path}::Enumerate {{ with_coda: {}, without_coda: {} }}", text(with_coda), text(without_coda))
        }
        ParticleSense::DativeOfBase => format!("{path}::DativeOfBase"),
    }
}

fn de_sense(found: &DeSense) -> String {
    match found {
        DeSense::Found(sense) => format!("{IR}::DeSense::Found({})", particle_sense(sense)),
        DeSense::Reject => format!("{IR}::DeSense::Reject"),
    }
}

fn cause_sense(found: &CauseSense) -> String {
    match found {
        CauseSense::Found(kind, polite) => {
            let kind = format!("{SCHEMA}::CauseKind::{kind:?}");
            let polite = format!("{SCHEMA}::CausePoliteness::{polite:?}");
            format!("{IR}::CauseSense::Found({kind}, {polite})")
        }
        CauseSense::Reject => format!("{IR}::CauseSense::Reject"),
    }
}

table_records!(emit_records);

fn collocation_entry(found: &CollocationEntry) -> String {
    const PATH: &str = "jk_trans_rules_ir::lexicon_rules";
    format!(
        "{PATH}::CollocationEntry {{ mark: {PATH}::CollocationMark::{:?}, phrase: {}, passive: {}, causative: {}, causative_passive: {}, conj: {PATH}::CollocationConj::{:?} }}",
        found.mark,
        text(found.phrase),
        text(found.passive),
        text(found.causative),
        text(found.causative_passive),
        found.conj
    )
}

fn result(result: &ResultIR) -> String {
    match result {
        ResultIR::FixedTail(found) => format!("{IR}::ResultIR::FixedTail({})", fixed_tail(found)),
        ResultIR::FixedPhrase(found) => format!("{IR}::ResultIR::FixedPhrase({})", fixed_phrase(found)),
        ResultIR::NominalWord(found) => format!("{IR}::ResultIR::NominalWord({})", nominal_word(found)),
        ResultIR::FollowFrame(found) => format!("{IR}::ResultIR::FollowFrame({})", data_results::follow_frame(found)),
        ResultIR::NounHead(found) => format!("{IR}::ResultIR::NounHead({})", noun_head(found)),
        ResultIR::LoanGloss(found) => format!("{IR}::ResultIR::LoanGloss({})", loan_gloss(found)),
        ResultIR::SinoSuffix(found) => format!("{IR}::ResultIR::SinoSuffix({})", affix_results::sino_suffix(found)),
        ResultIR::LoanRule(found) => format!("{IR}::ResultIR::LoanRule({})", affix_results::loan_rule(found)),
        ResultIR::Collocation(found) => format!("{IR}::ResultIR::Collocation({})", collocation_entry(found)),
        ResultIR::CompoundWord(found) => format!("{IR}::ResultIR::CompoundWord({})", compound_word(found)),
        ResultIR::ClassShift(found) => format!("{IR}::ResultIR::ClassShift({})", bake_results::class_shift(found)),
        ResultIR::FunctionJosa(found) => format!("{IR}::ResultIR::FunctionJosa({})", function_josa(found)),
        ResultIR::PredicateRole(role) => format!("{IR}::ResultIR::PredicateRole({SCHEMA}::PredicateRole::{role:?})"),
        ResultIR::QuoteForm(found) => format!("{IR}::ResultIR::QuoteForm({})", quote_form(found)),
        ResultIR::CoverForm(found) => format!("{IR}::ResultIR::CoverForm({})", cover_form(found)),
        ResultIR::OrphanOutcome(found) => format!("{IR}::ResultIR::OrphanOutcome({})", orphan_outcome(found)),
        ResultIR::DetachedTail(found) => format!("{IR}::ResultIR::DetachedTail(&{})", detached_tail(found)),
        ResultIR::ParticleMood(mood) => {
            format!("{IR}::ResultIR::ParticleMood({SCHEMA}::ParticleMood::{mood:?})")
        }
        ResultIR::ParticleSense(found) => format!("{IR}::ResultIR::ParticleSense({})", particle_sense(found)),
        ResultIR::DeSense(found) => format!("{IR}::ResultIR::DeSense({})", de_sense(found)),
        ResultIR::BaseRole(role) => format!("{IR}::ResultIR::BaseRole({SCHEMA}::BaseRole::{role:?})"),
        ResultIR::FromSense(sense) => format!("{IR}::ResultIR::FromSense({SCHEMA}::FromSense::{sense:?})"),
        ResultIR::DeKind(kind) => format!("{IR}::ResultIR::DeKind({SCHEMA}::DeKind::{kind:?})"),
        ResultIR::DeDefault(default) => format!("{IR}::ResultIR::DeDefault({SCHEMA}::DeDefault::{default:?})"),
        ResultIR::DeFinish(finish) => format!("{IR}::ResultIR::DeFinish({SCHEMA}::DeFinish::{finish:?})"),
        ResultIR::GenitivePair(found) => format!("{IR}::ResultIR::GenitivePair({SCHEMA}::GenitivePair::{found:?})"),
        ResultIR::GenitiveDrop(found) => format!("{IR}::ResultIR::GenitiveDrop({SCHEMA}::GenitiveDrop::{found:?})"),
        ResultIR::CompoundGate(found) => format!("{IR}::ResultIR::CompoundGate({SCHEMA}::CompoundGate::{found:?})"),
        ResultIR::KotoHead(found) => format!("{IR}::ResultIR::KotoHead({SCHEMA}::KotoHead::{found:?})"),
        ResultIR::KotoOutcome(found) => format!("{IR}::ResultIR::KotoOutcome({SCHEMA}::KotoOutcome::{found:?})"),
        ResultIR::KotoWord(found) => format!("{IR}::ResultIR::KotoWord({})", koto_word(found)),
        ResultIR::PoliteTail(found) => format!("{IR}::ResultIR::PoliteTail({})", polite_tail(found)),
        ResultIR::TameRole(found) => format!("{IR}::ResultIR::TameRole({SCHEMA}::TameRole::{found:?})"),
        ResultIR::DeMoHeadKind(found) => format!("{IR}::ResultIR::DeMoHeadKind({SCHEMA}::DeMoHeadKind::{found:?})"),
        ResultIR::Connective(found) => format!("{IR}::ResultIR::Connective({SCHEMA}::Connective::{found:?})"),
        ResultIR::Truth(found) => format!("{IR}::ResultIR::Truth({SCHEMA}::Truth::{found:?})"),
        ResultIR::HostForm(found) => format!("{IR}::ResultIR::HostForm({SCHEMA}::HostForm::{found:?})"),
        ResultIR::ResultCausation(found) => {
            format!("{IR}::ResultIR::ResultCausation({SCHEMA}::ResultCausation::{found:?})")
        }
        ResultIR::Particle(found) => {
            format!("{IR}::ResultIR::Particle({SCHEMA}::Particle::{found:?})")
        }
        ResultIR::CauseSense(found) => {
            format!("{IR}::ResultIR::CauseSense({})", cause_sense(found))
        }
        ResultIR::CaseResult(found) => format!("{IR}::ResultIR::CaseResult({})", case_result(found)),
        ResultIR::ChainTail(found) => format!("{IR}::ResultIR::ChainTail({})", chain_tail(found)),
        ResultIR::ConstructionFrame(found) => {
            format!("{IR}::ResultIR::ConstructionFrame({})", construction_frame(found))
        }
        ResultIR::ConstructionMerge(found) => {
            format!("{IR}::ResultIR::ConstructionMerge({})", construction_merge(found))
        }
        ResultIR::FallbackTail(found) => format!("{IR}::ResultIR::FallbackTail({})", fallback_tail(found)),
        ResultIR::TailEnding(ending) => format!("{IR}::ResultIR::TailEnding({})", tail_ending(ending)),
        ResultIR::ScopeJoin(join) => format!("{IR}::ResultIR::ScopeJoin({})", scope_join(join)),
        ResultIR::Ops(ops) => format!("{IR}::ResultIR::Ops({})", list(ops, |op| format!("{IR}::OpId({})", op.0))),
        ResultIR::Realization(found) => format!("{IR}::ResultIR::Realization({})", realization(found)),
        ResultIR::TailRealization(found) => format!("{IR}::ResultIR::TailRealization({})", tail_realization(found)),
        ResultIR::NoChainForms(found) => {
            format!("{IR}::ResultIR::NoChainForms({})", no_chain_forms(found))
        }
        ResultIR::PoliteCloseForm(found) => {
            format!("{IR}::ResultIR::PoliteCloseForm({SCHEMA}::PoliteCloseForm::{found:?})")
        }
        ResultIR::PoliteTense(polite, tense) => format!(
            "{IR}::ResultIR::PoliteTense({IR}::Politeness::{polite:?}, {SCHEMA}::Tense::{tense:?})"
        ),
        ResultIR::CompoundParticle(found) => {
            format!("{IR}::ResultIR::CompoundParticle(&{})", compound_results::compound_particle(found))
        }
    }
}

fn row(row: &RowIR) -> String {
    format!(
        "{IR}::RowIR {{\n        id: {},\n        origin: {},\n        group: {},\n        cells: {},\n        result: {},\n    }}",
        text(row.id),
        origin(&row.origin),
        row.group,
        list(row.cells, cell),
        result(&row.result)
    )
}

pub(crate) fn row_content(found: &RowIR) -> String {
    format!("{}\n{}", list(found.cells, cell), result(&found.result))
}

pub(crate) fn header_content(found: &TableIR) -> String {
    let columns = list(found.columns, column);
    let policies = list(found.policies, policy);
    format!("{columns}\n{policies}\n{:?} {:?}", found.result_type, found.caps)
}

fn column(column: &ColumnIR) -> String {
    let shape = match column.shape {
        CellShape::OptionalToken { after } => format!("{IR}::CellShape::OptionalToken {{ after: {after} }}"),
        CellShape::Enum(kind) => format!("{IR}::CellShape::Enum({SCHEMA}::EnumKind::{})", kind.name()),
        CellShape::Facts(kind) => format!("{IR}::CellShape::Facts({SCHEMA}::EnumKind::{})", kind.name()),
        CellShape::DerivedEnum { kind, after } => {
            format!("{IR}::CellShape::DerivedEnum {{ kind: {SCHEMA}::EnumKind::{}, after: {after} }}", kind.name())
        }
        CellShape::TextKey(mode) => format!("{IR}::CellShape::TextKey({IR}::KeyMode::{})", mode.name()),
        other => format!("{IR}::CellShape::{other:?}"),
    };
    format!("{IR}::ColumnIR {{ name: {}, role: {IR}::ColumnRole::{:?}, shape: {shape} }}", text(column.name), column.role)
}

fn policy(policy: &SelectPolicy) -> String {
    match policy {
        SelectPolicy::LongestTokens { column } => format!("{IR}::SelectPolicy::LongestTokens {{ column: {column} }}"),
        SelectPolicy::Sections { order } => {
            format!("{IR}::SelectPolicy::Sections {{ order: {} }}", list(order, |index| index.to_string()))
        }
        SelectPolicy::GroupOrder => format!("{IR}::SelectPolicy::GroupOrder"),
        SelectPolicy::HostOrder { column } => format!("{IR}::SelectPolicy::HostOrder {{ column: {column} }}"),
        SelectPolicy::FileOrder => format!("{IR}::SelectPolicy::FileOrder"),
        SelectPolicy::Unique => format!("{IR}::SelectPolicy::Unique"),
    }
}

fn caps(caps: TableCaps) -> String {
    format!("{IR}::TableCaps {{ gaps: {}, marks: {} }}", caps.gaps, caps.marks)
}

fn table(table: &TableIR) -> String {
    let rows: Vec<String> = table.rows.iter().map(|found| format!("    {}", row(found))).collect();
    format!(
        "{IR}::TableIR {{\n    id: {},\n    origin: {},\n    columns: {},\n    result_type: {IR}::ResultType::{:?},\n    policies: {},\n    caps: {},\n    rows: &[\n{}\n    ],\n}}",
        text(table.id),
        origin(&table.origin),
        list(table.columns, column),
        table.result_type,
        list(table.policies, policy),
        caps(table.caps),
        rows.join(",\n")
    )
}

fn row_numbers(rows: &[usize]) -> String {
    list(rows, |row| row.to_string())
}

fn key_source(source: KeySourceIR) -> String {
    let path = format!("{INDEX}::KeySourceIR");
    let path_mode = INDEX;
    match source {
        KeySourceIR::SurfaceRun => format!("{path}::SurfaceRun"),
        KeySourceIR::Token(key) => format!("{path}::Token({COND}::TextKey::{key:?})"),
        KeySourceIR::FirstToken(key) => format!("{path}::FirstToken({COND}::TextKey::{key:?})"),
        KeySourceIR::FactsLemma => format!("{path}::FactsLemma"),
        KeySourceIR::Text(mode) => format!("{path}::Text({path_mode}::KeyMode::{})", mode.name()),
    }
}

fn bucket_list(buckets: &[(&str, Vec<usize>)]) -> (String, Vec<usize>) {
    let mut flat: Vec<usize> = Vec::new();
    let mut listed = Vec::new();
    for (key, rows) in buckets {
        listed.push(format!(
            "{INDEX}::KeyBucketIR {{ key: {}, start: {}, len: {} }}",
            text(key),
            flat.len(),
            rows.len()
        ));
        flat.extend_from_slice(rows);
    }
    (listed.join(", "), flat)
}

fn second_index(second: &SecondIndexPlan) -> String {
    let (buckets, flat) = bucket_list(&second.buckets);
    format!(
        "Some({INDEX}::SecondIndexIR {{ key: {COND}::TextKey::{:?}, buckets: &[{buckets}], rows: {} }})",
        second.key,
        row_numbers(&flat)
    )
}

fn row_index(index: &RowIndexPlan) -> String {
    let (buckets, flat) = bucket_list(&index.buckets);
    let second = index.second.as_ref().map_or("None".to_owned(), second_index);
    format!(
        "{INDEX}::RowIndexIR {{ column: {}, source: {}, buckets: &[{buckets}], rows: {}, always: {}, second: {second} }}",
        index.column,
        key_source(index.source),
        row_numbers(&flat),
        row_numbers(&index.always)
    )
}

fn table_index(plan: &TableIndexPlan) -> String {
    let rows = match &plan.rows {
        Some(index) => format!("Some({})", row_index(index)),
        None => "None".to_owned(),
    };
    let unique = list(&plan.unique, |(key, row)| format!("({}, {row})", text(key)));
    format!("{INDEX}::TableIndexIR {{ rows: {rows}, unique: {unique} }}")
}

pub(crate) fn skeleton_names() -> EmittedNames {
    shape_emit::skeleton_names()
}

pub fn rust_source(tables: &[TableIR], shapes: &[String]) -> Result<RustSplit, String> {
    assert_eq!(tables.len(), shapes.len(), "every table carries the name of its shape");
    let bindings: Vec<TableBinding> = tables.iter().map(TableBinding::of).collect();
    let shaped: Vec<ShapedTable> =
        shapes.iter().zip(&bindings).map(|(shape, binding)| ShapedTable { shape, binding }).collect();
    let mut data = format!(
        "use jk_trans_rules_ir::generate_schema as {SCHEMA};\nuse jk_trans_rules_ir::rewrite_syntax::token_cond as {COND};\nuse jk_trans_rules_ir::table_ir as {IR};\nuse jk_trans_rules_ir::table_index_ir as {INDEX};\n\n#[allow(dead_code)]\npub static {TABLES_STATIC}: &[{IR}::TableIR] = &[\n"
    );
    for found in tables {
        data.push_str(&table(found));
        data.push_str(",\n");
    }
    data.push_str("];\n");
    data.push_str(&format!("#[allow(dead_code)]\npub static {INDEXES_STATIC}: &[{INDEX}::TableIndexIR] = &[\n"));
    for found in tables {
        data.push_str(&format!("    {},\n", table_index(&table_index_plan(found))));
    }
    data.push_str("];\n");
    let mut skeleton = shape_emit::SKELETON_PRELUDE.to_owned();
    let place = |id: &str| {
        let declared = tables.iter().find(|table| table.id == id).map(|table| table.origin);
        declared.map_or_else(
            || Reader::Tables.root().to_owned(),
            |origin| format!("{}:{}:{}", origin.file, origin.line, origin.column),
        )
    };
    for (index, found) in shaped.iter().enumerate() {
        let located = |reason: String| format!("{}: {reason}", place(&found.binding.id));
        skeleton.push_str(&shape_emit::handle_const(found, index).map_err(located)?);
        if !found.binding.tail_rows.is_empty() {
            skeleton.push_str(&shape_emit::tail_row_module(found).map_err(located)?);
        }
    }
    skeleton.push_str(&shape_emit::tail_family_module(&shaped, &place)?);
    skeleton.push_str(&shape_emit::shape_section(&shaped)?);
    Ok(RustSplit { skeleton, data })
}
