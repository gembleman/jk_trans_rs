use std::borrow::Cow;
use std::cell::{Cell, OnceCell};
use std::sync::LazyLock;

use jk_trans_rules_ir::generate_ir::fixed::{
    Arm, ArgValue, Branch, BridgeArg, Cond, FrameElem, FramesAlt, FramesMatch, Leave, MAX_CALL_ARGS, Outcome,
    PayloadPat, RegisterArg, Row, StemExpr, Subject, Suffix, Table, TableCall, TenseArg, TextExpr,
};
use jk_trans_rules_ir::generate_schema::{self as schema, Bridge, EnumValue, FrameTag, StemPred, TextOp, TypedFlag};

use crate::conjugate::{Humble, NegKind, PredKind, PredOp, ProgressiveStandIn, Stem};
use crate::hangul;
use crate::semantic_class::{SemClass, ends_with_class};

use super::generate::{
    Gen, copula_gen, copula_past_stem, embedded_question_text, head_tail, hosted_copula_negative,
    hosted_copula_positive, lead_at_tense, negated_copula_assembly, negative_noun_clause,
    noun_clause_or_head_tail, not_that, sequence_then, tailed, word_tail,
};
use super::generate_entry::{Arg, EndingEntry, PredicateEntry};
use super::stage_counts;
use super::generate_ir_static::{
    CopulaBasicIn, CopulaNegativeCoreIn, CopulaNegativeDeclarativeIn, CopulaNegativeGeneralIn,
    CopulaNegativeWrapIn, CopulaNotThatIn, CopulaQuoteIn, CopulaSpecialIn, FinalTextIn, FocusAfterIn, GENERATE_TABLES,
    HeadCopulaIn, LeadBodyIn, LeadFinalIn, LeadRelationIn, NotThatBodyIn, NounClauseTailIn, callee,
};
use super::inflection::{
    Register, Tense, declarative_plain_text, ends_with_gyeot, ends_with_ss_coda, is_negated_iss_aux,
    quotative_declarative_plain,
    realize_adnominal,
};
use super::ir::{
    ReasonClose,
    AdnTense, FinalMood, FixedMode, Frame as F, ModalKind, NomKind, Particle, QuoteMood, Rel, SplitNext,
    Typed,
};

pub type Lead<'f> = (String, &'f [F]);

macro_rules! schema_enum_value {
    ($name:ident, $ty:ident { $($variant:ident),+ $(,)? }) => {
        fn $name(value: $ty) -> EnumValue {
            EnumValue::of(match value {
                $($ty::$variant => schema::$ty::$variant),+
            })
        }
    };
    ($name:ident, $of:ident, $ty:ident { $($variant:ident),+ $(,)? }) => {
        impl From<$ty> for schema::$ty {
            fn from(value: $ty) -> schema::$ty {
                match value {
                    $($ty::$variant => schema::$ty::$variant),+
                }
            }
        }

        fn $name(value: $ty) -> EnumValue {
            EnumValue::of(schema::$ty::from(value))
        }

        fn $of(value: EnumValue) -> Option<$ty> {
            [$($ty::$variant),+].into_iter().find(|kind| $name(*kind) == value)
        }
    };
}

const ARG_KINDS_CHECKED: &str = "call argument kinds and arity are checked at build time";
const PAYLOAD_ARITY_CHECKED: &str = "frame payload arity is checked at build time";
const CLASS_NAME_CHECKED: &str = "ends_class names a declared class, checked when the generate rules are lowered";

fn enter_lead<'f, 's, E: PredicateEntry<'f, 's>>(entry: E, g: &Gen<'_>) -> Option<Lead<'f>> {
    let args = entry.args();
    let table = &GENERATE_TABLES[E::TABLE];
    let (call, row, remainder) = select_committed(table, g, args.as_ref())?;
    commit_lead(table, &call, row, remainder)
}

fn enter_text<'f, 's, E: EndingEntry<'f, 's>>(entry: E, g: &Gen<'_>) -> Option<String> {
    let args = entry.args();
    let table = &GENERATE_TABLES[E::TABLE];
    let (call, row, _) = select_committed(table, g, args.as_ref())?;
    commit_text(table, &call, row)
}

pub fn lead_final<'f>(g: &Gen<'_>, frames: &'f [F]) -> Option<Lead<'f>> {
    enter_lead(LeadFinalIn { frames }, g)
}

pub fn lead_body<'f>(g: &Gen<'_>, frames: &'f [F]) -> Option<Lead<'f>> {
    enter_lead(LeadBodyIn { frames }, g)
}

pub fn not_that_body<'f>(g: &Gen<'_>, rest: &'f [F]) -> Option<Lead<'f>> {
    enter_lead(NotThatBodyIn { rest }, g)
}

pub fn lead_relation<'f>(g: &Gen<'_>, relation: Rel, rest: &'f [F]) -> Option<Lead<'f>> {
    enter_lead(LeadRelationIn { relation: schema::Rel::from(relation), rest }, g)
}

pub fn final_text(
    stem: &Stem,
    frame: &F,
    wh_head: bool,
    register: Register,
    tense: Tense,
) -> Option<String> {
    let g = Gen { stem, tense, typed: &Typed::NONE, register, negated_perfect: false };
    enter_text(FinalTextIn { frame, wh_head }, &g)
}

pub fn focus_after(base: &str, particle: Particle) -> Option<String> {
    let g = copula_gen(&Typed::NONE, Tense::NonPast, Register::Plain);
    enter_text(FocusAfterIn { base, particle: schema::Particle::from(particle) }, &g)
}

pub fn head_copula(g: &Gen<'_>, noun: &str, head: &str, rest: &[F]) -> Option<String> {
    enter_lead(HeadCopulaIn { noun, head, rest }, g).map(|(text, _)| text)
}

pub fn copula_basic<'f>(
    g: &Gen<'_>,
    noun: &str,
    negative: bool,
    orphan: schema::CopulaOrphan,
    rest: &'f [F],
) -> Option<Lead<'f>> {
    enter_lead(CopulaBasicIn { noun, negative, orphan, rest }, g)
}

pub fn copula_quote<'f>(
    g: &Gen<'_>,
    noun: &str,
    negative: bool,
    orphan: schema::CopulaOrphan,
    rest: &'f [F],
) -> Option<Lead<'f>> {
    enter_lead(CopulaQuoteIn { noun, negative, orphan, rest }, g)
}

pub fn copula_not_that<'f>(g: &Gen<'_>, noun: &str, rest: &'f [F]) -> Option<Lead<'f>> {
    enter_lead(CopulaNotThatIn { noun, rest }, g)
}

pub fn copula_special<'f>(g: &Gen<'_>, noun: &str, plain: bool, rest: &'f [F]) -> Option<Lead<'f>> {
    enter_lead(CopulaSpecialIn { noun, plain, rest }, g)
}

pub fn copula_negative_core<'f>(g: &Gen<'_>, plain: bool, rest: &'f [F]) -> Option<Lead<'f>> {
    enter_lead(CopulaNegativeCoreIn { plain, rest }, g)
}

pub fn copula_negative_wrap(
    g: &Gen<'_>,
    noun: &str,
    body: &str,
    orphan: schema::CopulaOrphan,
    particled: bool,
) -> Option<String> {
    enter_text(CopulaNegativeWrapIn { noun, body, orphan, particled }, g)
}

pub fn copula_negative_general<'f>(g: &Gen<'_>, rest: &'f [F]) -> Option<Lead<'f>> {
    enter_lead(CopulaNegativeGeneralIn { rest }, g)
}

pub fn copula_negative_declarative(g: &Gen<'_>) -> Option<String> {
    enter_text(CopulaNegativeDeclarativeIn {}, g)
}

pub fn noun_clause_tail(head: &str, tail: &[F]) -> Option<String> {
    let g = copula_gen(&Typed::NONE, Tense::NonPast, Register::Plain);
    enter_text(NounClauseTailIn { head, follow: tail }, &g)
}

struct Call<'a, 'f> {
    g: &'a Gen<'a>,
    args: &'a [Arg<'f, 'a>],
    folded: OnceCell<Stem>,
    matched: Cell<&'f [F]>,
    remainder: Cell<&'f [F]>,
}

impl<'a, 'f> Call<'a, 'f> {
    fn enum_arg(&self, index: u8) -> EnumValue {
        match &self.args[index as usize] {
            Arg::Enum(value) => *value,
            Arg::Frames(_) | Arg::Bool(_) | Arg::Text(_) => unreachable!("{ARG_KINDS_CHECKED}"),
        }
    }

    fn frames_arg(&self, index: u8) -> &'f [F] {
        match &self.args[index as usize] {
            Arg::Frames(frames) => frames,
            Arg::Enum(_) | Arg::Bool(_) | Arg::Text(_) => unreachable!("{ARG_KINDS_CHECKED}"),
        }
    }

    fn bool_arg(&self, index: u8) -> bool {
        match &self.args[index as usize] {
            Arg::Bool(value) => *value,
            Arg::Enum(_) | Arg::Frames(_) | Arg::Text(_) => unreachable!("{ARG_KINDS_CHECKED}"),
        }
    }

    fn text_arg(&self, index: u8) -> &str {
        match &self.args[index as usize] {
            Arg::Text(text) => text,
            Arg::Enum(_) | Arg::Frames(_) | Arg::Bool(_) => unreachable!("{ARG_KINDS_CHECKED}"),
        }
    }

    fn folded(&self) -> &Stem {
        self.folded.get_or_init(|| self.g.folded())
    }
}

fn select_committed<'t, 'a, 'f>(
    table: &'t Table,
    g: &'a Gen<'a>,
    args: &'a [Arg<'f, 'a>],
) -> Option<(Call<'a, 'f>, &'t Row, &'f [F])> {
    let call = Call { g, args, folded: OnceCell::new(), matched: Cell::new(&[]), remainder: Cell::new(&[]) };
    let select = |row: &'t Row| {
        let remainder = select_row(&call, row);
        stage_counts::record(stage_counts::GENERATE_ROW, || format!("{}/{}", table.name, row.id), remainder.is_some());
        Some((row, remainder?))
    };
    let (row, remainder) = if stage_counts::enabled() {
        table.rows.iter().find_map(select)
    } else {
        row_index(table).rows_for(&call).iter().copied().find_map(select)
    }?;
    Some((call, row, remainder))
}

const EMPTY_FRAMES_SLOT: usize = FrameTag::ALL.len();
const FIRST_FRAME_SLOTS: usize = EMPTY_FRAMES_SLOT + 1;

struct RowIndex {
    frames_param: Option<u8>,
    lengths: usize,
    buckets: Box<[Box<[&'static Row]>]>,
}

static ROW_INDEXES: LazyLock<Box<[RowIndex]>> =
    LazyLock::new(|| GENERATE_TABLES.iter().map(RowIndex::of).collect());

fn row_index(table: &Table) -> &'static RowIndex {
    let offset = std::ptr::from_ref(table).addr() - GENERATE_TABLES.as_ptr().addr();
    &ROW_INDEXES[offset / size_of::<Table>()]
}

impl RowIndex {
    fn of(table: &'static Table) -> RowIndex {
        let patterns = || table.rows.iter().filter_map(|row| row.frames);
        let frames_param = patterns().map(|pattern| pattern.param).next();
        let longest = patterns().flat_map(|pattern| pattern.alts).map(|alt| alt.elems.len()).max();
        let lengths = longest.unwrap_or(0) + 2;
        let buckets = (0..FIRST_FRAME_SLOTS * lengths)
            .map(|bucket| {
                let (first, len) = (bucket / lengths, bucket % lengths);
                table.rows.iter().filter(|row| may_match(row, frames_param, first, len)).collect()
            })
            .collect();
        RowIndex { frames_param, lengths, buckets }
    }

    fn rows_for(&self, call: &Call<'_, '_>) -> &[&'static Row] {
        let frames = self.frames_param.map_or(&[][..], |param| call.frames_arg(param));
        let first = frames.first().map_or(EMPTY_FRAMES_SLOT, |frame| frame_tag(frame) as usize);
        &self.buckets[first * self.lengths + frames.len().min(self.lengths - 1)]
    }
}

fn may_match(row: &Row, frames_param: Option<u8>, first: usize, len: usize) -> bool {
    row.frames.filter(|pattern| Some(pattern.param) == frames_param).is_none_or(|pattern| {
        pattern.alts.iter().any(|alt| {
            length_fits(alt, len) && alt.elems.first().is_none_or(|elem| elem.tag as usize == first)
        })
    })
}

fn select_row<'f>(call: &Call<'_, 'f>, row: &Row) -> Option<&'f [F]> {
    let remainder = match &row.frames {
        Some(pattern) => {
            let frames = call.frames_arg(pattern.param);
            call.matched.set(frames);
            let remainder = match_frames(frames, pattern)?;
            call.remainder.set(remainder);
            remainder
        }
        None => &[],
    };
    row.guards.iter().all(|guard| holds(call, guard)).then_some(remainder)
}

fn commit_lead<'f>(table: &Table, call: &Call<'_, 'f>, row: &Row, remainder: &'f [F]) -> Option<Lead<'f>> {
    let lead = commit_outcome(call, &row.outcome, remainder);
    count_commit(table, row, lead.is_some());
    if let Some((_, left)) = &lead {
        stage_counts::record(stage_counts::GENERATE_LEFT, || format!("{}/{}/{}", table.name, row.id, left.len()), true);
    }
    lead
}

fn count_commit(table: &Table, row: &Row, rendered: bool) {
    stage_counts::record(stage_counts::GENERATE_COMMIT, || format!("{}/{}", table.name, row.id), rendered);
}

fn commit_outcome<'f>(call: &Call<'_, 'f>, outcome: &Outcome, remainder: &'f [F]) -> Option<Lead<'f>> {
    match outcome {
        Outcome::Emit { text, leave } => {
            Some((rendered(call, text)?, leave_frames(call, *leave, remainder)))
        }
        Outcome::Bridge { function, args } => bridge(call, *function, args, remainder),
        Outcome::Delegate(spec) => delegate(call, spec),
        Outcome::Fail => None,
        Outcome::Text(_) | Outcome::Select(_) => unreachable!("lead tables are checked at build time"),
    }
}

fn bridge<'f>(
    call: &Call<'_, 'f>,
    function: Bridge,
    args: &[BridgeArg],
    remainder: &'f [F],
) -> Option<Lead<'f>> {
    match (function, args) {
        (Bridge::HeadTail, [BridgeArg::Text(modifier), BridgeArg::Text(head), BridgeArg::Frames(tail)]) => {
            let (modifier, head) = (rendered(call, modifier)?, rendered(call, head)?);
            head_tail(call.g, modifier, &head, leave_frames(call, *tail, remainder))
        }
        (Bridge::LeadAtTense, [BridgeArg::Text(prefix), BridgeArg::Tense(tense), BridgeArg::Frames(frames)]) => {
            let prefix = rendered(call, prefix)?;
            lead_at_tense(call.g, prefix, tense_of(call, *tense), leave_frames(call, *frames, remainder))
        }
        (
            Bridge::HostedCopulaNegative,
            [BridgeArg::Text(noun), BridgeArg::Tense(tense), BridgeArg::Frames(frames)],
        ) => {
            let noun = rendered(call, noun)?;
            hosted_copula_negative(call.g, &noun, tense_of(call, *tense), leave_frames(call, *frames, remainder))
        }
        (
            Bridge::HostedCopulaPositive,
            [BridgeArg::Text(noun), BridgeArg::Tense(tense), BridgeArg::Frames(frames)],
        ) => {
            let noun = rendered(call, noun)?;
            hosted_copula_positive(call.g, &noun, tense_of(call, *tense), leave_frames(call, *frames, remainder))
        }
        (Bridge::NotThat, [BridgeArg::Text(prefix), BridgeArg::Frames(rest)]) => {
            let prefix = rendered(call, prefix)?;
            not_that(call.g, prefix, leave_frames(call, *rest, remainder))
        }
        (Bridge::SequenceThen, [BridgeArg::Text(suffix)]) => {
            let suffix = rendered(call, suffix)?;
            sequence_then(call.g, suffix)
        }
        (Bridge::AppendTail, [BridgeArg::Text(text), BridgeArg::Frames(tail)]) => {
            let text = rendered(call, text)?;
            tailed(text, leave_frames(call, *tail, remainder))
        }
        (
            Bridge::NegatedCopulaAssembly,
            [BridgeArg::Tense(tense), BridgeArg::Register(register), BridgeArg::Frames(frames)],
        ) => negated_copula_assembly(
            call.g,
            tense_of(call, *tense),
            register_of(call, *register),
            leave_frames(call, *frames, remainder),
        ),
        (
            Bridge::NounClauseOrHeadTail,
            [BridgeArg::Text(modifier), BridgeArg::Text(head), BridgeArg::Frames(tail)],
        ) => {
            let (modifier, head) = (rendered(call, modifier)?, rendered(call, head)?);
            noun_clause_or_head_tail(call.g, modifier, &head, leave_frames(call, *tail, remainder))
        }
        (Bridge::NegativeNounClause, [BridgeArg::Text(head), BridgeArg::Frames(tail), BridgeArg::Frames(rest)]) => {
            let head = rendered(call, head)?;
            negative_noun_clause(
                call.g,
                &head,
                leave_frames(call, *tail, remainder),
                leave_frames(call, *rest, remainder),
            )
        }
        _ => unreachable!("bridge arguments are checked at build time"),
    }
}

fn commit_text(table: &Table, call: &Call<'_, '_>, row: &Row) -> Option<String> {
    let text = match &row.outcome {
        Outcome::Text(text) => rendered(call, text),
        Outcome::Select(arms) => rendered(call, &chosen_arm(call, arms)?.text),
        Outcome::Fail => None,
        Outcome::Emit { .. } | Outcome::Bridge { .. } | Outcome::Delegate(_) => {
            unreachable!("text tables are checked at build time")
        }
    };
    count_commit(table, row, text.is_some());
    text
}

fn chosen_arm<'t>(call: &Call<'_, '_>, arms: &'t [Arm]) -> Option<&'t Arm> {
    let register = register_value(call.g.register);
    arms.iter().find(|arm| {
        arm.registers.contains(&register) && arm.cond.as_ref().is_none_or(|cond| holds(call, cond))
    })
}

fn rendered(call: &Call<'_, '_>, text: &TextExpr) -> Option<String> {
    let mut out = String::new();
    push_text(call, text, &mut out)?;
    Some(out)
}

fn leave_frames<'f>(call: &Call<'_, 'f>, leave: Leave, remainder: &'f [F]) -> &'f [F] {
    match leave {
        Leave::Param(index) => call.frames_arg(index),
        Leave::Tail => remainder,
        Leave::Consumed => &[],
    }
}

fn match_frames<'f>(frames: &'f [F], pattern: &FramesMatch) -> Option<&'f [F]> {
    pattern.alts.iter().find_map(|alt| match_alt(frames, alt))
}

fn length_fits(alt: &FramesAlt, len: usize) -> bool {
    if alt.tail.is_some() { len >= alt.elems.len() } else { len == alt.elems.len() }
}

fn match_alt<'f>(frames: &'f [F], alt: &FramesAlt) -> Option<&'f [F]> {
    let fits = length_fits(alt, frames.len()) && starts_with(frames, alt.elems);
    if fits { Some(&frames[alt.elems.len()..]) } else { None }
}

fn starts_with(frames: &[F], elems: &[FrameElem]) -> bool {
    frames.len() >= elems.len() && frames.iter().zip(elems).all(|(frame, elem)| frame_matches(frame, elem))
}

fn holds(call: &Call<'_, '_>, cond: &Cond) -> bool {
    match cond {
        Cond::Flag(flag) => typed_flag(call.g, *flag),
        Cond::Past => call.g.past(),
        Cond::NegatedPerfect => call.g.negated_perfect,
        Cond::Is { subject, value } => subject_value(call, *subject) == Some(*value),
        Cond::In { subject, values } => subject_value(call, *subject).is_some_and(|value| values.contains(&value)),
        Cond::Bool(index) => call.bool_arg(*index),
        Cond::Const(value) => *value,
        Cond::TextIs { param, text } => call.text_arg(*param) == *text,
        Cond::TextEnds { param, text } => call.text_arg(*param).ends_with(text),
        Cond::TextEndsClass { param, class } => {
            let class = SemClass::from_name(class).unwrap_or_else(|| unreachable!("{CLASS_NAME_CHECKED}"));
            ends_with_class(call.text_arg(*param), class)
        }
        Cond::TextStarts { param, text } => call.text_arg(*param).starts_with(text),
        Cond::StemIs(pred) => stem_is(call.g.stem, *pred),
        Cond::FoldedIs(pred) => stem_is(call.folded(), *pred),
        Cond::FixedTextIs { elem, text } => fixed_text_of(call, *elem) == Some(*text),
        Cond::Starts { param, elems } => starts_with(call.frames_arg(*param), elems),
        Cond::Not(inner) => !holds(call, inner),
        Cond::And(parts) => parts.iter().all(|part| holds(call, part)),
        Cond::Or(parts) => parts.iter().any(|part| holds(call, part)),
    }
}

fn stem_is(stem: &Stem, pred: StemPred) -> bool {
    match pred {
        StemPred::OuterIsCopulaNeg => stem.outer_is_copula_neg(),
        StemPred::IsCopulaLike => stem.is_copula_like(),
        StemPred::OuterIsExistenceAux => stem.outer_is_existence_aux(),
        StemPred::IsHonorificSi => stem.ends_with_honorific_si(),
        StemPred::IsNegatedIssAux => is_negated_iss_aux(stem),
        StemPred::EndsWithGyeot => ends_with_gyeot(stem),
        StemPred::EndsWithSsCoda => ends_with_ss_coda(stem),
        StemPred::IsAdnominalOnly => stem.is_adnominal_only(),
        StemPred::ImperativeHomograph => {
            stem.progressive_stand_in == ProgressiveStandIn::ImperativeHomograph
        }
    }
}

fn typed_flag(g: &Gen<'_>, flag: TypedFlag) -> bool {
    match flag {
        TypedFlag::Literary => g.typed.literary,
        TypedFlag::Volitional => g.typed.volitional,
        TypedFlag::FoldTense => g.typed.fold_tense,
        TypedFlag::RenyouStop => g.typed.renyou_stop,
        TypedFlag::TeForm => g.typed.te_form,
        TypedFlag::WhHead => g.typed.wh_head,
        TypedFlag::NaForm => g.typed.na_form,
        TypedFlag::TteQuote => g.typed.tte_quote,
        TypedFlag::QuestionMark => g.typed.question_mark,
        TypedFlag::Spoken => g.typed.spoken,
        TypedFlag::CasualFinal => g.typed.casual_final,
        TypedFlag::Rhetorical => g.typed.rhetorical,
        TypedFlag::CopulaParticled => g.typed.negation_adds_no_particle(),
        TypedFlag::KaraCopula => g.typed.reason_close == Some(ReasonClose::Copula),
        TypedFlag::KaraConjecture => g.typed.reason_close == Some(ReasonClose::Conjecture),
        TypedFlag::UnmarkedAsk => g.typed.unmarked_ask,
        TypedFlag::Deliberative => g.typed.deliberative,
        TypedFlag::AskedByMark => g.typed.asked_by_mark,
    }
}

fn subject_value(call: &Call<'_, '_>, subject: Subject) -> Option<EnumValue> {
    match subject {
        Subject::Param(index) => Some(call.enum_arg(index)),
        Subject::StemKind => Some(pred_kind_value(call.g.stem.kind)),
        Subject::StemKoreanKind => Some(pred_kind_value(call.g.stem.korean_kind())),
        Subject::StemHumble => Some(humble_value(call.g.stem.humble)),
        Subject::TypedSplitNext => call.g.typed.split_next.map(split_next_value),
        Subject::Tense => Some(EnumValue::of(schema::Tense::from(call.g.tense))),
        Subject::Register => Some(register_value(call.g.register)),
    }
}

fn stem_of<'c>(call: &'c Call<'_, '_>, expr: &StemExpr) -> Cow<'c, Stem> {
    match expr {
        StemExpr::Stem => Cow::Borrowed(call.g.stem),
        StemExpr::Folded => Cow::Borrowed(call.folded()),
        StemExpr::PastStem => Cow::Owned(call.g.stem.past()),
        StemExpr::NegatedCopula => Cow::Owned(negated_copula_stem()),
        StemExpr::CopulaPast(param) => Cow::Owned(copula_past_stem(call.text_arg(*param))),
        StemExpr::If(branch) => stem_of(call, pick(call, branch)),
    }
}

fn pick<'b, T>(call: &Call<'_, '_>, branch: &'b Branch<T>) -> &'b T {
    if holds(call, &branch.cond) { &branch.then } else { &branch.otherwise }
}

fn fixed_text_of<'f>(call: &Call<'_, 'f>, elem: u8) -> Option<&'f str> {
    match call.matched.get().get(elem as usize)? {
        F::Fixed { text, .. } | F::Head(text) => Some(text),
        _ => None,
    }
}

pub fn negated_copula_stem() -> Stem {
    Stem::regular("아니", PredKind::Descriptive).marked(PredOp::Negate(NegKind::Copula))
}

fn fixed_register(register: schema::Register) -> Register {
    match register {
        schema::Register::Plain => Register::Plain,
        schema::Register::Casual => Register::Casual,
        schema::Register::Haeyo => Register::Haeyo,
        schema::Register::Hapsyo => Register::Hapsyo,
    }
}

fn tense_of(call: &Call<'_, '_>, tense: TenseArg) -> Tense {
    match tense {
        TenseArg::Context => call.g.tense,
        TenseArg::Fixed(fixed) => Tense::from(fixed),
    }
}

fn register_of(call: &Call<'_, '_>, register: RegisterArg) -> Register {
    match register {
        RegisterArg::Context => call.g.register,
        RegisterArg::Fixed(fixed) => fixed_register(fixed),
    }
}

fn suffix_text<'f>(call: &Call<'_, 'f>, suffix: Option<Suffix>) -> Option<&'f str> {
    match suffix {
        Some(Suffix::Literal(text)) => Some(text),
        Some(Suffix::FixedText(elem)) => fixed_text_of(call, elem),
        None => Some(""),
    }
}

fn push_text(call: &Call<'_, '_>, expr: &TextExpr, out: &mut String) -> Option<()> {
    match expr {
        TextExpr::Literal(text) => out.push_str(text),
        TextExpr::Space => out.push(' '),
        TextExpr::FixedText(elem) => out.push_str(fixed_text_of(call, *elem)?),
        TextExpr::TextParam(index) => out.push_str(call.text_arg(*index)),
        TextExpr::Josa { base, with_coda, without_coda } => {
            out.push_str(hangul::josa(&rendered(call, base)?, with_coda, without_coda))
        }
        TextExpr::WordTail { frames } => {
            out.push_str(&word_tail(leave_frames(call, *frames, call.remainder.get()))?)
        }
        TextExpr::Concat(parts) => {
            for part in *parts {
                push_text(call, part, out)?;
            }
        }
        TextExpr::Op { op, stem, suffix } => {
            out.push_str(&apply_op(*op, &stem_of(call, stem), suffix_text(call, *suffix)?))
        }
        TextExpr::DeclarativePlainText(stem) => {
            out.push_str(&declarative_plain_text(&stem_of(call, stem), call.g.tense))
        }
        TextExpr::Adnominal { stem, tense } => {
            out.push_str(&realize_adnominal(&stem_of(call, stem), tense_of(call, *tense)))
        }
        TextExpr::QuotativeDeclarativePlain(stem) => {
            out.push_str(&quotative_declarative_plain(&stem_of(call, stem), call.g.tense))
        }
        TextExpr::EmbeddedQuestion { stem, prospective } => {
            out.push_str(&embedded_question_text(&stem_of(call, stem), call.g.tense, *prospective))
        }
        TextExpr::JosaRo(base) => out.push_str(hangul::josa_ro(&rendered(call, base)?)),
        TextExpr::ReplaceEnd { text, from, to } => {
            let body = rendered(call, text)?;
            match body.strip_suffix(from) {
                Some(prefix) => {
                    out.push_str(prefix);
                    out.push_str(to);
                }
                None => out.push_str(&body),
            }
        }
        TextExpr::If(branch) => push_text(call, pick(call, branch), out)?,
        TextExpr::Call(spec) => out.push_str(&invoke(call, spec)?),
    }
    Some(())
}

fn call_arg<'a, 'f>(call: &Call<'a, 'f>, value: &ArgValue) -> Option<Arg<'f, 'a>> {
    Some(match value {
        ArgValue::Frame(elem) => Arg::Frames(std::slice::from_ref(call.matched.get().get(*elem as usize)?)),
        ArgValue::Payload { elem, .. } => Arg::Enum(frame_payload(call.matched.get().get(*elem as usize)?)?),
        ArgValue::Param(index) => call.args[*index as usize].clone(),
        ArgValue::Tail => Arg::Frames(call.remainder.get()),
        ArgValue::Bool(cond) => Arg::Bool(holds(call, cond)),
        ArgValue::Enum(value) => Arg::Enum(*value),
        ArgValue::Text(text) => Arg::Text(rendered(call, text)?.into()),
    })
}

fn run_call<'a, 'f, T>(
    call: &Call<'a, 'f>,
    spec: &TableCall,
    finish: impl FnOnce(&Call<'_, 'f>, &Table, &Row, &'f [F]) -> Option<T>,
) -> Option<T> {
    let callee = callee(spec);
    let mut args: [Arg<'f, 'a>; MAX_CALL_ARGS] = std::array::from_fn(|_| Arg::Bool(false));
    for (slot, arg) in args.iter_mut().zip(spec.args) {
        *slot = call_arg(call, &arg.value)?;
    }
    let stem = spec.stem.map(|expr| stem_of(call, &expr).into_owned());
    let g = Gen {
        stem: stem.as_ref().unwrap_or(call.g.stem),
        tense: tense_of(call, spec.tense),
        typed: call.g.typed,
        register: register_of(call, spec.register),
        negated_perfect: call.g.negated_perfect,
    };
    let (child, row, remainder) = select_committed(callee, &g, &args[..spec.args.len()])?;
    finish(&child, callee, row, remainder)
}

fn invoke(call: &Call<'_, '_>, spec: &TableCall) -> Option<String> {
    run_call(call, spec, |child, callee, row, _| commit_text(callee, child, row))
}

fn delegate<'f>(call: &Call<'_, 'f>, spec: &TableCall) -> Option<Lead<'f>> {
    run_call(call, spec, |child, callee, row, remainder| commit_lead(callee, child, row, remainder))
}

fn name_topic_text(stem: &Stem, focus: Particle) -> String {
    let has_batchim = hangul::last_syllable(&stem.text)
        .is_some_and(|syllable| syllable.jong != hangul::jong::NONE);
    let josa = if focus == Particle::Also {
        "도"
    } else if has_batchim {
        "은"
    } else {
        "는"
    };
    format!("{}{josa}", stem.text)
}

fn apply_op(op: TextOp, stem: &Stem, suffix: &str) -> String {
    match op {
        TextOp::Attach => stem.attach(suffix),
        TextOp::AttachEu => stem.attach_eu(suffix),
        TextOp::CopulaAttach => stem.copula_attach(suffix, hangul::has_coda),
        TextOp::AForm => stem.a_form(),
        TextOp::CauseForm => stem.cause_form(hangul::has_coda),
        TextOp::DeclarativePlain => stem.declarative_plain(),
        TextOp::HaeyoAForm => stem.haeyo_a_form(),
        TextOp::Formal => stem.formal(suffix),
        TextOp::NameTopic => name_topic_text(stem, Particle::Topic),
        TextOp::NameAlso => name_topic_text(stem, Particle::Also),
    }
}

fn slot(pats: &[PayloadPat], index: usize) -> PayloadPat {
    *pats.get(index).unwrap_or_else(|| unreachable!("{PAYLOAD_ARITY_CHECKED}"))
}

fn enum_slot(pats: &[PayloadPat], index: usize, value: EnumValue) -> bool {
    match slot(pats, index) {
        PayloadPat::Any => true,
        PayloadPat::Enum(alternatives) => alternatives.contains(&value),
        PayloadPat::Absent | PayloadPat::Str(_) => false,
    }
}

fn optional_enum_slot(pats: &[PayloadPat], index: usize, value: Option<EnumValue>) -> bool {
    match (slot(pats, index), value) {
        (PayloadPat::Any, _) => true,
        (PayloadPat::Absent, None) => true,
        (PayloadPat::Enum(alternatives), Some(value)) => alternatives.contains(&value),
        (PayloadPat::Absent | PayloadPat::Enum(_) | PayloadPat::Str(_), _) => false,
    }
}

fn str_slot(pats: &[PayloadPat], index: usize, text: &str) -> bool {
    match slot(pats, index) {
        PayloadPat::Any => true,
        PayloadPat::Str(alternatives) => alternatives.contains(&text),
        PayloadPat::Absent | PayloadPat::Enum(_) => false,
    }
}

fn frame_payload(frame: &F) -> Option<EnumValue> {
    Some(match frame {
        F::Adnominal(kind) => adn_tense_value(*kind),
        F::Nominal(kind) => nom_kind_value(*kind),
        F::Quote(mood) => quote_mood_value(*mood),
        F::Modal(kind) => modal_kind_value(*kind),
        F::Relation(relation) => rel_value(*relation),
        F::Focus(particle) => particle_value(*particle),
        F::Final(mood) => final_mood_value(*mood),
        F::Head(_) | F::Copula | F::Negate | F::Past | F::Polite | F::EmbeddedQuestion => return None,
        F::Adverbial(_) | F::Fixed { .. } => return None,
    })
}

fn frame_tag(frame: &F) -> FrameTag {
    match frame {
        F::Adnominal(_) => FrameTag::Adnominal,
        F::Head(_) => FrameTag::Head,
        F::Nominal(_) => FrameTag::Nominal,
        F::Copula => FrameTag::Copula,
        F::Negate => FrameTag::Negate,
        F::Past => FrameTag::Past,
        F::Polite => FrameTag::Polite,
        F::Quote(_) => FrameTag::Quote,
        F::Modal(_) => FrameTag::Modal,
        F::EmbeddedQuestion => FrameTag::EmbeddedQuestion,
        F::Relation(_) => FrameTag::Relation,
        F::Focus(_) => FrameTag::Focus,
        F::Final(_) => FrameTag::Final,
        F::Adverbial(_) => FrameTag::Adverbial,
        F::Fixed { .. } => FrameTag::Fixed,
    }
}

pub fn frame_matches(frame: &F, elem: &FrameElem) -> bool {
    let pats = elem.payload;
    elem.tag == frame_tag(frame)
        && match frame {
            F::Copula | F::Negate | F::Past | F::Polite | F::EmbeddedQuestion => true,
            F::Adnominal(kind) => enum_slot(pats, 0, adn_tense_value(*kind)),
            F::Head(text) => str_slot(pats, 0, text),
            F::Nominal(kind) => enum_slot(pats, 0, nom_kind_value(*kind)),
            F::Quote(mood) => enum_slot(pats, 0, quote_mood_value(*mood)),
            F::Modal(kind) => enum_slot(pats, 0, modal_kind_value(*kind)),
            F::Relation(relation) => enum_slot(pats, 0, rel_value(*relation)),
            F::Focus(particle) => enum_slot(pats, 0, particle_value(*particle)),
            F::Final(mood) => enum_slot(pats, 0, final_mood_value(*mood)),
            F::Adverbial(particle) => optional_enum_slot(pats, 0, particle.map(particle_value)),
            F::Fixed { text, mode } => {
                str_slot(pats, 0, text) && enum_slot(pats, 1, fixed_mode_value(*mode))
            }
        }
}

pub fn frame_of_elem(elem: &FrameElem) -> Option<F> {
    let pats = elem.payload;
    Some(match elem.tag {
        FrameTag::Adnominal => F::Adnominal(adn_tense_of(single_enum(pats, 0)?)?),
        FrameTag::Head => F::Head(single_str(pats, 0)?),
        FrameTag::Nominal => F::Nominal(nom_kind_of(single_enum(pats, 0)?)?),
        FrameTag::Copula => F::Copula,
        FrameTag::Negate => F::Negate,
        FrameTag::Past => F::Past,
        FrameTag::Polite => F::Polite,
        FrameTag::Quote => F::Quote(quote_mood_of(single_enum(pats, 0)?)?),
        FrameTag::Modal => F::Modal(modal_kind_of(single_enum(pats, 0)?)?),
        FrameTag::EmbeddedQuestion => F::EmbeddedQuestion,
        FrameTag::Relation => F::Relation(rel_of(single_enum(pats, 0)?)?),
        FrameTag::Focus => F::Focus(particle_of(single_enum(pats, 0)?)?),
        FrameTag::Final => F::Final(final_mood_of(single_enum(pats, 0)?)?),
        FrameTag::Adverbial => F::Adverbial(match slot(pats, 0) {
            PayloadPat::Absent => None,
            _ => Some(particle_of(single_enum(pats, 0)?)?),
        }),
        FrameTag::Fixed => {
            F::Fixed { text: single_str(pats, 0)?, mode: fixed_mode_of(single_enum(pats, 1)?)? }
        }
    })
}

fn single_enum(pats: &[PayloadPat], index: usize) -> Option<EnumValue> {
    match slot(pats, index) {
        PayloadPat::Enum(&[value]) => Some(value),
        _ => None,
    }
}

fn single_str(pats: &[PayloadPat], index: usize) -> Option<&'static str> {
    match slot(pats, index) {
        PayloadPat::Str(&[text]) => Some(text),
        _ => None,
    }
}

schema_enum_value!(adn_tense_value, adn_tense_of, AdnTense { Tensed, Prospective, Past, Realis });
schema_enum_value!(nom_kind_value, nom_kind_of, NomKind { Gi, Eum });
schema_enum_value!(
    modal_kind_value,
    modal_kind_of,
    ModalKind {
        Guess, Hearsay, Wonder, Reminder, Recall, Exclaim, Surprise, ObligationReminder, Resolve, Possible,
        Presumed
    }
);
schema_enum_value!(
    rel_value,
    rel_of,
    Rel {
        And, After, Even, Condition, CondDeclarative, Reason, Sequence, Concessive, Background, While, Alternative,
        Purpose, Intention, Either, Replace, AsSoonAs, Deoni, Discovery, Counterfactual, Transition,
        Alternating, Carried
    }
);
schema_enum_value!(
    particle_value,
    particle_of,
    Particle {
        Topic, Also, Subject, Object, Genitive, Dative, Locative, Means, With, Only, Bakke, Until, EvenRado,
        EvenJocha, Koso
    }
);
schema_enum_value!(
    fixed_mode_value,
    fixed_mode_of,
    FixedMode { Attach, Word, Replace, CopulaReplace }
);
schema_enum_value!(
    quote_mood_value,
    quote_mood_of,
    QuoteMood { Declarative, Question, Imperative, Propositive }
);
schema_enum_value!(
    final_mood_value,
    final_mood_of,
    FinalMood {
        Declarative, Question, Assertive, Exclamative, Confirm, Imperative, Propositive, Prohibitive, Request,
        Unmarked, Trail
    }
);
schema_enum_value!(pred_kind_value, PredKind { Action, Descriptive, Existence, Copula });
schema_enum_value!(humble_value, Humble { No, Offer, Formal });
schema_enum_value!(split_next_value, SplitNext { Shireru, Ikaga, OmouChoice, Kosu, NounHead, QuoteVerb });
schema_enum_value!(register_value, Register { Plain, Casual, Haeyo, Hapsyo });
