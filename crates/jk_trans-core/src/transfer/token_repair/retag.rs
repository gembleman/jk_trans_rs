use crate::token::{CType, pos};
use crate::ja_form::{CForm, JaForm};
use super::*;
use crate::transfer::bunsetsu::word_merge::known_continuative_noun_verb;
use crate::transfer::context::punct::ends_stage_direction;
use crate::semantic_class::{self, SemClass};
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::rewrite_table::row::{INPUT_TOKEN_KEYS, OUTPUT_TOKEN_KEYS, record_token};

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
            || t.surface.as_ref() == "どうにも"
            || (semantic_class::has_exact_lemma(t, SemClass::ZuNuLemma)
                && i >= 1
                && after[i - 1].is_masu())
            || (t.surface.as_ref() == "もの"
                && after.get(i + 1).is_some_and(|next| next.surface.as_ref() == "か"))
    })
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

fn leads_into_verb(previous: &Token) -> bool {
    let takes_verb = previous.is(pos::CASE_PARTICLE)
        && matches!(previous.surface.as_ref(), "を" | "で" | "へ" | "と");
    let adverbial = previous.is(pos::ADVERB)
        || (previous.is_da_aux() && previous.form == CForm::CONTINUATIVE_NI);
    takes_verb || adverbial || previous.is_te_de()
}

pub fn stage_direction_renyou_retag(
    tokens: &[NormalizedToken],
    index: usize,
    dictionary: &Dictionary,
) -> Option<LexicalRetag> {
    let token = &tokens[index].token;
    let previous = &tokens[index.checked_sub(1)?].token;
    let fits = token.is(pos::NOUN_COMMON)
        && leads_into_verb(previous)
        && ends_stage_direction(
            tokens[..index].iter().map(|item| &item.token),
            tokens[index + 1..].iter().map(|item| &item.token),
        );
    if !fits {
        return None;
    }
    let token = known_continuative_noun_verb(dictionary, token)?;
    Some(LexicalRetag { token, receiver: None })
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
    let is_conditional_end = is_conditional_end_token;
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
        if previous.is_some_and(is_conditional_end) {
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
        && previous.is_some_and(is_conditional_end)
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
