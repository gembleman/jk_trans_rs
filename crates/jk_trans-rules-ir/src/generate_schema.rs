pub trait SchemaEnum: Copy + Eq + 'static {
    const KIND: EnumKind;
    const ALL: &'static [Self];
    fn name(self) -> &'static str;
}

macro_rules! schema_enums {
    ($($(#[$meta:meta])* $ty:ident { $($(#[$vmeta:meta])* $variant:ident),+ $(,)? })+) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
        pub enum EnumKind {
            $($ty),+
        }

        impl EnumKind {
            pub const ALL: &'static [EnumKind] = &[$(EnumKind::$ty),+];

            pub fn name(self) -> &'static str {
                match self {
                    $(EnumKind::$ty => stringify!($ty)),+
                }
            }

            pub const fn variant_count(self) -> usize {
                match self {
                    $(EnumKind::$ty => [$(stringify!($variant)),+].len()),+
                }
            }

            pub fn variant_names(self) -> &'static [&'static str] {
                match self {
                    $(EnumKind::$ty => &[$(stringify!($variant)),+]),+
                }
            }

            pub fn from_name(name: &str) -> Option<EnumKind> {
                EnumKind::ALL.iter().copied().find(|kind| kind.name() == name)
            }
        }

        $(
            named_enum!(@schema $(#[$meta])* $ty { $($(#[$vmeta])* $variant),+ });

            impl SchemaEnum for $ty {
                const KIND: EnumKind = EnumKind::$ty;
                const ALL: &'static [Self] = &[$($ty::$variant),+];

                fn name(self) -> &'static str {
                    $ty::name(self)
                }
            }
        )+
    };
}

schema_enums! {
    AdnTense { Tensed, Prospective, Past, Realis }
    NomKind { Gi, Eum }
    ModalKind {
        Guess, Hearsay, Wonder, Reminder, Recall, Exclaim, Surprise, ObligationReminder, Resolve, Possible,
        Presumed
    }
    Rel {
        And, After, Even, Condition, CondDeclarative, Reason, Sequence, Concessive, Background, While,
        Alternative, Purpose, Intention, Either, Replace, AsSoonAs, Deoni, Discovery, Counterfactual,
        Transition, Alternating, Carried
    }
    Particle {
        Topic, Also, Subject, Object, Genitive, Dative, Locative, Means, With, Only, Bakke, Until,
        EvenRado, EvenJocha, Koso
    }
    FixedMode { Attach, Word, Replace, CopulaReplace }
    QuoteMood { Declarative, Question, Imperative, Propositive }
    FinalMood {
        Declarative, Question, Assertive, Exclamative, Confirm, Imperative, Propositive, Prohibitive,
        Request, Unmarked, Trail
    }
    PredKind { Action, Descriptive, Existence, Copula }
    Tense { NonPast, Past }
    Register { Plain, Casual, Haeyo, Hapsyo }
    Humble { No, Offer, Formal }
    SplitNext { Shireru, Ikaga, OmouChoice, Kosu, NounHead, QuoteVerb }
    Polarity { Neg, Aff }
    Truth { Holds, Fails }
    Closing { Boundary, Joined, Gapped }
    NominalHost { Degree, Kurai, Place, Tokoro, TokoroAdn, What, Pause }
    ChainAfter { Question, NotQuestion, FinalOrSymbol }
    #[derive(strum::IntoStaticStr)]
    CaseParticle {
        #[strum(serialize = "に")]
        Ni,
        #[strum(serialize = "と")]
        To,
        #[strum(serialize = "から")]
        Kara,
    }
    #[derive(strum::IntoStaticStr)]
    BaseKey {
        #[strum(serialize = "に")]
        Ni,
        #[strum(serialize = "には")]
        NiWa,
        #[strum(serialize = "にも")]
        NiMo,
        #[strum(serialize = "にゃ")]
        Nya,
    }
    #[derive(strum::IntoStaticStr)]
    #[strum(serialize_all = "snake_case")]
    CaseRole {
        Object, ObjectKeepTopic, ObjectImpersonal, Comitative, Katsu, Instrumental, Choice, Subject, ListenerSubject, Complement,
        Quote, QuoteAdjective, Comparative, Adverbial, AppearAs
    }
    #[derive(strum::IntoStaticStr)]
    #[strum(serialize_all = "snake_case")]
    BaseRole { DativePerson, DativePlace, Experiencer }
    #[derive(strum::IntoStaticStr)]
    #[strum(serialize_all = "snake_case")]
    FromSense { Time, Person, PersonSource, Place, PlaceShort, Material, Agent, Side }
    #[derive(strum::IntoStaticStr)]
    VerbRealize {
        #[strum(serialize = "stem=하")]
        StemHa,
    }
    HeadCond {
        Pronoun, Katakana, PersonLike, SecondPerson, Adjectival, ShapedNoun, TimeNoun, AdverbTo, ChanNonperson,
        AfterTo, Sole, RoleTitle, ObjectBefore, ResultHead, AbstractResultHead, ObjectAfter,
        OrdinaryThing, ScheduleObject, SpeechObject, LocativeOrAdverbial, ObjectOpen, FirstPerson, AdverbialNoun,
        PlaceSense, WoAdjacent, NiAfterObject, PersonSubjectBefore, PersonEvidence, ListedNiAdverb,
        CountedPerson, RatioHead
    }
    BaseCond { DativePersonal, NiPersonal, PersonDono, WhoKa, NondativeNoun, PersonalPronounHead, SubjectBefore, CountedPerson, ObjectPlacedOn, ObjectGivenTo, TailClassDroppedInCompound }
    FromCond {
        GenitivePerson, AdjacentNaru, CountedPersonChange,
        FromPerson, PersonRangeOrFirst, PassiveFollows, CommonNounOrSuffix, DativePersonal, QuantityHead,
        CountedOrdinal, PhysicalPlace, Pronoun, PlaceStart, RangeAhead, MazuBefore, TablePlaceSource,
        PureTimeSource, PersonSourceNoun, FirstPerson, NoFollows, HouPerson, CopulaFollows, AmountRange,
        PersonDoerBefore, AdjacentLightVerb
    }
    #[derive(strum::IntoStaticStr)]
    #[strum(serialize_all = "snake_case")]
    DeKind { Keep, Locative, Instrumental, Together, Each }
    DeCond {
        GroupHead, Totality, Counted, People, Org, SubjectPlace, DefaultInstrumental, NominalHead,
        DePlaceHead, MeansOrStateHead, Classified, Place, Vehicle, Container, ActivityOrEvent, VenueActivity,
        AnswersInKind, CountedTally
    }
    DeVerbCond { Action, Passive, Progressive, Sahen, HasObject, TakesNoObject }
    DeMid { Locative, Instrumental, Together, Each }
    #[derive(strum::IntoStaticStr)]
    #[strum(serialize_all = "snake_case")]
    DeDefault { Locative, Instrumental }
    DeDefaultScope { Full, PosOnly }
    DeDefaultCond {
        StateNameCompound, DePlaceHead, MeansOrStateHead, TsuLemma, CounterSuffix, InstrumentalPos,
        LexicalTimeHead, NumberOfLatinName, AnswersInKind
    }
    #[derive(strum::IntoStaticStr)]
    #[strum(serialize_all = "snake_case")]
    DeFinish { Keep, Locative, Instrumental, Ni, Eseo, Seo, After, Within, Omit }
    DeFinishCond {
        DokokaPlace, HeadAdjacent, OrdinalSuffix, FinalStretchDistance, NounOrSuffix, LimitNoun, HasPredicate,
        FractionQuantity, CountedSpan, SingleSpan, SpanModified, RemainingPrefix, LodgingCount, InstantNoun,
        PlacePronoun, PlaceWithoutMeans, LexicalTimeHead, BoundaryTimeNoun, PeriodSpan
    }
    ParticleDeCond {
        ChoiceWhRange, DativePersonalHead, UntilNowHead, TokokoroNotPlace, PersonalPronounHead, FirstPersonSura,
        DeicticYatsuPronoun, PronounTailOk, FunctionEndsHere, PlaceHead, PersonalHead, AuxiliaryDe,
        AuxDeCaseReading, AfterNai, GodanIkuInstrumental, TopicMeansNoun, CopulaComma, OrgSuffixHead,
        EventCause, EventVenue, AlsoAtPlace, ConcessiveDeMo, SeasonDaypartSurface, BracketedIdentity
    }
    #[derive(strum::IntoStaticStr)]
    #[strum(serialize_all = "snake_case")]
    GenitivePair { Candidate, NotCandidate }
    GenitivePairCond {
        NominalPair, NextHouOrKata, HeadNumeral, ModifierCounter, ClockTimeHead, ModifierSuffixCounter,
        UnitAfterDigits, ModifierPerson, NextNoun, NextVerbalKata, NextClockTime, NextNounLike, NextNumeral,
        NextPronoun, ModifierFirstTime, NextDativePersonal, ModifierSkillOrSubject, ModifierSetting, ModifierNoun,
        NextTabiNi, ModifierPlacePronoun
    }
    #[derive(strum::IntoStaticStr)]
    #[strum(serialize_all = "snake_case")]
    GenitiveDrop { Drop, Keep, ModelKeep, NaniAru, NaniMusun, SpokenDrop }
    GenitiveDropCond {
        Candidate, NextTabiNi, NextSingleNoun, NextFunctionDeNiWa, NextFunctionDe, NextNoun, NextAdverbial,
        ModifierNoun, ModifierFirstTimeOrBody, HeadLastFirstEvent, ModifierFirstPlace, HeadLastFirstPlace,
        ModifierPlacePronoun,
        NextVerbalKata, ModifierPersonal, MarkKeep, MarkDrop, NextClockTime, ModifierClockTime,
        ModifierNani, NextFormalHead, NextSpatialHead, NextArgumentFunction, NextPredicateFunction, ModifierPronoun,
        NextSameNoun, ModifierDemonstrative
    }
    CompoundGate { Merge, Keep }
    CompoundGateCond {
        TeKuru, AuxIrrealis, AfterWo, AfterSahenNoun, NominalSugiAfterTte, Joined, ContentPredicate,
        HasDictionary, VerbRenyou, VerbRenyouSurface, AdjectiveStem, DasuPotentialForm, DasuJoined,
        TsukiAfterQuantity
    }
    CparticleShape {
        Te, Renyo, TeHa, TeMo, TeWo, TeDake, TeDakeHa, TeNoAdnominal, BareAdnominal, TaAdnominal, ToBa,
        TeJaNaku, TeFocus, TeNominalTail, Fixed, CausativeCond, VolitionalAdnominal, Zu, Tatte
    }
    CparticleLead { Bare, JosaRo, JosaEul }
    CparticleKind { Suru, Tsuku, Nishite }
    CparticleForm { LiteraryRi, VolitionalAdnominal }
    CparticleFlag { Ungoverned }
    CparticleCond {
        RangeEndpoint, StemOnly, ObjectBefore, EvalAfter, Counted, ClauseStart, InterrogativeHost,
        LoneCounter, PairedForm, Collocation, DistributiveQuantity, TsukiPostposition,
        OngoingActivityHost, NegativeExpectationAfter, FirstOrFinallyAfter
    }
    NiAdverbCond {
        PrevNo, PrevAdnominalPredicate, PrevPredicate, PrevPunctOrStart, PrevMadeParticle
    }
    KotoHead { Itsumo, Nani, Person, Thing, Talked, NotHead }
    KotoHeadCond {
        ParticleNo, ItsumoContent, TameHead, NaniContent, NoParticle, PersonContent, LastNounOrPlace,
        TalkedPersonObject, ReflexiveObject, DoneObject, MeaningAsked
    }
    KotoOutcome { Reject, Word, AbsorbObject, AbsorbSubject, AbsorbTopic, AbsorbAdditive }
    KotoRoleCond {
        FinalPosition, GaEmotion, Governed, NoFunction, FunctionWo, FunctionGa, FunctionHa, FunctionMo,
        FunctionPredicative
    }
    KotoWordSlot { Head, Koto, SonnaTopic, SonnaPlain }
    TameRole { Purpose, PurposeFinal, Cause, Fault }
    TameRoleCond { BareFinal, HeadPurpose }
    DeMoRole { Negative, NegativeDescriptive, NegativeAction, Also, Existential, Choice }
    DeMoShape { NominalMo, AdverbialMo, NominalSura }
    DeMoHeadCond {
        SingleContent, SooKooAaSurface, PersonalHead, PersonalPronounHead,
        WakeNoun, AlsoAtPlace, SeasonDaypart, KotoMonoSurface
    }
    DeMoHeadKind { Even, EvenExistential, Fixed, Demonstrative, Other }
    ParticleSenseKind {
        About, AboutDemonstrative, Additive, Andetc, ChoiceCopula, Comparative, Direction, Each, Emphasis, Etc,
        Genitive, IndefiniteWho, IndirectQuestion, Locative, Merely, Nanka, NanteQuote, NominalizerNo,
        NominalizerNoAdnominal, NotToMention, Object, Only, OnlyNegative, OrSome, QuantityKa, QuoteDegree,
        QuoteOnlyThat, QuoteTopic, QuoteTopicEmphatic, Subject, Topic, EvenCopula, AsPersonal, Instrumental,
        TopicAt, AlsoAt, AlsoIn, WhyIdiom, QuoteDegreeAdverbial, QuoteAsNominal
    }
    ParticleCond {
        WhatCounterBefore, NextWithinFunction, NominalizerCopulaAhead, AdnominalPredicateBefore,
        InterrogativeHead, DisparagedHead, NanteBareTail, AffirmedCopulaClosing, AffirmedCopulaAny,
        NotOnlyTailPlain, NotOnlyTailTopic, HodoNegated, HodoTopicOnlyTail, ComparedNominalBefore,
        QuantityWordBeforeBefore, DegreeWord, PersonalHead, PersonalPronounHead,
        PersonPronounSurface, PersonSurface, NiLocativeNounAfter, NiHeadOk, HeadEndsHiragana,
        SaeBeforeConditional, JaNaiAfterOne, JaNaiAfterTwo, HonorificHead,
        QuoteOnlyTailOk, NamingVerbTail, ColloquialTeHead, WhatYaraFollows,
        BakariSurface, PlaceHead, ConsequencePredicate, QuoteNamesNextNoun
    }
    PredicateRole {
        Start, Te, Contrast, Reason, Listing, Cond, While, Also, Even, Past, Negate, Polite, Nominal, Only, Nai,
        Tail, Copula
    }
    QuoteUse { Host, Nominal, Link, End, List, ListEnd, ListTail }
    CoverHost { None, Noun, Josa, Pred, Sound, Stretched, SplitNoun, SplitPred, Any }
    CoverFact {
        QuoteFollows, AfterInterrogative, AfterVerbEnd, AfterVerbStem, AfterVerbContinuative, RepeatsPrevious,
        SentenceEndFollows, ClauseEndFollows, StretchedEndFollows, AfterDerivedVerb,
        QuestionMarkFollows
    }
    VerbCond {
        TeMorau, TeMorauReceive, MorauListener, Past, Adnominal, TeLink, Passive, Causative, TeAgeru, Adjacent,
        Bare, KaSuffix, YuSingle, NegativeZu, Zonbun, SahenNonthink, GovernsIns,
        GovernsQuote, GovernsComitative, GovernsCmp, GovernsNiAcc, GovernsNiIns, TeHoshii, GovernsWithoutSource,
        MayGovernNi, TakesAccusative, AdjectivalSuffix, ObjectIdiom, AbilityGoverns
    }
    DetachedReading { Main, LastResort, Late, Nominalizer }
    DetachedAfter { Boundary, Any, Adn }
    DetachedHost { None, Noun, Adjn, Pred, Start, Lone, Any }
    DetachedFlag { None, Dash, Attach, Gap, Nom, Bare }
    Necessity { Must, MustNot }
    NecessityForm {
        Nakereba, Nakute, Naito, Nakya, Beki, BekiNegPast, BekiDewaNai, Bekarazu, Tewa, DeNakereba, Shared,
        DameCondition
    }
    TailJoin { A, Go, Eu, Text, Copula, Special, Adnominal, Gi, EmbeddedQuestion, Prospective }
    Ability { Can, Cannot }
    AbilityForm { Plain, TopicWa, AlsoMo, Honorific, JiMot }
    Desire { Want, Hope }
    DesireForm {
        Tai, Tagaru, TeHoshikunaru, TeHoshii, ItadakiTai, TeHoshigaru, TeHoshigaruSpaced,
        TeHoshigaruBare, TeHoshikunai, NaideHoshii, NaideHoshiiGyeot, TeHoshiiGyeot, HoshiiTa, HoshiiGyeot
    }
    Conjecture { Seems, SeemsBecome, Unsure, AsIf }
    ConjectureForm { Plain, Adnominal, NiNaru, Kamo, Stative, Prospective }
    Benefactive { Give, GiveHonorific, GiveHumble, Receive, Request }
    BenefactiveForm {
        Te, TeRespaced, TeKudasaru, GoSuru, GoSuruNoun, GoSuruAfterJu, TeMorau,
        TeMorauDemand, TeMorauDemandPlain
    }
    ParticleMood {
        Start, Question, Ka, KaAdverbial, Kashira, Wonder, Reminder, Confirm, Yo, Wa, Zo,
        Command, Ne, Exclamative, Assertive, Recall, Prohibitive, KaI
    }
    ParticleSite { Copula, BareCopula, Predicate, VerbTerminal }
    PhraseRun {
        Mizushirazu, KitaiGreeting, DaToStutter, TokoroDe, CommaIdioms, WonderKotoDe, DouiuKoto, InterjectionNa,
        IdiomTail, TekiNa, OkitaiIiKo, Nanchara, NaniIdiom, NakuIdiom, IkuraNaniDemo, ShittaKoto, NegativeAdverb
    }
    PhraseFit {
        Unjudged, Whole, Partial, ReachingClosed, ReachingOpen, Reaching, Short, NaStretch, NoNaStretch
    }
    PhraseGuard {
        FixedPredicateOp, SingleTokenSegment, NominalSegment, AdverbialSegment,
        CommaPreviousNominalHost, NextIsComma, AfterChainPredicate, LoneContentSegment, ClosedThreeAhead,
        NiSuruAfterTwo, AdverbHeadVerbalNegated, AdverbHeadPotentialNegated,
        AdverbHeadNegated,
        IndefiniteHeadAffirmative, AdverbHeadVerbalAffirmative, AdverbHeadAffirmative,
        AfterComparisonMarker, WrittenLine, AdverbHeadDegreeGrowth
    }
    PhraseEmit { Word, WordGapped, Stutter, Segment, SegmentCounted, SegmentCountedMerged, SegmentOrphanComma, WordGappedCounted }
    NominalRun { Opening, Attach, AfterNoun }
    NominalGuard {
        PreviousFilled, PreviousSinoKind, PreviousHasJapanese, HallName, PreviousTokenAllHan,
        SuffixedHeadword, PreviousDurationKorean
    }
    NominalEmit { Word, Append, AppendOnce }
    MergeSlot {
        AppearanceSou, CopulaEruNominal, CopulaEruIndependent, Gachi, YoiEasy, KiGaSuru, TeAuxNasai,
        ShapedYouNi, HearsaySouNaNo, NagaraNiShite, Last, DakeAtte, YamuWoEru,
        AppearanceAfterFunction, MitaiYou, ZaruWoEru, Honorific, NakuMoBeforeNai,
        ProhibitionBeforeDame, HokaBeforeNai, NecessityBeforeMai, CompoundTail
    }
    SentenceCue { Recollection, ThingTopic, DefinitionTopic, SubjectMarked, TopicMarked, QuestionAhead, ConditionBefore, HearsaySource, OpenQuestion }
    FrameSlot { Construction, AfterAux, NominalHost, NominalEvent }
    MergeStart { HostContent, HostFunction, HostLast, HostLastTwo, NextFirst }
    MergeRecord { CopulaEru, ShapedYouNi, YamuWoEru, Zaru }
    SegKind { Nominal, Predicate, Adverbial, Independent, Symbol }
    GlossKind {
        Initial, Vowel, Epenthetic, Nasal, OnsetCoda, Stop, Sonorant, AgentEnd, VowelShift, ShortCodaAdjusted,
        ShortCodaEpenthetic, ShortCodaNasal, DropGeminate, Affricate, AffricateVowel
    }
    PoliteTailCond { Nano, Question, NounHost, AttachHost, FillerAno, YoKeepingHost }
    PoliteFlags { Host, Attached, Detached, Joined }
    FillerDesuNeCond { ShapeAtStart }
    OrphanFinalCond {
        NenPrevPredicate, Prev2NotIrrealis, PrevTerminalOrAdnominal, PrevTaTerminalOrAdnominal, NextQuestionMark,
        StretchedNeBeforeTail, NegatingPrefixBeforeTail, OrphanNaAdnominal, ContinuesAfter, NaFinalParticle, NextNotPunct
    }
    CauseKind {
        And, Whether, WhetherAsk, WhetherAlso, WhyWonder, Koso, Certain, Maliya, ReasonTo,
        Final, Maybe, Wonder, Guess, But, Quote, MoodAssertive, MoodExclamative, MoodConfirm,
        MoodGuessConfirm, BareFinal,
        MoodQuestion, MoodReminder, MoodWonder
    }
    CausePoliteness { Plain, Polite }
    CopulaCauseCond {
        SentenceFinal, Comma, Question, Remind, NoKaDotsEmbedded, NextKimatteru, HeadNominal,
        LicensesTteQuote, QuoteAfterBreak, VolitionalDa, AfterShiFinalOnly
    }
    Connective { Reason, Sequence, Background, And, Concessive, ConcessiveQuote, CausalQuote, GoMalgo, ReasonMon }
    CopulaTailCond { SentenceFinal, Comma }
    OrphanSiteCond {
        SentenceStart, InterjectionBefore, NextBreak, HeadClauseEnd, WaParticle,
        NoParticle, NaNominalizer, RenyouEnd
    }
    NoChainAsk { Plain, NanDesuKa, KaNa }
    PoliteCloseForm { Plain, Past, Renyou, RenyouPast, RenyouNegative, RenyouPastNegative }
    NotThatParticlesCond { KaNaPair }
    PronounDeCond {
        Humble, RequestFollows, AreConcessive, PredicateFollows, AfterWa, SentenceLead,
        SoreConjunctive, ClauseEndsAfter, NonSymbolFollows, CopulaFollows
    }
    QuoteNextCond { IsComma, HeadIsNominal, NextIsNominal, NextIsEvaluative, IsFinal, EndsBare }
    OrphanSlot { Early, Late }
    OrphanHead { Noun, Adnominal, Josa }
    OrphanPlace { Direct, Comma, StrictSymbol, RelaxedSymbol }
    OrphanNextCond { NextUnknown, QuoteVerbFollows, WaveMarkBefore }
    OrphanSuffix { Percent, ClosingQuote, Exclamation, AngleNoun, ClosingTag, BridgeMark }
    TameReading { Purpose, Cause }
    CollocCond { Passive, FollowNante, DativePersonBefore, DescribedNoun, ReproachedNoun, Ongoing }
    HostForm { Pred, Bare, Na, DeAru, No }
    FrameCond {
        OriginHead,
        TokoroModified,
        DegreeCueBefore,
        ConditionCueBefore,
        SameLemmaFollows,
        SituationCueBefore,
        ProvisoCueBefore,
        YaraPairBefore,
        YaraPairAhead,
    }
    CopulaOrphan { Hosted, AfterNode, LineHead }
    ArgumentClass { Absent, Other, Person }
    ResultCausation { Become, Act, Prevent }
    CompelledForm { Short, Long }
    CompelledTense { Nonpast, Past }
    CompelledEnding { Close, FinalParticle, Conjunctive, Adnominal }
}

impl NecessityForm {
    pub fn is_casual(self) -> bool {
        matches!(self, NecessityForm::Naito | NecessityForm::Nakya)
    }
}

impl PredicateRole {
    pub fn is_extended(self) -> bool {
        matches!(
            self,
            PredicateRole::Nominal
                | PredicateRole::Only
                | PredicateRole::Nai
                | PredicateRole::Tail
                | PredicateRole::Copula
        )
    }

    pub fn connects(self) -> bool {
        let is_operator = matches!(self, PredicateRole::Past | PredicateRole::Negate | PredicateRole::Polite);
        !is_operator && !self.is_extended()
    }
}

impl CaseRole {
    pub fn is_ni_frame(self) -> bool {
        matches!(
            self,
            CaseRole::Object
                | CaseRole::ObjectKeepTopic
                | CaseRole::ObjectImpersonal
                | CaseRole::Comitative
                | CaseRole::Katsu
                | CaseRole::Instrumental
                | CaseRole::Choice
                | CaseRole::Comparative
                | CaseRole::Subject
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct EnumValue {
    pub kind: EnumKind,
    pub index: u8,
}

impl EnumValue {
    pub const fn new(kind: EnumKind, index: u8) -> EnumValue {
        assert!((index as usize) < kind.variant_count(), "enum value index is outside its kind");
        EnumValue { kind, index }
    }

    pub fn of<T: SchemaEnum>(value: T) -> EnumValue {
        let index = T::ALL.iter().position(|candidate| *candidate == value).expect("every variant is listed in ALL");
        EnumValue { kind: T::KIND, index: index as u8 }
    }

    pub fn get<T: SchemaEnum>(self) -> Option<T> {
        if self.kind == T::KIND { T::ALL.get(self.index as usize).copied() } else { None }
    }

    pub fn from_name(kind: EnumKind, name: &str) -> Option<EnumValue> {
        let index = kind.variant_names().iter().position(|variant| *variant == name)?;
        Some(EnumValue { kind, index: index as u8 })
    }

    pub fn name(self) -> &'static str {
        self.kind.variant_names()[self.index as usize]
    }
}

named_enum! {
    FrameTag {
        Adnominal, Head, Nominal, Copula, Negate, Past, Polite, Quote, Modal, EmbeddedQuestion, Relation, Focus,
        Final, Adverbial, Fixed
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PayloadKind {
    Enum(EnumKind),
    OptionalEnum(EnumKind),
    Str,
}

impl FrameTag {
    pub fn payload(self) -> &'static [PayloadKind] {
        match self {
            FrameTag::Adnominal => &[PayloadKind::Enum(EnumKind::AdnTense)],
            FrameTag::Head => &[PayloadKind::Str],
            FrameTag::Nominal => &[PayloadKind::Enum(EnumKind::NomKind)],
            FrameTag::Copula | FrameTag::Negate | FrameTag::Past | FrameTag::Polite => &[],
            FrameTag::EmbeddedQuestion => &[],
            FrameTag::Quote => &[PayloadKind::Enum(EnumKind::QuoteMood)],
            FrameTag::Modal => &[PayloadKind::Enum(EnumKind::ModalKind)],
            FrameTag::Relation => &[PayloadKind::Enum(EnumKind::Rel)],
            FrameTag::Focus => &[PayloadKind::Enum(EnumKind::Particle)],
            FrameTag::Final => &[PayloadKind::Enum(EnumKind::FinalMood)],
            FrameTag::Adverbial => &[PayloadKind::OptionalEnum(EnumKind::Particle)],
            FrameTag::Fixed => &[PayloadKind::Str, PayloadKind::Enum(EnumKind::FixedMode)],
        }
    }

    pub fn braced(self) -> bool {
        self == FrameTag::Fixed
    }
}

named_enum! {
    TypedFlag {
        Literary = "literary",
        Volitional = "volitional",
        FoldTense = "fold_tense",
        RenyouStop = "renyou_stop",
        TeForm = "te_form",
        WhHead = "wh_head",
        NaForm = "na_form",
        TteQuote = "tte_quote",
        QuestionMark = "question_mark",
        Spoken = "spoken",
        CasualFinal = "casual_final",
        Rhetorical = "rhetorical",
        CopulaParticled = "copula_particled",
        KaraCopula = "kara_copula",
        KaraConjecture = "kara_conjecture",
        UnmarkedAsk = "unmarked_ask",
        Deliberative = "deliberative",
        AskedByMark = "asked_by_mark",
    }
}

named_enum! {
    TextOp {
        Attach = "attach",
        AttachEu = "attach_eu",
        CopulaAttach = "copula_attach",
        AForm = "a_form",
        CauseForm = "cause_form",
        DeclarativePlain = "declarative_plain",
        HaeyoAForm = "haeyo_a_form",
        Formal = "formal",
        NameTopic = "name_topic",
        NameAlso = "name_also",
    }
}

impl TextOp {
    pub fn takes_suffix(self) -> bool {
        matches!(self, TextOp::Attach | TextOp::AttachEu | TextOp::CopulaAttach | TextOp::Formal)
    }
}

named_enum! {
    StemPred {
        OuterIsCopulaNeg = "outer_is_copula_neg",
        IsCopulaLike = "is_copula_like",
        OuterIsExistenceAux = "outer_is_existence_aux",
        IsHonorificSi = "is_honorific_si",
        IsNegatedIssAux = "is_negated_iss_aux",
        EndsWithGyeot = "ends_with_gyeot",
        EndsWithSsCoda = "ends_with_ss_coda",
        IsAdnominalOnly = "is_adnominal_only",
        ImperativeHomograph = "imperative_homograph",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BridgeParam {
    Frames,
    Register,
    Text,
    Tense,
}

named_enum! {
    Bridge {
        HeadTail = "head_tail",
        LeadAtTense = "lead_at_tense",
        HostedCopulaNegative = "hosted_copula_negative",
        HostedCopulaPositive = "hosted_copula_positive",
        NotThat = "not_that",
        SequenceThen = "sequence_then",
        AppendTail = "append_tail",
        NegatedCopulaAssembly = "negated_copula_assembly",
        NounClauseOrHeadTail = "noun_clause_or_head_tail",
        NegativeNounClause = "negative_noun_clause",
    }
}

impl Bridge {
    pub fn params(self) -> &'static [BridgeParam] {
        match self {
            Bridge::HeadTail => &[BridgeParam::Text, BridgeParam::Text, BridgeParam::Frames],
            Bridge::LeadAtTense | Bridge::HostedCopulaNegative | Bridge::HostedCopulaPositive => {
                &[BridgeParam::Text, BridgeParam::Tense, BridgeParam::Frames]
            }
            Bridge::NotThat => &[BridgeParam::Text, BridgeParam::Frames],
            Bridge::SequenceThen => &[BridgeParam::Text],
            Bridge::AppendTail => &[BridgeParam::Text, BridgeParam::Frames],
            Bridge::NegatedCopulaAssembly => {
                &[BridgeParam::Tense, BridgeParam::Register, BridgeParam::Frames]
            }
            Bridge::NounClauseOrHeadTail => &[BridgeParam::Text, BridgeParam::Text, BridgeParam::Frames],
            Bridge::NegativeNounClause => &[BridgeParam::Text, BridgeParam::Frames, BridgeParam::Frames],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum ParamKind {
    Enum(EnumKind),
    Frames,
    Frame,
    Bool,
    Text,
}

pub const FRAMES_TYPE: &str = "Frames";
pub const FRAME_TYPE: &str = "Frame";
pub const BOOL_TYPE: &str = "Bool";
pub const TEXT_TYPE: &str = "Text";

impl ParamKind {
    pub fn from_name(type_name: &str) -> Option<ParamKind> {
        [ParamKind::Frames, ParamKind::Frame, ParamKind::Bool, ParamKind::Text]
            .into_iter()
            .find(|kind| kind.name() == type_name)
            .or_else(|| EnumKind::from_name(type_name).map(ParamKind::Enum))
    }

    pub fn name(self) -> &'static str {
        match self {
            ParamKind::Enum(kind) => kind.name(),
            ParamKind::Frames => FRAMES_TYPE,
            ParamKind::Frame => FRAME_TYPE,
            ParamKind::Bool => BOOL_TYPE,
            ParamKind::Text => TEXT_TYPE,
        }
    }

    pub fn holds_frames(self) -> bool {
        matches!(self, ParamKind::Frames | ParamKind::Frame)
    }
}

pub const STEM_KIND_FIELD: &str = "kind";
pub const STEM_KOREAN_KIND_FIELD: &str = "korean_kind";
pub const STEM_HUMBLE_FIELD: &str = "humble";
pub const TYPED_SPLIT_NEXT_FIELD: &str = "split_next";
