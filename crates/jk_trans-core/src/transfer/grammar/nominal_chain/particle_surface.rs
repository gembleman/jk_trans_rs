use super::*;
use super::kind::{ParticleProbe, Recognition};
use crate::case_frame::log_particle;
use crate::transfer::orphan_hosts::fact_cell;
use crate::transfer::table_eval::columns::TokensWithGapsIn;
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, TableRef};
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{ParticleDeRowIn, ParticleRow, ParticleRowIn};
use jk_trans_rules_ir::generate_schema::{ParticleCond, ParticleDeCond, ParticleSenseKind};
use jk_trans_rules_ir::table_ir::fixed::ParticleSense;

#[path = "particle_surface/case.rs"]
pub mod case;
#[path = "particle_surface/limit.rs"]
pub mod limit;
#[path = "particle_surface/quote.rs"]
pub mod quote;

pub use self::case::{recognize_basic_case, recognize_n_ni, recognize_no};
pub use self::limit::{recognize_degree_particles, recognize_emphasis_particles, recognize_limit_particles};
pub use self::quote::{recognize_ka_yara, recognize_nari, recognize_tara, recognize_tari, recognize_tte};

fn particle_cond_holds(probe: &ParticleProbe, cond: ParticleCond) -> bool {
    let ParticleProbe {
        tokens,
        index,
        head,
        function_end,
        nante_quoted,
        surface,
        lemma,
        quote_names_next_noun,
        ..
    } = *probe;
    match cond {
        ParticleCond::WhatCounterBefore => is_what_counter_before(tokens, index),
        ParticleCond::NextWithinFunction => index + 1 < function_end,
        ParticleCond::NominalizerCopulaAhead => nominalizer_copula_ahead(probe),
        ParticleCond::AdnominalPredicateBefore => adnominal_predicate_precedes(tokens, index),
        ParticleCond::InterrogativeHead => is_interrogative_pronoun(head),
        ParticleCond::DisparagedHead => is_disparaged_pronoun(head),
        ParticleCond::NanteBareTail => is_bare_nante_tail(probe),
        ParticleCond::AffirmedCopulaClosing => {
            limit::affirmed_copula_at(tokens, index + 1, limit::CopulaScope::Closing { quoted: nante_quoted })
        }
        ParticleCond::AffirmedCopulaAny => limit::affirmed_copula_at(tokens, index + 1, limit::CopulaScope::Any),
        ParticleCond::NotOnlyTailPlain => limit::not_only_tail_len(tokens, index) == Some(3),
        ParticleCond::NotOnlyTailTopic => limit::not_only_tail_len(tokens, index) == Some(4),
        ParticleCond::HodoNegated => probe.verb().hodo_negated,
        ParticleCond::HodoTopicOnlyTail => tail_is_only_mo_wa(&tokens[index + 1..function_end]),
        ParticleCond::ComparedNominalBefore => index > 0 && limit::is_compared_nominal(&tokens[index - 1]),
        ParticleCond::QuantityWordBeforeBefore => index > 1 && limit::is_quantity_word(&tokens[index - 2]),
        ParticleCond::DegreeWord => {
            semantic_class::has(surface, SemClass::ParticleDegreeWord)
                && semantic_class::has(lemma, SemClass::ParticleDegreeWord)
        }
        ParticleCond::BakariSurface => {
            semantic_class::has(surface, SemClass::ParticleBakariSurface)
        }
        ParticleCond::PersonalHead => is_personal(head),
        ParticleCond::PlaceHead => is_place_head(head),
        ParticleCond::ConsequencePredicate => is_consequence_predicate(tokens, function_end),
        ParticleCond::PersonalPronounHead => is_personal_pronoun(head),
        ParticleCond::PersonPronounSurface => semantic_class::has_sym(head.surface.sym(), SemClass::PersonPronoun),
        ParticleCond::PersonSurface => semantic_class::has_sym(head.surface.sym(), SemClass::Person),
        ParticleCond::NiLocativeNounAfter => ni_locative_noun_after(probe),
        ParticleCond::NiHeadOk => n_head_ok(head),
        ParticleCond::HeadEndsHiragana => head.surface.ends_with(is_hiragana),
        ParticleCond::SaeBeforeConditional => sae_before_conditional(tokens, function_end),
        ParticleCond::JaNaiAfterOne => janai_follows(tokens, index + 1),
        ParticleCond::JaNaiAfterTwo => janai_follows(tokens, index + 2),
        ParticleCond::HonorificHead => {
            head.is(pos::SUFFIX_NOMINAL) && semantic_class::has_sym(head.surface.sym(), SemClass::ParticleHonorificHead)
        }
        ParticleCond::QuoteOnlyTailOk => quote_only_tail_ok(tokens, index + 2, function_end),
        ParticleCond::NamingVerbTail => bare_naming_verb_at(tokens, function_end),
        ParticleCond::QuoteNamesNextNoun => quote_names_next_noun,
        ParticleCond::ColloquialTeHead => colloquial_te_head_ok(head, probe.next(1)),
        ParticleCond::WhatYaraFollows => what_yara_particle_at(tokens, function_end),
    }
}

fn nominalizer_copula_ahead(probe: &ParticleProbe) -> bool {
    let ParticleProbe { tokens, index, .. } = *probe;
    index > 0
        && !tokens[index - 1].is(pos::AUX_VERB)
        && probe.next(1).is_some_and(|copula| {
            copula.is_da_or_desu_aux()
                && semantic_class::has_sym(
                    copula.surface.sym(),
                    SemClass::ParticleNominalizerCopulaSurface,
                )
        })
        && probe.next(2).is_none_or(|after| {
            after.is(pos::SUPPLEMENTARY_SYMBOL) || after.is(pos::FINAL_PARTICLE)
        })
}

fn adnominal_predicate_precedes(tokens: &[Token], index: usize) -> bool {
    index > 0
        && (tokens[index - 1].is(pos::ADJECTIVE) || tokens[index - 1].is(pos::VERB))
        && tokens[index - 1].form.is(JaForm::Adnominal)
}

fn is_bare_nante_tail(probe: &ParticleProbe) -> bool {
    let ParticleProbe {
        tokens, index, head, function_end, nante_head, predicate_follows, ..
    } = *probe;
    let follows_head = index > 0 && std::ptr::eq(&tokens[index - 1], head);
    predicate_follows
        && follows_head
        && index + 1 == function_end
        && nante_head
        && !head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
}

fn tail_is_only_mo_wa(tail: &[Token]) -> bool {
    tail.iter().all(|after| {
        after.is(pos::BINDING_PARTICLE)
            && semantic_class::has_sym(after.surface.sym(), SemClass::MoWaSurface)
    })
}

fn ni_locative_noun_after(probe: &ParticleProbe) -> bool {
    let ParticleProbe { origins, tokens, index, .. } = *probe;
    origins.token_after(tokens, index + 1).is_some_and(|after| {
        (after.is(pos::NOUN)
            && semantic_class::has_sym(after.surface.sym(), SemClass::NiLocativeNounSurface))
            || after.lemma.as_ref() == crate::transfer::N_TOKO_LEMMA
    })
}

fn bare_naming_verb_at(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_some_and(|naming| {
        naming.is(pos::VERB)
            && semantic_class::has_sym(naming.lemma.sym(), SemClass::QuoteVerbNaming)
    }) && tokens.get(at + 1).is_none_or(|after| after.surface.as_ref() != "か")
        && !say_degree_of_topic_at(tokens, at + 1)
}

fn say_degree_of_topic_at(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_some_and(|degree| degree.is_surface(pos::ADVERBIAL_PARTICLE, "ほど"))
        && tokens.get(at + 1).is_none_or(|after| after.surface.as_ref() != "の")
}

fn what_yara_particle_at(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_some_and(|what| what.is_lemma(pos::PRONOUN, "何"))
        && tokens
            .get(at + 1)
            .is_some_and(|yara| yara.is_surface(pos::ADVERBIAL_PARTICLE, "やら"))
        && tokens.get(at + 2).is_some_and(|after| {
            after.is(pos::CASE_PARTICLE) || after.is(pos::BINDING_PARTICLE)
        })
}

fn plain_kind(kind: ParticleSenseKind) -> ParticleKind {
    match kind {
        ParticleSenseKind::About => ParticleKind::About,
        ParticleSenseKind::AboutDemonstrative => ParticleKind::AboutDemonstrative,
        ParticleSenseKind::Additive => ParticleKind::Additive,
        ParticleSenseKind::Andetc => ParticleKind::Andetc,
        ParticleSenseKind::ChoiceCopula => ParticleKind::ChoiceCopula,
        ParticleSenseKind::Comparative => ParticleKind::Comparative,
        ParticleSenseKind::Direction => ParticleKind::Direction,
        ParticleSenseKind::Each => ParticleKind::Each,
        ParticleSenseKind::Emphasis => ParticleKind::Emphasis,
        ParticleSenseKind::Etc => ParticleKind::Etc,
        ParticleSenseKind::Genitive => ParticleKind::Genitive,
        ParticleSenseKind::IndefiniteWho => ParticleKind::IndefiniteWho,
        ParticleSenseKind::IndirectQuestion => ParticleKind::IndirectQuestion,
        ParticleSenseKind::Locative => ParticleKind::Locative,
        ParticleSenseKind::Merely => ParticleKind::Merely,
        ParticleSenseKind::Nanka => ParticleKind::Nanka,
        ParticleSenseKind::NanteQuote => ParticleKind::NanteQuote,
        ParticleSenseKind::NominalizerNo => ParticleKind::NominalizerNo,
        ParticleSenseKind::NominalizerNoAdnominal => ParticleKind::NominalizerNoAdnominal,
        ParticleSenseKind::NotToMention => ParticleKind::NotToMention,
        ParticleSenseKind::Object => ParticleKind::Object,
        ParticleSenseKind::Only => ParticleKind::Only,
        ParticleSenseKind::OnlyNegative => ParticleKind::OnlyNegative,
        ParticleSenseKind::OrSome => ParticleKind::OrSome,
        ParticleSenseKind::QuantityKa => ParticleKind::QuantityKa,
        ParticleSenseKind::QuoteDegree => ParticleKind::QuoteDegree,
        ParticleSenseKind::QuoteDegreeAdverbial => ParticleKind::QuoteDegreeAdverbial,
        ParticleSenseKind::QuoteAsNominal => ParticleKind::QuoteAsNominal,
        ParticleSenseKind::QuoteOnlyThat => ParticleKind::QuoteOnlyThat,
        ParticleSenseKind::QuoteTopic => ParticleKind::QuoteTopic,
        ParticleSenseKind::QuoteTopicEmphatic => ParticleKind::QuoteTopicEmphatic,
        ParticleSenseKind::Subject => ParticleKind::Subject,
        ParticleSenseKind::Topic => ParticleKind::Topic,
        ParticleSenseKind::EvenCopula => ParticleKind::EvenCopula,
        ParticleSenseKind::AsPersonal => ParticleKind::AsPersonal,
        ParticleSenseKind::Instrumental => ParticleKind::Instrumental,
        ParticleSenseKind::TopicAt => ParticleKind::TopicAt,
        ParticleSenseKind::AlsoAt => ParticleKind::AlsoAt,
        ParticleSenseKind::AlsoIn => ParticleKind::AlsoIn,
        ParticleSenseKind::WhyIdiom => ParticleKind::WhyIdiom,
    }
}

pub fn sense_kind(sense: ParticleSense, probe: &ParticleProbe) -> ParticleKind {
    match sense {
        ParticleSense::Kind(kind) => plain_kind(kind),
        ParticleSense::Text(text) => ParticleKind::LikeText(text),
        ParticleSense::Enumerate { with_coda, without_coda } => ParticleKind::Enumerate { with_coda, without_coda },
        ParticleSense::DativeOfBase => {
            let role = base_role(BaseKey::Ni, probe.tokens, probe.index, probe.head, &probe.verb());
            dative_kind(role, DativeMarker::None)
        }
    }
}

pub fn particle_row_in<'a>(
    probe: &ParticleProbe<'a>,
    fact: &'a dyn Fn(ParticleCond) -> bool,
) -> ParticleRowIn<'a> {
    let ParticleProbe { origins, tokens, index, head, function_end, .. } = *probe;
    ParticleRowIn {
        window: TokensWithGapsIn::of(tokens.get(index..).unwrap_or(&[]), origins, index),
        before2: index.checked_sub(2).and_then(|at| tokens.get(at)),
        before: index.checked_sub(1).and_then(|at| tokens.get(at)),
        head: Some(head),
        function_end: tokens.get(function_end),
        when: fact_cell(fact),
    }
}

pub fn particle_de_row_in<'a>(
    probe: &ParticleProbe<'a>,
    fact: &'a dyn Fn(ParticleDeCond) -> bool,
) -> ParticleDeRowIn<'a> {
    let ParticleProbe { origins, tokens, index, head, function_end, .. } = *probe;
    ParticleDeRowIn {
        window: TokensWithGapsIn::of(tokens.get(index..).unwrap_or(&[]), origins, index),
        before2: index.checked_sub(2).and_then(|at| tokens.get(at)),
        before: index.checked_sub(1).and_then(|at| tokens.get(at)),
        head: Some(head),
        function_end: tokens.get(function_end),
        when: fact_cell(fact),
    }
}

pub fn lookup_sense(table: TableRef<ParticleRow>, probe: &ParticleProbe) -> Option<(ParticleKind, usize)> {
    let fact = |cond: ParticleCond| particle_cond_holds(probe, cond);
    let input = particle_row_in(probe, &fact);
    let ShapeLookup::Selected(Chosen { row, consumed }) = table_eval::select(table, &input) else { return None };
    log_particle(row);
    pattern_trace::record(|trace| {
        trace
            .phase(Phase::Interpret)
            .event("particle_row")
            .result(Outcome::Selected)
            .text("table", row.trace_position().0.id)
            .text("row", row.id())
            .interval("g", probe.index, probe.index + consumed);
    });
    Some((sense_kind(row.out(), probe), consumed))
}
