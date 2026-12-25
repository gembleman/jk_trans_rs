use std::sync::Arc;

use crate::case_frame::NextVerb;
use crate::conjugate::{LexSource, LexVia, Stem};
use crate::dictionary::{Dictionary, EntryRef};
use crate::transfer::benefactive_frame::{MorauBinding, MorauVoice};
use jk_trans_lexicon::lex_record::{GroupRef, LexRecord, LexRecords, SelectStage};
use crate::transfer::bunsetsu::{Bunsetsu, CompoundSuffix};
use crate::transfer::construction::KamoPrefix;
use crate::transfer::grammar::tail::darou::TailCtx;
use crate::transfer::grammar::{
    BunsetsuKind, ClauseSite, DarouQuoteSite, FollowCues, NextContext, NoKaNext, QuoteCue, QuoteFollow, SentenceCues, ThoughtFollow,
};
use crate::transfer::inflection::Inflection;
use crate::transfer::lexicon::joined_field;
use crate::transfer::rule_log;
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};

#[derive(Clone, Copy)]
enum QuotedNounCue {
    None,
    Always,
    AfterProperName,
    AfterCommonNoun,
    AfterThing,
}

#[derive(Clone, Copy)]
pub struct QuoteNextContext<'a> {
    pub head_attached: bool,
    pub host: Option<&'a Bunsetsu>,
    pub site: ClauseSite,
    pub sentence: SentenceCues,
    pub quote: QuoteFollow<'a>,
    pub follow: FollowCues<'a>,
    cues: QuoteCues<'a>,
}

#[derive(Clone, Copy)]
enum QuoteCues<'a> {
    Live(&'a NextContext<'a>),
    Fixed(FixedQuoteCues),
}

#[derive(Clone, Copy)]
pub struct AdverbialNextCues {
    pub is_shireru: bool,
    pub is_time_head: bool,
    pub is_remote_copula_quote: bool,
}

#[derive(Clone, Copy, Default)]
struct FixedQuoteCues {
    bits: u64,
    darou_site: DarouQuoteSite,
}

impl Default for QuoteNextContext<'_> {
    fn default() -> Self {
        Self {
            head_attached: false,
            host: None,
            site: ClauseSite::default(),
            sentence: SentenceCues::default(),
            quote: QuoteFollow::default(),
            follow: FollowCues::default(),
            cues: QuoteCues::Fixed(FixedQuoteCues::default()),
        }
    }
}

macro_rules! quote_cue_readers {
    ($($name:ident => $cue:ident),* $(,)?) => {
        $(
            pub fn $name(&self) -> bool {
                self.cue(QuoteCue::$cue)
            }
        )*
    };
}

impl<'a> QuoteNextContext<'a> {
    pub fn says_concessively(&self) -> bool {
        match self.cues {
            QuoteCues::Live(next) => next.is_say_concessive(),
            QuoteCues::Fixed(_) => false,
        }
    }

    pub fn live(next: &'a NextContext<'a>) -> Self {
        Self {
            head_attached: false,
            host: None,
            site: next.site,
            sentence: next.sentence,
            quote: next.quote,
            follow: next.follow,
            cues: QuoteCues::Live(next),
        }
    }

    pub fn adverbial(
        site: ClauseSite,
        sentence: SentenceCues,
        quote: QuoteFollow<'a>,
        follow: FollowCues<'a>,
        darou_site: DarouQuoteSite,
        next: AdverbialNextCues,
    ) -> QuoteNextContext<'a> {
        let shireru_bit = if next.is_shireru { QuoteCue::Shireru.bit() } else { 0 };
        let time_head_bit = if next.is_time_head { QuoteCue::TimeHead.bit() } else { 0 };
        let remote_bit = if next.is_remote_copula_quote { QuoteCue::RemoteCopulaQuote.bit() } else { 0 };
        let bits = shireru_bit | time_head_bit | remote_bit;
        QuoteNextContext {
            head_attached: false,
            host: None,
            site,
            sentence,
            quote,
            follow,
            cues: QuoteCues::Fixed(FixedQuoteCues { bits, darou_site }),
        }
    }

    pub fn next_states_a_report(&self) -> bool {
        match self.cues {
            QuoteCues::Live(next) => {
                next.content_first_token.is_some_and(Token::is_koto_noun)
                    && next.function_first_token.is_none_or(|token| token.is(pos::AUX_VERB))
            }
            QuoteCues::Fixed(_) => false,
        }
    }

    pub fn next_is_koto_noun(&self) -> bool {
        match self.cues {
            QuoteCues::Live(next) => next.content_first_token.is_some_and(Token::is_koto_noun),
            QuoteCues::Fixed(_) => false,
        }
    }

    pub fn next_is_formal_nominal_head(&self) -> bool {
        match self.cues {
            QuoteCues::Live(next) => {
                next.site.kind() == Some(BunsetsuKind::Nominal) && self.next_is_formal_nominal()
            }
            QuoteCues::Fixed(_) => false,
        }
    }

    pub fn dictionary(&self) -> Option<&'a Dictionary> {
        match self.cues {
            QuoteCues::Live(next) => next.dictionary,
            QuoteCues::Fixed(_) => None,
        }
    }

    pub fn next_content_last_token(&self) -> Option<&'a Token> {
        match self.cues {
            QuoteCues::Live(next) => next.content_last_token,
            QuoteCues::Fixed(_) => None,
        }
    }

    pub fn next_names_evidence_noun(&self) -> bool {
        match self.cues {
            QuoteCues::Live(next) => {
                next.site.kind() == Some(BunsetsuKind::Nominal)
                    && next.content_first_token.is_some_and(|head| {
                        semantic_class::has_exact_lemma(head, SemClass::QuoteNamesEvidenceNoun)
                    })
            }
            QuoteCues::Fixed(_) => false,
        }
    }

    pub fn next_names_quoted_noun(&self, quoted: &Token) -> bool {
        self.next_is_formal_nominal_head()
            || match self.quoted_noun_cue() {
                QuotedNounCue::None => false,
                QuotedNounCue::Always => true,
                QuotedNounCue::AfterProperName => quoted.is(pos::NOUN_PROPER),
                QuotedNounCue::AfterCommonNoun => {
                    !quoted.is(pos::PRONOUN) && !quoted.is(pos::NOUN_PROPER)
                }
                QuotedNounCue::AfterThing => {
                    quoted.is(pos::NOUN)
                        && !quoted.is(pos::NOUN_PROPER_PERSON)
                        && !semantic_class::has_exact_lemma(quoted, SemClass::Person)
                }
            }
    }

    fn quoted_noun_cue(&self) -> QuotedNounCue {
        match self.cues {
            QuoteCues::Live(next) => quoted_noun_cue(next),
            QuoteCues::Fixed(_) => QuotedNounCue::None,
        }
    }

    pub fn morau_giver_voice(&self, bunsetsu: &Bunsetsu) -> Option<MorauVoice> {
        self.morau_binding_at(bunsetsu, |binding| binding.giver).map(|binding| binding.voice)
    }

    pub fn morau_topic_receives(&self, bunsetsu: &Bunsetsu) -> bool {
        self.morau_binding_at(bunsetsu, |binding| binding.topic).is_some()
    }

    fn morau_binding_at(
        &self,
        bunsetsu: &Bunsetsu,
        role: fn(&MorauBinding) -> Option<usize>,
    ) -> Option<MorauBinding> {
        let QuoteCues::Live(next) = self.cues else {
            return None;
        };
        let env = next.lazy.env()?;
        let head_at = bunsetsu.content.end.checked_sub(1)?;
        env.morau_bindings().iter().copied().find(|binding| {
            role(binding).is_some_and(|segment| {
                let span = &env.segments[segment].span;
                span.start <= head_at && head_at < span.end
            })
        })
    }

    fn cue(&self, cue: QuoteCue) -> bool {
        match self.cues {
            QuoteCues::Live(next) => next.quote_cue(cue),
            QuoteCues::Fixed(fixed) => fixed.bits & cue.bit() != 0,
        }
    }

    pub fn thought_follow(&self) -> Option<ThoughtFollow> {
        match self.cues {
            QuoteCues::Live(next) => next.thought_follow(),
            QuoteCues::Fixed(_) => None,
        }
    }

    pub fn no_ka_next(&self) -> NoKaNext {
        match self.cues {
            QuoteCues::Live(next) => next.no_ka_next(),
            QuoteCues::Fixed(_) => NoKaNext::default(),
        }
    }

    pub fn next_verb(&self) -> NextVerb {
        match self.cues {
            QuoteCues::Live(next) => next.next_verb(),
            QuoteCues::Fixed(_) => NextVerb::default(),
        }
    }

    pub fn darou_guess(&self) -> bool {
        match self.cues {
            QuoteCues::Live(next) => next.darou_guess(),
            QuoteCues::Fixed(_) => false,
        }
    }

    pub fn reaction_after_ellipsis(&self) -> bool {
        match self.cues {
            QuoteCues::Live(next) => next.reaction_after_ellipsis(),
            QuoteCues::Fixed(_) => false,
        }
    }

    pub fn darou_site(&self) -> DarouQuoteSite {
        match self.cues {
            QuoteCues::Live(next) => next.darou_quote_site(),
            QuoteCues::Fixed(fixed) => fixed.darou_site,
        }
    }

    quote_cue_readers! {
        next_is_reaction => Reaction,
        next_is_naru => Naru,
        next_is_ieba => Ieba,
        next_is_suru => Suru,
        next_is_means_verb => MeansVerb,
        next_is_perceive_verb => PerceiveVerb,
        next_naru_negated => NaruNegated,
        next_is_formal_nominal => FormalNominal,
        next_is_doing_thing => DoingThing,
        next_wake_nai_idiom => WakeNaiIdiom,
        next_is_hazu => Hazu,
        next_is_time_head => TimeHead,
        next_is_before_head => BeforeHead,
        next_is_presumptive_head => PresumptiveHead,
        next_is_resemblance_stem => ResemblanceStem,
        next_is_shireru => Shireru,
        next_is_yobu => Yobu,
        next_is_object => Object,
        next_is_speech => Speech,
        quote_subject_follows => QuoteSubject,
        next_is_uncertain_verb => UncertainVerb,
        next_is_evaluative => Evaluative,
        ni_ahead => NiAhead,
        next_predicate_depends => NextPredicateDepends,
        next_predicate_has_passive => NextPredicateHasPassive,
        toka_follows => TokaFollows,
        te_morau_receiver => TeMorauReceiver,
        kara_order => KaraOrder,
        nante_ask => NanteAsk,
        next_koto_nai => NextKotoNai,
        next_is_factive_verb => FactiveVerb,
        next_is_remote_copula_quote => RemoteCopulaQuote,
        next_is_wish_verb => WishVerb,
    }
}

fn quoted_noun_cue(next: &NextContext) -> QuotedNounCue {
    let Some(head) = next.content_first_token else {
        return QuotedNounCue::None;
    };
    if states_meaning(next, head) {
        return QuotedNounCue::Always;
    }
    if next.site.kind() != Some(BunsetsuKind::Nominal) || !head.is(pos::NOUN) {
        return QuotedNounCue::None;
    }
    let tokoro = semantic_class::has_exact_lemma(head, SemClass::QuoteNamesTokoro)
        || semantic_class::has_sym(head.lemma.sym(), SemClass::QuoteNamesClosingNoun);
    let single_argument = next.content_second_token.is_none() && argument_follows(next);
    let light_person = single_argument
        && semantic_class::has_exact_lemma(head, SemClass::QuoteNamesLightPerson);
    if tokoro || light_person {
        QuotedNounCue::Always
    } else if single_argument && semantic_class::has_exact_lemma(head, SemClass::Person) {
        QuotedNounCue::AfterProperName
    } else if single_argument && semantic_class::has_exact_lemma(head, SemClass::QuoteNamesKind) {
        QuotedNounCue::AfterCommonNoun
    } else if argument_follows(next) && semantic_class::has_exact_lemma(head, SemClass::QuoteNamesNamingNoun) {
        QuotedNounCue::AfterThing
    } else {
        QuotedNounCue::None
    }
}

fn states_meaning(next: &NextContext, head: &Token) -> bool {
    let closes = match next.function_tokens {
        [] => next.next_next_kind.is_none_or(|kind| kind == BunsetsuKind::Symbol),
        [first, ..] => first.is_da_or_desu_aux(),
    };
    next.content_second_token.is_none()
        && head.is(pos::NOUN)
        && semantic_class::has_exact_lemma(head, SemClass::QuoteNamesMeaning)
        && closes
}

fn argument_follows(next: &NextContext) -> bool {
    match next.function_tokens {
        [] => next.next_next_is_comma(),
        [first, rest @ ..] => {
            semantic_class::has_sym(first.surface.sym(), SemClass::QuoteNamesArgumentSurface)
                && rest.iter().all(|token| token.is(pos::BINDING_PARTICLE))
        }
    }
}

impl<'a, 'q> From<&'a QuoteNextContext<'q>> for TailCtx<'a> {
    fn from(next: &'a QuoteNextContext<'q>) -> Self {
        Self {
            site: &next.site,
            sentence: &next.sentence,
            quote: &next.quote,
            darou: next.darou_site(),
            next_is_reaction: next.next_is_reaction(),
            reaction_after_ellipsis: next.reaction_after_ellipsis(),
            next_is_speech: next.next_is_speech(),
            thought_follows: next.thought_follow().is_some(),
            darou_guess: next.darou_guess(),
        }
    }
}

impl std::ops::Deref for QuoteNextContext<'_> {
    type Target = ClauseSite;

    fn deref(&self) -> &ClauseSite {
        &self.site
    }
}

pub const RULE_KANA_TRANSLITERATE: &str = "lex.kana_transliterate";

#[derive(Clone, Debug, Default)]
pub struct NominalWord {
    pub korean: String,
    pub spaced: bool,
    pub rule_id: &'static str,
    pub unknown: bool,
    pub tight_start: bool,
    pub tight_end: bool,
    pub hazu_teo: bool,
    pub kind: WordKind,
    pub source: Option<LexSource>,
    pub token_lemma: Option<Arc<str>>,
    pub derived: Option<DerivedForm>,
    pub realized_particles: Option<Vec<ParticleKind>>,
    pub adnominal_gloss: bool,
    pub adverbial_gloss: bool,
    pub adverb_gloss: bool,
    pub predicate_gloss: Option<crate::conjugate::PredKind>,
    pub lex: LexRecords,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DerivedForm {
    Ppanashi { form: PpanashiForm, keizoku: bool },
    KamoFused { prefix: KamoPrefix },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PpanashiForm {
    KeepTransitive,
    ResultState,
    Intransitive,
    Progressive { suru_bare: bool },
    PassiveProgressive,
    DescriptiveState,
    LexicalChae { transitive: bool, keizoku: bool },
}

impl PpanashiForm {
    pub fn is_transitive_chae(self) -> bool {
        matches!(self, Self::KeepTransitive | Self::LexicalChae { transitive: true, .. })
    }
}

impl PartialEq for NominalWord {
    fn eq(&self, other: &Self) -> bool {
        self.korean == other.korean
            && self.spaced == other.spaced
            && self.rule_id == other.rule_id
            && self.unknown == other.unknown
            && self.tight_start == other.tight_start
            && self.tight_end == other.tight_end
            && self.hazu_teo == other.hazu_teo
            && self.kind == other.kind
    }
}

impl Eq for NominalWord {}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WordKind {
    #[default]
    Plain,
    SinoFallback,
    SinoNameChunk,
    Unknown,
    NanTomo,
    Dictionary,
    KanaTransliterate,
    DouNaru,
}

impl WordKind {
    pub fn stage(self) -> SelectStage {
        match self {
            Self::SinoFallback | Self::SinoNameChunk => SelectStage::FallbackSino,
            Self::KanaTransliterate => SelectStage::FallbackKana,
            Self::Unknown => SelectStage::FallbackUnknown,
            Self::Plain | Self::NanTomo | Self::Dictionary | Self::DouNaru => SelectStage::NominalBuilt,
        }
    }
}

impl NominalWord {
    pub fn plain(korean: impl Into<String>, rule_id: &'static str) -> Self {
        Self { korean: korean.into(), rule_id, ..Self::default() }
    }

    pub fn with_kind(mut self, kind: WordKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn dictionary_phrase_merge(&self) -> Option<(u32, usize)> {
        match self.source.as_ref()?.via {
            LexVia::CompoundPhrase { entry, tokens } => Some((entry, tokens)),
            _ => None,
        }
    }

    pub fn relabel(&mut self, rule_id: &'static str) {
        self.rule_id = rule_id;
        self.kind = WordKind::Plain;
    }

    pub fn trace_lemma(&self) -> Option<&str> {
        self.token_lemma
            .as_deref()
            .or_else(|| self.source.as_ref().map(|source| source.lemma.as_ref()))
    }

    pub fn trace_read_from(&mut self, tokens: &[Token]) {
        if !rule_log::enabled() || tokens.is_empty() || self.trace_lemma().is_some() {
            return;
        }
        self.token_lemma = Some(joined_field(tokens, |token| token.lemma.as_str()).into());
    }

    pub fn with_source(mut self, lemma: impl Into<Arc<str>>, via: LexVia) -> Self {
        self.source = Some(LexSource::new(lemma.into(), via));
        self
    }

    pub fn with_row(mut self, entry: &EntryRef<'_>, group: Option<GroupRef>) -> Self {
        let gloss = self.korean.as_str();
        self.lex.push(|| LexRecord::of_entry(SelectStage::NominalWord, entry, gloss, group));
        self
    }

    pub fn with_derived(mut self, derived: DerivedForm) -> Self {
        self.derived = Some(derived);
        self
    }

    pub fn ppanashi(&self) -> Option<(PpanashiForm, bool)> {
        match self.derived {
            Some(DerivedForm::Ppanashi { form, keizoku }) => Some((form, keizoku)),
            Some(DerivedForm::KamoFused { .. }) | None => None,
        }
    }

    pub fn is_suru_bare_progressive(&self) -> bool {
        matches!(self.ppanashi(), Some((PpanashiForm::Progressive { suru_bare: true }, _)))
    }

    pub fn is_passive_progressive(&self) -> bool {
        matches!(self.ppanashi(), Some((PpanashiForm::PassiveProgressive, _)))
    }

    pub fn drop_keizoku(&mut self) {
        if let Some(DerivedForm::Ppanashi { form, keizoku: true }) = self.derived
            && let Some(rest) = self.korean.strip_prefix("계속 ")
        {
            let rest = rest.to_owned();
            self.set_text(rest);
            self.derived = Some(DerivedForm::Ppanashi { form, keizoku: false });
        }
    }

    #[track_caller]
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.korean = text.into();
        self.mark_rewritten();
    }

    #[track_caller]
    pub fn push_text(&mut self, suffix: &str) {
        self.korean.push_str(suffix);
        self.mark_rewritten();
    }

    #[track_caller]
    pub fn insert_text(&mut self, at: usize, text: &str) {
        self.korean.insert_str(at, text);
        self.mark_rewritten();
    }

    #[track_caller]
    fn mark_rewritten(&mut self) {
        if let Some(source) = &mut self.source {
            source.via = LexVia::Rewritten;
        }
        self.lex.rewrite_gloss(&self.korean);
    }

    pub fn is_untouched(&self, lemmas: &[&str]) -> bool {
        self.is_sourced(lemmas, LexVia::Dictionary)
    }

    pub fn is_unrewritten(&self, lemmas: &[&str]) -> bool {
        self.source.as_ref().is_some_and(|source| {
            matches!(source.via, LexVia::Dictionary | LexVia::Compound | LexVia::CompoundPhrase { .. })
                && lemmas.contains(&source.lemma.as_ref())
        })
    }

    pub fn is_sourced(&self, lemmas: &[&str], via: LexVia) -> bool {
        self.source
            .as_ref()
            .is_some_and(|source| source.via == via && lemmas.contains(&source.lemma.as_ref()))
    }
}

pub use crate::case_frame::{
    DeDefault, DeDefaultCond, DeDefaultScope, DeFinish, DeFinishCond, DeKind, DeMid, FromSense,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParticleKind {
    Topic,
    Subject,
    Object,
    Complement,
    Dative {
        personal: bool,
    },
    Locative,
    Genitive,
    Comitative,
    Additive,
    Direction,
    From(FromSense),
    FromCame(FromSense),
    Until,
    Comparative,
    Andetc,
    Etc,
    Only,
    OnlyNegative,
    Each,
    About,
    AboutDemonstrative,
    Merely,
    QuoteTopic,
    OrSomething,
    OrSome,
    IndefiniteWho,
    TopicIn,
    TopicAt,
    AlsoAt,
    AlsoIn,
    TopicInPerson,
    AlsoInPerson,
    TopicWith,
    TopicQuote,
    TopicFrom(FromSense),
    AlsoFrom(FromSense),
    FromEven(FromSense),
    UntilBy,
    NominalizerNo,
    NominalizerNoAdnominal,
    WhyIdiom,
    Compound { suffix: CompoundSuffix, passive: bool },
    Instrumental,
    Adverbial,
    QuoteAsNominal,
    QuoteTopicEmphatic,
    Nante,
    NanteQuote,
    NanteQuoteTopic,
    QuoteAdjective,
    NanteWonder,
    Nanka,
    AsPersonal,
    AsGeneral,
    Emphasis,
    NotToMention,
    EvenCopula,
    QuantityKa,
    IndirectQuestion,
    GladBecause,
    AlsoBe,
    ChoiceCopula,
    LikeText(&'static str),
    FinalMaliya,
    CopulaOnly { past: bool, shaped: bool },
    CopulaAsMuch { past: bool, shaped: bool, topic: bool },
    WantedAmount,
    AsIfQuote,
    QuoteDegree,
    QuoteDegreeAdverbial,
    QuoteOnlyThat,
    Enumerate { with_coda: &'static str, without_coda: &'static str },
    QuoteYara(&'static str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KoJosaSlot {
    Semantic,
    Postposition,
    FinalCase,
    FinalDelimiter,
    NonJosa,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PredicateGlossForm {
    AdnominalModifier,
    AdnominalNominalizer,
    Nominalized,
    Declarative,
    Adverbial,
}

impl ParticleKind {
    pub const ONLY_COPULA: Self = Self::LikeText("뿐");
    pub const LIKE_THING: Self = Self::LikeText(" 같은 거");

    pub fn predicate_gloss_form(self) -> Option<PredicateGlossForm> {
        match self {
            Self::Genitive => Some(PredicateGlossForm::AdnominalModifier),
            Self::NominalizerNo => Some(PredicateGlossForm::AdnominalNominalizer),
            Self::QuoteTopic | Self::QuoteAdjective => Some(PredicateGlossForm::Declarative),
            Self::Adverbial => Some(PredicateGlossForm::Adverbial),
            _ if self.josa_slot() != KoJosaSlot::NonJosa => Some(PredicateGlossForm::Nominalized),
            _ => None,
        }
    }

    pub fn josa_slot(self) -> KoJosaSlot {
        use FromSense as Sense;
        use KoJosaSlot as Slot;
        match self {
            Self::Dative { .. }
            | Self::Locative
            | Self::Comitative
            | Self::Direction
            | Self::Instrumental
            | Self::Adverbial
            | Self::Comparative
            | Self::From(
                Sense::Person
                | Sense::Place
                | Sense::PlaceShort
                | Sense::Material
                | Sense::Agent
                | Sense::Side,
            ) => {
                Slot::Semantic
            }
            Self::Until
            | Self::UntilBy
            | Self::Only
            | Self::Merely
            | Self::OnlyNegative
            | Self::Each
            | Self::From(Sense::Time | Sense::PersonSource) => Slot::Postposition,
            Self::Subject | Self::Object | Self::Complement => Slot::FinalCase,
            Self::Topic
            | Self::Additive
            | Self::Andetc
            | Self::Emphasis
            | Self::NotToMention
            | Self::EvenCopula
            | Self::TopicIn
            | Self::TopicAt
            | Self::AlsoAt
            | Self::AlsoIn
            | Self::TopicInPerson
            | Self::AlsoInPerson
            | Self::TopicWith
            | Self::AsPersonal
            | Self::AsGeneral
            | Self::TopicFrom(_)
            | Self::AlsoFrom(_)
            | Self::FromEven(_) => Slot::FinalDelimiter,
            Self::Genitive
            | Self::FromCame(_)
            | Self::Etc
            | Self::About
            | Self::AboutDemonstrative
            | Self::QuoteTopic
            | Self::OrSomething
            | Self::OrSome
            | Self::IndefiniteWho
            | Self::TopicQuote
            | Self::NominalizerNo
            | Self::NominalizerNoAdnominal
            | Self::WhyIdiom
            | Self::Compound { .. }
            | Self::QuoteAsNominal
            | Self::QuoteTopicEmphatic
            | Self::Nante
            | Self::NanteQuote
            | Self::NanteQuoteTopic
            | Self::QuoteAdjective
            | Self::NanteWonder
            | Self::Nanka
            | Self::QuantityKa
            | Self::IndirectQuestion
            | Self::GladBecause
            | Self::AlsoBe
            | Self::ChoiceCopula
            | Self::LikeText(_)
            | Self::FinalMaliya
            | Self::CopulaOnly { .. }
            | Self::CopulaAsMuch { .. }
            | Self::WantedAmount
            | Self::AsIfQuote
            | Self::QuoteDegree
            | Self::QuoteDegreeAdverbial
            | Self::QuoteOnlyThat
            | Self::Enumerate { .. }
            | Self::QuoteYara(_) => Slot::NonJosa,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NominalChainMatch {
    pub words: Vec<NominalWord>,
    pub particles: Vec<ParticleKind>,
    pub tail: NominalTail,
    pub rule_id: &'static str,
    pub effect: ChainEffect,
    pub model_kept_genitive: bool,
    pub spoken_drops_genitive: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ChainEffect {
    #[default]
    Plain,
    SymbolCopula,
    OrphanCopulaNegative,
    BracketNegCopula,
    JoinPrevious(Retro),
    PronounDe,
    WonderDareka,
    ContrastToNegation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Retro {
    TokoroVol { think_tokens: usize },
    TokoroIng,
    TokoroCopula,
    WakeToiu,
    WakeTena,
    WakeTte,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum NominalTail {
    #[default]
    None,
    Copula(Inflection),
    Predicate(Stem, Inflection),
}

impl NominalTail {
    pub fn inflection(&self) -> Option<&Inflection> {
        match self {
            Self::Copula(inflection) | Self::Predicate(_, inflection) => Some(inflection),
            Self::None => None,
        }
    }

    pub fn inflection_mut(&mut self) -> Option<&mut Inflection> {
        match self {
            Self::Copula(inflection) | Self::Predicate(_, inflection) => Some(inflection),
            Self::None => None,
        }
    }
}

pub const COLLOCATION_RULE: &str = "chain.collocation";

impl NominalChainMatch {
    pub fn is_collocation_object(&self) -> bool {
        self.words.last().is_some_and(|word| word.rule_id == COLLOCATION_RULE)
    }

    pub fn rendered_particles(&self) -> &[ParticleKind] {
        self.words
            .last()
            .and_then(|word| word.realized_particles.as_deref())
            .unwrap_or(&self.particles)
    }

    pub fn fixed(korean: impl Into<String>, rule_id: &'static str) -> Self {
        Self::single(NominalWord::plain(korean, rule_id), rule_id)
    }

    pub fn single(word: NominalWord, rule_id: &'static str) -> Self {
        Self {
            model_kept_genitive: false,
            spoken_drops_genitive: false,
            words: vec![word],
            particles: Vec::new(),
            tail: NominalTail::None,
            rule_id,
            effect: ChainEffect::Plain,
        }
    }

    pub fn with_effect(mut self, effect: ChainEffect) -> Self {
        self.effect = effect;
        self
    }

    pub fn with_particles(mut self, particles: Vec<ParticleKind>) -> Self {
        self.particles = particles;
        self
    }

    pub fn predicate(stem: Stem, inflection: Inflection, rule_id: &'static str) -> Self {
        Self {
            model_kept_genitive: false,
            spoken_drops_genitive: false,
            words: Vec::new(),
            particles: Vec::new(),
            tail: NominalTail::Predicate(stem, inflection),
            rule_id,
            effect: ChainEffect::Plain,
        }
    }
}
