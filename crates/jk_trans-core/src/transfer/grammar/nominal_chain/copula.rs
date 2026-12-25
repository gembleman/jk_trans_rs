use crate::transfer::inflection::InflectionRole;
use super::super::tail::darou::{DarouHost, DarouPlace, DarouTail, TailCtx, darou_tail, is_ka_final_lemma_without_wave_mark};
use super::super::{DarouQuoteSite, NoKaNext, darou_quote_widened};
use super::super::predicate_chain::head_nominal::noun_head_takes_copula;
use super::*;
use super::stages::first_hit;
use crate::transfer::context::punct::is_comma_surface;
use crate::transfer::grammar::{WonderedClause, is_interrogative_word};
use crate::transfer::grammar::predicate_chain::pattern::is_ka_any;
use crate::transfer::table_eval::columns::{FactsIn, TokensIn};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, expect_column};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    COPULA_CAUSE_REF, COPULA_TAIL_CONNECTIVE_REF, CopulaCauseRowIn, CopulaTailRowIn, DE_WA_ARU_REF,
    DeWaAruRow, DeWaAruRowIn,
};
use jk_trans_rules_ir::generate_schema::{
    CauseKind, CausePoliteness, Connective, CopulaCauseCond, CopulaTailCond,
};
use jk_trans_rules_ir::table_ir::fixed::{CauseSense, Politeness};
use jk_trans_rules_ir::table_ref::col;

expect_column!(DeWaAruRow::WINDOW: col::PrefixTokens);

pub mod first;
pub mod guard;
pub mod tails;

use first::copula_first_morpheme;
use tails::{copula_past_explanation, copula_quote_tails, copula_special_tails};

pub fn check_particle_tables() -> Result<(), String> {
    first::check_na_no_clause_particles()?;
    tails::quote::check_dano_particles()
}

pub(super) fn is_focus_particle(token: &Token) -> bool {
    token.is(pos::BINDING_PARTICLE) || token.is(pos::ADVERBIAL_PARTICLE)
}

pub fn is_case_de_after_copula_head(tokens: &[Token], index: usize) -> bool {
    index > 0
        && tokens.get(index).is_some_and(|de| de.is_surface(pos::CASE_PARTICLE, "で"))
        && !tokens.get(index + 1).is_some_and(is_focus_particle)
        && noun_head_takes_copula(&tokens[index - 1])
}

pub fn copula_entry_point(
    tokens: &[Token],
    index: usize,
    at_function_start: bool,
) -> Option<usize> {
    let token = tokens.get(index)?;
    if token.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(token, SemClass::DaDesuJaLemma)
    {
        return Some(index);
    }
    if token.is_lemma(pos::AUX_VERB, "なり-断定")
        && token.surface.as_ref() == "なる"
        && index > 0
        && (tokens[index - 1].is(pos::ADJECTIVAL_NOUN) || tokens[index - 1].is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE))
    {
        return Some(index);
    }
    let after_only = index > 0
        && tokens[index - 1].is(pos::ADVERBIAL_PARTICLE)
        && semantic_class::has_sym(tokens[index - 1].lemma.sym(), SemClass::DakeBakariLemma);
    if token.is(pos::FINAL_PARTICLE) && (at_function_start || after_only) {
        return Some(index);
    }
    if token.is_lemma(pos::FINAL_PARTICLE, "か")
        && index > 0
        && (tokens[index - 1].is_surface(pos::BINDING_PARTICLE, "も")
            || tokens[index - 1].is_surface(pos::ADVERBIAL_PARTICLE, "だけ"))
    {
        return Some(index);
    }
    if at_function_start && token.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") {
        return Some(index);
    }
    if token.is_surface(pos::CASE_PARTICLE, "で")
        && tokens
            .get(index + 1)
            .is_some_and(|verb| verb.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る"))
    {
        return Some(index);
    }
    if token.is_surface(pos::CASE_PARTICLE, "で")
        && tokens.get(index + 1).is_some_and(|verb| verb.is_lemma(pos::AUX_VERB, "やがる"))
    {
        return Some(index);
    }
    if token.is_surface(pos::CASE_PARTICLE, "で")
        && tokens.get(index + 1).is_some_and(|wa| wa.is_lemma(pos::BINDING_PARTICLE, "は"))
    {
        return Some(index + 1);
    }
    if is_case_de_after_copula_head(tokens, index) {
        return Some(index);
    }
    None
}

pub fn is_nagara_mo_function(function: &[Token]) -> bool {
    matches!(function, [nagara, mo]
        if nagara.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") && mo.is_surface(pos::BINDING_PARTICLE, "も"))
}

pub fn is_bare_tte_function(function: &[Token]) -> bool {
    matches!(function, [tte] if tte.is_surface(pos::ADVERBIAL_PARTICLE, "って") || is_tsuu_rentai(tte))
}

pub fn copula_tone_split(slice: &[Token]) -> Option<ToneSplit> {
    let tte_at = slice.iter().rposition(is_tte_or_tsuu)?;
    let post = &slice[tte_at + 1..];
    let post_iu = matches!(post, [iu] if iu.is_say_verb());
    let post_tone = !post.is_empty() && post.iter().all(is_quote_tone);
    if !(post.is_empty() || post_iu || post_tone) {
        return None;
    }
    let mut core_end = tte_at;
    while core_end > 0 && is_quote_tone(&slice[core_end - 1]) {
        core_end -= 1;
    }
    let pre_tone = &slice[core_end..tte_at];
    let bare_negative = post.is_empty()
        && pre_tone.is_empty()
        && core_end >= 2
        && slice[core_end - 1].is_nai_adjective()
        && slice[core_end - 1].form.is(JaForm::Terminal);
    if core_end == 0
        || (post.is_empty() && pre_tone.is_empty() && !bare_negative)
        || (post_iu && pre_tone.is_empty())
        || slice[core_end - 1].form.is(JaForm::Volitional)
        || slice[core_end - 1].is_surface(pos::FINAL_PARTICLE, "か")
    {
        return None;
    }
    let has_na = pre_tone.iter().any(|t| t.lemma.as_ref() == "な");
    Some(ToneSplit { core_end, post_tone, post_iu, has_pre_tone: !pre_tone.is_empty(), has_na, bare_negative })
}

pub struct ToneSplit {
    core_end: usize,
    post_tone: bool,
    post_iu: bool,
    has_pre_tone: bool,
    has_na: bool,
    bare_negative: bool,
}

pub fn apply_copula_tone(
    split: &ToneSplit,
    infl: Inflection,
    quote_next: QuoteNextContext<'_>,
) -> Option<Inflection> {
    let (post_tone, post_iu, has_na) = (split.post_tone, split.post_iu, split.has_na);
    let sentence_final = quote_next.is_final();
    let final_like = sentence_final || quote_next.kind() == Some(BunsetsuKind::Symbol);
    if split.bare_negative && (sentence_final || quote_next.ends_bare()) {
        return None;
    }
    if post_tone {
        if split.has_pre_tone
            || !final_like
            || !matches!(
                infl.bare_final_mood(),
                Some(crate::transfer::ir::FinalMood::Declarative | crate::transfer::ir::FinalMood::Assertive)
            )
        {
            return None;
        }
        return Some(Inflection {
            ending: FrameEnding::HEARSAY,
            rule_id: "chain.copula_hearsay_tone",
            role: InflectionRole::Plain,
            ..infl
        });
    }
    let adnominal = post_iu
        || (quote_next.head_is_nominal
            && !quote_next.is_comma()
            && !quote_next.quote_subject_follows());
    if !(adnominal
        || quote_next.kind() == Some(BunsetsuKind::Predicate)
        || quote_next.quote.licenses_tte_quote()
        || quote_next.is_comma()
        || final_like)
    {
        return None;
    }
    let qmood = match infl.quote_mood_of_final() {
        Some(qmood @ (QuoteMood::Declarative | QuoteMood::Question)) => qmood,
        _ => return None,
    };
    let ending = if has_na
        && qmood == QuoteMood::Declarative
        && !adnominal
        && !quote_next.next_is_speech()
    {
        ir::WONDER_EXCLAIM
    } else if adnominal {
        ir::quote_adnominal(qmood)
    } else {
        ir::quotative(qmood)
    };
    let role = InflectionRole::Plain;
    Some(Inflection { ending, rule_id: "chain.copula_quote_tone", role, ..infl })
}

#[derive(Clone, Copy)]
pub struct ChainProbe<'t> {
    tokens: &'t [Token],
    start: usize,
    bunsetsu: &'t Bunsetsu,
    quote_next: QuoteNextContext<'t>,
    preceded_by_locative: bool,
    is_predicate_path: bool,
}

fn stage_derived_ja_topicalized(p: &ChainProbe) -> Option<Inflection> {
    let ChainProbe { tokens, start, bunsetsu, .. } = *p;
    let derived = matches!(bunsetsu.own_op(), Some(ConstructionOp::Derived(_)))
        || tokens[bunsetsu.content.end.saturating_sub(1)].mark.retag
            == Some(crate::token::RetagMark::DerivedNominal);
    let topic_function = matches!(&tokens[start..bunsetsu.function.end], [ja]
            if ja.is_fused_copula())
        || matches!(&tokens[start..bunsetsu.function.end], [de, wa]
            if de.is_de_copula() && wa.is_lemma(pos::BINDING_PARTICLE, "は"));
    (derived && topic_function).then(|| {
        Inflection::plain(
            ir::relation_focus(Rel::Sequence, Particle::Topic),
            "chain.derived_ja_topicalized",
        )
    })
}

fn stage_ja_topicalized(p: &ChainProbe) -> Option<Inflection> {
    let ChainProbe { tokens, start, bunsetsu, quote_next, is_predicate_path, .. } = *p;
    let demonstrative_ja = matches!(bunsetsu.own_op(), Some(ConstructionOp::DemonstrativeNo { .. }))
        && !bunsetsu.content(tokens).iter().any(|token| token.is(pos::VERB))
        && matches!(
            quote_next.kind(),
            Some(BunsetsuKind::Predicate | BunsetsuKind::Nominal | BunsetsuKind::Adverbial)
        )
        && !quote_next.is_comma()
        && !quote_next.is_terminal_punct();
    if (quote_next.next_is_evaluative() || demonstrative_ja)
        && match &tokens[start..bunsetsu.function.end] {
            [ja] => {
                ja.is_fused_copula()
                    || (ja.is_lemma(pos::BINDING_PARTICLE, "は") && de_wa_iru_follows(tokens, bunsetsu))
            }
            [de, wa] => {
                de.is_da_aux()
                    && de.surface.as_ref() == "で"
                    && wa.is_lemma(pos::BINDING_PARTICLE, "は")
                    && de_wa_iru_follows(tokens, bunsetsu)
            }
            _ => false,
        }
    {
        let ending = if is_predicate_path {
            ir::relation_focus(Rel::Sequence, Particle::Topic)
        } else {
            FrameEnding::ADVERBIAL_TOPIC
        };
        return Some(Inflection::plain(ending, "chain.ja_topicalized"));
    }
    None
}

fn stage_janai_koto(p: &ChainProbe) -> Option<Inflection> {
    let ChainProbe { tokens, start, bunsetsu, quote_next, .. } = *p;
    if let Some(slice) = tokens.get(start..bunsetsu.function.end)
        && let [ja] = slice
        && ja.is_da_aux()
        && ja.surface.as_ref() == "じゃ"
        && ja.form == CForm::CONTINUATIVE_FUSION
        && (janai_omitted_head(&tokens[bunsetsu.content.end.saturating_sub(1)]) || quote_next.follow.force_not_that)
        && !negation_follows(tokens, bunsetsu.function.end)
        && quote_next.is_final()
    {
        return Some(
            Inflection::plain(FrameEnding::ASSERTIVE, "chain.janai_koto")
                .with_polarity(Polarity::Negative),
        );
    }
    None
}

fn stage_de_na_tail(p: &ChainProbe) -> Option<Inflection> {
    let ChainProbe { tokens, start, bunsetsu, quote_next, .. } = *p;
    if let Some(slice) = tokens.get(start..bunsetsu.function.end)
        && let [de, na] = slice
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && na.is(pos::FINAL_PARTICLE)
        && semantic_class::has_sym(na.surface.sym(), SemClass::NaVariantSurface)
        && quote_next.is_final()
    {
        let content = &tokens[bunsetsu.content.start..bunsetsu.content.end];
        let kind = match tokens[bunsetsu.content.end.saturating_sub(1)].lemma.as_ref() {
            _ if content.iter().any(|t| t.is(pos::NOUN) && t.lemma.as_ref() == "御陰") => {
                FrameEnding::farewell("덕분에 말이야")
            }
            "元気" => FrameEnding::farewell("건강해"),
            "達者" => FrameEnding::farewell("잘 지내"),
            word if semantic_class::has(word, SemClass::TeNaMeansNoun) => FrameEnding::TE_NA_MEANS,
            word if semantic_class::has(word, SemClass::TeNaPlaceNoun) => FrameEnding::TE_NA_PLACE,
            _ => FrameEnding::TE_NA_CAUSE,
        };
        return Some(Inflection::plain(kind, "chain.de_na_tail"));
    }
    None
}

fn stage_janai_mai_shi(p: &ChainProbe) -> Option<Inflection> {
    let ChainProbe { tokens, start, bunsetsu, .. } = *p;
    if let Some(slice) = tokens.get(start..bunsetsu.function.end)
        && let [head @ .., aru, mai, shi] = slice
        && matches!(
            head,
            [ja] if ja.is_fused_copula()
        ) | matches!(
            head,
            [de, wa] if (de.is_surface(pos::CASE_PARTICLE, "で") || de.is_da_aux())
                && de.surface.as_ref() == "で"
                && wa.is_lemma(pos::BINDING_PARTICLE, "は")
        )
        && aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        && aru.surface.as_ref() == "ある"
        && mai.is_lemma(pos::AUX_VERB, "まい")
        && shi.is_surface(pos::CONJUNCTIVE_PARTICLE, "し")
    {
        return Some(Inflection::plain(
            FrameEnding::NOT_EITHER_AND,
            "chain.janai_mai_shi",
        ));
    }
    None
}

fn stage_tsutte_darou(p: &ChainProbe) -> Option<Inflection> {
    let ChainProbe { tokens, start, bunsetsu, quote_next, .. } = *p;
    let slice = tokens.get(start..bunsetsu.function.end)?;
    if quote_next.is_final_or_comma() || quote_next.kind() == Some(BunsetsuKind::Symbol) {
        return copula_tsutte_darou(slice);
    }
    None
}

fn is_topic_or_subject_marker(token: &Token) -> bool {
    token.is_surface(pos::BINDING_PARTICLE, "は") || token.is_surface(pos::CASE_PARTICLE, "が")
}

fn ends_earlier_clause(token: &Token, next: Option<&Token>) -> bool {
    (token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB))
        && !token.form.is(JaForm::Adnominal)
        && !next.is_some_and(|next| next.is(pos::AUX_VERB))
}

fn quotes_earlier_clause(tokens: &[Token], index: usize) -> bool {
    tokens[index].is_quote_particle()
        && !index.checked_sub(1).and_then(|before| tokens.get(before)).is_some_and(Token::is_nominal_word)
}

pub(super) fn topic_precedes_in_clause(tokens: &[Token], content_start: usize) -> bool {
    let mut before = tokens[..content_start].iter().enumerate().rev();
    while let Some((index, token)) = before.next() {
        if token.is_sentence_break_mark() || token.is_opening_bracket_mark() {
            return false;
        }
        if is_topic_or_subject_marker(token) {
            return true;
        }
        if quotes_earlier_clause(tokens, index) || ends_earlier_clause(token, tokens.get(index + 1)) {
            return false;
        }
        if is_comma_surface(token.surface.as_ref()) {
            return before.next().is_some_and(|(_, token)| is_topic_or_subject_marker(token));
        }
    }
    false
}

fn is_subject_noun_head(head: &Token) -> bool {
    (head.is(pos::NOUN) || head.is(pos::SUFFIX_NOMINAL))
        && !head.is(pos::ADJECTIVAL_NOUN_LIKE)
        && !head.is_formal_noun()
}

pub(super) fn is_datte_person_like(head: &Token) -> bool {
    !head.is(pos::SUFFIX)
        && (is_personal(head)
            || semantic_class::has_text(&head.surface, SemClass::DattePerson)
            || semantic_class::has_text(&head.surface, SemClass::ChildAdultNounSurface)
            || head.is_first_person_plural_lemma())
}

pub(super) fn names_a_person(token: &Token) -> bool {
    token.is(pos::PRONOUN)
        || token.is(pos::NOUN_PROPER_PERSON)
        || token.is(pos::SUFFIX)
        || is_personal(token)
        || semantic_class::has_exact_lemma(token, SemClass::Person)
}

fn is_noun_modifier(token: &Token) -> bool {
    token.is_nominal_word()
        || token.is(pos::PREFIX)
        || token.is(pos::ADNOMINAL)
        || token.is(pos::ADVERB)
        || token.is_surface(pos::CASE_PARTICLE, "の")
}

fn ga_subject_of_noun(tokens: &[Token], content_start: usize) -> Option<&Token> {
    let modifiers = tokens[..content_start].iter().rev().take_while(|token| is_noun_modifier(token));
    let marker = content_start.checked_sub(modifiers.count() + 1)?;
    tokens[marker].is_ga_case_particle().then(|| tokens.get(marker.checked_sub(1)?)).flatten()
}

fn cognition_predicate_follows(after: &[Token]) -> bool {
    after
        .iter()
        .take_while(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
        .find(|token| token.is(pos::VERB) || token.is(pos::ADJECTIVE))
        .is_some_and(|verb| {
            let lemma = verb.lemma.untagged_sym();
            semantic_class::has_sym(lemma, SemClass::QuoteVerbFactive)
                || semantic_class::has_sym(lemma, SemClass::QuoteVerbThink)
        })
}

fn next_noun_takes_quote(quote_next: QuoteNextContext<'_>) -> bool {
    quote_next.next_names_evidence_noun() || quote_next.next_is_formal_nominal_head()
}

fn can_name_a_learned_fact(head: &Token) -> bool {
    head.is(pos::NOUN)
        && !head.is(pos::NOUN_PROPER)
        && !head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !head.is_formal_noun()
        && !is_datte_person_like(head)
        && !names_a_person(head)
}

const COMPARED_WITH_THOUGHT: [&str; 2] = ["より", "以上"];
const POINTED_MANNERS: [&str; 2] = ["そう", "こう"];

fn saying_verb_after_comma(after: &[Token]) -> Option<&Token> {
    let (comma, clause) = after.split_first()?;
    if !is_comma_surface(comma.surface.as_ref()) {
        return None;
    }
    let verb_at = clause
        .iter()
        .take_while(|token| !token.is_sentence_end_mark())
        .take_while(|token| !POINTED_MANNERS.contains(&token.surface.as_ref()))
        .position(|token| token.is(pos::VERB) || token.is(pos::ADJECTIVE))?;
    let compared = clause[verb_at + 1..]
        .iter()
        .take(2)
        .any(|token| COMPARED_WITH_THOUGHT.contains(&token.surface.as_ref()));
    Some(&clause[verb_at]).filter(|verb| verb.is(pos::VERB) && !compared)
}

fn is_claimed_before_saying(tokens: &[Token], bunsetsu: &Bunsetsu, datte_at: usize) -> bool {
    let head = &tokens[bunsetsu.content.end.saturating_sub(1)];
    let modified = tokens[..bunsetsu.content.start]
        .last()
        .is_some_and(|before| before.form.is(JaForm::Adnominal) && before.is_predicate_word());
    let predicate_noun = head.is(pos::ADJECTIVAL_NOUN) || can_name_a_learned_fact(head);
    saying_verb_after_comma(&tokens[datte_at + 2..]).is_some_and(|verb| {
        let lemma = verb.lemma.untagged_sym();
        (predicate_noun && semantic_class::has_sym(lemma, SemClass::QuoteVerbAcrossSubject))
            || (modified && semantic_class::has_sym(lemma, SemClass::QuoteVerbThink))
    })
}

pub(super) fn datte_closes_quote(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    datte_at: usize,
    quote_next: QuoteNextContext<'_>,
) -> bool {
    let head = &tokens[bunsetsu.content.end.saturating_sub(1)];
    let asks_who = head.is(pos::PRONOUN) && is_interrogative_word(head);
    let is_tte = tokens[datte_at + 1].is_surface(pos::ADVERBIAL_PARTICLE, "って");
    if !is_tte || asks_who || tokens[bunsetsu.content.start].is(pos::NOUN_NUMERAL) {
        return false;
    }
    let evidence = quote_next.next_names_evidence_noun();
    let person_like = is_datte_person_like(head);
    let learned = quote_next.next_is_factive_verb() && can_name_a_learned_fact(head);
    if learned
        || (evidence && !person_like && !head.is(pos::PRONOUN))
        || is_claimed_before_saying(tokens, bunsetsu, datte_at)
    {
        return true;
    }
    ga_subject_of_noun(tokens, bunsetsu.content.start)
        .is_some_and(|subject| !person_like || names_a_person(subject))
        && (next_noun_takes_quote(quote_next) || cognition_predicate_follows(&tokens[datte_at + 2..]))
}

pub(super) fn telling_verb_follows(after: &[Token]) -> bool {
    let clause_end = after
        .iter()
        .position(|token| token.is_sentence_end_mark() || token.is(pos::BRACKET_CLOSE))
        .unwrap_or(after.len());
    after[..clause_end].windows(2).any(|pair| {
        pair[1].is(pos::VERB)
            && semantic_class::has_sym(pair[1].lemma.untagged_sym(), SemClass::QuoteVerbRemoteTo)
            && !pair[0].is_surface(pos::CASE_PARTICLE, "を")
    })
}

pub(super) fn datte_echoes(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    datte_at: usize,
    quote_next: QuoteNextContext<'_>,
) -> bool {
    if !tokens[datte_at + 1].is_surface(pos::ADVERBIAL_PARTICLE, "って") {
        return false;
    }
    let head = &tokens[bunsetsu.content.end.saturating_sub(1)];
    let in_sentence = |token: &&Token| !token.is_sentence_end_mark();
    let before = || tokens[..datte_at].iter().rev().take_while(in_sentence);
    let conceded = before()
        .any(|token| semantic_class::has_sym(token.surface.sym(), SemClass::DeConcessiveCue));
    let is_datte = |pair: &[Token]| {
        pair[0].is_copula(CopulaForm::Plain) && pair[1].is_surface(pos::ADVERBIAL_PARTICLE, "って")
    };
    let paired = tokens[..datte_at]
        .windows(2)
        .rev()
        .take_while(|pair| !pair.iter().any(Token::is_sentence_end_mark))
        .chain(
            tokens[datte_at + 2..]
                .windows(2)
                .take_while(|pair| !pair.iter().any(Token::is_sentence_end_mark)),
        )
        .any(is_datte);
    let echoed_adjectival = head.is(pos::ADJECTIVAL_NOUN)
        && quote_next.is_comma()
        && !quote_next.quote.licenses_tte_quote();
    let bracket_closed_noun = head.is(pos::NOUN)
        && !is_datte_person_like(head)
        && !is_personal(head)
        && quote_next.is_closing_bracket_only();
    (echoed_adjectival || bracket_closed_noun) && !conceded && !paired
}

fn datte_is_also_particle(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> bool {
    let head = &tokens[bunsetsu.content.end.saturating_sub(1)];
    head.is(pos::PRONOUN)
        || (quote_next.is_comma()
            && is_subject_noun_head(head)
            && !topic_precedes_in_clause(tokens, bunsetsu.content.start))
}

fn stage_tone_split(p: &ChainProbe) -> Option<Inflection> {
    let ChainProbe { tokens, start, bunsetsu, quote_next, preceded_by_locative, is_predicate_path } = *p;
    let also_particle = datte_is_also_particle(tokens, bunsetsu, quote_next);
    if let Some(split) = tokens.get(start..bunsetsu.function.end).and_then(copula_tone_split)
        && !(also_particle && split.post_tone)
    {
        let mut inner_next = quote_next;
        inner_next.site.forced_final();
        inner_next.site.without_nominal_head();
        inner_next.quote.without_tte_quote();
        let mut shortened = bunsetsu.clone();
        shortened.function.end = start + split.core_end;
        if let Some(core) = parse_copula_chain(
            tokens,
            start,
            &shortened,
            inner_next,
            preceded_by_locative,
            is_predicate_path,
        ) && let Some(quoted) = apply_copula_tone(&split, core, quote_next)
        {
            return Some(quoted);
        }
    }
    None
}

fn chain_stage(probe: &ChainProbe<'_>) -> Option<Inflection> {
    first_hit!(|member| member(probe);
        "DerivedJaTopicalized" => stage_derived_ja_topicalized,
        "JaTopicalized" => stage_ja_topicalized,
        "JanaiKoto" => stage_janai_koto,
        "DeNaTail" => stage_de_na_tail,
        "JanaiMaiShi" => stage_janai_mai_shi,
        "TsutteDarou" => stage_tsutte_darou,
        "ToneSplit" => stage_tone_split,
    )
    .flatten()
}

pub fn parse_copula_chain(
    tokens: &[Token],
    start: usize,
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
    preceded_by_locative: bool,
    is_predicate_path: bool,
) -> Option<Inflection> {
    if start > bunsetsu.function.end {
        return None;
    }
    let probe = ChainProbe { tokens, start, bunsetsu, quote_next, preceded_by_locative, is_predicate_path };
    if let Some(decided) = chain_stage(&probe) {
        return Some(decided);
    }
    let parsed = parse_copula_chain_core(
        tokens,
        start,
        bunsetsu,
        quote_next,
        preceded_by_locative,
        is_predicate_path,
    );
    if parsed.is_some() {
        return parsed;
    }
    let (virtual_tokens, virtual_bunsetsu) = rewrite_de_aru(tokens, bunsetsu, start)?;
    parse_copula_chain_core(
        &virtual_tokens,
        start,
        &virtual_bunsetsu,
        quote_next,
        preceded_by_locative,
        is_predicate_path,
    )
}

#[derive(Clone, Copy)]
pub struct CopulaInput<'t> {
    tokens: &'t [Token],
    start: usize,
    bunsetsu: &'t Bunsetsu,
    quote_next: QuoteNextContext<'t>,
    preceded_by_locative: bool,
    is_predicate_path: bool,
    end: usize,
    slice: &'t [Token],
    head: &'t Token,
    head_nominalizer: bool,
    is_function_word_content: bool,
    sentence_final: bool,
}

#[derive(Clone, Copy)]
pub struct CopulaState {
    cursor: usize,
    polarity: Polarity,
    tense: Tense,
    polite: bool,
    pub ending: Option<FrameEnding>,
    tag: CopulaTag,
    rule_id: &'static str,
    bare_copula: bool,
    implicit_da_tte: bool,
}

#[derive(Clone, Copy)]
struct PastKaFacts<'t> {
    slice: &'t [Token],
    head: &'t Token,
    quote_next: QuoteNextContext<'t>,
    sentence_final: bool,
}

fn ends_with_past_ka(slice: &[Token]) -> bool {
    let ka_after_past = |past: &Token, ka: &Token| {
        past.is(pos::AUX_VERB) && ka.is_surface(pos::FINAL_PARTICLE, "か")
    };
    match slice {
        [.., past, no, ka] if no.is(pos::NOMINALIZING_PARTICLE) => ka_after_past(past, ka),
        [.., past, ka] => ka_after_past(past, ka),
        _ => false,
    }
}

fn realizes_past_ka(
    facts: PastKaFacts<'_>,
    ending: FrameEnding,
    polite: bool,
    tense: Tense,
    polarity: Polarity,
) -> bool {
    let PastKaFacts { slice, head, quote_next, sentence_final } = facts;
    let sentence = quote_next.sentence;
    let asks_wh = sentence.wh_before
        || sentence.wh_clause_before
        || sentence.wh_definite_before
        || sentence.wh_wonder_before
        || is_interrogative_pronoun_head(head);
    ending.same_shape(FrameEnding::QUESTION)
        && !polite
        && tense == Tense::Past
        && polarity == Polarity::Affirmative
        && sentence_final
        && !quote_next.is_question_punct()
        && !quote_next.punct.punct_run_has_question
        && !asks_wh
        && ends_with_past_ka(slice)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CopulaTag {
    Other,
    Terminal,
    DeWaAru,
    DeWaAruShaped,
    NiAdverbial,
}

type CopulaStep = Result<(), Option<Inflection>>;

fn copula_run_before<'t>(slice: &'t [Token], head: &'t Token, cursor: usize) -> Option<&'t Token> {
    mood_token_before(slice, cursor).or_else(|| (cursor == 0).then_some(head))
}

fn copula_finish(input: CopulaInput, state: CopulaState) -> Option<Inflection> {
    let CopulaInput { tokens, bunsetsu, quote_next, slice, head, sentence_final, .. } = input;
    let CopulaState {
        mut cursor,
        polarity,
        tense,
        polite,
        mut ending,
        rule_id,
        tag,
        bare_copula,
        ..
    } = state;
    let retried_relation = quote_next
        .site
        .relation_ending()
        .filter(|_| !input.is_predicate_path && cursor == slice.len())
        .filter(|_| matches!(tag, CopulaTag::Terminal | CopulaTag::Other));
    if ending.is_none() {
        if let Some(relation) = retried_relation {
            ending = Some(relation);
        } else {
            let (mood, consumed) = final_particle_mood(
                copula_run_before(slice, head, cursor),
                &slice[cursor..],
                MoodSite::Copula {
                    bare: bare_copula,
                    interrogative_head: is_interrogative_pronoun_head(head),
                },
            )?;
            cursor += consumed;
            ending = Some(mood);
        }
    }

    if cursor != slice.len() {
        return None;
    }

    let ending = ending?;
    let ending = match slice.len().checked_sub(2).map(|at| &slice[at]) {
        Some(copula) if cursor == slice.len() => {
            let nominalizer = slice.len().checked_sub(3).map(|at| &slice[at]);
            haeche_zo_copula(ending, nominalizer, copula)
        }
        _ => ending,
    };
    let ending = keep_plain_before_zo(ending, slice);
    let ending = if !polite
        && ending.same_shape(FrameEnding::DECLARATIVE)
        && interrogative_predicate_nominal(tokens, bunsetsu.content.end.saturating_sub(1))
    {
        FrameEnding::ASSERTIVE
    } else {
        ending
    };
    let ending = match tag {
        CopulaTag::DeWaAruShaped => ending.with_copula_body(CopulaBody::ConcessiveShaped),
        CopulaTag::DeWaAru => ending.with_copula_body(CopulaBody::Concessive),
        CopulaTag::NiAdverbial => ending.with_ni_form(),
        CopulaTag::Terminal | CopulaTag::Other => ending,
    };
    let past_ka = PastKaFacts { slice, head, quote_next, sentence_final };
    let ending = if realizes_past_ka(past_ka, ending, polite, tense, polarity) {
        FrameEnding::EXCLAMATIVE.with_final_shade(ir::FinalShade::KeepPlain)
    } else {
        ending
    };
    let role = InflectionRole::Plain;
    Some(Inflection {
        polarity,
        tense,
        polite,
        ending,
        rule_id,
        role,
        past_korean_only: false,
        past_folded_into_adnominal: false,
        completion_left_unread: false,
        negated_teiru: None,
    })
}

pub fn parse_copula_chain_core(
    tokens: &[Token],
    start: usize,
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
    preceded_by_locative: bool,
    is_predicate_path: bool,
) -> Option<Inflection> {
    let end = bunsetsu.function.end;
    let slice: &[Token] = &tokens[start..end];
    if slice.is_empty() {
        return None;
    }
    let head = &tokens[bunsetsu.content.end.saturating_sub(1)];
    let head_nominalizer = is_nominalizer_head(head)
        && !(start > 0 && tokens[start - 1].is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり"));
    let is_function_word_content = matches!(
        head.pos.as_str(),
        "形状詞-助動詞語幹" | "名詞-助動詞語幹"
    ) && !head.is_mitai_stem()
        && !(head.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様") && head.surface.as_ref() == "よう");

    let sentence_final = quote_next.is_final();

    let input = CopulaInput {
        tokens,
        start,
        bunsetsu,
        quote_next,
        preceded_by_locative,
        is_predicate_path,
        end,
        slice,
        head,
        head_nominalizer,
        is_function_word_content,
        sentence_final,
    };
    let mut state = CopulaState {
        cursor: 0,
        polarity: Polarity::Affirmative,
        tense: Tense::NonPast,
        polite: false,
        ending: None,
        rule_id: "",
        tag: CopulaTag::Other,
        bare_copula: false,
        implicit_da_tte: false,
    };
    if let Err(result) = copula_first_morpheme(input, &mut state) {
        return result;
    }
    if let Err(result) = copula_past_explanation(input, &mut state) {
        return result;
    }
    if let Err(result) = copula_special_tails(input, &mut state) {
        return result;
    }
    if let Err(result) = copula_quote_tails(input, &mut state) {
        return result;
    }
    copula_finish(input, state)
}

fn copula_tsutte_darou(slice: &[Token]) -> Option<Inflection> {
    let (tense, rest) = match slice {
        [da, rest @ ..] if da.is_copula(CopulaForm::Plain) => (Tense::NonPast, rest),
        [dat, ta, rest @ ..]
            if (dat.is_copula(CopulaForm::PlainPast)
                || dat.is_copula(CopulaForm::PolitePast))
                && ta.is_ta_aux_surface() =>
        {
            (Tense::Past, rest)
        }
        _ => return None,
    };
    let [tsuu, te, no, darou, more @ ..] = rest else {
        return None;
    };
    let more_ok = match more {
        [] => true,
        [t] => {
            t.is_surface(pos::CONJUNCTIVE_PARTICLE, "が")
                || (t.is(pos::FINAL_PARTICLE) && semantic_class::has_sym(t.lemma.sym(), SemClass::FinalNeYoNaZo))
        }
        _ => false,
    };
    if !(tsuu.is_tsuu_aux()
        && tsuu.form == CForm::CONTINUATIVE_SOKUONBIN
        && te.is_lemma(pos::AUX_VERB, "てる")
        && te.surface.as_ref() == "て"
        && no.is_surface(pos::NOMINALIZING_PARTICLE, "ん")
        && darou.is_copula_volitional()
        && more_ok)
    {
        return None;
    }
    Some(Inflection {
        polarity: Polarity::Affirmative,
        tense,
        polite: darou.surface.trim_end_matches('ー') == "でしょう",
        ending: ir::quote_reminder(false),
        rule_id: "chain.tsutte_darou_nominal",
        role: InflectionRole::Plain,
        past_korean_only: false,
        past_folded_into_adnominal: false,
        completion_left_unread: false,
        negated_teiru: None,
    })
}

pub fn copula_embedded_question_particle(
    rest: &[Token],
    quote_next: &QuoteNextContext<'_>,
) -> Option<&'static [ir::Particle]> {
    let [ka, particle @ ..] = rest else {
        return None;
    };
    if !is_ka_any(ka) {
        return None;
    }
    let found: &'static [ir::Particle] = match particle {
        [de] if de.is_surface(pos::CASE_PARTICLE, "で") => &[ir::Particle::Means],
        _ => embedded_clause_particle_tail(particle)?,
    };
    if found == [ir::Particle::Also] {
        return None;
    }
    Some(governed_foci(found, quote_next.next_is_factive_verb(), quote_next.next_verb().ni_frame))
}

fn nan_exclaim_in_clause(before: &[Token]) -> bool {
    for (index, token) in before.iter().enumerate().rev() {
        if is_punctuation(token) {
            return false;
        }
        let next_is_da_or_to = before.get(index + 1).is_some_and(|next| {
            semantic_class::has_sym(next.surface.sym(), SemClass::CopulaDaToSurface)
        });
        if token.surface.as_ref() == "なん" && next_is_da_or_to {
            return true;
        }
    }
    false
}

fn copula_no_ka_clause(
    rest: &[Token],
    quote_next: QuoteNextContext<'_>,
    head: &Token,
    clause_start: bool,
    virtual_nanka: bool,
    nan_exclaim: bool,
) -> Option<FrameEnding> {
    let [ka] = rest else {
        return None;
    };
    if !is_ka_final_lemma_without_wave_mark(ka) {
        return None;
    }
    if clause_start
        && (head.surface.as_ref() == "そう" || semantic_class::has_sym(head.surface.sym(), SemClass::HontoEmphasisAdverb)) {
        return None;
    }
    if virtual_nanka {
        return None;
    }
    let wondering = (quote_next.darou_site().wondering && !nan_exclaim)
        || is_interrogative_pronoun_head(head)
        || head.lemma.as_ref() == "どう";
    match quote_next.no_ka_next() {
        NoKaNext::End if wondering => Some(FrameEnding::WONDER),
        NoKaNext::End => Some(FrameEnding::WONDER_IS),
        NoKaNext::Continues if quote_next.is_comma() => Some(ir::EMBEDDED_QUESTION_PLAIN),
        NoKaNext::DotsEmbedded => Some(ir::EMBEDDED_QUESTION_PLAIN),
        NoKaNext::DotsPlain if wondering => Some(ir::EMBEDDED_QUESTION_PLAIN),
        NoKaNext::DotsPlain => Some(FrameEnding::WONDER_IS),
        NoKaNext::Inverted | NoKaNext::Interjection if quote_next.is_comma() && wondering => {
            Some(ir::EMBEDDED_QUESTION_PLAIN)
        }
        NoKaNext::Inverted | NoKaNext::Interjection if quote_next.is_comma() => {
            Some(FrameEnding::WONDER_IS)
        }
        _ => None,
    }
}

pub fn copula_no_ka_tail(
    rest: &[Token],
    past: bool,
    quote_next: QuoteNextContext<'_>,
    sentence_final: bool,
) -> Option<FrameEnding> {
    let (ka, tail) = rest.split_first()?;
    if !is_ka_any(ka) {
        return None;
    }
    match tail {
        [] if !sentence_final && ka.is(pos::ADVERBIAL_PARTICLE) => Some(ir::EMBEDDED_QUESTION_PLAIN),
        [to] if to.is_surface(pos::CASE_PARTICLE, "と")
            && matches!(
                quote_next.kind(),
                None | Some(BunsetsuKind::Symbol | BunsetsuKind::Predicate)
            ) =>
        {
            Some(if past { ir::WONDER_NOMINALIZED } else { ir::WONDER_GEOL })
        }
        [tte] if is_tsuu_rentai(tte) && quote_next.head_is_nominal => {
            Some(ir::quote_adnominal(QuoteMood::Question))
        }
        [tte] if tte.is_surface(pos::ADVERBIAL_PARTICLE, "って") => {
            if quote_next.head_is_nominal && !quote_next.is_comma() {
                Some(ir::quote_adnominal(QuoteMood::Question))
            } else if quote_next.quote.licenses_tte_quote()
                || sentence_final
                || quote_next.is_comma()
                || (!past && quote_next.quote.tte_clause_follows())
            {
                Some(ir::quotative(QuoteMood::Question))
            } else {
                None
            }
        }
        [light, ..] if ka.is(pos::FINAL_PARTICLE) && light.is(pos::FINAL_PARTICLE) && light.lemma.as_ref() == "な" => {
            let site = DarouQuoteSite {
                sentence_final: sentence_final || quote_next.is_closing_bracket_only(),
                ..quote_next.darou_site()
            };
            let quoted = match rest {
                [.., to, toka] if to.is_surface(pos::CASE_PARTICLE, "と") && toka.is_surface(pos::ADVERBIAL_PARTICLE, "か") => {
                    &rest[..rest.len() - 1]
                }
                _ => rest,
            };
            darou_quote_widened(quoted, site)
        }
        _ => None,
    }
}

pub fn nominal_darou_tail(
    place: DarouPlace,
    darou: &Token,
    tail: &[Token],
    polite_base: bool,
    sentence_final: bool,
    quote_next: QuoteNextContext<'_>,
    head: &Token,
) -> Option<DarouTail> {
    let host = DarouHost {
        place,
        sentence_final,
        head_asks: is_interrogative_pronoun_head(head) || head.lemma.as_ref() == "どう",
        head_keeps_confirm: semantic_class::has_sym(head.lemma.sym(), SemClass::DarouConfirmHead),
        polite_base,
    };
    darou_tail(darou, tail, &host, &TailCtx::from(&quote_next))
}

pub fn explanation_darou_tail(
    rest: &[Token],
    past: bool,
    sentence_final: bool,
    quote_next: QuoteNextContext<'_>,
    head: &Token,
) -> Option<(FrameEnding, bool)> {
    let [darou, tail @ ..] = rest else {
        return None;
    };
    nominal_darou_tail(DarouPlace::Explanation { past }, darou, tail, false, sentence_final, quote_next, head)
        .map(|found| (found.ending, found.polite))
}

fn copula_reason(mood: FrameEnding) -> FrameEnding {
    ir::cause_mood(mood).with_reason_close(ir::ReasonClose::Copula)
}

fn cause_ending(kind: CauseKind, quote_next: QuoteNextContext<'_>) -> FrameEnding {
    match kind {
        CauseKind::And => ir::CAUSE_AND,
        CauseKind::Whether => ir::CAUSE_WHETHER,
        CauseKind::WhetherAsk => ir::CAUSE_WHETHER_ASK,
        CauseKind::WhetherAlso => ir::CAUSE_WHETHER_ALSO,
        CauseKind::WhyWonder => ir::CAUSE_WHY_WONDER,
        CauseKind::Koso => ir::CAUSE_KOSO,
        CauseKind::Certain => ir::CAUSE_CERTAIN,
        CauseKind::Maliya => ir::REASON_MALIYA,
        CauseKind::ReasonTo => quote_next.quote.reason_quoted(quote_next.says_concessively()).unwrap_or(ir::REASON_TO_HAGO),
        CauseKind::Final => ir::CAUSE_FINAL,
        CauseKind::Maybe => ir::CAUSE_MAYBE,
        CauseKind::Wonder => ir::CAUSE_WONDER,
        CauseKind::Guess => ir::CAUSE_GUESS,
        CauseKind::But => ir::CAUSE_BUT,
        CauseKind::Quote => ir::CAUSE_QUOTE,
        CauseKind::BareFinal => ir::CAUSE_FINAL.with_reason_close(ir::ReasonClose::Copula),
        CauseKind::MoodAssertive => copula_reason(FrameEnding::ASSERTIVE),
        CauseKind::MoodExclamative => copula_reason(FrameEnding::EXCLAMATIVE),
        CauseKind::MoodConfirm => copula_reason(FrameEnding::CONFIRM),
        CauseKind::MoodGuessConfirm => {
            ir::cause_mood(FrameEnding::CONFIRM).with_reason_close(ir::ReasonClose::Conjecture)
        }
        CauseKind::MoodQuestion => ir::cause_mood(FrameEnding::QUESTION),
        CauseKind::MoodReminder => {
            ir::cause_mood(FrameEnding::REMINDER).with_reason_close(ir::ReasonClose::Conjecture)
        }
        CauseKind::MoodWonder => ir::cause_mood(FrameEnding::WONDER),
    }
}

fn copula_cause_cond_holds(
    cond: CopulaCauseCond,
    rest: &[Token],
    sentence_final: bool,
    quote_next: QuoteNextContext<'_>,
) -> bool {
    match cond {
        CopulaCauseCond::SentenceFinal => sentence_final,
        CopulaCauseCond::Comma => quote_next.is_comma(),
        CopulaCauseCond::Question => quote_next.is_question_punct(),
        CopulaCauseCond::Remind => !quote_next.sentence.wh_before,
        CopulaCauseCond::NoKaDotsEmbedded => quote_next.no_ka_next() == NoKaNext::DotsEmbedded,
        CopulaCauseCond::NextKimatteru => quote_next.follow.next_is_kimatteru(),
        CopulaCauseCond::HeadNominal => quote_next.head_is_nominal,
        CopulaCauseCond::LicensesTteQuote => quote_next.quote.licenses_tte_quote(),
        CopulaCauseCond::QuoteAfterBreak => quote_next.quote.quote_after_break(),
        CopulaCauseCond::VolitionalDa => {
            rest.first().is_some_and(|da| da.form.is(JaForm::Volitional))
        }
        CopulaCauseCond::AfterShiFinalOnly => {
            let more = rest.get(2..).unwrap_or_default();
            finals_or_empty(more)
        }
    }
}

fn cause_sense(
    rest: &[Token],
    sentence_final: bool,
    quote_next: QuoteNextContext<'_>,
) -> Option<CauseSense> {
    let no_class = |_: &str| false;
    let fact =
        |cond: CopulaCauseCond| copula_cause_cond_holds(cond, rest, sentence_final, quote_next);
    let input = CopulaCauseRowIn {
        window: TokensIn::of(rest),
        when: FactsIn { lemma: None, head: None, fact: &fact, class: &no_class },
    };
    let ShapeLookup::Selected(Chosen { row, .. }) =
        table_eval::select(COPULA_CAUSE_REF, &input)
    else {
        return None;
    };
    Some(row.out())
}

pub fn copula_cause_tail(
    tail: &[Token],
    sentence_final: bool,
    quote_next: QuoteNextContext<'_>,
) -> Option<(FrameEnding, bool)> {
    let [kara, rest @ ..] = tail else {
        return None;
    };
    if !kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から") {
        return None;
    }
    if let [koso, more @ ..] = rest
        && koso.is_surface(pos::BINDING_PARTICLE, "こそ")
        && more.first().is_some_and(|da| da.is_da_or_desu_aux())
    {
        let stripped: Vec<Token> = std::iter::once(kara.clone()).chain(more.iter().cloned()).collect();
        return copula_cause_tail(&stripped, sentence_final, quote_next)
            .map(|(ending, polite)| (ending.without_reason_close(), polite));
    }
    match cause_sense(rest, sentence_final, quote_next)? {
        CauseSense::Found(kind, polite) => {
            let ending = cause_ending(kind, quote_next);
            Some((ending, polite == CausePoliteness::Polite))
        }
        CauseSense::Reject => None,
    }
}

fn connective_ending(connective: Connective) -> FrameEnding {
    match connective {
        Connective::Reason => ir::relation(Rel::Reason),
        Connective::Sequence => ir::relation(Rel::Sequence),
        Connective::Background => ir::relation(Rel::Background),
        Connective::And => ir::relation(Rel::And),
        Connective::Concessive => ir::relation(Rel::Concessive),
        Connective::ConcessiveQuote => ir::CONCESSIVE_QUOTE,
        Connective::CausalQuote => ir::CAUSAL_QUOTE,
        Connective::GoMalgo => ir::GO_MALGO,
        Connective::ReasonMon => ir::REASON_MON,
    }
}

pub fn copula_tail_connective(
    tail: &[Token],
    sentence_final: bool,
    comma_follows: bool,
) -> Option<FrameEnding> {
    let fact = |cond: CopulaTailCond| match cond {
        CopulaTailCond::SentenceFinal => sentence_final,
        CopulaTailCond::Comma => comma_follows,
    };
    let no_class = |_: &str| false;
    let input = CopulaTailRowIn {
        window: TokensIn::of(tail),
        when: FactsIn { lemma: None, head: None, fact: &fact, class: &no_class },
    };
    let ShapeLookup::Selected(Chosen { row, .. }) =
        table_eval::select(COPULA_TAIL_CONNECTIVE_REF, &input)
    else {
        return None;
    };
    case_frame::log_particle(row);
    Some(connective_ending(row.out()))
}

pub fn copula_quote_ending(
    tail: &QuoteTail,
    quote_next: QuoteNextContext<'_>,
    head_is_adverb: bool,
    asks_wh: bool,
) -> Option<FrameEnding> {
    let is_sentence_final = quote_next.is_final();
    let is_hearsay_final =
        tail.is_tte && quote_next.kind() != Some(BunsetsuKind::Predicate) && is_sentence_final;
    if is_hearsay_final {
        if tail.has_ka {
            return Some(ir::quotative(QuoteMood::Question));
        }
        return Some(FrameEnding::HEARSAY);
    }
    if tail.has_ka
        && !tail.is_tte
        && let Some(idiom) = super::wonder_idiom(
            WonderedClause { interrogative: asks_wh, ..WonderedClause::default() },
            quote_next.thought_follow(),
        )
    {
        return Some(match idiom {
            super::WonderIdiom::Jul => ir::KNEW_THAT,
            _ => ir::WONDER_NA,
        });
    }
    if tail.has_ka && !tail.is_tte && quote_next.quote.wonder_follow() {
        return Some(ir::WONDER_NA);
    }
    if !quote_next.darou_site().quote_verb {
        if tail.has_ka && tail.is_tte && !head_is_adverb {
            if quote_next.next_is_nominal()
                && quote_next.next_is_formal_nominal()
                && !quote_next.is_comma()
            {
                return Some(ir::quote_adnominal(QuoteMood::Question));
            }
            if quote_next.is_comma()
                || quote_next.kind() == Some(BunsetsuKind::Predicate)
                || (quote_next.next_is_nominal() && !quote_next.is_comma())
            {
                return Some(ir::quotative(QuoteMood::Question));
            }
        }
        return None;
    }
    let qmood = if tail.has_ka {
        QuoteMood::Question
    } else {
        QuoteMood::Declarative
    };
    if qmood == QuoteMood::Declarative && !tail.is_tte && quote_next.next_is_factive_verb() {
        return Some(ir::quote_factive());
    }
    Some(ir::quotative(qmood))
}

pub fn is_aru_predicative(token: &Token) -> bool {
    token.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
}

pub fn is_nai_sokuon(token: &Token) -> bool {
    token.is_nai_adjective() && token.form == CForm::CONTINUATIVE_SOKUONBIN
}

pub fn is_deshi_renyou(token: &Token) -> bool {
    token.is_copula(CopulaForm::PolitePast)
}

pub struct NegativeConnective {
    pub consumed: usize,
    pub ending: FrameEnding,
    pub polite: bool,
}

impl NegativeConnective {
    fn new(consumed: usize, ending: FrameEnding, polite: bool) -> Self {
        Self { consumed, ending, polite }
    }

    fn plain(consumed: usize, ending: FrameEnding) -> Self {
        Self::new(consumed, ending, false)
    }
}

pub fn copula_negative_connective(
    slice: &[Token],
    is_predicate_path: bool,
    quote_next: QuoteNextContext<'_>,
    has_content: bool,
) -> Option<NegativeConnective> {
    negative_naku_tail(slice, is_predicate_path)
        .or_else(|| {
            copula_negative_connective_base(slice, is_predicate_path, quote_next, has_content)
        })
        .or_else(|| polite_negative_conditional(slice, quote_next))
}

pub const POLITE_NEGATIVE_STEM_LEN: usize = 4;

pub fn polite_negative_tail(slice: &[Token]) -> Option<&[Token]> {
    let is_stem = slice.get(1).is_some_and(is_ari_renyou)
        && slice.get(2).is_some_and(is_mase)
        && slice.get(3).is_some_and(Token::is_zu_n);
    is_stem.then(|| &slice[POLITE_NEGATIVE_STEM_LEN..])
}

fn polite_negative_conditional(
    slice: &[Token],
    quote_next: QuoteNextContext<'_>,
) -> Option<NegativeConnective> {
    let is_nara = |t: &Token| {
        t.is_da_aux() && t.form.is_plain(JaForm::Conditional)
    };
    let (site, after) = match polite_negative_tail(slice)? {
        [deshi, tara, after @ ..] if is_deshi_renyou(deshi) && tara.is_tara_aux() => {
            (CondSite::Dattara, after)
        }
        [nara, after @ ..] if is_nara(nara) => (CondSite::Nara, after),
        _ => return None,
    };
    let ending = if after.is_empty() {
        ir::relation(Rel::CondDeclarative)
    } else {
        cond_tail_kind(
            site,
            after,
            CondTailContext {
                is_final: quote_next.is_final(),
                is_comma: quote_next.is_comma(),
                quote_ok: quote_next.quote.licenses_tte_quote(),
                tte_ok: true,
                quote_after_comma: false,
                wishful_stem: false,
            },
        )?
    };
    Some(NegativeConnective::new(slice.len(), ending, true))
}

fn is_light_final_particle(token: &Token) -> bool {
    token.is_plain_final_particle(SemClass::FinalNeYoNa)
}

fn is_tone_final_particle(token: &Token) -> bool {
    token.is_plain_final_particle(SemClass::FinalNeNaYoSa)
}

fn is_desu_copula(token: &Token) -> bool {
    token.is_copula(CopulaForm::Polite)
}

fn is_da_copula(token: &Token) -> bool {
    token.is_copula(CopulaForm::Plain)
}

fn is_da_or_desu_copula(token: &Token) -> bool {
    is_da_copula(token) || is_desu_copula(token)
}

fn is_te_conjunctive(token: &Token) -> bool {
    token.is_surface(pos::CONJUNCTIVE_PARTICLE, "て")
}

fn is_ba_conjunctive(token: &Token) -> bool {
    token.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
}

fn is_naku_stem(token: &Token) -> bool {
    token.is_nai_adjective() && token.form.is_stem_continuative()
}

fn is_nakere(token: &Token) -> bool {
    token.is_nai_adjective() && token.form.is_plain(JaForm::Conditional)
}

fn is_naku_even(token: &Token) -> bool {
    token.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(token.surface.sym(), SemClass::CopulaNakuEvenSurface)
}

fn is_cha_contraction(token: &Token) -> bool {
    token.is_surface(pos::AUX_VERB, "っちゃ") || token.is_surface(pos::CONJUNCTIVE_PARTICLE, "ちゃ")
}

fn is_yoi_adjective(token: &Token) -> bool {
    (token.is(pos::ADJECTIVE) || token.is(pos::ADJECTIVE_NON_INDEPENDENT))
        && semantic_class::has_sym(token.lemma.sym(), SemClass::YoiAdjective)
        && (token.form.is(JaForm::Terminal) || token.form.is(JaForm::Adnominal))
}

fn is_yokatta(token: &Token) -> bool {
    token.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "良い")
        && token.form == CForm::CONTINUATIVE_SOKUONBIN
}

fn nakute_question(rest: &[Token]) -> Option<NegativeConnective> {
    matches!(rest, [ka] if is_ka_any(ka))
        .then(|| NegativeConnective::plain(4, ir::quotative(QuoteMood::Declarative)))
}

fn nakute_even_ok(rest: &[Token]) -> Option<NegativeConnective> {
    let [ii, tail @ ..] = rest else {
        return None;
    };
    if !is_yoi_adjective(ii) {
        return None;
    }
    let (consumed, polite) = match tail {
        [] => (4, false),
        [d] if is_desu_copula(d) => (5, true),
        [n, d] if n.is_explanatory_no() && is_da_or_desu_copula(d) => (6, is_desu_copula(d)),
        [n, d, l]
            if n.is_explanatory_no() && is_da_or_desu_copula(d) && is_light_final_particle(l) =>
        {
            (7, is_desu_copula(d))
        }
        _ => return None,
    };
    Some(NegativeConnective::new(consumed, FrameEnding::NEG_EVEN_OK, polite))
}

fn nakute_glad(rest: &[Token]) -> Option<NegativeConnective> {
    let [yo, ta, tail @ ..] = rest else {
        return None;
    };
    if !(is_yokatta(yo) && ta.is_ta_aux_surface()) {
        return None;
    }
    let (consumed, polite) = match tail {
        [] => (5, false),
        [d] if is_desu_copula(d) => (6, true),
        _ => return None,
    };
    Some(NegativeConnective::new(consumed, FrameEnding::NEG_GLAD, polite))
}

fn nakute_copula(rest: &[Token]) -> Option<NegativeConnective> {
    let [copula, tail @ ..] = rest else {
        return None;
    };
    let (ending, polite) = if is_desu_copula(copula) {
        (FrameEnding::NEG_AND_POLITE, true)
    } else if is_da_copula(copula) {
        (ir::AND_REPLACE, false)
    } else {
        return None;
    };
    match tail {
        [] => Some(NegativeConnective::new(4, ending, polite)),
        [light] if is_light_final_particle(light) => {
            Some(NegativeConnective::new(5, ending, polite))
        }
        _ => None,
    }
}

fn negative_naku_tail(slice: &[Token], is_predicate_path: bool) -> Option<NegativeConnective> {
    if is_predicate_path {
        return None;
    }
    let nai = slice.get(1)?;
    if !(nai.is_nai_adjective() && nai.form.is_plain(JaForm::Continuative)) {
        return None;
    }
    let [te, rest @ ..] = slice.get(2..)? else {
        return None;
    };
    if !is_te_conjunctive(te) {
        return None;
    }
    nakute_question(rest)
        .or_else(|| nakute_even_ok(rest))
        .or_else(|| nakute_glad(rest))
        .or_else(|| nakute_copula(rest))
}

struct NegativeSite<'a> {
    slice: &'a [Token],
    is_predicate_path: bool,
    quote_next: QuoteNextContext<'a>,
    has_content: bool,
}

impl NegativeSite<'_> {
    fn and_ending(&self) -> FrameEnding {
        if self.is_predicate_path {
            ir::relation(Rel::And)
        } else {
            ir::AND_REPLACE
        }
    }

    fn light_after(&self, consumed: usize) -> usize {
        let light_closes = self.slice.get(consumed).is_some_and(is_light_final_particle)
            && self.slice.len() == consumed + 1;
        usize::from(light_closes)
    }

    fn condition(&self, consumed: usize) -> NegativeConnective {
        let with_light = consumed + self.light_after(consumed);
        NegativeConnective::plain(with_light, ir::relation(Rel::Condition))
    }
}

fn guess_either_after_nai(slice: &[Token], nai: &Token) -> Option<NegativeConnective> {
    (nai.is_nai_adjective()
        && nai.form.is(JaForm::Volitional)
        && slice.len() == 3
        && predicate_chain::is_to_particle(&slice[2]))
    .then(|| NegativeConnective::plain(3, ir::GUESS_EITHER))
}

fn naku_bare_end(site: &NegativeSite, rest: &[Token]) -> Option<NegativeConnective> {
    if !rest.is_empty() {
        return None;
    }
    let quote_next = site.quote_next;
    let ending = if quote_next.next_is_naru() && !quote_next.next_naru_negated() {
        FrameEnding::ADVERBIAL
    } else {
        site.and_ending()
    };
    Some(NegativeConnective::plain(2, ending))
}

fn naku_te_tail(site: &NegativeSite, rest: &[Token]) -> Option<NegativeConnective> {
    let [te, tail @ ..] = rest else {
        return None;
    };
    if !is_te_conjunctive(te) {
        return None;
    }
    match tail {
        [] => Some(NegativeConnective::plain(3, site.and_ending())),
        [tone] if site.has_content && site.slice.len() == 4 && is_tone_final_particle(tone) => {
            Some(NegativeConnective::plain(4, site.and_ending()))
        }
        [mo] if mo.is_mo_particle() => Some(NegativeConnective::plain(4, ir::relation(Rel::Even))),
        _ => None,
    }
}

fn naku_even_tail(rest: &[Token]) -> Option<NegativeConnective> {
    let consumed = match rest {
        [even] if is_naku_even(even) => 3,
        [to, mo] if predicate_chain::is_to_particle(to) && mo.is_mo_particle() => 4,
        _ => return None,
    };
    Some(NegativeConnective::plain(consumed, ir::relation(Rel::Even)))
}

fn naku_condition_tail(site: &NegativeSite, rest: &[Token]) -> Option<NegativeConnective> {
    if site.quote_next.next_is_naru() {
        return None;
    }
    match rest {
        [cha, ..] if is_cha_contraction(cha) => Some(site.condition(3)),
        [te, wa, ..] if is_te_conjunctive(te) && wa.is_lemma(pos::BINDING_PARTICLE, "は") => {
            Some(site.condition(4))
        }
        _ => None,
    }
}

fn naku_continuation(site: &NegativeSite) -> Option<NegativeConnective> {
    let rest = site.slice.get(2..)?;
    naku_bare_end(site, rest)
        .or_else(|| naku_te_tail(site, rest))
        .or_else(|| naku_even_tail(rest))
        .or_else(|| naku_condition_tail(site, rest))
}

fn nakere_ba_condition(site: &NegativeSite) -> Option<NegativeConnective> {
    if site.quote_next.next_is_naru() {
        return None;
    }
    Some(site.condition(3))
}

fn nai_sokuon_tara_condition(slice: &[Token], nai: &Token) -> Option<NegativeConnective> {
    (is_nai_sokuon(nai) && slice.get(2).is_some_and(Token::is_tara_aux))
        .then(|| NegativeConnective::plain(3, ir::relation(Rel::Condition)))
}

fn nai_conditional_declarative(slice: &[Token], nai: &Token) -> Option<NegativeConnective> {
    (nai.is_nai_adjective()
        && nai.form.is(JaForm::Terminal)
        && slice.len() == 3
        && slice[2].is_da_aux()
        && slice[2].form.is_plain(JaForm::Conditional))
    .then(|| NegativeConnective::plain(3, ir::relation(Rel::CondDeclarative)))
}

fn nai_final_condition(site: &NegativeSite, nai: &Token) -> Option<NegativeConnective> {
    if !nai.is_nai_adjective() {
        return None;
    }
    let slice = site.slice;
    if nai.form.is(JaForm::Terminal)
        && slice.len() == 3
        && predicate_chain::is_to_particle(&slice[2])
        && !site.quote_next.quote.licenses_tte_quote()
    {
        return Some(NegativeConnective::plain(3, ir::relation(Rel::Condition)));
    }
    (nai.form.fuses_ba() && slice.len() == 2)
        .then(|| NegativeConnective::plain(2, ir::relation(Rel::Condition)))
}

fn negative_by_nai_form(site: &NegativeSite, nai: &Token) -> Option<NegativeConnective> {
    if is_naku_stem(nai) {
        return naku_continuation(site);
    }
    if is_nakere(nai) && site.slice.get(2).is_some_and(is_ba_conjunctive) {
        return nakere_ba_condition(site);
    }
    nai_sokuon_tara_condition(site.slice, nai)
        .or_else(|| nai_conditional_declarative(site.slice, nai))
        .or_else(|| nai_final_condition(site, nai))
}

fn copula_negative_connective_base(
    slice: &[Token],
    is_predicate_path: bool,
    quote_next: QuoteNextContext<'_>,
    has_content: bool,
) -> Option<NegativeConnective> {
    let site = NegativeSite { slice, is_predicate_path, quote_next, has_content };
    let nai = slice.get(1)?;
    guess_either_after_nai(slice, nai).or_else(|| negative_by_nai_form(&site, nai))
}

pub fn de_wa_aru_shape(rest: &[Token]) -> Option<(usize, bool, Tense)> {
    let input = DeWaAruRowIn { window: TokensIn::of(rest) };
    let ShapeLookup::Selected(Chosen { row, consumed }) =
        table_eval::select(DE_WA_ARU_REF, &input)
    else {
        return None;
    };
    let (politeness, tense) = row.out();
    case_frame::log_particle(row);
    Some((consumed, politeness == Politeness::Polite, Tense::from(tense)))
}

fn de_wa_iru_follows(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    tokens
        .get(bunsetsu.function.end)
        .is_some_and(|next| next.is_lemma(pos::VERB_NON_INDEPENDENT, "居る"))
}

fn dearu_wish_shape(slice: &[Token]) -> Option<(usize, bool, bool)> {
    let tai = slice.get(2)?;
    if !tai.is_lemma(pos::AUX_VERB, "たい") {
        return None;
    }
    let (past, base) = match tai.form {
        form if form.is_dictionary_form() => (false, 3),
        CForm::CONTINUATIVE_SOKUONBIN if slice.get(3).is_some_and(Token::is_ta_aux_surface) => (true, 4),
        _ => return None,
    };
    match slice.get(base..)? {
        [] => Some((base, past, false)),
        [to] if predicate_chain::is_to_particle(to) => Some((base + 1, past, false)),
        [no] if no.is(pos::PARTICLE) && no.surface.as_ref() == "の" => Some((base + 1, past, false)),
        [desu] if desu.is_desu_aux() => Some((base + 1, past, true)),
        [n, desu]
            if n.is(pos::NOMINALIZING_PARTICLE)
                && semantic_class::has_sym(n.surface.sym(), SemClass::TailNominalizer)
                && desu.is_desu_aux() =>
        {
            Some((base + 2, past, true))
        }
        [n, da, rest @ ..]
            if n.is(pos::NOMINALIZING_PARTICLE)
                && semantic_class::has_sym(n.surface.sym(), SemClass::TailNominalizer)
                && da.is_copula(CopulaForm::Plain)
                && rest.len() <= 1
                && rest.iter().all(|t| t.is(pos::FINAL_PARTICLE)) =>
        {
            Some((base + 2 + rest.len(), past, false))
        }
        _ => None,
    }
}

pub fn is_ari_renyou(token: &Token) -> bool {
    (token.is_lemma(pos::VERB_NON_INDEPENDENT, "有る") && token.surface.as_ref() == "あり")
        || (token.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る") && token.surface.as_ref() == "ござい")
}

pub fn is_mase(token: &Token) -> bool {
    token.is_masu_irrealis()
}

fn interrogative_predicate_nominal(tokens: &[Token], head_index: usize) -> bool {
    let continues_phrase = |token: &&Token| {
        token.is(pos::NOUN)
            || token.is(pos::PRONOUN)
            || token.is(pos::ADNOMINAL)
            || token.is(pos::PREFIX)
            || token.is_surface(pos::CASE_PARTICLE, "の")
    };
    tokens[..=head_index].iter().rev().take_while(continues_phrase).any(is_interrogative_word)
}

pub fn is_interrogative_pronoun_head(head: &Token) -> bool {
    head.is(pos::PRONOUN)
        && (semantic_class::has_exact_lemma(head, SemClass::CopulaWhoLemma)
            || head.lemma.as_ref().starts_with('何'))
}

fn is_dano_no(token: &Token) -> bool {
    token.surface.as_ref() == "の"
        && (token.is(pos::CASE_PARTICLE) || token.is(pos::FINAL_PARTICLE))
        && token.lemma.as_ref() == "の"
}

fn is_dano_member_no(copula: &Token, no: &Token) -> bool {
    if copula.is_da_aux() && copula.surface.as_ref() == "だ" && copula.form.is(JaForm::Adnominal) {
        no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
    } else {
        copula.is_copula(CopulaForm::Plain) && copula.form.is(JaForm::Terminal) && is_dano_no(no)
    }
}

fn dano_enumerated(tokens: &[Token], no_index: usize) -> bool {
    let is_pair = |at: usize| {
        at > 1
            && tokens.get(at).is_some_and(|no| is_dano_member_no(&tokens[at - 1], no))
            && !tokens[at - 2].is(pos::PARTICLE)
            && !tokens[at - 2].is(pos::SUPPLEMENTARY_SYMBOL)
            && !tokens[at - 2].is(pos::SYMBOL)
    };
    let pairs = (1..tokens.len()).filter(|&at| is_pair(at)).count();
    let nandano = tokens
        .get(no_index + 1)
        .is_some_and(|what| what.is_lemma(pos::PRONOUN, "何") && is_pair(no_index + 3));
    pairs >= 2 || nandano
}
