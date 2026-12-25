use super::*;
use super::kind::{Found, ParticleProbe, Pass, Recognition, Reject, precedes_choice_range};
use super::super::content::BY_ONESELF;
use super::super::memo_site::{MemoSite, cond_slots};
use super::super::stages::first_hit;
use super::surface::{particle_de_row_in, sense_kind};
use crate::case_frame::{self, log_particle};
use crate::data_table::{self, DataTable};
use crate::de_role;
use crate::fast_hash::HashSet;
use crate::table_schema::DE_TOPIC_NOUNS;
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, TableRef};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{PARTICLE_DE_CONTEXT_REF, PARTICLE_DE_OPENING_REF, ParticleDeRow};
use jk_trans_rules_ir::char_class::is_kanji;
use jk_trans_rules_ir::generate_schema::{EnumKind, ParticleDeCond};
use jk_trans_rules_ir::table_ir::fixed::DeSense;
use jk_trans_text::kana_char::is_katakana_char;

const TOPIC_NOUN_COLUMN: usize = 0;
const TOPIC_NOUN_SUFFIX_FLOOR: usize = 2;

static TOPIC_MEANS_NOUNS: DataTable<HashSet<&'static str>> =
    DataTable::new(load_topic_means_nouns);

fn load_topic_means_nouns() -> Result<HashSet<&'static str>, String> {
    let rows = data_table::load_rows(&DE_TOPIC_NOUNS)?;
    Ok(rows.iter().map(|row| row.cell(TOPIC_NOUN_COLUMN)).collect())
}

fn is_topic_means_noun(tokens: &[Token], index: usize, head: &Token) -> bool {
    let before = index.checked_sub(2).and_then(|at| tokens[at].surface.chars().next_back());
    [head.surface.as_ref(), head.lemma_base()].into_iter().any(|noun| lists_topic_noun(noun, before))
}

fn lists_topic_noun(noun: &str, before: Option<char>) -> bool {
    let listed = TOPIC_MEANS_NOUNS.get();
    let heads_run = !before.zip(noun.chars().next()).is_some_and(|(left, right)| same_run(left, right));
    noun.char_indices().any(|(start, _)| {
        let suffix = &noun[start..];
        let long_enough = suffix.chars().nth(TOPIC_NOUN_SUFFIX_FLOOR - 1).is_some();
        let counted = long_enough && suffix.chars().all(is_kanji) || start == 0 && heads_run;
        counted && listed.contains(suffix)
    })
}

fn same_run(left: char, right: char) -> bool {
    is_kanji(left) && is_kanji(right) || is_katakana_char(left) && is_katakana_char(right)
}

#[derive(Clone, Copy)]
pub struct DeContext {
    place_pronoun: bool,
    is_dokoka_place: bool,
}

pub fn recognize_de(probe: &ParticleProbe) -> Recognition {
    let ParticleProbe { token, is_auxiliary_de, .. } = *probe;
    if !(token.is(pos::CASE_PARTICLE) || is_auxiliary_de) {
        return Pass;
    }
    let opening = first_hit!(|member| member(probe);
        "ParticleDeOpeningTable" => recognize_de_opening_table,
    );
    if let Some(recognition) = opening {
        return recognition;
    }
    let context = DeContext::new(probe);
    first_hit!(|member| member(probe, &context);
        "ParticleDeContextTable" => recognize_de_context_table,
        "ParticleDeDefault" => recognize_de_default,
    )
    .unwrap_or(Pass)
}

impl DeContext {
    fn new(probe: &ParticleProbe) -> Self {
        let ParticleProbe { tokens, index, head, .. } = *probe;
        let place_pronoun = semantic_class::has_sym(head.lemma.sym(), SemClass::DeicticPlacePronounNear);
        let is_dokoka_place = index >= 2 && tokens[index - 1].surface.as_ref() == "か" && tokens[index - 2].lemma.as_ref() == "何処";
        Self { place_pronoun, is_dokoka_place }
    }
}

fn recognize_de_opening_table(probe: &ParticleProbe) -> Recognition {
    lookup_de(PARTICLE_DE_OPENING_REF, probe)
}

fn recognize_de_context_table(probe: &ParticleProbe, _: &DeContext) -> Recognition {
    lookup_de(PARTICLE_DE_CONTEXT_REF, probe)
}

fn lookup_de(table: TableRef<ParticleDeRow>, probe: &ParticleProbe) -> Recognition {
    let fact = |cond: ParticleDeCond| particle_de_cond_holds(probe, cond);
    let input = particle_de_row_in(probe, &fact);
    let ShapeLookup::Selected(Chosen { row, consumed }) = table_eval::select(table, &input) else { return Pass };
    log_particle(row);
    match row.out() {
        DeSense::Found(sense) => Found((sense_kind(sense, probe), consumed)),
        DeSense::Reject => Reject,
    }
}

fn particle_de_cond_holds(probe: &ParticleProbe, cond: ParticleDeCond) -> bool {
    let ParticleProbe { tokens, index, head, function_end, is_auxiliary_de, .. } = *probe;
    let next = |offset: usize| tokens.get(index + offset);
    match cond {
        ParticleDeCond::ChoiceWhRange => precedes_choice_range(probe, 2),
        ParticleDeCond::DativePersonalHead => is_dative_personal(head),
        ParticleDeCond::UntilNowHead => {
            semantic_class::has_sym(head.surface.sym(), SemClass::UntilNowHead)
                || semantic_class::has_sym(head.lemma.sym(), SemClass::UntilNowHead)
        }
        ParticleDeCond::TokokoroNotPlace => is_tokoro_not_place(probe),
        ParticleDeCond::PersonalPronounHead => is_personal_pronoun(head),
        ParticleDeCond::FirstPersonSura => {
            next(1).is_some_and(|t| t.is_lemma(pos::ADVERBIAL_PARTICLE, "すら"))
                && semantic_class::has_sym(head.lemma.sym(), SemClass::FirstPersonPronounLemma)
        }
        ParticleDeCond::DeicticYatsuPronoun => semantic_class::has_sym(head.lemma.sym(), SemClass::DeicticYatsuPronoun),
        ParticleDeCond::PronounTailOk => {
            let closes = index + 2 == function_end;
            let tail_follows_personal = index + 2 < function_end && is_personal_pronoun(head) && !is_interrogative_pronoun(head);
            closes || tail_follows_personal
        }
        ParticleDeCond::FunctionEndsHere => index + 1 == function_end,
        ParticleDeCond::PlaceHead => is_place_head(head),
        ParticleDeCond::PersonalHead => is_personal(head),
        ParticleDeCond::AuxiliaryDe => is_auxiliary_de,
        ParticleDeCond::AuxDeCaseReading => is_aux_de_case_reading(tokens, index, head),
        ParticleDeCond::AfterNai => next(1).is_some_and(|t| t.is_nai()),
        ParticleDeCond::GodanIkuInstrumental => {
            tokens.get(function_end).is_some_and(|following| following.conjugation_type.is(ctype::GODAN))
                && matches!(de_default(tokens, index, head, DeDefaultScope::PosOnly, false), DeDefault::Instrumental)
        }
        ParticleDeCond::TopicMeansNoun => is_topic_means_noun(tokens, index, head),
        ParticleDeCond::BracketedIdentity => is_bracketed_identity_de(tokens, index, head),
        ParticleDeCond::CopulaComma => is_copula_comma_de(tokens, index, head),
        ParticleDeCond::OrgSuffixHead => {
            let verb = probe.verb();
            let made_of = verb.passive && verb.has_class(SemClass::DeMaterialVerb);
            !made_of && is_org_suffix_head(tokens, index, head)
        }
        ParticleDeCond::EventCause => is_event_cause_de(tokens, function_end, head, &probe.verb()),
        ParticleDeCond::EventVenue => is_event_venue(head) && hosts_event(&probe.verb()),
        ParticleDeCond::AlsoAtPlace => is_also_at_place(tokens, index, head),
        ParticleDeCond::ConcessiveDeMo => concessive_de_mo(tokens, index),
        ParticleDeCond::SeasonDaypartSurface => semantic_class::has_sym(head.surface.sym(), SemClass::SeasonDaypartWord),
    }
}

fn is_tokoro_not_place(probe: &ParticleProbe) -> bool {
    let ParticleProbe { tokens, index, head, .. } = *probe;
    let next = |offset: usize| tokens.get(index + offset);
    let starts_clause = index < 2 || is_punctuation(&tokens[index - 2]);
    head.surface.as_ref() == "ところ"
        && (starts_clause
            || (index >= 3
                && tokens[index - 2].surface.as_ref() == "で"
                && tokens[index - 3].surface.as_ref() == "ところ")
            || !(index >= 3 && {
                let before = &tokens[index - 2];
                before.mark.retag
                    != Some(crate::token::RetagMark::TokoroYangbo)
                    && (before.is(pos::ADNOMINAL)
                        || before.is_no_case_particle()
                        || (before.is(pos::NOUN) && !before.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
                        || ((before.is(pos::VERB) || before.is(pos::ADJECTIVE) || before.is(pos::AUX_VERB))
                            && before.form.is_plain(JaForm::Adnominal)
                            && !before.is_ta_aux()
                            && next(1).is_some_and(|mo| mo.is_surface(pos::BINDING_PARTICLE, "も")))
                        || before.surface.as_ref() == "同じ")
            }))
}

fn starts_sentence_after(token: &Token) -> bool {
    token.is(pos::PERIOD) || token.is_sentence_break_mark() || token.is_opening_bracket_mark()
}

fn is_topic_marker_at(tokens: &[Token], at: usize) -> bool {
    tokens[at].is_lemma(pos::BINDING_PARTICLE, "は")
        && !(at > 0 && is_time_or_number_head(&tokens[at - 1]))
}

fn modifies_head_as_relative_clause(tokens: &[Token], ga: usize, de: usize) -> bool {
    let Some(first) = (ga + 1..de).find(|&at| tokens[at].is_predicate_word()) else {
        return false;
    };
    let last = (first..de).take_while(|&at| tokens[at].is_predicate_word()).last().unwrap_or(first);
    last + 2 == de && tokens[last].form.is_plain(JaForm::Adnominal)
}

fn sentence_has_subject_marker(tokens: &[Token], de: usize) -> bool {
    let sentence_start = tokens[..de]
        .iter()
        .rposition(starts_sentence_after)
        .map_or(0, |at| at + 1);
    let mut earlier_marker = false;
    for at in sentence_start..de {
        if is_topic_marker_at(tokens, at) {
            return true;
        }
        if tokens[at].is_surface(pos::CASE_PARTICLE, "が") {
            if earlier_marker || !modifies_head_as_relative_clause(tokens, at, de) {
                return true;
            }
            earlier_marker = true;
        }
    }
    false
}

pub fn is_subjectless_venue_comma_de(tokens: &[Token], index: usize, head: &Token) -> bool {
    let venue_like = is_de_place_head(head)
        || is_event_head(head)
        || is_org_suffix_head(tokens, index, head);
    venue_like
        && tokens.get(index + 1).is_some_and(|t| t.is(pos::COMMA))
        && !head.is(pos::PRONOUN)
        && !is_personal(head)
        && !is_dative_personal(head)
        && !sentence_has_subject_marker(tokens, index)
}

fn is_content_word_start(token: &Token) -> bool {
    let nominal = (token.is(pos::NOUN) || token.is(pos::ADJECTIVAL_NOUN))
        && !token.is(pos::AUX_STEM);
    let independent_verb = token.is(pos::VERB)
        && !token.is(pos::VERB_NON_INDEPENDENT)
        && !token.is_exist_verb();
    let independent_adjective = token.is(pos::ADJECTIVE)
        && !token.is(pos::ADJECTIVE_NON_INDEPENDENT)
        && !token.is_nai_or_exist_predicate();
    nominal
        || token.is(pos::PRONOUN)
        || token.is(pos::ADVERB)
        || token.is(pos::ADNOMINAL)
        || independent_verb
        || independent_adjective
}

fn follows_content_or_comma(next: Option<&Token>) -> bool {
    next.is_some_and(|t| t.is(pos::COMMA) || is_content_word_start(t))
}

fn is_na_adjective_head(head: &Token) -> bool {
    head.is(pos::ADJECTIVAL_NOUN) || head.is(pos::ADJECTIVAL_CAPABLE)
}

fn follows_adverbial_particle(tokens: &[Token], index: usize) -> bool {
    index >= 1 && tokens[index - 1].is(pos::ADVERBIAL_PARTICLE)
}

fn is_means_cause_aux_de(tokens: &[Token], index: usize, head: &Token) -> bool {
    let comma_follows = tokens.get(index + 1).is_some_and(|t| t.is(pos::COMMA));
    let subject_free = !sentence_has_subject_marker(tokens, index)
        || (!comma_follows && is_attributively_modified_head(tokens, index, head));
    is_means_cause_head(tokens, index, head)
        && !head.is(pos::PRONOUN)
        && !is_personal(head)
        && !is_dative_personal(head)
        && !is_na_adjective_head(head)
        && !follows_adverbial_particle(tokens, index)
        && subject_free
        && follows_content_or_comma(tokens.get(index + 1))
}

fn is_limit_means_aux_de(tokens: &[Token], index: usize) -> bool {
    let Some(limited) = index.checked_sub(2).map(|at| &tokens[at]) else {
        return false;
    };
    (limited.is(pos::NOUN) || limited.is(pos::PRONOUN) || limited.is(pos::SUFFIX_NOMINAL))
        && tokens[index - 1].is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && tokens.get(index + 1).is_some_and(|t| t.is(pos::COMMA))
        && !sentence_has_subject_marker(tokens, index)
}

pub fn is_aux_de_case_reading(tokens: &[Token], index: usize, head: &Token) -> bool {
    is_subjectless_venue_comma_de(tokens, index, head)
        || is_means_cause_aux_de(tokens, index, head)
        || is_limit_means_aux_de(tokens, index)
}

fn is_quantity_before_unit(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL) || token.is(pos::PREFIX) || token.is(pos::PRONOUN)
}

const PAST_SCAN_TOKENS: usize = 8;

fn span_unit_before(tokens: &[Token], index: usize) -> Option<usize> {
    let mut unit = index.checked_sub(1)?;
    if tokens[index].is(pos::CASE_PARTICLE) {
        while unit > 0 && semantic_class::has(tokens[unit].lemma_base(), SemClass::DeSpanTail) {
            unit -= 1;
        }
    }
    Some(unit)
}

fn is_counted_duration(tokens: &[Token], unit: usize) -> bool {
    let token = &tokens[unit];
    let counted = (is_counter_pos(token) || is_night_noun(token))
        && semantic_class::has(token.lemma_base(), SemClass::DurationUnitLemma)
        && unit >= 1
        && is_quantity_before_unit(&tokens[unit - 1]);
    counted || counted_night_ends_at(tokens, unit)
}

fn is_period_span(tokens: &[Token], unit: usize) -> bool {
    let lemma = tokens[unit].lemma_base();
    semantic_class::has(lemma, SemClass::DePeriodUnit)
        || lemma == "間"
            && unit >= 1
            && semantic_class::has(tokens[unit - 1].lemma_base(), SemClass::DurationUnitLemma)
}

fn is_quantified_span_head(head: &Token) -> bool {
    let surface = head.surface.as_ref();
    let mut chars = surface.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    head.is(pos::NOUN_COMMON)
        && (starts_with_kanji_numeral(head)
            || semantic_class::has(&surface[..first.len_utf8()], SemClass::SpanQuantityPrefix))
        && semantic_class::has(chars.as_str(), SemClass::DurationUnitLemma)
}

fn follows_lodging_count(tokens: &[Token], span_start: usize) -> bool {
    span_start >= 2
        && tokens[span_start - 2].is(pos::NOUN_NUMERAL)
        && semantic_class::has(tokens[span_start - 1].lemma_base(), SemClass::DeLodgingUnit)
}

fn follows_remaining_prefix(tokens: &[Token], span_start: usize) -> bool {
    span_start > 0
        && semantic_class::has(tokens[span_start - 1].lemma_base(), SemClass::DeRemainingPrefix)
}

fn quantity_start(tokens: &[Token], unit_index: usize) -> usize {
    let mut start = unit_index - 1;
    while start > 0 && tokens[start].is(pos::NOUN_NUMERAL) && tokens[start - 1].is(pos::NOUN_NUMERAL) {
        start -= 1;
    }
    start
}

fn is_final_stretch_distance(tokens: &[Token], index: usize, head: &Token) -> bool {
    if index < 4 || !is_counter_pos(head) || !semantic_class::has_base(&head.lemma, SemClass::DistanceUnitLemma) {
        return false;
    }
    let start = quantity_start(tokens, index - 1);
    start >= 2
        && is_quantity_before_unit(&tokens[start])
        && tokens[start - 1].is_lemma(pos::PARTICLE, "の")
        && semantic_class::has(tokens[start - 2].lemma_base(), SemClass::DeStretchNoun)
}

fn is_ordinal_suffix(tokens: &[Token], index: usize, head: &Token) -> bool {
    let counted_numeral = |back: usize| index >= back && tokens[index - back].is(pos::NOUN_NUMERAL);
    head.is(pos::SUFFIX)
        && semantic_class::has_base(&head.lemma, SemClass::DeOrdinalSuffix)
        && (counted_numeral(2) || (counted_numeral(3) && tokens[index - 2].is(pos::NOUN)))
}

fn clause_verb(tokens: &[Token], function_end: usize) -> Option<&Token> {
    tokens
        .get(function_end..)
        .unwrap_or_default()
        .iter()
        .take(PAST_SCAN_TOKENS)
        .take_while(|t| !t.is(pos::PERIOD) && !t.is(pos::COMMA))
        .find(|t| t.is(pos::VERB))
}

fn before_approximation(probe: &ParticleProbe) -> usize {
    let ParticleProbe { tokens, index, .. } = *probe;
    let approximates = index > 0
        && tokens[index - 1].is(pos::ADVERBIAL_PARTICLE)
        && matches!(tokens[index - 1].lemma.as_ref(), "ほど" | "程" | "くらい");
    let approximate_noun = index >= 2
        && tokens[index - 1].is_lemma(pos::NOUN, "程度")
        && semantic_class::has(tokens[index - 2].lemma_base(), SemClass::DurationUnitLemma);
    index - usize::from(approximates || approximate_noun)
}

const DE_FINISH_COND_COUNT: usize = EnumKind::DeFinishCond.variant_count();

struct DeFinishSite<'a> {
    probe: ParticleProbe<'a>,
    context: DeContext,
    quantity_end: usize,
    known: [Cell<Option<bool>>; DE_FINISH_COND_COUNT],
}

impl<'a> DeFinishSite<'a> {
    fn new(probe: ParticleProbe<'a>, context: DeContext) -> Self {
        let quantity_end = before_approximation(&probe);
        let mut probe = probe;
        if quantity_end < probe.index {
            probe.head = &probe.tokens[quantity_end - 1];
        }
        Self { probe, context, quantity_end, known: cond_slots() }
    }

    fn span_start(&self) -> usize {
        let (tokens, index) = (self.probe.tokens, self.quantity_end);
        let counted = self.holds(DeFinishCond::CountedSpan) || self.holds(DeFinishCond::PeriodSpan);
        match span_unit_before(tokens, index) {
            Some(unit) if counted && unit > 0 => quantity_start(tokens, unit),
            _ => index.saturating_sub(1),
        }
    }
}

impl MemoSite for DeFinishSite<'_> {
    type Cond = DeFinishCond;

    fn slots(&self) -> &[Cell<Option<bool>>] {
        &self.known
    }

    fn judge(&self, cond: DeFinishCond) -> bool {
        let ParticleProbe { tokens, head, function_end, next_verb, .. } = self.probe;
        let index = self.quantity_end;
        let head_lemma = head.lemma_base();
        match cond {
            DeFinishCond::DokokaPlace => self.context.is_dokoka_place,
            DeFinishCond::HeadAdjacent => index > 0 && std::ptr::eq(&tokens[index - 1], head),
            DeFinishCond::OrdinalSuffix => is_ordinal_suffix(tokens, index, head),
            DeFinishCond::FinalStretchDistance => is_final_stretch_distance(tokens, index, head),
            DeFinishCond::NounOrSuffix => head.is(pos::NOUN) || head.is(pos::SUFFIX),
            DeFinishCond::LimitNoun => semantic_class::has(head_lemma, SemClass::DeLimitNoun),
            DeFinishCond::HasPredicate => next_verb
                .filter(|t| t.is(pos::VERB) || t.is(pos::NOUN_COMMON_SURU_CAPABLE))
                .or_else(|| clause_verb(tokens, function_end))
                .is_some(),
            DeFinishCond::FractionQuantity => {
                semantic_class::has(head_lemma, SemClass::FractionQuantityLemma)
            }
            DeFinishCond::CountedSpan => span_unit_before(tokens, index)
                .is_some_and(|unit| is_counted_duration(tokens, unit)),
            DeFinishCond::PeriodSpan => {
                tokens[index].is(pos::CASE_PARTICLE)
                    && span_unit_before(tokens, index)
                        .is_some_and(|unit| is_period_span(tokens, unit))
            }
            DeFinishCond::SingleSpan => is_quantified_span_head(head),
            DeFinishCond::SpanModified => {
                let start = self.span_start();
                start > 0 && tokens[start - 1].is_plain_adnominal_predicate()
            }
            DeFinishCond::RemainingPrefix => follows_remaining_prefix(tokens, self.span_start()),
            DeFinishCond::LodgingCount => follows_lodging_count(tokens, self.span_start()),
            DeFinishCond::InstantNoun => semantic_class::has(head_lemma, SemClass::DeInstantNoun),
            DeFinishCond::LexicalTimeHead => is_de_time_head(tokens, index, head),
            DeFinishCond::BoundaryTimeNoun => {
                semantic_class::has(head_lemma, SemClass::DeBoundaryTimeNoun)
            }
            DeFinishCond::PlacePronoun => self.context.place_pronoun,
            DeFinishCond::PlaceWithoutMeans => is_place_without_means(tokens, index, head),
        }
    }
}

fn de_finish(probe: &ParticleProbe, context: &DeContext, mid: DeMid) -> DeFinish {
    let site = DeFinishSite::new(*probe, *context);
    case_frame::lookup_de_finish(mid, &probe.verb(), |cond| site.holds(cond))
}

fn de_mid(kind: DeKind, default: DeDefault) -> DeMid {
    match (kind, default) {
        (DeKind::Keep, DeDefault::Locative) | (DeKind::Locative, _) => DeMid::Locative,
        (DeKind::Keep, DeDefault::Instrumental) | (DeKind::Instrumental, _) => DeMid::Instrumental,
        (DeKind::Together, _) => DeMid::Together,
        (DeKind::Each, _) => DeMid::Each,
    }
}

fn de_mid_particle(mid: DeMid) -> ParticleKind {
    match mid {
        DeMid::Locative => ParticleKind::Locative,
        DeMid::Instrumental => ParticleKind::Instrumental,
        DeMid::Together => ParticleKind::LikeText("끼리"),
        DeMid::Each => ParticleKind::LikeText("이서"),
    }
}

fn de_finish_particle(finish: DeFinish, mid: DeMid) -> ParticleKind {
    match finish {
        DeFinish::Keep => de_mid_particle(mid),
        DeFinish::Locative => ParticleKind::Locative,
        DeFinish::Instrumental => ParticleKind::Instrumental,
        DeFinish::Ni => ParticleKind::LikeText("에"),
        DeFinish::Eseo => ParticleKind::LikeText("에서"),
        DeFinish::Seo => ParticleKind::LikeText("서"),
        DeFinish::After => ParticleKind::LikeText(" 뒤에"),
        DeFinish::Within => ParticleKind::LikeText(" 만에"),
        DeFinish::Omit => ParticleKind::LikeText(""),
    }
}

fn clause_predicate_is_motion(tokens: &[Token], function_end: usize) -> bool {
    clause_verb(tokens, function_end).is_some_and(|t| {
        semantic_class::has_base(&t.lemma, SemClass::MotionVerb)
            || semantic_class::has_base(&t.lemma, SemClass::DeStateCarryVerb)
    })
}

fn is_state_name_compound(probe: &ParticleProbe) -> bool {
    let ParticleProbe { tokens, index, head, function_end, .. } = *probe;
    if index < 2
        || !std::ptr::eq(&tokens[index - 1], head)
        || clause_predicate_is_motion(tokens, function_end)
    {
        return false;
    }
    let name = &tokens[index - 2];
    let names_state = name.is(pos::BRACKET_CLOSE)
        || (name.is(pos::NOUN) && !name.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE));
    names_state && semantic_class::has_base(&head.lemma, SemClass::DeStateHead)
}

fn recognize_de_default(probe: &ParticleProbe, context: &DeContext) -> Recognition {
    let ParticleProbe { tokens, index, head, function_end, .. } = *probe;
    let state_name = is_state_name_compound(probe);
    let (default, default_row) =
        de_default_decided(tokens, index, head, DeDefaultScope::Full, state_name);
    if head.is_lemma(pos::NOUN, "自身") && index + 1 == function_end {
        return Found((ParticleKind::LikeText(BY_ONESELF), 1));
    }
    let (kind, kind_row) = de_class_kind(tokens, index, head, function_end, default);
    let mut mid = de_mid(kind, default);
    let mut finish = de_finish(probe, context, mid);
    if let (Some(role), DeKind::Keep, DeFinish::Keep, DeMid::Locative | DeMid::Instrumental) =
        (probe.token.mark.de_role, kind, finish, mid)
    {
        let rule = de_role::RuleAnswer {
            mid,
            kind_row,
            default_row,
            noun: head.lemma_base(),
            verb: de_clause_verb_lemma(tokens, function_end),
        };
        case_frame::log_de_role(role.site, || de_role::rule_keys(&rule));
        let chosen = de_role::choose(role, &rule);
        if chosen != mid {
            mid = chosen;
            finish = de_finish(probe, context, mid);
        }
    }
    Found((de_finish_particle(finish, mid), 1))
}
