use std::borrow::Cow;
use std::cell::{Cell, OnceCell};

use super::*;
use super::memo_site::{MemoSite, cond_slots};
use crate::noun_class::{self, NounClass, NounClassReading};
use crate::noun_facet;
use crate::de_role;
use crate::transfer::grammar::headword_government_key_of;
use crate::transfer::humble_pronoun::sentence_is_polite;
use crate::transfer::idiom_value::{Idiom, KeyKind, idiom_value};
use crate::transfer::lexicon::{kanji_digit_value, kanji_place_value};
use crate::verb_government::GovernmentKey;
use crate::transfer::bunsetsu::construction::{is_tokoro_copula_aspect_site, is_toiu_say_verb};
use jk_trans_rules_ir::generate_schema::EnumKind;

const ACTIVITY_FACET: &str = "activity";
const NATIVE_GOSHU: &str = "和";
const SAE_CONDITIONAL_WINDOW: usize = 6;
const RANGE_SCAN_TOKENS: usize = 8;
const HEADCOUNT_TOKEN_SPAN: usize = 2;
const FIRST_SCAN_TOKENS: usize = 10;
const DE_MO_CLAUSE_SCAN_TOKENS: usize = 8;

pub fn sae_before_conditional(tokens: &[Token], function_end: usize) -> bool {
    tokens[function_end.min(tokens.len())..]
        .iter()
        .take_while(|t| !t.is(pos::SUPPLEMENTARY_SYMBOL))
        .take(SAE_CONDITIONAL_WINDOW)
        .any(|t| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば"))
}

pub fn base_cond_holds(cond: BaseCond, tokens: &[Token], index: usize, head: &Token) -> bool {
    match cond {
        BaseCond::DativePersonal => is_dative_personal(head),
        BaseCond::NiPersonal => is_ni_case_personal(tokens, index, head),
        BaseCond::PersonDono => is_person_dono(tokens, index, head),
        BaseCond::WhoKa => is_who_ka(tokens, index, head),
        BaseCond::NondativeNoun => semantic_class::has_sym(head.surface.sym(), SemClass::NiNondativeNoun),
        BaseCond::PersonalPronounHead => is_personal_pronoun(head),
        BaseCond::CountedPerson => is_counted_person(tokens, index, head),
        BaseCond::ObjectPlacedOn => object_verb_ahead(tokens, index, SemClass::ObjectPlacingVerb),
        BaseCond::ObjectGivenTo => object_verb_ahead(tokens, index, SemClass::ObjectGivingVerb),
        BaseCond::TailClassDroppedInCompound => tokens[..index]
            .iter()
            .rposition(|token| std::ptr::eq(token, head))
            .is_some_and(|at| crate::noun_facet::drops_tail_class_in_compound(tokens, at)),
        BaseCond::SubjectBefore => {
            has_separate_subject(crate::transfer::context::clause_tokens_before(tokens, index))
        }
    }
}

fn is_genitive_from_person(tokens: &[Token], index: usize, head: &Token) -> bool {
    let followed_by_kara_no = tokens.get(index).is_some_and(|t| t.surface.as_ref() == "から")
        && tokens.get(index + 1).is_some_and(|t| t.surface.as_ref() == "の");
    followed_by_kara_no && semantic_class::has_base(&head.lemma, SemClass::FromGenitivePerson)
}

pub fn kara_no_modified_head(tokens: &[Token], index: usize) -> Option<&Token> {
    tokens
        .get(index + 1)
        .filter(|t| t.is_no_case_particle())?;
    tokens[(index + 2).min(tokens.len())..]
        .iter()
        .skip_while(|t| t.is(pos::PREFIX))
        .take_while(|t| t.is(pos::NOUN))
        .last()
}

pub fn from_particle_before_no(
    sense: FromSense,
    tokens: &[Token],
    index: usize,
) -> Option<ParticleKind> {
    let modified = kara_no_modified_head(tokens, index)?;
    let sent = [modified.surface.as_ref(), modified.lemma_base()]
        .into_iter()
        .any(|word| semantic_class::has(word, SemClass::FromSentNoun));
    match sense {
        FromSense::Person | FromSense::PersonSource if sent => {
            Some(ParticleKind::FromCame(FromSense::Person))
        }
        FromSense::Person | FromSense::PersonSource => Some(ParticleKind::Genitive),
        FromSense::Place if sent => Some(ParticleKind::FromCame(sense)),
        _ => None,
    }
}

pub fn is_from_person(tokens: &[Token], index: usize, head: &Token) -> bool {
    let person = || {
        is_personal(head)
            || koto_is_person(std::slice::from_ref(head))
            || is_person_dono(tokens, index, head)
    };
    if head.is(pos::PRONOUN) {
        return !semantic_class::has_any_sym(head.lemma.sym(), &[SemClass::DeicticPlacePronounNear, SemClass::DeicticDirectionPronoun]) && person();
    }
    if head.surface.as_ref() == "人" {
        return true;
    }
    if head.lemma.as_ref() == "等" {
        return false;
    }
    if is_futari_token(head) {
        return true;
    }
    if is_time_or_number_head(head) || is_counted_ordinal(tokens, index, head) {
        return false;
    }
    person()
}

fn is_counted_ordinal(tokens: &[Token], index: usize, head: &Token) -> bool {
    head.surface.as_ref() == "目" && index >= 2 && is_counter_pos(&tokens[index - 2])
}

const FROM_COND_COUNT: usize = EnumKind::FromCond.variant_count();
const DE_COND_COUNT: usize = EnumKind::DeCond.variant_count();
const DE_DEFAULT_COND_COUNT: usize = EnumKind::DeDefaultCond.variant_count();

struct FromSite<'a> {
    tokens: &'a [Token],
    index: usize,
    head: &'a Token,
    function_end: usize,
    head_at: &'a HeadAt<'a>,
    reading: OnceCell<NounClassReading>,
    known: [Cell<Option<bool>>; FROM_COND_COUNT],
}

impl<'a> FromSite<'a> {
    fn new(
        tokens: &'a [Token],
        index: usize,
        head: &'a Token,
        function_end: usize,
        head_at: &'a HeadAt<'a>,
    ) -> Self {
        Self {
            tokens,
            index,
            head,
            function_end,
            head_at,
            reading: OnceCell::new(),
            known: cond_slots(),
        }
    }

    fn reading(&self) -> &NounClassReading {
        self.reading.get_or_init(|| {
            if self.head.is(pos::NOUN_COMMON) {
                head_noun_classes_or_facets(self.tokens, self.index, self.head, self.head_at)
            } else {
                NounClassReading::Table(&[])
            }
        })
    }
}

impl MemoSite for FromSite<'_> {
    type Cond = FromCond;

    fn slots(&self) -> &[Cell<Option<bool>>] {
        &self.known
    }

    fn judge(&self, cond: FromCond) -> bool {
        let (tokens, index, head, function_end) = (self.tokens, self.index, self.head, self.function_end);
        match cond {
            FromCond::GenitivePerson => is_genitive_from_person(tokens, index, head),
            FromCond::AdjacentNaru => is_adjacent_naru(tokens, function_end),
            FromCond::AdjacentLightVerb => is_adjacent_light_verb(tokens, function_end),
            FromCond::CountedPersonChange => is_counted_person_change(tokens, index, function_end, head),
            FromCond::FromPerson => is_from_person(tokens, index, head),
            FromCond::PersonRangeOrFirst => is_person_range_or_first(tokens, index, function_end),
            FromCond::PassiveFollows => passive_follows(tokens, function_end),
            FromCond::CommonNounOrSuffix => head.is(pos::NOUN_COMMON) || head.is(pos::SUFFIX),
            FromCond::DativePersonal => is_dative_personal(head),
            FromCond::QuantityHead => is_from_quantity_head(tokens, index, head),
            FromCond::AmountRange => is_amount_range(tokens, index, head),
            FromCond::CountedOrdinal => is_counted_ordinal(tokens, index, head),
            FromCond::PhysicalPlace => is_physical_place_head(head),
            FromCond::Pronoun => head.is(pos::PRONOUN),
            FromCond::PlaceStart => place_starts(tokens, index, function_end),
            FromCond::RangeAhead => range_ahead(tokens, function_end),
            FromCond::MazuBefore => mazu_before(tokens, index),
            FromCond::TablePlaceSource => is_table_place_source(tokens, index, head, self.reading()),
            FromCond::PureTimeSource => is_pure_time_source(tokens, head, function_end, self.reading()),
            FromCond::PersonSourceNoun => is_person_source_noun(head, self.reading()),
            FromCond::FirstPerson => head.is(pos::PRONOUN) && head.is_first_person_pronoun(),
            FromCond::NoFollows => tokens.get(index + 1).is_some_and(Token::is_no_case_particle),
            FromCond::HouPerson => head.mark.hou_reading().person_settled() == Some(true),
            FromCond::CopulaFollows => copula_follows(tokens, index + 1),
            FromCond::PersonDoerBefore => {
                separate_subject_is_person(crate::transfer::context::clause_tokens_before(tokens, index))
            }
        }
    }
}

struct DeKindSite<'a> {
    tokens: &'a [Token],
    index: usize,
    head: &'a Token,
    classes: &'static [NounClass],
    default_instrumental: bool,
    head_at: &'a HeadAt<'a>,
    reading: OnceCell<NounClassReading>,
    known: [Cell<Option<bool>>; DE_COND_COUNT],
}

impl<'a> DeKindSite<'a> {
    fn new(
        tokens: &'a [Token],
        index: usize,
        head: &'a Token,
        classes: &'static [NounClass],
        default_instrumental: bool,
        head_at: &'a HeadAt<'a>,
    ) -> Self {
        Self {
            tokens,
            index,
            head,
            classes,
            default_instrumental,
            head_at,
            reading: OnceCell::new(),
            known: cond_slots(),
        }
    }

    fn reading(&self) -> &NounClassReading {
        self.reading
            .get_or_init(|| head_noun_classes_or_facets(self.tokens, self.index, self.head, self.head_at))
    }
}

impl MemoSite for DeKindSite<'_> {
    type Cond = DeCond;

    fn slots(&self) -> &[Cell<Option<bool>>] {
        &self.known
    }

    fn judge(&self, cond: DeCond) -> bool {
        let (tokens, index, head, classes) = (self.tokens, self.index, self.head, self.classes);
        match cond {
            DeCond::GroupHead => is_group_head(head, classes),
            DeCond::Totality => is_totality_head(head),
            DeCond::Counted => is_counted_group(classes, head),
            DeCond::People => is_people_group(classes, head),
            DeCond::Org => classes.contains(&NounClass::Org),
            DeCond::SubjectPlace => subject_is_place(tokens, index),
            DeCond::DefaultInstrumental => self.default_instrumental,
            DeCond::NominalHead => head.is(pos::NOUN_COMMON) || is_compound_noun_suffix(tokens, index, head),
            DeCond::DePlaceHead => is_de_place_head(head),
            DeCond::MeansOrStateHead => is_means_or_state_head(head),
            DeCond::Classified => !self.reading().is_empty() || self.holds(DeCond::VenueActivity),
            DeCond::Place => self.reading().holds(NounClass::Place),
            DeCond::CountedTally => is_counted_tally(tokens, index, head),
            DeCond::Vehicle => self.reading().holds(NounClass::Vehicle),
            DeCond::Container => self.reading().holds(NounClass::Container),
            DeCond::ActivityOrEvent => self.reading().holds_any(&[NounClass::Activity, NounClass::Event]),
            DeCond::AnswersInKind => answers_in_kind(tokens, index, head),
            DeCond::VenueActivity => semantic_class::has_base(&head.lemma, SemClass::DeActivityVenueNoun),
        }
    }
}

pub fn from_sense(
    tokens: &[Token],
    index: usize,
    head: &Token,
    function_end: usize,
    next: &NextVerb,
) -> FromSense {
    let clause_next = with_clause_verb(tokens, function_end, next);
    let head_at = HeadAt::new(tokens, head, index);
    let site = FromSite::new(tokens, index, head, function_end, &head_at);
    case_frame::lookup_from_sense(&clause_next, &head_at, |atom| match atom {
        FromAtom::Cond(cond) => site.holds(cond),
        FromAtom::Class(class) => head_class_holds(tokens, index, head, class),
    })
}

fn place_starts(tokens: &[Token], index: usize, function_end: usize) -> bool {
    tokens.get(index + 1).is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "が"))
        || tokens.get(function_end).is_some_and(|t| {
            t.is(pos::VERB) && semantic_class::has_sym(t.lemma.sym(), SemClass::PlaceStartVerb)
        })
}

pub(super) fn copula_follows(tokens: &[Token], at: usize) -> bool {
    let is_copula = tokens
        .get(at)
        .is_some_and(|t| t.is_da_or_desu_aux() && !matches!(t.surface.as_ref(), "で" | "なら"));
    let unfinished = tokens
        .get(at + 1)
        .is_some_and(|t| t.is_tara_aux() || matches!(t.surface.as_ref(), "て" | "って"));
    is_copula && !unfinished || tokens.get(at).is_some_and(Token::is_mitai_stem)
}

fn is_numeric_marker(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL)
        || token.is(pos::PRONOUN)
        || token.is(pos::PREFIX)
        || token
            .surface
            .as_ref()
            .chars()
            .all(|c| c.is_ascii_digit())
}

fn is_bare_counter_noun(tokens: &[Token], index: usize, head: &Token) -> bool {
    let counter_noun =
        head.is(pos::SUFFIX_NOMINAL_COUNTER) || head.is(pos::NOUN_COMMON_COUNTER_CAPABLE);
    counter_noun
        && !head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !semantic_class::has_sym(head.lemma.sym(), SemClass::TimeUnitLemma)
        && !semantic_class::has_sym(head.lemma.sym(), SemClass::FromTimeSpanLemma)
        && !index.checked_sub(2).and_then(|at| tokens.get(at)).is_some_and(is_numeric_marker)
}

fn is_from_quantity_head(tokens: &[Token], index: usize, head: &Token) -> bool {
    is_time_or_number_head(head) && !is_bare_counter_noun(tokens, index, head)
}

pub fn is_amount_head(head: &Token) -> bool {
    head.is(pos::NOUN_NUMERAL) || is_counter_pos(head)
}

fn is_time_or_sequence_unit(unit: &Token) -> bool {
    let lemma = unit.lemma_base();
    [SemClass::TimeUnitLemma, SemClass::FromTimeSpanLemma, SemClass::FromSequenceUnit]
        .into_iter()
        .any(|class| semantic_class::has(lemma, class))
}

fn is_amount_range(tokens: &[Token], index: usize, head: &Token) -> bool {
    let counted = head.is(pos::NOUN_NUMERAL)
        || is_counter_pos(head)
            && index
                .checked_sub(2)
                .and_then(|at| tokens.get(at))
                .is_some_and(|token| token.is(pos::NOUN_NUMERAL));
    if !counted || is_time_or_sequence_unit(head) || is_clock_reading(&tokens[..index]) {
        return false;
    }
    let counts_people = matches!(head.surface.as_ref(), "人" | "名");
    let after = tokens.get(index + 1..).unwrap_or_default();
    let mut amount = after.iter().skip_while(|t| t.is(pos::PREFIX));
    if !amount.next().is_some_and(|t| t.is(pos::NOUN_NUMERAL)) {
        return false;
    }
    amount
        .find(|t| !t.is(pos::NOUN_NUMERAL))
        .map_or(!counts_people, |unit| {
            !is_time_or_sequence_unit(unit) && (!counts_people || unit.surface == head.surface)
        })
}

fn is_clock_reading(before: &[Token]) -> bool {
    before
        .iter()
        .rfind(|token| !token.is(pos::NOUN_NUMERAL))
        .is_some_and(|token| token.surface.as_ref() == ":")
}

fn is_counted_tally(tokens: &[Token], index: usize, head: &Token) -> bool {
    let lemma = head.lemma_base();
    index >= 2
        && tokens[index - 2].is(pos::NOUN_NUMERAL)
        && (is_counter_pos(head) || semantic_class::has(lemma, SemClass::DeCountedNoun))
        && !semantic_class::has(lemma, SemClass::DePlaceUnit)
}

fn object_verb_ahead(tokens: &[Token], index: usize, class: SemClass) -> bool {
    let mut ahead = tokens
        .get(index..)
        .unwrap_or_default()
        .iter()
        .skip_while(|t| t.is(pos::PARTICLE))
        .skip_while(|t| t.is(pos::PREFIX) || t.is(pos::NOUN) || t.is(pos::SUFFIX));
    ahead.next().is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "を"))
        && ahead
            .next()
            .is_some_and(|t| t.is(pos::VERB) && semantic_class::has_base(&t.lemma, class))
}

fn is_counted_person(tokens: &[Token], index: usize, head: &Token) -> bool {
    head.surface.as_ref() == "人"
        && index
            .checked_sub(2)
            .and_then(|at| tokens.get(at))
            .is_some_and(|token| token.is(pos::NOUN_NUMERAL))
}

fn is_counted_person_change(
    tokens: &[Token],
    index: usize,
    function_end: usize,
    head: &Token,
) -> bool {
    is_counted_person(tokens, index, head)
        && tokens
            .get(function_end..)
            .unwrap_or_default()
            .iter()
            .take(CLAUSE_VERB_SCAN_TOKENS)
            .take_while(|t| !t.is(pos::PERIOD) && !t.is(pos::COMMA))
            .collect::<Vec<_>>()
            .windows(3)
            .any(|w| {
                w[0].is(pos::NOUN_NUMERAL)
                    && is_counter_pos(w[1])
                    && w[2].is_surface(pos::CASE_PARTICLE, "に")
            })
}

fn is_adjacent_light_verb(tokens: &[Token], function_end: usize) -> bool {
    tokens
        .get(function_end)
        .is_some_and(|t| t.is(pos::VERB) && matches!(t.lemma.as_ref(), "為る" | "遣る"))
}

fn is_adjacent_naru(tokens: &[Token], function_end: usize) -> bool {
    tokens.get(function_end).is_some_and(|t| t.is(pos::VERB) && t.lemma.as_ref() == "成る")
}

const PASSIVE_SCAN_TOKENS: usize = 6;
const CLAUSE_VERB_SCAN_TOKENS: usize = 8;

fn head_class_holds(tokens: &[Token], index: usize, head: &Token, class: SemClass) -> bool {
    let prefixed = index
        .checked_sub(2)
        .and_then(|at| tokens.get(at))
        .filter(|t| t.is(pos::PREFIX))
        .map(|prefix| format!("{}{}", prefix.surface, head.lemma_base()));
    semantic_class::has_base(&head.lemma, class)
        || prefixed.is_some_and(|word| semantic_class::has(&word, class))
}

struct ClauseVerb<'a> {
    token: &'a Token,
    sahen_noun: bool,
    voiced: bool,
}

fn clause_verb(tokens: &[Token], from: usize) -> Option<ClauseVerb<'_>> {
    let window = tokens.get(from..)?.iter().take(CLAUSE_VERB_SCAN_TOKENS);
    let mut tokens_in_clause = window.take_while(|t| !t.is(pos::PERIOD) && !t.is(pos::COMMA)).peekable();
    let mut after_quote = false;
    while let Some(token) = tokens_in_clause.next() {
        let names_the_next_noun = after_quote
            && is_toiu_say_verb(token)
            && tokens_in_clause.peek().is_some_and(|t| t.is(pos::NOUN));
        after_quote = token.is_quote_particle();
        if names_the_next_noun {
            continue;
        }
        let sahen_noun = token.is(pos::NOUN_COMMON_SURU_CAPABLE)
            && tokens_in_clause.peek().is_some_and(|t| t.is(pos::VERB) && t.lemma.as_ref() == "為る");
        if token.is(pos::VERB) || sahen_noun {
            if sahen_noun {
                tokens_in_clause.next();
            }
            let voiced = tokens_in_clause
                .peek()
                .is_some_and(|t| t.is_causative_aux() || t.is_passive_aux());
            return Some(ClauseVerb { token, sahen_noun, voiced });
        }
    }
    None
}

pub(super) fn with_clause_verb(tokens: &[Token], function_end: usize, next: &NextVerb) -> NextVerb {
    if next.lemma.is_some() {
        return *next;
    }
    let Some(ClauseVerb { token, sahen_noun, voiced }) =
        clause_verb(tokens, function_end)
    else {
        return *next;
    };
    let lemma = token.lemma.as_ref();
    let headword_text = headword_government_key_of(token, sahen_noun);
    let sense_key = GovernmentKey::of_lemma(lemma, sahen_noun);
    let sense_government = if voiced { next.sense_government } else { sense_key };
    NextVerb {
        lemma: case_frame::intern_lemma(lemma),
        lemma_text: sense_key,
        headword_text,
        classes: semantic_class::classes(lemma),
        sense_government,
        ..*next
    }
}

fn passive_follows(tokens: &[Token], from: usize) -> bool {
    tokens
        .iter()
        .skip(from)
        .take(PASSIVE_SCAN_TOKENS)
        .take_while(|t| !t.is(pos::SUPPLEMENTARY_SYMBOL) && !t.is(pos::SYMBOL))
        .any(|t| t.is(pos::AUX_VERB) && semantic_class::has_sym(t.lemma.sym(), SemClass::PassiveAuxLemma))
}

fn is_person_range_or_first(tokens: &[Token], index: usize, function_end: usize) -> bool {
    let bare_from = function_end == index + 1;
    let range = bare_from
        && tokens.get(function_end..).is_some_and(|rest| {
            let span = rest
                .iter()
                .take_while(|t| t.is(pos::NOUN) || t.is(pos::SUFFIX) || t.is(pos::PREFIX))
                .count();
            span > 0
                && rest.get(span).is_some_and(|t| t.is(pos::PARTICLE) && t.lemma.as_ref() == "まで")
                && is_range_person_end(&rest[span - 1])
        });
    let first = index >= 1
        && tokens[..index - 1]
            .iter()
            .rev()
            .take(2)
            .find(|t| !t.is(pos::BINDING_PARTICLE))
            .is_some_and(|t| semantic_class::has_sym(t.surface.sym(), SemClass::MazuAdverb));
    range || first
}

fn is_range_person_end(end: &Token) -> bool {
    end.is(pos::SUFFIX)
        || end.is(pos::NOUN_NUMERAL)
        || is_dative_personal(end)
        || noun_class::token_noun_classes(end).first() == Some(&NounClass::Person)
}

fn range_ahead(tokens: &[Token], function_end: usize) -> bool {
    tokens[function_end.min(tokens.len())..]
        .iter()
        .take(RANGE_SCAN_TOKENS)
        .find(|t| t.is(pos::PARTICLE) || t.is(pos::VERB) || t.is(pos::AUX_VERB) || t.is(pos::SUPPLEMENTARY_SYMBOL))
        .is_some_and(|t| t.is(pos::PARTICLE) && t.lemma.as_ref() == "まで")
}

fn mazu_before(tokens: &[Token], index: usize) -> bool {
    tokens[..index]
        .iter()
        .rev()
        .take(FIRST_SCAN_TOKENS)
        .take_while(|t| !t.is(pos::PERIOD))
        .any(|t| semantic_class::has_sym(t.surface.sym(), SemClass::MazuAdverb))
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct HeadSem(u16);

impl HeadSem {
    pub const PERSON_NARROW: HeadSem = HeadSem(1);
    pub const PERSON: HeadSem = HeadSem(1 << 1);
    pub const PLACE: HeadSem = HeadSem(1 << 2);
    pub const DE_PLACE: HeadSem = HeadSem(1 << 3);
    pub const ORG_SUFFIX: HeadSem = HeadSem(1 << 4);
    pub const TIME_OR_NUMBER: HeadSem = HeadSem(1 << 5);
    pub const DE_PLACE_CORE: HeadSem = HeadSem(1 << 6);
    pub const PHYSICAL_PLACE: HeadSem = HeadSem(1 << 7);
    pub const ORG: HeadSem = HeadSem(1 << 8);

    pub fn has(self, part: HeadSem) -> bool {
        self.0 & part.0 != 0
    }

    fn with(self, part: HeadSem, holds: bool) -> HeadSem {
        HeadSem(self.0 | if holds { part.0 } else { 0 })
    }
}

impl std::ops::BitOr for HeadSem {
    type Output = HeadSem;

    fn bitor(self, other: HeadSem) -> HeadSem {
        HeadSem(self.0 | other.0)
    }
}

pub fn head_sem(head: &Token, wanted: HeadSem) -> HeadSem {
    let shop_host = head.is_shop_host_honorific();
    let mut sem = HeadSem::default();
    if wanted.has(HeadSem::PERSON_NARROW) {
        sem = sem.with(HeadSem::PERSON_NARROW, !shop_host && person_narrow(head));
    }
    if wanted.has(HeadSem::PERSON) {
        sem = sem.with(HeadSem::PERSON, !shop_host && person_wide(head));
    }
    let place_parts = HeadSem::PLACE
        | HeadSem::DE_PLACE
        | HeadSem::DE_PLACE_CORE
        | HeadSem::PHYSICAL_PLACE;
    let needs_place = wanted.0 & place_parts.0 != 0;
    let place = needs_place && (shop_host || place_head(head));
    sem = sem.with(HeadSem::PLACE, wanted.has(HeadSem::PLACE) && place);
    if wanted.has(HeadSem::DE_PLACE) {
        sem = sem.with(HeadSem::DE_PLACE, de_place_head(head, place));
    }
    if wanted.has(HeadSem::DE_PLACE_CORE) {
        sem = sem.with(HeadSem::DE_PLACE_CORE, de_place_core_head(head, place));
    }
    if wanted.has(HeadSem::PHYSICAL_PLACE) {
        sem = sem.with(HeadSem::PHYSICAL_PLACE, physical_place_head(head, place));
    }
    if wanted.has(HeadSem::TIME_OR_NUMBER) {
        sem = sem.with(HeadSem::TIME_OR_NUMBER, time_or_number_head(head));
    }
    if wanted.has(HeadSem::ORG) {
        sem = sem.with(HeadSem::ORG, common_noun_in_class(head, SemClass::SemOrgExt));
    }
    sem
}

pub fn head_sem_at(tokens: &[Token], index: usize, head: &Token, wanted: HeadSem) -> HeadSem {
    head_sem(head, wanted).with(
        HeadSem::ORG_SUFFIX,
        wanted.has(HeadSem::ORG_SUFFIX) && org_suffix_head(tokens, index, head),
    )
}

pub fn is_ordinary_thing_head(head: &Token) -> bool {
    let reserved = HeadSem::PLACE
        | HeadSem::DE_PLACE
        | HeadSem::TIME_OR_NUMBER
        | HeadSem::ORG
        | HeadSem::PERSON;
    !head.is(pos::PRONOUN)
        && !head.is(pos::NOUN_PROPER)
        && head_sem(head, reserved) == HeadSem::default()
}

pub fn is_time_or_number_head(head: &Token) -> bool {
    head_sem(head, HeadSem::TIME_OR_NUMBER).has(HeadSem::TIME_OR_NUMBER)
}

fn is_adverbial_ni_head(head: &Token) -> bool {
    head.is(pos::ADJECTIVAL_NOUN_LIKE)
        || head.is(pos::SUFFIX_ADJECTIVAL_NOUN)
        || head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        || is_time_or_number_head(head)
}

pub fn is_adverbial_ni_content(content: &[Token]) -> bool {
    match (content.first(), content.last()) {
        (Some(first), Some(head)) => !first.is(pos::PRONOUN) && is_adverbial_ni_head(head),
        _ => false,
    }
}

fn time_or_number_head(head: &Token) -> bool {
    if head.is(pos::NOUN_NUMERAL)
        || head.is(pos::SUFFIX_NOMINAL_COUNTER)
        || head.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
        || head.is(pos::SUFFIX_NOMINAL_GENERAL)
            && semantic_class::has_sym(head.lemma.sym(), SemClass::TimeUnitLemma)
    {
        return true;
    }
    let surface = head.surface.as_ref();
    if !surface.is_empty()
        && surface
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ':' | '.'))
    {
        return true;
    }
    if head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) {
        return !semantic_class::has_sym(head.lemma.sym(), SemClass::SpatialAdverbialNoun);
    }
    if head.surface.as_ref().chars().count() >= 2
        && ends_with_time_period_kanji(head.surface.as_ref())
    {
        return true;
    }
    semantic_class::has_sym(head.lemma.sym(), SemClass::TimeBoundaryNoun)
}

fn ends_with_time_period_kanji(surface: &str) -> bool {
    let Some((start, _)) = surface.char_indices().next_back() else { return false };
    semantic_class::has(&surface[start..], SemClass::TimePeriodSuffixKanji)
}

pub fn is_personal(head: &Token) -> bool {
    head_sem(head, HeadSem::PERSON_NARROW).has(HeadSem::PERSON_NARROW)
}

fn person_narrow(head: &Token) -> bool {
    if head.is(pos::PRONOUN) {
        return semantic_class::has_sym(head.lemma.sym(), SemClass::PersonPronounHeadLemma);
    }
    if head.is(pos::NOUN_PROPER_PERSON) {
        return true;
    }
    if head.is(pos::SUFFIX_NOMINAL) {
        return semantic_class::has_sym(head.lemma.sym(), SemClass::HonorificPluralSuffix);
    }
    false
}

pub fn is_personal_pronoun(head: &Token) -> bool {
    is_personal(head)
        || (head.is(pos::PRONOUN)
            && [SemClass::PersonPronoun, SemClass::ArchaicPronoun].into_iter().any(|class| {
                semantic_class::has_sym(head.surface.sym(), class) || semantic_class::has_sym(head.lemma.sym(), class)
            }))
}

pub fn is_disparaged_pronoun(head: &Token) -> bool {
    head.is(pos::PRONOUN) && is_personal_pronoun(head) && !is_interrogative_pronoun(head)
}

pub fn is_person_dono(tokens: &[Token], index: usize, head: &Token) -> bool {
    head.surface.as_ref() == "殿"
        && index >= 2
        && std::ptr::eq(&tokens[index - 1], head)
        && tokens[index - 2].is(pos::NOUN_PROPER_PERSON)
}

pub fn is_who_ka(tokens: &[Token], index: usize, head: &Token) -> bool {
    head.surface.as_ref() == "か"
        && index >= 2
        && std::ptr::eq(&tokens[index - 1], head)
        && tokens[index - 2].is(pos::PRONOUN)
        && tokens[index - 2].lemma.as_ref() == "誰"
}

pub fn is_impersonal_ni_object(head: &Token) -> bool {
    head.is(pos::SURU_CAPABLE)
        || semantic_class::has_sym(head.surface.sym(), SemClass::NiImpersonalObject)
        || semantic_class::has_base(&head.lemma, SemClass::NiImpersonalObject)
}

fn is_ni_addressee_noun(token: &Token) -> bool {
    semantic_class::has_sym(token.surface.sym(), SemClass::NiAddresseeNoun)
        || semantic_class::has_base(&token.lemma, SemClass::NiAddresseeNoun)
}

fn inherits_person_before(tokens: &[Token], index: usize, head: &Token) -> bool {
    let Some(head_at) = index.checked_sub(1).filter(|&at| std::ptr::eq(&tokens[at], head)) else {
        return false;
    };
    if !semantic_class::has_sym(head.surface.sym(), SemClass::PersonInheritingHead)
        && !semantic_class::has_base(&head.lemma, SemClass::PersonInheritingHead)
    {
        return false;
    }
    let noun_at = match head_at.checked_sub(1) {
        Some(at) if tokens[at].is_no_case_particle() => at.checked_sub(1),
        before => before,
    };
    noun_at.map(|at| &tokens[at]).is_some_and(|noun| is_dative_personal(noun) || is_ni_addressee_noun(noun))
}

pub fn is_ni_case_personal(tokens: &[Token], index: usize, head: &Token) -> bool {
    is_ni_personal(head) || is_ni_addressee_noun(head) || inherits_person_before(tokens, index, head)
}

pub fn ni_particle_is_person(tokens: &[Token], index: usize) -> bool {
    let Some(head) = index.checked_sub(1).and_then(|at| tokens.get(at)) else {
        return false;
    };
    [BaseCond::NiPersonal, BaseCond::PersonDono, BaseCond::WhoKa]
        .into_iter()
        .any(|cond| base_cond_holds(cond, tokens, index, head))
}

pub fn is_ni_personal(head: &Token) -> bool {
    is_dative_personal(head)
        || (head.is(pos::NOUN_COMMON)
            && (semantic_class::has_sym(head.surface.sym(), SemClass::ThingOrPerson)
                || semantic_class::has_base(&head.lemma, SemClass::ThingOrPerson)))
}

pub fn has_person_tail_evidence(head: &Token) -> bool {
    if head.is(pos::SUFFIX) {
        return is_person_suffix(head);
    }
    head.is(pos::NOUN_COMMON) && is_person_noun_tail(head)
}

fn is_person_suffix(head: &Token) -> bool {
    let with_reading = format!("{}{}", head.surface, head.kana);
    semantic_class::has_sym(head.surface.sym(), SemClass::PersonSuffix)
        || semantic_class::has(&with_reading, SemClass::PersonSuffixReading)
}

pub fn is_uncounted_person_suffix(content: &[Token]) -> bool {
    let [.., before, last] = content else { return false };
    let with_reading = format!("{}{}", last.surface, last.kana);
    last.is(pos::SUFFIX)
        && !before.is(pos::NOUN_NUMERAL)
        && semantic_class::has(&with_reading, SemClass::PersonSuffixUncounted)
}

fn is_person_noun_tail(head: &Token) -> bool {
    semantic_class::ends_with_class(head.surface.as_ref(), SemClass::PersonNounTail)
        && !semantic_class::ends_with_class(head.surface.as_ref(), SemClass::PersonTailException)
}

pub fn is_dative_personal(head: &Token) -> bool {
    head_sem(head, HeadSem::PERSON).has(HeadSem::PERSON)
}

fn person_wide(head: &Token) -> bool {
    if head.lemma.as_ref() == "等" {
        return false;
    }
    if semantic_class::has_sym(head.surface.sym(), SemClass::ThingOrPerson) {
        return false;
    }
    if let Some(settled) = head.mark.hou_reading().person_settled() {
        return settled;
    }
    if head.mark.hou() == crate::token::HouSense::Person {
        return true;
    }
    if person_narrow(head) || koto_is_person(std::slice::from_ref(head)) {
        return true;
    }
    if head.is(pos::NOUN_COMMON) || head.is(pos::PRONOUN) {
        return semantic_class::has_sym(head.surface.sym(), SemClass::Person)
            || semantic_class::has_base(&head.lemma, SemClass::Person)
            || (head.is(pos::NOUN_COMMON)
                && (semantic_class::has_sym(head.surface.sym(), SemClass::PersonNounExt)
                    || semantic_class::has_base(&head.lemma, SemClass::PersonNounExt)))
            || (head.is(pos::PRONOUN)
                && !semantic_class::has_base(&head.lemma, SemClass::DeicticDirectionPronoun)
                && crate::noun_class::token_noun_classes(head).contains(&crate::noun_class::NounClass::Person))
            || is_person_noun_tail(head);
    }
    if head.is(pos::SUFFIX) {
        return is_person_suffix(head)
            || (semantic_class::has_sym(head.surface.sym(), SemClass::PluralPersonSurface)
                && semantic_class::has_sym(head.lemma.sym(), SemClass::PluralPersonLemma));
    }
    false
}

pub fn is_what_counter_before(tokens: &[Token], index: usize) -> bool {
    index >= 2
        && is_counter_pos(&tokens[index - 1])
        && tokens[index - 2].is_lemma(pos::NOUN_NUMERAL, "何")
}

pub fn is_futari_token(token: &Token) -> bool {
    token.is(pos::NOUN) && token.lemma.as_ref() == "二人"
}

pub fn clause_ends_after(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    tokens.get(bunsetsu.span.end).is_none_or(|next| {
        is_punctuation(next)
            && !semantic_class::has_sym(next.surface.sym(), SemClass::OpeningBracketMark)
    })
}

#[derive(Clone, Copy)]
struct DeSite<'a> {
    tokens: &'a [Token],
    bunsetsu: &'a Bunsetsu,
    previous: &'a Token,
}

impl<'a> DeSite<'a> {
    fn at(&self, back: usize) -> Option<&'a Token> {
        self.bunsetsu.content.start.checked_sub(back).map(|i| &self.tokens[i])
    }

    fn back_matches(&self, back: usize, matches: impl FnOnce(&'a Token) -> bool) -> bool {
        self.at(back).is_some_and(matches)
    }

    fn back_run<const N: usize>(&self, first_back: usize) -> Option<[&'a Token; N]> {
        let nearest = self.bunsetsu.content.start.checked_sub(first_back)?;
        nearest.checked_sub(N.saturating_sub(1))?;
        Some(std::array::from_fn(|offset| &self.tokens[nearest - offset]))
    }

    fn cham_ira_text(&self) -> &'static str {
        let comma = self.tokens.get(self.bunsetsu.span.end).is_some_and(|t| t.is(pos::COMMA));
        if clause_ends_after(self.tokens, self.bunsetsu) && !comma {
            "참이라서"
        } else {
            "참이라"
        }
    }
}

fn retro_tokoro_vol_think(site: DeSite) -> Option<NominalChainMatch> {
    let [verb, to, volitional] = site.back_run(2)?;
    (verb.is(pos::VERB)
        && ((verb.lemma.as_ref() == "思う" && verb.form == CForm::CONTINUATIVE_SOKUONBIN)
            || (verb.lemma.as_ref() == "為る" && verb.form.is_plain(JaForm::Continuative)))
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && volitional.is(pos::VERB)
        && volitional.form.is(JaForm::Volitional))
    .then(|| {
        NominalChainMatch::fixed("참에", "chain.retro_tokoro_vol")
            .with_effect(ChainEffect::JoinPrevious(Retro::TokoroVol { think_tokens: 2 }))
    })
}

fn retro_tokoro_vol_iru(site: DeSite) -> Option<NominalChainMatch> {
    let [iru, te, omou, to, volitional] = site.back_run(2)?;
    (iru.is(pos::VERB)
        && iru.lemma.as_ref() == "居る"
        && te.is_te_de()
        && omou.is(pos::VERB)
        && omou.lemma.as_ref() == "思う"
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && volitional.is(pos::VERB)
        && volitional.form.is(JaForm::Volitional))
    .then(|| {
        NominalChainMatch::fixed(site.cham_ira_text(), "chain.retro_tokoro_vol")
            .with_effect(ChainEffect::JoinPrevious(Retro::TokoroVol { think_tokens: 4 }))
    })
}

fn retro_tokoro_ing(site: DeSite) -> Option<NominalChainMatch> {
    let progressive = site.back_matches(2, |t| {
        t.is_lemma(pos::AUX_VERB, "てる") && t.form.is_plain(JaForm::Continuative)
    }) || (site.back_matches(2, |t| {
        t.is(pos::VERB) && t.lemma.as_ref() == "居る" && t.form.is_plain(JaForm::Continuative)
    }) && site.back_matches(3, Token::is_te_de));
    progressive.then(|| {
        NominalChainMatch::fixed(site.cham_ira_text(), "chain.retro_tokoro_ing")
            .with_effect(ChainEffect::JoinPrevious(Retro::TokoroIng))
    })
}

fn is_kana_tokoro(token: &Token) -> bool {
    token.is(pos::NOUN)
        && token.lemma_untagged() == "所"
        && !token.surface.chars().any(is_kanji_char)
}

pub fn mark_tokoro_copula_join(
    chain: &mut NominalChainMatch,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) {
    let plain_copula = chain.effect == ChainEffect::Plain
        && chain.particles.is_empty()
        && matches!(chain.tail, NominalTail::Copula(_));
    if plain_copula
        && matches!(bunsetsu.content(tokens), [tokoro] if is_kana_tokoro(tokoro))
        && is_tokoro_copula_aspect_site(
            tokens,
            bunsetsu.span.start,
            bunsetsu.function(tokens),
            &quote_next,
        )
    {
        chain.effect = ChainEffect::JoinPrevious(Retro::TokoroCopula);
    }
}

fn retro_tokoro_ni_volitional(site: DeSite) -> Option<NominalChainMatch> {
    let iru_back = if site.previous.is_ta_aux() { 2 } else { 1 };
    let [iru, te, suru, to, volitional] = site.back_run(iru_back)?;
    (iru.is(pos::VERB)
        && iru.lemma.as_ref() == "居る"
        && te.is_te_de()
        && suru.is(pos::VERB)
        && suru.lemma.as_ref() == "為る"
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && volitional.is(pos::VERB)
        && volitional.form.is(JaForm::Volitional))
    .then(|| {
        NominalChainMatch::fixed("참에", "chain.retro_tokoro_ni_vol").with_effect(
            ChainEffect::JoinPrevious(Retro::TokoroVol { think_tokens: iru_back + 2 }),
        )
    })
}

fn is_tokoro_place_context(site: DeSite) -> bool {
    site.back_matches(2, |t| {
        t.is(pos::VERB) && semantic_class::has_text(t.lemma.text(), SemClass::TokoroPlaceVerb)
    }) || (site.back_matches(2, |t| t.is(pos::VERB) && t.lemma.as_ref() == "為る")
        && site.back_matches(3, |t| t.is_surface(pos::CASE_PARTICLE, "と")))
}

fn tokoro_de_fixed(site: DeSite, dictionary: &Dictionary, content: &[Token]) -> Option<NominalChainMatch> {
    let previous = site.previous;
    if previous.mark.retag == Some(crate::token::RetagMark::TokoroYangbo) {
        return Some(NominalChainMatch::fixed("봤자", "lex.tokoro_yangbo"));
    }
    if !previous.is_ta_aux() || !previous.form.is_plain(JaForm::Adnominal) {
        return None;
    }
    if let Some(retro) = retro_tokoro_vol_think(site).or_else(|| retro_tokoro_vol_iru(site)) {
        return Some(retro);
    }
    if let Some(retro) = retro_tokoro_ing(site) {
        return Some(retro);
    }
    if is_tokoro_place_context(site) {
        return Some(NominalChainMatch {
            words: translate_content_words(dictionary, content),
            particles: vec![ParticleKind::Locative],
            rule_id: "chain.tokoro_de_locative",
            ..Default::default()
        });
    }
    Some(NominalChainMatch::fixed("참에", "lex.tokoro_de_cham"))
}

fn wake_toiu_match(site: DeSite) -> NominalChainMatch {
    let ends_here = |t: Option<&Token>| t.is_none_or(is_punctuation);
    let is_to = |t: &Token| t.is_surface(pos::CASE_PARTICLE, "と");
    let standalone = if site.back_matches(2, is_to) {
        ends_here(site.at(3))
    } else if site.back_matches(2, is_punctuation) && site.back_matches(3, is_to) {
        ends_here(site.at(4))
    } else {
        ends_here(site.at(2))
    };
    if standalone {
        return NominalChainMatch::fixed("그런 이유로", "chain.retro_wake_toiu")
            .with_effect(ChainEffect::JoinPrevious(Retro::WakeToiu));
    }
    NominalChainMatch::fixed("거라서", "lex.wake_de_geora")
}

fn wake_de_fixed(site: DeSite) -> Option<NominalChainMatch> {
    let previous = site.previous;
    if previous.is(pos::ADNOMINAL)
        && previous.is_deictic_adnominal_lemma()
    {
        return Some(NominalChainMatch::fixed("이유로", "lex.wake_de_reason"));
    }
    if previous.is_tsuu_aux()
        && semantic_class::has_sym(previous.surface.sym(), SemClass::TteVariantSurface)
    {
        return Some(
            NominalChainMatch::fixed("그래서", "chain.retro_wake_tte")
                .with_effect(ChainEffect::JoinPrevious(Retro::WakeTte)),
        );
    }
    if previous.is(pos::VERB)
        && previous.lemma.as_ref() == "言う"
        && previous.form.is_plain(JaForm::Adnominal)
    {
        return Some(wake_toiu_match(site));
    }
    if previous.is_da_aux()
        && previous.surface.as_ref() == "な"
        && site.back_matches(2, |t| {
            semantic_class::has_sym(t.surface.sym(), SemClass::ParticleTteSurface)
        })
    {
        return Some(
            NominalChainMatch::fixed("그런 이유로", "chain.retro_wake_tena")
                .with_effect(ChainEffect::JoinPrevious(Retro::WakeTena)),
        );
    }
    let adnominal = previous.form.is(JaForm::Adnominal)
        || previous.form.is(JaForm::Terminal);
    if adnominal && (previous.is(pos::VERB) || previous.is(pos::ADJECTIVE) || previous.is(pos::AUX_VERB)) {
        return Some(NominalChainMatch::fixed("거라서", "lex.wake_de_geora"));
    }
    None
}

pub fn formal_noun_de_fixed(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
) -> Option<NominalChainMatch> {
    let content = bunsetsu.content(tokens);
    let function = bunsetsu.function(tokens);
    let start = bunsetsu.content.start;
    if start == 0 || !matches!(bunsetsu.rule_id, SegRule::Nominal) {
        return None;
    }
    let previous = &tokens[start - 1];
    if is_punctuation(previous) {
        return None;
    }
    let [head] = content else {
        return None;
    };
    let site = DeSite { tokens, bunsetsu, previous };
    if head.is(pos::NOUN)
        && head.surface.as_ref() == "ところ"
        && matches!(function, [de] if de.is_surface(pos::CASE_PARTICLE, "で"))
    {
        return tokoro_de_fixed(site, dictionary, content);
    }
    if head.is(pos::NOUN)
        && head.surface.as_ref() == "ところ"
        && matches!(function, [ni] if ni.is_surface(pos::CASE_PARTICLE, "に"))
    {
        return retro_tokoro_ni_volitional(site);
    }
    if head.is(pos::NOUN)
        && semantic_class::has_sym(head.surface.sym(), SemClass::WakeNoun)
        && match function {
            [de] => de.is_de_copula_or_case(),
            [de, sa] => de.is_de_copula_or_case() && sa.is_surface(pos::FINAL_PARTICLE, "さ"),
            _ => false,
        }
    {
        return wake_de_fixed(site);
    }
    None
}

#[derive(Clone, Copy)]
struct KuraiShape {
    topic: bool,
    evaluative: bool,
    trails_off: bool,
}

impl KuraiShape {
    fn of(tokens: &[Token], bunsetsu: &Bunsetsu, trails_off: bool) -> Option<Self> {
        let function = bunsetsu.function(tokens);
        let is_kurai =
            |t: &Token| t.is(pos::ADVERBIAL_PARTICLE) && semantic_class::has_sym(t.surface.sym(), SemClass::KuraiSurface);
        let evaluative = tokens.get(bunsetsu.span.end).is_some_and(|next| {
            semantic_class::has_sym(next.lemma.sym(), SemClass::SufficientWordLemma)
        });
        let topic = match function {
            [kurai, de, wa] => is_kurai(kurai) && de.is_de_copula_or_case() && wa.is_lemma(pos::BINDING_PARTICLE, "は"),
            [kurai, ja] => {
                is_kurai(kurai)
                    && ja.has_ja_surface()
                    && (ja.is(pos::CASE_PARTICLE) || ja.is_da_aux())
                    && !super::negation_follows(tokens, bunsetsu.span.end)
            }
            _ => false,
        };
        let plain = matches!(function, [kurai, de] if is_kurai(kurai) && de.is_de_copula_or_case());
        let span_to_predicate = plain
            && !evaluative
            && !trails_off
            && matches!(bunsetsu.content(tokens), [.., number, unit]
                if number.is(pos::NOUN_NUMERAL)
                    && semantic_class::has(unit.lemma_base(), SemClass::DurationUnitLemma))
            && tokens.get(bunsetsu.span.end).is_some_and(|next| {
                next.is(pos::VERB) || next.is(pos::NOUN_COMMON_SURU_CAPABLE)
            });
        (topic || (plain && !span_to_predicate)).then_some(Self { topic, evaluative, trails_off })
    }

    fn suffix_text(self) -> &'static str {
        if self.topic {
            "정도로는"
        } else if self.evaluative {
            "정도면"
        } else if self.trails_off {
            "정도라서"
        } else {
            "정도로"
        }
    }
}

fn surface_key(tokens: &[Token]) -> String {
    tokens.iter().map(|t| t.surface.as_ref()).collect::<Vec<&str>>().join(" ")
}

fn kurai_de_match(
    dictionary: &Dictionary,
    content: &[Token],
    shape: KuraiShape,
) -> Option<NominalChainMatch> {
    if let [pronoun] = content
        && pronoun.is(pos::PRONOUN)
        && let Some(row) = idiom_value(Idiom::KuraiDe, KeyKind::Lemma, pronoun.lemma.as_ref())
    {
        let text = format!("{} {}", row.korean, shape.suffix_text());
        return Some(NominalChainMatch::fixed(text, "lex.kurai_de_pronoun"));
    }
    if !content[0].is(pos::SUFFIX)
        && content.iter().all(|t| t.is(pos::NOUN) || t.is(pos::SUFFIX) || (shape.topic && t.is(pos::PRONOUN)))
    {
        let mut words = translate_content_words(dictionary, content);
        if words.is_empty() || words.iter().any(|word| word.unknown) {
            return None;
        }
        words.push(NominalWord::plain(shape.suffix_text(), "lex.kurai_de"));
        return Some(NominalChainMatch {
            words,
            rule_id: "chain.kurai_de_noun",
            ..Default::default()
        });
    }
    None
}

fn kiri_de_alone_or_pair(content: &[Token], function: &[Token]) -> Option<NominalChainMatch> {
    let [kiri, de] = function else {
        return None;
    };
    if !(kiri.is(pos::ADVERBIAL_PARTICLE) && kiri.lemma.as_ref() == "きり" && de.is_de_copula_or_case()) {
        return None;
    }
    let number_person = |count: u32| {
        matches!(content, [number, person]
            if number.is(pos::NOUN_NUMERAL)
                && person.surface.as_ref() == "人"
                && native_headcount(number.surface.as_ref()) == Some(count))
    };
    let alone = matches!(content, [one]
        if one.is(pos::NOUN) && semantic_class::has_sym(one.lemma.sym(), SemClass::HitoriLemma))
        || number_person(1);
    if alone {
        return Some(NominalChainMatch::fixed("혼자서", "lex.hitori_kiri"));
    }
    if number_person(2) {
        return Some(NominalChainMatch::fixed("단둘이서", "lex.futari_kiri_de"));
    }
    if content.len() < 2 {
        return None;
    }
    let korean = headcount_de(content)?.only()?;
    Some(NominalChainMatch::fixed(korean, "lex.counted_kiri_de"))
}

fn sore_kkiri_match(content: &[Token], function: &[Token]) -> Option<NominalChainMatch> {
    if let [sore] = content
        && sore.is(pos::PRONOUN)
        && sore.lemma.as_ref() == "其れ"
        && let [kiri, desho] = function
        && kiri.is(pos::ADVERBIAL_PARTICLE)
        && kiri.lemma.as_ref() == "きり"
        && desho.is_desho_casual()
    {
        return Some(NominalChainMatch::fixed("그걸로 끝이지", "lex.sore_kkiri"));
    }
    None
}

pub fn kurai_kiri_de_fixed(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
) -> Option<NominalChainMatch> {
    let content = bunsetsu.content(tokens);
    let function = bunsetsu.function(tokens);
    let trails_off = || {
        tokens.get(bunsetsu.span.end).is_some_and(|next| {
            semantic_class::has_sym(next.surface.sym(), SemClass::EllipsisTriplePeriodMark)
        })
    };
    if let Some(ConstructionOp::KuraiKiriDe { kiri }) = bunsetsu.own_op() {
        if kiri {
            return Some(NominalChainMatch::fixed("게 다라서", "lex.kiri_de"));
        }
        let text = if trails_off() { "정도라서" } else { "정도로" };
        return Some(NominalChainMatch::fixed(text, "lex.kurai_de"));
    }
    if !matches!(bunsetsu.rule_id, SegRule::Nominal | SegRule::CompoundNoun)
        || !matches!(function.len(), 2 | 3)
    {
        return None;
    }
    if let Some(shape) = KuraiShape::of(tokens, bunsetsu, trails_off())
        && !content.is_empty()
    {
        return kurai_de_match(dictionary, content, shape);
    }
    kiri_de_alone_or_pair(content, function).or_else(|| sore_kkiri_match(content, function))
}

pub fn futari_kiri_korean(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<Cow<'static, str>> {
    let all = &tokens[bunsetsu.content.start..bunsetsu.function.end];
    if !all.iter().skip(1).take(2).any(|token| token.is(pos::ADVERBIAL_PARTICLE)) {
        return None;
    }
    let before_time_head = tokens
        .get(bunsetsu.function.end)
        .is_some_and(predicate_chain::is_time_head_noun);
    let genitive_or_stay = |genitive: &'static str, stay: &'static str| {
        if before_time_head { stay } else { genitive }
    };
    if let [number, person, kiri, no] = all
        && number.is(pos::NOUN_NUMERAL)
        && person.surface.as_ref() == "人"
        && kiri.is(pos::ADVERBIAL_PARTICLE)
        && kiri.lemma.as_ref() == "きり"
        && no.is_no_case_particle()
    {
        let count = number.surface.as_ref();
        return match native_headcount(count) {
            Some(2) => Some(genitive_or_stay("단둘만의", "단둘이 있을").into()),
            Some(1) => Some(genitive_or_stay("혼자만의", "혼자 있을").into()),
            _ if before_time_head && is_digit_number(count) => Some(format!("{count}명만 있을").into()),
            _ => None,
        };
    }
    if let [one, kiri, no] = all
        && one.is(pos::NOUN)
        && semantic_class::has_sym(one.lemma.sym(), SemClass::HitoriLemma)
        && kiri.is(pos::ADVERBIAL_PARTICLE)
        && kiri.lemma.as_ref() == "きり"
        && no.is_no_case_particle()
    {
        return Some(genitive_or_stay("혼자만의", "혼자 있을").into());
    }
    let [futari, kiri, rest @ ..] = all else {
        return None;
    };
    let is_de = |token: &Token| token.is_de_copula_or_case();
    if is_futari_token(futari)
        && kiri.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && matches!(rest, [de] if is_de(de))
    {
        return Some("둘이서만".into());
    }
    if !is_futari_token(futari)
        || !(kiri.is(pos::ADVERBIAL_PARTICLE) && kiri.lemma.as_ref() == "きり")
        || bunsetsu.content.end - bunsetsu.content.start > 2
    {
        return None;
    }
    let korean = match rest {
        [] => Some("단둘"),
        [de] if is_de(de) => Some("단둘이"),
        [de, ha] if is_de(de) && ha.is_lemma(pos::BINDING_PARTICLE, "は") => Some("단둘이서는"),
        [de, mo] if is_de(de) && mo.is_surface(pos::BINDING_PARTICLE, "も") => Some("단둘이서도"),
        [no] if no.is_no_case_particle() => {
            Some(genitive_or_stay("단둘만의", "단둘이 있을"))
        }
        [nara] if nara.is_da_aux() && nara.form.is_plain(JaForm::Conditional) => {
            Some("단둘이라면")
        }
        [da] if da.is_copula(CopulaForm::Plain) => Some("단둘이다"),
        [da, kara]
            if da.is_copula(CopulaForm::Plain)
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から") =>
        {
            Some("단둘이니까")
        }
        [ni] if ni.is_surface(pos::CASE_PARTICLE, "に") => Some("단둘이"),
        _ => None,
    };
    korean.map(Cow::Borrowed)
}

pub fn koso_idiom(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<&'static str> {
    let [pron] = bunsetsu.content(tokens) else {
        return None;
    };
    if !pron.is(pos::PRONOUN) {
        return None;
    }
    let function = bunsetsu.function(tokens);
    let koso_only = matches!(function, [k] if k.is_surface(pos::BINDING_PARTICLE, "こそ"));
    let koso_ga = matches!(function, [k, p]
        if k.is_surface(pos::BINDING_PARTICLE, "こそ")
            && (p.is_surface(pos::CASE_PARTICLE, "が") || p.is_lemma(pos::BINDING_PARTICLE, "は")));
    if !(koso_only || koso_ga) {
        return None;
    }
    let row = idiom_value(Idiom::Koso, KeyKind::Surface, pron.surface.as_ref())?;
    let after = &tokens[bunsetsu.function.end..];
    match pron.surface.as_ref() {
        "それ" => {
            let adverb = koso_only
                && after.first().is_some_and(|t| !t.is(pos::SUPPLEMENTARY_SYMBOL) && !t.is(pos::PARTICLE) && !t.is(pos::AUX_VERB));
            Some(row.pick(adverb))
        }
        "こちら" => {
            let rest = if after.first().is_some_and(|t| t.is(pos::COMMA)) { &after[1..] } else { after };
            let text: String = rest.iter().take(4).map(|t| t.surface.as_ref()).collect();
            let greeting = semantic_class::starts_with_class(&text, SemClass::KosoGreetingStart);
            (koso_only && greeting)
                .then(|| row.pick(sentence_is_polite(tokens, bunsetsu.content.start)))
        }
        _ => Some(row.korean),
    }
}

fn ato_wa_idiom(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<String> {
    if let [ha] = bunsetsu.function(tokens)
        && ha.is_lemma(pos::BINDING_PARTICLE, "は")
        && matches!(bunsetsu.content(tokens), [ato] if ato.is(pos::NOUN) && ato.lemma.as_ref() == "後")
        && super::super::super::bunsetsu::ato_after_modifier(tokens, bunsetsu.content.start)
    {
        return Some("후에는".to_string());
    }
    None
}

fn mama_de_idiom(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<String> {
    if let [mama] = bunsetsu.content(tokens)
        && mama.is(pos::NOUN)
        && semantic_class::has_sym(mama.surface.sym(), SemClass::MamaNmamaSurface)
        && let Some((de, rest)) = bunsetsu.function(tokens).split_first()
        && (de.is(pos::CASE_PARTICLE) || de.is_da_aux())
        && semantic_class::has_sym(de.surface.sym(), SemClass::DeJaSurface)
        && matches!(rest, [] | [_])
        && bunsetsu.content.start > 0
        && !tokens[bunsetsu.content.start - 1].is(pos::SUPPLEMENTARY_SYMBOL)
        && tokens
            .get(bunsetsu.function.end)
            .is_none_or(|next| {
                !semantic_class::has_sym(next.lemma.untagged_sym(), SemClass::ExistencePairWord)
                    && !next.surface.starts_with("なか")
                    && !next.surface.starts_with("なけ")
            })
    {
        let (applies, topic) = match rest {
            [] => (true, de.surface.as_ref() == "じゃ"),
            [ha] => {
                let wa = ha.is_lemma(pos::BINDING_PARTICLE, "は") && de.surface.as_ref() == "で";
                (wa, wa)
            }
            _ => (false, false),
        };
        let adnominal = tokens[bunsetsu.content.start - 1].is_plain_adnominal_predicate();
        if applies {
            let base = if adnominal { "채로" } else { "그대로" };
            return Some(if topic { format!("{base}는") } else { base.to_string() });
        }
    }
    None
}

fn shotai_de_idiom(content: &[Token]) -> Option<&'static str> {
    let [word] = content else {
        return None;
    };
    let lemma = word.lemma.as_ref();
    let noun_row = word
        .is(pos::NOUN)
        .then(|| idiom_value(Idiom::ShotaiDe, KeyKind::Lemma, lemma))
        .flatten();
    noun_row
        .or_else(|| idiom_value(Idiom::ShotaiDeAnyPos, KeyKind::Lemma, lemma))
        .map(|row| row.korean)
}

fn mama_iru_idiom(tokens: &[Token], bunsetsu: &Bunsetsu, content: &[Token]) -> Option<&'static str> {
    if let Some(mama) = content.last()
        && mama.is(pos::NOUN) && mama.surface.as_ref() == "まま"
        && tokens
            .get(bunsetsu.function.end)
            .is_some_and(|next| next.is_lemma(pos::VERB_NON_INDEPENDENT, "居る"))
    {
        let before = bunsetsu.content.start.checked_sub(1).and_then(|i| tokens.get(i));
        let adnominal = before.is_some_and(Token::is_plain_adnominal_predicate);
        let key = surface_key(content);
        return idiom_value(Idiom::MamaIru, KeyKind::Surface, &key).map(|row| row.pick(adnominal));
    }
    None
}

fn is_totality_noun(noun: &Token, class: SemClass) -> bool {
    noun.is(pos::NOUN) && semantic_class::has_base(&noun.lemma, class)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClausePredicate {
    Verbal,
    Nominal,
    Other,
}

fn clause_predicate_after(rest: &[Token]) -> ClausePredicate {
    let clause: Vec<&Token> = rest
        .iter()
        .take_while(|token| !token.is(pos::SYMBOL) && !token.is(pos::SUPPLEMENTARY_SYMBOL))
        .collect();
    if clause.iter().any(|token| token.is(pos::VERB)) {
        return ClausePredicate::Verbal;
    }
    let nominal_only = clause
        .iter()
        .all(|token| token.is(pos::NOUN) || token.is(pos::PREFIX) || token.is(pos::SUFFIX) || token.is(pos::AUX_VERB));
    if nominal_only && clause.iter().any(|token| token.is(pos::NOUN)) {
        ClausePredicate::Nominal
    } else {
        ClausePredicate::Other
    }
}

fn all_subject_de_idiom(rest: &[Token]) -> &'static str {
    match clause_predicate_after(rest) {
        ClausePredicate::Verbal => "다 함께",
        ClausePredicate::Nominal => "전원",
        ClausePredicate::Other => "전원이",
    }
}

fn case_de_idiom(content: &[Token], rest: &[Token]) -> Option<&'static str> {
    match content {
        [noun] if is_totality_noun(noun, SemClass::DeTogetherNoun) => Some("다 같이"),
        [noun, honorific]
            if is_totality_noun(noun, SemClass::DeTogetherNoun) && honorific.is(pos::SUFFIX) =>
        {
            Some("다 같이")
        }
        [noun] if is_totality_noun(noun, SemClass::DeAllSubjectNoun) => Some(all_subject_de_idiom(rest)),
        _ => case_de_table(content),
    }
}

fn case_de_table(content: &[Token]) -> Option<&'static str> {
    let row = match content {
        [noun] if noun.is(pos::NOUN) => {
            idiom_value(Idiom::CaseDe, KeyKind::Lemma, noun.lemma.as_ref())
                .or_else(|| idiom_value(Idiom::CaseDe, KeyKind::Surface, noun.surface.as_ref()))
        }
        [_] => None,
        _ => idiom_value(Idiom::CaseDe, KeyKind::Surface, &surface_key(content)),
    };
    row.map(|row| row.korean)
}

pub fn noun_de_idiom(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<String> {
    if !matches!(bunsetsu.function(tokens).len(), 1 | 2) {
        return None;
    }
    if let Some(korean) = ato_wa_idiom(tokens, bunsetsu).or_else(|| mama_de_idiom(tokens, bunsetsu)) {
        return Some(korean);
    }
    if let [only, de] = bunsetsu.function(tokens)
        && only.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && de.is_surface(pos::CASE_PARTICLE, "で")
    {
        return headcount_de(bunsetsu.content(tokens))?.only();
    }
    if let [de, focus] = bunsetsu.function(tokens)
        && de.is_surface(pos::CASE_PARTICLE, "で")
        && !tokens
            .get(bunsetsu.function.end)
            .is_some_and(|next| semantic_class::has_exact_lemma(next, SemClass::HeadNaiAruLemma))
    {
        let count = headcount_de(bunsetsu.content(tokens))?;
        match focus.surface.as_ref() {
            "の" if focus.is_no_case_particle() => return Some(count.genitive()),
            "なら" => return Some(count.conditional()),
            _ => {}
        }
        if !focus.is(pos::BINDING_PARTICLE) || matches!(count, HeadcountDe::Alone) {
            return None;
        }
        let suffix = idiom_value(Idiom::NounDe, KeyKind::Surface, focus.surface.as_ref())?.korean;
        return Some(format!("{}{suffix}", count.korean()));
    }
    let [de] = bunsetsu.function(tokens) else {
        return None;
    };
    let is_case_de = de.is_surface(pos::CASE_PARTICLE, "で");
    let is_aux_de = de.is_de_copula();
    let content = bunsetsu.content(tokens);
    if is_case_de || is_aux_de {
        let lexical = shotai_de_idiom(content).or_else(|| mama_iru_idiom(tokens, bunsetsu, content));
        if let Some(korean) = lexical {
            return Some(korean.to_string());
        }
    }
    let one_of_group = bunsetsu
        .span
        .start
        .checked_sub(1)
        .is_some_and(|before| tokens[before].is_no_case_particle());
    if is_aux_de && !one_of_group && matches!(content, [noun] if noun.is(pos::NOUN) && noun.lemma.as_ref() == "一人") {
        return Some("혼자".to_string());
    }
    let rest = tokens.get(bunsetsu.function.end..).unwrap_or_default();
    if is_aux_de && rest.first().is_some_and(|verb| verb.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")) {
        return headcount_de(content).map(|count| count.korean());
    }
    if !is_case_de {
        return None;
    }
    case_de_idiom(content, rest).map(str::to_string).or_else(|| headcount_de(content).map(|count| count.korean()))
}

pub fn compound_headcount_de(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
) -> Option<NominalChainMatch> {
    let (de, only) = match bunsetsu.function(tokens) {
        [de] => (de, false),
        [kiri, de] if kiri.is_lemma(pos::ADVERBIAL_PARTICLE, "きり") => (de, true),
        _ => return None,
    };
    if !de.is_surface(pos::CASE_PARTICLE, "で") {
        return None;
    }
    let content = bunsetsu.content(tokens);
    if !only && let Some(korean) = approximate_headcount_de(dictionary, content) {
        return Some(NominalChainMatch {
            words: vec![NominalWord::plain(korean, "lex.compound_headcount_de")],
            rule_id: "lex.compound_headcount_de",
            ..Default::default()
        });
    }
    let (split, korean) = (1..=HEADCOUNT_TOKEN_SPAN).find_map(|span| {
        let cut = content.len().checked_sub(span)?;
        let split = if content.get(cut)?.is(pos::NOUN_NUMERAL) {
            numeral_run_start(content, cut + 1)
        } else {
            cut
        };
        if split == 0 {
            return None;
        }
        let korean = if only {
            headcount_de(&content[split..])?.only()?
        } else if span == 1 && is_totality_noun(&content[split], SemClass::DeTogetherNoun) {
            "다 같이".to_string()
        } else if span == 1 && is_totality_noun(&content[split], SemClass::DeAllSubjectNoun) {
            all_subject_de_idiom(tokens.get(bunsetsu.function.end..).unwrap_or_default()).to_string()
        } else {
            headcount_de(&content[split..])
                .map(|count| count.korean())
                .or_else(|| approximate_headcount_de(dictionary, &content[split..]))?
        };
        Some((split, korean))
    })?;
    let honorific_only = matches!(&content[..split], [prefix] if prefix.is_go_prefix());
    let mut words =
        if honorific_only { Vec::new() } else { translate_content_words(dictionary, &content[..split]) };
    words.push(NominalWord::plain(korean, "lex.compound_headcount_de"));
    Some(NominalChainMatch {
        words,
        rule_id: "lex.compound_headcount_de",
        ..Default::default()
    })
}

fn approximate_headcount_de(dictionary: &Dictionary, content: &[Token]) -> Option<String> {
    let [first, .., person] = content else {
        return None;
    };
    if !first.is(pos::NOUN_NUMERAL)
        || person.surface.as_ref() != "人"
        || joined_surface(content).contains(['千', '万', '億'])
        || headcount_de(content).is_some()
    {
        return None;
    }
    let counted = match_numeral_lexeme(dictionary, content, 0)?;
    (counted.len == content.len() && counted.korean.ends_with('명'))
        .then(|| format!("{}이서", counted.korean))
}

enum HeadcountDe {
    Alone,
    Together(String),
}

impl HeadcountDe {
    fn korean(&self) -> String {
        match self {
            Self::Alone => "혼자".to_string(),
            Self::Together(korean) => korean.clone(),
        }
    }

    fn only(&self) -> Option<String> {
        match self {
            Self::Alone => None,
            Self::Together(korean) => Some(format!("{korean}만")),
        }
    }

    fn genitive(&self) -> String {
        match self {
            Self::Alone => "혼자서의".to_string(),
            Self::Together(korean) => format!("{korean}의"),
        }
    }

    fn conditional(&self) -> String {
        match self {
            Self::Alone => "혼자서라면".to_string(),
            Self::Together(korean) => format!("{korean}라면"),
        }
    }
}

fn headcount_de(content: &[Token]) -> Option<HeadcountDe> {
    if matches!(content, [futari] if is_futari_token(futari)) {
        return Some(HeadcountDe::Together("둘이서".to_string()));
    }
    let counter_shaped = match content {
        [single] => single.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE),
        [first, .., last] => first.is(pos::NOUN_NUMERAL) && last.is(pos::SUFFIX) && last.surface.as_ref() == "人",
        [] => false,
    };
    if !counter_shaped {
        return None;
    }
    let surface = joined_surface(content);
    let prefix = surface.strip_suffix('人')?;
    if matches!(content, [numeral, _] if numeral.is_lemma(pos::NOUN_NUMERAL, "何")) {
        return Some(HeadcountDe::Together("몇 명이서".to_string()));
    }
    let together = match native_headcount(prefix) {
        Some(1) => return Some(HeadcountDe::Alone),
        Some(2) => "둘이서".to_string(),
        Some(3) => "셋이서".to_string(),
        Some(n) => format!("{n}명이서"),
        None if is_digit_number(prefix) => format!("{prefix}명이서"),
        None => return None,
    };
    Some(HeadcountDe::Together(together))
}

const KANJI_TEN: char = '十';

fn single_kanji_headcount(prefix: &str) -> Option<u32> {
    let mut chars = prefix.chars();
    let (Some(kanji), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if kanji == KANJI_TEN {
        return kanji_place_value(kanji).and_then(|place| u32::try_from(place).ok());
    }
    kanji_digit_value(kanji).filter(|&digit| digit > 0)
}

fn native_headcount(prefix: &str) -> Option<u32> {
    match prefix {
        "1" => Some(1),
        "2" => Some(2),
        _ => single_kanji_headcount(prefix),
    }
}

fn is_digit_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn answers_in_kind(tokens: &[Token], index: usize, head: &Token) -> bool {
    let Some((answer, before)) = tokens.get(..index).and_then(<[Token]>::split_last) else {
        return false;
    };
    let met_part = match before {
        [met_part @ .., comma] if comma.is(pos::COMMA) => met_part,
        _ => before,
    };
    let [.., met, ni, wa] = met_part else { return false };
    std::ptr::eq(answer, head)
        && met.is(pos::NOUN)
        && met.lemma == answer.lemma
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && wa.is_surface(pos::BINDING_PARTICLE, "は")
}

struct DeDefaultSite<'a> {
    tokens: &'a [Token],
    index: usize,
    head: &'a Token,
    state_name_compound: bool,
    known: [Cell<Option<bool>>; DE_DEFAULT_COND_COUNT],
}

impl MemoSite for DeDefaultSite<'_> {
    type Cond = DeDefaultCond;

    fn slots(&self) -> &[Cell<Option<bool>>] {
        &self.known
    }

    fn judge(&self, cond: DeDefaultCond) -> bool {
        let head = self.head;
        match cond {
            DeDefaultCond::StateNameCompound => self.state_name_compound,
            DeDefaultCond::DePlaceHead => is_de_place_head(head),
            DeDefaultCond::MeansOrStateHead => is_means_or_state_head(head),
            DeDefaultCond::AnswersInKind => answers_in_kind(self.tokens, self.index, head),
            DeDefaultCond::TsuLemma => head.lemma_base() == "つ",
            DeDefaultCond::CounterSuffix => head.is(pos::SUFFIX_NOMINAL_COUNTER),
            DeDefaultCond::InstrumentalPos => {
                head.is(pos::NOUN_COMMON_GENERAL)
                    || head.is(pos::NOUN_COMMON_SURU_CAPABLE)
                    || head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
                    || head.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
                    || head.is(pos::SUFFIX_NOMINAL_COUNTER)
                    || head.is(pos::NOUN_NUMERAL)
            }
            DeDefaultCond::LexicalTimeHead => is_de_time_head(self.tokens, self.index, head),
            DeDefaultCond::NumberOfLatinName => is_number_of_latin_name(self.tokens, self.index, head),
        }
    }
}

pub fn de_default(
    tokens: &[Token],
    index: usize,
    head: &Token,
    scope: DeDefaultScope,
    state_name_compound: bool,
) -> DeDefault {
    de_default_decided(tokens, index, head, scope, state_name_compound).0
}

pub fn de_default_decided(
    tokens: &[Token],
    index: usize,
    head: &Token,
    scope: DeDefaultScope,
    state_name_compound: bool,
) -> (DeDefault, &'static str) {
    let site = DeDefaultSite { tokens, index, head, state_name_compound, known: cond_slots() };
    case_frame::lookup_de_default(
        scope,
        head.lemma_base(),
        |cond| site.holds(cond),
        |class| head_class_holds(tokens, index, head, class),
    )
}

pub fn de_default_settled(tokens: &[Token], index: usize, head: &Token) -> DeDefault {
    let (default, default_row) =
        de_default_decided(tokens, index, head, DeDefaultScope::Full, false);
    let Some(role) = tokens[index].mark.de_role else { return default };
    let rule = de_role::RuleAnswer {
        mid: match default {
            DeDefault::Locative => DeMid::Locative,
            DeDefault::Instrumental => DeMid::Instrumental,
        },
        kind_row: "",
        default_row,
        noun: head.lemma_base(),
        verb: "",
    };
    match de_role::choose(role, &rule) {
        DeMid::Instrumental => DeDefault::Instrumental,
        _ => DeDefault::Locative,
    }
}

pub fn default_particle(default: DeDefault) -> ParticleKind {
    match default {
        DeDefault::Locative => ParticleKind::Locative,
        DeDefault::Instrumental => ParticleKind::Instrumental,
    }
}

fn spanning_head_classes(tokens: &[Token], index: usize, head: &Token) -> &'static [NounClass] {
    let before = tokens.get(..index).unwrap_or_default();
    let Some((last, _)) = before.split_last().filter(|(last, _)| last.surface == head.surface) else {
        return &[];
    };
    let spelled = noun_class::spanning_noun_classes(before);
    if !spelled.is_empty() || !last.is(pos::NOUN) {
        return spelled;
    }
    noun_class::heading_noun_classes(before, before.len() - 1)
}

fn head_noun_classes(tokens: &[Token], index: usize, head: &Token) -> &'static [NounClass] {
    let spanning = spanning_head_classes(tokens, index, head);
    if !spanning.is_empty() {
        return spanning;
    }
    let previous = index.checked_sub(2).and_then(|at| tokens.get(at));
    let own = noun_class::token_noun_classes_after(previous, head);
    if !own.is_empty() {
        return own;
    }
    if is_plural_noun_suffix(head)
        && let Some(base) = previous
    {
        return noun_class::token_noun_classes(base);
    }
    noun_class::noun_classes(head.lemma_base(), head.pos.as_str())
}

fn head_noun_classes_or_facets(
    tokens: &[Token],
    index: usize,
    head: &Token,
    head_at: &HeadAt,
) -> NounClassReading {
    let table = head_noun_classes(tokens, index, head);
    if !table.is_empty() {
        return NounClassReading::Table(table);
    }
    let implied = head_at
        .index()
        .map(|at| noun_class::facet_noun_classes(head_at.run(), at))
        .unwrap_or_default();
    NounClassReading::Facets(implied)
}

fn head_primary_class(tokens: &[Token], index: usize, head: &Token) -> Option<NounClass> {
    head_noun_classes(tokens, index, head).first().copied()
}

fn is_plural_noun_suffix(head: &Token) -> bool {
    head.is(pos::SUFFIX) && is_plural_suffix(head)
}

struct ActionPredicate<'a> {
    token: &'a Token,
    sahen: bool,
    has_object: bool,
    passive: bool,
    progressive: bool,
    negated: bool,
}

pub fn de_clause_verb_lemma(tokens: &[Token], from: usize) -> &str {
    de_clause_predicate(tokens, from).map_or("", |predicate| predicate.token.lemma_base())
}

fn de_clause_predicate(tokens: &[Token], from: usize) -> Option<ActionPredicate<'_>> {
    let window = tokens.get(from..).unwrap_or_default();
    let clause_len = window
        .iter()
        .take(CLAUSE_VERB_SCAN_TOKENS)
        .take_while(|t| !t.is(pos::PERIOD) && !t.is(pos::COMMA))
        .count();
    let clause = &window[..clause_len];
    let mut has_object = false;
    for (at, token) in clause.iter().enumerate() {
        if token.is(pos::ADJECTIVE) {
            return None;
        }
        has_object |= token.is_lemma(pos::CASE_PARTICLE, "を");
        let sahen_noun = token.is(pos::NOUN_COMMON_SURU_CAPABLE)
            && clause.get(at + 1).is_some_and(|t| t.is(pos::VERB) && t.lemma.as_ref() == "為る");
        if token.is(pos::VERB) || sahen_noun {
            let rest = &clause[at + 1..];
            return Some(ActionPredicate {
                token,
                sahen: sahen_noun,
                has_object,
                passive: rest.iter().any(Token::is_passive_aux),
                progressive: super::predicate_chain::progressive_prefix_len(rest, 0).is_some(),
                negated: rest.iter().any(|t| t.is_nai() || t.is_lemma(pos::AUX_VERB, "ず")),
            });
        }
    }
    None
}

pub fn is_consequence_predicate(tokens: &[Token], function_end: usize) -> bool {
    de_clause_predicate(tokens, function_end).is_none_or(|action| {
        action.negated || semantic_class::has_text(action.token.lemma.text(), SemClass::DeStatePredicate)
    })
}

const SUBJECT_SCAN_TOKENS: usize = 12;

fn subject_is_place(tokens: &[Token], index: usize) -> bool {
    let before = tokens.get(..index).unwrap_or_default();
    let mut scanned = before.iter().rev().take(SUBJECT_SCAN_TOKENS).take_while(|t| !t.is(pos::PERIOD));
    let marker = scanned.position(|t| {
        t.is_lemma(pos::CASE_PARTICLE, "が") || t.is_lemma(pos::BINDING_PARTICLE, "は")
    });
    let Some(offset) = marker else { return false };
    let marker_at = before.len() - 1 - offset;
    let Some(subject_at) = marker_at.checked_sub(1) else { return false };
    let previous = subject_at.checked_sub(1).and_then(|at| tokens.get(at));
    tokens
        .get(subject_at)
        .and_then(|subject| {
            noun_class::token_noun_classes_after(previous, subject).first().copied()
        })
        == Some(NounClass::Place)
}

fn is_totality_head(head: &Token) -> bool {
    [SemClass::DeTogetherNoun, SemClass::DeAllSubjectNoun]
        .into_iter()
        .any(|class| is_totality_noun(head, class))
}

fn is_counted_group(classes: &[NounClass], head: &Token) -> bool {
    classes.first() == Some(&NounClass::Group)
        && classes.contains(&NounClass::Quantity)
        && head.is(pos::NOUN_COMMON_GENERAL)
}

fn is_group_head(head: &Token, classes: &[NounClass]) -> bool {
    head.is(pos::NOUN_COMMON)
        || is_plural_noun_suffix(head)
        || (head.is(pos::PRONOUN) && classes.first() == Some(&NounClass::Group))
}

fn is_people_group(classes: &[NounClass], head: &Token) -> bool {
    if is_plural_noun_suffix(head) {
        return matches!(classes.first(), Some(NounClass::Person | NounClass::Group | NounClass::Animal));
    }
    classes.first() == Some(&NounClass::Group) && classes.contains(&NounClass::Person)
}

fn is_compound_noun_suffix(tokens: &[Token], index: usize, head: &Token) -> bool {
    head.is(pos::SUFFIX)
        && index >= 2
        && !noun_class::compound_noun_classes(&tokens[index - 2], head).is_empty()
}

pub fn is_place_without_means(tokens: &[Token], index: usize, head: &Token) -> bool {
    let classes = head_noun_classes(tokens, index, head);
    classes.contains(&NounClass::Place)
        && !classes.iter().any(|class| matches!(class, NounClass::Tool | NounClass::Medium))
}

pub fn de_class_kind(
    tokens: &[Token],
    index: usize,
    head: &Token,
    function_end: usize,
    default: DeDefault,
) -> (DeKind, &'static str) {
    let verb = de_verb(de_clause_predicate(tokens, function_end));
    let head_at = HeadAt::new(tokens, head, index);
    let classes = head_noun_classes(tokens, index, head);
    let default_instrumental = matches!(default, DeDefault::Instrumental);
    let site = DeKindSite::new(tokens, index, head, classes, default_instrumental, &head_at);
    case_frame::lookup_de_kind(&verb, &head_at, |atom| match atom {
        DeAtom::Cond(cond) => site.holds(cond),
        DeAtom::Class(class) => head_class_holds(tokens, index, head, class),
    })
}

fn de_verb(predicate: Option<ActionPredicate<'_>>) -> DeVerb {
    let Some(action) = predicate else { return DeVerb::default() };
    let lemma = action.token.lemma.as_ref();
    DeVerb {
        lemma: case_frame::intern_lemma(lemma),
        headword_government: headword_government_key_of(action.token, action.sahen),
        classes: semantic_class::classes(lemma),
        action: true,
        passive: action.passive,
        progressive: action.progressive,
        sahen: action.sahen,
        has_object: action.has_object,
        takes_no_object_memo: OnceCell::new(),
    }
}

fn clause_predicate_departs(tokens: &[Token], function_end: usize) -> bool {
    clause_verb(tokens, function_end).is_some_and(|ClauseVerb { token, .. }| {
        let lemma = token.lemma.as_ref();
        semantic_class::has(lemma, SemClass::MotionVerb) || semantic_class::has(lemma, SemClass::DeStateCarryVerb)
    })
}

fn is_pure_time_source(
    tokens: &[Token],
    head: &Token,
    function_end: usize,
    reading: &NounClassReading,
) -> bool {
    is_lexical_time_reading(head, reading, &[]) && !clause_predicate_departs(tokens, function_end)
}

fn is_lexical_time_reading(head: &Token, reading: &NounClassReading, also_excluded: &[NounClass]) -> bool {
    head.is(pos::NOUN_COMMON | pos::SUFFIX_NOMINAL_GENERAL)
        && reading.holds(NounClass::Time)
        && !reading.contains_any(&NON_TIME_COMPANION_CLASSES)
        && !reading.contains_any(also_excluded)
}

fn is_unlisted_latin_name(token: &Token) -> bool {
    token.is(pos::NOUN)
        && token.kana.is_empty()
        && token.surface.chars().count() > 1
        && token.surface.starts_with(|c: char| c.is_ascii_uppercase())
        && token.surface.chars().all(|c| c.is_ascii_alphanumeric())
}

fn is_number_of_latin_name(tokens: &[Token], index: usize, head: &Token) -> bool {
    let mut before = tokens.get(..index).unwrap_or_default().iter().rev();
    head.is(pos::NOUN_NUMERAL)
        && before
            .find(|token| !token.is(pos::NOUN_NUMERAL) && !is_number_separator_symbol(token))
            .is_some_and(is_unlisted_latin_name)
}

pub fn is_de_time_head(tokens: &[Token], index: usize, head: &Token) -> bool {
    let reading = NounClassReading::Table(head_noun_classes(tokens, index, head));
    !head.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
        && is_lexical_time_reading(head, &reading, &DE_NON_TIME_COMPANION_CLASSES)
}

const SPATIAL_SOURCE_CLASSES: [NounClass; 3] = [NounClass::Place, NounClass::Vehicle, NounClass::Container];

const NON_TIME_COMPANION_CLASSES: [NounClass; 4] =
    [NounClass::Place, NounClass::Setting, NounClass::Abstract, NounClass::Quantity];

const DE_NON_TIME_COMPANION_CLASSES: [NounClass; 2] = [NounClass::Manner, NounClass::Activity];

fn is_possessed_reference(tokens: &[Token], index: usize) -> bool {
    let at = |back: usize| index.checked_sub(back).and_then(|at| tokens.get(at));
    at(2).is_some_and(|t| t.is_lemma(pos::CASE_PARTICLE, "の"))
        && at(3).is_some_and(|t| t.is(pos::NOUN) || t.is(pos::PRONOUN))
}

fn is_table_place_source(
    tokens: &[Token],
    index: usize,
    head: &Token,
    reading: &NounClassReading,
) -> bool {
    head.is(pos::NOUN_COMMON)
        && reading.holds_any_ahead_of(&SPATIAL_SOURCE_CLASSES, NounClass::Time)
        && (!is_time_or_number_head(head) || is_possessed_reference(tokens, index))
}

pub fn is_event_since_head(tokens: &[Token], index: usize, head: &Token, function_end: usize) -> bool {
    let event = head.is(pos::NOUN_COMMON)
        && matches!(head_primary_class(tokens, index, head), Some(NounClass::Event | NounClass::Cause | NounClass::Weather));
    let span = tokens.get(function_end..function_end + 2).unwrap_or_default();
    let [amount, unit] = span else { return false };
    event
        && is_numeric_marker(amount)
        && !amount.is(pos::PRONOUN)
        && !amount.is(pos::PREFIX)
        && [SemClass::TimeUnitLemma, SemClass::FromTimeSpanLemma]
            .into_iter()
            .any(|class| semantic_class::has_sym(unit.lemma.sym(), class))
}

fn is_person_source_noun(head: &Token, reading: &NounClassReading) -> bool {
    head.is(pos::NOUN_COMMON)
        && !is_physical_place_head(head)
        && !is_time_or_number_head(head)
        && reading.holds_where(NounClass::is_animate)
}

pub fn is_abstract_result_head(head: &Token, head_at: &HeadAt<'_>) -> bool {
    (is_result_pos_head(head) || is_activity_noun_head(head, head_at)) && is_ordinary_thing_head(head)
}

fn is_result_pos_head(head: &Token) -> bool {
    head.is(pos::NOUN_COMMON_SURU_CAPABLE)
        || head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        || is_means_or_state_head(head)
}

fn repeats_in_following_verb(noun: &Token, head_at: &HeadAt<'_>) -> bool {
    let following_verb = head_at.index().and_then(|index| {
        head_at.run().get(index + 1..)?.iter().find(|token| !token.is(pos::PARTICLE))
    });
    following_verb.is_some_and(|verb| verb.is(pos::VERB) && is_renyou_noun_of(noun, verb))
}

fn is_renyou_noun_of(noun: &Token, verb: &Token) -> bool {
    let mut stem = noun.lemma_base_untagged().chars();
    let ends_with_kana = stem.next_back().is_some_and(crate::kana::is_kana_char);
    ends_with_kana
        && noun.goshu == NATIVE_GOSHU
        && !stem.as_str().is_empty()
        && verb.lemma_base_untagged().starts_with(stem.as_str())
}

fn is_activity_noun_head(head: &Token, head_at: &HeadAt<'_>) -> bool {
    head.is(pos::NOUN_COMMON)
        && !repeats_in_following_verb(head, head_at)
        && head_at.index().is_some_and(|index| {
            let activity = noun_facet::facet_ids(std::iter::once(ACTIVITY_FACET));
            !noun_facet::token_sole_noun_facets(head_at.run(), index, &activity).is_empty()
        })
}

fn is_means_or_state_head(head: &Token) -> bool {
    if head.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE) {
        return true;
    }
    head.is(pos::SUFFIX_NOMINAL)
        && !head.is(pos::SUFFIX_NOMINAL_COUNTER)
        && !head.is(pos::SUFFIX_NOMINAL_ADVERBIAL_CAPABLE)
        && !head_sem(head, HeadSem::PERSON).has(HeadSem::PERSON)
        && !is_plural_suffix(head)
        && !is_bound_place_suffix(head)
}

fn is_plural_suffix(head: &Token) -> bool {
    [head.surface.as_ref(), head.lemma_base()].into_iter().any(|word| {
        semantic_class::has(word, SemClass::PluralSuffixTachi)
            || semantic_class::has(word, SemClass::HonorificPluralSuffix)
    })
}

const BOUND_PLACE_SUFFIX_CLASSES: [SemClass; 7] = [
    SemClass::PlaceSuffix,
    SemClass::PlaceSuffixExt,
    SemClass::DePlaceSuffix,
    SemClass::DeVenueSuffix,
    SemClass::DeEventSuffix,
    SemClass::DeOrgNounSuffix,
    SemClass::DeOrgSuffix,
];

fn is_bound_place_suffix(head: &Token) -> bool {
    let surface = head.surface.as_ref();
    BOUND_PLACE_SUFFIX_CLASSES.into_iter().any(|class| semantic_class::ends_with_class(surface, class))
}

pub fn is_de_place_head(head: &Token) -> bool {
    head_sem(head, HeadSem::DE_PLACE).has(HeadSem::DE_PLACE)
}

fn de_place_core_head(head: &Token, place: bool) -> bool {
    if place || head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) {
        return true;
    }
    let surface = head.surface.as_ref();
    DE_SETTING_CLASSES.into_iter().any(|class| in_class_any_pos(head, class))
        || place_suffix_ends(surface, SemClass::DePlaceSuffix)
        || common_noun_in_class(head, SemClass::SemLocrelExt)
}

fn place_suffix_token(head: &Token) -> bool {
    let surface = head.surface.as_ref();
    head.is(pos::SUFFIX_NOMINAL)
        && (semantic_class::has_text(&head.surface, SemClass::SemPlaceExt)
            || semantic_class::has_text(&head.surface, SemClass::SemPlaceSurface))
        && !semantic_class::ends_with_class(surface, SemClass::PlaceSuffixException)
}

const DE_SETTING_CLASSES: [SemClass; 2] = [SemClass::SemSettingExt, SemClass::SemMediaExt];

fn in_class_any_pos(head: &Token, class: SemClass) -> bool {
    semantic_class::has_sym(head.surface.sym(), class)
        || semantic_class::has_sym(head.lemma.sym(), class)
}

fn de_place_head(head: &Token, place: bool) -> bool {
    let surface = head.surface.as_ref();
    de_place_core_head(head, place)
        || semantic_class::ends_with_class(surface, SemClass::DeVenueSuffix)
        || semantic_class::ends_with_class(surface, SemClass::DeEventSuffix)
        || semantic_class::ends_with_class(surface, SemClass::DeOrgNounSuffix)
        || common_noun_in_class(head, SemClass::SemEventExt)
        || common_noun_in_class(head, SemClass::SemOrgDeLocative)
}

pub fn is_physical_place_head(head: &Token) -> bool {
    head_sem(head, HeadSem::PHYSICAL_PLACE).has(HeadSem::PHYSICAL_PLACE)
}

fn physical_place_head(head: &Token, place: bool) -> bool {
    let surface = head.surface.as_ref();
    place
        || place_suffix_ends(surface, SemClass::DePlaceSuffix)
        || semantic_class::ends_with_class(surface, SemClass::DeVenueSuffix)
        || common_noun_in_class(head, SemClass::SemLocrelExt)
}

pub fn is_clause_place_head(head: &Token) -> bool {
    head_sem(head, HeadSem::DE_PLACE_CORE).has(HeadSem::DE_PLACE_CORE)
        || is_physical_place_head(head)
}

pub fn is_org_suffix_head(tokens: &[Token], index: usize, head: &Token) -> bool {
    head_sem_at(tokens, index, head, HeadSem::ORG_SUFFIX).has(HeadSem::ORG_SUFFIX)
}

fn org_suffix_head(tokens: &[Token], index: usize, head: &Token) -> bool {
    let after_plain_noun = index >= 2
        && tokens[index - 1].surface == head.surface
        && tokens[index - 2].is(pos::NOUN)
        && !tokens[index - 2].is(pos::NOUN_NUMERAL);
    after_plain_noun && semantic_class::has_sym(head.surface.sym(), SemClass::DeOrgSuffix)
}

pub fn hosts_event(verb: &NextVerb) -> bool {
    verb.has_class(SemClass::DeHostVerb)
        || (verb.passive && verb.has_class(SemClass::DeHostVerbPassive))
}

pub fn is_event_venue(head: &Token) -> bool {
    let venue_like = head.is(pos::NOUN_COMMON_GENERAL)
        || (head.is(pos::NOUN_PROPER) && !head.is(pos::NOUN_PROPER_PERSON));
    venue_like
        && !is_personal(head)
        && !semantic_class::has_sym(head.surface.sym(), SemClass::DeMeansNoun)
}

const MEANS_CAUSE_CLASSES: [NounClass; 8] = [
    NounClass::Body,
    NounClass::Cause,
    NounClass::Weather,
    NounClass::Tool,
    NounClass::Medium,
    NounClass::Emotion,
    NounClass::Ability,
    NounClass::Activity,
];

fn is_verbal_way_suffix(tokens: &[Token], de: usize, head: &Token) -> bool {
    head.is(pos::SUFFIX)
        && head.surface.as_ref() == "方"
        && de >= 2
        && tokens[de - 2].is(pos::VERB)
        && tokens[de - 2].form.is_plain(JaForm::Continuative)
}

pub fn is_means_cause_head(tokens: &[Token], de: usize, head: &Token) -> bool {
    head_primary_class(tokens, de, head).is_some_and(|class| MEANS_CAUSE_CLASSES.contains(&class))
        || is_verbal_way_suffix(tokens, de, head)
}

pub fn is_attributively_modified_head(tokens: &[Token], de: usize, head: &Token) -> bool {
    if is_verbal_way_suffix(tokens, de, head) {
        return true;
    }
    de >= 2
        && (tokens[de - 2].is_no_case_particle()
            || tokens[de - 2].is(pos::ADNOMINAL)
            || (tokens[de - 2].is(pos::VERB) && tokens[de - 2].form.is_plain(JaForm::Adnominal)))
}

pub fn is_event_head(head: &Token) -> bool {
    semantic_class::ends_with_class(head.surface.as_ref(), SemClass::DeEventSuffix)
        || common_noun_in_class(head, SemClass::SemEventExt)
}

pub fn is_event_cause_de(
    tokens: &[Token],
    function_end: usize,
    head: &Token,
    verb: &NextVerb,
) -> bool {
    is_event_head(head)
        && with_clause_verb(tokens, function_end, verb).has_class(SemClass::DeEventCauseVerb)
}

fn is_locational_relation_head(head: &Token) -> bool {
    head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        || common_noun_in_class(head, SemClass::SemLocrelExt)
        || common_noun_in_class(head, SemClass::SpatialAdverbialNoun)
        || common_noun_in_class(head, SemClass::DeCopulaLocativeNoun)
        || is_no_spatial_compound(head)
}

fn is_no_spatial_compound(head: &Token) -> bool {
    head.is(pos::NOUN_COMMON)
        && head
            .surface
            .as_ref()
            .rsplit_once('の')
            .is_some_and(|(_, tail)| semantic_class::has(tail, SemClass::SpatialAdverbialNoun))
}

fn follows_place_demonstrative(tokens: &[Token], de: usize) -> bool {
    de.checked_sub(2)
        .and_then(|at| tokens.get(at))
        .is_some_and(|t| {
            t.is(pos::ADNOMINAL)
                && semantic_class::has_sym(t.surface.sym(), SemClass::PlaceDemonstrativeAdnominal)
        })
}

pub fn is_copula_comma_de(tokens: &[Token], index: usize, head: &Token) -> bool {
    !answers_in_kind(tokens, index, head)
        && (is_place_copula_de(tokens, index, head) || is_person_copula_de(tokens, index, head))
}

pub fn is_bracketed_identity_de(tokens: &[Token], index: usize, head: &Token) -> bool {
    if !head.is(pos::BRACKET_CLOSE) || !tokens.get(index + 1).is_some_and(|t| t.is(pos::COMMA)) {
        return false;
    }
    index
        .checked_sub(1)
        .and_then(|closer| closing_bracket_opener(tokens, closer))
        .is_some_and(|opener| {
            is_thing_named_before(tokens, opener, index) || is_person_called_in(tokens, opener, index - 1)
        })
}

fn is_thing_named_before(tokens: &[Token], opener: usize, de: usize) -> bool {
    let Some(marker) = opener.checked_sub(1).filter(|&at| at > 0 && marks_topic_or_subject(&tokens[at])) else {
        return false;
    };
    let topic = &tokens[marker - 1];
    let happens_at_place = is_event_head(topic) && is_place_head(&tokens[de - 2]);
    if happens_at_place {
        return false;
    }
    topic.is(pos::NOMINALIZING_PARTICLE)
        || (is_inanimate_topic(topic) || is_inanimate_suffix(topic))
            && !topic.is(pos::NOUN_PROPER)
            && !names_organisation(topic)
}

fn names_organisation(token: &Token) -> bool {
    head_sem(token, HeadSem::ORG).has(HeadSem::ORG)
        || [SemClass::DeOrgSuffix, SemClass::DeOrgNounSuffix, SemClass::DePlaceSuffix]
            .into_iter()
            .any(|class| semantic_class::has_sym(token.surface.sym(), class))
}

fn is_person_called_in(tokens: &[Token], opener: usize, closer: usize) -> bool {
    let content = &tokens[opener + 1..closer];
    let is_plain_name = content.iter().all(|t| t.is(pos::NOUN) || t.is(pos::PREFIX) || t.is(pos::SUFFIX_NOMINAL));
    let clause_start = clause_start_before(tokens, opener);
    let names_title = is_title_opener(&tokens[opener])
        || opener.checked_sub(1).is_some_and(|at| tokens[at].is(pos::NOUN) || tokens[at].is(pos::SUFFIX_NOMINAL));
    is_plain_name
        && !names_title
        && content.last().is_some_and(is_dative_personal)
        && tokens[clause_start..opener].iter().any(marks_topic_or_subject)
}

fn is_title_opener(token: &Token) -> bool {
    token.surface.as_ref() == "『"
}

fn clause_start_before(tokens: &[Token], end: usize) -> usize {
    tokens[..end].iter().rposition(|t| t.is(pos::SUPPLEMENTARY_SYMBOL)).map_or(0, |at| at + 1)
}

fn marks_topic_or_subject(token: &Token) -> bool {
    token.is_lemma(pos::BINDING_PARTICLE, "は") || token.is_surface(pos::CASE_PARTICLE, "が")
}

fn is_inanimate_suffix(token: &Token) -> bool {
    token.is(pos::SUFFIX_NOMINAL) && !is_dative_personal(token)
}

fn is_person_copula_de(tokens: &[Token], index: usize, head: &Token) -> bool {
    let clause_start = clause_start_before(tokens, index);
    tokens.get(index + 1).is_some_and(|t| t.is(pos::COMMA))
        && (head.is(pos::NOUN) || head.is(pos::SUFFIX_NOMINAL))
        && is_dative_personal(head)
        && !semantic_class::has_text(head.lemma.text(), SemClass::PersonGroupNoun)
        && !index.checked_sub(2).is_some_and(|at| tokens[at].is(pos::NOUN_NUMERAL))
        && tokens[clause_start..index].iter().any(|t| {
            marks_topic_or_subject(t) || t.is_lemma(pos::BINDING_PARTICLE, "も")
        })
}

fn is_place_copula_de(tokens: &[Token], index: usize, head: &Token) -> bool {
    let place_like = matches!(de_default(tokens, index, head, DeDefaultScope::PosOnly, false), DeDefault::Locative)
        || is_org_suffix_head(tokens, index, head);
    tokens.get(index + 1).is_some_and(|t| t.is(pos::COMMA))
        && !head.is(pos::PRONOUN)
        && !is_event_head(head)
        && !is_locational_relation_head(head)
        && !follows_place_demonstrative(tokens, index)
        && place_like
        && topic_before(tokens, index)
            .is_some_and(|topic| is_inanimate_topic(topic) && !is_time_topic_of_place(topic, head))
}

fn is_time_topic_of_place(topic: &Token, head: &Token) -> bool {
    is_time_or_number_head(topic) && is_physical_place_head(head)
}

fn topic_before(tokens: &[Token], de: usize) -> Option<&Token> {
    let end = de.min(tokens.len());
    let topic_marker = tokens[..end].iter().rposition(|t| t.is_lemma(pos::BINDING_PARTICLE, "は"))?;
    let crosses_clause = tokens[topic_marker + 1..end].iter().any(breaks_topic_scan);
    topic_marker.checked_sub(1).filter(|_| !crosses_clause).map(|at| &tokens[at])
}

fn breaks_topic_scan(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL)
        || token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::AUX_VERB)
        || (token.is(pos::PARTICLE) && !token.is_no_case_particle())
}

fn is_inanimate_topic(topic: &Token) -> bool {
    (topic.is(pos::NOUN) || topic.is(pos::PRONOUN))
        && !topic.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !is_personal_pronoun(topic)
        && !is_dative_personal(topic)
}

pub fn is_also_at_place(tokens: &[Token], de: usize, head: &Token) -> bool {
    is_place_head(bracketed_content_head(tokens, de, head))
        && !concessive_de_mo(tokens, de)
        && !goal_motion_follows_de_mo(tokens, de)
}

fn bracketed_content_head<'a>(tokens: &'a [Token], de: usize, head: &'a Token) -> &'a Token {
    let inner = de.checked_sub(2).and_then(|at| tokens.get(at));
    match inner {
        Some(content_last) if head.is(pos::BRACKET_CLOSE) && !content_last.is(pos::BRACKET) => content_last,
        _ => head,
    }
}

pub fn concessive_de_mo(tokens: &[Token], de: usize) -> bool {
    existence_follows_de_mo(tokens, de)
        || concessive_cue_before(tokens, de)
        || de_mo_enumerated(tokens, de)
}

fn goal_motion_follows_de_mo(tokens: &[Token], de: usize) -> bool {
    tokens.get(de + 2).is_some_and(|t| {
        t.is(pos::VERB) && semantic_class::has_sym(t.lemma.sym(), SemClass::GoalMotionVerb)
    })
}

fn existence_follows_de_mo(tokens: &[Token], de: usize) -> bool {
    tokens
        .get(de + 2)
        .is_some_and(|t| t.is(pos::VERB) && t.lemma.as_ref() == "有る")
}

fn concessive_cue_before(tokens: &[Token], de: usize) -> bool {
    let end = de.min(tokens.len());
    tokens[..end]
        .iter()
        .rev()
        .take(DE_MO_CLAUSE_SCAN_TOKENS)
        .take_while(|t| !t.is(pos::PERIOD))
        .any(|t| semantic_class::has_sym(t.surface.sym(), SemClass::DeConcessiveCue))
}

fn de_mo_pair_at(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_some_and(|t| t.is_de_copula_or_case())
        && tokens.get(at + 1).is_some_and(|t| t.is_surface(pos::BINDING_PARTICLE, "も"))
}

fn de_mo_enumerated(tokens: &[Token], de: usize) -> bool {
    let within_clause = |at: &usize| {
        let token = &tokens[*at];
        !token.is(pos::PERIOD) && !token.is(pos::VERB)
    };
    let after = (de + 2..tokens.len())
        .take(DE_MO_CLAUSE_SCAN_TOKENS)
        .take_while(within_clause)
        .any(|at| de_mo_pair_at(tokens, at));
    let before = (0..de.min(tokens.len()))
        .rev()
        .take(DE_MO_CLAUSE_SCAN_TOKENS)
        .take_while(within_clause)
        .any(|at| de_mo_pair_at(tokens, at));
    after || before
}

pub fn is_place_head(head: &Token) -> bool {
    head_sem(head, HeadSem::PLACE).has(HeadSem::PLACE)
}

fn place_head(head: &Token) -> bool {
    if head.is(pos::NOUN_PROPER_PLACE) {
        return true;
    }
    let surface = head.surface.as_ref();
    place_last_char(head, surface)
        || place_suffix_token(head)
        || common_noun_in_class(head, SemClass::SemPlaceExt)
        || (head.is(pos::NOUN_COMMON)
            && semantic_class::has_text(&head.surface, SemClass::SemPlaceSurface))
}

fn place_last_char(head: &Token, surface: &str) -> bool {
    let Some((start, _)) = surface.char_indices().next_back() else { return false };
    let last = &surface[start..];
    let by_suffix = semantic_class::has(last, SemClass::PlaceSuffix)
        || (head.is(pos::NOUN_COMMON) && semantic_class::has(last, SemClass::PlaceSuffixExt));
    by_suffix && !semantic_class::ends_with_class(surface, SemClass::PlaceSuffixException)
}

fn place_suffix_ends(surface: &str, suffix: SemClass) -> bool {
    semantic_class::ends_with_class(surface, suffix)
        && !semantic_class::ends_with_class(surface, SemClass::PlaceSuffixException)
}

fn common_noun_in_class(head: &Token, class: SemClass) -> bool {
    head.is(pos::NOUN_COMMON)
        && (semantic_class::has_sym(head.surface.sym(), class)
            || semantic_class::has_base(&head.lemma, class))
}

pub fn is_nominalizer_head(head: &Token) -> bool {
    head.is_nominalizer_noun()
}

pub fn mark_bare_noun_if_formal(ending: FrameEnding, head: &Token) -> FrameEnding {
    if let Some(parts) = ir::not_that_parts(ending)
        && head.is_formal_noun()
    {
        return ir::not_that(parts.formal, parts.tail, true);
    }
    ending
}

pub fn is_interrogative_pronoun(head: &Token) -> bool {
    head.is(pos::PRONOUN)
        && semantic_class::has_sym(head.lemma.sym(), SemClass::WhWordLemmaSix)
}
