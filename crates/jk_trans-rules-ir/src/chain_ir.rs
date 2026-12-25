pub use crate::generate_schema::{Ability, AbilityForm};
pub use crate::generate_schema::{Desire, DesireForm};
pub use crate::generate_schema::{Conjecture, ConjectureForm};
pub use crate::generate_schema::{Necessity, NecessityForm};
pub use crate::generate_schema::FrameSlot;
use crate::fact_ir::FactId;
use crate::form_set::FormSet;
use crate::table_ir::CondIR;
use crate::wire::{Wire, WireReader, WireWriter};
use std::marker::PhantomData;

named_enum!(Polarity { Affirmative = "Affirmative", Negative = "Negative" });
named_enum!(Tense { NonPast = "NonPast", Past = "Past" });
named_enum!(PredKind {
    Action = "Action",
    Descriptive = "Descriptive",
    Existence = "Existence",
    Copula = "Copula",
});
named_enum!(Tag {
    Progressive = "Progressive",
    Desiderative = "Desiderative",
    Negative = "Negative",
    LexicalNegation = "LexicalNegation",
    EasyHard = "EasyHard",
    Ppoi = "Ppoi",
    ObligationCasual = "ObligationCasual",
});
named_enum!(Aux {
    None = "none",
    Potential = "Potential",
    Benefactive = "Benefactive",
    Appearance = "Appearance",
});
named_enum!(ConstructionOp {
    Zaru = "Zaru",
    PassiveEru = "PassiveEru",
    YamuWoEru = "YamuWoEru",
    EasyHardNaru = "EasyHardNaru",
    Kamo = "Kamo",
});
named_enum!(Rel {
    Intention = "Intention",
    Condition = "Condition",
    Sequence = "Sequence",
    And = "And",
    Reason = "Reason",
    Either = "Either",
    After = "After",
    AsSoonAs = "AsSoonAs",
    While = "While",
    CondDeclarative = "CondDeclarative",
    Even = "Even",
    Transition = "Transition",
    Alternating = "Alternating",
    Alternative = "Alternative",
    Carried = "Carried",
});
named_enum!(QuoteMood {
    Declarative = "Declarative",
    Imperative = "Imperative",
    Propositive = "Propositive",
});
named_enum!(KotoKind {
    Ability = "Ability",
    Decision = "Decision",
    Consequence = "Consequence",
    Existence = "Existence",
});
named_enum!(FrameName {
    Imperative = "IMPERATIVE",
    ProhibitiveLiterary = "PROHIBITIVE_LITERARY",
    Declarative = "DECLARATIVE",
    DeclarativePlain = "DECLARATIVE_PLAIN",
    Adverbial = "ADVERBIAL",
    AdverbialTopic = "ADVERBIAL_TOPIC",
    AdverbialAlso = "ADVERBIAL_ALSO",
    AdverbialOnly = "ADVERBIAL_ONLY",
    AdverbialOnlyNegative = "ADVERBIAL_ONLY_NEGATIVE",
    AdverbialUntil = "ADVERBIAL_UNTIL",
    AdverbialEven = "ADVERBIAL_EVEN",
    AdverbialAtLeast = "ADVERBIAL_AT_LEAST",
    Adnominal = "ADNOMINAL",
    Infinitive = "INFINITIVE",
    TaraWonder = "TARA_WONDER",
    TaraSuggest = "TARA_SUGGEST",
    Reminder = "REMINDER",
    Question = "QUESTION",
    Assertive = "ASSERTIVE",
    KiAlso = "KI_ALSO",
    Wonder = "WONDER",
    Propositive = "PROPOSITIVE",
    TeNaCause = "TE_NA_CAUSE",
    Resolve = "RESOLVE",
    GoPurpose = "GO_PURPOSE",
    PlainCommand = "PLAIN_COMMAND",
    WonderThat = "WONDER_THAT",
    Recall = "RECALL",
    NounClauseMeans = "NOUN_CLAUSE_MEANS",
    NounClauseMeansAlso = "NOUN_CLAUSE_MEANS_ALSO",
    MeansNoun = "MEANS_NOUN",
    MeansNounAdnominal = "MEANS_NOUN_ADNOMINAL",
    ReasonMon = "REASON_MON",
    ReasonToka = "REASON_TOKA",
    ReasonTokaMeans = "REASON_TOKA_MEANS",
    NegGuessBut = "NEG_GUESS_BUT",
    NegativeEither = "NEGATIVE_EITHER",
    ParentheticalGundae = "PARENTHETICAL_GUNDAE",
    ObligationReminder = "OBLIGATION_REMINDER",
    PropositiveVolitional = "PROPOSITIVE_VOLITIONAL",
    CondWish = "COND_WISH",
    RegretGeol = "REGRET_GEOL",
    Prohibitive = "PROHIBITIVE",
    GuessFinal = "GUESS_FINAL",
    WonderExclaim = "WONDER_EXCLAIM",
    Toka = "TOKA",
    WonderNominalized = "WONDER_NOMINALIZED",
    WonderVolitional = "WONDER_VOLITIONAL",
    WonderVolitionalAlso = "WONDER_VOLITIONAL_ALSO",
    WonderGeol = "WONDER_GEOL",
    QuoteInvite = "QUOTE_INVITE",
    ObligeThingTopic = "OBLIGE_THING_TOPIC",
    HodoTopic = "HODO_TOPIC",
    KotoInstruction = "KOTO_INSTRUCTION",
    MamaBare = "MAMA_BARE",
    AndTopic = "AND_TOPIC",
    AdnominalProspective = "ADNOMINAL_PROSPECTIVE",
    AdnominalDake = "ADNOMINAL_DAKE",
    Nominalized = "NOMINALIZED",
    NominalizedEum = "NOMINALIZED_EUM",
    Exclamative = "EXCLAMATIVE",
    NounClauseBare = "NOUN_CLAUSE_BARE",
    NounClauseGeoAsk = "NOUN_CLAUSE_GEO_ASK",
    Confirm = "CONFIRM",
    GuessAnd = "GUESS_AND",
    GuessReason = "GUESS_REASON",
    GuessQuoteAlso = "GUESS_QUOTE_ALSO",
    GuessQuote = "GUESS_QUOTE",
    WonderAdnominal = "WONDER_ADNOMINAL",
    WonderGeoAdnominal = "WONDER_GEO_ADNOMINAL",
    GuessAdnominal = "GUESS_ADNOMINAL",
    GuessHago = "GUESS_HAGO",
    ReminderQuote = "REMINDER_QUOTE",
    GuessContrast = "GUESS_CONTRAST",
    GuessConcessive = "GUESS_CONCESSIVE",
    GuessGeoFinal = "GUESS_GEO_FINAL",
    GuessFinalT = "GUESS_FINAL_T",
    GuessWillFinal = "GUESS_WILL_FINAL",
    Request = "REQUEST",
    ImperativeLiterary = "IMPERATIVE_LITERARY",
    AskNa = "ASK_NA",
    NotToldQuestion = "NOT_TOLD_QUESTION",
    WouldBeBackground = "WOULD_BE_BACKGROUND",
    GuessQuoteTopic = "GUESS_QUOTE_TOPIC",
    GuessReasonTrail = "GUESS_REASON_TRAIL",
    EmbeddedQuestionPlain = "EMBEDDED_QUESTION_PLAIN",
    WhetherDepending = "WHETHER_DEPENDING",
    CauseFinal = "CAUSE_FINAL",
    CauseKoso = "CAUSE_KOSO",
    EverMore = "EVER_MORE",
    AlongWith = "ALONG_WITH",
    EvenVolitional = "EVEN_VOLITIONAL",
    TokaPropositive = "TOKA_PROPOSITIVE",
    IntentionUntilTopic = "INTENTION_UNTIL_TOPIC",
    IntentionOnlyIf = "INTENTION_ONLY_IF",
    AlternativeTensed = "ALTERNATIVE_TENSED",
});
named_enum!(ModalKind {
    Obligation2 = "Obligation2",
    ZuProhibitTail = "ZuProhibitTail",
    ElidedMoveTail = "ElidedMoveTail",
    ObligationNegHead = "ObligationNegHead",
    ObligationNegHeadPast = "ObligationNegHeadPast",
    ReminderNegation = "ReminderNegation",
});
slot_fn_enum!(ExternFn {
    Nominalizer = "nominalizer",
    KotoDecisionResolvePolite = "koto_decision_resolve_polite",
    ConstructionChaIya { split_iya: BoolSlot } = "construction_cha_iya",
    ObligationBekiNegNoKa { new_stem: StemRef } = "obligation_beki_neg_no_ka",
    ObligationCasual = "obligation_casual",
    Obligation2General = "obligation2_general",
    ObligationGeneral = "obligation_general",
    ProhibitionGeneral = "prohibition_general",
    NakuHaNaiMid = "naku_ha_nai_mid",
    KimaruCertain = "kimaru_certain",
    ShikaNaiSou { base: StemRef } = "shika_nai_sou",
    TeAuxBenefactivePropositive { wonder: BoolSlot } = "te_aux_benefactive_propositive",
    TeAuxDemandImperative = "te_aux_demand_imperative",
    TeAuxAuxiliaryVolitional { wonder: BoolSlot } = "te_aux_auxiliary_volitional",
    TeAuxAdnominalEnd = "te_aux_adnominal_end",
    TeAuxDefaultApply = "te_aux_default_apply",
    TaTokaTail = "ta_toka_tail",
    TaTteKa = "ta_tte_ka",
    VerbJaTail = "verb_ja_tail",
    BareJaNakute = "bare_ja_nakute",
    BareKamoApply = "bare_kamo_apply",
    DakeKamoMerged = "dake_kamo_merged",
    HeadNominal = "head_nominal",
    HeadCopula = "head_copula",
    KudasaiRequestFinish = "kudasai_request_finish",
    ProgressiveAdnominalEnd { carried: StemRef, past_now: BoolSlot } = "progressive_adnominal_end",
    ConjectureAfterNegationPast = "conjecture_after_negation_past",
    CompoundParticleTail = "compound_particle_tail",
    KiGaSuru = "ki_ga_suru",
    SeemingOnly = "seeming_only",
    SeemingDeYokatta = "seeming_de_yokatta",
    AppearanceDeYokatta = "appearance_de_yokatta",
    PermissionConditional { mo_yoroshii: BoolSlot } = "permission_conditional",
    TeYokatta = "te_yokatta",
    GaruActing { after_adjective: BoolSlot, adjective_potential: BoolSlot } = "garu_acting",
});
slot_fn_enum!(StageFn {
    HeadNominalIdiomTail = "head_nominal_idiom_tail",
    HeadNominalTokaPhraseStem = "head_nominal_toka_phrase_stem",
    HeadNominalJaTailGeneral = "head_nominal_ja_tail_general",
    BareKamoTail = "bare_kamo_tail",
    DakeKamoShape = "dake_kamo_shape",
    ConstructionObligation = "construction_obligation",
    ConstructionObligation2 = "construction_obligation2",
    ConstructionProhibition = "construction_prohibition",
    ConstructionYamuWoEru = "construction_yamu_wo_eru",
    ConstructionKotoExistence = "construction_koto_existence",
    ConstructionNiIkuKuru = "construction_ni_iku_kuru",
    ConstructionShikaNai = "construction_shika_nai",
    ConstructionAdjectiveKuHaNai = "construction_adjective_ku_ha_nai",
    ConstructionPermission = "construction_permission",
    ConstructionChaiNaiIru = "construction_chai_nai_iru",
    ConstructionChaiNaiChau = "construction_chai_nai_chau",
    ConstructionAppearanceNiNaru = "construction_appearance_ni_naru",
    ConstructionAppearance = "construction_appearance",
    WithoutDoing = "without_doing",
    AdnominalRenyouGenitive = "adnominal_renyou_genitive",
    AdnominalTeDemo = "adnominal_te_demo",
    AdnominalAfterDoingQuoteDa = "adnominal_after_doing_quote_da",
    AdnominalAfterDoingQuote = "adnominal_after_doing_quote",
    AdnominalTeNoNoun = "adnominal_te_no_noun",
    AdnominalKaraKoso = "adnominal_kara_koso",
    AdnominalUntil = "adnominal_until",
    AdnominalDegreeCondition = "adnominal_degree_condition",
    AdnominalPurposeQuote = "adnominal_purpose_quote",
    AdnominalTteMisc = "adnominal_tte_misc",
    AdnominalNadoQuote = "adnominal_nado_quote",
    NounClauseRenyouDeMoSuru = "noun_clause_renyou_de_mo_suru",
    NounClauseVoiceGiParticle = "noun_clause_voice_gi_particle",
    NounClauseNegated = "noun_clause_negated",
    NounClauseYori = "noun_clause_yori",
    NounClauseRenyouTopic = "noun_clause_renyou_topic",
    NounClauseKanaNameTopic = "noun_clause_kana_name_topic",
    NounClauseMoContrast = "noun_clause_mo_contrast",
    NounClauseNounClause = "noun_clause_noun_clause",
    AdnominalToNo = "adnominal_to_no",
    AdnominalDakeBenefit = "adnominal_dake_benefit",
    AdnominalDakeQuote = "adnominal_dake_quote",
    AdnominalBakariKara = "adnominal_bakari_kara",
    AdnominalCopulaHead = "adnominal_copula_head",
    AdnominalDakeEtc = "adnominal_dake_etc",
    AdnominalDakeTail = "adnominal_dake_tail",
    FinalParticleSahenWillNe = "final_particle_sahen_will_ne",
    FinalParticleShitsureiNe = "final_particle_shitsurei_ne",
    FinalParticleHonorificWonder = "final_particle_honorific_wonder",
    FinalParticleSoftCommand = "final_particle_soft_command",
    FinalParticleRhetoricalKa = "final_particle_rhetorical_ka",
    FinalParticleJanTte = "final_particle_jan_tte",
    FinalParticleNounClauseBare = "final_particle_noun_clause_bare",
    FinalParticleMood = "final_particle_mood",
    AdnominalParticleRun = "adnominal_particle_run",
    TeAuxBenefactiveDemand = "te_aux_benefactive_demand",
    TeAuxKurePlainQuestion = "te_aux_kure_plain_question",
    TeAuxBenefactiveFinal = "te_aux_benefactive_final",
    ConnectiveRequestTe = "connective_request_te",
    ProgressiveHonorificOra = "progressive_honorific_ora",
    ProgressivePerfectNegation = "progressive_perfect_negation",
    BakariOnlyTopic = "bakari_only_topic",
    BakariOnlyNotThat = "bakari_only_not_that",
    BakariOnlyGuess = "bakari_only_guess",
    BakariOnlyCondition = "bakari_only_condition",
    BakariOnlyPast = "bakari_only_past",
    BakariOnlyPlain = "bakari_only_plain",
    QuoteTailPermission = "quote_tail_permission",
    QuoteTailObligationTte = "quote_tail_obligation_tte",
    QuoteTailDaTo = "quote_tail_da_to",
    QuoteTailWonderToTopic = "quote_tail_wonder_to_topic",
    QuoteTailScan = "quote_tail_scan",
    SeemingAdverbial = "seeming_adverbial",
    QuoteExtendedKaToka = "quote_extended_ka_toka",
    QuoteExtendedTokaVolitional = "quote_extended_toka_volitional",
    QuoteExtendedToka = "quote_extended_toka",
    QuoteExtendedTokaEven = "quote_extended_toka_even",
    QuoteExtendedFocus = "quote_extended_focus",
    ItadakiPotentialNegativeQuestion = "itadaki_potential_negative_question",
    QuoteTsuuAdnominalKa = "quote_tsuu_adnominal_ka",
    QuoteTsuuWonderTteKa = "quote_tsuu_wonder_tte_ka",
    QuoteTsuuWonderKaNa = "quote_tsuu_wonder_ka_na",
    QuoteTsuuQuoteKa = "quote_tsuu_quote_ka",
    QuoteTsuuSingle = "quote_tsuu_single",
    ConnectiveBenefactiveArigatou = "connective_benefactive_arigatou",
    ConnectiveTeEmotionFollows = "connective_te_emotion_follows",
    ConnectiveTeAdjectiveNegativePotential = "connective_te_adjective_negative_potential",
    ConnectiveNaruResultTo = "connective_naru_result_to",
    ConnectiveCauseTe = "connective_cause_te",
    ConnectiveTokoroYangbo = "connective_tokoro_yangbo",
    ConnectiveMikaneru = "connective_mikaneru",
    ConnectiveIkuKuruHead = "connective_iku_kuru_head",
    ConnectiveTeStateChange = "connective_te_state_change",
    ConnectiveDamatteAdverb = "connective_damatte_adverb",
    ConnectiveTeMotionHead = "connective_te_motion_head",
    ConnectiveBaYokatta = "connective_ba_yokatta",
    ConnectivePastNdeReason = "connective_past_nde_reason",
    ConnectiveAndTeHada = "connective_and_te_hada",
    ConnectiveTailBaTo = "connective_tail_ba_to",
    ConnectiveTailTe = "connective_tail_te",
    ConnectiveTailTeMo = "connective_tail_te_mo",
    ConnectiveTailNegTomoDesu = "connective_tail_neg_tomo_desu",
    ConnectiveTailTeMoDesu = "connective_tail_te_mo_desu",
    ConnectiveTailTeKa = "connective_tail_te_ka",
    ConnectiveTailTeToka = "connective_tail_te_toka",
    ConnectiveTailTariTokaTopic = "connective_tail_tari_toka_topic",
    ConnectiveTailTariNo = "connective_tail_tari_no",
    ConnectiveTailTariGa = "connective_tail_tari_ga",
    ConnectiveTailHost = "connective_tail_host",
    FinalParticleNekoI = "final_particle_neko_i",
    ExplanationNoProhibitiveNJanai = "explanation_no_prohibitive_n_janai",
    ExplanationNoKaQuestion = "explanation_no_ka_question",
    ExplanationNoNiTteQuote = "explanation_no_ni_tte_quote",
    ExplanationNoDeWaWonder = "explanation_no_de_wa_wonder",
    ExplanationNoJaTopic = "explanation_no_ja_topic",
    ExplanationNoNounClauseParticle = "explanation_no_noun_clause_particle",
    ExplanationNoNounClauseTail = "explanation_no_noun_clause_tail",
    ExplanationNoKamoConjecture = "explanation_no_kamo_conjecture",
    ExplanationNoPastNominalRecall = "explanation_no_past_nominal_recall",
    ExplanationNoDattaTa = "explanation_no_datta_ta",
    ExplanationNoTail = "explanation_no_tail",
    ExplanationNoDattaGeoNegative = "explanation_no_datta_geo_negative",
    ExplanationNoDattaRegretRecall = "explanation_no_datta_regret_recall",
    ExplanationTeruDa = "explanation_teru_da",
    KotoExperienceCompletion = "koto_experience_completion",
    KotoExperienceProgressive = "koto_experience_progressive",
    KotoExperiencePreparative = "koto_experience_preparative",
    KotoExperienceCompletionTe = "koto_experience_completion_te",
    KotoExperienceProgressiveTe = "koto_experience_progressive_te",
    KotoExperiencePreparativeTe = "koto_experience_preparative_te",
    KotoExperienceNegation = "koto_experience_negation",
    KotoExperiencePast = "koto_experience_past",
    ConstructionNakuHaNai = "construction_naku_ha_nai",
    ConstructionNakuMoNai = "construction_naku_mo_nai",
    ReminderJanaiZuNotThat = "reminder_janai_zu_not_that",
    ReminderJanaiReminder = "reminder_janai_reminder",
    AppearanceTailCopula = "appearance_tail_copula",
    VoiceHonorificReru = "voice_honorific_reru",
    VoiceReruIuTai = "voice_reru_iu_tai",
    VoiceSayPassive = "voice_say_passive",
    VoicePassive = "voice_passive",
    VoicePassiveMarked = "voice_passive_marked",
    VoicePassiveBeforeAuxiliary = "voice_passive_before_auxiliary",
    VoicePassiveAdnominalPast = "voice_passive_adnominal_past",
    VoicePassiveBeforeNagara = "voice_passive_before_nagara",
    VoicePassiveAgentNi = "voice_passive_agent_ni",
    VoiceCausativePassiveAgent = "voice_causative_passive_agent",
    VoicePassiveByClause = "voice_passive_by_clause",
    VoicePotentialAdnominal = "voice_potential_adnominal",
    VoiceResultComplement = "voice_result_complement",
    DarouToQuote = "darou_to_quote",
    DarouQuoteWidened = "darou_quote_widened",
    TeKaraCopulaTail = "te_kara_copula_tail",
});
named_enum!(TeAuxName {
    Completive = "Completive",
});
named_enum!(AuxMoodName {
    Imperative = "Imperative",
    Volitional = "Volitional",
});
named_enum!(FinalShadeName {
    HumbleVolitional = "HumbleVolitional",
});
pub const TE_AUX_OPS: [&str; 12] = [
    "Benefactive",
    "BenefactiveHonorific",
    "Borrow",
    "Completive",
    "Preparative",
    "Attempt",
    "Directional",
    "CompoundMotion",
    "ShowOff",
    "DesiderativeBenefactive",
    "DesiderativeBenefactiveHaNaiPolite",
    "DesiderativeBenefactiveNotPolite",
];
named_enum!(InflFn {
    NegPastAdnominal = "neg_past_adnominal",
});
named_enum!(EndingFn {
    WonderTo = "wonder_to",
    Connective = "connective",
    IndirectDative = "indirect_dative",
    IndirectKurai = "indirect_kurai",
    IndirectCopula = "indirect_copula",
});
named_enum!(PhraseOp {
    Permission = "permission",
    NegateCopula = "negate_copula",
    Guess = "guess",
});
named_enum!(TokenPred {
    ZuProhibitionHead = "zu_prohibition_head",
    ZuProhibitionHeadKatakana = "zu_prohibition_head_katakana",
    PassiveAux = "passive_aux",
    EasyHardSuffix = "easy_hard_suffix",
    YoiNonIndependent = "yoi_non_independent",
    DeCopulaOrCase = "de_copula_or_case",
    DaOrDesuAux = "da_or_desu_aux",
    TokaAdverbial = "toka_adverbial",
    ToCaseSurface = "to_case_surface",
    KaAdverbialLemma = "ka_adverbial_lemma",
    Yoi = "yoi",
    TeDe = "te_de",
    Bakari = "bakari",
    IruVerbNonIndependent = "iru_verb_non_independent",
    ReceiveBenefactiveLemma = "receive_benefactive_lemma",
    NominalizerNo = "nominalizer_no",
    TakesPurposeNi = "takes_purpose_ni",
    TteOrTsuu = "tte_or_tsuu",
    DeCopula = "de_copula",
    CopulaPlain = "copula_plain",
    CopulaPlainPast = "copula_plain_past",
    CopulaPolite = "copula_polite",
    TaAuxPlainTerminal = "ta_aux_plain_terminal",
    JaContracted = "ja_contracted",
    FusedCopula = "fused_copula",
    CopulaVolitional = "copula_volitional",
    ShortDeshou = "short_deshou",
    SuruLemma = "suru_lemma",
    TteAdnominalHead = "tte_adnominal_head",
    PermissionLemma = "permission_lemma",
    PermissionOrWideLemma = "permission_or_wide_lemma",
    OsoreruLemma = "osoreru_lemma",
    DarouToWonderExcluded = "darou_to_wonder_excluded",
    DarouTteFormalNoun = "darou_tte_formal_noun",
    GiveBenefactiveAux = "give_benefactive_aux",
    ReceiveBenefactiveAux = "receive_benefactive_aux",
    FormVolitional = "form_volitional",
    FormImperative = "form_imperative",
    FormPlainTerminal = "form_plain_terminal",
    FormPlainAdnominal = "form_plain_adnominal",
    FormTerminal = "form_terminal",
    FormAdnominal = "form_adnominal",
    FormStemContinuative = "form_stem_continuative",
    VerbOrContractedOku = "verb_or_contracted_oku",
    KureruVerbNonIndependent = "kureru_verb_non_independent",
    MorauVerbNonIndependent = "morau_verb_non_independent",
    ChauOrShimau = "chau_or_shimau",
    ChauJauAux = "chau_jau_aux",
    MousuItasuLemma = "mousu_itasu_lemma",
    IndirectKa = "indirect_ka",
    NegativeNn = "negative_nn",
    ShiruWakaruLemma = "shiru_wakaru_lemma",
    NegationMorpheme = "negation_morpheme",
    NaiPlainContinuative = "nai_plain_continuative",
    PlainPredicateBefore = "plain_predicate_before",
    NaiOrNuAux = "nai_or_nu_aux",
    ZuAux = "zu_aux",
    CopulaPolitePast = "copula_polite_past",
    TaLemma = "ta_lemma",
    DesuAux = "desu_aux",
    SeemingHead = "seeming_head",
    DaAuxContinuative = "da_aux_continuative",
    DaAuxNi = "da_aux_ni",
    NaiAdjective = "nai_adjective",
    NaiTailFollow = "nai_tail_follow",
    MaiOrMasuIrrealis = "mai_or_masu_irrealis",
    AttributiveNa = "attributive_na",
    ShireruLemma = "shireru_lemma",
    WrittenAsIs = "written_as_is",
    TteOnlyQuoteVerb = "tte_only_quote_verb",
    IuVerbLemma = "iu_verb_lemma",
    TsuuRentai = "tsuu_rentai",
    DakeLemma = "dake_lemma",
    NadoLemma = "nado_lemma",
    TameNounLemma = "tame_noun_lemma",
    KudasaruImperative = "kudasaru_imperative",
    TsuuAux = "tsuu_aux",
    AdverbialKuAdjective = "adverbial_ku_adjective",
    ReasonHostVerb = "reason_host_verb",
    RequestVerb = "request_verb",
    TsukeruLemma = "tsukeru_lemma",
    CauseTe = "cause_te",
    TokoroYangbo = "tokoro_yangbo",
    ConjunctiveBa = "conjunctive_ba",
    IkuKuruVerb = "iku_kuru_verb",
    ReruAux = "reru_aux",
    ShimoIchidanConjugation = "shimo_ichidan_conjugation",
    CausativeAux = "causative_aux",
    KureOrMoraiLemma = "kure_or_morai_lemma",
    FormIrrealis = "form_irrealis",
    FormContinuative = "form_continuative",
    SurfaceStartsN = "surface_starts_n",
    OmissionVariant = "omission_variant",
    LemmaBaseAbandon = "lemma_base_abandon",
    VoiceAux = "voice_aux",
    FormConditional = "form_conditional",
    IntransitiveForRareru = "intransitive_for_rareru",
    ShimoIchidanRa = "shimo_ichidan_ra",
    NegativeAux = "negative_aux",
});
slot_fn_enum!(StemFn {
    ConsequenceGeDoe = "consequence_ge_doe",
    WithoutPotential = "without_potential",
    KureCasual = "kure_casual",
    KurePolite = "kure_polite",
    LexicalNegationMoreu = "lexical_negation_moreu",
    LexicalNegationMoreugess = "lexical_negation_moreugess",
    NegateJi = "negate_ji",
    ZuPotentialConnective = "zu_potential_connective",
    TeRequestDemand = "te_request_demand",
    Passive = "passive",
    PassiveByContent = "passive_by_content",
    Causative = "causative",
    CausativeLexical = "causative_lexical",
    CausativePassiveLexical = "causative_passive_lexical",
    CompelledBecome = "compelled_become",
    ProgressiveCarried {
        passive_open: BoolSlot,
        potential_dropped: BoolSlot,
        potential_base: StemRef,
        consequence_state: BoolSlot,
        sahen_ready: BoolSlot,
        surface_past: BoolSlot,
        ta_follows: BoolSlot,
        stative_ready: BoolSlot,
        keeps: BoolSlot,
        completive_past: BoolSlot,
        collocation_ready: BoolSlot,
        naru_ready: BoolSlot,
        result_ready: BoolSlot,
        colloquial: BoolSlot,
        contained: BoolSlot,
        plain_present: BoolSlot,
        imperative_homograph: BoolSlot,
    } = "progressive_carried",
    EasyHard = "easy_hard",
});
named_enum!(Focus { Topic = "Topic", Also = "Also", EvenRado = "EvenRado", EvenJocha = "EvenJocha", Subject = "Subject", Until = "Until" });
named_enum!(JiParticle { Topic = "Topic", Also = "Also" });
named_enum!(SemanticClass {
    IntentionFollow = "intention_follow",
    ThinkFollow = "think_follow",
    ThinkFollowFeel = "think_follow_feel",
});
named_enum!(Flag {
    HeadIsPotentialLike = "head_is_potential_like",
    CompletedPending = "completed_pending",
    PhraseStem = "phrase_stem",
    Polite = "polite",
    NextIsFinal = "next.is_final",
    NextIsComma = "next.is_comma",
    NextIsQuestionPunct = "next.is_question_punct",
    NextHeadIsNominal = "next.head_is_nominal",
    NextLicensesTteQuote = "next.licenses_tte_quote",
    NextEllipsisOnly = "next.ellipsis_only",
    ClosesOrComma = "closes_or_comma",
    InvocationInLine = "invocation_in_line",
    AllowBareCopula = "allow_bare_copula",
    StemOuterIsGyeot = "stem_outer_is_gyeot",
    NextIsPredicate = "next.is_predicate",
    ConstructionIsPermissionDe = "construction.is_permission_de",
    StemOuterIsBenefactiveHonorific = "stem.outer_is_benefactive_honorific",
    StemOuterIsCausativeMarker = "stem.outer_is_causative_marker",
    StemOuterIsHonorific = "stem.outer_is_honorific",
    PrevNominalGaInanimate = "prev.nominal_ga_inanimate",
    StemOuterIsResultative = "stem.outer_is_resultative",
    PrevHasNominalGa = "prev.has_nominal_ga",
    PrevNominalTo = "prev.nominal_to",
    PrevNominalMo = "prev.nominal_mo",
    PrevEndsKotoNi = "prev.ends_koto_ni",
    PrevPotentialTari = "prev.potential_tari",
    NextWhClauseBefore = "next.wh_clause_before",
    ClosesCommaOrBracket = "closes_comma_or_bracket",
    NextLaterPredicateIsMoveVerb = "next.later_predicate_is_move_verb",
    NextAttemptBreaksAhead = "next.attempt_breaks_ahead",
    NextTeWaRepeats = "next.te_wa_repeats",
    NextDestinationEndsClause = "next.destination_ends_clause",
    NextNextIsNominal = "next.next_next_is_nominal",
    NextConcessiveCue = "next.concessive_cue",
    PrevEndsVolitionalGa = "prev.ends_volitional_ga",
    NextIsNominal = "next.is_nominal",
    NextIsAdverbial = "next.is_adverbial",
    StativeNegationHost = "stative_negation_host",
    NextIsYokatta = "next.is_yokatta",
    NextNominalMo = "next.nominal_mo",
    NextVolitionalMain = "next.volitional_main",
    NextIsZuCopula = "next.is_zu_copula",
    PrevNominalDe = "prev.previous_nominal_de",
    StemLexicalNegationMoreu = "stem.lexical_negation_moreu",
    FollowsAuxRenyou = "follows_aux_renyou",
    StemOuterIsPermission = "stem.outer_is_permission",
    ClosesCommaOrTerminalPunct = "closes_comma_or_terminal_punct",
    NiNaruRisk = "ni_naru_risk",
    NextRepeatsContentLast = "next.repeats_content_last",
    NextDeniesRepeatedPotential = "next.denies_repeated_potential",
    ContentRepeatedPotential = "content.repeated_potential",
    HeadConjugates = "head.conjugates",
    HeadFormEndsClause = "head.form_ends_clause",
    AtNominalHeadSite = "at_nominal_head_site",
    KiGaSuruBefore = "ki_ga_suru_before",
    ReSuExplanationFollows = "re_su_explanation_follows",
    HasGodanPotentialBase = "has_godan_potential_base",
    PlainAdjectivalHost = "plain_adjectival_host",
    WonderToContext = "wonder_to_context",
    WonderToContextThought = "wonder_to_context_thought",
    WonderToAfterAdverb = "wonder_to_after_adverb",
    FollowsProgressiveTerminal = "follows_progressive_terminal",
    NextIsQuoteSubject = "next.is_quote_subject",
    StemBenefactiveBody = "stem.benefactive_body",
    NextWhyClauseBefore = "next.why_clause_before",
    NextWhDefiniteBefore = "next.wh_definite_before",
    NextIsBracketBoundary = "next.is_bracket_boundary",
    NextOpensAside = "next.opens_aside",
    AfterTokenPlainNominal = "after_token_plain_nominal",
    HeadIsPredicateAdnominal = "head_is_predicate_adnominal",
    NextIsEvaluativeNominal = "next.is_evaluative_nominal",
    ConnectiveNiMoHodo = "connective.ni_mo_hodo",
    NextIsAdverbialNi = "next.is_adverbial_ni",
    NextIsVocative = "next.is_vocative",
    TopicNoBeforePredicate = "topic_no_before_predicate",
    NextQuoteAfterComma = "next.quote_after_comma",
    NextNextKindNotSymbol = "next.next_next_not_symbol",
    NextDarouQuoteVerb = "next.darou_quote_verb",
    NextQuoteThoughtGoverns = "next.quote_thought_governs",
    NextTteClauseFollows = "next.tte_clause_follows",
    NextWhBefore = "next.wh_before",
    NextWhScopeBefore = "next.wh_scope_before",
    NextDegreeScopeBefore = "next.degree_scope_before",
    NextHypotheticalBefore = "next.hypothetical_before",
    NextGrantedBefore = "next.granted_before",
    NextDarouGuess = "next.darou_guess",
    NextDarouAssessment = "next.darou_assessment",
    TailPerfectNegation = "tail_perfect_negation",
    AfterTokenIsParticle = "after_token_is_particle",
    DarouKeepsConfirm = "darou_keeps_confirm",
    DarouReminderHead = "darou_reminder_head",
    PlainGuessFinal = "plain_guess_final",
    LiteraryGuess = "literary_guess",
    NextAsksAfterPause = "next.asks_after_pause",
    NextContentFirstClosingQuote = "next.content_first_closing_quote",
    ScopeLiteraryLine = "scope.literary_line",
    ScopeFirstPersonGaBefore = "scope.first_person_ga_before",
    ScopeFirstPersonGaInClause = "scope.first_person_ga_in_clause",
    ScopeOtherKnower = "scope.other_knower",
    KaraAnnounces = "kara.announces",
    KaraExplains = "kara.explains",
    NextHabitualBefore = "next.habitual_before",
    HeadVolitionalAct = "head.volitional_act",
    TeAuxClosesWithParticles = "te_aux.closes_with_particles",
    TeAuxRestIsNa = "te_aux.rest_is_na",
    TeAuxMorauVolitional = "te_aux.morau_volitional",
    TeAuxChaVolitional = "te_aux.cha_volitional",
    TeAuxNewStemBenefactive = "te_aux.new_stem_benefactive",
    ClosesOrBracket = "closes_or_bracket",
    ProgressiveOroVolitional = "progressive.oro_volitional",
    ProgressiveVolitionalVerb = "progressive.volitional_verb",
    ProgressiveModelResultative = "progressive.model_resultative",
    ProgressiveHasSpeechHead = "progressive.has_speech_head",
    ProgressiveSahenPotential = "progressive.sahen_potential",
    ProgressivePassiveResultativeA = "progressive.passive_resultative_a",
    ProgressivePassiveResultativeText = "progressive.passive_resultative_text",
    ProgressiveStativeHead = "progressive.stative_head",
    ProgressiveDrop = "progressive.drop",
    ProgressivePresent = "progressive.present",
    ProgressivePresentByHead = "progressive.present_by_head",
    ProgressivePresentMarked = "progressive.present_marked",
    ProgressiveDominantKey = "progressive.dominant_key",
    ProgressivePastCompleted = "progressive.past_completed",
    StemResultativeCollocation = "stem.resultative_collocation",
    StemHeadTakesOnlyObjectSenses = "stem.head_takes_only_object_senses",
    ProgressiveNaruResultState = "progressive.naru_result_state",
    ProgressiveNaruPlainStem = "progressive.naru_plain_stem",
    StemOuterIsBecome = "stem.outer_is_become",
    StemOuterIsPassive = "stem.outer_is_passive",
    ArgumentObjectToSubject = "argument.object_to_subject",
    StemKoreanDescriptive = "stem.korean_descriptive",
    StemBenefactiveLexicalOnly = "stem.benefactive_lexical_only",
    IndirectKamoEmbedded = "indirect.kamo_embedded",
    IndirectCopulaText = "indirect.copula_text",
    IndirectFociTail = "indirect.foci_tail",
    IndirectPairTail = "indirect.pair_tail",
    IndirectFociIsAlso = "indirect.foci_is_also",
    IndirectNextUncertain = "indirect.next_uncertain",
    NextIsShireru = "next.is_shireru",
    PreviousGaIsWake = "previous_ga_is_wake",
    PrevHouOrComma = "prev.hou_or_comma",
    ZuPotentialConnective = "zu_potential_connective",
    ClosedPredicateBefore = "closed_predicate_before",
    AfterSou = "after_sou",
    PastTaRentaiNext = "past_ta_rentai_next",
    PrevNegativePolarBefore = "prev.negative_polar_before",
    PrevDurationBefore = "prev.duration_before",
    HeadCopulaDeclined = "head_copula_declined",
    AllowHearsayCopula = "allow_hearsay_copula",
    KamoAtNext = "kamo_at_next",
    NominalizerNounHeadListed = "nominalizer.noun_head_listed",
    NominalizerTailClaimsRest = "nominalizer.chain_tail_claims_rest",
    NominalizerRestEndsQuote = "nominalizer.rest_ends_quote",
    HeadJaTailShape = "head_ja_tail.shape",
    HeadJaTailNegativeFollows = "head_ja_tail.negative_follows",
    HeadJaTailEndsNakatta = "head_ja_tail.ends_nakatta",
    HeadJaTailNaiNaruNegated = "head_ja_tail.nai_naru_negated",
    HeadJaTailDakeKaQuestion = "head_ja_tail.dake_ka_question",
    AdjectivalNounHead = "adjectival_noun_head",
    PlainHost = "plain_host",
    DakeNextIsBenefit = "dake_next_is_benefit",
    TameHostReadsPurpose = "tame_host_reads_purpose",
    NextSayKa = "next.say_ka",
    ContentHasKonran = "content.has_konran",
    PrevKiWo = "prev.ki_wo",
    PrevKiNi = "prev.ki_ni",
    NextNextIsPredicate = "next.next_next_is_predicate",
    ConnectiveIsAnd = "connective.is_and",
    ConnectiveIsCondition = "connective.is_condition",
    ConnectiveIsSequenceOrAnd = "connective.is_sequence_or_and",
    ConnectiveConsumedOne = "connective.consumed_one",
    ConnectiveReadsSourceTense = "connective.reads_source_tense",
    ConnectiveArigatouNext = "connective.arigatou_next",
    ConnectiveEmotionFollows = "connective.emotion_follows",
    ConnectiveAdjectiveBeforeNegativePotential = "connective.adjective_before_negative_potential",
    ConnectiveNaruResultState = "connective.naru_result_state",
    ConnectiveTeStateChangeFollow = "connective.te_state_change_follow",
    ConnectiveNextHasKind = "connective.next_has_kind",
    ConnectiveHeadIsPredicate = "connective.head_is_predicate",
    ConnectiveCauseBySubject = "connective.cause_by_subject",
    ConnectiveCauseByHead = "connective.cause_by_head",
    ConnectiveResultHead = "connective.result_head",
    ConnectiveNdeSurface = "connective.nde_surface",
    ConnectiveHadaContext = "connective.hada_context",
    ConnectiveFound = "connective.found",
    ConnectiveTailRemains = "connective.tail_remains",
    TeAuxNewStemOuterBenefactive = "te_aux.new_stem_outer_benefactive",
    ScopeAgentNiBefore = "scope.agent_ni_before",
    ScopeCompoundAgentBefore = "scope.compound_agent_before",
    NextIsExclaimPunct = "next.is_exclaim_punct",
    NextReactionAfterEllipsis = "next.reaction_after_ellipsis",
    SiteEnumerativeComma = "site.enumerative_comma",
    SiteBeforeSymbol = "site.before_symbol",
    SiteRunon = "site.runon",
    SiteBeforeQuoteVerb = "site.before_quote_verb",
    AdnominalHeadDake = "adnominal.head_dake",
    AdnominalHeadHazu = "adnominal.head_hazu",
    AdnominalHeadPresumptive = "adnominal.head_presumptive",
    AdnominalHeadTime = "adnominal.head_time",
    AdnominalHeadSince = "adnominal.head_since",
    AdnominalHeadProspective = "adnominal.head_prospective",
    AdnominalWakeNaiProspective = "adnominal.wake_nai_prospective",
    StativeAdnominalHost = "stative_adnominal_host",
    PastIsResponse = "past.is_response",
    KikareruActiveAsk = "kikareru.active_ask",
    KikareruHonorific = "kikareru.honorific",
    BeforeDemonstrative = "before.demonstrative",
    BeforeObject = "before.object",
    BeforeIterativeOrGradual = "before.iterative_or_gradual",
    BeforeHabitual = "before.habitual",
    BeforeHabitualInCommaClause = "before.habitual_in_comma_clause",
    BeforeCompletedInClause = "before.completed_in_clause",
    BeforeCountedExperienceInClause = "before.counted_experience_in_clause",
    BeforeThirdPerson = "before.third_person",
    PrevEndsNi = "prev.ends_ni",
    ClauseNamesPlace = "prev.clause_names_place",
    PrevEndsZuParallel = "prev.ends_zu_parallel",
    PrevEndsTe = "prev.ends_te",
    PrevEndsYouNi = "prev.ends_you_ni",
    ProgressivePast = "progressive.past",
    ProgressiveContentPast = "progressive.content_past",
    ProgressiveResultState = "progressive.result_state",
    ProgressiveAspectCurated = "progressive.aspect_curated",
    PrevIsQuoteForm = "prev_is_quote_form",
    YouNiDirective = "you_ni_directive",
    NextIsKotoDe = "next.is_koto_de",
    NextIsFinalOrSymbol = "next.is_final_or_symbol",
    NextClauseContinues = "next.clause_continues",
    StemInnerIsHonorific = "stem.inner_is_honorific",
    FinalParticleRhetoricalVerbEnd = "final_particle.rhetorical_verb_end",
    NextFunctionHasNegation = "next.function_has_negation",
    NextIsSuruBunsetsu = "next.is_suru_bunsetsu",
    NextIsDeMoNegative = "next.is_de_mo_negative",
    NounClauseRenyouVerbBefore = "noun_clause.renyou_verb_before",
    BakariFollowsClauseEnd = "bakari.follows_clause_end",
    HeadCformEndsClause = "head_cform_ends_clause",
    NextPunctRunHasQuestion = "next.punct_run_has_question",
    NextPunctRunHasEmphasis = "next.punct_run_has_emphasis",
    ClosesCommaOrSymbol = "closes_comma_or_symbol",
    PrevMoClosed = "prev.previous_mo_closed",
    PairNextMoClosed = "pair.next_mo_closed",
    PairMoPairNear = "pair.mo_pair_near",
    PrevNoCaseArgumentBefore = "prev.no_case_argument_before",
    HonorificReruReading = "honorific_reru_reading",
    SayPassive = "say_passive",
    CausativePassiveAgent = "causative_passive_agent",
    CausativePassiveAble = "causative_passive_able",
    RareruObjectPotential = "rareru_object_potential",
    RareruObjectWithinAbility = "rareru_object_within_ability",
    RareruNegatedPotential = "rareru_negated_potential",
    RareruObjectWithoutReceiveReading = "rareru_object_without_receive_reading",
    RareruLiteraryPassive = "rareru_literary_passive",
    RareruPassiveByClause = "rareru_passive_by_clause",
    RareruPassiveByVerb = "rareru_passive_by_verb",
    RareruMarkedOther = "rareru_marked_other",
    CollocationCausative = "collocation.causative",
    CollocationCausativePassive = "collocation.causative_passive",
});
named_enum!(RuleConst {
    Progressive = "RULE_PROGRESSIVE",
    Desiderative = "RULE_DESIDERATIVE",
    Negative = "RULE_NEGATIVE",
    LexicalNegation = "RULE_LEXICAL_NEGATION",
});
named_enum!(Cmp {
    Eq = "==",
    Ne = "!=",
    Lt = "<",
    Le = "<=",
    Gt = ">",
    Ge = ">=",
});

pub const JOIN_NAMES: [&str; 5] = ["A", "Go", "Eu", "Text", "AdnominalNonPast"];

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct ChainGroup<'a> {
    pub id: &'a str,
    pub function: &'a str,
    pub body: Body<'a>,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct Body<'a> {
    pub pre: &'a [Stmt<'a>],
    pub rest: Rest<'a>,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum Rest<'a> {
    Direct(Outcome<'a>),
    Cases(&'a [Arm<'a>]),
    Stages(&'a [Stage<'a>]),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum Stmt<'a> {
    Bind(Pattern),
    When(Bool<'a>),
    Let(Let<'a>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct Pattern {
    pub from: usize,
    pub items: usize,
    pub rest: bool,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct Arm<'a> {
    pub pattern: Pattern,
    pub guards: &'a [Bool<'a>],
    pub lets: &'a [Let<'a>],
    pub result: Outcome<'a>,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct Stage<'a> {
    pub name: &'a str,
    pub pattern: Pattern,
    pub steps: &'a [Stmt<'a>],
    pub result: Outcome<'a>,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum Outcome<'a> {
    Done(Done<'a>),
    Apply(Apply<'a>),
    Fail,
    NoMatch,
    Pass,
    Extern(ExternFn),
    Try(StageFn),
    Frame(FrameSlot),
    If(&'a Branch<'a>),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct Branch<'a> {
    pub cond: Bool<'a>,
    pub then: Region<'a>,
    pub otherwise: Region<'a>,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct Region<'a> {
    pub lets: &'a [Let<'a>],
    pub result: Outcome<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum FactSide {
    Prev,
    Next,
}

impl FactSide {
    pub fn prefix(self) -> &'static str {
        match self {
            FactSide::Prev => "prev.fact.",
            FactSide::Next => "next.fact.",
        }
    }
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum Bool<'a> {
    Or(&'a [Bool<'a>]),
    And(&'a [Bool<'a>]),
    Not(&'a Bool<'a>),
    Flag(Flag),
    ContextFact(FactSide, FactId),
    Polarity(Polarity),
    Tense(Tense),
    SourceTense(Tense),
    ReadingTense(Tense),
    StemKind(StemRef, PredKind),
    Last(Tag),
    StemAux(Aux),
    StemText(StemRef, &'a str),
    StemSourceLemma(&'a str),
    HeadForm(FormSet),
    ConstructionAt(ConstructionOp),
    ConstructionEndingAt(ConstructionOp),
    KotoAt(KotoKind, usize),
    KotoKindAt(KotoKind, usize),
    LemmaIs(Subject, &'a [&'a str]),
    Compare(Compare<'a>),
    Length(Length),
    Local(usize),
    Token(TokenTest<'a>),
    TokenIs(Subject, TokenPred),
    NextVerbClass(SemanticClass),
    ModalSpanFound(ModalQuery),
    SpanPolite(usize),
    AuxOp(&'a [&'a str]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct ModalQuery {
    pub kind: ModalKind,
    pub slice: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Hook {
    DemandBase { window: usize },
    ModalSpan(ModalQuery),
    Inflection(InflFn),
    TeAux,
    TeAuxStem,
    Progressive,
    IndirectHead,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct Compare<'a> {
    pub left: &'a [Term],
    pub cmp: Cmp,
    pub right: &'a [Term],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Term {
    Cursor,
    FunctionStart,
    FunctionLength,
    Int(usize),
    CompoundStart(usize),
    SpanLen(usize),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct Length {
    pub of: Measured,
    pub cmp: Cmp,
    pub n: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Measured {
    Content,
    Slice(usize),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct TokenTest<'a> {
    pub on: Subject,
    pub cond: CondIR<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Subject {
    ContentLast,
    ContentSecondLast,
    HeadSingle,
    PrevContentLast,
    PrevNominalGaContentLast,
    NextContentFirst,
    NextContentLast,
    NextFunctionFirst,
    PrevOrContentLast,
    AspectHost,
    At(usize),
    All(usize),
    Any(usize),
    Before(usize),
    After(usize),
    AtSpanEnd { slot: usize, back: usize },
    AfterSpan { slot: usize, ahead: usize },
    NextNextContentFirst,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum Let<'a> {
    Stem(StemOp<'a>),
    Bool(Bool<'a>),
    CompoundTail,
    Hook(Hook),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, crate::wire::Wire)]
pub enum StemRef {
    #[default]
    Current,
    Local(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct BoolSlot(pub usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct SpanSlot(pub usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldSlot {
    Bool(BoolSlot),
    Span(SpanSlot),
    Stem(StemRef),
}

impl From<BoolSlot> for FieldSlot {
    fn from(slot: BoolSlot) -> Self {
        Self::Bool(slot)
    }
}

impl From<SpanSlot> for FieldSlot {
    fn from(slot: SpanSlot) -> Self {
        Self::Span(slot)
    }
}

impl From<StemRef> for FieldSlot {
    fn from(stem: StemRef) -> Self {
        Self::Stem(stem)
    }
}

pub trait LetScope {
    fn bool_slot(&self, name: &str) -> Option<BoolSlot>;
    fn span_slot(&self, name: &str) -> Option<SpanSlot>;
    fn stem_ref(&self, name: &str) -> Option<StemRef>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LetMissing {
    pub field: &'static str,
    pub kind: &'static str,
}

pub trait LetField: Sized {
    const KIND: &'static str;

    fn resolve<S: LetScope + ?Sized>(scope: &S, name: &str) -> Option<Self>;
}

impl LetField for BoolSlot {
    const KIND: &'static str = "Bool";

    fn resolve<S: LetScope + ?Sized>(scope: &S, name: &str) -> Option<Self> {
        scope.bool_slot(name)
    }
}

impl LetField for SpanSlot {
    const KIND: &'static str = "Span";

    fn resolve<S: LetScope + ?Sized>(scope: &S, name: &str) -> Option<Self> {
        scope.span_slot(name)
    }
}

impl LetField for StemRef {
    const KIND: &'static str = "Stem";

    fn resolve<S: LetScope + ?Sized>(scope: &S, name: &str) -> Option<Self> {
        scope.stem_ref(name)
    }
}

pub fn let_field<T: LetField, S: LetScope + ?Sized>(
    scope: &S,
    field: &'static str,
) -> Result<T, LetMissing> {
    T::resolve(scope, field).ok_or(LetMissing { field, kind: T::KIND })
}

pub trait SlotFn: Copy {
    fn ident(self) -> &'static str;
    fn fields(self) -> Vec<(&'static str, FieldSlot)>;
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum StemOp<'a> {
    Negate(StemRef),
    Baked,
    Potential(StemRef),
    Past(StemRef),
    Same(StemRef),
    Prefix { base: StemRef, text: &'a str },
    Call(StemFn, StemRef),
    Select { when: Bool<'a>, then: &'a StemOp<'a>, otherwise: &'a StemOp<'a> },
    Literal { text: &'a str, kind: PredKind, regular: bool },
    Layer {
        base: StemRef,
        regular: bool,
        layer: LayerSpec<'a>,
        closed: bool,
        inherit: bool,
        lexical_negated: bool,
        asks: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Join {
    A,
    Go,
    Eu,
    Text,
    Quote(usize),
    Adnominal(usize),
    AdnominalNonPast,
}

macro_rules! tail_families {
    ($($variant:ident = $table:literal => $marker:ident),+ $(,)?) => {
        named_enum!(TailFamily.table_id { $($variant = $table),+ });
        named_enum!(@accessor TailFamily name { $($variant => stringify!($variant)),+ });
        named_enum!(@accessor TailFamily marker { $($variant => stringify!($marker)),+ });

        pub trait Family {
            const FAMILY: TailFamily;
        }

        $(
            #[derive(Clone, Copy, Debug, Eq, PartialEq)]
            pub struct $marker;

            impl Family for $marker {
                const FAMILY: TailFamily = TailFamily::$variant;
            }
        )+
    };
}

tail_families! {
    Ability = "ability_tail" => AbilityTail,
    Conjecture = "conjecture_tail" => ConjectureTail,
    Desire = "desire_tail" => DesireTail,
    Necessity = "necessity_tail" => NecessityTail,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FamilyRow<F: Family> {
    row: usize,
    family: PhantomData<fn() -> F>,
}

impl<'a, F: Family> Wire<'a> for FamilyRow<F> {
    fn put(&self, out: &mut WireWriter<'_>) {
        self.row.put(out);
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        FamilyRow::new(usize::take(input))
    }
}

impl<F: Family> FamilyRow<F> {
    pub const fn new(row: usize) -> FamilyRow<F> {
        FamilyRow { row, family: PhantomData }
    }

    pub const fn index(self) -> usize {
        self.row
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum LayerSpec<'a> {
    Permission,
    Appearance { join: Join },
    AppearanceLooks { join: Join },
    Necessity { row: FamilyRow<NecessityTail>, form: NecessityForm },
    Ability { row: FamilyRow<AbilityTail> },
    Conjecture { row: FamilyRow<ConjectureTail> },
    Phrase { join: Join, text: &'a str, kind: PredKind },
    PhraseSameKind { join: Join, text: &'a str },
    KotoExistence { join: Join, text: &'a str, kind: PredKind },
    ExistencePhrase { join: Join, text: &'a str },
    Guess { join: Join, kind: PredKind },
    PhraseAs { op: PhraseOp, join: Join, text: &'a str, kind: PredKind },
    Progressive,
    Desire { row: FamilyRow<DesireTail> },
    Become { join: Join, text: &'a str, kind: PredKind },
    NegateCopula { join: Join, text: &'a str, kind: PredKind },
    Honorific { join: Join, text: &'a str },
    TeAux { kind: TeAuxName },
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct Done<'a> {
    pub stem: StemRef,
    pub ending: DoneEnding<'a>,
    pub notes: &'a [NoteSpec<'a>],
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum DoneEnding<'a> {
    Fresh { ending: Ending<'a>, rule: &'a str, plain: bool, withs: &'a [With] },
    Ready(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Ending<'a> {
    Frame(FrameName),
    Relation(Rel),
    RelationFinal(Rel),
    Quotative(QuoteMood),
    QuoteAdnominal(QuoteMood),
    Call(EndingFn),
    JiParticle(JiParticle),
    RelationFocus(Rel, Focus),
    EmbeddedQuestion(usize),
    EmbeddedQuestionProspective { also: bool },
    PurposeRa(&'a str),
    NounClause(Focus),
    FixedWord(&'a str),
    Attach(&'a str),
    FinalizedIfNextFinal(&'a Ending<'a>),
    AuxMood(AuxMoodName, &'a Ending<'a>),
    FinalShade(FinalShadeName, &'a Ending<'a>),
    EmbeddedQuestionTail(usize),
    ReasonQuote(bool),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum With {
    Polite,
    NotPolite,
    NegativeUnlessLexical,
    StativeAdnominalTense,
    PoliteLocal(usize),
    Polarity(Polarity),
    Tense(Tense),
    CurrentTense,
    SourceTense,
    PastLocal(usize),
    PastFolded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct NoteSpec<'a> {
    pub start: Place,
    pub end: Place,
    pub label: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Place {
    At(usize),
    Cursor,
    CursorPlus(usize),
    FunctionLength,
    CursorPlusSpan(usize),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct Apply<'a> {
    pub consumed: Count,
    pub edits: &'a [EditOp<'a>],
    pub label: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Count {
    Fixed(usize),
    SpanLen(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum RuleId<'a> {
    Text(&'a str),
    Const(RuleConst),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum EditOp<'a> {
    Stem(StemRef),
    Polarity(Polarity),
    Tense(Tense),
    CompletedAspect,
    Polite(bool),
    AllowHearsayCopula(bool),
    AllowBareCopula(bool),
    HeadIsPotentialLike(bool),
    Rule(RuleId<'a>, Tag),
    Other(&'a str),
}

pub mod fixed {
    pub use super::*;

    pub type ChainGroup = super::ChainGroup<'static>;
    pub type Body = super::Body<'static>;
    pub type Rest = super::Rest<'static>;
    pub type Stmt = super::Stmt<'static>;
    pub type Arm = super::Arm<'static>;
    pub type Stage = super::Stage<'static>;
    pub type Outcome = super::Outcome<'static>;
    pub type Branch = super::Branch<'static>;
    pub type Region = super::Region<'static>;
    pub type Bool = super::Bool<'static>;
    pub type Compare = super::Compare<'static>;
    pub type TokenTest = super::TokenTest<'static>;
    pub type Let = super::Let<'static>;
    pub type StemOp = super::StemOp<'static>;
    pub type LayerSpec = super::LayerSpec<'static>;
    pub type Done = super::Done<'static>;
    pub type DoneEnding = super::DoneEnding<'static>;
    pub type Ending = super::Ending<'static>;
    pub type NoteSpec = super::NoteSpec<'static>;
    pub type Apply = super::Apply<'static>;
    pub type RuleId = super::RuleId<'static>;
    pub type EditOp = super::EditOp<'static>;
}
