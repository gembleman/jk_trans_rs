use crate::conjugate::{
    AuxLayer, EXISTENCE_STEM, LexAux, NegKind, Negator, POTENTIAL_TOPIC_TAILS, PredKind, PredOp,
    Stem, StemFocus,
};
use crate::layer::{Layer, LayerOp};
use crate::data_table::{self, DataTable};
use crate::hangul;
use crate::sense_keys;
use crate::table_schema::HAZU_TEO_CONTRACTION;
use jk_trans_rules_ir::generate_schema as schema;
pub use jk_trans_rules_ir::generate_schema::CopulaOrphan;
use super::ir::{
    CopulaBody, FinalMood, FinalShade, FixedMode, FrameEnding, Frames, QuoteMood, Retro,
    REMINDER_ADNOMINAL, REMINDER_QUOTE, quote_adnominal, quotative, tensed,
};
use super::ir::{FinalMood as FM, Frame as F, ModalKind as M, Particle as P, Rel as R};
use super::grammar::nominal_chain::derived::hi_adverb;
use super::plan::SentenceSeal;
use super::layers::StemLayers;
use super::speech::{SpeechStyle, prevented_causative};
use crate::{Options, PoliteStyle};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Polarity {
    Affirmative,
    Negative,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tense {
    NonPast,
    Past,
}

impl From<schema::Tense> for Tense {
    fn from(tense: schema::Tense) -> Self {
        match tense {
            schema::Tense::NonPast => Tense::NonPast,
            schema::Tense::Past => Tense::Past,
        }
    }
}

impl From<Tense> for schema::Tense {
    fn from(tense: Tense) -> Self {
        match tense {
            Tense::NonPast => schema::Tense::NonPast,
            Tense::Past => schema::Tense::Past,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InflectionRole {
    Plain,
    BareCommand,
    RequestBeforeQuote,
    TameClause(schema::TameReading),
    DemandClosesQuestion,
    DemandWonderAbsorbsQuestion,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TeiruNegReading {
    Perfect,
    Present,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NegationEntry {
    Tail,
    Chain,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NegatedTeiru {
    pub op: Option<PredOp>,
    pub reading: TeiruNegReading,
    pub carried: bool,
    pub entry: NegationEntry,
    pub cued: bool,
}

impl NegatedTeiru {
    pub fn is_perfect(&self) -> bool {
        self.reading == TeiruNegReading::Perfect
    }

    pub fn completion_due(&self) -> bool {
        self.is_perfect() && !self.carried
    }

    pub fn carry(self) -> Self {
        Self { carried: true, ..self }
    }

    pub fn completion_begun(&self) -> bool {
        self.is_perfect() && self.carried
    }

    pub fn cued_perfect(&self) -> bool {
        self.is_perfect() && self.cued
    }

    pub fn tail_perfect(&self) -> bool {
        self.is_perfect() && self.entry == NegationEntry::Tail && self.op.is_some()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Inflection {
    pub polarity: Polarity,
    pub tense: Tense,
    pub polite: bool,
    pub ending: FrameEnding,
    pub rule_id: &'static str,
    pub role: InflectionRole,
    pub past_korean_only: bool,
    pub past_folded_into_adnominal: bool,
    pub completion_left_unread: bool,
    pub negated_teiru: Option<NegatedTeiru>,
}

impl Inflection {
    pub fn plain(ending: FrameEnding, rule_id: &'static str) -> Self {
        Inflection {
            polarity: Polarity::Affirmative,
            tense: Tense::NonPast,
            polite: false,
            ending,
            rule_id,
            role: InflectionRole::Plain,
            past_korean_only: false,
            past_folded_into_adnominal: false,
            completion_left_unread: false,
            negated_teiru: None,
        }
    }

    pub fn with_role(mut self, role: InflectionRole) -> Self {
        self.role = role;
        self
    }

    pub fn set_rule(&mut self, rule_id: &'static str) {
        self.rule_id = rule_id;
        self.role = InflectionRole::Plain;
    }

    pub fn with_tense(mut self, tense: Tense) -> Self {
        self.tense = tense;
        self.past_korean_only = false;
        self
    }

    pub fn with_surface_tense(mut self, tense: Tense, surface_only: bool) -> Self {
        self.tense = tense;
        self.past_korean_only = surface_only && tense == Tense::Past;
        self
    }

    pub fn with_completion_left_unread(mut self, left: bool) -> Self {
        self.completion_left_unread = left;
        self
    }

    pub fn reading_completion(self) -> Self {
        if self.completion_left_unread {
            self.with_surface_tense(Tense::Past, true).with_completion_left_unread(false)
        } else {
            self
        }
    }

    pub fn without_completion(self) -> Self {
        if self.past_korean_only { self.with_tense(Tense::NonPast) } else { self }
    }

    pub fn without_consumed_completion(self, stem: &Stem) -> Self {
        let consumed = self.polarity == Polarity::Affirmative
            && self.past_korean_only
            && self.negated_teiru.is_some_and(|negated| negated.completion_begun())
            && stem.outer_negate_kind().is_none();
        if consumed { self.with_tense(Tense::NonPast) } else { self }
    }

    pub fn negated_perfect(&self) -> bool {
        self.polarity == Polarity::Negative && self.negated_teiru.is_some_and(|negated| negated.cued_perfect())
    }

    pub fn negated_op(&self) -> Option<PredOp> {
        self.negated_teiru.and_then(|negated| negated.op)
    }

    pub fn with_polite(mut self, polite: bool) -> Self {
        self.polite = polite;
        self
    }

    pub fn with_past_folded_into_adnominal(mut self, folded: bool) -> Self {
        self.past_folded_into_adnominal = folded;
        self
    }

    pub fn with_polarity(mut self, polarity: Polarity) -> Self {
        self.polarity = polarity;
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    Plain,
    Casual,
    Haeyo,
    Hapsyo,
}

const BARE_MOODS: [FinalMood; 4] =
    [FinalMood::Declarative, FinalMood::Question, FinalMood::Assertive, FinalMood::Unmarked];

fn ends_bare(inflection: &Inflection, node_ends_bare: bool) -> bool {
    let bare_mood = inflection.final_mood().is_some_and(|mood| BARE_MOODS.contains(&mood));
    node_ends_bare && (bare_mood || inflection.is_presumed())
}

pub const BARE_COMMAND_RULE: &str = "chain.bare_command";
pub const REQUEST_BEFORE_QUOTE_RULE: &str = "chain.request_before_quote";

impl Inflection {
    pub fn is_bare_command(&self) -> bool {
        self.role == InflectionRole::BareCommand
    }

    pub fn is_request_before_quote(&self) -> bool {
        self.role == InflectionRole::RequestBeforeQuote
    }

    pub fn closes_question(&self) -> bool {
        self.role == InflectionRole::DemandClosesQuestion
    }

    pub fn wonder_absorbs_question(&self) -> bool {
        self.role == InflectionRole::DemandWonderAbsorbsQuestion
    }
}

impl Inflection {
    pub fn replace_ending(&mut self, ending: FrameEnding) {
        let ending = ending.keep_marks(self.ending);
        self.ending = match self.ending.typed.copula_body {
            Some(body) => ending.with_copula_body(body),
            None => ending,
        };
    }

    pub fn frames(&self) -> Frames {
        self.ending.full_frames()
    }

    pub fn is_volitional_proposal(&self) -> bool {
        self.ending.typed.volitional && self.final_mood() == Some(FM::Propositive)
    }

    pub fn is_ji_particle(&self) -> bool {
        matches!(
            self.frames().as_slice(),
            [F::Fixed { text: "지", mode: FixedMode::Attach }, F::Focus(P::Topic | P::Also)]
        )
    }

    pub fn gi_form_of_ji_particle(&self) -> Option<FrameEnding> {
        match self.frames().as_slice() {
            [F::Fixed { text: "지", mode: FixedMode::Attach }, F::Focus(P::Topic)] => Some(super::ir::GI_TOPIC),
            [F::Fixed { text: "지", mode: FixedMode::Attach }, F::Focus(P::Also)] => Some(super::ir::KI_ALSO),
            _ => None,
        }
    }

    pub fn final_mood(&self) -> Option<FinalMood> {
        match self.frames().last() {
            Some(F::Final(mood)) => Some(*mood),
            _ => None,
        }
    }

    pub fn has_question(&self) -> bool {
        self.frames().iter().any(|frame| match frame {
            F::Final(mood) => matches!(mood, FM::Question),
            F::Modal(modal) => matches!(modal, M::Wonder | M::Recall),
            F::EmbeddedQuestion => true,
            F::Quote(mood) => matches!(mood, QuoteMood::Question),
            F::Adnominal(_)
            | F::Head(_)
            | F::Nominal(_)
            | F::Copula
            | F::Negate
            | F::Past
            | F::Polite
            | F::Relation(_)
            | F::Focus(_)
            | F::Adverbial(_)
            | F::Fixed { .. } => false,
        })
    }

    pub fn prohibitive(&self) -> bool {
        self.final_mood() == Some(FM::Prohibitive)
    }

    pub fn is_bare_final(&self) -> bool {
        match self.frames().as_slice() {
            [F::Final(mood)] => *mood != FM::Trail,
            [F::Modal(modal)] => matches!(
                modal,
                M::Wonder | M::Recall | M::Reminder | M::Hearsay | M::ObligationReminder | M::Resolve | M::Presumed
            ),
            _ => false,
        }
    }

    pub fn bare_final_mood(&self) -> Option<FinalMood> {
        match self.frames().as_slice() {
            [F::Final(mood)] if *mood != FM::Trail => Some(*mood),
            _ => None,
        }
    }

    pub fn is_bare_reminder(&self) -> bool {
        self.frames().as_slice() == [F::Modal(M::Reminder)]
    }

    pub fn is_presumed(&self) -> bool {
        self.frames().as_slice() == [F::Modal(M::Presumed)]
    }

    pub fn is_plain_adnominal(&self) -> bool {
        self.frames().as_slice() == [tensed()]
    }

    pub fn is_intention_only(&self) -> bool {
        self.frames().as_slice() == [F::Relation(R::Intention)]
    }

    pub fn declarative_for_register(&self) -> bool {
        let declarative = self.final_mood() == Some(FM::Declarative);
        self.is_presumed() || (declarative && !self.ending.typed.casual_final)
    }

    pub fn quote_mood_of_final(&self) -> Option<QuoteMood> {
        match self.bare_final_mood()? {
            FM::Declarative | FM::Assertive | FM::Exclamative => Some(QuoteMood::Declarative),
            FM::Imperative => Some(QuoteMood::Imperative),
            FM::Propositive => Some(QuoteMood::Propositive),
            FM::Question => Some(QuoteMood::Question),
            _ => None,
        }
    }

    pub fn final_as_quote(&self, adnominal: bool) -> Option<FrameEnding> {
        if self.is_bare_reminder() {
            return Some(if adnominal { REMINDER_ADNOMINAL } else { REMINDER_QUOTE });
        }
        let mood = self.quote_mood_of_final()?;
        Some(if adnominal { quote_adnominal(mood) } else { quotative(mood) })
    }
}

fn is_unmarked_question(
    inflection: &Inflection,
    sentence_ends_with_question_mark: bool,
    node_ends_with_ka: bool,
) -> bool {
    inflection.final_mood() == Some(FinalMood::Question)
        && node_ends_with_ka
        && !sentence_ends_with_question_mark
}

pub use super::ir::KaClosing;

pub fn with_unmarked_ask(
    mut inflection: Inflection,
    sentence_ends_with_question_mark: bool,
    ka_closing: Option<KaClosing>,
    asks_volitional_act: bool,
    node_ends_with_ka: bool,
) -> Inflection {
    let rebukes = ka_closing == Some(KaClosing::Rebuke)
        && !inflection.polite
        && !sentence_ends_with_question_mark
        && inflection.bare_final_mood() == Some(FinalMood::Question);
    if rebukes {
        inflection.replace_ending(FrameEnding::ASK_NYA);
    }
    let ka_asks = ka_closing == Some(KaClosing::Statement);
    let looks_back = inflection.frames().contains(&F::Past);
    let casual_ask = !inflection.polite
        && (inflection.polarity == Polarity::Affirmative || looks_back)
        && inflection.bare_final_mood() == Some(FinalMood::Question)
        && is_unmarked_question(&inflection, sentence_ends_with_question_mark, ka_asks);
    let polite_ask = inflection.polite
        && is_unmarked_question(&inflection, sentence_ends_with_question_mark, node_ends_with_ka);
    inflection.ending.typed.unmarked_ask = casual_ask || polite_ask;
    inflection.ending.typed.deliberative = casual_ask && asks_volitional_act;
    inflection
}

pub fn with_asked_by_mark(mut inflection: Inflection, asks_own_clause: bool) -> Inflection {
    inflection.ending.typed.asked_by_mark = asks_own_clause;
    inflection
}

pub fn with_asked_final(
    mut inflection: Inflection,
    asks_own_clause: bool,
    node_ends_with_ka: bool,
    asks_in_bare_form: impl FnOnce() -> bool,
) -> Inflection {
    let asked = asks_own_clause || (node_ends_with_ka && inflection.final_mood() == Some(FinalMood::Question));
    let closes_sentence = inflection.frames().iter().all(|frame| {
        matches!(frame, F::Copula | F::Negate | F::Past | F::Polite | F::Modal(_) | F::Final(_))
    });
    inflection.ending.typed.asked_final = asked && closes_sentence && asks_in_bare_form();
    inflection
}

fn is_command_mood(mood: FinalMood) -> bool {
    matches!(mood, FinalMood::Imperative | FinalMood::Prohibitive)
}

pub fn choose_register(
    options: &Options,
    inflection: &Inflection,
    seal: SentenceSeal,
    node_ends_with_ka: bool,
    node_ends_bare: bool,
    dialogue: bool,
    spoken_line: bool,
    ending_register: Option<Register>,
) -> Register {
    let sentence_ends_with_question_mark = seal.question_mark;
    if inflection.polite {
        let unmarked_question =
            is_unmarked_question(inflection, sentence_ends_with_question_mark, node_ends_with_ka);
        let asked = sentence_ends_with_question_mark || unmarked_question;
        return match options.polite {
            PoliteStyle::ByEnding if !asked && ends_bare(inflection, node_ends_bare) => {
                ending_register.unwrap_or(Register::Hapsyo)
            }
            PoliteStyle::Haeyo if unmarked_question => Register::Hapsyo,
            PoliteStyle::ByEnding | PoliteStyle::Haeyo => Register::Haeyo,
            PoliteStyle::Hapsyo => Register::Hapsyo,
        };
    }
    let literary_mood = if inflection.ending.typed.literary { inflection.final_mood() } else { None };
    if literary_mood == Some(FinalMood::Prohibitive) {
        return Register::Plain;
    }
    match inflection.ending.typed.final_shade {
        Some(FinalShade::KeepPlain) if !seal.asks_own_clause() => return Register::Plain,
        Some(FinalShade::StatesFact) => return Register::Casual,
        Some(FinalShade::GivePromise) if seal.ends_line => return Register::Casual,
        _ => {}
    }
    let bare_command = inflection.is_bare_command() && !sentence_ends_with_question_mark;
    if bare_command && inflection.final_mood().is_some_and(is_command_mood) && !spoken_line {
        return Register::Plain;
    }
    let mood_is_declarative = inflection.declarative_for_register();
    if literary_mood == Some(FinalMood::Imperative) {
        Register::Plain
    } else if !mood_is_declarative || sentence_ends_with_question_mark || dialogue {
        Register::Casual
    } else {
        Register::Plain
    }
}

const ASSERTING_MOODS: [FinalMood; 5] = [
    FinalMood::Declarative,
    FinalMood::Assertive,
    FinalMood::Exclamative,
    FinalMood::Confirm,
    FinalMood::Unmarked,
];

pub fn hapsyo_question(
    text: String,
    inflection: &Inflection,
    register: Register,
    sentence_ends_with_question_mark: bool,
) -> String {
    let asserting = inflection.final_mood().is_some_and(|mood| ASSERTING_MOODS.contains(&mood));
    if register != Register::Hapsyo || !sentence_ends_with_question_mark || !asserting {
        return text;
    }
    match text.strip_suffix("니다") {
        Some(stem) => format!("{stem}니까"),
        None => text,
    }
}

fn has_existence_phrase_structure(stem: &Stem) -> bool {
    matches!(
        stem.outer_op(),
        Some(PredOp::KotoExistence | PredOp::Lexical(LexAux::ExistencePhrase))
    )
}

pub fn negate_stem(stem: &Stem) -> Stem {
    negate_stem_keeping_focus(stem).with_focus(None)
}

pub fn existence_denied_with_focus(base: &Stem, focus: StemFocus) -> Stem {
    Stem::regular(format!("있지{} 않", focus.negation_particle()), PredKind::Descriptive)
        .inherit_source(base)
        .marked_on(base, PredOp::Negate(NegKind::Ji))
}

fn ability_focus(text: &str) -> Option<StemFocus> {
    if text.ends_with("수는 있") {
        Some(StemFocus::Topic)
    } else if text.ends_with("수도 있") {
        Some(StemFocus::Also)
    } else {
        None
    }
}

fn ability_denied_by_mot(stem: &Stem) -> Option<Stem> {
    if !stem.denies_ability_with_mot() {
        return None;
    }
    let focus = stem.focus.or_else(|| ability_focus(&stem.text));
    let base = stem.ability_base()?.with_focus(focus).negated_by(Negator::Mot);
    (base.negator() == Negator::Mot && base.text != stem.text).then_some(base)
}

fn negate_stem_keeping_focus(stem: &Stem) -> Stem {
    if let Some(base) = ability_denied_by_mot(stem) {
        return negate_stem_keeping_focus(&base);
    }
    let particle = stem.focus.map_or("", StemFocus::negation_particle);
    let contrast = stem.focus == Some(StemFocus::Contrast);
    if stem.kind == PredKind::Existence
        && stem.is_dictionary_gloss(EXISTENCE_STEM)
        && !stem.is_copula_stay()
    {
        return if contrast {
            existence_denied_with_focus(stem, StemFocus::Contrast)
        } else {
            Stem::new("없", PredKind::Existence)
                .inherit_source(stem)
                .marked_on(stem, PredOp::Negate(NegKind::Existence))
        };
    }
    if stem.kind == PredKind::Existence
        && matches!(stem.aux(), Some(AuxLayer::Potential { .. }))
        && POTENTIAL_TOPIC_TAILS.iter().any(|tail| stem.text.ends_with(tail))
        && let Some(base) = stem.text.strip_suffix('있')
    {
        return Stem::regular(format!("{base}없"), PredKind::Existence)
            .inherit_source(stem)
            .marked_on(stem, PredOp::Negate(NegKind::Potential));
    }
    if stem.kind == PredKind::Existence
        && let Some(AuxLayer::Potential { base_end, .. }) = stem.aux()
    {
        return Stem::regular(format!("{}수{particle} 없", &stem.text[..base_end]), PredKind::Existence)
            .inherit_source(stem)
            .marked_on(stem, PredOp::Negate(NegKind::Potential));
    }
    if stem.kind == PredKind::Existence
        && !contrast
        && has_existence_phrase_structure(stem)
        && let Some(base) = stem.text.strip_suffix('있')
    {
        return Stem::regular(format!("{base}없"), PredKind::Existence)
            .inherit_source(stem)
            .marked_on(stem, PredOp::Negate(NegKind::KotoExistence));
    }
    if matches!(stem.kind, PredKind::Descriptive | PredKind::Existence)
        && stem.aux().is_none()
        && !contrast
        && ["맛있", "재미있", "관계있", "의미있", "상관있", "쓸모있", "인기있", "가치있"]
            .iter()
            .any(|marker| stem.text.ends_with(marker))
        && let Some(base) = stem.text.strip_suffix('있')
    {
        return Stem::regular(format!("{base}없"), PredKind::Existence)
            .inherit_source(stem)
            .marked_on(stem, PredOp::Negate(NegKind::AdjEopt));
    }
    if stem.kind == PredKind::Action
        && stem.text == "되"
        && stem.has_source_lemma(&[sense_keys::IKENAI_ANDOEDA])
    {
        return Stem::regular("안 되".to_owned(), stem.kind)
            .inherit_source(stem)
            .marked_on(stem, PredOp::Negate(NegKind::Ji));
    }
    if let Some(prevented) = prevented_causative(stem) {
        return prevented.clone().marked_on(&prevented, PredOp::Negate(NegKind::Ji));
    }
    let negated = match stem.negator() {
        Negator::An => Stem::regular(stem.attach(&format!("지{particle} 않")), stem.kind),
        Negator::Mot => {
            Stem::new(format!("{}하", stem.attach(&format!("지{particle} 못"))), stem.kind)
        }
    };
    negated
        .with_korean_adjective(stem.korean_adjective)
        .inherit_source(stem)
        .marked_on(stem, PredOp::Negate(NegKind::Ji))
}

pub fn negate_stem_analytic_layered(stem: &Stem) -> Stem {
    let negated = Stem::regular(stem.attach("지 않"), PredKind::Descriptive)
        .inherit_source(stem)
        .marked_on(stem, PredOp::Negate(NegKind::Ji));
    let out = negated.kind;
    negated.with_layer(stem, Layer::negate(NegKind::Ji, out)).with_focus(None)
}

pub fn negate_stem_layered(stem: &Stem) -> Stem {
    let negated = negate_stem(stem);
    let kind = match negated.outer_op() {
        Some(PredOp::Negate(kind)) => kind,
        _ => NegKind::Ji,
    };
    let out = negated.kind;
    negated.with_layer(stem, Layer::negate(kind, out)).with_focus(None)
}

pub fn negate_text_stem(stem: &Stem, kind: PredKind) -> Stem {
    let negated = negate_stem(stem);
    let neg_kind = match negated.outer_op() {
        Some(PredOp::Negate(kind)) => kind,
        _ => NegKind::Ji,
    };
    Stem::regular(negated.text, kind)
        .with_layer(stem, Layer::negate(neg_kind, kind))
        .with_focus(None)
}

pub fn at_tense(stem: &Stem, tense: Tense) -> Stem {
    if tense == Tense::Past && !stem.is_baked_past() { stem.past() } else { stem.clone() }
}

fn is_conditional_ending(ending: FrameEnding) -> bool {
    [R::Condition, R::CondDeclarative].into_iter().any(|rel| super::ir::has_relation(ending, rel))
}

fn affirm_stem_focus(stem: &Stem, focus: StemFocus, ending: FrameEnding) -> Stem {
    if is_conditional_ending(ending) || stem.outer_negate_kind().is_some() {
        return stem.clone().with_focus(None);
    }
    Stem::regular(stem.attach(focus.affirmative_tail()), stem.kind)
        .with_korean_adjective(stem.korean_adjective)
        .inherit_source(stem)
        .with_focus(None)
}

fn ending_denies_clause(stem: &Stem, ending: FrameEnding) -> bool {
    !stem.is_copula_like() && matches!(ending.frames, [F::Copula, F::Negate, F::Relation(R::Replace), ..])
}

pub fn realize(stem: &Stem, inflection: &Inflection, register: Register) -> Option<String> {
    realize_in(stem, inflection, register, SpeechStyle::Other)
}

pub fn realize_in(
    stem: &Stem,
    inflection: &Inflection,
    register: Register,
    speech: SpeechStyle,
) -> Option<String> {
    let negates_stem = inflection.polarity == Polarity::Negative && !ending_denies_clause(stem, inflection.ending);
    let denied = if negates_stem { ability_denied_by_mot(stem) } else { None };
    let stem = denied.as_ref().unwrap_or(stem);
    if negates_stem
        && let Some(short) = speech.short_negation(stem)
        && let Some(text) = realize_polar(&short, inflection, register)
        && text.split(' ').filter(|&word| word == stem.negator().short_word()).count() == 1
    {
        return Some(text);
    }
    let polar = if negates_stem {
        std::borrow::Cow::Owned(negate_stem(stem))
    } else if let Some(focus) = stem.focus {
        std::borrow::Cow::Owned(affirm_stem_focus(stem, focus, inflection.ending))
    } else {
        std::borrow::Cow::Borrowed(stem)
    };
    let text = realize_polar(&polar, inflection, register)?;
    let joins = matches!(inflection.ending.frames.last(), Some(F::Focus(P::With)));
    Some(if joins { speech.restyled_ending(text) } else { text })
}

fn realize_polar(polar: &Stem, inflection: &Inflection, register: Register) -> Option<String> {
    match inflection.ending.typed.retro {
        Some(Retro::Intention) => return Some(polar.attach_eu("려던")),
        Some(Retro::Progressive) => return Some(polar.attach("던")),
        None => {}
    }
    super::generate::realize_frame_ending(polar, inflection, register)
}

const QUOTED_COPULA_ENDING: &str = "라";
const WISH_AFTER_CONDITION: &str = " 좋겠";
const NOT_BE_STEM: &str = "아니";

pub fn quotative_declarative_plain(stem: &Stem, tense: Tense) -> String {
    let at = at_tense(stem, tense);
    if tense == Tense::NonPast && at.korean_kind() == PredKind::Copula && !outer_is_past(&at) {
        return at.copula_attach(QUOTED_COPULA_ENDING, hangul::has_coda);
    }
    if tense == Tense::NonPast && at.text.ends_with(NOT_BE_STEM) {
        return at.attach(QUOTED_COPULA_ENDING);
    }
    declarative_plain_text(&at, tense)
}

pub fn ends_with_gyeot(stem: &Stem) -> bool {
    stem.korean_kind() == PredKind::Descriptive && stem.outer_is_gyeot()
}

fn adnominal_wish(stem: &Stem) -> Option<String> {
    let condition = stem.text.strip_suffix(WISH_AFTER_CONDITION)?;
    condition.ends_with('면').then(|| format!("{condition} 하는"))
}

pub fn ends_with_ss_coda(stem: &Stem) -> bool {
    hangul::last_syllable(&stem.text).is_some_and(|syllable| syllable.jong == hangul::jong::SS)
}

pub fn realize_adverbial(stem: &Stem) -> String {
    if stem.is_closed() {
        return stem.text.clone();
    }
    if let Some(supplement) = stem.adverbial_supplement() {
        return supplement.text;
    }
    let copula_host = stem.text.strip_suffix('이').filter(|_| stem.kind == PredKind::Copula);
    if let Some(noun) = copula_host {
        return format!("{noun}{}", hangul::josa_ro(noun));
    }
    if crate::gloss_shape::is_eopda_adverb_root(&stem.text)
        || crate::gloss_shape::is_comparison_gat_adverb_root(&stem.text)
    {
        return format!("{}이", stem.text);
    }
    hi_adverb(&stem.text).unwrap_or_else(|| stem.attach("게"))
}

pub fn declarative_plain_text(stem: &Stem, tense: Tense) -> String {
    if tense == Tense::NonPast && stem.korean_kind() == PredKind::Action {
        stem.declarative_plain()
    } else {
        stem.attach("다")
    }
}

fn outer_is_past(stem: &Stem) -> bool {
    stem.outer_layer().is_some_and(|layer| layer.op == LayerOp::Past)
}

pub fn outer_is_obligation(stem: &Stem) -> bool {
    stem.outer_layer().is_some_and(|layer| matches!(layer.op, LayerOp::Obligation(..)))
}

pub fn is_negated_iss_aux(stem: &Stem) -> bool {
    stem.text.ends_with("있지 않")
}

pub fn realize_adnominal(stem: &Stem, tense: Tense) -> String {
    if let Some(supplement) = stem.adnominal_supplement() {
        return match tense {
            Tense::NonPast => supplement.attach("는"),
            Tense::Past => format!("{}던", supplement.text),
        };
    }
    let shape = match tense {
        Tense::NonPast => stem.korean_kind(),
        Tense::Past => stem.kind,
    };
    match (shape, tense) {
        _ if stem.is_baked_past() => format!("{}던", stem.text),
        (PredKind::Copula | PredKind::Descriptive, Tense::NonPast) if outer_is_past(stem) => format!("{}던", stem.text),
        (PredKind::Action | PredKind::Existence, Tense::NonPast) if is_negated_iss_aux(stem) => {
            stem.attach_eu("ㄴ")
        }
        (PredKind::Action, Tense::NonPast) | (PredKind::Existence, Tense::NonPast) => {
            stem.attach("는")
        }
        (PredKind::Descriptive, Tense::NonPast) if ends_with_gyeot(stem) => {
            adnominal_wish(stem).unwrap_or_else(|| stem.attach("는"))
        }
        (PredKind::Descriptive, Tense::NonPast) if stem.text.ends_with('있') || stem.text.ends_with('없') => {
            stem.attach("는")
        }
        (PredKind::Descriptive, Tense::NonPast) => stem.attach_eu("ㄴ"),
        (PredKind::Action, Tense::Past) if outer_is_obligation(stem) => format!("{}던", stem.past().text),
        (PredKind::Action, Tense::Past) => stem.attach_eu("ㄴ"),
        (_, Tense::Past) => format!("{}던", stem.past().text),
        (PredKind::Copula, Tense::NonPast) => stem.attach_eu("ㄴ"),
    }
}

pub fn realize_prospective(stem: &Stem, tense: Tense) -> String {
    at_tense(stem, tense).attach_eu("ㄹ")
}

pub fn copula_body(noun: &str, has_coda: bool, past: bool) -> String {
    let suffix = match (has_coda, past) {
        (true, false) => "이",
        (false, false) => "",
        (true, true) => "이었",
        (false, true) => "였",
    };
    format!("{noun}{suffix}")
}

pub const RULE_DE_WA_ARU: &str = "chain.de_wa_aru";
pub const RULE_DE_WA_ARU_SHAPED: &str = "chain.de_wa_aru_shaped";

pub fn realize_copula(
    noun: &str,
    inflection: &Inflection,
    register: Register,
    hints: CopulaHints,
) -> Option<String> {
    let text = realize_copula_inner(noun, inflection, register, hints.orphan)?;
    if hints.hazu_teo {
        for &(from, to) in HAZU_TEO_CONTRACTIONS.get() {
            if let Some(rest) = text.strip_prefix(from) {
                return Some(format!("{to}{rest}"));
            }
        }
    }
    if hints.dou_naru
        && let Some(rest) = text.strip_prefix("된 거일까")
    {
        return Some(format!("된 걸까{rest}"));
    }
    Some(text)
}

#[derive(Clone, Copy, Debug)]
pub struct CopulaHints {
    pub orphan: CopulaOrphan,
    pub hazu_teo: bool,
    pub dou_naru: bool,
}

pub static HAZU_TEO_CONTRACTIONS: DataTable<Vec<(&'static str, &'static str)>> =
    DataTable::new(load_hazu_teo_contractions);

fn load_hazu_teo_contractions() -> Result<Vec<(&'static str, &'static str)>, String> {
    data_table::load_unique_rows(
        &HAZU_TEO_CONTRACTION,
        |row| Ok((row.cell(0), row.cell(1))),
        |earlier, value| earlier.0 == value.0,
        0,
        "an earlier row has the same form",
    )
}

fn realize_copula_inner(
    noun: &str,
    inflection: &Inflection,
    register: Register,
    orphan: CopulaOrphan,
) -> Option<String> {
    let body = inflection.ending.typed.copula_body;
    if body == Some(CopulaBody::Honorific) {
        let copula = if hangul::has_coda(noun) { "이시" } else { "시" };
        if super::ir::has_relation(inflection.ending, super::ir::Rel::CondDeclarative)
            || super::ir::has_relation(inflection.ending, super::ir::Rel::Condition)
        {
            return Some(format!("{noun}{copula}라면"));
        }
        let stem = Stem::regular(copula, PredKind::Descriptive).as_honorific_si();
        return Some(format!("{noun}{}", realize(&stem, inflection, register)?));
    }
    let plain_declarative = inflection.tense == Tense::NonPast
        && inflection.bare_final_mood() == Some(super::ir::FinalMood::Declarative);
    let ha_kind = if plain_declarative { PredKind::Descriptive } else { PredKind::Action };
    if body == Some(CopulaBody::ConcessiveShaped) {
        let stem = Stem::regular("하", ha_kind);
        let noun = match noun.strip_suffix('게') {
            Some(base) if base.ends_with(['렇', '떻']) => base,
            _ => noun,
        };
        let base = noun.strip_suffix('다').unwrap_or(noun);
        let base = if noun.ends_with('다') || base.ends_with('하') || noun.ends_with(['렇', '떻']) {
            base.to_owned()
        } else {
            format!("{base}하")
        };
        return Some(format!("{base}긴 {}", realize(&stem, inflection, register)?));
    }
    if body == Some(CopulaBody::Concessive) {
        let stem = Stem::regular("하", ha_kind);
        let concessive = if hangul::has_coda(noun) { "이긴" } else { "긴" };
        return Some(format!("{noun}{concessive} {}", realize(&stem, inflection, register)?));
    }
    super::generate::realize_copula_ir(noun, inflection, register, orphan)
}
