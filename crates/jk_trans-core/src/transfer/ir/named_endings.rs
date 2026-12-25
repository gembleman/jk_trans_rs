use super::*;

macro_rules! named_endings {
    (impl $kind:ident, $list:ident;
     $($(#[$doc:meta])* $name:ident = $ops:tt $(+ $role:expr)?, $typed:expr;)*) => {
        impl FrameEnding {
            $( $(#[$doc])* pub const $name: FrameEnding = $kind!($ops $(+ $role)?, $typed); )*
            pub const $list: &[FrameEnding] = &[$(Self::$name),*];
        }
    };
    ($kind:ident, $list:ident;
     $($(#[$doc:meta])* $name:ident = $ops:tt $(+ $role:expr)?, $typed:expr;)*) => {
        $( $(#[$doc])* pub const $name: FrameEnding = $kind!($ops $(+ $role)?, $typed); )*
        pub const $list: &[FrameEnding] = &[$($name),*];
    };
}

const NO_OPS: &[Frame] = &[];

const WONDER_OPS: &[Frame] = &[F::Modal(M::Wonder)];
const WONDER_GEOT_OPS: &[Frame] = &[tensed(), geot(), F::Copula, F::Modal(M::Wonder)];
const WONDER_GEOL_OPS: &[Frame] = &[tensed(), F::Head("걸"), F::Copula, F::Modal(M::Wonder)];
const WONDER_GEON_OPS: &[Frame] = &[tensed(), F::Head("건"), F::Copula, F::Modal(M::Wonder)];
const WONDER_COPULA_OPS: &[Frame] = &[F::Copula, F::Modal(M::Wonder)];
const WONDER_TARA_OPS: &[Frame] = &[rel(R::Condition), F::Modal(M::Wonder)];
const WONDER_CAUSE_OPS: &[Frame] = &[rel(R::Sequence), F::Copula, F::Modal(M::Wonder)];
const WONDER_CAUSE_WHY_OPS: &[Frame] = &[gi(), F::Head("때문"), F::Copula, F::Modal(M::Wonder)];

const GUESS_OPS: &[Frame] = &[F::Modal(M::Guess)];
const GUESS_GEOT_OPS: &[Frame] = &[tensed(), geot(), F::Copula, F::Modal(M::Guess)];
const GUESS_COPULA_OPS: &[Frame] = &[F::Copula, F::Modal(M::Guess)];
const GUESS_BAKARI_OPS: &[Frame] = &[gi(), foc(P::Only), F::Modal(M::Guess)];
const GUESS_ONLY_OPS: &[Frame] = &[prosp(), F::Head("뿐"), F::Copula, F::Modal(M::Guess)];
const GUESS_CAUSE_OPS: &[Frame] = &[gi(), F::Head("때문"), F::Copula, F::Modal(M::Guess)];
const GUESS_NEGATE_OPS: &[Frame] = &[F::Negate, F::Modal(M::Guess)];
const SURPRISE_OPS: &[Frame] = &[F::Modal(M::Surprise)];
const SURPRISE_ALTERNATIVE_OPS: &[Frame] = &[rel(R::Alternative), F::Modal(M::Surprise)];
const SURPRISE_ONLY_OPS: &[Frame] = &[prosp(), F::Head("뿐"), F::Copula, F::Modal(M::Surprise)];
const REMINDER_OPS: &[Frame] = &[F::Modal(M::Reminder)];
const REMINDER_BAKARI_OPS: &[Frame] = &[bakari(), F::Modal(M::Reminder)];
const RECALL_OPS: &[Frame] = &[F::Modal(M::Recall)];
const HEARSAY_OPS: &[Frame] = &[F::Modal(M::Hearsay)];
const OBLIGATION_REMINDER_OPS: &[Frame] = &[F::Modal(M::ObligationReminder)];
const RESOLVE_OPS: &[Frame] = &[F::Modal(M::Resolve)];
const PRESUMED_OPS: &[Frame] = &[F::Modal(M::Presumed)];

named_endings! { link, CONNECTIVE_NAMED;
    GO_PURPOSE = NO_OPS + Role::Relation(R::Purpose), Typed::NONE;
    INFINITIVE = NO_OPS + Role::Relation(R::Sequence), Typed { renyou_stop: true, ..Typed::NONE };
    AND_FORMAL = NO_OPS + Role::Relation(R::And), Typed { literary: true, ..Typed::NONE };
    AND_TE = NO_OPS + Role::Relation(R::And), Typed { te_form: true, ..Typed::NONE };
    EVEN_VOLITIONAL = NO_OPS + Role::Relation(R::Even), Typed { volitional: true, ..Typed::NONE };
    ALTERNATIVE_TENSED = NO_OPS + Role::Relation(R::Alternative), FOLD_TENSE;
    CONCESSIVE_QUOTE = [rel(R::Concessive), quote()], Typed::NONE;
    GUESS_CONCESSIVE = GUESS_OPS + Role::Relation(R::Concessive), Typed::NONE;
    GUESS_REASON = GUESS_OPS + Role::Relation(R::Reason), Typed::NONE;
    GUESS_AND = GUESS_OPS + Role::Relation(R::And), Typed::NONE;
    GUESS_HAGO = GUESS_OPS + Role::Quote(QuoteMood::Declarative),
        Typed { split_next: Some(SplitNext::QuoteVerb), ..Typed::NONE };
    GUESS_EITHER = GUESS_OPS + Role::Relation(R::Either), Typed::NONE;
    GUESS_CONTRAST = GUESS_OPS + Role::Relation(R::Background),
        Typed { fold_tense: true, ..Typed::NONE };
    GUESS_QUOTE = GUESS_OPS + Role::Quote(QuoteMood::Declarative), Typed::NONE;
    GUESS_QUOTE_ALSO = GUESS_OPS + Role::QuoteFocus(P::Also), Typed::NONE;
    GUESS_QUOTE_TOPIC = GUESS_OPS + Role::QuoteFocus(P::Topic), Typed::NONE;
    REMINDER_QUOTE = REMINDER_OPS + Role::Quote(QuoteMood::Declarative), Typed::NONE;
    NOUN_IN_ALSO = [tensed(), geot(), foc(P::Dative), foc(P::Also)], Typed::NONE;
    DESPITE_NOUN = [F::Nominal(NomKind::Eum), foc(P::Dative), foc(P::Also)], Typed::NONE;
    MEANS_NOUN = [F::Nominal(NomKind::Eum), foc(P::Means), fixed("써")], Typed::NONE;
    MEANS_NOUN_ADNOMINAL = [F::Nominal(NomKind::Eum), foc(P::Means), word("인한")], Typed::NONE;
    RENYOU_GENITIVE = [F::Nominal(NomKind::Eum), foc(P::Genitive)], Typed::NONE;
    TE_WA_IKAGA = [tensed(), F::Head("게")],
        Typed { split_next: Some(SplitNext::Ikaga), ..Typed::NONE };
    INTENTION_ALSO = [rel(R::Intention), rel(R::Even)], Typed::NONE;
    INTENTION_UNTIL_TOPIC = [rel(R::Intention), foc(P::Until), foc(P::Topic)], Typed::NONE;
    INTENTION_ONLY_IF = [rel(R::Intention), fixed("야")], Typed::NONE;
    GO_MALGO = [fixed("고말고")], Typed::NONE;
    INNATE = [F::Fixed { text: "타고난", mode: FixedMode::Replace }], Typed::NONE;
    ALTERNATIVE_ALSO = [F::Nominal(NomKind::Gi), foc(P::Also)], Typed::NONE;
    EITHER_DO = [rel(R::Either), fixed("지")], Typed::NONE;
    DOKOROKA = [F::Nominal(NomKind::Gi), foc(P::Topic), fixed("커녕")], Typed::NONE;
    ALTERNATIVE_TOKA = [rel(R::Alternative), tensed(), geot()], Typed::NONE;
    ALTERNATIVE_TOPIC = [rel(R::Alternative), tensed(), geot(), foc(P::Topic)], Typed::NONE;
    ALTERNATIVE_NANTE = [rel(R::Alternative), fixed("같은 건")], Typed::NONE;
    ALTERNATIVE_NANTE_DA = SURPRISE_ALTERNATIVE_OPS + Role::Closed, Typed::NONE;
    ALTERNATIVE_AND = [rel(R::Alternative), word("해서")], Typed::NONE;
    ALTERNATIVE_QUOTE = [rel(R::Alternative), quote()], Typed::NONE;
    TE_KOSO = [foc(P::Koso)], Typed::NONE;
    TE_KOSO_NO = [foc(P::Koso), fixed(" 하는")], Typed::NONE;
    TE_SAE = [foc(P::Only)], Typed::NONE;
    TE_SAE_MO = [foc(P::Only), foc(P::Also)], Typed::NONE;
    TE_MADE = [rel(R::Sequence), foc(P::Until)], Typed::NONE;
    TE_WA = [rel(R::Sequence), foc(P::Topic)], Typed::NONE;
    AND_TOPIC = [rel(R::And), foc(P::Topic)], Typed::NONE;
    KKEOL = [tensed(), F::Head("걸")], Typed::NONE;
    WITHOUT_DOING = [F::Negate, rel(R::And)], Typed::NONE;
    WITHOUT_DOING_TOPIC = [F::Negate, rel(R::And), foc(P::Topic)], Typed::NONE;
    PURPOSE = [F::Nominal(NomKind::Gi), rel(R::Purpose)], Typed::NONE;
    CAUSE = [F::Nominal(NomKind::Gi), F::Head("때문"), foc(P::Dative)], FOLD_TENSE;
    PURPOSE_STANDARD = [F::Nominal(NomKind::Gi), fixed("에는")], Typed::NONE;
    PURPOSE_CONDITION = [rel(R::Intention), rel(R::Condition)], Typed::NONE;
    AND_REPLACE = [F::Copula, F::Negate, rel(R::Replace)], Typed::NONE;
    REASON_MON = [rel(R::Reason), fixed("거든")], Typed::NONE;
    REASON_TOKA = [rel(R::Reason), fixed("라든가")], Typed::NONE;
    REASON_TOKA_MEANS = [rel(R::Reason), fixed("라든가로")], Typed::NONE;
    WONDER_VOLITIONAL = WONDER_OPS + Role::Quote(QuoteMood::Declarative), Typed::NONE;
    WONDER_VOLITIONAL_ALSO = WONDER_OPS + Role::QuoteFocus(P::Also), Typed::NONE;
    WONDER_VOLITIONAL_TOPIC = WONDER_OPS + Role::QuoteFocus(P::Topic), Typed::NONE;
    WONDER_NOMINALIZED = WONDER_OPS + Role::Quote(QuoteMood::Declarative),
        Typed { na_form: true, ..Typed::NONE };
    WONDER_VOLITIONAL_BARE = WONDER_OPS + Role::Quote(QuoteMood::Declarative),
        Typed { volitional: true, split_next: Some(SplitNext::OmouChoice), ..Typed::NONE };
    WONDER_NA = WONDER_OPS + Role::Quote(QuoteMood::Declarative),
        Typed { na_form: true, split_next: Some(SplitNext::OmouChoice), ..Typed::NONE };
    WONDER_MUSED = WONDER_OPS + Role::Quote(QuoteMood::Declarative),
        Typed { mused: true, split_next: Some(SplitNext::OmouChoice), ..Typed::NONE };
    SEEMS = [tensed(), F::Head("것")], Typed { mused: true, ..Typed::NONE };
    SEEMS_AHEAD = [prosp(), F::Head("것")], Typed { mused: true, ..Typed::NONE };
    WONDER_GEOL = WONDER_GEOT_OPS + Role::Quote(QuoteMood::Declarative), Typed::NONE;
    TARA_WONDER = WONDER_TARA_OPS + Role::Quote(QuoteMood::Declarative), Typed::NONE;
    WONDER_EXCLAIM = [F::Modal(M::Exclaim), quote()], Typed::NONE;
    CAUSAL_QUOTE = [quote(), rel(R::Sequence)], Typed::NONE;
    KNEW_THAT = [tensed(), F::Head("줄")], Typed::NONE;
    UNFORESEEN_THAT = [prosp(), F::Head("줄"), foc(P::Topic)], Typed::NONE;
}

named_endings! { link, CLAUSE_NAMED;
    NOUN_CLAUSE_BARE = [tensed(), F::Head("거")], Typed::NONE;
    NOUN_CLAUSE_GEO_ASK = [tensed(), F::Head("거"), F::Copula, question()], CASUAL;
    TARA_SUGGEST = [tensed(), F::Head("게 어때")], Typed::NONE;
    NOUN_CLAUSE_DATIVE = [tensed(), geot(), foc(P::Dative)], Typed::NONE;
    NOUN_CLAUSE_MEANS = [tensed(), geot(), foc(P::Means)], Typed::NONE;
    NOUN_CLAUSE_MEANS_ALSO = [tensed(), geot(), foc(P::Means), foc(P::Also)], Typed::NONE;
    NOUN_CLAUSE_BY_TOPIC = [tensed(), geot(), foc(P::Means), foc(P::Topic)], Typed::NONE;
    NOUN_CLAUSE_DE_ARU = [tensed(), geot(), F::Copula, decl()], CASUAL;
    NOUN_CLAUSE_DA = [tensed(), geot(), F::Copula, decl()], Typed::NONE;
    NOUN_CLAUSE_DE_ARI = [tensed(), geot(), F::Copula, rel(R::And)], Typed::NONE;
    NOUN_CLAUSE_DE_ATTA = [tensed(), geot(), F::Copula, F::Past, F::Polite, decl()], CASUAL;
    NOUN_CLAUSE_DE_ATTA_CASUAL =
        [tensed(), F::Head("거"), F::Copula, F::Past, F::Polite, decl()], CASUAL;
    EMBEDDED_QUESTION_PLAIN = [F::EmbeddedQuestion], Typed::NONE;
    WHETHER_DEPENDING = [F::EmbeddedQuestion, fixed("에 따라")], Typed::NONE;
    OBLIGE_THING_TOPIC = [prosp(), geot(), foc(P::Topic)], Typed::NONE;
}
named_endings! { link, QUOTE_NAMED;
    TOKA = [quote(), fixed("든가")], Typed::NONE;
    TOKA_PROPOSITIVE = [F::Quote(QuoteMood::Propositive), fixed("든가")], Typed::NONE;
    TOKA_EVEN = [quote(),fixed("든가"), word("해도")], Typed::NONE;
    QUOTE_EVEN_THOUGH = [quote(), word("한들")], Typed::NONE;
    QUOTE_KA_TOKA = [F::Quote(QuoteMood::Question), fixed("든가")], Typed::NONE;
    QUOTE_KA_TOKA_TOPIC = [F::Quote(QuoteMood::Question), fixed("든가"), foc(P::Topic)], Typed::NONE;
    QUOTE_KA_TOKA_ALSO = [F::Quote(QuoteMood::Question), fixed("든가"), foc(P::Also)], Typed::NONE;
    QUOTE_INVITE = [F::Negate, F::Quote(QuoteMood::Question)], Typed::NONE;
    QUOTE_UNTIL_TOPIC = [quote(), foc(P::Until), foc(P::Topic)], Typed::NONE;
    QUOTE_DEMO_FINAL = [quote(), tensed(), geot(), F::Copula, F::Final(FM::Unmarked)], Typed::NONE;
    QUOTE_DAKE_FINAL = [quote(), tensed(), geot(), F::Head("뿐"), F::Copula, decl()], Typed::NONE;
    QUOTE_DAKE_BARE = [quote(), tensed(), geot(), F::Head("뿐")], Typed::NONE;
    QUOTE_DAKE_GUESS = [quote(), tensed(), geot(), F::Head("뿐"), F::Copula, F::Modal(M::Guess)], Typed::NONE;
    QUOTE_DAKE_PAST =[quote(), tensed(), geot(), F::Head("뿐"), F::Copula, F::Past, decl()], Typed::NONE;
    QUOTE_DAKE_ADNOMINAL = [quote(), tensed(), geot(), F::Head("뿐"), F::Copula, tensed()], Typed::NONE;
    QUOTE_DAKE_WITH = [quote(), tensed(), geot(), foc(P::Only), foc(P::Means)], Typed::NONE;
    QUOTE_DAKE_WITH_TOPIC = [quote(), tensed(), geot(), foc(P::Only), foc(P::Means), foc(P::Topic)], Typed::NONE;
    QUOTE_DAKE_WITH_ALSO = [quote(), tensed(), geot(), foc(P::Only), foc(P::Means), foc(P::Also)], Typed::NONE;
    QUOTE_EVEN = [F::Copula, quote(), rel(R::Even)], Typed::NONE;
    QUOTE_ASSUME = [F::Copula, quote(), fixed("치고")], Typed::NONE;
    GUESS_ADNOMINAL = GUESS_OPS + Role::QuoteAdnominal(QuoteMood::Declarative),
        Typed { split_next: Some(SplitNext::NounHead), ..Typed::NONE };
    WONDER_ADNOMINAL = WONDER_OPS + Role::QuoteAdnominal(QuoteMood::Declarative), Typed::NONE;
    REMINDER_ADNOMINAL = REMINDER_OPS + Role::QuoteAdnominal(QuoteMood::Declarative), Typed::NONE;
    WONDER_ADNOMINAL_NA = WONDER_OPS + Role::QuoteAdnominal(QuoteMood::Declarative),
        Typed { na_form: true, ..Typed::NONE };
    WONDER_GEO_ADNOMINAL = WONDER_GEOT_OPS + Role::QuoteAdnominal(QuoteMood::Declarative), Typed::NONE;
    NANTE_TTE = SURPRISE_OPS + Role::Quote(QuoteMood::Declarative), Typed::NONE;
    TENDE_QUOTE = [F::Modal(M::Guess), rel(R::Background), quote()], Typed::NONE;
    BAKARI_GUESS = GUESS_BAKARI_OPS + Role::Quote(QuoteMood::Declarative), Typed::NONE;
    AFTER_DOING_QUOTE = [rel(R::After), F::Copula, quote()], Typed::NONE;
}
named_endings! { impl link_head, MOODS;
    DECLARATIVE = NO_OPS + Role::Final(FM::Declarative), Typed::NONE;
    QUESTION = NO_OPS + Role::Final(FM::Question), Typed::NONE;
    ASSERTIVE = NO_OPS + Role::Final(FM::Assertive), Typed::NONE;
    EXCLAMATIVE = NO_OPS + Role::Final(FM::Exclamative), Typed::NONE;
    CONFIRM = NO_OPS + Role::Final(FM::Confirm), Typed::NONE;
    WONDER = WONDER_OPS + Role::Closed, Typed::NONE;
    IMPERATIVE = NO_OPS + Role::Final(FM::Imperative), Typed::NONE;
    PROPOSITIVE = NO_OPS + Role::Final(FM::Propositive), Typed::NONE;
    RECALL = RECALL_OPS + Role::Closed, Typed::NONE;
    RECALL_COPULA = RECALL_OPS + Role::Closed, Typed { wh_head: true, ..Typed::NONE };
    PROHIBITIVE = NO_OPS + Role::Final(FM::Prohibitive), Typed::NONE;
    REQUEST = NO_OPS + Role::Final(FM::Request), Typed::NONE;
    REMINDER = REMINDER_OPS + Role::Closed, Typed::NONE;
    HEARSAY = HEARSAY_OPS + Role::Closed, Typed::NONE;
    OBLIGATION_REMINDER = OBLIGATION_REMINDER_OPS + Role::Closed, Typed::NONE;
    RESOLVE = RESOLVE_OPS + Role::Closed, Typed::NONE;
}

named_endings! { impl link_head, VARIANT_SHAPES;
    PROHIBITIVE_LITERARY = NO_OPS + Role::Final(FM::Prohibitive), Typed { literary: true, ..Typed::NONE };
    IMPERATIVE_LITERARY = NO_OPS + Role::Final(FM::Imperative), Typed { literary: true, ..Typed::NONE };
    DECLARATIVE_PLAIN = NO_OPS + Role::Final(FM::Declarative), Typed { final_shade: Some(FinalShade::KeepPlain), ..Typed::NONE };
    PRESUMED = PRESUMED_OPS + Role::Closed, Typed::NONE;
    PROPOSITIVE_VOLITIONAL = NO_OPS + Role::Final(FM::Propositive), Typed { volitional: true, ..Typed::NONE };
    ADVERBIAL_WELL = [fixed_as("잘", FixedMode::Replace)], Typed::NONE;
    ADVERBIAL_ABSENT = [fixed_as("없게", FixedMode::Replace)], Typed::NONE;
}

named_endings! { impl link_head, PLAIN;
    ADNOMINAL = NO_OPS + Role::Adnominal(A::Tensed), Typed::NONE;
    ADNOMINAL_PROSPECTIVE = NO_OPS + Role::Adnominal(A::Prospective), Typed::NONE;
    ADNOMINAL_DAKE = NO_OPS + Role::Adnominal(A::Prospective), FOLD_TENSE;
    ADVERBIAL = NO_OPS + Role::Adverbial(None), Typed::NONE;
    ADVERBIAL_TOPIC = NO_OPS + Role::Adverbial(Some(P::Topic)), Typed::NONE;
    ADVERBIAL_ALSO = NO_OPS + Role::Adverbial(Some(P::Also)), Typed::NONE;
    ADVERBIAL_ONLY = NO_OPS + Role::Adverbial(Some(P::Only)), Typed::NONE;
    ADVERBIAL_ONLY_NEGATIVE = NO_OPS + Role::Adverbial(Some(P::Bakke)), Typed::NONE;
    ADVERBIAL_UNTIL = NO_OPS + Role::Adverbial(Some(P::Until)), Typed::NONE;
    ADVERBIAL_EVEN = NO_OPS + Role::Adverbial(Some(P::EvenJocha)), Typed::NONE;
    ADVERBIAL_AT_LEAST = NO_OPS + Role::Adverbial(Some(P::EvenRado)), Typed::NONE;
    NOMINALIZED = NO_OPS + Role::Nominal(NomKind::Gi), Typed::NONE;
    NOMINALIZED_EUM = NO_OPS + Role::Nominal(NomKind::Eum), Typed::NONE;
    NOMINALIZED_FOLDED = NO_OPS + Role::Nominal(NomKind::Gi), FOLD_TENSE;
}

named_endings! { impl link_head, TAILS;
    NOT_EITHER_AND = [foc(P::Also), F::Copula, F::Negate, rel(R::And)], Typed::NONE;
    PARENTHETICAL_GUNDAE = [fixed("건대")], Typed::NONE;
    AND_WHATEVER = [rel(R::And), word("뭐고")], Typed::NONE;
    GUESS_FINAL = GUESS_OPS + Role::Closed, Typed::NONE;
    GUESS_FINAL_T = GUESS_OPS + Role::Closed, FOLD_TENSE;
    GUESS_WILL_FINAL = [prosp(), geot(), F::Copula, decl()], FOLD_TENSE;
    GUESS_GEO_FINAL = GUESS_GEOT_OPS + Role::Closed, Typed::NONE;
    NOT_TOLD_QUESTION = [F::Negate, F::Past, question()], RHETORICAL;
    WOULD_BE_BACKGROUND = GUESS_OPS + Role::Relation(R::Background), Typed::NONE;
    SOFT_ANNOUNCE = [fixed("ㄹ게"), F::Final(FM::Assertive)], Typed::NONE;
    RHETORICAL_KA = WONDER_OPS + Role::Final(FM::Question), RHETORICAL;
    KNOW_KA = [fixed_as("알 게 뭐야", FixedMode::Replace), question()], RHETORICAL;
    PLAIN_COMMAND = [fixed("아라"), F::Final(FM::Imperative)], Typed::NONE;
    NANTE = SURPRISE_OPS + Role::Closed, Typed::NONE;
    NANTE_TE = SURPRISE_OPS + Role::Closed, Typed { te_form: true, ..Typed::NONE };
    THOUGH_EVEN = [F::Copula, rel(R::Background), foc(P::Also)], Typed::NONE;
    BY_BASIS = [foc(P::Means), foc(P::Topic)], Typed::NONE;
    COPULA_GUESS = GUESS_COPULA_OPS + Role::Closed, Typed::NONE;
    CANNOT_BEAR = [rel(R::Sequence), fixed("견딜 수 없다")], Typed::NONE;
    WISH_BE = [F::Copula, rel(R::And), fixed("싶다")], Typed::NONE;
    WISH_BE_QUOTE = [F::Copula, rel(R::And), fixed("싶다고")], Typed::NONE;
    WISH_BE_MODIFIER = [F::Copula, rel(R::And), fixed("싶은")], Typed::NONE;
    WONDER_WISH = [F::Copula, F::Modal(M::Wonder), fixed("싶다")], Typed::NONE;
    NEG_EVEN_OK = [F::Copula, F::Negate, rel(R::Even), fixed("돼")], Typed::NONE;
    NEG_AND_POLITE = [F::Copula, F::Negate, rel(R::Replace), F::Polite], Typed::NONE;
    NEG_GLAD = [F::Copula, F::Negate, rel(R::Sequence), fixed("다행")], Typed::NONE;
    NEG_DOKORO_KA =
        [F::Copula, F::Negate, F::Nominal(NomKind::Gi), foc(P::Topic), fixed("커녕")], Typed::NONE;
    WONDER_THAT = WONDER_GEON_OPS + Role::Closed, Typed::NONE;
    WONDER_IS = WONDER_COPULA_OPS + Role::Closed, Typed::NONE;
    WONDER_GEOL = WONDER_GEOL_OPS + Role::Closed, Typed::NONE;
    ISNT_COPULA = [F::Copula, F::Negate, question()], RHETORICAL;
    ASK_NA = [fixed("나"), question()], Typed::NONE;
    ASK_NYA = [fixed("냐"), question()], Typed::NONE;
    TE_NA_CAUSE = [rel(R::Sequence), word("말이야")], Typed::NONE;
    TE_NO_NOUN = [rel(R::And), word("하는")], Typed::NONE;
    TE_DEMO = [rel(R::Sequence), foc(P::EvenRado)], Typed::NONE;
    TE_NA_MEANS = [foc(P::Means), word("말이야")], Typed::NONE;
    TE_NA_PLACE = [foc(P::Locative), word("말이야")], Typed::NONE;
}

named_endings! { link_head, HEAD_NAMED;
    ONLY_BARE = [prosp(), F::Head("뿐")], FOLD_TENSE;
    ONLY_ADNOMINAL = [prosp(), F::Head("뿐"), F::Copula, tensed()], FOLD_TENSE;
    ONLY_NANTE = SURPRISE_ONLY_OPS + Role::Closed, FOLD_TENSE;
    ONLY_GUESS = GUESS_ONLY_OPS + Role::Closed, FOLD_TENSE;
    ONLY_IF = [prosp(), F::Head("뿐"), F::Copula, rel(R::CondDeclarative)], FOLD_TENSE;
    ONLY_QUOTE = [prosp(), F::Head("뿐"), F::Copula, quote()], FOLD_TENSE;
    ONLY_QUOTE_ADNOMINAL = [prosp(), F::Head("뿐"), F::Copula, quote(), tensed()], FOLD_TENSE;
    ONLY_PAST = [prosp(), F::Head("뿐"), F::Copula, F::Past, decl()], FOLD_TENSE;
    ONLY_QUOTE_TOPIC = [prosp(), F::Head("뿐"), F::Copula, quote(), foc(P::Topic)], FOLD_TENSE;
    ONLY_QUOTE_ALSO = [prosp(), F::Head("뿐"), F::Copula, quote(), foc(P::Also)], FOLD_TENSE;
    ONLY_TOKA = [prosp(), F::Head("뿐"), F::Copula, quote(), fixed("든가")], FOLD_TENSE;
    ONLY_WONDER_QUOTE = [prosp(), F::Head("뿐"), F::Copula, F::Modal(M::Wonder), word("하고")], FOLD_TENSE;
    ONLY_ISNT = [prosp(), F::Head("뿐"), F::Copula, F::Negate, question()], FOLD_TENSE_RHETORICAL;
    ONLY_BUT_ALSO = [prosp(), F::Head("뿐"), F::Copula, F::Negate, rel(R::Replace)], Typed::NONE;
    ONLY_AS_MUCH = [prosp(), F::Head("만큼")], FOLD_TENSE;
    ONLY_AS_MUCH_OF = [prosp(), F::Head("만큼"), foc(P::Genitive)], FOLD_TENSE;
    ONLY_WITH = [tensed(), geot(), foc(P::Only), foc(P::Means)], Typed::NONE;
    ONLY_WITH_ALSO = [tensed(), geot(), foc(P::Only), foc(P::Means), foc(P::Also)], Typed::NONE;
    ONLY_WITH_TOPIC = [tensed(), geot(), foc(P::Only), foc(P::Means), foc(P::Topic)], Typed::NONE;

    CAUSE_FINAL = [gi(), F::Head("때문"), F::Copula, decl()], FOLD_TENSE;
    CAUSE_GUESS = GUESS_CAUSE_OPS + Role::Closed, FOLD_TENSE;
    CAUSE_GUESS_CONTRAST = GUESS_CAUSE_OPS + Role::Relation(R::Background), FOLD_TENSE;
    CAUSE_QUOTE = [gi(), F::Head("때문"), F::Copula, quote()], FOLD_TENSE;
    CAUSE_QUOTE_ADNOMINAL = [gi(), F::Head("때문"), F::Copula, quote(), tensed()], FOLD_TENSE;
    CAUSE_KOSO = [gi(), F::Head("때문"), foc(P::Koso)], FOLD_TENSE;
    CAUSE_CERTAIN = [gi(), F::Head("때문"), fixed("인 게")], FOLD_TENSE;
    CAUSE_AND = [gi(), F::Head("때문"), F::Copula, rel(R::And)], FOLD_TENSE;
    CAUSE_BUT = [gi(), F::Head("때문"), F::Copula, rel(R::Concessive)], FOLD_TENSE;
    CAUSE_MAYBE = [rel(R::Sequence), F::Copula, F::EmbeddedQuestion], Typed::NONE;
    CAUSE_WONDER = WONDER_CAUSE_OPS + Role::Closed, Typed::NONE;
    CAUSE_WHETHER = [gi(), F::Head("때문"), F::Copula, F::EmbeddedQuestion], FOLD_TENSE;
    CAUSE_WHETHER_ASK = [gi(), F::Head("때문"), F::Copula, question()],
        Typed { question_mark: true, ..FOLD_TENSE };
    CAUSE_WHETHER_ALSO = [gi(), F::Head("때문"), F::Copula, F::EmbeddedQuestion, foc(P::Also)], FOLD_TENSE;
    CAUSE_WHY_WONDER = WONDER_CAUSE_WHY_OPS + Role::Closed, Typed { spoken: true, ..FOLD_TENSE };
    SINCE_TOPIC = [tensed(), F::Head("이상"), foc(P::Topic)], Typed::NONE;
    BAKARI_CAUSE = [tensed(), F::Head("탓"), foc(P::Dative)], Typed::NONE;
    REASON_MALIYA = [rel(R::Reason), word("말이야")], Typed::NONE;
    REASON_TO_HAGO = [rel(R::Reason), word("하고")], Typed::NONE;
    REASON_THEN_SO = [rel(R::Reason), word("그러니까")], Typed::NONE;

    JUST_DID = [bakari(), past_adn(), F::Head("참"), F::Copula, decl()], CASUAL;
    JUST_DID_REASON = [bakari(), past_adn(), F::Head("참"), F::Copula, rel(R::Reason)], Typed::NONE;
    JUST_DID_CONFIRM =
        [bakari(), past_adn(), F::Head("참"), F::Copula, F::Final(FM::Confirm)], Typed::NONE;
    JUST_DID_CONNECTIVE =
        [bakari(), past_adn(), F::Head("참"), F::Copula, rel(R::Sequence)], Typed::NONE;
    JUST_DID_BARE = [bakari(), past_adn(), F::Head("참")], Typed::NONE;
    JUST_DID_ADNOMINAL = [bakari(), past_adn()], Typed::NONE;
    JUST_DID_BACKGROUND =
        [bakari(), past_adn(), F::Head("참"), F::Copula, rel(R::Background)], Typed::NONE;
    JUST_DID_CONCESSIVE =
        [bakari(), past_adn(), F::Head("참"), F::Copula, rel(R::Concessive)], Typed::NONE;
    JUST_DID_TOPIC =
        [bakari(), past_adn(), F::Head("참"), F::Copula, rel(R::Sequence), foc(P::Topic)], Typed::NONE;
    JUST_DID_TOLD = REMINDER_BAKARI_OPS + Role::Closed, Typed::NONE;
    JUST_DID_BECAUSE = [bakari(), rel(R::Sequence), word("말이야")], Typed::NONE;
    JUST_DID_BACKGROUND_PLAIN = [bakari(), rel(R::Background)], Typed::NONE;
    JUST_DID_QUOTE_ADNOMINAL =
        [bakari(), past_adn(), F::Head("참"), F::Copula, quote(), tensed()], Typed::NONE;
    JUST_DID_QUOTE = [bakari(), past_adn(), F::Head("참"), F::Copula, quote()], Typed::NONE;
    JUST_DID_QUOTE_TOPIC =
        [bakari(), past_adn(), F::Head("참"), F::Copula, quote(), foc(P::Topic)], Typed::NONE;
    PURPOSE_QUOTE_TOPIC = [gi(), F::Head("위해서"), F::Copula, quote(), foc(P::Topic)], FOLD_TENSE;
    BAKARI_KA_FINAL = [bakari(), F::Modal(M::Wonder)], Typed::NONE;
    BAKARI_KA =
        [tensed(), geot(), F::Head("뿐"), F::Copula, F::Negate, rel(R::Replace)], Typed::NONE;

    UNTIL_TIME = [prosp(), F::Head("때"), foc(P::Until)], Typed::NONE;
    UNTIL_DEADLINE = [gi(), F::Head("전까지")], Typed::NONE;
    UNTIL_IF = [prosp(), F::Head("때"), foc(P::Until), F::Copula, rel(R::CondDeclarative)], FOLD_TENSE;
    UNTIL_FINAL = [prosp(), F::Head("때"), foc(P::Until), F::Copula, decl()], CASUAL;
    SHIKA_BARE = [prosp(), F::Head("수"), foc(P::Bakke)], Typed::NONE;
    SHIKA_EXCEPT = [tensed(), geot(), word("말고는")], Typed::NONE;
    HODO_TOPIC = [prosp(), F::Head("정도"), foc(P::Topic)], Typed::NONE;
    EVER_MORE = [prosp(), fixed("수록")], Typed::NONE;
    CERTAIN_FUTURE = [prosp(), geot(), foc(P::Subject)], FOLD_TENSE;
    KOTO_INSTRUCTION = [prosp(), geot()], Typed::NONE;
    MAMA_BARE = [tensed(), F::Head("채로")], Typed::NONE;
    NOUN_GE = [tensed(), F::Head("게")], Typed { split_next: Some(SplitNext::Kosu), ..Typed::NONE };

    ABOUT_TO = [prosp(), F::Head("정도"), foc(P::Means)], FOLD_TENSE;
    ABOUT_OF = [prosp(), F::Head("정도"), foc(P::Genitive)], FOLD_TENSE;
    ABOUT_TOPIC = [prosp(), F::Head("정도"), foc(P::Topic)], FOLD_TENSE;
    ABOUT_SUBJECT = [prosp(), F::Head("정도"), foc(P::Subject)], FOLD_TENSE;
    ABOUT_ALSO = [prosp(), F::Head("정도"), foc(P::Also)], FOLD_TENSE;
    ABOUT_FINAL = [prosp(), F::Head("정도"), F::Copula, decl()], FOLD_TENSE_CASUAL;
    ABOUT_QUESTION = [prosp(), F::Head("정도"), F::Copula, question()], FOLD_TENSE;
    ABOUT_WONDER = [prosp(), F::Head("정도"), F::Copula, F::Modal(M::Wonder)] + Role::Closed, FOLD_TENSE;
    ABOUT_HODO_FINAL = [prosp(), F::Head("정도"), F::Copula, decl()], FOLD_TENSE;
    ABOUT_FINAL_PAST = [prosp(), F::Head("정도"), F::Copula, F::Past, decl()], FOLD_TENSE;
    ABOUT_BAEYA = [prosp(), F::Head("바"), fixed("에야")], FOLD_TENSE;
    ABOUT_CONCESSIVE = [prosp(), F::Head("정도"), F::Copula, rel(R::Concessive)], FOLD_TENSE;
    ABOUT_TO_TOPIC = [prosp(), F::Head("정도"), foc(P::Means), foc(P::Topic)], FOLD_TENSE;
    ABOUT_AND = [prosp(), F::Head("정도"), F::Copula, rel(R::And)], FOLD_TENSE;
    ABOUT_REASON = [prosp(), F::Head("정도"), F::Copula, rel(R::Reason)], FOLD_TENSE;
    ABOUT_EVEN_IF = [prosp(), F::Head("정도"), F::Copula, foc(P::EvenRado)], FOLD_TENSE;

    AS_MUCH_AS = [tensed(), F::Head("만큼")], Typed::NONE;
    AS_MUCH_TOPIC = [tensed(), F::Head("만큼"), foc(P::Topic)], Typed::NONE;
    QUESTION_ETC_FINAL = [F::EmbeddedQuestion, F::Head("등"), F::Copula, decl()], CASUAL;
    NO_DATTA_STORY = [tensed(), geot(), F::Copula, F::Past, decl()], CASUAL;

    GI_TOPIC = [gi(), foc(P::Topic)], Typed::NONE;
    KI_ALSO = [gi(), foc(P::Also)], FOLD_TENSE;
    SAE_ONLY = [gi(), foc(P::Only)], Typed::NONE;
    GI_RADO = [gi(), foc(P::EvenRado)], Typed::NONE;
    ALONG_WITH = [F::Nominal(NomKind::Eum), foc(P::With), word("동시에")], Typed::NONE;
    PURPOSE_ADNOMINAL = [gi(), rel(R::Purpose), tensed()], Typed::NONE;
    PURPOSE_TOPICALIZED = [gi(), rel(R::Purpose), foc(P::Topic)], Typed::NONE;
    PURPOSE_ONLY = [gi(), rel(R::Purpose), foc(P::Only)], Typed::NONE;
    PURPOSE_ALSO = [gi(), rel(R::Purpose), foc(P::Also)], Typed::NONE;
    PURPOSE_FINAL = [gi(), F::Head("위해서"), F::Copula, decl()], FOLD_TENSE;
    PURPOSE_FINAL_PAST = [gi(), F::Head("위해서"), F::Copula, F::Past, decl()], FOLD_TENSE;
    PURPOSE_IF = [gi(), F::Head("위해서"), F::Copula, rel(R::CondDeclarative)], FOLD_TENSE;
    PURPOSE_WHETHER = [gi(), F::Head("위해서"), F::Copula, F::EmbeddedQuestion], FOLD_TENSE;
    PURPOSE_NEGATE = [gi(), F::Head("위해서"), F::Copula, F::Negate, decl()], FOLD_TENSE;
    PURPOSE_NEGATE_PAST = [gi(), F::Head("위해서"), F::Copula, F::Negate, F::Past, decl()], FOLD_TENSE;
    PURPOSE_NEGATE_REPLACE = [gi(), F::Head("위해서"), F::Copula, F::Negate, rel(R::Replace)], FOLD_TENSE;
    PURPOSE_ONLY_MEANS_TOPIC =
        [gi(), F::Head("위해서"), foc(P::Only), foc(P::Means), foc(P::Topic)], FOLD_TENSE;
    PURPOSE_QUOTE = [gi(), F::Head("위해서"), F::Copula, quote()], FOLD_TENSE;
    PURPOSE_QUESTION = [gi(), F::Head("위해서"), F::Copula, question()], FOLD_TENSE;
    CAUSE_TOPIC = [gi(), F::Head("때문"), foc(P::Dative), foc(P::Topic)], FOLD_TENSE;
    CAUSE_ALSO = [gi(), F::Head("때문"), foc(P::Dative), foc(P::Also)], FOLD_TENSE;
    CAUSE_ONLY = [gi(), F::Head("때문"), foc(P::Dative), foc(P::Only)], FOLD_TENSE;
    CAUSE_ONLY_MEANS_TOPIC =
        [gi(), F::Head("때문"), foc(P::Only), foc(P::Means), foc(P::Topic)], FOLD_TENSE;
    CAUSE_QUESTION = [gi(), F::Head("때문"), F::Copula, question()], FOLD_TENSE;
    CAUSE_NEGATE = [gi(), F::Head("때문"), F::Copula, F::Negate, decl()], FOLD_TENSE;
    CAUSE_NEGATE_REPLACE = [gi(), F::Head("때문"), F::Copula, F::Negate, rel(R::Replace)], FOLD_TENSE;

    COND_WISH = [rel(R::Condition), fixed("바람")], Typed::NONE;
    REGRET_GEOL = [prosp(), F::Head("걸")], FOLD_TENSE;
    GOOD_WOULD_HAVE = [rel(R::Condition), fixed("좋았을 텐데")], Typed::NONE;
    NO_USE_EVEN_IF = [rel(R::Sequence), word("봤자")],
        Typed { renyou_stop: true, fold_tense: true, ..Typed::NONE };
    NEGATIVE_EITHER = [F::Negate, rel(R::Either)], Typed::NONE;
    NEG_GUESS_BUT = GUESS_NEGATE_OPS + Role::Relation(R::Concessive), Typed::NONE;
}
