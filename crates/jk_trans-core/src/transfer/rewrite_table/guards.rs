use std::sync::OnceLock;

use crate::dictionary::Dictionary;
use crate::token::Token;
use crate::transfer::RewriteTokGuard;
use crate::transfer::grammar::nominal_chain::reading;

pub mod arise_noun;
pub mod same_noun_frame;
pub mod time_span_noun;
pub mod classical_ri;
pub mod hada_adjective;
pub mod kou_kusai;
pub mod ku_adverb;
pub mod mimetic;
pub mod nai_idiom;
pub mod restore_verb;
pub mod shaped_head;
pub mod sugi_dewa;

pub fn id_of(name: &str) -> u16 {
    let position = RewriteTokGuard::NAMES.iter().position(|&declared| declared == name);
    let position = position.unwrap_or_else(|| panic!("undeclared ex= guard {name}"));
    position as u16
}

pub fn name_of(id: u16) -> &'static str {
    RewriteTokGuard::NAMES[id as usize]
}

pub type Neighbor<'f, 't> = &'f dyn Fn(isize) -> Option<&'t Token>;

#[derive(Clone, Copy)]
enum GuardFn {
    Token(fn(&Token) -> bool),
    Dictionary(fn(&Token, &Dictionary) -> bool),
    Neighbors(for<'f, 't> fn(Neighbor<'f, 't>) -> bool),
}

fn resolved() -> &'static [GuardFn] {
    static GUARDS: OnceLock<Vec<GuardFn>> = OnceLock::new();
    GUARDS.get_or_init(|| {
        let resolve = |name: &&str| RewriteTokGuard::from_name(name).unwrap_or_else(|| panic!("guard {name} unknown to RewriteTokGuard"));
        RewriteTokGuard::NAMES.iter().map(|name| guard_fn(resolve(name))).collect()
    })
}

pub fn token_guard_by_id(
    id: u16,
    token: &Token,
    near: Neighbor,
    dictionary: &Dictionary,
) -> bool {
    match resolved()[id as usize] {
        GuardFn::Token(guard) => guard(token),
        GuardFn::Dictionary(guard) => guard(token, dictionary),
        GuardFn::Neighbors(guard) => guard(near),
    }
}

pub fn table_guard_by_name(name: &str, token: &Token) -> bool {
    match resolved()[id_of(name) as usize] {
        GuardFn::Token(guard) => guard(token),
        GuardFn::Dictionary(_) | GuardFn::Neighbors(_) => panic!("{}", line_guard_in_table(name)),
    }
}

fn line_guard_in_table(name: &str) -> String {
    format!("ex= guard {name} cannot be used in a table: the check needs a dictionary or the line (table evaluation has neither)")
}

pub fn check_table_guards(names: &[impl AsRef<str>]) -> Result<(), String> {
    let needs_line = |name: &&str| !matches!(resolved()[id_of(name) as usize], GuardFn::Token(_));
    match names.iter().map(|name| name.as_ref()).find(needs_line) {
        Some(name) => Err(line_guard_in_table(name)),
        None => Ok(()),
    }
}

pub fn check_compiled_table_guards() -> Result<(), String> {
    check_table_guards(RewriteTokGuard::TABLE_NAMES)
}

fn guard_fn(guard: RewriteTokGuard) -> GuardFn {
    match guard {
        RewriteTokGuard::RenyouNounVerbListed => GuardFn::Dictionary(restore_verb::renyou_noun_verb_listed),
        RewriteTokGuard::RenyouNounIchidanListed => GuardFn::Dictionary(restore_verb::renyou_noun_ichidan_listed),
        RewriteTokGuard::RenyouLemmaVerbListed => GuardFn::Dictionary(restore_verb::renyou_lemma_verb_listed),
        RewriteTokGuard::RenyouLemmaIchidanListed => GuardFn::Dictionary(restore_verb::renyou_lemma_ichidan_listed),
        RewriteTokGuard::LightVerbEventNoun => GuardFn::Token(restore_verb::light_verb_event_noun),
        RewriteTokGuard::RenyouNounVerbVerbal => GuardFn::Dictionary(restore_verb::renyou_noun_verb_verbal),
        RewriteTokGuard::RenyouNounGlossOfVerb => GuardFn::Dictionary(restore_verb::renyou_noun_gloss_of_verb),
        RewriteTokGuard::RenyouNounIchidanVerbal => GuardFn::Dictionary(restore_verb::renyou_noun_ichidan_verbal),
        RewriteTokGuard::SuruCollocationListed => GuardFn::Dictionary(restore_verb::suru_collocation_listed),
        RewriteTokGuard::DictionarySuruNoun => GuardFn::Token(restore_verb::dictionary_suru_noun),
        RewriteTokGuard::NounDoesAsOwnVerb => GuardFn::Dictionary(restore_verb::noun_does_as_own_verb),
        RewriteTokGuard::OwnSahenVerbListed => GuardFn::Dictionary(restore_verb::own_sahen_verb_listed),
        RewriteTokGuard::NaruCompoundListed => GuardFn::Dictionary(restore_verb::naru_compound_listed),
        RewriteTokGuard::SugiCompoundNounListed => GuardFn::Dictionary(sugi_dewa::sugi_compound_noun_listed),
        RewriteTokGuard::ClassicalRiPhraseAbsent => GuardFn::Dictionary(classical_ri::classical_ri_phrase_absent),
        RewriteTokGuard::KouOverlayPresent => GuardFn::Dictionary(kou_kusai::kou_overlay_present),
        RewriteTokGuard::KusaiAdjectiveListed => GuardFn::Dictionary(kou_kusai::kusai_adjective_listed),
        RewriteTokGuard::MimeticShapedAdverb => GuardFn::Dictionary(mimetic::mimetic_shaped_adverb),
        RewriteTokGuard::DescriptiveSuruVerb => GuardFn::Dictionary(mimetic::descriptive_suru_verb),
        RewriteTokGuard::AriseSubjectNoun => GuardFn::Token(arise_noun::arise_subject_noun),
        RewriteTokGuard::TimeSpanNoun => GuardFn::Token(time_span_noun::time_span_noun),
        RewriteTokGuard::HadaAdjectiveListed => GuardFn::Dictionary(hada_adjective::hada_adjective_listed),
        RewriteTokGuard::KuAdverbAdjectiveListed => GuardFn::Dictionary(ku_adverb::ku_adverb_adjective_listed),
        RewriteTokGuard::NaiIdiomNounListed => GuardFn::Dictionary(nai_idiom::nai_idiom_noun_listed),
        RewriteTokGuard::ShapedPredicateHead => GuardFn::Dictionary(shaped_head::shaped_predicate_head),
        RewriteTokGuard::CountingUnit => GuardFn::Token(reading::is_counting_unit),
        RewriteTokGuard::IntransitiveGodanPartner => {
            GuardFn::Token(crate::verb_transitivity::has_intransitive_godan_partner)
        }
        RewriteTokGuard::GodanPotentialForm => GuardFn::Token(Token::is_godan_potential_verb),
        RewriteTokGuard::FramedBySameNoun => GuardFn::Neighbors(same_noun_frame::framed_by_same_noun),
    }
}
