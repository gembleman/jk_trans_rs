use std::borrow::Cow;

use crate::conjugate::{BecomeKind, LexAux, NegKind, PassiveForm, PredKind};
pub use jk_trans_rules_ir::generate_schema::{Ability, AbilityForm, Benefactive, BenefactiveForm};
pub use jk_trans_rules_ir::generate_schema::{Necessity, NecessityForm};
pub use jk_trans_rules_ir::generate_schema::{Desire, DesireForm};
pub use jk_trans_rules_ir::generate_schema::{Conjecture, ConjectureForm};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Join {
    A,
    Go,
    Eu,
    Text,
    Copula,
    Adnominal { past: bool },
    Gi { past: bool },
    EmbeddedQuestion { past: bool },
    Quote { past: bool },
    Prospective { past: bool },
    Special,
    Marker,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CausativeForm {
    Ge,
    GeSpared,
    Sikida,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::EnumString, strum::IntoStaticStr)]
pub enum TeAuxKind {
    Completive,
    Preparative,
    Try,
    Come,
    Go,
    Show,
    Yagaru,
}

include!(concat!(env!("OUT_DIR"), "/te_aux_stem.rs"));

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
pub enum LayerOp {
    Potential { sahen: bool },
    Benefactive,
    BenefactiveHonorific,
    Appearance,
    Negate(NegKind),
    Honorific { come: bool },
    HonorificCome,
    ProgressiveHonorific,
    Humble,
    Become,
    Passive(PassiveForm),
    PassiveDang,
    Progressive,
    Resultative,
    KotoExistence,
    Gyeot,
    Guess,
    Permission,
    Condition,
    Causative(CausativeForm),
    Desire,
    Want,
    Obligation(Necessity, NecessityForm),
    Hard,
    TeAux(TeAuxKind),
    Past,
    Prefix,
    Phrase,
    Receive,
    DemandedGiving,
    Unsure,
    Hope,
    Idiom,
    PassiveLexical(PassiveForm),
    CausativeLexical,
    NominalCopulaHead,
    Lexical(LexAux),
}

impl LayerOp {
    pub fn table_name(self) -> &'static str {
        match self {
            LayerOp::TeAux(kind) => kind.into(),
            LayerOp::Lexical(lex) => lex.into(),
            other => other.into(),
        }
    }

    pub fn pred(self) -> Option<PredOp> {
        Some(match self {
            LayerOp::Potential { sahen } => PredOp::Potential { sahen },
            LayerOp::Benefactive => PredOp::Benefactive,
            LayerOp::BenefactiveHonorific => PredOp::BenefactiveHonorific,
            LayerOp::Appearance => PredOp::Appearance,
            LayerOp::Negate(NegKind::Mal) => return None,
            LayerOp::Negate(kind) => PredOp::Negate(kind),
            LayerOp::Honorific { .. } => PredOp::Honorific,
            LayerOp::HonorificCome => PredOp::HonorificCome,
            LayerOp::Become => PredOp::Become(BecomeKind::Adjective),
            LayerOp::Passive(form) => PredOp::Passive { form, lexical: false },
            LayerOp::PassiveLexical(form) => PredOp::Passive { form, lexical: true },
            LayerOp::Progressive => PredOp::Progressive,
            LayerOp::Resultative => PredOp::Resultative,
            LayerOp::KotoExistence => PredOp::KotoExistence,
            LayerOp::Gyeot | LayerOp::Guess => PredOp::Gyeot,
            LayerOp::Permission => PredOp::Permission,
            LayerOp::Causative(_) => PredOp::Causative,
            LayerOp::CausativeLexical => PredOp::CausativeLexical,
            LayerOp::Desire => PredOp::Desire,
            LayerOp::NominalCopulaHead => PredOp::NominalCopulaHead,
            LayerOp::Lexical(lex) => PredOp::Lexical(lex),
            LayerOp::ProgressiveHonorific
            | LayerOp::Humble
            | LayerOp::PassiveDang
            | LayerOp::Want
            | LayerOp::Obligation(..)
            | LayerOp::Hard
            | LayerOp::TeAux(_)
            | LayerOp::Past
            | LayerOp::Prefix
            | LayerOp::Phrase
            | LayerOp::Receive
            | LayerOp::DemandedGiving
            | LayerOp::Unsure
            | LayerOp::Hope
            | LayerOp::Condition
            | LayerOp::Idiom => return None,
        })
    }

    pub fn of_pred(op: PredOp) -> LayerOp {
        match op {
            PredOp::Potential { sahen } => LayerOp::Potential { sahen },
            PredOp::Benefactive => LayerOp::Benefactive,
            PredOp::Appearance => LayerOp::Appearance,
            PredOp::Lexical(lex) => LayerOp::Lexical(lex),
            PredOp::BenefactiveHonorific => LayerOp::BenefactiveHonorific,
            PredOp::Negate(kind) => LayerOp::Negate(kind),
            PredOp::Honorific => LayerOp::Honorific { come: false },
            PredOp::HonorificCome => LayerOp::HonorificCome,
            PredOp::Become(_) => LayerOp::Become,
            PredOp::Passive { form, lexical: false } => LayerOp::Passive(form),
            PredOp::Passive { form, lexical: true } => LayerOp::PassiveLexical(form),
            PredOp::Progressive => LayerOp::Progressive,
            PredOp::Resultative => LayerOp::Resultative,
            PredOp::KotoExistence => LayerOp::KotoExistence,
            PredOp::Gyeot => LayerOp::Gyeot,
            PredOp::NominalCopulaHead => LayerOp::NominalCopulaHead,
            PredOp::Permission => LayerOp::Permission,
            PredOp::Causative => LayerOp::Causative(CausativeForm::Ge),
            PredOp::CausativeLexical => LayerOp::CausativeLexical,
            PredOp::Desire => LayerOp::Desire,
        }
    }

    fn outer_pred(self) -> Option<PredOp> {
        match self {
            LayerOp::Honorific { come: true } => Some(PredOp::HonorificCome),
            other => other.pred(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PredOp {
    Potential { sahen: bool },
    Benefactive,
    Appearance,
    Lexical(LexAux),
    BenefactiveHonorific,
    Negate(NegKind),
    Honorific,
    HonorificCome,
    Become(BecomeKind),
    Passive { form: PassiveForm, lexical: bool },
    Progressive,
    Resultative,
    KotoExistence,
    Gyeot,
    NominalCopulaHead,
    Permission,
    Causative,
    CausativeLexical,
    Desire,
}

impl PredOp {
    pub fn is_honorific(self) -> bool {
        matches!(
            self,
            PredOp::Honorific
                | PredOp::HonorificCome
                | PredOp::BenefactiveHonorific
                | PredOp::Lexical(LexAux::BenefactiveHonorific | LexAux::HonorificCome)
        )
    }

    pub fn aux_kind(self) -> Option<PredOp> {
        match self {
            PredOp::Potential { .. } | PredOp::Benefactive | PredOp::Appearance => Some(self),
            PredOp::Lexical(LexAux::Potential) => Some(PredOp::Potential { sahen: false }),
            PredOp::Lexical(LexAux::Benefactive { .. }) => Some(PredOp::Benefactive),
            PredOp::Lexical(LexAux::Appearance) => Some(PredOp::Appearance),
            PredOp::BenefactiveHonorific
            | PredOp::Lexical(
                LexAux::BenefactiveHonorific
                | LexAux::CopulaNeg
                | LexAux::HonorificCome
                | LexAux::Causative
                | LexAux::ExistencePhrase,
            )
            | PredOp::Negate(_)
            | PredOp::Honorific
            | PredOp::HonorificCome
            | PredOp::Become(_)
            | PredOp::Passive { .. }
            | PredOp::Progressive
            | PredOp::Resultative
            | PredOp::KotoExistence
            | PredOp::Gyeot
            | PredOp::NominalCopulaHead
            | PredOp::Permission
            | PredOp::Causative
            | PredOp::CausativeLexical
            | PredOp::Desire => None,
        }
    }
}

fn last_is_benefactive(ops: &[PredOp]) -> bool {
    ops.last().and_then(|op| op.aux_kind()) == Some(PredOp::Benefactive)
}

pub fn pred_sequence(layers: &[Layer]) -> Vec<PredOp> {
    let mut ops: Vec<PredOp> = Vec::new();
    for layer in layers {
        match layer.op {
            LayerOp::Past => ops.clear(),
            LayerOp::Prefix => {}
            LayerOp::BenefactiveHonorific if layer.join == Join::Special => {
                if last_is_benefactive(&ops) {
                    ops.pop();
                }
                ops.push(PredOp::BenefactiveHonorific);
            }
            LayerOp::Benefactive if layer.join == Join::Special => {
                if last_is_benefactive(&ops) {
                    ops.push(PredOp::Benefactive);
                }
            }
            op => match op.pred() {
                Some(pred) => ops.push(pred),
                None => ops.clear(),
            },
        }
    }
    ops
}

pub fn outer_pred(layers: &[Layer]) -> Option<PredOp> {
    for layer in layers.iter().rev() {
        match layer.op {
            LayerOp::Past => return None,
            LayerOp::Prefix => {}
            LayerOp::BenefactiveHonorific => return Some(PredOp::BenefactiveHonorific),
            LayerOp::Benefactive if layer.join == Join::Special => {
                return pred_sequence(layers).last().copied();
            }
            op => return op.outer_pred(),
        }
    }
    None
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Layer {
    pub op: LayerOp,
    pub join: Join,
    pub tail: Cow<'static, str>,
    pub out: PredKind,
    pub closed: bool,
    pub korean_only: bool,
    pub question: bool,
    pub honored_below: Option<Box<str>>,
}

impl Layer {
    pub fn new(op: LayerOp, join: Join, tail: &'static str, out: PredKind) -> Self {
        Self::with_tail(op, join, Cow::Borrowed(tail), out)
    }

    pub fn owned(op: LayerOp, join: Join, tail: String, out: PredKind) -> Self {
        Self::with_tail(op, join, Cow::Owned(tail), out)
    }

    fn with_tail(op: LayerOp, join: Join, tail: Cow<'static, str>, out: PredKind) -> Self {
        Self { op, join, tail, out, closed: false, korean_only: false, question: false, honored_below: None }
    }

    pub fn asking(mut self) -> Self {
        self.question = true;
        self
    }

    pub fn with_op(mut self, op: LayerOp) -> Self {
        self.op = op;
        self
    }

    pub fn with_pred(self, op: PredOp) -> Self {
        self.with_op(LayerOp::of_pred(op))
    }

    pub fn marker(op: LayerOp, out: PredKind) -> Self {
        Self::new(op, Join::Marker, "", out)
    }

    pub fn pred_marker(op: PredOp, out: PredKind) -> Self {
        Self::marker(LayerOp::of_pred(op), out)
    }

    pub fn phrase(join: Join, tail: &'static str, out: PredKind) -> Self {
        Self::new(LayerOp::Phrase, join, tail, out)
    }

    pub fn existence_phrase(join: Join, tail: &'static str) -> Self {
        Self::new(LayerOp::Lexical(LexAux::ExistencePhrase), join, tail, PredKind::Existence)
    }

    pub fn phrase_owned(join: Join, tail: String, out: PredKind) -> Self {
        Self::owned(LayerOp::Phrase, join, tail, out)
    }

    pub fn past(out: PredKind) -> Self {
        Self::new(LayerOp::Past, Join::Special, "", out)
    }

    pub fn past_korean_only(out: PredKind) -> Self {
        Self { korean_only: true, ..Self::past(out) }
    }

    pub fn negate(kind: NegKind, out: PredKind) -> Self {
        Self::new(LayerOp::Negate(kind), Join::Special, "", out)
    }

    pub fn mal() -> Self {
        Self::new(LayerOp::Negate(NegKind::Mal), Join::Go, "지 말", PredKind::Action)
    }

    pub fn prefix(prefix: &str, out: PredKind) -> Self {
        Self::owned(LayerOp::Prefix, Join::Special, prefix.to_owned(), out)
    }

    pub fn benefactive_honorific_absorbed() -> Self {
        Self::new(LayerOp::BenefactiveHonorific, Join::Special, "", PredKind::Action)
    }

    pub fn honorific(join: Join, tail: &'static str) -> Self {
        Self::new(LayerOp::Honorific { come: false }, join, tail, PredKind::Action)
    }

    pub fn honorific_come() -> Self {
        Self::new(LayerOp::HonorificCome, Join::Text, "시", PredKind::Action)
    }

    pub fn progressive() -> Self {
        Self::new(LayerOp::Progressive, Join::Go, "고 있", PredKind::Existence)
    }

    pub fn progressive_honorific(out: PredKind) -> Self {
        Self::new(LayerOp::ProgressiveHonorific, Join::Go, "고 계시", out)
    }

    pub fn honorific_as(join: Join, tail: &'static str, out: PredKind) -> Self {
        Self::new(LayerOp::Honorific { come: false }, join, tail, out)
    }

    pub fn resultative(join: Join) -> Self {
        let tail = if matches!(join, Join::A) { " 있" } else { "어 있" };
        Self::new(LayerOp::Resultative, join, tail, PredKind::Existence)
    }

    pub fn resultative_honorific(out: PredKind) -> Self {
        Self::new(LayerOp::ProgressiveHonorific, Join::A, " 계시", out)
    }

    pub fn honoring_existence_over(self, honored: &str) -> Option<Self> {
        let state = self.tail.strip_suffix("있").or_else(|| self.tail.strip_suffix("계시"))?;
        let tail = Cow::Owned(format!("{state}계시"));
        Some(Self { tail, honored_below: Some(honored.into()), ..self })
    }

    pub fn gyeot(join: Join, out: PredKind) -> Self {
        Self::new(LayerOp::Gyeot, join, "겠", out)
    }

    pub fn guess(join: Join, out: PredKind) -> Self {
        Self { op: LayerOp::Guess, ..Self::gyeot(join, out) }
    }

    pub fn permission() -> Self {
        Self::new(LayerOp::Permission, Join::A, "도 되", PredKind::Action)
    }

    pub fn causative() -> Self {
        Self::new(LayerOp::Causative(CausativeForm::Ge), Join::Go, "게 하", PredKind::Action)
    }

    pub fn causative_spared() -> Self {
        Self::new(LayerOp::Causative(CausativeForm::GeSpared), Join::Go, "게 하", PredKind::Action)
    }

    pub fn hard() -> Self {
        Self::new(LayerOp::Hard, Join::Go, "기 어렵", PredKind::Descriptive)
    }

    pub fn hard_not() -> Self {
        Self::new(LayerOp::Hard, Join::Go, "지 못하", PredKind::Action)
    }

    pub fn passive(form: PassiveForm, join: Join, tail: &'static str) -> Self {
        Self::new(LayerOp::Passive(form), join, tail, PredKind::Action)
    }

    pub fn passive_dang() -> Self {
        Self::new(LayerOp::PassiveDang, Join::Text, "당하", PredKind::Action)
    }

    pub fn te_aux(kind: TeAuxKind) -> Self {
        Self::new(LayerOp::TeAux(kind), Join::A, kind.spaced_stem(), PredKind::Action)
    }

    pub fn te_aux_glued(kind: TeAuxKind) -> Self {
        Self::new(LayerOp::TeAux(kind), Join::A, kind.korean_stem(), PredKind::Action)
    }
}
