use std::borrow::Cow;
use std::cell::Cell;
use std::panic::Location;
use std::sync::Arc;

use crate::dictionary::{EntryRef, LeadParticle};
use crate::gloss_shape;
use crate::hada_contraction::contracted_negation;
use crate::hangul::{self, Syllable, cho, jong, jung};
use crate::ko_gloss::existence_root_ends;
pub use crate::layer::{Layer, PredOp};
use crate::layer::{self, Join, LayerOp, Necessity, TeAuxKind};
use crate::lex_record::{LexRecord, LexRecords, SelectStage};
use crate::lexicon_data::{PARADIGM_ROWS, PARADIGM_SUPPLEMENT_ROWS};
use jk_trans_rules_ir::key_mode::KeyMode;
use jk_trans_rules_ir::lexicon_rules::CollocationConj;
use jk_trans_rules_ir::paradigm_class::ParadigmClass;

fn inner_benefactive_in(ops: &[PredOp]) -> bool {
    ops.iter()
        .rev()
        .skip(1)
        .find(|op| **op != PredOp::Honorific)
        .and_then(|op| op.aux_kind())
        == Some(PredOp::Benefactive)
}

fn inner_honorific_in(ops: &[PredOp]) -> bool {
    ops.len().checked_sub(2).is_some_and(|index| ops[index].is_honorific())
}

fn only_surface_tails_in(ops: &[PredOp]) -> bool {
    ops.iter().all(|op| {
        matches!(
            op,
            PredOp::Permission
                | PredOp::Causative
                | PredOp::CausativeLexical
                | PredOp::Desire
                | PredOp::Lexical(LexAux::Causative)
        )
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::EnumString)]
pub enum PredKind {
    Action,
    Descriptive,
    Existence,
    Copula,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Irregular {
    None,
    B,
    D,
    S,
    H,
    Reu,
    Reo,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ConjOverride {
    #[default]
    Auto,
    Regular,
    Reo,
    Reu,
    FinishedStem,
    FinishedNegatedCopula,
}

impl ConjOverride {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::FinishedStem | Self::FinishedNegatedCopula)
    }

    pub fn is_explicit_class(self) -> bool {
        matches!(self, Self::Regular | Self::Reo | Self::Reu)
    }
}

impl From<CollocationConj> for ConjOverride {
    fn from(conj: CollocationConj) -> Self {
        match conj {
            CollocationConj::Auto => Self::Auto,
            CollocationConj::Regular => Self::Regular,
            CollocationConj::Reo => Self::Reo,
            CollocationConj::Reu => Self::Reu,
        }
    }
}

fn conjugated_stem_text(form: &str, conj: ConjOverride) -> Option<&str> {
    if conj.is_finished() { Some(form) } else { form.strip_suffix('다') }
}

pub fn conjugation_class_is_ambiguous(form: &str, conj: ConjOverride) -> bool {
    !conj.is_explicit_class()
        && conjugated_stem_text(form, conj)
            .is_some_and(|stem| paradigm_matches(ParadigmClass::ReuAmbiguous, stem))
}

fn paradigm_matches(class: ParadigmClass, text: &str) -> bool {
    PARADIGM_ROWS.iter().any(|row| row.class == class && row.mode.accepts(row.stem, text))
}

const FINITE_USAGE: &str = "finite";
const ADNOMINAL_USAGE: &str = "adnominal";
const ADVERBIAL_USAGE: &str = "adverbial";
const A_FORM_USAGE: &str = "a_form";
const EU_USAGE: &str = "eu";

fn paradigm_supplement(text: &str, usage: &str) -> Option<String> {
    let row = PARADIGM_SUPPLEMENT_ROWS
        .iter()
        .find(|row| row.usage == usage && KeyMode::LastWord.accepts(row.stem, text))?;
    Some(format!("{}{}", &text[..text.len() - row.stem.len()], row.text))
}

fn supplement_for_ending(text: &str, ending: &str) -> Option<String> {
    let kept = ending
        .chars()
        .next()
        .and_then(|first| paradigm_supplement(text, first.encode_utf8(&mut [0; 4])));
    kept.or_else(|| paradigm_supplement(text, FINITE_USAGE))
}

const LIGHT_VERB_ENDINGS: &[&str] = &["시키", "하", "되"];
const LIGHT_VERB_ADNOMINALS: &[&str] = &["시킬", "할", "될"];

pub const POTENTIAL_TOPIC_TAILS: &[&str] = &["수는 있", "수도 있"];
const POTENTIAL_TAILS: &[&str] = &["수 있", "수는 있", "수도 있"];
const EXISTENCE_PHRASE_TAILS: &[&str] = &["이 있", "가 있", "은 있", "는 있", "도 있"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuxLayer {
    Potential { base_end: usize, sahen: bool },
    Benefactive { base_end: usize },
    Appearance,
}

pub fn is_existence_stem(stem: &str) -> bool {
    existence_root_ends(stem)
}

fn is_existence_phrase(text: &str) -> bool {
    EXISTENCE_PHRASE_TAILS.iter().any(|tail| text.ends_with(tail))
}

pub fn lexical_form(text: &str, kind: PredKind) -> Option<LexAux> {
    if kind == PredKind::Existence && text.ends_with("수 있") {
        return Some(LexAux::Potential);
    }
    if kind == PredKind::Existence && is_existence_phrase(text) {
        return Some(LexAux::ExistencePhrase);
    }
    if text.ends_with(" 주") {
        return Some(LexAux::Benefactive { spaced: true });
    }
    if kind == PredKind::Action
        && let Some(base) = text.strip_suffix('주')
        && !base.is_empty()
        && !base.ends_with(' ')
    {
        return Some(LexAux::Benefactive { spaced: false });
    }
    if kind == PredKind::Descriptive && text.ends_with("같") {
        return Some(LexAux::Appearance);
    }
    if text.ends_with("주시") {
        return Some(LexAux::BenefactiveHonorific);
    }
    if text.ends_with("오시") {
        return Some(LexAux::HonorificCome);
    }
    if text.ends_with("아니") {
        return Some(LexAux::CopulaNeg);
    }
    if text.ends_with("게 하") {
        return Some(LexAux::Causative);
    }
    None
}

const FUSED_AUX_KINDS: [TeAuxKind; 2] = [TeAuxKind::Try, TeAuxKind::Completive];

const CONNECTIVE_VOWELS: [u8; 7] =
    [jung::A, jung::EO, jung::YEO, jung::WA, jung::WO, jung::AE, jung::WAE];

fn ends_with_connective_vowel(base: &str) -> bool {
    base.chars()
        .next_back()
        .and_then(Syllable::from_char)
        .is_some_and(|last| last.jong == jong::NONE && CONNECTIVE_VOWELS.contains(&last.jung))
}

fn fused_aux_form(text: &str, kind: PredKind) -> Option<TeAuxKind> {
    if kind != PredKind::Action {
        return None;
    }
    FUSED_AUX_KINDS.iter().find_map(|&aux| {
        let head = text.strip_suffix(aux.korean_stem())?;
        ends_with_connective_vowel(head.strip_suffix(' ').unwrap_or(head)).then_some(aux)
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BecomeKind {
    Adjective,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PassiveForm {
    Doe,
    Eojida,
    GeDoe,
    Bada,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NegKind {
    Existence,
    Potential,
    KotoExistence,
    AdjEopt,
    Ji,
    Copula,
    Mal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
pub enum LexAux {
    Potential,
    Benefactive { spaced: bool },
    Appearance,
    BenefactiveHonorific,
    CopulaNeg,
    HonorificCome,
    Causative,
    ExistencePhrase,
}

pub const EXISTENCE_STEM: &str = "있";
const EXISTENCE_PREDICATE: &str = "있다";
const BENEFACTIVE_PREDICATE: &str = "주다";
pub const WHOLE_LEXICAL_HONORIFICS: [&str; 3] = ["드시", "주무시", "잡수시"];
const UNSPLIT_HONORIFICS: [&str; 2] = ["계시", "돌아가시"];

impl LexAux {
    pub fn kept_by_split_predicate(lead: LeadParticle, predicate: &str) -> Option<Self> {
        match predicate {
            EXISTENCE_PREDICATE if lead == LeadParticle::Subject => Some(Self::ExistencePhrase),
            BENEFACTIVE_PREDICATE => Some(Self::Benefactive { spaced: false }),
            _ => None,
        }
    }
}

const AN_ONLY_STEM_ENDINGS: [char; 2] = ['되', '지'];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Negator {
    #[default]
    An,
    Mot,
}

impl Negator {
    pub fn short_word(self) -> &'static str {
        match self {
            Self::An => "안",
            Self::Mot => "못",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Stem {
    pub text: String,
    pub kind: PredKind,
    pub irregular: Irregular,
    pub humble: Humble,
    pub progressive_stand_in: ProgressiveStandIn,
    pub source: Option<Arc<LexSource>>,
    pub origin: Option<Arc<Stem>>,
    pub layers: LayerStack,
    pub focus: Option<StemFocus>,
    pub fused_aux: Option<TeAuxKind>,
    pub korean_adjective: bool,
    pub text_origin: Option<Arc<TextOrigin>>,
    pub lex: LexRecords,
    pub japanese_negator: Negator,
    pub ability_denied_with_mot: bool,
}

thread_local! {
    static RECORD_TEXT_ORIGIN: Cell<bool> = const { Cell::new(false) };
}

pub struct TextOriginScope {
    previous: bool,
}

impl TextOriginScope {
    pub fn enter(on: bool) -> Self {
        Self { previous: RECORD_TEXT_ORIGIN.with(|cell| cell.replace(on)) }
    }
}

impl Drop for TextOriginScope {
    fn drop(&mut self) {
        RECORD_TEXT_ORIGIN.with(|cell| cell.set(self.previous));
    }
}

#[derive(Clone, Debug)]
pub struct TextOrigin {
    pub source: TextSource,
    owner: Option<u32>,
}

#[derive(Clone, Debug)]
pub enum TextSource {
    Gloss(Arc<str>),
    Collocation(Arc<str>),
    Rule(&'static Location<'static>),
}

impl TextOrigin {
    fn recorded(source: impl FnOnce() -> TextSource) -> Option<Arc<Self>> {
        RECORD_TEXT_ORIGIN
            .with(Cell::get)
            .then(|| Arc::new(Self { source: source(), owner: None }))
    }

    fn rule(site: &'static Location<'static>) -> Option<Arc<Self>> {
        Self::recorded(|| TextSource::Rule(site))
    }

    fn gloss(form: &str) -> Option<Arc<Self>> {
        Self::recorded(|| TextSource::Gloss(Arc::from(form)))
    }

    pub fn owner(&self) -> Option<usize> {
        self.owner.and_then(|token| usize::try_from(token).ok())
    }

    pub fn label(&self) -> String {
        match &self.source {
            TextSource::Gloss(form) => format!("gloss:{form}"),
            TextSource::Collocation(phrase) => format!("collocation:{phrase}"),
            TextSource::Rule(site) => format!("rust:{}:{}", site.file(), site.line()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StemFocus {
    Topic,
    Also,
    Contrast,
}

impl StemFocus {
    pub fn negation_particle(self) -> &'static str {
        match self {
            StemFocus::Topic | StemFocus::Contrast => "는",
            StemFocus::Also => "도",
        }
    }

    pub fn affirmative_tail(self) -> &'static str {
        match self {
            StemFocus::Topic | StemFocus::Contrast => "기는 하",
            StemFocus::Also => "기도 하",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct LayerStack(Option<Arc<LayerData>>);

#[derive(Clone, Debug)]
pub struct LayerData {
    pub root: Arc<Stem>,
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug)]
pub struct LexSource {
    pub lemma: Arc<str>,
    pub via: LexVia,
    pub absorbed_prefix: Option<Arc<str>>,
}

impl LexSource {
    pub fn new(lemma: Arc<str>, via: LexVia) -> Self {
        Self { lemma, via, absorbed_prefix: None }
    }

    fn is_compound_lemma(&self, compound: &str) -> bool {
        self.absorbed_prefix
            .as_ref()
            .and_then(|prefix| compound.strip_prefix(prefix.as_ref()))
            .is_some_and(|rest| rest == self.lemma.as_ref())
    }
}

pub const SUFFICIENT_PREFIX: &str = "충분히 ";
pub const INSUFFICIENT_PREFIX: &str = "덜 ";
pub const KNOW_LEMMA: &str = "知る";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LexVia {
    Dictionary,
    Collocation { resultative: bool, past_state: bool },
    Compound,
    CompoundPhrase { entry: u32, tokens: usize },
    Negated,
    ShapedRoot,
    Rewritten,
    AdverbBecome,
    CopulaStay,
}

impl LexVia {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dictionary => "dictionary",
            Self::Collocation { resultative: true, .. } => "collocation_resultative",
            Self::Collocation { past_state: true, .. } => "collocation_past_state",
            Self::Collocation { .. } => "collocation",
            Self::Compound => "compound",
            Self::CompoundPhrase { .. } => "compound_phrase",
            Self::Negated => "negated",
            Self::ShapedRoot => "shaped_root",
            Self::Rewritten => "rewritten",
            Self::AdverbBecome => "adverb_become",
            Self::CopulaStay => "copula_stay",
        }
    }
}

impl PartialEq for Stem {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.kind == other.kind
            && self.korean_kind() == other.korean_kind()
            && self.irregular == other.irregular
            && self.aux() == other.aux()
            && self.humble == other.humble
            && self.progressive_stand_in == other.progressive_stand_in
    }
}

impl Eq for Stem {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Humble {
    No,
    Offer,
    Formal,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProgressiveStandIn {
    #[default]
    No,
    ImperativeHomograph,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum EuShape {
    Vowel,
    Rieul,
    Consonant,
}

impl Stem {
    #[track_caller]
    pub fn new(text: impl Into<String>, kind: PredKind) -> Self {
        let text = text.into();
        let irregular = detect_irregular(&text, kind);
        Self {
            text,
            kind,
            irregular,
            humble: Humble::No,
            progressive_stand_in: ProgressiveStandIn::No,
            source: None,
            origin: None,
            layers: LayerStack::default(),
            focus: None,
            fused_aux: None,
            korean_adjective: false,
            text_origin: TextOrigin::rule(Location::caller()),
            lex: LexRecords::default(),
            japanese_negator: Negator::An,
            ability_denied_with_mot: false,
        }
    }

    #[track_caller]
    pub fn regular(text: impl Into<String>, kind: PredKind) -> Self {
        Self {
            text: text.into(),
            kind,
            irregular: Irregular::None,
            humble: Humble::No,
            progressive_stand_in: ProgressiveStandIn::No,
            source: None,
            origin: None,
            layers: LayerStack::default(),
            focus: None,
            fused_aux: None,
            korean_adjective: false,
            text_origin: TextOrigin::rule(Location::caller()),
            lex: LexRecords::default(),
            japanese_negator: Negator::An,
            ability_denied_with_mot: false,
        }
    }

    #[track_caller]
    pub fn lexical(text: impl Into<String>, kind: PredKind) -> Self {
        Self::new(text, kind).mark_lexical()
    }

    pub fn mark_lexical(mut self) -> Self {
        if !self.has_no_ops() {
            return self;
        }
        self.fused_aux = fused_aux_form(&self.text, self.kind);
        if let Some(lex) = lexical_form(&self.text, self.kind) {
            self.push_layer_marker(Layer::marker(LayerOp::Lexical(lex), self.kind));
        }
        self
    }

    fn tag_layer(&self, mut layer: Layer) -> Layer {
        if let LayerOp::Honorific { come } = &mut layer.op {
            *come = gloss_shape::ends_come_honorific(&self.text);
        }
        layer
    }

    pub fn light_verb_noun(&self) -> Option<&str> {
        let potential = POTENTIAL_TAILS.iter().find_map(|tail| self.text.strip_suffix(tail));
        let (verb, endings) = match potential {
            Some(adnominal) => (adnominal.trim_end(), LIGHT_VERB_ADNOMINALS),
            None => (self.text.as_str(), LIGHT_VERB_ENDINGS),
        };
        endings
            .iter()
            .find_map(|ending| verb.strip_suffix(ending))
            .map(str::trim_end)
            .filter(|noun| !noun.is_empty())
    }

    pub fn outer_op(&self) -> Option<PredOp> {
        layer::outer_pred(&self.layers.0.as_ref()?.layers)
    }

    pub fn outer_layer(&self) -> Option<&Layer> {
        self.layers.0.as_ref()?.layers.iter().rev().find(|layer| layer.op != LayerOp::Prefix)
    }

    pub fn without_outer_layer(&self, op: LayerOp) -> Option<Stem> {
        let data = self.layers.0.as_ref()?;
        let last = data.layers.last()?;
        if last.op != op {
            return None;
        }
        let below = self.text.strip_suffix(last.tail.as_ref())?;
        let text = last.honored_below.as_deref().unwrap_or(below);
        let mut layers = data.layers.clone();
        layers.pop();
        let kind = layers.last().map_or(data.root.kind, |layer| layer.out);
        let mut inner = Stem::new(text, kind);
        inner.text_origin = data.root.text_origin.clone();
        if layers.is_empty() {
            inner.origin = Some(data.root.clone());
        } else {
            inner.layers =
                LayerStack(Some(Arc::new(LayerData { root: data.root.clone(), layers })));
        }
        Some(inner)
    }

    pub fn layer_data(&self) -> Option<&LayerData> {
        self.layers.0.as_deref()
    }

    fn ends_in_lexical_honorific(&self) -> bool {
        let mut lexemes = WHOLE_LEXICAL_HONORIFICS.iter().chain(&UNSPLIT_HONORIFICS);
        lexemes.any(|lexeme| self.text.ends_with(lexeme))
    }

    pub fn is_honorific_si(&self) -> bool {
        let Some(data) = self.layers.0.as_ref() else {
            return self.ends_in_lexical_honorific();
        };
        for layer in data.layers.iter().rev() {
            match layer.op {
                LayerOp::Prefix => {}
                LayerOp::Honorific { .. }
                | LayerOp::HonorificCome
                | LayerOp::ProgressiveHonorific
                | LayerOp::BenefactiveHonorific
                | LayerOp::Lexical(LexAux::HonorificCome | LexAux::BenefactiveHonorific) => {
                    return true;
                }
                _ if layer.honored_below.is_some() => return true,
                _ if layer.join == Join::Marker => {}
                _ => return false,
            }
        }
        self.ends_in_lexical_honorific()
    }

    pub fn has_no_ops(&self) -> bool {
        self.layers.0.is_none() || self.layer_ops().is_empty()
    }

    pub fn outer_aux_kind(&self) -> Option<PredOp> {
        self.outer_op().and_then(PredOp::aux_kind)
    }

    pub fn aux(&self) -> Option<AuxLayer> {
        match self.outer_aux_kind()? {
            PredOp::Potential { sahen } => {
                let tail = POTENTIAL_TAILS.iter().find(|tail| self.text.ends_with(**tail));
                debug_assert!(tail.is_some(), "{:?}", self.text);
                Some(AuxLayer::Potential {
                    base_end: self.text.len().checked_sub(tail?.len())?,
                    sahen,
                })
            }
            PredOp::Benefactive => {
                let spaced = self.outer_is_spaced_benefactive() && self.text.ends_with(" 주");
                let suffix = if spaced { " 주" } else { "주" };
                debug_assert!(self.text.ends_with(suffix), "{:?}", self.text);
                Some(AuxLayer::Benefactive {
                    base_end: self.text.len().checked_sub(suffix.len())?,
                })
            }
            PredOp::Appearance => Some(AuxLayer::Appearance),
            _ => None,
        }
    }

    pub fn outer_is_potential(&self) -> bool {
        matches!(self.outer_aux_kind(), Some(PredOp::Potential { .. }))
    }

    pub fn states_plain_ability(&self) -> bool {
        let innermost = self
            .layers
            .0
            .as_ref()
            .and_then(|data| data.layers.iter().find_map(|layer| layer.op.pred()));
        matches!(innermost, Some(PredOp::Potential { .. }))
    }

    pub fn outer_is_benefactive(&self) -> bool {
        self.outer_aux_kind() == Some(PredOp::Benefactive)
    }

    pub fn inner_is_benefactive(&self) -> bool {
        inner_benefactive_in(&self.layer_ops())
    }

    pub fn outer_is_lexical_benefactive(&self) -> bool {
        matches!(self.outer_op(), Some(PredOp::Lexical(LexAux::Benefactive { .. })))
    }

    pub fn outer_is_spaced_benefactive(&self) -> bool {
        matches!(
            self.outer_op(),
            Some(PredOp::Benefactive | PredOp::Lexical(LexAux::Benefactive { spaced: true }))
        )
    }

    pub fn outer_is_benefactive_honorific(&self) -> bool {
        matches!(
            self.outer_op(),
            Some(PredOp::BenefactiveHonorific | PredOp::Lexical(LexAux::BenefactiveHonorific))
        )
    }

    pub fn outer_negate_kind(&self) -> Option<NegKind> {
        match self.outer_op() {
            Some(PredOp::Negate(kind)) => Some(kind),
            Some(PredOp::Lexical(LexAux::CopulaNeg)) => Some(NegKind::Copula),
            _ => None,
        }
    }

    pub fn outer_is_copula_neg(&self) -> bool {
        self.outer_negate_kind() == Some(NegKind::Copula)
    }

    pub fn outer_is_honorific_come(&self) -> bool {
        matches!(
            self.outer_op(),
            Some(PredOp::HonorificCome | PredOp::Lexical(LexAux::HonorificCome))
        )
    }

    pub fn inner_is_honorific(&self) -> bool {
        inner_honorific_in(&self.layer_ops())
    }

    pub fn outer_is_become(&self) -> bool {
        matches!(self.outer_op(), Some(PredOp::Become(_)))
    }

    pub fn outer_is_preparative(&self) -> bool {
        self.outer_layer().is_some_and(|layer| layer.op == LayerOp::TeAux(TeAuxKind::Preparative))
    }

    pub fn outer_passive_form(&self) -> Option<PassiveForm> {
        match self.outer_op() {
            Some(PredOp::Passive { form, .. }) => Some(form),
            _ => None,
        }
    }

    pub fn outer_is_passive_doe(&self) -> bool {
        matches!(self.outer_passive_form(), Some(PassiveForm::Doe | PassiveForm::GeDoe))
    }

    pub fn outer_is_passive_ge_doe(&self) -> bool {
        self.outer_passive_form() == Some(PassiveForm::GeDoe)
    }

    pub fn outer_is_passive_bada(&self) -> bool {
        self.outer_passive_form() == Some(PassiveForm::Bada)
    }

    pub fn takes_written_te_form(&self) -> bool {
        matches!(self.outer_op(), Some(PredOp::Passive { .. } | PredOp::Become(_)))
    }

    pub fn outer_is_progressive(&self) -> bool {
        self.outer_op() == Some(PredOp::Progressive)
    }

    pub fn outer_is_existence_aux(&self) -> bool {
        matches!(
            self.outer_op(),
            Some(
                PredOp::Progressive
                    | PredOp::Resultative
                    | PredOp::KotoExistence
                    | PredOp::Potential { .. }
                    | PredOp::Lexical(LexAux::Potential)
            )
        )
    }

    pub fn outer_is_gyeot(&self) -> bool {
        self.outer_op() == Some(PredOp::Gyeot)
    }

    pub fn outer_is_permission(&self) -> bool {
        self.outer_op() == Some(PredOp::Permission)
    }

    pub fn outer_is_causative(&self) -> bool {
        matches!(
            self.outer_op(),
            Some(PredOp::Causative | PredOp::CausativeLexical | PredOp::Lexical(LexAux::Causative))
        )
    }

    pub fn outer_is_causative_marker(&self) -> bool {
        self.outer_layer().is_some_and(|layer| {
            layer.join == Join::Marker && matches!(layer.op, LayerOp::Causative(_))
        })
    }

    pub fn outer_is_desire(&self) -> bool {
        self.outer_op() == Some(PredOp::Desire)
    }

    pub fn outer_necessity(&self) -> Option<Necessity> {
        match self.outer_layer()?.op {
            LayerOp::Obligation(necessity, _) => Some(necessity),
            _ => None,
        }
    }

    pub fn has_necessity_layer(&self) -> bool {
        self.layer_data().is_some_and(|data| {
            data.layers.iter().any(|layer| matches!(layer.op, LayerOp::Obligation(..)))
        })
    }

    pub fn ops_only_surface_tails(&self) -> bool {
        only_surface_tails_in(&self.layer_ops())
    }

    pub fn is_excess(&self) -> bool {
        let Some(data) = &self.layers.0 else {
            return false;
        };
        for layer in data.layers.iter().rev() {
            match layer.op {
                LayerOp::Past => return false,
                LayerOp::Prefix => return layer.tail == "너무 ",
                _ => {}
            }
        }
        false
    }

    pub fn is_sufficient_compound(&self) -> bool {
        self.layer_slice().last().is_some_and(|layer| {
            layer.op == LayerOp::Prefix && layer.tail == SUFFICIENT_PREFIX
        })
    }

    pub fn is_baked_past(&self) -> bool {
        self.layer_slice()
            .iter()
            .rev()
            .find(|layer| layer.join != Join::Marker)
            .is_some_and(|layer| layer.op == LayerOp::Past && layer.korean_only)
    }

    pub fn is_closed(&self) -> bool {
        self.layers.0.as_ref().and_then(|data| data.layers.last()).is_some_and(|last| last.closed)
    }

    pub fn realizes_question(&self) -> bool {
        self.layer_slice()
            .iter()
            .rev()
            .find(|layer| layer.join != Join::Marker && layer.op != LayerOp::Prefix)
            .is_some_and(|layer| layer.question)
    }

    pub fn layer_slice(&self) -> &[Layer] {
        self.layers.0.as_ref().map_or(&[], |data| data.layers.as_slice())
    }

    pub fn wraps(&self, inner: &Stem) -> bool {
        self.text != inner.text || self.layer_slice().len() > inner.layer_slice().len()
    }

    pub fn mark_excess(&mut self) {
        if !self.is_excess() {
            let layer = Layer::owned(LayerOp::Prefix, Join::Marker, "너무 ".to_owned(), self.kind);
            self.push_layer_marker(layer);
        }
    }

    pub fn korean_kind(&self) -> PredKind {
        if self.kind == PredKind::Action && self.korean_adjective {
            PredKind::Descriptive
        } else {
            self.kind
        }
    }

    pub fn negated_by(mut self, negator: Negator) -> Self {
        self.japanese_negator = negator;
        self
    }

    pub fn negator(&self) -> Negator {
        let verbal = self.kind == PredKind::Action
            && !self.korean_adjective
            && !self.text.ends_with(AN_ONLY_STEM_ENDINGS);
        if verbal { self.japanese_negator } else { Negator::An }
    }

    pub fn denies_ability_with_mot(&self) -> bool {
        let root = self.layer_data().map_or(self, |data| &*data.root);
        self.outer_is_potential() && (self.ability_denied_with_mot || root.ability_denied_with_mot)
    }

    pub fn with_korean_adjective(mut self, on: bool) -> Self {
        self.korean_adjective = on;
        self
    }

    pub fn inherit_source(mut self, base: &Stem) -> Self {
        self.source = base.source.clone();
        self.with_text_origin_of(base)
    }

    pub fn with_text_origin_of(mut self, base: &Stem) -> Self {
        self.text_origin = base.text_origin.clone();
        self.lex = base.lex.clone();
        self
    }

    pub fn with_owner(mut self, token: impl FnOnce() -> Option<usize>) -> Self {
        let Some(origin) = self.text_origin.as_mut().filter(|origin| origin.owner.is_none()) else {
            return self;
        };
        let Some(token) = token().and_then(|token| u32::try_from(token).ok()) else {
            return self;
        };
        Arc::make_mut(origin).owner = Some(token);
        if let Some(origin) = self.root_origin_mut().filter(|origin| origin.owner.is_none()) {
            origin.owner = Some(token);
        }
        self
    }

    fn root_origin_mut(&mut self) -> Option<&mut TextOrigin> {
        let data = self.layers.0.as_mut()?;
        data.root.text_origin.as_ref()?;
        let root = Arc::make_mut(&mut Arc::make_mut(data).root);
        root.text_origin.as_mut().map(Arc::make_mut)
    }

    fn set_text_source(&mut self, source: impl Fn() -> TextSource) {
        if let Some(origin) = self.text_origin.as_mut() {
            Arc::make_mut(origin).source = source();
        }
        if let Some(origin) = self.root_origin_mut() {
            origin.source = source();
        }
    }

    pub fn with_closed(mut self) -> Self {
        match &mut self.layers.0 {
            Some(data) if !data.layers.is_empty() => {
                if let Some(last) = Arc::make_mut(data).layers.last_mut() {
                    last.closed = true;
                }
            }
            _ => {
                let mut marker = Layer::marker(LayerOp::Phrase, self.kind);
                marker.closed = true;
                self.push_layer_marker(marker);
            }
        }
        self
    }

    pub fn with_idiom(mut self) -> Self {
        self.push_layer_marker(Layer::marker(LayerOp::Idiom, self.kind));
        self
    }

    pub fn is_idiom(&self) -> bool {
        let last = self.layers.0.as_ref().and_then(|data| data.layers.last());
        last.is_some_and(|last| last.op == LayerOp::Idiom)
    }

    pub fn is_bare(&self) -> bool {
        self.layers.0.is_none()
    }

    pub fn before_causative(&self) -> Option<Stem> {
        let data = self.layers.0.as_ref()?;
        let LayerOp::Causative(form) = data.layers.last()?.op else {
            return None;
        };
        let noun_root = form == crate::layer::CausativeForm::Sikida;
        let on_root = noun_root;
        let mut inner = if data.layers.len() == 1 && !on_root {
            (*data.root).clone()
        } else if data.layers.len() == 1 {
            Stem::regular(data.root.text.clone(), data.root.kind)
                .with_text_origin_of(&data.root)
                .derived_from(self)
        } else {
            self.without_outer_layer(LayerOp::Causative(form))?
        };
        if noun_root {
            inner.text.push('하');
            inner = inner.with_source("為る", LexVia::Dictionary);
        }
        Some(inner)
    }

    fn push_layer_marker(&mut self, layer: Layer) {
        let layer = self.tag_layer(layer);
        match &mut self.layers.0 {
            Some(data) => Arc::make_mut(data).layers.push(layer),
            None => {
                let base = self.clone();
                self.record_on(&base, layer);
            }
        }
    }

    pub fn marked(mut self, op: PredOp) -> Self {
        self.push_layer_marker(Layer::pred_marker(op, self.kind));
        self
    }

    pub fn marked_on(self, base: &Stem, op: PredOp) -> Self {
        let layer = Layer::pred_marker(op, self.kind);
        self.with_layer(base, layer)
    }

    pub fn with_source(mut self, lemma: impl Into<Arc<str>>, via: LexVia) -> Self {
        let lemma = lemma.into();
        if matches!(via, LexVia::Collocation { .. }) {
            self.set_text_source(|| TextSource::Collocation(lemma.clone()));
        }
        self.source = Some(Arc::new(LexSource::new(lemma, via)));
        self
    }

    pub fn with_absorbed_prefix(mut self, prefix_lemma: impl Into<Arc<str>>) -> Self {
        if let Some(source) = self.source.as_mut() {
            Arc::make_mut(source).absorbed_prefix = Some(prefix_lemma.into());
        }
        self
    }

    pub fn lexical_negated(self, lemma: impl Into<Arc<str>>) -> Self {
        self.with_source(lemma, LexVia::Negated)
    }

    pub fn is_collocation(&self) -> bool {
        self.source.as_ref().is_some_and(|source| matches!(source.via, LexVia::Collocation { .. }))
    }

    pub fn is_dictionary_gloss(&self, gloss: &str) -> bool {
        self.text == gloss && !self.is_collocation()
    }

    pub fn descends_from(&self, base: &Stem) -> bool {
        let (own_root, base_root) = (self.lineage_root(), base.lineage_root());
        own_root.text == base_root.text
            || (self.layers.0.is_some() && own_root.shares_source_with(base_root))
    }

    fn shares_source_with(&self, base: &Stem) -> bool {
        match (&self.source, &base.source) {
            (Some(own), Some(other)) => own.lemma == other.lemma,
            _ => false,
        }
    }

    pub fn derived_from(mut self, base: &Stem) -> Self {
        self.origin = Some(base.lineage_origin());
        self
    }

    fn lineage_origin(&self) -> Arc<Stem> {
        match &self.layers.0 {
            Some(data) => data.root.clone(),
            None => Arc::new(self.clone()),
        }
    }

    fn lineage_root(&self) -> &Stem {
        let layer_root = match &self.layers.0 {
            Some(data) => &*data.root,
            None => self,
        };
        match &layer_root.origin {
            Some(origin) => origin.lineage_root(),
            None => layer_root,
        }
    }

    pub fn is_idiomatic_collocation(&self) -> bool {
        self.source.as_ref().is_some_and(|source| {
            matches!(source.via, LexVia::Collocation { resultative: false, past_state: false })
        })
    }

    pub fn is_resultative_collocation(&self) -> bool {
        self.source.as_ref().is_some_and(|source| {
            matches!(source.via, LexVia::Collocation { resultative: true, .. })
        })
    }

    pub fn is_past_state_collocation(&self) -> bool {
        self.source.as_ref().is_some_and(|source| {
            matches!(source.via, LexVia::Collocation { past_state: true, .. })
        })
    }

    pub fn is_lexical_negated(&self) -> bool {
        self.source.as_ref().is_some_and(|source| source.via == LexVia::Negated)
    }

    pub fn carries_adverb(&self) -> bool {
        self.lineage_root()
            .source
            .as_ref()
            .is_some_and(|source| source.via == LexVia::AdverbBecome)
    }

    pub fn in_copula_stay(self) -> Self {
        let Some(lemma) = self.source.as_ref().map(|source| source.lemma.clone()) else {
            return self;
        };
        if self.is_dictionary_gloss(EXISTENCE_STEM) {
            self.with_source(lemma, LexVia::CopulaStay)
        } else {
            self
        }
    }

    pub fn is_copula_stay(&self) -> bool {
        self.source.as_ref().is_some_and(|source| source.via == LexVia::CopulaStay)
    }

    pub fn has_source_lemma(&self, lemmas: &[&str]) -> bool {
        self.source.as_ref().is_some_and(|source| lemmas.contains(&source.lemma.as_ref()))
    }

    pub fn has_compound_source_lemma(&self, compound: &str) -> bool {
        self.source.as_ref().is_some_and(|source| source.is_compound_lemma(compound))
    }

    pub fn has_source_lemma_suffix(&self, suffix: &str) -> bool {
        self.source.as_ref().is_some_and(|source| source.lemma.ends_with(suffix))
    }

    pub fn is_sourced(&self, lemmas: &[&str], via: LexVia) -> bool {
        self.source
            .as_ref()
            .is_some_and(|source| source.via == via && lemmas.contains(&source.lemma.as_ref()))
    }

    #[inline]
    pub fn with_layer(mut self, base: &Stem, layer: Layer) -> Self {
        self.record_on(base, layer);
        self
    }

    pub fn with_layers_of(self, original: &Stem) -> Self {
        let Some(data) = original.layer_data().filter(|data| !data.layers.is_empty()) else {
            return self;
        };
        let root_text = original
            .text
            .strip_prefix(data.root.text.as_str())
            .and_then(|tails| self.text.strip_suffix(tails))
            .unwrap_or(data.root.text.as_str());
        let root = Stem::new(root_text, data.root.kind).with_text_origin_of(&data.root);
        data.layers
            .iter()
            .fold(root, |below, layer| self.clone().with_layer(&below, layer.clone()))
    }

    fn record_on(&mut self, base: &Stem, layer: Layer) {
        let layer = self.tag_layer(layer);
        self.focus = base.focus;
        self.text_origin = base.text_origin.clone();
        let (root, mut layers) = match &base.layers.0 {
            Some(data) => (data.root.clone(), data.layers.clone()),
            None => (Arc::new(base.clone()), Vec::new()),
        };
        layers.push(layer);
        self.layers = LayerStack(Some(Arc::new(LayerData { root, layers })));
    }

    pub fn insert_prefix(&mut self, prefix: &str) {
        let base = self.clone();
        self.text.insert_str(0, prefix);
        let mut layer = Layer::prefix(prefix, base.kind);
        layer.closed = base.is_closed();
        self.record_on(&base, layer);
    }

    pub fn reset_layers(&mut self) {
        self.layers = LayerStack::default();
    }

    pub fn with_text_layer(mut self, root: Stem, layer: Layer) -> Self {
        let layer = self.tag_layer(layer);
        self.text_origin = root.text_origin.clone();
        let root = Arc::new(root);
        self.layers = LayerStack(Some(Arc::new(LayerData { root, layers: vec![layer] })));
        self
    }

    pub fn layer_ops(&self) -> Vec<PredOp> {
        match &self.layers.0 {
            Some(data) => layer::pred_sequence(&data.layers),
            None => Vec::new(),
        }
    }

    pub fn with_focus(mut self, focus: Option<StemFocus>) -> Self {
        self.focus = focus;
        self
    }

    pub fn with_humble(mut self, humble: Humble) -> Self {
        self.humble = humble;
        self
    }

    pub fn with_progressive_stand_in(mut self, stand_in: ProgressiveStandIn) -> Self {
        self.progressive_stand_in = stand_in;
        self
    }

    pub fn as_honorific_si(self) -> Self {
        let last = self.layers.0.as_ref().and_then(|data| data.layers.last());
        let stacked = last
            .is_some_and(|last| matches!(last.op, LayerOp::Honorific { .. } | LayerOp::HonorificCome));
        if stacked { self } else { self.marked(PredOp::Honorific) }
    }

    pub fn with_prefix(&self, prefix: &str) -> Self {
        let text = format!("{prefix}{}", self.text);
        let prefixed = Self {
            text,
            kind: self.kind,
            irregular: self.irregular,
            humble: Humble::No,
            progressive_stand_in: ProgressiveStandIn::No,
            source: self
                .source
                .as_ref()
                .map(|source| Arc::new(LexSource { via: LexVia::Compound, ..(**source).clone() })),
            origin: None,
            layers: LayerStack::default(),
            focus: None,
            fused_aux: None,
            korean_adjective: self.korean_adjective,
            text_origin: self.text_origin.clone(),
            lex: self.lex.clone(),
            japanese_negator: self.japanese_negator,
            ability_denied_with_mot: self.ability_denied_with_mot,
        };
        let mut layer = Layer::prefix(prefix, self.kind);
        layer.closed = self.is_closed();
        let prefixed = prefixed.with_layer(self, layer);
        prefixed.mark_lexical()
    }

    pub fn from_entry(entry: EntryRef<'_>, kind: PredKind) -> Option<Self> {
        Self::from_entry_korean(entry, kind, false)
    }

    pub fn from_entry_korean(
        entry: EntryRef<'_>,
        kind: PredKind,
        korean_adjective: bool,
    ) -> Option<Self> {
        let mut stem =
            Self::from_dictionary_form_korean(entry.korean, kind, entry.conj, korean_adjective)?;
        stem.lex.push(|| LexRecord::of_entry(SelectStage::PredicateStem, &entry, entry.korean, None));
        Some(stem)
    }

    pub fn from_dictionary_form(form: &str, kind: PredKind) -> Option<Self> {
        Self::from_dictionary_form_with(form, kind, ConjOverride::Auto)
    }

    pub fn from_dictionary_form_with(
        form: &str,
        kind: PredKind,
        conj: ConjOverride,
    ) -> Option<Self> {
        Self::from_dictionary_form_korean(form, kind, conj, false)
    }

    pub fn from_dictionary_form_korean(
        form: &str,
        kind: PredKind,
        conj: ConjOverride,
        korean_adjective: bool,
    ) -> Option<Self> {
        let origin = || TextOrigin::gloss(form);
        Self::from_form_recorded(form, kind, conj, korean_adjective, origin)
    }

    #[track_caller]
    pub fn from_rule_form(form: &str, kind: PredKind) -> Option<Self> {
        let site = Location::caller();
        let origin = || TextOrigin::rule(site);
        Self::from_form_recorded(form, kind, ConjOverride::Auto, false, origin)
    }

    fn from_form_recorded(
        form: &str,
        kind: PredKind,
        conj: ConjOverride,
        korean_adjective: bool,
        origin: impl FnOnce() -> Option<Arc<TextOrigin>>,
    ) -> Option<Self> {
        let stem = conjugated_stem_text(form, conj)?;
        match conj {
            ConjOverride::FinishedStem => {
                return Some(Self { text_origin: origin(), ..Self::new(stem, kind) });
            }
            ConjOverride::FinishedNegatedCopula => {
                let stem = Self { text_origin: origin(), ..Self::new(stem, kind) };
                return Some(stem.marked(PredOp::Negate(NegKind::Copula)));
            }
            _ => {}
        }
        if stem.is_empty() {
            return None;
        }
        let kind = if stem == "이" {
            PredKind::Copula
        } else if is_existence_stem(stem) {
            PredKind::Existence
        } else {
            kind
        };
        let mut stem = Self::new(stem, kind).with_korean_adjective(korean_adjective);
        stem.text_origin = origin();
        stem.irregular = detect_irregular(&stem.text, stem.korean_kind());
        let mut stem = stem.mark_lexical();
        match conj {
            ConjOverride::Auto => {}
            ConjOverride::Regular => stem.irregular = Irregular::None,
            ConjOverride::Reo => stem.irregular = Irregular::Reo,
            ConjOverride::Reu => stem.irregular = Irregular::Reu,
            ConjOverride::FinishedStem | ConjOverride::FinishedNegatedCopula => {}
        }
        Some(stem)
    }

    pub fn from_dictionary_predicate(
        form: &str,
        kind: PredKind,
        kept: Option<LexAux>,
        conj: ConjOverride,
    ) -> Option<Self> {
        let mut stem = Self::from_dictionary_form_with(form, kind, conj)?;
        if stem.has_no_ops()
            && let Some(kept) = kept
        {
            stem.push_layer_marker(Layer::marker(LayerOp::Lexical(kept), stem.kind));
        }
        Some(stem)
    }

    pub fn is_copula_like(&self) -> bool {
        (self.kind == PredKind::Copula && self.text.ends_with('이')) || self.outer_is_copula_neg()
    }

    fn is_state_named_by_closed_noun(&self) -> bool {
        self.kind == PredKind::Descriptive
            && self
                .text
                .strip_suffix('이')
                .and_then(hangul::last_syllable)
                .is_some_and(|before| before.jong != jong::NONE)
    }

    pub fn a_form(&self) -> String {
        self.supplemented(paradigm_supplement(&self.text, A_FORM_USAGE)).unsupplemented_a_form()
    }

    fn contracting_copula_noun(&self) -> Option<&str> {
        let noun = self.text.strip_suffix('이')?;
        (self.kind == PredKind::Copula && !hangul::has_coda(noun)).then_some(noun)
    }

    fn unsupplemented_a_form(&self) -> String {
        if self.is_copula_like() {
            if let Some(noun) = self.contracting_copula_noun() {
                return format!("{noun}여");
            }
            return format!("{}어", self.text);
        }
        if self.is_state_named_by_closed_noun() {
            return format!("{}어", self.text);
        }
        let Some(last) = hangul::last_syllable(&self.text) else {
            return format!("{}어", self.text);
        };
        if last == Syllable::new(cho::H, jung::A, jong::NONE) {
            return hangul::replace_last(&self.text, last.with_jung(jung::AE));
        }
        if self.is_boep_class() {
            return hangul::replace_last(&self.text, last.with_jong(jong::NONE).with_jung(jung::WAE));
        }
        match self.irregular {
            Irregular::B => {
                let base = hangul::set_last_jong(&self.text, jong::NONE);
                let vowel = if paradigm_matches(ParadigmClass::BWaVowel, &self.text) {
                    "와"
                } else {
                    "워"
                };
                base + vowel
            }
            Irregular::D => hangul::set_last_jong(&self.text, jong::L) + harmony(last),
            Irregular::S => hangul::set_last_jong(&self.text, jong::NONE) + harmony(last),
            Irregular::H => {
                let vowel = match last.jung {
                    jung::YA => jung::YAE,
                    jung::YEO => jung::YE,
                    jung::EO if !ends_with_demonstrative_heo(&self.text) => jung::E,
                    _ => jung::AE,
                };
                hangul::replace_last(&self.text, last.with_jong(jong::NONE).with_jung(vowel))
            }
            Irregular::Reu => {
                reu_a_form(&self.text).unwrap_or_else(|| regular_a_form(&self.text, last))
            }
            Irregular::Reo => format!("{}러", self.text),
            Irregular::None => regular_a_form(&self.text, last),
        }
    }

    fn supplemented(&self, supplement: Option<String>) -> Cow<'_, Stem> {
        match supplement {
            Some(text) if text != self.text => {
                let mut stem = self.clone();
                stem.irregular = detect_irregular(&text, stem.korean_kind());
                stem.text = text;
                Cow::Owned(stem)
            }
            _ => Cow::Borrowed(self),
        }
    }

    fn base_for_ending(&self, ending: &str) -> Cow<'_, Stem> {
        self.supplemented(supplement_for_ending(&self.text, ending))
    }

    fn finite_base(&self) -> Cow<'_, Stem> {
        self.supplemented(paradigm_supplement(&self.text, FINITE_USAGE))
    }

    fn usage_supplement(&self, usage: &str) -> Option<Stem> {
        let text = paradigm_supplement(&self.text, usage)?;
        Some(self.supplemented(Some(text)).into_owned())
    }

    pub fn adnominal_supplement(&self) -> Option<Stem> {
        self.usage_supplement(ADNOMINAL_USAGE)
    }

    pub fn adverbial_supplement(&self) -> Option<Stem> {
        self.usage_supplement(ADVERBIAL_USAGE)
    }

    pub fn past(&self) -> Stem {
        self.dated_by(Layer::past(self.kind))
    }

    pub fn past_korean_only(&self) -> Stem {
        self.dated_by(Layer::past_korean_only(self.kind))
    }

    fn dated_by(&self, layer: Layer) -> Stem {
        let base = self.finite_base();
        let dated = Stem::regular(hangul::set_last_jong(&base.a_form(), jong::SS), self.kind);
        dated.with_layer(self, layer)
    }

    pub fn ends_with_honorific_si(&self) -> bool {
        (self.is_honorific_si() || paradigm_matches(ParadigmClass::HonorificSiStem, &self.text))
            && hangul::last_syllable(&self.text) == Some(Syllable::new(cho::S, jung::I, jong::NONE))
    }

    pub fn is_adnominal_only(&self) -> bool {
        paradigm_matches(ParadigmClass::AdnominalOnly, &self.text)
    }

    pub fn haeyo_a_form(&self) -> String {
        let this = self.finite_base();
        if this.ends_with_honorific_si()
            && let Some(last) = hangul::last_syllable(&this.text)
        {
            return hangul::replace_last(&this.text, last.with_jung(jung::E));
        }
        this.a_form()
    }

    fn eu_base(&self) -> (String, EuShape) {
        let Some(last) = hangul::last_syllable(&self.text) else {
            return (self.text.clone(), EuShape::Vowel);
        };
        if self.is_boep_class() {
            let base = hangul::replace_last(&self.text, last.with_jong(jong::NONE).with_jung(jung::OE));
            return (base, EuShape::Vowel);
        }
        match self.irregular {
            Irregular::B => (
                hangul::set_last_jong(&self.text, jong::NONE) + "우",
                EuShape::Vowel,
            ),
            Irregular::D => (
                hangul::set_last_jong(&self.text, jong::L),
                EuShape::Consonant,
            ),
            Irregular::S => (
                hangul::set_last_jong(&self.text, jong::NONE),
                EuShape::Consonant,
            ),
            Irregular::H => (
                hangul::set_last_jong(&self.text, jong::NONE),
                EuShape::Vowel,
            ),
            Irregular::None | Irregular::Reu | Irregular::Reo => match last.jong {
                jong::NONE => (self.text.clone(), EuShape::Vowel),
                jong::L => (self.text.clone(), EuShape::Rieul),
                _ => (self.text.clone(), EuShape::Consonant),
            },
        }
    }

    pub fn attach_eu(&self, ending: &str) -> String {
        let supplement = paradigm_supplement(&self.text, EU_USAGE)
            .or_else(|| supplement_for_ending(&self.text, ending));
        let (base, shape) = self.supplemented(supplement).eu_base();
        let mut chars = ending.chars();
        let first = chars.next();
        if let Some(coda) = first.and_then(jamo_to_jong) {
            let rest = chars.as_str();
            return match shape {
                EuShape::Vowel => hangul::set_last_jong(&base, coda) + rest,
                EuShape::Rieul if coda == jong::L => base + rest,
                EuShape::Rieul if coda == jong::M => {
                    hangul::set_last_jong(&base, jong::LM) + rest
                }
                EuShape::Rieul => hangul::set_last_jong(&base, coda) + rest,
                EuShape::Consonant => {
                    let eu = Syllable::new(cho::NG, jung::EU, coda).to_char();
                    format!("{base}{eu}{rest}")
                }
            };
        }
        let rest = ending.strip_prefix('으').unwrap_or(ending);
        match shape {
            EuShape::Vowel => base + rest,
            EuShape::Rieul if starts_with_cho(rest, &[cho::N, cho::S]) => {
                hangul::set_last_jong(&base, jong::NONE) + rest
            }
            EuShape::Rieul => base + rest,
            EuShape::Consonant => format!("{base}으{rest}"),
        }
    }

    pub fn attach(&self, suffix: &str) -> String {
        let this = self.base_for_ending(suffix);
        if let Some(contracted) = contracted_negation(&this.text, suffix) {
            return contracted;
        }
        if this.drops_rieul() && starts_with_cho(suffix, &[cho::N]) {
            return hangul::set_last_jong(&this.text, jong::NONE) + suffix;
        }
        hangul::concat(&this.text, suffix)
    }

    pub fn copula_attach(&self, suffix: &str, has_coda: fn(&str) -> bool) -> String {
        let after_vowel = suffix.strip_prefix('으');
        let Some(noun) = self.text.strip_suffix('이') else {
            return if after_vowel.is_some() { self.attach_eu(suffix) } else { self.attach(suffix) };
        };
        let host = if has_coda(noun) { &self.text } else { noun };
        hangul::concat(host, after_vowel.unwrap_or(suffix))
    }

    pub fn cause_form(&self, has_coda: fn(&str) -> bool) -> String {
        if self.kind != PredKind::Copula {
            return self.a_form() + "서";
        }
        match self.text.strip_suffix("이었").or_else(|| self.text.strip_suffix('였')) {
            Some(noun) => hangul::concat(noun, if has_coda(noun) { "이라서" } else { "라서" }),
            None => self.copula_attach("라서", has_coda),
        }
    }

    pub fn formal(&self, rest: &str) -> String {
        let this = self.finite_base();
        match hangul::last_syllable(&this.text).map(|syllable| syllable.jong) {
            Some(jong::NONE) => hangul::set_last_jong(&this.text, jong::B) + rest,
            Some(jong::L) if this.drops_rieul() => {
                hangul::set_last_jong(&this.text, jong::B) + rest
            }
            Some(_) => format!("{}습{rest}", this.text),
            None => format!("{}입{rest}", this.text),
        }
    }

    pub fn declarative_plain(&self) -> String {
        let this = self.finite_base();
        if this.korean_kind() != PredKind::Action {
            return this.attach("다");
        }
        match hangul::last_syllable(&this.text).map(|syllable| syllable.jong) {
            Some(jong::NONE) => hangul::set_last_jong(&this.text, jong::N) + "다",
            Some(jong::L) if this.drops_rieul() => {
                hangul::set_last_jong(&this.text, jong::N) + "다"
            }
            _ => format!("{}는다", this.text),
        }
    }

    fn is_boep_class(&self) -> bool {
        self.irregular == Irregular::None && paradigm_matches(ParadigmClass::Boep, &self.text)
    }

    fn drops_rieul(&self) -> bool {
        matches!(
            self.irregular,
            Irregular::None | Irregular::Reu | Irregular::Reo
        ) && hangul::last_syllable(&self.text).is_some_and(|syllable| syllable.jong == jong::L)
    }
}

fn detect_irregular(text: &str, kind: PredKind) -> Irregular {
    let Some(last) = hangul::last_syllable(text) else {
        return Irregular::None;
    };
    let has = |class| paradigm_matches(class, text);
    match last.jong {
        jong::B if kind == PredKind::Action && has(ParadigmClass::BIrregularVerb) => Irregular::B,
        jong::B if kind == PredKind::Descriptive && !has(ParadigmClass::BRegularAdjective) => {
            Irregular::B
        }
        jong::D if kind == PredKind::Action && has(ParadigmClass::DIrregular) => Irregular::D,
        jong::S if has(ParadigmClass::SIrregular) => Irregular::S,
        jong::H if kind == PredKind::Descriptive && !has(ParadigmClass::HRegularAdjective) => {
            Irregular::H
        }
        jong::NONE if has(ParadigmClass::ReoIrregular) => Irregular::Reo,
        jong::NONE
            if text.ends_with('르') && text.chars().count() >= 2 && !has(ParadigmClass::ReuRegular) =>
        {
            Irregular::Reu
        }
        _ => Irregular::None,
    }
}

fn is_bright(syllable: Syllable) -> bool {
    matches!(syllable.jung, jung::A | jung::O | jung::YA) && syllable.jong != jong::SS
}

fn harmony(syllable: Syllable) -> &'static str {
    if is_bright(syllable) { "아" } else { "어" }
}

fn regular_a_form(text: &str, last: Syllable) -> String {
    if last.jong != jong::NONE {
        return hangul::concat(text, harmony(last));
    }
    if paradigm_matches(ParadigmClass::ReuDemonstrative, text) {
        return hangul::replace_last(text, last.with_jung(jung::AE));
    }
    let contracted = match last.jung {
        jung::A | jung::AE | jung::EO | jung::E | jung::YEO | jung::YAE | jung::YE => {
            return text.to_owned();
        }
        jung::O => jung::WA,
        jung::U => jung::WO,
        jung::OE => jung::WAE,
        jung::I if paradigm_matches(ParadigmClass::INoContraction, text) => {
            return hangul::concat(text, "어");
        }
        jung::I => jung::YEO,
        jung::EU => match previous_syllable(text) {
            Some(previous)
                if is_bright(previous) && !paradigm_matches(ParadigmClass::HarmonyBreaking, text) =>
            {
                jung::A
            }
            _ => jung::EO,
        },
        _ => return hangul::concat(text, "어"),
    };
    hangul::replace_last(text, last.with_jung(contracted))
}

fn ends_with_demonstrative_heo(text: &str) -> bool {
    paradigm_matches(ParadigmClass::HeoDemonstrative, text)
}

fn reu_a_form(text: &str) -> Option<String> {
    let mut chars: Vec<char> = text.chars().collect();
    chars.pop()?;
    let previous = Syllable::from_char(chars.pop()?)?;
    let vowel = if is_bright(previous) { "라" } else { "러" };
    let head: String = chars.into_iter().collect();
    Some(format!(
        "{head}{}{vowel}",
        previous.with_jong(jong::L).to_char()
    ))
}

fn previous_syllable(text: &str) -> Option<Syllable> {
    let mut chars = text.chars().rev();
    chars.next();
    chars.next().and_then(Syllable::from_char)
}

fn starts_with_cho(text: &str, choices: &[u8]) -> bool {
    text.chars()
        .next()
        .and_then(Syllable::from_char)
        .is_some_and(|syllable| choices.contains(&syllable.cho))
}

fn jamo_to_jong(ch: char) -> Option<u8> {
    match ch {
        'ㄴ' => Some(jong::N),
        'ㄹ' => Some(jong::L),
        'ㅁ' => Some(jong::M),
        'ㅂ' => Some(jong::B),
        _ => None,
    }
}
