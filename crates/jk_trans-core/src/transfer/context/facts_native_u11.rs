use super::facts::{ContextSegNative, ContextTokGuard, FactData};
use super::*;
use crate::semantic_class::{self, SemClass};

const ACHIEVEMENT_REACH: usize = 10;
const MEIWAKU_SKIP_LIMIT: usize = 2;

pub fn person_like_noun(noun: &Token) -> bool {
    noun.is(pos::ADVERBIAL_CAPABLE)
        || semantic_class::has_any(
            noun.surface.as_ref(),
            &[SemClass::Person, SemClass::KotoPersonSuffix, SemClass::FormalHonorific],
        )
}

pub fn cue_first_person(noun: &Token) -> bool {
    semantic_class::has_sym(noun.surface.sym(), SemClass::FirstPersonSelfSurface)
}

pub fn is_person_head(noun: &Token) -> bool {
    noun.is(pos::PRONOUN)
        || noun.is(pos::SUFFIX)
        || semantic_class::has_sym(noun.lemma.sym(), SemClass::Person)
}

pub fn subject_first_person(noun: &Token) -> bool {
    noun.is(pos::PRONOUN) && noun.is_first_person_or_self_surface()
}

fn is_agent_or_dative(noun: &Token) -> bool {
    grammar::nominal_chain::is_dative_personal(noun) || is_agent_noun(std::slice::from_ref(noun))
}

pub(super) fn token_guard(guard: ContextTokGuard, token: &Token) -> bool {
    match guard {
        ContextTokGuard::ClauseBoundary => is_clause_boundary(token),
        ContextTokGuard::SentenceEnd => token.is_sentence_end_mark(),
        ContextTokGuard::DativePersonal => grammar::nominal_chain::is_dative_personal(token),
        ContextTokGuard::PersonNoun => is_agent_or_dative(token),
        ContextTokGuard::DirectedObjectNoun => semantic_class::has_sym(token.surface.sym(), SemClass::DirectedObjectNoun),
        ContextTokGuard::RareruConditionMarker => semantic_class::has_sym(token.surface.sym(), SemClass::RareruConditionMarker),
        ContextTokGuard::RareruMeansDemonstrative => semantic_class::has_sym(token.surface.sym(), SemClass::RareruMeansDemonstrative),
        ContextTokGuard::RareruColloquialQuote => semantic_class::has_sym(token.surface.sym(), SemClass::RareruColloquialQuote),
        ContextTokGuard::HonoredTitle => semantic_class::is_honored_title(token),
        ContextTokGuard::FirstPersonSubject => subject_first_person(token),
        ContextTokGuard::PersonHead => is_person_head(token),
        ContextTokGuard::InvitationCue => semantic_class::has_sym(token.surface.sym(), SemClass::InvitationCue),
        _ => unreachable!("not a u11 guard"),
    }
}

fn is_case(token: &Token, surface: &str) -> bool {
    token.is_surface(pos::CASE_PARTICLE, surface)
}

fn is_object_marker(token: &Token) -> bool {
    is_case(token, "を")
}

fn clause_floor(start: usize) -> usize {
    start.saturating_sub(CLAUSE_LOOKBACK_TOKENS)
}

fn clause_from(tokens: &[Token], start: usize) -> usize {
    let floor = clause_floor(start);
    (floor..start).rev().find(|&at| is_clause_boundary(&tokens[at])).map_or(floor, |at| at + 1)
}

fn sentence_from(tokens: &[Token], start: usize) -> usize {
    let floor = clause_floor(start);
    (floor..start).rev().find(|&at| tokens[at].is_sentence_end_mark()).map_or(floor, |at| at + 1)
}

fn latest_pair(tokens: &[Token], from: usize, start: usize, hit: impl Fn(&Token, &Token) -> bool) -> Option<usize> {
    let last = start.checked_sub(2)?;
    (from..=last).rev().find(|&at| hit(&tokens[at], &tokens[at + 1]))
}

fn object_after(tokens: &[Token], after: usize, start: usize) -> bool {
    tokens[after + 1..start].iter().any(is_object_marker)
}

fn thing_pair(noun: &Token, particle: &Token) -> bool {
    (is_case(particle, "が")
        || particle.is_surface(pos::BINDING_PARTICLE, "も")
        || particle.is_lemma(pos::BINDING_PARTICLE, "は"))
        && noun.is(pos::NOUN)
        && !grammar::nominal_chain::is_dative_personal(noun)
}

fn thing_inanimate_pair(noun: &Token, particle: &Token) -> bool {
    thing_pair(noun, particle) && !person_like_noun(noun)
}

fn person_pair(noun: &Token, particle: &Token) -> bool {
    is_case(particle, "に") && is_agent_or_dative(noun) && !cue_first_person(noun)
}

fn person_ni_pair(tokens: &[Token], at: usize) -> bool {
    let noun = &tokens[at];
    person_pair(noun, &tokens[at + 1])
        && !(noun.is(pos::SUFFIX) && at.checked_sub(1).is_some_and(|earlier| cue_first_person(&tokens[earlier])))
}

fn belittle_pair(noun: &Token, particle: &Token) -> bool {
    is_case(particle, "に")
        && semantic_class::has_text(&noun.surface, SemClass::BelittleAgentNoun)
}

fn belittle_triple_at(tokens: &[Token], at: usize) -> bool {
    tokens[at].surface.as_ref() == "奴" && tokens[at + 1].surface.as_ref() == "ら" && is_case(&tokens[at + 2], "に")
}

fn belittle_agent(tokens: &[Token], start: usize) -> bool {
    let from = clause_from(tokens, start);
    let pair = latest_pair(tokens, from, start, belittle_pair);
    let triple = start
        .checked_sub(3)
        .and_then(|last| (from..=last).rev().find(|&at| belittle_triple_at(tokens, at)));
    pair.is_some_and(|at| !object_after(tokens, at, start))
        || triple.is_some_and(|at| !object_after(tokens, at + 1, start))
}

fn thing_marked_sentence(tokens: &[Token], start: usize) -> bool {
    let from = sentence_from(tokens, start);
    latest_pair(tokens, from, start, thing_inanimate_pair).is_some_and(|at| !object_after(tokens, at, start))
}

fn agent_then_object(tokens: &[Token], start: usize) -> bool {
    let from = clause_from(tokens, start);
    let Some(object) = (from + 2..start).rev().find(|&at| is_object_marker(&tokens[at])) else {
        return false;
    };
    (from..=object - 2).any(|at| person_ni_pair(tokens, at))
        || person_pair(&tokens[from], &tokens[from + 1])
}

fn is_achievement(token: &Token) -> bool {
    semantic_class::has_text(&token.surface, SemClass::AchievementAdverb)
}

fn is_split_nantoka(tokens: &[Token], at: usize) -> bool {
    semantic_class::has_sym(tokens[at].surface.sym(), SemClass::NanNaniSurface)
        && tokens[at + 1].surface.as_ref() == "と"
        && tokens[at + 2].surface.as_ref() == "か"
}

fn opens_new_achievement_scope(token: &Token) -> bool {
    let soft = token.surface.chars().all(|c| matches!(c, '、' | ',' | '…' | '　'));
    let finite = (token.is(pos::VERB) || token.is(pos::AUX_VERB)) && token.form.function.ends_clause();
    finite || (!soft && token.is(pos::SUPPLEMENTARY_SYMBOL))
}

fn achievement(tokens: &[Token], start: usize) -> bool {
    let from = clause_from(tokens, start);
    let reach = start.saturating_sub(ACHIEVEMENT_REACH);
    let scope_from = (reach..start)
        .rev()
        .find(|&at| opens_new_achievement_scope(&tokens[at]))
        .map_or(reach, |at| at + 1);
    let split = start.checked_sub(3).is_some_and(|last| (reach..=last).any(|at| is_split_nantoka(tokens, at)));
    tokens[from..start].iter().any(is_achievement)
        || split
        || tokens[scope_from..start].iter().any(is_achievement)
}

fn after_ba(tokens: &[Token], start: usize) -> bool {
    let from = clause_from(tokens, start);
    from > 0 && tokens[from - 1].is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
}

fn view_object(tokens: &[Token], start: usize) -> bool {
    let viewed = match start.checked_sub(1).map(|before| &tokens[before]) {
        Some(comma) if comma.is(pos::COMMA) => start.checked_sub(2).map(|before| &tokens[before]),
        other => other,
    };
    viewed.is_some_and(|noun| {
        noun.is(pos::NOUN) && semantic_class::has_text(&noun.surface, SemClass::ViewedSceneNoun)
    })
}

fn meiwaku_before(tokens: &[Token], start: usize) -> bool {
    let mut end = start;
    while end > 0
        && start - end < MEIWAKU_SKIP_LIMIT
        && (tokens[end - 1].is(pos::COMMA) || is_case(&tokens[end - 1], "を"))
    {
        end -= 1;
    }
    end > 0 && tokens[end - 1].surface.as_ref() == "迷惑"
}

fn is_subject_marker(function: &[Token]) -> bool {
    matches!(function, [marker] if is_case(marker, "が") || marker.is_lemma(pos::BINDING_PARTICLE, "は"))
}

fn shares_subject_with_head(function: &[Token]) -> bool {
    function.last().is_some_and(|last| last.is_te_de() || is_case(last, "と"))
}

fn first_person_subject_of(env: &FactData, at: usize) -> bool {
    env.kakari
        .dependents(at)
        .find_map(|dependent| {
            let segment = &env.segments[dependent];
            let function = segment.function(env.tokens);
            match segment.kind {
                BunsetsuKind::Nominal if is_subject_marker(function) => {
                    Some(segment.content(env.tokens).last().is_some_and(subject_first_person))
                }
                BunsetsuKind::Predicate if shares_subject_with_head(function) => {
                    first_person_subject_of(env, dependent).then_some(true)
                }
                _ => None,
            }
        })
        .unwrap_or(false)
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    let (tokens, start) = (env.tokens, env.segments[at].span.start);
    match native {
        ContextSegNative::BelittleAgentWalk => belittle_agent(tokens, start),
        ContextSegNative::ThingMarkedSentenceWalk => thing_marked_sentence(tokens, start),
        ContextSegNative::AgentThenObjectWalk => agent_then_object(tokens, start),
        ContextSegNative::AchievementWalk => achievement(tokens, start),
        ContextSegNative::AfterBaWalk => after_ba(tokens, start),
        ContextSegNative::ViewObjectWalk => view_object(tokens, start),
        ContextSegNative::MeiwakuBeforeWalk => meiwaku_before(tokens, start),
        ContextSegNative::FirstPersonSubjectWalk => first_person_subject_of(env, at),
        _ => unreachable!("not a u11 native"),
    }
}
