use std::cell::OnceCell;
use std::fmt;

use super::*;
use super::promise::{is_honorific_predicate, volitional_act};
use crate::transfer::construction::KotoKind;
use crate::token::CopulaForm;
use crate::kara_intent::KaraReading;
use crate::teiru_aspect::is_past_completed;
use crate::dictionary::CollocationVoice;
use jk_trans_rules_ir::chain_ir::fixed as chain;
use jk_trans_rules_ir::table_ir::fixed::{AtomIR, CondIR};
use super::aspect::{CarriedLets, ProgressiveFacts, TeAuxRead, te_auxiliary};
use super::first_token::BranchFilter;
use super::site::{RunFacts, SiteCtx};
use super::evidential;
use super::permission;
use super::voice::construction;
use super::stage_hooks_l5c;
use crate::transfer::grammar::QuoteGovernor;
use crate::transfer::stage_counts;

const COMPARE_OVERFLOW_FAULT: &str = "chain.compare_overflow";

macro_rules! mirror_enum {
    ($vis:vis fn $name:ident($from:ty => $to:ty) { $($variant:ident),+ $(,)? }) => {
        $vis fn $name(value: $from) -> $to {
            match value {
                $(<$from>::$variant => <$to>::$variant,)+
            }
        }
    };
}

pub(crate) use mirror_enum;

enum LocalStem {
    Ready(Stem),
    Deferred(chain::StemOp, OnceCell<Stem>),
}

#[derive(Clone, Copy)]
struct Mark {
    stems: usize,
    bools: usize,
    compounds: usize,
    spans: usize,
    inflections: usize,
}

enum ChainSite<'s> {
    Stage { index: usize, name: &'s str },
    Case(usize),
    Direct,
}

impl fmt::Display for ChainSite<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            ChainSite::Stage { name, .. } if !name.is_empty() => out.write_str(name),
            ChainSite::Stage { index, .. } => write!(out, "stage{index}"),
            ChainSite::Case(index) => write!(out, "case{index}"),
            ChainSite::Direct => out.write_str("direct"),
        }
    }
}

fn is_claim(proposal: &Proposal) -> bool {
    !matches!(proposal, Proposal::NoMatch)
}

struct Run<'r, 'a> {
    group: Option<&'r str>,
    state: &'r ChainState,
    input: &'r ChainInput<'a>,
    stems: Vec<LocalStem>,
    bools: Vec<bool>,
    compound_starts: Vec<usize>,
    spans: Vec<ModalSpan>,
    inflections: Vec<Inflection>,
    facts: RunFacts,
    branches: Option<BranchFilter<'r>>,
}

impl<'r, 'a> Run<'r, 'a> {
    fn new(group: Option<&'r str>, state: &'r ChainState, input: &'r ChainInput<'a>) -> Self {
        Run {
            group,
            state,
            input,
            stems: Vec::new(),
            bools: Vec::new(),
            compound_starts: Vec::new(),
            spans: Vec::new(),
            inflections: Vec::new(),
            facts: RunFacts::default(),
            branches: None,
        }
    }
}

pub fn run<'r>(
    group: &'r chain::ChainGroup,
    state: &'r ChainState,
    input: &'r ChainInput<'_>,
    branches: Option<BranchFilter<'r>>,
) -> Proposal {
    Run { branches, ..Run::new(Some(group.id), state, input) }.body(&group.body)
}

pub fn run_uncounted(group: &chain::ChainGroup, state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    Run::new(None, state, input).body(&group.body)
}

pub fn stage_admits(stage: &chain::Stage, state: &ChainState, input: &ChainInput<'_>) -> bool {
    Run::new(None, state, input).admits(stage)
}

mirror_enum!(fn polarity(chain::Polarity => Polarity) { Affirmative, Negative });
mirror_enum!(fn tense(chain::Tense => Tense) { NonPast, Past });
mirror_enum!(fn pred_kind(chain::PredKind => PredKind) { Action, Descriptive, Existence, Copula });
mirror_enum!(fn tag(chain::Tag => ChainTag) {
    Progressive, Desiderative, Negative, LexicalNegation, EasyHard, Ppoi, ObligationCasual
});
mirror_enum!(pub(super) fn rel(chain::Rel => Rel) {
    Intention, Condition, Sequence, And, Reason, Either, After, AsSoonAs, While, CondDeclarative,
    Even, Transition, Alternating, Alternative, Carried
});
mirror_enum!(fn quote_mood(chain::QuoteMood => QuoteMood) { Declarative, Imperative, Propositive });
mirror_enum!(fn koto_kind(chain::KotoKind => KotoKind) {
    Ability, Decision, Consequence, Existence
});
mirror_enum!(fn construction_op(chain::ConstructionOp => ConstructionOp) {
    Zaru, PassiveEru, YamuWoEru, EasyHardNaru, Kamo
});

fn function_index(input: &ChainInput<'_>, cursor: usize, offset: usize) -> Option<usize> {
    input.function_start.checked_add(cursor)?.checked_add(offset)
}

fn koto_at_hit(input: &ChainInput<'_>, cursor: usize, kind: chain::KotoKind, length: usize) -> bool {
    function_index(input, cursor, 0)
        .and_then(|index| input.koto_at(index))
        .is_some_and(|(found, len)| found == koto_kind(kind) && len == length)
}

fn koto_kind_at_hit(input: &ChainInput<'_>, cursor: usize, kind: chain::KotoKind, offset: usize) -> bool {
    function_index(input, cursor, offset)
        .and_then(|index| input.koto_at(index))
        .is_some_and(|(found, _)| found == koto_kind(kind))
}

fn construction_at_hit(input: &ChainInput<'_>, cursor: usize, op: chain::ConstructionOp) -> bool {
    function_index(input, cursor, 0)
        .is_some_and(|index| input.construction_at(index, construction_op(op)))
}

fn construction_ending_at_hit(input: &ChainInput<'_>, cursor: usize, op: chain::ConstructionOp) -> bool {
    function_index(input, cursor, 0)
        .is_some_and(|index| input.construction_ending_at(index, construction_op(op)))
}

fn context_term_admitted(term: &chain::Term) -> bool {
    matches!(
        term,
        chain::Term::Cursor | chain::Term::FunctionStart | chain::Term::FunctionLength | chain::Term::Int(_)
    )
}

fn context_term(term: &chain::Term, cursor: usize, input: &ChainInput<'_>) -> Option<usize> {
    match *term {
        chain::Term::Cursor => Some(cursor),
        chain::Term::FunctionStart => Some(input.function_start),
        chain::Term::FunctionLength => Some(input.tokens.len()),
        chain::Term::Int(value) => Some(value),
        chain::Term::CompoundStart(_) | chain::Term::SpanLen(_) => None,
    }
}

fn checked_sum(mut terms: impl Iterator<Item = Option<usize>>) -> Option<usize> {
    terms.try_fold(0usize, |total, term| total.checked_add(term?))
}

fn token_at(tokens: &[Token], cursor: usize, offset: usize) -> Option<&Token> {
    cursor.checked_add(offset).and_then(|index| tokens.get(index))
}

fn aspect_host_token(tokens: &[Token], cursor: usize) -> Option<&Token> {
    let mut end = cursor;
    while let Some(at) = end.checked_sub(1) {
        let token = tokens.get(at)?;
        if token.is(pos::PARTICLE) {
            return None;
        }
        let connector = at.checked_sub(1).filter(|&before| tokens[before].is_te_de());
        let is_main_verb = !token.is(pos::AUX_VERB) && connector.is_none();
        if is_main_verb || !token.is_aspect_transparent_aux() {
            return Some(token);
        }
        end = connector.unwrap_or(at);
    }
    None
}

fn span_end(cursor: usize, span_len: usize, back: usize) -> Option<usize> {
    cursor.checked_add(span_len)?.checked_sub(back)
}

fn context_sum(terms: &[chain::Term], cursor: usize, input: &ChainInput<'_>) -> Option<usize> {
    checked_sum(terms.iter().map(|term| context_term(term, cursor, input)))
}

pub fn is_context_leaf(cond: &chain::Bool) -> bool {
    match cond {
        chain::Bool::KotoAt(..)
        | chain::Bool::KotoKindAt(..)
        | chain::Bool::ConstructionAt(_)
        | chain::Bool::ConstructionEndingAt(_) => true,
        chain::Bool::TokenIs(on, _) => matches!(
            on,
            chain::Subject::At(0) | chain::Subject::After(0) | chain::Subject::Before(0)
        ),
        chain::Bool::Compare(found) => {
            found.left.iter().chain(found.right).all(context_term_admitted)
        }
        _ => false,
    }
}

pub fn context_hit(
    cond: &chain::Bool,
    state: &ChainState,
    input: &ChainInput<'_>,
    token: &Token,
) -> bool {
    let cursor = state.cursor;
    match cond {
        chain::Bool::KotoAt(kind, length) => koto_at_hit(input, cursor, *kind, *length),
        chain::Bool::KotoKindAt(kind, offset) => koto_kind_at_hit(input, cursor, *kind, *offset),
        chain::Bool::ConstructionAt(op) => construction_at_hit(input, cursor, *op),
        chain::Bool::ConstructionEndingAt(op) => construction_ending_at_hit(input, cursor, *op),
        chain::Bool::TokenIs(_, pred) => token_pred_hit(*pred, token),
        chain::Bool::Compare(found) => {
            match (context_sum(found.left, cursor, input), context_sum(found.right, cursor, input)) {
                (Some(left), Some(right)) => compare(left, found.cmp, right),
                _ => true,
            }
        }
        _ => true,
    }
}

pub fn frame_ending(value: chain::FrameName) -> FrameEnding {
    match value {
        chain::FrameName::Imperative => FrameEnding::IMPERATIVE,
        chain::FrameName::ProhibitiveLiterary => FrameEnding::PROHIBITIVE_LITERARY,
        chain::FrameName::Declarative => FrameEnding::DECLARATIVE,
        chain::FrameName::DeclarativePlain => FrameEnding::DECLARATIVE_PLAIN,
        chain::FrameName::Adverbial => FrameEnding::ADVERBIAL,
        chain::FrameName::AdverbialTopic => FrameEnding::ADVERBIAL_TOPIC,
        chain::FrameName::AdverbialAlso => FrameEnding::ADVERBIAL_ALSO,
        chain::FrameName::AdverbialOnly => FrameEnding::ADVERBIAL_ONLY,
        chain::FrameName::AdverbialOnlyNegative => FrameEnding::ADVERBIAL_ONLY_NEGATIVE,
        chain::FrameName::AdverbialUntil => FrameEnding::ADVERBIAL_UNTIL,
        chain::FrameName::AdverbialEven => FrameEnding::ADVERBIAL_EVEN,
        chain::FrameName::AdverbialAtLeast => FrameEnding::ADVERBIAL_AT_LEAST,
        chain::FrameName::Adnominal => FrameEnding::ADNOMINAL,
        chain::FrameName::Infinitive => ir::INFINITIVE,
        chain::FrameName::TaraWonder => ir::TARA_WONDER,
        chain::FrameName::TaraSuggest => ir::TARA_SUGGEST,
        chain::FrameName::Reminder => FrameEnding::REMINDER,
        chain::FrameName::Question => FrameEnding::QUESTION,
        chain::FrameName::Assertive => FrameEnding::ASSERTIVE,
        chain::FrameName::KiAlso => ir::KI_ALSO,
        chain::FrameName::Wonder => FrameEnding::WONDER,
        chain::FrameName::Propositive => FrameEnding::PROPOSITIVE,
        chain::FrameName::TeNaCause => FrameEnding::TE_NA_CAUSE,
        chain::FrameName::Resolve => FrameEnding::RESOLVE,
        chain::FrameName::GoPurpose => ir::GO_PURPOSE,
        chain::FrameName::PlainCommand => FrameEnding::PLAIN_COMMAND,
        chain::FrameName::WonderThat => FrameEnding::WONDER_THAT,
        chain::FrameName::Recall => FrameEnding::RECALL,
        chain::FrameName::NounClauseMeans => ir::NOUN_CLAUSE_MEANS,
        chain::FrameName::NounClauseMeansAlso => ir::NOUN_CLAUSE_MEANS_ALSO,
        chain::FrameName::MeansNoun => ir::MEANS_NOUN,
        chain::FrameName::MeansNounAdnominal => ir::MEANS_NOUN_ADNOMINAL,
        chain::FrameName::ReasonMon => ir::REASON_MON,
        chain::FrameName::ReasonToka => ir::REASON_TOKA,
        chain::FrameName::ReasonTokaMeans => ir::REASON_TOKA_MEANS,
        chain::FrameName::NegGuessBut => ir::NEG_GUESS_BUT,
        chain::FrameName::NegativeEither => ir::NEGATIVE_EITHER,
        chain::FrameName::ParentheticalGundae => FrameEnding::PARENTHETICAL_GUNDAE,
        chain::FrameName::ObligationReminder => FrameEnding::OBLIGATION_REMINDER,
        chain::FrameName::PropositiveVolitional => FrameEnding::PROPOSITIVE_VOLITIONAL,
        chain::FrameName::CondWish => ir::COND_WISH,
        chain::FrameName::RegretGeol => ir::REGRET_GEOL,
        chain::FrameName::Prohibitive => FrameEnding::PROHIBITIVE,
        chain::FrameName::GuessFinal => FrameEnding::GUESS_FINAL,
        chain::FrameName::WonderExclaim => ir::WONDER_EXCLAIM,
        chain::FrameName::Toka => ir::TOKA,
        chain::FrameName::WonderNominalized => ir::WONDER_NOMINALIZED,
        chain::FrameName::WonderVolitional => ir::WONDER_VOLITIONAL,
        chain::FrameName::WonderVolitionalAlso => ir::WONDER_VOLITIONAL_ALSO,
        chain::FrameName::WonderGeol => ir::WONDER_GEOL,
        chain::FrameName::QuoteInvite => ir::QUOTE_INVITE,
        chain::FrameName::ObligeThingTopic => ir::OBLIGE_THING_TOPIC,
        chain::FrameName::HodoTopic => ir::HODO_TOPIC,
        chain::FrameName::KotoInstruction => ir::KOTO_INSTRUCTION,
        chain::FrameName::MamaBare => ir::MAMA_BARE,
        chain::FrameName::AndTopic => ir::AND_TOPIC,
        chain::FrameName::AdnominalProspective => FrameEnding::ADNOMINAL_PROSPECTIVE,
        chain::FrameName::AdnominalDake => FrameEnding::ADNOMINAL_DAKE,
        chain::FrameName::Nominalized => FrameEnding::NOMINALIZED,
        chain::FrameName::NominalizedEum => FrameEnding::NOMINALIZED_EUM,
        chain::FrameName::Exclamative => FrameEnding::EXCLAMATIVE,
        chain::FrameName::NounClauseBare => ir::NOUN_CLAUSE_BARE,
        chain::FrameName::NounClauseGeoAsk => ir::NOUN_CLAUSE_GEO_ASK,
        chain::FrameName::Confirm => FrameEnding::CONFIRM,
        chain::FrameName::GuessAnd => ir::GUESS_AND,
        chain::FrameName::GuessReason => ir::GUESS_REASON,
        chain::FrameName::GuessQuoteAlso => ir::GUESS_QUOTE_ALSO,
        chain::FrameName::GuessQuote => ir::GUESS_QUOTE,
        chain::FrameName::WonderAdnominal => ir::WONDER_ADNOMINAL,
        chain::FrameName::WonderGeoAdnominal => ir::WONDER_GEO_ADNOMINAL,
        chain::FrameName::GuessAdnominal => ir::GUESS_ADNOMINAL,
        chain::FrameName::GuessHago => ir::GUESS_HAGO,
        chain::FrameName::ReminderQuote => ir::REMINDER_QUOTE,
        chain::FrameName::GuessContrast => ir::GUESS_CONTRAST,
        chain::FrameName::GuessConcessive => ir::GUESS_CONCESSIVE,
        chain::FrameName::GuessGeoFinal => FrameEnding::GUESS_GEO_FINAL,
        chain::FrameName::GuessFinalT => FrameEnding::GUESS_FINAL_T,
        chain::FrameName::GuessWillFinal => FrameEnding::GUESS_WILL_FINAL,
        chain::FrameName::Request => FrameEnding::REQUEST,
        chain::FrameName::ImperativeLiterary => FrameEnding::IMPERATIVE_LITERARY,
        chain::FrameName::AskNa => FrameEnding::ASK_NA,
        chain::FrameName::NotToldQuestion => FrameEnding::NOT_TOLD_QUESTION,
        chain::FrameName::WouldBeBackground => FrameEnding::WOULD_BE_BACKGROUND,
        chain::FrameName::GuessQuoteTopic => ir::GUESS_QUOTE_TOPIC,
        chain::FrameName::GuessReasonTrail => ir::finalize(ir::GUESS_REASON),
        chain::FrameName::EmbeddedQuestionPlain => ir::EMBEDDED_QUESTION_PLAIN,
        chain::FrameName::WhetherDepending => ir::WHETHER_DEPENDING,
        chain::FrameName::CauseFinal => ir::CAUSE_FINAL,
        chain::FrameName::CauseKoso => ir::CAUSE_KOSO,
        chain::FrameName::EverMore => ir::EVER_MORE,
        chain::FrameName::AlongWith => ir::ALONG_WITH,
        chain::FrameName::EvenVolitional => ir::EVEN_VOLITIONAL,
        chain::FrameName::TokaPropositive => ir::TOKA_PROPOSITIVE,
        chain::FrameName::IntentionUntilTopic => ir::INTENTION_UNTIL_TOPIC,
        chain::FrameName::IntentionOnlyIf => ir::INTENTION_ONLY_IF,
        chain::FrameName::AlternativeTensed => ir::ALTERNATIVE_TENSED,
    }
}

fn is_inanimate_noun(noun: &Token) -> bool {
    noun.is(pos::NOUN)
        && !noun.is(pos::NOUN_PROPER_PERSON)
        && !noun.is(pos::ADVERBIAL_CAPABLE)
        && !semantic_class::has_any(
            noun.surface.as_ref(),
            &[SemClass::Person, SemClass::KotoPersonSuffix, SemClass::FormalHonorific],
        )
}

fn span_of(len: usize, polite: bool) -> ModalSpan {
    ModalSpan { len, polite, form: NecessityForm::Nakya }
}

fn zu_prohibit_tail_span(tail: &[Token]) -> Option<ModalSpan> {
    let Some((FrameEnding::PROHIBITIVE, consumed)) =
        final_particle_mood(None, tail, MoodSite::Predicate { after_verb_terminal: true })
    else {
        return None;
    };
    Some(span_of(consumed, false))
}

pub(super) fn shimo_ichidan_ra(token: &Token) -> bool {
    token.conjugation_type.is(ctype::SHIMO_ICHIDAN_RA)
}

fn token_pred_hit(pred: chain::TokenPred, token: &Token) -> bool {
    match pred {
        chain::TokenPred::ZuProhibitionHead => zu_prohibition_head(Some(token), false),
        chain::TokenPred::ZuProhibitionHeadKatakana => zu_prohibition_head(Some(token), true),
        chain::TokenPred::PassiveAux => token.is_passive_aux(),
        chain::TokenPred::EasyHardSuffix => is_easy_hard_suffix(token),
        chain::TokenPred::YoiNonIndependent => token.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "良い"),
        chain::TokenPred::DeCopulaOrCase => token.is_de_copula_or_case(),
        chain::TokenPred::DaOrDesuAux => token.is_da_or_desu_aux(),
        chain::TokenPred::TokaAdverbial => token.is_lemma(pos::ADVERBIAL_PARTICLE, "とか"),
        chain::TokenPred::ToCaseSurface => token.is_surface(pos::CASE_PARTICLE, "と"),
        chain::TokenPred::KaAdverbialLemma => token.is_lemma(pos::ADVERBIAL_PARTICLE, "か"),
        chain::TokenPred::Yoi => token.lemma.as_ref() == "良い",
        chain::TokenPred::TeDe => token.is_te_de(),
        chain::TokenPred::Bakari => super::mood::bakari_only::is_bakari(token),
        chain::TokenPred::IruVerbNonIndependent => token.is_lemma(pos::VERB_NON_INDEPENDENT, "居る"),
        chain::TokenPred::ReceiveBenefactiveLemma => token.has_receive_benefactive_lemma(),
        chain::TokenPred::NominalizerNo => is_nominalizer_no(token),
        chain::TokenPred::TakesPurposeNi => crate::transfer::lexicon::takes_purpose_ni(token),
        chain::TokenPred::TteOrTsuu => is_tte_or_tsuu(token),
        chain::TokenPred::DeCopula => token.is_de_copula(),
        chain::TokenPred::CopulaPlain => token.is_copula(CopulaForm::Plain),
        chain::TokenPred::CopulaPlainPast => token.is_copula(CopulaForm::PlainPast),
        chain::TokenPred::CopulaPolite => token.is_copula(CopulaForm::Polite),
        chain::TokenPred::TaAuxPlainTerminal => is_ta_aux_plain_terminal(token),
        chain::TokenPred::JaContracted => token.is_ja_contracted(),
        chain::TokenPred::FusedCopula => token.is_fused_copula(),
        chain::TokenPred::CopulaVolitional => token.is_copula_volitional(),
        chain::TokenPred::ShortDeshou => is_short_deshou(token),
        chain::TokenPred::SuruLemma => token.lemma.as_ref() == "為る",
        chain::TokenPred::TteAdnominalHead => {
            semantic_class::has_sym(token.lemma.sym(), SemClass::PcTokenPredHit)
        }
        chain::TokenPred::PermissionLemma => token.has_permission_lemma(),
        chain::TokenPred::PermissionOrWideLemma => token.has_permission_or_wide_lemma(),
        chain::TokenPred::OsoreruLemma => token.lemma.as_ref() == "恐れる",
        chain::TokenPred::DarouToWonderExcluded => {
            semantic_class::has_sym(token.lemma.sym(), SemClass::PcTokenPredHit2)
        }
        chain::TokenPred::DarouTteFormalNoun => {
            token.is(pos::NOUN) && semantic_class::has_sym(token.lemma.sym(), SemClass::DarouFormalNoun)
        }
        chain::TokenPred::GiveBenefactiveAux => token.is_give_benefactive_aux(),
        chain::TokenPred::ReceiveBenefactiveAux => token.is_receive_benefactive_aux(),
        chain::TokenPred::FormVolitional => token.form.is(JaForm::Volitional),
        chain::TokenPred::FormImperative => token.form.is(JaForm::Imperative),
        chain::TokenPred::FormPlainTerminal => token.form.is_plain(JaForm::Terminal),
        chain::TokenPred::FormPlainAdnominal => token.form.is_plain(JaForm::Adnominal),
        chain::TokenPred::FormTerminal => token.form.is(JaForm::Terminal),
        chain::TokenPred::FormAdnominal => token.form.is(JaForm::Adnominal),
        chain::TokenPred::FormStemContinuative => token.form.is_stem_continuative(),
        chain::TokenPred::VerbOrContractedOku => token.is(pos::VERB) || super::aspect::godan_contracted_oku(token),
        chain::TokenPred::KureruVerbNonIndependent => {
            token.is(pos::VERB_NON_INDEPENDENT) && token.lemma.as_ref() == "呉れる"
        }
        chain::TokenPred::MorauVerbNonIndependent => {
            token.is(pos::VERB_NON_INDEPENDENT) && token.lemma.as_ref() == "貰う"
        }
        chain::TokenPred::IndirectKa => {
            token.is(pos::ADVERBIAL_PARTICLE) && token.lemma.as_ref() == "か" && !token.has_wave_dash()
        }
        chain::TokenPred::NegativeNn => {
            token.is_lemma(pos::AUX_VERB, "ない")
                && token.surface.as_ref() == "ん"
                && token.conjugation_type.is(ctype::AUX_NU)
        }
        chain::TokenPred::ShiruWakaruLemma => semantic_class::has_sym(token.lemma.sym(), SemClass::PcTokenPredHit5),
        chain::TokenPred::MousuItasuLemma => {
            semantic_class::has_exact_lemma(token, SemClass::InterpMousuItasuLemma)
        }
        chain::TokenPred::ChauOrShimau => {
            token.is_lemma(pos::AUX_VERB, "ちゃう") || token.is_lemma(pos::VERB_NON_INDEPENDENT, "仕舞う")
        }
        chain::TokenPred::ChauJauAux => {
            token.is(pos::AUX_VERB)
                && semantic_class::has_exact_lemma(token, SemClass::ChauJauLemma)
        }
        chain::TokenPred::NegationMorpheme => is_negation_morpheme(token),
        chain::TokenPred::NaiPlainContinuative => {
            token.is_nai_adjective() && token.form.is_plain(crate::ja_form::JaForm::Continuative)
        }
        chain::TokenPred::PlainPredicateBefore => stage_hooks_l5d::plain_predicate_before(token),
        chain::TokenPred::NaiOrNuAux => {
            token.is(pos::AUX_VERB)
                && semantic_class::has_sense_free(&token.lemma, SemClass::NaiNuAuxLemma)
        }
        chain::TokenPred::ZuAux => token.is_lemma(pos::AUX_VERB, "ず"),
        chain::TokenPred::CopulaPolitePast => token.is_copula(CopulaForm::PolitePast),
        chain::TokenPred::TaLemma => token.is_ta_aux(),
        chain::TokenPred::DesuAux => token.is_desu_aux(),
        chain::TokenPred::SeemingHead => seeming_head(std::slice::from_ref(token), 0).is_some(),
        chain::TokenPred::DaAuxContinuative => {
            token.is_da_aux() && token.form.is(crate::ja_form::JaForm::Continuative)
        }
        chain::TokenPred::DaAuxNi => token.is_da_aux() && token.form == crate::ja_form::CForm::CONTINUATIVE_NI,
        chain::TokenPred::NaiAdjective => token.is_nai_adjective(),
        chain::TokenPred::NaiTailFollow => {
            token.is_quote_particle()
                || token.is(pos::CONJUNCTIVE_PARTICLE)
                || token.is_ta_aux()
                || token.is_lemma(pos::AUX_VERB, "たら")
        }
        chain::TokenPred::MaiOrMasuIrrealis => stage_hooks_l5d::mai_or_masu_irrealis(token),
        chain::TokenPred::AttributiveNa => token.is_plain_adnominal_da(),
        chain::TokenPred::ShireruLemma => {
            semantic_class::has_exact_lemma(token, SemClass::ShireruLemma)
        }
        chain::TokenPred::WrittenAsIs => super::nominalizer::written_as_is(token),
        chain::TokenPred::TteOnlyQuoteVerb => tte_only_quote_verb(token),
        chain::TokenPred::IuVerbLemma => token.is_say_verb(),
        chain::TokenPred::TsuuRentai => super::quote::is_tsuu_rentai(token),
        chain::TokenPred::DakeLemma => token.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ"),
        chain::TokenPred::NadoLemma => token.is_lemma(pos::ADVERBIAL_PARTICLE, "など"),
        chain::TokenPred::TameNounLemma => token.is_tame_noun(),
        chain::TokenPred::KudasaruImperative => {
            token.lemma.as_ref() == "下さる" && token.form.is(JaForm::Imperative)
        }
        chain::TokenPred::TsuuAux => token.is_tsuu_aux(),
        chain::TokenPred::AdverbialKuAdjective => {
            token.surface.ends_with('く') && (token.is(pos::ADJECTIVE) || token.is(pos::SUFFIX_ADJECTIVAL))
        }
        chain::TokenPred::ReasonHostVerb => {
            token.is(pos::VERB)
                && semantic_class::has_exact_lemma(token, SemClass::InterpReasonHostLemma)
        }
        chain::TokenPred::RequestVerb => {
            token.is(pos::VERB)
                && semantic_class::has_exact_lemma(token, SemClass::InterpRequestVerbLemma)
        }
        chain::TokenPred::TsukeruLemma => token.lemma.as_ref() == "付ける",
        chain::TokenPred::CauseTe => token.is_cause_te(),
        chain::TokenPred::TokoroYangbo => token.mark.retag == Some(crate::token::RetagMark::TokoroYangbo),
        chain::TokenPred::ConjunctiveBa => token.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば"),
        chain::TokenPred::IkuKuruVerb => {
            token.is(pos::VERB)
                && semantic_class::has_sense_free(&token.lemma, SemClass::PcTryDirectional)
        }
        chain::TokenPred::ReruAux => token.is_lemma(pos::AUX_VERB, "れる"),
        chain::TokenPred::ShimoIchidanConjugation => token.conjugation_type.is(ctype::SHIMO_ICHIDAN),
        chain::TokenPred::CausativeAux => token.is_causative_aux(),
        chain::TokenPred::KureOrMoraiLemma => {
            semantic_class::has_exact_lemma(token, SemClass::KureMoraiLemma)
        }
        chain::TokenPred::FormIrrealis => token.form.is(JaForm::Irrealis),
        chain::TokenPred::FormContinuative => token.form.is(JaForm::Continuative),
        chain::TokenPred::SurfaceStartsN => token.surface.starts_with('ん'),
        chain::TokenPred::OmissionVariant => token.form.variant == crate::ja_form::FormVariant::Omission,
        chain::TokenPred::LemmaBaseAbandon => {
            semantic_class::has_base(&token.lemma, SemClass::InterpAbandonLemma)
        }
        chain::TokenPred::VoiceAux => token.has_voice_lemma(),
        chain::TokenPred::FormConditional => token.form.is(crate::ja_form::JaForm::Conditional),
        chain::TokenPred::IntransitiveForRareru => head_is_intransitive_for_rareru(Some(token)),
        chain::TokenPred::ShimoIchidanRa => shimo_ichidan_ra(token),
        chain::TokenPred::NegativeAux => is_negative_aux(token),
    }
}

mirror_enum!(fn focus(chain::Focus => Particle) { Topic, Also, EvenRado, EvenJocha, Subject, Until });

fn ji_josa(value: chain::JiParticle) -> &'static str {
    match value {
        chain::JiParticle::Topic => "는",
        chain::JiParticle::Also => "도",
    }
}

mirror_enum!(fn sem_class(chain::SemanticClass => SemClass) {
    IntentionFollow, ThinkFollow, ThinkFollowFeel
});

fn rule_const(value: chain::RuleConst) -> &'static str {
    match value {
        chain::RuleConst::Progressive => RULE_PROGRESSIVE,
        chain::RuleConst::Desiderative => RULE_DESIDERATIVE,
        chain::RuleConst::Negative => RULE_NEGATIVE,
        chain::RuleConst::LexicalNegation => RULE_LEXICAL_NEGATION,
    }
}

fn compare(left: usize, cmp: chain::Cmp, right: usize) -> bool {
    match cmp {
        chain::Cmp::Eq => left == right,
        chain::Cmp::Ne => left != right,
        chain::Cmp::Lt => left < right,
        chain::Cmp::Le => left <= right,
        chain::Cmp::Gt => left > right,
        chain::Cmp::Ge => left >= right,
    }
}

#[inline]
pub fn atom_hit(atom: &AtomIR, token: &Token) -> bool {
    crate::transfer::table_eval::atom_hit(atom, Some(token))
}

#[inline]
fn token_hit(cond: &CondIR, token: &Token) -> bool {
    crate::transfer::table_eval::cond_hit(cond, Some(token))
}

impl Run<'_, '_> {
    fn may_match(&self, branch: usize) -> bool {
        self.branches.is_none_or(|filter| filter.may_match(branch))
    }

    fn body(&mut self, body: &chain::Body) -> Proposal {
        for stmt in body.pre {
            let proceeds = match stmt {
                chain::Stmt::Bind(pattern) => self.matches(pattern),
                chain::Stmt::When(cond) => self.holds(cond),
                chain::Stmt::Let(binding) => self.bind(binding),
            };
            if !proceeds {
                return Proposal::NoMatch;
            }
        }
        match &body.rest {
            chain::Rest::Direct(outcome) => {
                let proposal = self.outcome(outcome);
                self.record_site(ChainSite::Direct, is_claim(&proposal));
                proposal
            }
            chain::Rest::Cases(arms) => self.cases(arms),
            chain::Rest::Stages(stages) => self.stages(stages),
        }
    }

    fn record_site(&self, site: ChainSite<'_>, claimed: bool) {
        if let Some(group) = self.group {
            stage_counts::record(stage_counts::CHAIN_SITE, || format!("{group}/{site}"), claimed);
        }
    }

    fn mark(&self) -> Mark {
        Mark {
            stems: self.stems.len(),
            bools: self.bools.len(),
            compounds: self.compound_starts.len(),
            spans: self.spans.len(),
            inflections: self.inflections.len(),
        }
    }

    fn rewind(&mut self, mark: Mark) {
        self.stems.truncate(mark.stems);
        self.bools.truncate(mark.bools);
        self.compound_starts.truncate(mark.compounds);
        self.spans.truncate(mark.spans);
        self.inflections.truncate(mark.inflections);
    }

    fn stages(&mut self, stages: &[chain::Stage]) -> Proposal {
        let mark = self.mark();
        for (index, stage) in stages.iter().enumerate() {
            if !self.may_match(index) {
                continue;
            }
            let claimed = self.stage(stage);
            let hit = claimed.as_ref().is_some_and(is_claim);
            self.record_site(ChainSite::Stage { index, name: stage.name }, hit);
            if let Some(proposal) = claimed {
                return proposal;
            }
            self.rewind(mark);
        }
        Proposal::NoMatch
    }

    fn admits(&mut self, stage: &chain::Stage) -> bool {
        if !self.matches(&stage.pattern) {
            return false;
        }
        for step in stage.steps {
            let proceeds = match step {
                chain::Stmt::When(cond) => self.holds(cond),
                chain::Stmt::Let(binding) => self.bind(binding),
                chain::Stmt::Bind(pattern) => self.matches(pattern),
            };
            if !proceeds {
                return false;
            }
        }
        true
    }

    fn stage(&mut self, stage: &chain::Stage) -> Option<Proposal> {
        if !self.admits(stage) {
            return None;
        }
        self.claim(&stage.result)
    }

    fn claim(&mut self, outcome: &chain::Outcome) -> Option<Proposal> {
        match outcome {
            chain::Outcome::Pass => None,
            chain::Outcome::Try(function) => self.call_stage(*function),
            chain::Outcome::Frame(slot) => {
                super::construction_frame::construction_frame_table(self.state, self.input, *slot)
            }
            chain::Outcome::If(branch) => {
                let region = if self.holds(&branch.cond) { &branch.then } else { &branch.otherwise };
                if !region.lets.iter().all(|binding| self.bind(binding)) {
                    return None;
                }
                self.claim(&region.result)
            }
            other => Some(self.outcome(other)),
        }
    }

    fn call_stage(&self, function: chain::StageFn) -> Option<Proposal> {
        match function {
            chain::StageFn::HeadNominalIdiomTail => super::head_janai::head_idiom_tail(self.state, self.input),
            construction @ (chain::StageFn::ConstructionObligation
            | chain::StageFn::ConstructionObligation2
            | chain::StageFn::ConstructionProhibition
            | chain::StageFn::ConstructionYamuWoEru
            | chain::StageFn::ConstructionKotoExistence
            | chain::StageFn::ConstructionNiIkuKuru
            | chain::StageFn::ConstructionShikaNai
            | chain::StageFn::ConstructionAdjectiveKuHaNai
            | chain::StageFn::ConstructionPermission
            | chain::StageFn::ConstructionChaiNaiIru
            | chain::StageFn::ConstructionChaiNaiChau
            | chain::StageFn::ConstructionAppearanceNiNaru
            | chain::StageFn::ConstructionAppearance) => {
                super::modal::construction_stage(construction, self.state, self.input)
            }
            chain::StageFn::HeadNominalTokaPhraseStem => {
                super::head_janai::head_toka_phrase_stem(self.state, self.input)
            }
            chain::StageFn::HeadNominalJaTailGeneral => super::head_janai::ja_tail_general(self.state, self.input),
            chain::StageFn::BareKamoTail => super::stage_hooks_l5d::bare_kamo_tail(self.state, self.input),
            chain::StageFn::DakeKamoShape => super::stage_hooks_l5d::dake_kamo_shape(self.state, self.input),
            chain::StageFn::ProgressiveHonorificOra => {
                self.prog_facts().map(|_| super::aspect::honorific_ora_passive(self.state, self.input))
            }
            chain::StageFn::ProgressivePerfectNegation => self
                .prog_facts()
                .and_then(|facts| super::aspect::perfect_negation_proposal(self.state, self.input, facts)),
            chain::StageFn::TeAuxBenefactiveDemand => {
                self.te_read().and_then(|read| super::aspect::benefactive_demand_proposal(&read))
            }
            chain::StageFn::TeAuxKurePlainQuestion => {
                self.te_read().and_then(|read| super::aspect::kure_plain_question_proposal(&read))
            }
            chain::StageFn::TeAuxBenefactiveFinal => {
                self.te_read().and_then(|read| te_auxiliary::benefactive_final_proposal(&read))
            }
            chain::StageFn::DarouToQuote => super::mood::darou_confirm::to_quote_proposal(self.state, self.input),
            chain::StageFn::DarouQuoteWidened => {
                super::mood::darou_confirm::quote_widened_proposal(self.state, self.input)
            }
            chain::StageFn::TeKaraCopulaTail => super::te_aux::kara_tail::copula_tail_proposal(self.state, self.input),
            chain::StageFn::ConnectiveRequestTe => super::aspect::request_te(self.state, self.input),
            connective @ (chain::StageFn::ConnectiveBenefactiveArigatou
            | chain::StageFn::ConnectiveTeEmotionFollows
            | chain::StageFn::ConnectiveTeAdjectiveNegativePotential
            | chain::StageFn::ConnectiveNaruResultTo
            | chain::StageFn::ConnectiveCauseTe
            | chain::StageFn::ConnectiveTokoroYangbo
            | chain::StageFn::ConnectiveMikaneru
            | chain::StageFn::ConnectiveIkuKuruHead
            | chain::StageFn::ConnectiveTeStateChange
            | chain::StageFn::ConnectiveDamatteAdverb
            | chain::StageFn::ConnectiveTeMotionHead
            | chain::StageFn::ConnectiveBaYokatta
            | chain::StageFn::ConnectivePastNdeReason
            | chain::StageFn::ConnectiveAndTeHada) => {
                Some(super::closing::match_connective_from_rung(connective, self.state, self.input))
            }
            tail @ (chain::StageFn::ConnectiveTailBaTo
            | chain::StageFn::ConnectiveTailTe
            | chain::StageFn::ConnectiveTailTeMo
            | chain::StageFn::ConnectiveTailNegTomoDesu
            | chain::StageFn::ConnectiveTailTeMoDesu
            | chain::StageFn::ConnectiveTailTeKa
            | chain::StageFn::ConnectiveTailTeToka
            | chain::StageFn::ConnectiveTailTariTokaTopic
            | chain::StageFn::ConnectiveTailTariNo
            | chain::StageFn::ConnectiveTailTariGa
            | chain::StageFn::ConnectiveTailHost) => {
                super::closing::connective_tail_stage_proposal(tail, self.state, self.input)
            }
            chain::StageFn::QuoteTailPermission
            | chain::StageFn::QuoteTailObligationTte
            | chain::StageFn::QuoteTailDaTo
            | chain::StageFn::QuoteTailWonderToTopic
            | chain::StageFn::QuoteTailScan => {
                super::tail::quote_tail_stage_proposal(function, self.state, self.input)
            }
            chain::StageFn::SeemingAdverbial => {
                Some(super::tail::seeming_adverbial_claim(self.state, self.input))
            }
            chain::StageFn::QuoteExtendedKaToka
            | chain::StageFn::QuoteExtendedTokaVolitional
            | chain::StageFn::QuoteExtendedToka
            | chain::StageFn::QuoteExtendedTokaEven
            | chain::StageFn::QuoteExtendedFocus => {
                super::tail::quote_extended_stage_proposal(function, self.state, self.input)
            }
            chain::StageFn::WithoutDoing => without_doing_claim(self.state, self.input),
            chain::StageFn::FinalParticleSahenWillNe
            | chain::StageFn::FinalParticleShitsureiNe
            | chain::StageFn::FinalParticleHonorificWonder
            | chain::StageFn::FinalParticleSoftCommand
            | chain::StageFn::FinalParticleRhetoricalKa
            | chain::StageFn::FinalParticleJanTte
            | chain::StageFn::FinalParticleNounClauseBare
            | chain::StageFn::FinalParticleNekoI
            | chain::StageFn::FinalParticleMood => final_particle_stage_proposal(function, self.state, self.input),
            noun_clause @ (chain::StageFn::NounClauseRenyouDeMoSuru
            | chain::StageFn::NounClauseVoiceGiParticle
            | chain::StageFn::NounClauseNegated
            | chain::StageFn::NounClauseYori
            | chain::StageFn::NounClauseRenyouTopic
            | chain::StageFn::NounClauseKanaNameTopic
            | chain::StageFn::NounClauseMoContrast
            | chain::StageFn::NounClauseNounClause) => {
                super::closing::noun_clause_stage_proposal(noun_clause, self.state, self.input)
            }
            bakari @ (chain::StageFn::BakariOnlyTopic
            | chain::StageFn::BakariOnlyNotThat
            | chain::StageFn::BakariOnlyGuess
            | chain::StageFn::BakariOnlyCondition
            | chain::StageFn::BakariOnlyPast
            | chain::StageFn::BakariOnlyPlain) => {
                super::mood::bakari_only::bakari_stage(bakari, self.state, self.input)
            }
            explanation @ (chain::StageFn::ExplanationNoProhibitiveNJanai
            | chain::StageFn::ExplanationNoKaQuestion
            | chain::StageFn::ExplanationNoNiTteQuote
            | chain::StageFn::ExplanationNoDeWaWonder
            | chain::StageFn::ExplanationNoJaTopic
            | chain::StageFn::ExplanationNoNounClauseParticle
            | chain::StageFn::ExplanationNoNounClauseTail
            | chain::StageFn::ExplanationNoKamoConjecture
            | chain::StageFn::ExplanationNoPastNominalRecall
            | chain::StageFn::ExplanationNoDattaTa
            | chain::StageFn::ExplanationNoTail
            | chain::StageFn::ExplanationNoDattaGeoNegative
            | chain::StageFn::ExplanationNoDattaRegretRecall
            | chain::StageFn::ExplanationTeruDa) => {
                super::tail::explanation_no_stage_proposal(explanation, self.state, self.input)
            }
            chain::StageFn::ItadakiPotentialNegativeQuestion => {
                super::modal::itadaki_potential_negative_question_stage(self.state, self.input)
            }
            tsuu @ (chain::StageFn::QuoteTsuuAdnominalKa
            | chain::StageFn::QuoteTsuuWonderTteKa
            | chain::StageFn::QuoteTsuuWonderKaNa
            | chain::StageFn::QuoteTsuuQuoteKa
            | chain::StageFn::QuoteTsuuSingle) => super::modal::quote_tsuu_stage(tsuu, self.state, self.input),
            koto @ (chain::StageFn::KotoExperienceCompletion
            | chain::StageFn::KotoExperienceProgressive
            | chain::StageFn::KotoExperiencePreparative
            | chain::StageFn::KotoExperienceCompletionTe
            | chain::StageFn::KotoExperienceProgressiveTe
            | chain::StageFn::KotoExperiencePreparativeTe
            | chain::StageFn::KotoExperiencePast
            | chain::StageFn::KotoExperienceNegation) => {
                super::modal::koto_experience_stage(koto, self.state, self.input)
            }
            chain::StageFn::ConstructionNakuHaNai => {
                super::modal::construction_naku_ha_nai(self.state, self.input)
            }
            chain::StageFn::ConstructionNakuMoNai => {
                super::modal::construction_naku_mo_nai(self.state, self.input)
            }
            chain::StageFn::ReminderJanaiZuNotThat => {
                super::mood::reminder_janai::zu_not_that_proposal(self.state, self.input)
            }
            chain::StageFn::ReminderJanaiReminder => {
                super::mood::reminder_janai::reminder_proposal(self.state, self.input)
            }
            chain::StageFn::AppearanceTailCopula => {
                super::tail::appearance_tail_copula(self.state, self.input)
            }
            voice_fn @ (chain::StageFn::VoiceHonorificReru
            | chain::StageFn::VoiceReruIuTai
            | chain::StageFn::VoiceSayPassive
            | chain::StageFn::VoicePassive
            | chain::StageFn::VoicePassiveMarked
            | chain::StageFn::VoicePassiveBeforeAuxiliary
            | chain::StageFn::VoicePassiveAdnominalPast
            | chain::StageFn::VoicePassiveBeforeNagara
            | chain::StageFn::VoicePassiveAgentNi
            | chain::StageFn::VoiceCausativePassiveAgent
            | chain::StageFn::VoicePassiveByClause
            | chain::StageFn::VoicePotentialAdnominal
            | chain::StageFn::VoiceResultComplement) => super::voice::voice_stage(voice_fn, self.state, self.input),
            adnominal @ (chain::StageFn::AdnominalRenyouGenitive
            | chain::StageFn::AdnominalTeDemo
            | chain::StageFn::AdnominalAfterDoingQuoteDa
            | chain::StageFn::AdnominalAfterDoingQuote
            | chain::StageFn::AdnominalTeNoNoun
            | chain::StageFn::AdnominalKaraKoso
            | chain::StageFn::AdnominalUntil
            | chain::StageFn::AdnominalDegreeCondition
            | chain::StageFn::AdnominalPurposeQuote
            | chain::StageFn::AdnominalTteMisc
            | chain::StageFn::AdnominalNadoQuote
            | chain::StageFn::AdnominalToNo
            | chain::StageFn::AdnominalDakeBenefit
            | chain::StageFn::AdnominalDakeQuote
            | chain::StageFn::AdnominalBakariKara
            | chain::StageFn::AdnominalCopulaHead
            | chain::StageFn::AdnominalDakeEtc
            | chain::StageFn::AdnominalDakeTail
            | chain::StageFn::AdnominalParticleRun) => adnominal_stage_proposal(adnominal, self.state, self.input),
        }
    }

    fn cases(&mut self, arms: &[chain::Arm]) -> Proposal {
        for (index, arm) in arms.iter().enumerate() {
            if !self.may_match(index) {
                continue;
            }
            let chosen = self.matches(&arm.pattern) && arm.guards.iter().all(|guard| self.holds(guard));
            let proposal = chosen.then(|| self.arm_result(arm));
            let hit = proposal.as_ref().is_some_and(is_claim);
            self.record_site(ChainSite::Case(index), hit);
            if let Some(proposal) = proposal {
                return proposal;
            }
        }
        Proposal::NoMatch
    }

    fn arm_result(&mut self, arm: &chain::Arm) -> Proposal {
        if !arm.lets.iter().all(|binding| self.bind(binding)) {
            return Proposal::NoMatch;
        }
        self.outcome(&arm.result)
    }

    fn cursor_plus(&self, offset: usize) -> Option<usize> {
        self.state.cursor.checked_add(offset)
    }

    fn window(&self, offset: usize) -> Option<&[Token]> {
        self.cursor_plus(offset).and_then(|from| self.input.tokens.get(from..))
    }

    fn window_host(&self, offset: usize) -> Option<&Token> {
        self.cursor_plus(offset).and_then(|at| last_token_before(self.input, at))
    }

    fn matches(&self, pattern: &chain::Pattern) -> bool {
        self.window(pattern.from)
            .is_some_and(|window| if pattern.rest { window.len() >= pattern.items } else { window.len() == pattern.items })
    }

    fn bind(&mut self, binding: &chain::Let) -> bool {
        match binding {
            chain::Let::Stem(op) => self.stems.push(LocalStem::Deferred(*op, OnceCell::new())),
            chain::Let::Bool(cond) => {
                let value = self.holds(cond);
                self.bools.push(value);
            }
            chain::Let::CompoundTail => {
                let Some(ConstructionMatch { op: ConstructionOp::CompoundTail(_), tail, .. }) = self.input.construction
                else {
                    return false;
                };
                self.compound_starts.push(tail.start);
            }
            chain::Let::Hook(hook) => return self.run_hook(hook),
        }
        true
    }

    fn run_hook(&mut self, hook: &chain::Hook) -> bool {
        match hook {
            chain::Hook::DemandBase { window } => {
                let demand = demand_stem_within(self.state, self.input, *window);
                self.stems.push(LocalStem::Ready(demand.unwrap_or_else(|| self.state.stem.clone())));
            }
            chain::Hook::ModalSpan(query) => {
                let Some(span) = self.modal_span(query) else {
                    return false;
                };
                self.spans.push(span);
            }
            chain::Hook::TeAux => {
                let Some(facts) = self.te_facts() else {
                    return false;
                };
                let len = facts.consumed;
                self.spans.push(span_of(len, false));
            }
            chain::Hook::TeAuxStem => {
                let Some(facts) = self.te_facts() else {
                    return false;
                };
                let stem = facts.stem.clone();
                self.stems.push(LocalStem::Ready(stem));
            }
            chain::Hook::IndirectHead => {
                let Some(len) = stage_hooks_l5c::indirect_head_len(self.state, self.input) else {
                    return false;
                };
                self.spans.push(span_of(len, false));
            }
            chain::Hook::Progressive => {
                let Some(facts) = self.prog_facts() else {
                    return false;
                };
                let len = facts.consumed;
                self.spans.push(span_of(len, false));
            }
            chain::Hook::Inflection(function) => {
                let found = stage_hooks::inflection_of(*function, self.state, self.input);
                let Some(inflection) = found else {
                    return false;
                };
                self.inflections.push(inflection);
            }
        }
        true
    }

    fn site(&self) -> SiteCtx<'_, '_> {
        SiteCtx::new(self.state, self.input, &self.facts)
    }

    fn aspect_host(&self) -> &[Token] {
        aspect_host_token(self.input.tokens, self.state.cursor)
            .or(self.input.honored_verb.as_ref())
            .map_or(self.input.content, std::slice::from_ref)
    }

    fn prog_facts(&self) -> Option<&ProgressiveFacts> {
        self.site().progressive()
    }

    fn prog_fact(&self, read: impl FnOnce(&ProgressiveFacts) -> bool) -> bool {
        self.prog_facts().is_some_and(read)
    }

    fn te_facts(&self) -> Option<&AuxMatch> {
        self.site().te_aux()
    }

    fn te_read(&self) -> Option<TeAuxRead<'_>> {
        self.site().te_read()
    }

    fn te_fact(&self, read_flag: impl FnOnce(&TeAuxRead<'_>) -> bool) -> bool {
        self.te_read().is_some_and(|read| read_flag(&read))
    }

    fn subject_token(&self, on: chain::Subject) -> Option<&Token> {
        let tokens = self.input.tokens;
        let cursor = self.state.cursor;
        match on {
            chain::Subject::ContentLast => self.input.content.last(),
            chain::Subject::ContentSecondLast => {
                self.input.content.len().checked_sub(2).and_then(|index| self.input.content.get(index))
            }
            chain::Subject::HeadSingle => self.input.head_single_token,
            chain::Subject::PrevContentLast => self.input.ctx.previous_content_last_token,
            chain::Subject::PrevNominalGaContentLast => self.input.ctx.prev.previous_nominal_ga_content_last_token,
            chain::Subject::NextContentFirst => self.input.ctx.next.content_first_token,
            chain::Subject::NextContentLast => self.input.ctx.next.content_last_token,
            chain::Subject::NextFunctionFirst => self.input.ctx.next.function_first_token,
            chain::Subject::PrevOrContentLast => {
                cursor.checked_sub(1).and_then(|index| tokens.get(index)).or_else(|| self.input.content.last())
            }
            chain::Subject::AspectHost => self.aspect_host().last(),
            chain::Subject::At(offset) | chain::Subject::After(offset) => {
                token_at(tokens, cursor, offset)
            }
            chain::Subject::Before(count) => cursor.checked_sub(count).and_then(|index| tokens.get(index)),
            chain::Subject::AtSpanEnd { slot, back } => {
                span_end(cursor, self.spans[slot].len, back).and_then(|index| tokens.get(index))
            }
            chain::Subject::AfterSpan { slot, ahead } => {
                token_at(tokens, cursor, self.spans[slot].len.checked_add(ahead)?)
            }
            chain::Subject::NextNextContentFirst => self.input.ctx.next.next_next_content_first_token,
            chain::Subject::All(_) | chain::Subject::Any(_) => None,
        }
    }

    fn modal_span(&self, query: &chain::ModalQuery) -> Option<ModalSpan> {
        let tail = self.window(query.slice)?;
        let host = self.window_host(query.slice);
        match query.kind {
            chain::ModalKind::Obligation2 => match_obligation2(tail, host),
            chain::ModalKind::ZuProhibitTail => zu_prohibit_tail_span(tail),
            chain::ModalKind::ElidedMoveTail => is_elided_move_tail(tail).then(|| span_of(tail.len(), false)),
            chain::ModalKind::ObligationNegHead => {
                stage_hooks::obligation_neg_head(tail, false).map(|(len, polite)| span_of(len, polite))
            }
            chain::ModalKind::ObligationNegHeadPast => {
                stage_hooks::obligation_neg_head(tail, true).map(|(len, polite)| span_of(len, polite))
            }
            chain::ModalKind::ReminderNegation => {
                reminder_negation_shape(tail).map(|shape| span_of(shape.head_len, shape.polite))
            }
        }
    }

    fn stem_of(&self, source: chain::StemRef) -> &Stem {
        match source {
            chain::StemRef::Current => &self.state.stem,
            chain::StemRef::Local(slot) => match &self.stems[slot] {
                LocalStem::Ready(stem) => stem,
                LocalStem::Deferred(op, stem) => stem.get_or_init(|| self.stem_op(op)),
            },
        }
    }

    fn stem_op(&self, op: &chain::StemOp) -> Stem {
        match op {
            chain::StemOp::Negate(base) => negate_stem_layered(self.stem_of(*base)),
            chain::StemOp::Baked => self.state.baked_stem(),
            chain::StemOp::Potential(base) => potential_stem(self.stem_of(*base)),
            chain::StemOp::Past(base) => self.stem_of(*base).past(),
            chain::StemOp::Same(base) => self.stem_of(*base).clone(),
            chain::StemOp::Prefix { base, text } => self.stem_of(*base).with_prefix(text),
            chain::StemOp::Call(function, base) => self.stem_call(*function, self.stem_of(*base)),
            chain::StemOp::Select { when, then, otherwise } => {
                self.stem_op(if self.holds(when) { then } else { otherwise })
            }
            chain::StemOp::Literal { text, kind, regular: true } => Stem::regular(*text, pred_kind(*kind)),
            chain::StemOp::Literal { text, kind, regular: false } => Stem::new(*text, pred_kind(*kind)),
            chain::StemOp::Layer { base, regular, layer, closed, inherit, lexical_negated, asks } => {
                let base = self.stem_of(*base);
                let layer = self.layer(layer, base);
                let layer = if *asks { layer.asking() } else { layer };
                let stem = if *regular { Stem::layered_regular(base, layer) } else { Stem::layered(base, layer) };
                let stem = if *closed { stem.with_closed() } else { stem };
                let stem = if *inherit { stem.inherit_source(base) } else { stem };
                if *lexical_negated { stem.lexical_negated(KNOW_LEMMA) } else { stem }
            }
        }
    }

    fn stem_call(&self, function: chain::StemFn, base: &Stem) -> Stem {
        match function {
            chain::StemFn::ConsequenceGeDoe => {
                Stem::layered(base, Layer::passive(PassiveForm::GeDoe, Join::Go, "게 되"))
            }
            chain::StemFn::WithoutPotential => super::aspect::potential_base_or_same(base),
            chain::StemFn::KureCasual => stage_hooks::kure_casual_stem(self.state, self.input),
            chain::StemFn::KurePolite => stage_hooks::kure_polite_stem(self.state),
            chain::StemFn::LexicalNegationMoreu => {
                lexical_negation_stem(base, UnknownStem::Moreu).unwrap_or_else(|| base.clone())
            }
            chain::StemFn::LexicalNegationMoreugess => {
                lexical_negation_stem(base, UnknownStem::Moreugess).unwrap_or_else(|| base.clone())
            }
            chain::StemFn::NegateJi => stage_hooks_l5d::negate_ji_layer(base),
            chain::StemFn::ZuPotentialConnective => {
                zu_potential_connective_stem(self.state, self.input).unwrap_or_else(|| base.clone())
            }
            chain::StemFn::Passive => voice_passive_stem(base, self.input),
            chain::StemFn::PassiveByContent => voice_passive_by_content_stem(base, self.input),
            chain::StemFn::Causative => voice_causative_stem(base, self.input),
            chain::StemFn::CausativeLexical => causative_lexical_stem(base, self.input),
            chain::StemFn::CausativePassiveLexical => causative_passive_lexical_stem(base, self.input),
            chain::StemFn::CompelledBecome => compelled_stem(base, self.input, self.state),
            chain::StemFn::EasyHard => match self.input.tokens.get(self.state.cursor) {
                Some(suffix) => super::modal::easy_hard_stem(base, suffix),
                None => base.clone(),
            },
            chain::StemFn::TeRequestDemand => {
                if let Some(giver) = base.text.strip_suffix('주') {
                    Stem::layered_text_over(
                        base,
                        giver.trim_end(),
                        PredKind::Action,
                        Layer::phrase(Join::Text, " 달라", PredKind::Action),
                    )
                } else if base.text == "놔 두" {
                    Stem::new("놔 달라", PredKind::Action).derived_from(base)
                } else {
                    Stem::layered(base, Layer::phrase(Join::A, " 달라", PredKind::Action))
                }
            }
            chain::StemFn::ProgressiveCarried {
                passive_open,
                potential_dropped,
                potential_base,
                consequence_state,
                sahen_ready,
                surface_past,
                ta_follows,
                stative_ready,
                keeps,
                completive_past,
                collocation_ready,
                naru_ready,
                result_ready,
                colloquial,
                contained,
                plain_present,
                imperative_homograph,
            } => {
                let lets = CarriedLets {
                    passive_open: self.bools[passive_open.0],
                    potential_dropped: self.bools[potential_dropped.0],
                    potential_base: self.stem_of(potential_base),
                    consequence_state: self.bools[consequence_state.0],
                    sahen_ready: self.bools[sahen_ready.0],
                    surface_past: self.bools[surface_past.0],
                    ta_follows: self.bools[ta_follows.0],
                    stative_ready: self.bools[stative_ready.0],
                    keeps: self.bools[keeps.0],
                    completive_past: self.bools[completive_past.0],
                    collocation_ready: self.bools[collocation_ready.0],
                    naru_ready: self.bools[naru_ready.0],
                    result_ready: self.bools[result_ready.0],
                    colloquial: self.bools[colloquial.0],
                    contained: self.bools[contained.0],
                    plain_present: self.bools[plain_present.0],
                    imperative_homograph: self.bools[imperative_homograph.0],
                };
                super::aspect::progressive_carried(self.state, self.input, &lets)
            }
        }
    }

    fn join(&self, value: chain::Join) -> Join {
        match value {
            chain::Join::A => Join::A,
            chain::Join::Go => Join::Go,
            chain::Join::Eu => Join::Eu,
            chain::Join::Text => Join::Text,
            chain::Join::Quote(slot) => Join::Quote { past: self.bools[slot] },
            chain::Join::Adnominal(slot) => Join::Adnominal { past: self.bools[slot] },
            chain::Join::AdnominalNonPast => Join::Adnominal { past: false },
        }
    }

    fn layer(&self, spec: &chain::LayerSpec, base: &Stem) -> Layer {
        match *spec {
            chain::LayerSpec::Permission => Layer::permission(),
            chain::LayerSpec::Appearance { join } => seems_layer(self.join(join)),
            chain::LayerSpec::AppearanceLooks { join } => appearance_sou_layer(base, self.join(join)),
            chain::LayerSpec::Necessity { row, form } => necessity_layer_at(row, form),
            chain::LayerSpec::Ability { row } => ability_layer_at(row),
            chain::LayerSpec::Conjecture { row } => conjecture_layer_at(row),
            chain::LayerSpec::Phrase { join, text, kind } => Layer::phrase(self.join(join), text, pred_kind(kind)),
            chain::LayerSpec::PhraseSameKind { join, text } => {
                Layer::phrase(self.join(join), text, self.state.stem.kind)
            }
            chain::LayerSpec::KotoExistence { join, text, kind } => {
                Layer::new(LayerOp::KotoExistence, self.join(join), text, pred_kind(kind))
            }
            chain::LayerSpec::ExistencePhrase { join, text } => Layer::existence_phrase(self.join(join), text),
            chain::LayerSpec::Guess { join, kind } => Layer::guess(self.join(join), pred_kind(kind)),
            chain::LayerSpec::Progressive => Layer::progressive(),
            chain::LayerSpec::Desire { row } => desire_layer_at(row),
            chain::LayerSpec::PhraseAs { op, join, text, kind } => {
                let phrase = Layer::phrase(self.join(join), text, pred_kind(kind));
                match op {
                    chain::PhraseOp::Permission => phrase.with_pred(PredOp::Permission),
                    chain::PhraseOp::NegateCopula => phrase.with_pred(PredOp::Negate(NegKind::Copula)),
                    chain::PhraseOp::Guess => phrase.with_op(LayerOp::Guess),
                }
            }
            chain::LayerSpec::Become { join, text, kind } => {
                Layer::new(LayerOp::Become, self.join(join), text, pred_kind(kind))
            }
            chain::LayerSpec::NegateCopula { join, text, kind } => {
                Layer::new(LayerOp::Negate(NegKind::Copula), self.join(join), text, pred_kind(kind))
            }
            chain::LayerSpec::Honorific { join, text } => Layer::honorific(self.join(join), text),
            chain::LayerSpec::TeAux { kind } => Layer::te_aux(match kind {
                chain::TeAuxName::Completive => TeAuxKind::Completive,
            }),
        }
    }

    fn kara_reading(&self) -> KaraReading {
        let cursor = self.state.cursor;
        self.input
            .tokens
            .get(cursor)
            .zip(function_index(self.input, cursor, 0))
            .map_or(KaraReading::Open, |(particle, at)| self.input.ctx.kara.reading(particle, at))
    }

    fn flag(&self, flag: chain::Flag) -> bool {
        match flag {
            chain::Flag::KaraAnnounces => self.kara_reading() == KaraReading::Announces,
            chain::Flag::KaraExplains => self.kara_reading() == KaraReading::Explains,
            chain::Flag::HeadIsPotentialLike => self.state.head_is_potential_like,
            chain::Flag::CompletedPending => self.state.tense.completed_pending(),
            chain::Flag::PhraseStem => self.input.ctx.phrase_stem,
            chain::Flag::Polite => self.state.polite,
            chain::Flag::NextIsFinal => self.input.ctx.next.is_final(),
            chain::Flag::NextOpensAside => self.input.ctx.next.opens_aside(),
            chain::Flag::NextIsComma => self.input.ctx.next.is_comma(),
            chain::Flag::NextIsQuestionPunct => self.input.ctx.next.is_question_punct(),
            chain::Flag::NextHeadIsNominal => self.input.ctx.next.head_is_nominal,
            chain::Flag::NextLicensesTteQuote => self.input.ctx.next.quote.licenses_tte_quote(),
            chain::Flag::NextEllipsisOnly => self.input.ctx.next.punct.ellipsis_only_next,
            chain::Flag::ClosesOrComma => self.input.closes_or_comma(),
            chain::Flag::InvocationInLine => self.input.ctx.scope.invocation_in_line(),
            chain::Flag::AllowBareCopula => self.state.allow_bare_copula,
            chain::Flag::StemOuterIsGyeot => self.state.stem.outer_is_gyeot(),
            chain::Flag::NextIsPredicate => self.input.ctx.next.kind() == Some(BunsetsuKind::Predicate),
            chain::Flag::ConstructionIsPermissionDe => self
                .input
                .construction
                .is_some_and(|record| matches!(record.op, ConstructionOp::PermissionDe { .. })),
            chain::Flag::StemOuterIsBenefactiveHonorific => self.state.stem.outer_is_benefactive_honorific(),
            chain::Flag::StemOuterIsCausativeMarker => self.state.stem.outer_is_causative_marker(),
            chain::Flag::StemOuterIsHonorific => self.state.stem.outer_op() == Some(PredOp::Honorific),
            chain::Flag::PrevNominalGaInanimate => {
                self.input.ctx.prev.previous_nominal_ga_content_last_token.is_some_and(is_inanimate_noun)
            }
            chain::Flag::StemOuterIsResultative => self.state.stem.outer_op() == Some(PredOp::Resultative),
            chain::Flag::PrevHasNominalGa => self.input.ctx.prev.previous_nominal_ga_content_last_token.is_some(),
            chain::Flag::PrevNominalTo => self.input.ctx.prev.previous_nominal_to(),
            chain::Flag::PrevNominalMo => self.input.ctx.prev.previous_nominal_mo(),
            chain::Flag::PrevEndsKotoNi => self
                .input
                .ctx
                .prev
                .previous_ni_content()
                .is_some_and(|content| content.last().is_some_and(|noun| noun.lemma.as_ref() == "事")),
            chain::Flag::PrevPotentialTari => self.input.ctx.prev.previous_potential_tari(),
            chain::Flag::NextWhClauseBefore => self.input.ctx.next.sentence.wh_clause_before,
            chain::Flag::ClosesCommaOrBracket => self.input.closes_comma_or_bracket(),
            chain::Flag::NextLaterPredicateIsMoveVerb => self.input.ctx.next.later_predicate_is_move_verb(),
            chain::Flag::NextAttemptBreaksAhead => self.input.ctx.next.attempt_breaks_ahead(),
            chain::Flag::NextTeWaRepeats => self.input.ctx.next.te_wa_repeats(),
            chain::Flag::NextDestinationEndsClause => self.input.ctx.next.destination_ends_clause(),
            chain::Flag::NextNextIsNominal => self.input.ctx.next.next_next_kind == Some(BunsetsuKind::Nominal),
            chain::Flag::NextConcessiveCue => self.input.ctx.next.sentence.concessive_cue,
            chain::Flag::PrevEndsVolitionalGa => self.input.ctx.prev.previous_ends_volitional_ga(),
            chain::Flag::NextIsNominal => self.input.ctx.next.kind() == Some(BunsetsuKind::Nominal),
            chain::Flag::NextIsAdverbial => self.input.ctx.next.kind() == Some(BunsetsuKind::Adverbial),
            chain::Flag::PrevNominalDe => self.input.ctx.prev.previous_nominal_de(),
            chain::Flag::NextIsYokatta => self.input.ctx.next.next_is_yokatta(),
            chain::Flag::NextNominalMo => self.input.ctx.next.mo_follows(),
            chain::Flag::NextVolitionalMain => self.input.ctx.next.volitional_main_follows(),
            chain::Flag::NextIsZuCopula => self.input.ctx.next.next_is_zu_copula(),
            chain::Flag::StativeNegationHost => is_stative_negation_host(self.input, self.state.cursor),
            chain::Flag::StemLexicalNegationMoreu => {
                lexical_negation_stem(&self.state.stem, UnknownStem::Moreu).is_some()
            }
            chain::Flag::FollowsAuxRenyou => follows_aux_renyou(self.state, self.input),
            chain::Flag::StemOuterIsPermission => self.state.stem.outer_is_permission(),
            chain::Flag::ClosesCommaOrTerminalPunct => self.input.closes_comma_or_terminal_punct(),
            chain::Flag::NiNaruRisk => {
                self.input.content.first().is_some_and(|first| first.is_go_prefix())
                    && !self.input.content.last().is_some_and(crate::transfer::lexicon::is_honorific_errand_verb)
            }
            chain::Flag::NextRepeatsContentLast => {
                let next = &self.input.ctx.next;
                next.kind() == Some(BunsetsuKind::Predicate)
                    && matches!(
                        (self.input.content.last(), next.content_first_token),
                        (Some(verb), Some(again)) if again.is(pos::VERB) && again.lemma == verb.lemma
                    )
            }
            chain::Flag::NextDeniesRepeatedPotential => self
                .input
                .ctx
                .next
                .content_first_token
                .is_some_and(|again| again.mark.repeated_potential),
            chain::Flag::ContentRepeatedPotential => {
                self.input.content.last().is_some_and(|again| again.mark.repeated_potential)
            }
            chain::Flag::HeadConjugates => self.state.head.conjugates(),
            chain::Flag::HeadFormEndsClause => self.state.head_form.ends_clause(),
            chain::Flag::AtNominalHeadSite => role::at_site(self.input, role::EndSite::NominalHead),
            chain::Flag::KiGaSuruBefore => self.input.ki_ga_suru_before(self.state.cursor).is_some(),
            chain::Flag::ReSuExplanationFollows => self.window(1).is_some_and(|rest| {
                matches!(rest, [nominalizer, desu, ..]
                    if nominalizer.is(pos::NOMINALIZING_PARTICLE)
                        && semantic_class::has_sym(nominalizer.surface.sym(), SemClass::NominalizerNoNSurface)
                        && desu.mark.retag == Some(crate::token::RetagMark::ReSuDesu))
            }),
            chain::Flag::HasGodanPotentialBase => {
                self.input.has_godan_potential_base
                    && self.state.stem.outer_op() != Some(PredOp::KotoExistence)
            }
            chain::Flag::PlainAdjectivalHost => plain_adjectival_host(self.state, self.input),
            chain::Flag::WonderToContext => wonder_to_context(self.input, false),
            chain::Flag::WonderToContextThought => wonder_to_context(self.input, true),
            chain::Flag::WonderToAfterAdverb => wonder_to_after_adverb(self.input),
            chain::Flag::FollowsProgressiveTerminal => stage_hooks::follows_progressive_terminal(self.state, self.input),
            chain::Flag::NextIsQuoteSubject => self.input.ctx.next.is_quote_subject(),
            chain::Flag::StemBenefactiveBody => stage_hooks::benefactive_body(&self.state.stem).is_some(),
            chain::Flag::NextWhyClauseBefore => self.input.ctx.next.sentence.why_clause_before,
            chain::Flag::NextWhDefiniteBefore => self.input.ctx.next.sentence.wh_definite_before,
            chain::Flag::NextIsBracketBoundary => self.input.ctx.next.is_bracket_boundary(),
            chain::Flag::AfterTokenPlainNominal => stage_hooks::after_token_plain_nominal(self.input),
            chain::Flag::HeadIsPredicateAdnominal => self.input.head_is_predicate_adnominal(),
            chain::Flag::NextIsEvaluativeNominal => self.input.ctx.next.next_is_evaluative_nominal(),
            chain::Flag::ConnectiveNiMoHodo => super::te_aux::is_ni_mo_hodo(self.input, self.state),
            chain::Flag::NextIsAdverbialNi => self.input.ctx.next.next_is_adverbial_ni(),
            chain::Flag::NextIsVocative => self.input.ctx.next.next_is_vocative(),
            chain::Flag::TopicNoBeforePredicate => self.input.topic_no_before_predicate(self.state.cursor),
            chain::Flag::NextQuoteAfterComma => self.input.ctx.next.quote.quote_after_comma(),
            chain::Flag::NextNextKindNotSymbol => {
                self.input.ctx.next.next_next_kind.is_some_and(|kind| kind != BunsetsuKind::Symbol)
            }
            chain::Flag::NextDarouQuoteVerb => self.input.ctx.next.quote_verb_governs().is_some(),
            chain::Flag::NextQuoteThoughtGoverns => {
                self.input.ctx.next.quote_verb_governs() == Some(QuoteGovernor::Thought)
            }
            chain::Flag::NextTteClauseFollows => self.input.ctx.next.quote.tte_clause_follows(),
            chain::Flag::NextWhBefore => self.input.ctx.next.sentence.wh_before,
            chain::Flag::NextWhScopeBefore => self.input.ctx.next.sentence.wh_scope_before,
            chain::Flag::NextDegreeScopeBefore => self.input.ctx.next.sentence.degree_scope_before,
            chain::Flag::NextHypotheticalBefore => self.input.ctx.next.sentence.hypothetical_before,
            chain::Flag::NextGrantedBefore => self.input.ctx.next.sentence.granted_before,
            chain::Flag::NextDarouGuess => self.input.ctx.next.darou_guess(),
            chain::Flag::NextDarouAssessment => self.input.ctx.next.darou_assessment(),
            chain::Flag::TailPerfectNegation => {
                self.state.negated_teiru.is_some_and(|negated| negated.tail_perfect())
            }
            chain::Flag::AfterTokenIsParticle => self.input.after_token.is_some_and(|token| token.is(pos::PARTICLE)),
            chain::Flag::DarouKeepsConfirm => darou_keeps_confirm(self.state, self.input),
            chain::Flag::DarouReminderHead => darou_reminder_head(self.input),
            chain::Flag::PlainGuessFinal => stage_hooks::plain_guess_final_here(self.state, self.input),
            chain::Flag::LiteraryGuess => stage_hooks::literary_guess_here(self.state, self.input),
            chain::Flag::NextAsksAfterPause => self.input.ctx.next.asks_after_pause(),
            chain::Flag::NextContentFirstClosingQuote => self.input.next_first().is_some_and(|t| {
                semantic_class::has_sym(t.surface.sym(), SemClass::CloseQuoteSurface)
            }),
            chain::Flag::ScopeLiteraryLine => self.input.ctx.scope.literary_line(),
            chain::Flag::ScopeFirstPersonGaBefore => self.input.ctx.before.first_person_ga(),
            chain::Flag::ScopeFirstPersonGaInClause => self.input.ctx.before.first_person_ga_in_clause(),
            chain::Flag::ScopeOtherKnower => self.input.ctx.before.other_knower(),
            chain::Flag::NextHabitualBefore => self.input.ctx.next.sentence.habitual_before,
            chain::Flag::HeadVolitionalAct => volitional_act(
                self.input.content,
                self.state.stem.outer_is_potential(),
                is_honorific_predicate(&self.state.stem, self.input.content),
            ),
            chain::Flag::IndirectKamoEmbedded => kamo_is_embedded_question(self.input),
            chain::Flag::IndirectCopulaText => stage_hooks_l5c::indirect_copula_text(self.state, self.input),
            chain::Flag::IndirectFociTail => stage_hooks_l5c::indirect_foci_tail(self.state, self.input),
            chain::Flag::IndirectPairTail => stage_hooks_l5c::indirect_pair_tail(self.state, self.input),
            chain::Flag::IndirectFociIsAlso => stage_hooks_l5c::indirect_foci_is_also(self.state, self.input),
            chain::Flag::IndirectNextUncertain => stage_hooks_l5c::next_is_uncertain_predicate(self.input),
            chain::Flag::NextIsShireru => self.input.ctx.next.next_is_shireru(),
            chain::Flag::ClosesOrBracket => self.input.closes_or_bracket(),
            chain::Flag::ProgressiveOroVolitional => self.prog_fact(|facts| {
                super::aspect::is_oro_volitional(self.state, self.input, facts)
            }),
            chain::Flag::ProgressiveVolitionalVerb => self.prog_fact(|facts| {
                super::aspect::is_volitional_verb(self.state, self.input, facts)
            }),
            chain::Flag::ProgressiveModelResultative => {
                crate::teiru_aspect::is_model_resultative(self.aspect_host())
            }
            chain::Flag::ProgressiveHasSpeechHead => {
                self.prog_fact(|_| super::aspect::progressive_has_speech_head(self.input))
            }
            chain::Flag::ProgressiveDrop => self.prog_fact(|facts| {
                super::aspect::is_progressive_drop(self.state, self.input, facts)
            }),
            chain::Flag::ProgressiveSahenPotential => {
                super::aspect::is_sahen_potential(self.state, self.input)
            }
            chain::Flag::ProgressivePassiveResultativeA => {
                super::aspect::passive_resultative_is(self.state, self.input, Join::A)
            }
            chain::Flag::ProgressivePassiveResultativeText => {
                super::aspect::passive_resultative_is(self.state, self.input, Join::Text)
            }
            chain::Flag::ProgressiveStativeHead => {
                is_progressive_stative_content(self.input.content)
                    || is_korean_adjective_stative(self.input.content, &self.state.stem)
            }
            chain::Flag::ProgressivePresent => {
                is_progressive_present_content(self.input.content)
                    || self.state.stem.korean_kind() == PredKind::Descriptive
            }
            chain::Flag::ProgressivePresentByHead => crate::teiru_aspect::present_by_head(
                self.aspect_host(),
                &self.state.stem.text,
            ),
            chain::Flag::ProgressivePresentMarked => {
                crate::teiru_aspect::is_present_marked(self.aspect_host())
            }
            chain::Flag::ProgressiveDominantKey => {
                crate::teiru_aspect::is_progressive_dominant(self.aspect_host())
            }
            chain::Flag::ProgressivePastCompleted => {
                is_past_completed(self.aspect_host())
            }
            chain::Flag::StemResultativeCollocation => self.state.stem.is_resultative_collocation(),
            chain::Flag::StemHeadTakesOnlyObjectSenses => {
                crate::verb_government::korean_stem_takes_only_object_senses(
                    respect_apart(&self.state.stem).as_ref().map_or(&self.state.stem.text, |plain| &plain.text),
                )
            }
            chain::Flag::ProgressiveNaruResultState => super::aspect::is_naru_result_state(self.input),
            chain::Flag::ProgressiveNaruPlainStem => super::aspect::is_naru_plain_stem(self.state),
            chain::Flag::StemOuterIsBecome => self.state.stem.outer_is_become(),
            chain::Flag::StemOuterIsPassive => self.state.stem.outer_passive_form().is_some(),
            chain::Flag::ArgumentObjectToSubject => {
                matches!(self.state.argument_shift, ArgumentShift::ObjectToSubject { .. })
            }
            chain::Flag::StemKoreanDescriptive => {
                self.state.stem.korean_kind() == PredKind::Descriptive
            }
            chain::Flag::StemBenefactiveLexicalOnly => self.state.benefactive_lexical_only(),
            chain::Flag::TeAuxClosesWithParticles => {
                self.te_fact(|read| read.closes_with_particles())
            }
            chain::Flag::TeAuxRestIsNa => self.te_fact(|read| {
                read.after_aux.iter().all(|token| {
                    token.is(pos::FINAL_PARTICLE)
                        && semantic_class::has_sym(token.surface.sym(), SemClass::NaVariantSurface)
                })
            }),
            chain::Flag::TeAuxMorauVolitional => self.te_fact(|read| read.is_morau_volitional()),
            chain::Flag::TeAuxChaVolitional => self.te_fact(|read| read.is_cha_volitional()),
            chain::Flag::TeAuxNewStemBenefactive => self.te_fact(|read| {
                matches!(read.new_stem.aux(), Some(AuxLayer::Benefactive { .. }))
            }),
            chain::Flag::TeAuxNewStemOuterBenefactive => {
                self.te_fact(|read| read.new_stem.outer_is_benefactive())
            }
            chain::Flag::PreviousGaIsWake => self.input.previous_ga_is_wake,
            chain::Flag::PrevHouOrComma => {
                self.input.ctx.prev.previous_hou || self.input.ctx.pair.previous_hou_comma()
            }
            chain::Flag::ZuPotentialConnective => zu_potential_connective_stem(self.state, self.input).is_some(),
            chain::Flag::ClosedPredicateBefore => {
                self.state.cursor > 0 && is_closed_predicate_form(self.input.tokens, self.state.cursor - 1)
            }
            chain::Flag::AfterSou => stage_hooks_l5d::after_sou(self.state, self.input),
            chain::Flag::PastTaRentaiNext => {
                self.cursor_plus(1).is_some_and(|index| is_past_ta_rentai(self.input.tokens, index))
            }
            chain::Flag::PrevNegativePolarBefore => self.input.ctx.prev.negative_polar_before(),
            chain::Flag::PrevDurationBefore => self.input.ctx.prev.duration_before(),
            chain::Flag::HeadCopulaDeclined => copula_declined(self.state, self.input),
            chain::Flag::AllowHearsayCopula => self.state.allow_hearsay_copula,
            chain::Flag::KamoAtNext => {
                function_index(self.input, self.state.cursor, 1)
                    .is_some_and(|index| self.input.kamo_at(index))
            }
            chain::Flag::NominalizerNounHeadListed => super::nominalizer::noun_head_listed(self.state, self.input),
            chain::Flag::NominalizerTailClaimsRest => super::nominalizer::chain_tail_claims_rest(self.state, self.input),
            chain::Flag::HeadJaTailShape => super::head_janai::ja_tail_has_shape(self.state, self.input),
            chain::Flag::HeadJaTailNegativeFollows => {
                super::head_janai::ja_tail_negative_follows(self.state, self.input)
            }
            chain::Flag::HeadJaTailEndsNakatta => super::head_janai::ja_tail_ends_nakatta(self.state, self.input),
            chain::Flag::HeadJaTailNaiNaruNegated => {
                super::head_janai::ja_tail_nai_naru_negated(self.state, self.input)
            }
            chain::Flag::HeadJaTailDakeKaQuestion => {
                super::head_janai::ja_tail_dake_ka_question(self.state, self.input)
            }
            chain::Flag::NominalizerRestEndsQuote => super::nominalizer::rest_ends_quote(self.state, self.input),
            chain::Flag::AdjectivalNounHead => super::dake_tail::adjectival_noun_head(self.state, self.input),
            chain::Flag::PlainHost => super::dake_tail::plain_host(self.state, self.input),
            chain::Flag::DakeNextIsBenefit => super::dake_tail::next_is_benefit(self.input),
            chain::Flag::TameHostReadsPurpose => super::tame::host_reads_purpose(self.state, self.input),
            chain::Flag::NextSayKa => self.input.ctx.next.quote.next_say_ka(),
            chain::Flag::ContentHasKonran => self.input.content.iter().any(|t| t.lemma.as_ref() == "混乱"),
            chain::Flag::PrevKiWo => self.input.ctx.prev.previous_ki_wo(),
            chain::Flag::PrevKiNi => self.input.ctx.prev.previous_ki_ni(),
            chain::Flag::NextNextIsPredicate => {
                self.input.ctx.next.next_next_kind == Some(BunsetsuKind::Predicate)
            }
            chain::Flag::ConnectiveIsAnd => super::closing::connective_is_and(self.state, self.input),
            chain::Flag::ConnectiveIsCondition => super::closing::connective_is_condition(self.state, self.input),
            chain::Flag::ConnectiveIsSequenceOrAnd => super::closing::connective_is_sequence_or_and(self.state, self.input),
            chain::Flag::ConnectiveConsumedOne => super::closing::connective_consumed_one(self.state, self.input),
            chain::Flag::ConnectiveReadsSourceTense => {
                super::closing::connective_reads_source_tense(self.state, self.input)
            }
            chain::Flag::ConnectiveArigatouNext => is_arigatou_next(self.input),
            chain::Flag::ConnectiveEmotionFollows => emotion_follows(self.input.ctx),
            chain::Flag::ConnectiveAdjectiveBeforeNegativePotential => super::closing::adjective_before_negative_potential(self.input),
            chain::Flag::ConnectiveNaruResultState => is_naru_content(self.input.content),
            chain::Flag::ConnectiveTeStateChangeFollow => super::closing::connective_te_state_change_follow(self.input),
            chain::Flag::ConnectiveHeadIsPredicate => self.input.ctx.next.te_head_is_predicate(),
            chain::Flag::ConnectiveNextHasKind => self.input.ctx.next.kind().is_some(),
            chain::Flag::ConnectiveNdeSurface => super::closing::connective_nde_surface(self.state, self.input),
            chain::Flag::ConnectiveHadaContext => super::closing::connective_hada_context(self.state, self.input),
            chain::Flag::ConnectiveFound => super::closing::connective_found(self.state, self.input),
            chain::Flag::ConnectiveTailRemains => super::closing::connective_tail_remains(self.state, self.input),
            chain::Flag::ScopeAgentNiBefore => self.input.ctx.scope.agent_ni_before,
            chain::Flag::ScopeCompoundAgentBefore => self.input.ctx.scope.compound_agent_before,
            chain::Flag::NextIsExclaimPunct => self.input.ctx.next.punct.is_exclaim_punct,
            chain::Flag::NextReactionAfterEllipsis => self.input.ctx.next.reaction_after_ellipsis(),
            chain::Flag::SiteEnumerativeComma => role::at_site(self.input, role::EndSite::EnumerativeComma),
            chain::Flag::SiteBeforeSymbol => role::at_site(self.input, role::EndSite::BeforeSymbol),
            chain::Flag::SiteRunon => role::at_site(self.input, role::EndSite::Runon),
            chain::Flag::SiteBeforeQuoteVerb => role::at_site(self.input, role::EndSite::BeforeQuoteVerb),
            chain::Flag::PastIsResponse => super::mood::is_response_past(self.input),
            chain::Flag::AdnominalHeadDake => self.input.ctx.adnominal_head_content_first_token.is_some_and(|head| {
                head.is(pos::ADVERBIAL_PARTICLE)
                    && semantic_class::has_sense_free(&head.lemma, SemClass::ScanOnlyNi)
            }),
            chain::Flag::AdnominalHeadHazu => {
                self.input.adnominal_head_first().is_some_and(|head| head.is_lemma(pos::NOUN, "筈"))
            }
            chain::Flag::AdnominalHeadPresumptive => {
                self.input.adnominal_head_first().is_some_and(super::closing::is_presumptive_head_noun)
            }
            chain::Flag::AdnominalHeadProspective => {
                self.input.adnominal_head_first().is_some_and(super::closing::is_prospective_head_noun)
                    || super::closing::is_intended_ki(self.input, self.input.adnominal_head_first())
            }
            chain::Flag::AdnominalHeadTime => {
                self.input.adnominal_head_first().is_some_and(super::closing::is_time_head_noun)
            }
            chain::Flag::AdnominalHeadSince => {
                self.input.adnominal_head_first().is_some_and(super::closing::is_since_head_noun)
            }
            chain::Flag::AdnominalWakeNaiProspective => super::closing::is_wake_nai_prospective(self.input, self.input.adnominal_head_first()),
            chain::Flag::StativeAdnominalHost => super::mood::is_stative_adnominal_host(self.state, self.input),
            chain::Flag::KikareruActiveAsk => self.input.ctx.pair.kikareru == KikareruReading::ActiveAsk,
            chain::Flag::KikareruHonorific => self.input.ctx.pair.kikareru == KikareruReading::Honorific,
            chain::Flag::BeforeDemonstrative => self.input.ctx.before.demonstrative(),
            chain::Flag::BeforeObject => self.input.ctx.before.object(),
            chain::Flag::BeforeIterativeOrGradual => self.input.ctx.before.iterative_or_gradual(),
            chain::Flag::BeforeHabitual => self.input.ctx.before.habitual(),
            chain::Flag::BeforeHabitualInCommaClause => self.input.ctx.before.habitual_in_comma_clause(),
            chain::Flag::BeforeCompletedInClause => self.input.ctx.before.completed_in_clause(),
            chain::Flag::BeforeCountedExperienceInClause => {
                self.input.ctx.before.counted_experience_in_clause()
            }
            chain::Flag::BeforeThirdPerson => {
                self.input.ctx.before.third_person_subject()
                    || self.input.ctx.before.third_person_topic()
            }
            chain::Flag::PrevEndsNi => self.input.ctx.prev.previous_ends_ni(),
            chain::Flag::ClauseNamesPlace => super::voice::clause_names_place(self.input.ctx),
            chain::Flag::PrevEndsZuParallel => self.input.ctx.prev.previous_ends_zu_parallel(),
            chain::Flag::PrevEndsTe => self.input.ctx.prev.previous_ends_te(),
            chain::Flag::PrevEndsYouNi => self.input.ctx.prev.previous_ends_you_ni(),
            chain::Flag::ProgressivePast => {
                self.input.progressive_past(self.aspect_host(), &self.state.stem)
            }
            chain::Flag::ProgressiveContentPast => is_progressive_past_content(self.input.content),
            chain::Flag::ProgressiveResultState => {
                is_progressive_result_state_content(self.aspect_host())
            }
            chain::Flag::ProgressiveAspectCurated => is_curated_aspect_content(self.aspect_host()),
            chain::Flag::PrevIsQuoteForm => prev_is_quote_form(self.state, self.input),
            chain::Flag::YouNiDirective => self.state.you_ni_quote == Some(YouNiQuote::Directive),
            chain::Flag::NextIsKotoDe => next_is_koto_de(self.input),
            chain::Flag::NextIsFinalOrSymbol => self.input.ctx.next.is_final_or_symbol(),
            chain::Flag::NextClauseContinues => self.input.ctx.next.clause_continues(),
            chain::Flag::StemInnerIsHonorific => self.state.stem.inner_is_honorific(),
            chain::Flag::FinalParticleRhetoricalVerbEnd => super::closing::rhetorical_verb_end(self.state, self.input),
            chain::Flag::NextFunctionHasNegation => self.input.ctx.next.follow.function_has_negation(),
            chain::Flag::NextIsSuruBunsetsu => super::closing::next_is_suru_bunsetsu(self.input),
            chain::Flag::NextIsDeMoNegative => super::closing::next_is_de_mo_negative(self.input),
            chain::Flag::NounClauseRenyouVerbBefore => super::closing::is_renyou_verb_before(self.state, self.input),
            chain::Flag::BakariFollowsClauseEnd => super::mood::bakari_only::bakari_follows_clause_end(self.state, self.input),
            chain::Flag::HeadCformEndsClause => self.input.head_cform().is_some_and(|form| form.function.ends_clause()),
            chain::Flag::NextPunctRunHasQuestion => self.input.ctx.next.punct.punct_run_has_question,
            chain::Flag::NextPunctRunHasEmphasis => self.input.ctx.next.punct_run_has_emphasis(),
            chain::Flag::ClosesCommaOrSymbol => self.input.closes_comma_or_symbol(),
            chain::Flag::PrevMoClosed => self.input.ctx.prev.previous_mo_closed(),
            chain::Flag::PairNextMoClosed => self.input.ctx.next.next_mo_closed(),
            chain::Flag::PairMoPairNear => self.input.ctx.prev.mo_pair_near(),
            chain::Flag::PrevNoCaseArgumentBefore => self.input.ctx.prev.no_case_argument_before(),
            chain::Flag::ConnectiveCauseBySubject => self.input.ctx.next.cause_by_subject(),
            chain::Flag::ConnectiveCauseByHead => self.input.ctx.next.cause_by_head(),
            chain::Flag::ConnectiveResultHead => self.input.ctx.next.result_head(),
            chain::Flag::HonorificReruReading => honorific_reru_reading(self.input, self.state),
            chain::Flag::SayPassive => say_passive_stem(self.input, self.state).is_some(),
            chain::Flag::CausativePassiveAgent => causative_passive_agent_stem(self.input, self.state).is_some(),
            chain::Flag::CausativePassiveAble => causative_passive_able(self.input, self.state),
            chain::Flag::RareruObjectPotential => rareru_object_potential(self.input),
            chain::Flag::RareruObjectWithinAbility => rareru_object_within_ability(self.input),
            chain::Flag::RareruNegatedPotential => rareru_negated_potential(self.input, self.state),
            chain::Flag::RareruObjectWithoutReceiveReading => {
                rareru_object_without_receive_reading(self.input, self.state)
            }
            chain::Flag::RareruLiteraryPassive => rareru_is_literary_passive(self.input, self.state),
            chain::Flag::RareruPassiveByClause => rareru_is_passive_by_clause(self.input, self.state),
            chain::Flag::RareruPassiveByVerb => rareru_is_passive_by_verb(self.input, self.state),
            chain::Flag::RareruMarkedOther => {
                self.input.tokens.get(self.state.cursor).and_then(|token| token.mark.rareru)
                    == Some(crate::token::RareruReading::Other)
            }
            chain::Flag::CollocationCausative => {
                collocation_voice_phrase(self.input, CollocationVoice::Causative).is_some()
            }
            chain::Flag::CollocationCausativePassive => {
                collocation_voice_phrase(self.input, CollocationVoice::CausativePassive).is_some()
            }
        }
    }

    fn aux_is(&self, aux: chain::Aux) -> bool {
        let found = self.state.stem.aux();
        match aux {
            chain::Aux::None => found.is_none(),
            chain::Aux::Potential => matches!(found, Some(AuxLayer::Potential { .. })),
            chain::Aux::Benefactive => matches!(found, Some(AuxLayer::Benefactive { .. })),
            chain::Aux::Appearance => matches!(found, Some(AuxLayer::Appearance)),
        }
    }

    fn term(&self, term: &chain::Term) -> Option<usize> {
        match *term {
            chain::Term::Cursor => Some(self.state.cursor),
            chain::Term::FunctionStart => Some(self.input.function_start),
            chain::Term::FunctionLength => Some(self.input.tokens.len()),
            chain::Term::Int(value) => Some(value),
            chain::Term::CompoundStart(slot) => Some(self.compound_starts[slot]),
            chain::Term::SpanLen(slot) => Some(self.spans[slot].len),
        }
    }

    fn sum(&self, terms: &[chain::Term]) -> Option<usize> {
        checked_sum(terms.iter().map(|term| self.term(term)))
    }

    fn compare_sums(&self, found: &chain::Compare) -> bool {
        let (Some(left), Some(right)) = (self.sum(found.left), self.sum(found.right)) else {
            crate::transfer::rule_fault::record(COMPARE_OVERFLOW_FAULT);
            return false;
        };
        compare(left, found.cmp, right)
    }

    fn token_holds(&self, on: chain::Subject, cond: &CondIR) -> bool {
        let tokens = self.input.tokens;
        let cursor = self.state.cursor;
        match on {
            chain::Subject::ContentLast => self.input.content.last().is_some_and(|token| token_hit(cond, token)),
            chain::Subject::ContentSecondLast => self
                .input
                .content
                .len()
                .checked_sub(2)
                .and_then(|index| self.input.content.get(index))
                .is_some_and(|token| token_hit(cond, token)),
            chain::Subject::HeadSingle => self.input.head_single_token.is_some_and(|token| token_hit(cond, token)),
            chain::Subject::PrevContentLast => {
                self.input.ctx.previous_content_last_token.is_some_and(|token| token_hit(cond, token))
            }
            chain::Subject::PrevNominalGaContentLast => self
                .input
                .ctx
                .prev
                .previous_nominal_ga_content_last_token
                .is_some_and(|token| token_hit(cond, token)),
            chain::Subject::NextContentFirst => self.input.next_first().is_some_and(|token| token_hit(cond, token)),
            chain::Subject::NextContentLast => {
                self.input.ctx.next.content_last_token.is_some_and(|token| token_hit(cond, token))
            }
            chain::Subject::NextFunctionFirst => {
                self.input.next_function_first().is_some_and(|token| token_hit(cond, token))
            }
            chain::Subject::PrevOrContentLast | chain::Subject::AspectHost => {
                self.subject_token(on).is_some_and(|token| token_hit(cond, token))
            }
            chain::Subject::All(offset) => {
                self.window(offset).is_some_and(|window| window.iter().all(|token| token_hit(cond, token)))
            }
            chain::Subject::Any(offset) => {
                self.window(offset).is_some_and(|window| window.iter().any(|token| token_hit(cond, token)))
            }
            chain::Subject::Before(count) => {
                cursor.checked_sub(count).and_then(|index| tokens.get(index)).is_some_and(|token| token_hit(cond, token))
            }
            chain::Subject::At(_)
            | chain::Subject::After(_)
            | chain::Subject::AtSpanEnd { .. }
            | chain::Subject::AfterSpan { .. }
            | chain::Subject::NextNextContentFirst => {
                self.subject_token(on).is_some_and(|token| token_hit(cond, token))
            }
        }
    }

    fn holds(&self, cond: &chain::Bool) -> bool {
        match cond {
            chain::Bool::Or(items) => items.iter().any(|item| self.holds(item)),
            chain::Bool::And(items) => items.iter().all(|item| self.holds(item)),
            chain::Bool::Not(inner) => !self.holds(inner),
            chain::Bool::Flag(flag) => self.flag(*flag),
            chain::Bool::ContextFact(side, fact) => match side {
                chain::FactSide::Prev => self.input.ctx.prev.lazy.get_lowered_bool(*fact),
                chain::FactSide::Next => self.input.ctx.next.lazy.get_lowered_bool(*fact),
            },
            chain::Bool::Polarity(value) => self.state.polarity == polarity(*value),
            chain::Bool::Tense(value) => self.state.tense.effective() == tense(*value),
            chain::Bool::SourceTense(value) => self.state.tense.source() == tense(*value),
            chain::Bool::ReadingTense(value) => self.state.tense.reading() == tense(*value),
            chain::Bool::StemKind(source, value) => self.stem_of(*source).kind == pred_kind(*value),
            chain::Bool::Last(value) => self.state.last == tag(*value),
            chain::Bool::StemAux(value) => self.aux_is(*value),
            chain::Bool::StemText(source, value) => self.stem_of(*source).text == *value,
            chain::Bool::StemSourceLemma(value) => self.state.stem.has_source_lemma(&[*value]),
            chain::Bool::KotoAt(kind, length) => koto_at_hit(self.input, self.state.cursor, *kind, *length),
            chain::Bool::KotoKindAt(kind, offset) => {
                koto_kind_at_hit(self.input, self.state.cursor, *kind, *offset)
            }
            chain::Bool::LemmaIs(on, names) => self
                .subject_token(*on)
                .is_some_and(|token| names.iter().any(|name| *name == token.lemma.as_ref())),
            chain::Bool::HeadForm(set) => self.input.head_cform().is_some_and(|form| form.is_in(*set)),
            chain::Bool::ConstructionAt(op) => construction_at_hit(self.input, self.state.cursor, *op),
            chain::Bool::ConstructionEndingAt(op) => {
                construction_ending_at_hit(self.input, self.state.cursor, *op)
            }
            chain::Bool::Compare(found) => self.compare_sums(found),
            chain::Bool::Length(found) => {
                let length = match found.of {
                    chain::Measured::Content => self.input.content.len(),
                    chain::Measured::Slice(offset) => self.window(offset).map_or(0, <[Token]>::len),
                };
                compare(length, found.cmp, found.n)
            }
            chain::Bool::Local(slot) => self.bools[*slot],
            chain::Bool::Token(found) => self.token_holds(found.on, &found.cond),
            chain::Bool::TokenIs(on, pred) => {
                self.subject_token(*on).is_some_and(|token| token_pred_hit(*pred, token))
            }
            chain::Bool::NextVerbClass(class) => self
                .input
                .ctx
                .next
                .next_verb_token(NextVerbSkip::NONE)
                .is_some_and(|token| semantic_class::has_sym(token.lemma.sym(), sem_class(*class))),
            chain::Bool::ModalSpanFound(query) => self.modal_span(query).is_some(),
            chain::Bool::SpanPolite(slot) => self.spans[*slot].polite,
            chain::Bool::AuxOp(names) => self.te_facts().is_some_and(|facts| names.contains(&facts.op)),
        }
    }

    fn outcome(&mut self, outcome: &chain::Outcome) -> Proposal {
        match outcome {
            chain::Outcome::Done(found) => self.done(found),
            chain::Outcome::Apply(found) => self.apply(found),
            chain::Outcome::Fail => Proposal::fail(),
            chain::Outcome::NoMatch | chain::Outcome::Pass | chain::Outcome::Try(_) | chain::Outcome::Frame(_) => Proposal::NoMatch,
            chain::Outcome::Extern(function) => self.call_extern(*function),
            chain::Outcome::If(branch) => {
                let region = if self.holds(&branch.cond) { &branch.then } else { &branch.otherwise };
                if !region.lets.iter().all(|binding| self.bind(binding)) {
                    return Proposal::NoMatch;
                }
                self.outcome(&region.result)
            }
        }
    }

    fn call_extern(&self, function: chain::ExternFn) -> Proposal {
        match function {
            chain::ExternFn::Nominalizer => super::nominalizer::match_nominalizer(self.state, self.input),
            chain::ExternFn::KotoDecisionResolvePolite => {
                super::modal::koto_decision_resolve_polite(self.state)
            }
            chain::ExternFn::ConstructionChaIya { split_iya } => {
                super::modal::construction_cha_iya(self.state, self.input, self.bools[split_iya.0])
            }
            chain::ExternFn::ObligationBekiNegNoKa { new_stem } => {
                super::modal::beki_neg_no_ka(self.state, self.input, self.stem_of(new_stem))
            }
            chain::ExternFn::ObligationCasual => {
                super::modal::obligation_casual(self.state, self.input)
            }
            chain::ExternFn::Obligation2General => {
                super::modal::obligation2_general(self.state, self.input)
            }
            chain::ExternFn::ObligationGeneral => {
                super::modal::obligation_general(self.state, self.input)
            }
            chain::ExternFn::ProhibitionGeneral => {
                super::modal::prohibition_general(self.state, self.input)
            }
            chain::ExternFn::NakuHaNaiMid => super::modal::naku_ha_nai_mid(self.state, self.input),
            chain::ExternFn::KimaruCertain => super::te_aux::kimaru_certain(self.state, self.input),
            chain::ExternFn::ShikaNaiSou { base } => {
                super::modal::shika_nai_sou(self.state, self.input, self.stem_of(base))
            }
            chain::ExternFn::TeAuxBenefactivePropositive { wonder } => {
                self.te_extern(|read| te_auxiliary::benefactive_propositive(read, self.bools[wonder.0]))
            }
            chain::ExternFn::TeAuxDemandImperative => self.te_extern(te_auxiliary::demand_imperative),
            chain::ExternFn::TeAuxAuxiliaryVolitional { wonder } => {
                self.te_extern(|read| te_auxiliary::auxiliary_volitional(read, self.bools[wonder.0]))
            }
            chain::ExternFn::TeAuxAdnominalEnd => self.te_extern(te_auxiliary::adnominal_end),
            chain::ExternFn::TeAuxDefaultApply => self.te_extern(te_auxiliary::default_apply),
            chain::ExternFn::TaTokaTail => super::head_janai::ta_toka_tail(self.state, self.input),
            chain::ExternFn::TaTteKa => super::head_janai::ta_tte_ka(self.state, self.input),
            chain::ExternFn::VerbJaTail => super::head_janai::verb_ja_tail(self.state, self.input),
            chain::ExternFn::BareJaNakute => super::stage_hooks_l5d::bare_ja_nakute(self.state, self.input),
            chain::ExternFn::BareKamoApply => super::stage_hooks_l5d::bare_kamo_apply(self.state, self.input),
            chain::ExternFn::DakeKamoMerged => super::stage_hooks_l5d::dake_kamo_merged(self.state, self.input),
            chain::ExternFn::HeadNominal => super::head_nominal::head_nominal(self.state, self.input),
            chain::ExternFn::HeadCopula => super::head_copula::head_copula(self.state, self.input),
            chain::ExternFn::KudasaiRequestFinish => {
                super::aspect::te_demand::kudasai_finish(self.state, self.input)
            }
            chain::ExternFn::ProgressiveAdnominalEnd { carried, past_now } => self.prog_extern(|facts| {
                super::aspect::progressive_adnominal_end(
                    self.state,
                    self.input,
                    facts,
                    self.stem_of(carried),
                    self.bools[past_now.0],
                )
            }),
            chain::ExternFn::ConjectureAfterNegationPast => construction::conjecture_after(self.site()),
            chain::ExternFn::CompoundParticleTail => construction::compound_particle_tail(self.site()),
            chain::ExternFn::KiGaSuru => evidential::ki_ga_suru(self.site()),
            chain::ExternFn::SeemingOnly => evidential::seeming_only(self.site()),
            chain::ExternFn::SeemingDeYokatta => evidential::seeming_de_yokatta(self.site()),
            chain::ExternFn::AppearanceDeYokatta => evidential::appearance_de_yokatta(self.site()),
            chain::ExternFn::PermissionConditional { mo_yoroshii } => {
                permission::permission_conditional(self.site(), self.bools[mo_yoroshii.0])
            }
            chain::ExternFn::TeYokatta => permission::te_yokatta(self.site()),
            chain::ExternFn::GaruActing { after_adjective, adjective_potential } => {
                super::mood::garu_acting(self.site(), self.bools[after_adjective.0], self.bools[adjective_potential.0])
            }
        }
    }

    fn prog_extern(&self, site: impl FnOnce(&ProgressiveFacts) -> Proposal) -> Proposal {
        self.prog_facts().map_or(Proposal::NoMatch, site)
    }

    fn te_extern(&self, site: impl FnOnce(&TeAuxRead<'_>) -> Proposal) -> Proposal {
        self.te_read().map_or(Proposal::NoMatch, |read| site(&read))
    }

    fn ending(&self, ending: chain::Ending) -> FrameEnding {
        match ending {
            chain::Ending::Frame(name) => frame_ending(name),
            chain::Ending::Relation(value) => ir::relation(rel(value)),
            chain::Ending::RelationFinal(value) => ir::relation_final(rel(value)),
            chain::Ending::Quotative(mood) => ir::quotative(quote_mood(mood)),
            chain::Ending::QuoteAdnominal(mood) => ir::quote_adnominal(quote_mood(mood)),
            chain::Ending::ReasonQuote(adnominal) => ir::reason_quote(adnominal),
            chain::Ending::Call(function) => match function {
                chain::EndingFn::WonderTo => stage_hooks::wonder_to_ending(self.state, self.input),
                chain::EndingFn::Connective => super::closing::connective_ending_call(self.state, self.input),
                chain::EndingFn::IndirectDative => stage_hooks_l5c::indirect_dative_ending(self.input),
                chain::EndingFn::IndirectKurai => stage_hooks_l5c::indirect_kurai_ending(self.state, self.input),
                chain::EndingFn::IndirectCopula => stage_hooks_l5c::indirect_copula_ending(self.state, self.input),
            },
            chain::Ending::JiParticle(particle) => ir::ji_particle(ji_josa(particle)),
            chain::Ending::RelationFocus(value, particle) => ir::relation_focus(rel(value), focus(particle)),
            chain::Ending::EmbeddedQuestion(slot) => ir::embedded_question(self.bools[slot], &[]),
            chain::Ending::EmbeddedQuestionProspective { also } => {
                let foci: &[Particle] = if also { &[Particle::Also] } else { &[] };
                ir::embedded_question(true, foci)
            }
            chain::Ending::PurposeRa(josa) => ir::purpose_ra(josa),
            chain::Ending::NounClause(particle) => ir::noun_clause(focus(particle)),
            chain::Ending::FixedWord(word) => FrameEnding::fixed_word(word),
            chain::Ending::Attach(word) => FrameEnding::attach(word),
            chain::Ending::FinalizedIfNextFinal(inner) => {
                let ending = self.ending(*inner);
                if self.input.ctx.next.ends_utterance() { ir::finalize(ending) } else { ending }
            }
            chain::Ending::EmbeddedQuestionTail(slot) => {
                ir::embedded_question(self.bools[slot], stage_hooks_l5c::indirect_foci(self.state, self.input))
            }
            chain::Ending::AuxMood(mood, inner) => self.ending(*inner).with_aux_mood(match mood {
                chain::AuxMoodName::Imperative => AuxMood::Imperative,
                chain::AuxMoodName::Volitional => AuxMood::Volitional,
            }),
            chain::Ending::FinalShade(shade, inner) => self.ending(*inner).with_final_shade(match shade {
                chain::FinalShadeName::HumbleVolitional => FinalShade::HumbleVolitional,
            }),
        }
    }

    fn place(&self, place: chain::Place) -> Option<usize> {
        let cursor = self.state.cursor;
        match place {
            chain::Place::At(index) => Some(index),
            chain::Place::Cursor => Some(cursor),
            chain::Place::CursorPlus(count) => cursor.checked_add(count),
            chain::Place::FunctionLength => Some(self.input.tokens.len()),
            chain::Place::CursorPlusSpan(slot) => cursor.checked_add(self.spans[slot].len),
        }
    }

    fn done_inflection(&self, found: &chain::DoneEnding) -> Inflection {
        match *found {
            chain::DoneEnding::Ready(slot) => self.inflections[slot].clone(),
            chain::DoneEnding::Fresh { ending, rule, plain, withs } => {
                let ending = self.ending(ending);
                let inflection = if plain {
                    Inflection::plain(ending, rule)
                } else {
                    self.state.inflection(ending, rule)
                };
                self.with_all(inflection, withs)
            }
        }
    }

    fn with_all(&self, inflection: Inflection, withs: &[chain::With]) -> Inflection {
        withs.iter().fold(inflection, |inflection, with| match with {
            chain::With::Polite => inflection.with_polite(true),
            chain::With::NotPolite => inflection.with_polite(false),
            chain::With::PoliteLocal(slot) => inflection.with_polite(self.bools[*slot]),
            chain::With::CurrentTense => self.state.with_current_tense(inflection),
            chain::With::SourceTense => inflection.with_tense(self.state.tense.source()),
            chain::With::StativeAdnominalTense => {
                let stative = super::mood::is_stative_adnominal_host(self.state, self.input);
                inflection.with_tense(if stative { Tense::NonPast } else { Tense::Past })
            }
            chain::With::NegativeUnlessLexical => {
                if lexical_negation_stem(&self.state.stem, UnknownStem::Moreu).is_some() {
                    inflection
                } else {
                    inflection.with_polarity(Polarity::Negative)
                }
            }
            chain::With::PastLocal(slot) => self.state.inflection_past_if(inflection, self.bools[*slot]),
            chain::With::Polarity(value) => inflection.with_polarity(polarity(*value)),
            chain::With::Tense(value) => inflection.with_tense(tense(*value)),
            chain::With::PastFolded => inflection.with_past_folded_into_adnominal(true),
        })
    }

    fn done(&self, found: &chain::Done) -> Proposal {
        let inflection = self.done_inflection(&found.ending);
        let mut notes = Vec::with_capacity(found.notes.len());
        for note in found.notes {
            let (Some(start), Some(end)) = (self.place(note.start), self.place(note.end)) else {
                crate::transfer::rule_fault::record(note.label);
                return Proposal::NoMatch;
            };
            notes.push(Note::new(start, end, note.label));
        }
        Proposal::Done(self.stem_of(found.stem).clone(), inflection, notes)
    }

    fn edit(&self, op: &chain::EditOp) -> Edit {
        match *op {
            chain::EditOp::Stem(source) => Edit::Stem(self.stem_of(source).clone()),
            chain::EditOp::Polarity(value) => Edit::Polarity(polarity(value)),
            chain::EditOp::Tense(value) => Edit::Tense(tense(value)),
            chain::EditOp::CompletedAspect => Edit::CompletedAspect,
            chain::EditOp::Polite(value) => Edit::Polite(value),
            chain::EditOp::AllowHearsayCopula(value) => Edit::AllowHearsayCopula(value),
            chain::EditOp::AllowBareCopula(value) => Edit::AllowBareCopula(value),
            chain::EditOp::HeadIsPotentialLike(value) => Edit::HeadIsPotentialLike(value),
            chain::EditOp::Rule(chain::RuleId::Text(rule), value) => Edit::Rule(rule, tag(value)),
            chain::EditOp::Rule(chain::RuleId::Const(rule), value) => Edit::Rule(rule_const(rule), tag(value)),
            chain::EditOp::Other(rule) => Edit::Other(rule),
        }
    }

    fn apply(&self, found: &chain::Apply) -> Proposal {
        let consumed = match found.consumed {
            chain::Count::Fixed(count) => count,
            chain::Count::SpanLen(slot) => self.spans[slot].len,
        };
        let edits: Vec<Edit> = found.edits.iter().map(|op| self.edit(op)).collect();
        Proposal::apply(self.state, self.input, consumed, edits, found.label)
    }
}
