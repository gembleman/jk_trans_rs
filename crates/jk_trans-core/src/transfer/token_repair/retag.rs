use std::borrow::Cow;

use crate::token::{CType, ctype, pos};
use crate::ja_form::{CForm, JaForm};
use super::*;
use crate::transfer::bunsetsu::word_merge::known_continuative_noun_verb;
use crate::transfer::context::punct::{
    STAGE_DIRECTION_END_MARKS, ends_stage_direction, is_within_stage_direction,
};
use crate::semantic_class::{self, SemClass};
use crate::verb_transitivity::{Transitivity, is_intransitive_verb, transitivity_of_verb};
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::rewrite_table::row::{INPUT_TOKEN_KEYS, OUTPUT_TOKEN_KEYS, record_token};

const LABEL_NOUNS: [&str; 10] =
    ["扱い", "無し", "楽しみ", "終わり", "始まり", "休み", "抜き", "待ち", "持ち", "決まり"];
const LABEL_SUFFIXES: [&str; 10] =
    ["扱い", "込み", "抜き", "持ち", "待ち", "付き", "入り", "済み", "向け", "向き"];
const PROGRESSIVE_SHAPE: &str = "progressive_te";
const PAST_ADNOMINAL_SHAPE: &str = "past_adnominal_ta";

struct TokoroYangboProduction<'a> {
    index: usize,
    receiver: Option<usize>,
    shape: &'static str,
    input: &'a Token,
    output: &'a Token,
}

impl TokoroYangboProduction<'_> {
    fn trace(&self) {
        pattern_trace::record(|record| {
            record
                .phase(Phase::Repair)
                .event("token")
                .interval("g", self.index, self.index + 1)
                .text("shape", self.shape);
            match self.receiver {
                Some(receiver) => record.interval("receiver", receiver, receiver + 1),
                None => record.unavailable("receiver"),
            };
            record_token(record, self.input, &INPUT_TOKEN_KEYS);
            record_token(record, self.output, &OUTPUT_TOKEN_KEYS);
            record
                .text("vacated", if self.output.is_vacant() { "yes" } else { "no" })
                .text("mark", self.output.mark.retag.map_or("-", <&str>::from))
                .result(Outcome::Selected);
        });
    }
}

pub fn set_word(token: &mut Token, surface: &str, pos: &'static str) {
    token.surface = surface.into();
    token.lemma = surface.into();
    token.pos = crate::token::Pos::of(pos);
    token.conjugation_type = CType::EMPTY;
    token.form = CForm::EMPTY;
}

pub fn tokoro_yangbo_context(tokens: &[NormalizedToken], tokoro: usize) -> bool {
    let is_stop = |t: &Token| {
        t.is(pos::PERIOD) || t.is_question_or_exclaim_mark()
    };
    let before = tokens[..tokoro]
        .iter()
        .rev()
        .take(30)
        .map(|view| &view.token)
        .take_while(|t| !is_stop(t))
        .any(|t| semantic_class::has_sym(t.surface.sym(), SemClass::RepairTokoroBeforeSurface));
    if before {
        return true;
    }
    let after: Vec<&Token> = tokens
        .iter()
        .skip(tokoro + 2)
        .take(40)
        .map(|view| &view.token)
        .take_while(|t| !is_stop(t))
        .collect();
    after.iter().enumerate().any(|(i, t)| {
        let attributive_ai =
            semantic_class::has_untagged(&t.lemma, SemClass::NonexistenceAdjective)
            && t.form.is(JaForm::Adnominal)
            && after.get(i + 1).is_some_and(|next| next.is(pos::NOUN));
        (!attributive_ai && semantic_class::has_exact_lemma(t, SemClass::RepairAdverseLemma))
            || (semantic_class::has_exact_lemma(t, SemClass::RepairVerdictLemma)
                && is_passed_as_verdict(t, after.get(i + 1).copied())
                && !after[..i].iter().any(|before| before.is(pos::BRACKET_OPEN)))
            || t.surface.as_ref() == "どうにも"
            || (semantic_class::has_exact_lemma(t, SemClass::ZuNuLemma)
                && i >= 1
                && after[i - 1].is_masu())
            || (t.surface.as_ref() == "もの"
                && after.get(i + 1).is_some_and(|next| next.surface.as_ref() == "か"))
    })
}

fn is_passed_as_verdict(word: &Token, next: Option<&Token>) -> bool {
    let happens = next.is_some_and(|next| {
        next.is_surface(pos::CASE_PARTICLE, "が")
            || next.is_surface(pos::CASE_PARTICLE, "を")
            || next.is_quote_particle()
            || next.lemma.as_ref() == "為る"
    });
    let describes_noun =
        word.form.is(JaForm::Adnominal) && next.is_some_and(|next| next.is(pos::NOUN));
    !happens && !describes_noun
}

pub fn tokoro_shimau_follows(tokens: &[NormalizedToken], tokoro: usize) -> bool {
    tokens
        .iter()
        .skip(tokoro + 2)
        .take(40)
        .map(|view| &view.token)
        .take_while(|t| {
            !(t.is(pos::PERIOD) || t.is_question_or_exclaim_mark())
        })
        .any(|t| {
            (t.is(pos::VERB) && t.lemma.as_ref() == "仕舞う")
                || (t.is(pos::AUX_VERB)
                    && semantic_class::has_exact_lemma(t, SemClass::ChauJauLemma))
        })
}

const COMMAND_PRESS_MARKS: &str = "!ー〜~っッ";
const VERB_COMPOUND_TAILS: [&str; 2] = ["返し", "捲り"];

fn leads_into_verb(previous: &Token, noun: &Token) -> bool {
    let takes_verb = previous.is(pos::CASE_PARTICLE)
        && matches!(previous.surface.as_ref(), "を" | "で" | "へ" | "と" | "に");
    let adverbial = previous.is(pos::ADVERB)
        || (previous.is_da_aux() && previous.form == CForm::CONTINUATIVE_NI);
    let accompanying = previous.is_surface(pos::PARTICLE, "ながら");
    let chained = (previous.is(pos::VERB) || previous.is(pos::ADJECTIVE))
        && previous.form.is(JaForm::Continuative)
        && !VERB_COMPOUND_TAILS.contains(&noun.lemma.as_ref());
    takes_verb || adverbial || accompanying || chained || previous.is_te_de()
}

fn is_clause_break(next: Option<&Token>) -> bool {
    next.is_none_or(|next| next.is(pos::SUPPLEMENTARY_SYMBOL))
}

fn heads_to_goal(previous: &Token, next: Option<&Token>, verb: &Token) -> bool {
    previous.is(pos::CASE_PARTICLE)
        && matches!(previous.surface.as_ref(), "へ" | "に")
        && semantic_class::has_sym(verb.lemma.sym(), SemClass::NiGoalMotionVerb)
        && is_clause_break(next)
}

fn leads_bare_command(tokens: &[NormalizedToken], noun_at: usize, next: Option<&Token>) -> bool {
    let noun = &tokens[noun_at].token;
    if semantic_class::has_sym(noun.lemma.sym(), SemClass::RenyouRemarkNoun) {
        return false;
    }
    let before = noun_at.checked_sub(1).map(|i| &tokens[i].token);
    if noun.is(pos::SUFFIX_NOMINAL) {
        return before.is_some_and(|before| before.is(pos::NOUN_COMMON_SURU_CAPABLE));
    }
    let shouted = next.is_some_and(|next| matches!(next.surface.as_ref(), "!" | "！"));
    match before {
        Some(before) if !before.is(pos::SUPPLEMENTARY_SYMBOL) => {
            before.is(pos::ADVERB)
                || (before.is(pos::ADJECTIVE) && before.form.is(JaForm::Continuative))
                || (before.is_da_aux() && before.form == CForm::CONTINUATIVE_NI)
                || before.is_te_de()
                || before.is_surface(pos::CASE_PARTICLE, "を")
        }
        _ => shouted,
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum FriendlyCommand {
    WithYo,
    Bare,
}

fn friendly_command(tokens: &[NormalizedToken], noun_at: usize) -> Option<FriendlyCommand> {
    let na = &tokens.get(noun_at + 1)?.token;
    if na.surface.as_ref() != "な" || !(na.is_da_aux() || na.is(pos::FINAL_PARTICLE)) {
        return None;
    }
    let next = tokens.get(noun_at + 2).map(|item| &item.token);
    if next.is_some_and(|next| next.is_surface(pos::FINAL_PARTICLE, "よ")) {
        return Some(FriendlyCommand::WithYo);
    }
    let bare = is_clause_break(next) && leads_bare_command(tokens, noun_at, next);
    bare.then_some(FriendlyCommand::Bare)
}

fn renyou_command_noun(token: &Token, dictionary: &Dictionary) -> Option<Token> {
    if !(token.is(pos::NOUN_COMMON) || token.is(pos::SUFFIX_NOMINAL)) {
        return None;
    }
    let mut noun = token.clone();
    noun.pos = pos!("名詞-普通名詞-一般");
    known_continuative_noun_verb(dictionary, &noun)
}

fn command_na_particle(
    tokens: &[NormalizedToken],
    index: usize,
    dictionary: &Dictionary,
) -> Option<Token> {
    let token = &tokens[index].token;
    let noun_at = index.checked_sub(1)?;
    let command = friendly_command(tokens, noun_at)?;
    let previous = &tokens[noun_at].token;
    let after_noun = renyou_command_noun(previous, dictionary).is_some();
    let fits = match command {
        FriendlyCommand::WithYo => {
            token.is_da_aux()
                && (after_noun
                    || (previous.is(pos::VERB) && previous.form.is(JaForm::Continuative)))
        }
        FriendlyCommand::Bare => after_noun,
    };
    if !fits {
        return None;
    }
    let mut particle = token.clone();
    particle.pos = pos!("助詞-終助詞");
    particle.lemma = match command {
        FriendlyCommand::WithYo => "な".into(),
        FriendlyCommand::Bare => "なさい".into(),
    };
    particle.conjugation_type = CType::EMPTY;
    particle.form = CForm::EMPTY;
    Some(particle)
}

fn friendly_command_verb(
    tokens: &[NormalizedToken],
    index: usize,
    dictionary: &Dictionary,
) -> Option<Token> {
    let command = friendly_command(tokens, index)?;
    let mut verb = renyou_command_noun(&tokens[index].token, dictionary)?;
    if command == FriendlyCommand::Bare {
        verb.form = CForm::IMPERATIVE_GENERAL;
    }
    Some(verb)
}

fn goal_motion_verb(
    tokens: &[NormalizedToken],
    index: usize,
    dictionary: &Dictionary,
) -> Option<Token> {
    let previous = &tokens[index.checked_sub(1)?].token;
    let token = &tokens[index].token;
    if !token.is(pos::NOUN_COMMON) {
        return None;
    }
    let verb = known_continuative_noun_verb(dictionary, token)?;
    let next = tokens.get(index + 1).map(|item| &item.token);
    heads_to_goal(previous, next, &verb).then_some(verb)
}

fn is_bare_object_of(previous: &Token, noun: &Token, dictionary: &Dictionary) -> bool {
    let compound = format!("{}{}", previous.surface, noun.surface);
    previous.is(pos::NOUN_COMMON)
        && !previous.is(pos::NOUN_COMMON_SURU_CAPABLE)
        && !previous.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && dictionary.lookup(&compound, &noun.pos).is_none()
}

fn as_common_noun(token: &Token) -> Option<Cow<'_, Token>> {
    if token.is(pos::NOUN_COMMON) {
        return (!LABEL_NOUNS.contains(&token.lemma.as_ref())).then_some(Cow::Borrowed(token));
    }
    let suffixed_verb = token.is(pos::SUFFIX_NOMINAL_GENERAL)
        && !LABEL_SUFFIXES.contains(&token.lemma.as_ref());
    suffixed_verb.then(|| {
        let mut noun = token.clone();
        noun.pos = pos!("名詞-普通名詞-一般");
        Cow::Owned(noun)
    })
}

fn is_at_stage_direction_end(tokens: &[NormalizedToken], index: usize) -> bool {
    ends_stage_direction(
        tokens[..index].iter().map(|item| &item.token),
        tokens[index + 1..].iter().map(|item| &item.token),
        STAGE_DIRECTION_END_MARKS,
    )
}

fn stage_direction_renyou(
    tokens: &[NormalizedToken],
    index: usize,
    dictionary: &Dictionary,
) -> Option<Token> {
    let previous = &tokens[index.checked_sub(1)?].token;
    let noun = as_common_noun(&tokens[index].token)?;
    let fits = (leads_into_verb(previous, &noun) || is_bare_object_of(previous, &noun, dictionary))
        && is_at_stage_direction_end(tokens, index);
    if !fits {
        return None;
    }
    known_continuative_noun_verb(dictionary, &noun)
}

fn is_before_next_action(tokens: &[NormalizedToken], index: usize) -> bool {
    tokens.get(index + 1).is_some_and(|next| {
        next.token.is(pos::COMMA) || next.token.is(pos::VERB_GENERAL)
    })
}

fn chained_action_renyou(
    tokens: &[NormalizedToken],
    index: usize,
    dictionary: &Dictionary,
) -> Option<Token> {
    let previous = &tokens[index.checked_sub(1)?].token;
    let noun = as_common_noun(&tokens[index].token)?;
    let fits = is_before_next_action(tokens, index)
        && is_bare_object_of(previous, &noun, dictionary)
        && is_within_stage_direction(tokens[..index].iter().map(|item| &item.token));
    if !fits {
        return None;
    }
    known_continuative_noun_verb(dictionary, &noun)
        .filter(|verb| transitivity_of_verb(verb.lemma.as_ref()) == Some(Transitivity::Transitive))
}

fn is_pressed_command(next: Option<&NormalizedToken>) -> bool {
    next.is_some_and(|next| {
        next.token.is(pos::SUPPLEMENTARY_SYMBOL)
            && next.token.surface.chars().all(|mark| COMMAND_PRESS_MARKS.contains(mark))
    })
}

fn narrated_object_verb(
    tokens: &[NormalizedToken],
    index: usize,
    dictionary: &Dictionary,
) -> Option<Token> {
    let token = &tokens[index].token;
    let godan_command = token.is(pos::VERB)
        && token.form.is(JaForm::Imperative)
        && token.conjugation_type.is(ctype::GODAN);
    if !godan_command {
        return None;
    }
    let previous = &tokens[index.checked_sub(1)?].token;
    let mut stem = token.clone();
    stem.pos = pos!("名詞-普通名詞-一般");
    let marked_object = previous.is_surface(pos::CASE_PARTICLE, "を");
    let self_moving = !is_pressed_command(tokens.get(index + 1))
        && is_intransitive_verb(token.lemma.as_ref())
        && !semantic_class::has(token.lemma.as_ref(), SemClass::PathMotionVerb);
    let narrated = || {
        transitivity_of_verb(token.lemma.as_ref()) != Some(Transitivity::Transitive)
            && (marked_object || is_bare_object_of(previous, &stem, dictionary))
            && is_at_stage_direction_end(tokens, index)
    };
    if !(marked_object && self_moving || narrated()) {
        return None;
    }
    known_continuative_noun_verb(dictionary, &stem)
}

pub fn read_narrated_verbs(
    tokens: &[NormalizedToken],
    dictionary: &Dictionary,
) -> Option<Vec<NormalizedToken>> {
    let mut read: Option<Vec<NormalizedToken>> = None;
    for index in 0..tokens.len() {
        let reread = command_na_particle(tokens, index, dictionary)
            .or_else(|| friendly_command_verb(tokens, index, dictionary))
            .or_else(|| stage_direction_renyou(tokens, index, dictionary))
            .or_else(|| goal_motion_verb(tokens, index, dictionary))
            .or_else(|| narrated_object_verb(tokens, index, dictionary))
            .or_else(|| chained_action_renyou(tokens, index, dictionary));
        if let Some(token) = reread {
            read.get_or_insert_with(|| tokens.to_vec())[index].token = token;
        }
    }
    read
}

pub fn formal_noun_retag(tokens: &[NormalizedToken], index: usize) -> Option<LexicalRetag> {
    let token = &tokens[index].token;
    let at = |i: usize| tokens.get(i).map(|view| &view.token);
    let progressive_yangbo_at = |te: usize| {
        at(te + 3).is_some_and(|t| t.is(pos::NOUN) && t.surface.as_ref() == "ところ")
            && at(te).is_some_and(|t| t.is_te_de())
            && at(te + 1).is_some_and(|t| {
                t.is_lemma(pos::VERB, "居る") && t.form.is(JaForm::Continuative)
            })
            && at(te + 2).is_some_and(|t| {
                t.is_ta_aux()
                    && t.form.is_plain(JaForm::Adnominal)
                    && t.surface.as_ref() == "た"
            })
            && at(te + 4).is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "で"))
            && (tokoro_yangbo_context(tokens, te + 3) || tokoro_shimau_follows(tokens, te + 3))
    };
    for back in 0..3usize {
        if let Some(te) = index.checked_sub(back)
            && progressive_yangbo_at(te)
        {
            let mut clone = token.clone();
            if back == 0 {
                clone.pos = pos!("助詞-接続助詞");
                clone.lemma = "て".into();
                clone.conjugation_type = CType::EMPTY;
                clone.form = CForm::EMPTY;
                clone.mark.retag = Some(RetagMark::TokoroYangbo);
            } else {
                clone.vacate();
                if back == 2 {
                    clone.mark.retag = Some(RetagMark::TokoroYangbo);
                }
            }
            let receiver = (back > 0).then_some(te);
            TokoroYangboProduction {
                index,
                receiver,
                shape: PROGRESSIVE_SHAPE,
                input: token,
                output: &clone,
            }
            .trace();
            return Some(LexicalRetag { token: clone, receiver });
        }
    }
    if token.is_ta_aux()
        && token.form.is_plain(JaForm::Adnominal)
        && index >= 1
        && at(index + 1).is_some_and(|t| t.is(pos::NOUN) && t.surface.as_ref() == "ところ")
        && semantic_class::has_sym(token.surface.sym(), SemClass::TaDaSurface)
        && let Some(previous) = at(index - 1)
        && !(index >= 2 && at(index - 2).is_some_and(|t| t.surface.as_ref() == "どう"))
        && previous.form.is(JaForm::Continuative)
        && (previous.is(pos::VERB)
            || (previous.is(pos::AUX_VERB)
                && previous.has_voice_lemma()))
        && at(index + 2).is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "で"))
        && tokoro_yangbo_context(tokens, index + 1)
    {
        let mut clone = token.clone();
        clone.pos = pos!("助詞-接続助詞");
        clone.lemma = "て".into();
        clone.surface = if token.surface.as_ref() == "だ" { "で".into() } else { "て".into() };
        clone.conjugation_type = CType::EMPTY;
        clone.form = CForm::EMPTY;
        clone.mark.retag = Some(RetagMark::TokoroYangbo);
        TokoroYangboProduction {
            index,
            receiver: None,
            shape: PAST_ADNOMINAL_SHAPE,
            input: token,
            output: &clone,
        }
        .trace();
        return Some(LexicalRetag { token: clone, receiver: None });
    }
    None
}

pub fn nante_koto_nai_retag(tokens: &[NormalizedToken], index: usize) -> Option<LexicalRetag> {
    let token = &tokens[index].token;
    let previous = index.checked_sub(1).map(|i| &tokens[i].token);
    let after = |offset: usize| tokens.get(index + offset).map(|view| &view.token);
    let host_takes_nante = || {
        let start = index.saturating_sub(2);
        let local: Vec<Token> =
            tokens[start..index].iter().map(|view| view.token.clone()).collect();
        previous.is_some_and(is_conditional_end_token) || is_small_measure(&local)
    };
    let koto_nai_follows = |offset: usize| {
        if !after(offset).is_some_and(is_koto_noun) {
            return false;
        }
        let window: Vec<Token> =
            tokens[index..].iter().take(offset + 12).map(|view| view.token.clone()).collect();
        nante_koto_nai(&window, offset).is_some()
    };
    let host_ok = |back: usize| {
        let nante = index - back;
        let start = nante.saturating_sub(8);
        let local: Vec<Token> =
            tokens[start..=nante].iter().map(|view| view.token.clone()).collect();
        nante_host_ok(&local, nante - start)
    };
    if token.is(pos::PRONOUN)
        && token.surface.as_ref() == "なん"
        && after(1).is_some_and(|n| n.is_tsuu_aux() && n.surface.as_ref() == "て")
        && koto_nai_follows(2)
        && host_ok(0)
    {
        let mut clone = token.clone();
        clone.lemma = "なんて".into();
        if host_takes_nante() {
            clone.vacate();
        } else {
            clone.pos = pos!("助詞-副助詞");
            clone.surface = "なんて".into();
        }
        return Some(LexicalRetag { token: clone, receiver: None });
    }
    if token.is_tsuu_aux()
        && token.surface.as_ref() == "て"
        && previous.is_some_and(|p| p.is(pos::PRONOUN) && p.surface.as_ref() == "なん")
        && koto_nai_follows(1)
        && host_ok(1)
    {
        let mut clone = token.clone();
        clone.vacate();
        clone.lemma = "なんて".into();
        return Some(LexicalRetag { token: clone, receiver: Some(index - 1) });
    }
    if token.is_nante_particle()
        && host_takes_nante()
        && koto_nai_follows(1)
        && host_ok(0)
    {
        let mut clone = token.clone();
        clone.vacate();
        return Some(LexicalRetag { token: clone, receiver: None });
    }
    None
}

const CONCUR_ADVERB_LEMMA: &str = "然り_그렇고";

pub const RETAG_COMPOSITE_LEMMAS: &[&str] = &[CONCUR_ADVERB_LEMMA];

pub fn repeated_noun_concur_retag(tokens: &[NormalizedToken], index: usize) -> Option<LexicalRetag> {
    let at = |position: usize| tokens.get(position).map(|view| &view.token);
    let is_connective = |position: usize, surface: &str| {
        at(position).is_some_and(|t| {
            t.is(pos::AUX_VERB) && t.surface.as_ref() == surface && t.has_da_or_desu_lemma()
        })
    };
    let repeated_pair_ends = |noun: usize| {
        noun >= 2
            && at(noun).zip(at(noun - 2)).is_some_and(|(second, first)| {
                second.is(pos::NOUN)
                    && first.is(pos::NOUN)
                    && second.surface.as_ref() == first.surface.as_ref()
            })
            && at(noun - 1).is_some_and(|t| t.is_surface(pos::BINDING_PARTICLE, "も"))
    };
    let conditional_pair_ends = |noun: usize| is_connective(noun + 1, "なら") && repeated_pair_ends(noun);
    let connective_pair_ends = |noun: usize| {
        noun >= 5
            && is_connective(noun + 1, "で")
            && conditional_pair_ends(noun - 5)
            && repeated_pair_ends(noun)
    };
    let token = at(index)?;
    if token.is(pos::NOUN) && (conditional_pair_ends(index) || connective_pair_ends(index)) {
        let mut clone = token.clone();
        clone.vacate();
        return Some(LexicalRetag { token: clone, receiver: None });
    }
    let concurs = index >= 1
        && ((is_connective(index, "なら") && conditional_pair_ends(index - 1))
            || (is_connective(index, "で") && connective_pair_ends(index - 1)));
    if concurs {
        let mut clone = token.clone();
        clone.pos = pos!("副詞");
        clone.lemma = CONCUR_ADVERB_LEMMA.into();
        clone.conjugation_type = CType::EMPTY;
        clone.form = CForm::EMPTY;
        return Some(LexicalRetag { token: clone, receiver: None });
    }
    None
}
