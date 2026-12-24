use crate::ja_form::JaForm;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::token::Token;
use crate::transfer::context::punct::{ELLIPSIS_MARKS, SENTENCE_END_MARKS_NO_ELLIPSIS};
use crate::transfer::context::punct::{is_closing_quote_surface, is_opening_quote_surface};
use crate::transfer::grammar::nominal_chain::is_first_person_token;
use crate::transfer::rewrite_table::CommonList;

pub fn validate() -> Result<(), String> {
    let plain = CommonList::HumblePlainForms.words().len();
    let humble = CommonList::HumbleForms.words().len();
    if plain == humble {
        Ok(())
    } else {
        Err(format!(
            "data/rules/common: HUMBLE_PLAIN_FORMS ({plain}) and HUMBLE_FORMS ({humble}) have different word counts"
        ))
    }
}

fn is_opening_bracket(token: &Token) -> bool {
    is_opening_quote_surface(token.surface.as_ref())
}

fn is_closing_bracket(token: &Token) -> bool {
    is_closing_quote_surface(token.surface.as_ref())
}

fn is_sentence_end(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL)
        && token.surface.chars().any(|c| SENTENCE_END_MARKS_NO_ELLIPSIS.contains(&c))
}

fn is_clipped_deshou(token: &Token) -> bool {
    token.is(pos::AUX_VERB) && token.has_desu_lemma() && token.surface.as_ref() == "でしょ"
}

fn is_ellipsis(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL_GENERAL)
        && token.surface.chars().any(|c| ELLIPSIS_MARKS.contains(&c))
}

fn is_quote_ba(tokens: &[Token], index: usize) -> bool {
    tokens[index].is_lemma(pos::CONJUNCTIVE_PARTICLE, "ば")
        && index.checked_sub(1).is_some_and(|prev| tokens[prev].is_quote_particle())
}

fn is_clause_tail(tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    token.is(pos::FINAL_PARTICLE)
        || token.is(pos::COMMA)
        || is_ellipsis(token)
        || is_quote_ba(tokens, index)
}

fn quote_clause_continues(tokens: &[Token], quote: usize) -> bool {
    for index in quote + 1..tokens.len() {
        if is_sentence_end(&tokens[index]) || is_closing_bracket(&tokens[index]) {
            return false;
        }
        if !is_clause_tail(tokens, index) {
            return true;
        }
    }
    false
}

fn is_subordinated(tokens: &[Token], follower: usize) -> bool {
    tokens.get(follower).is_some_and(|token| {
        token.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様")
            || (token.is_quote_particle() && quote_clause_continues(tokens, follower))
    })
}

fn top_level_positions(tokens: &[Token], index: usize) -> Vec<usize> {
    let mut top = Vec::new();
    let mut depth = 0usize;
    for (at, token) in tokens[..index].iter().enumerate().rev() {
        if is_closing_bracket(token) {
            depth += 1;
        } else if is_opening_bracket(token) {
            if depth == 0 {
                break;
            }
            depth -= 1;
        } else if depth == 0 && is_sentence_end(token) {
            break;
        } else if depth == 0 {
            top.push(at);
        }
    }
    top.reverse();
    depth = 0;
    for (at, token) in tokens.iter().enumerate().skip(index) {
        if is_opening_bracket(token) {
            depth += 1;
        } else if is_closing_bracket(token) {
            if depth == 0 {
                break;
            }
            depth -= 1;
        } else if depth == 0 && is_sentence_end(token) {
            break;
        } else if depth == 0 {
            top.push(at);
        }
    }
    top
}

fn ends_in_terminal(tokens: &[Token], top: &[usize]) -> bool {
    top.iter()
        .rev()
        .find(|&&at| !is_clause_tail(tokens, at))
        .is_some_and(|&at| {
            let form = &tokens[at].form;
            form.is(JaForm::Terminal) || form.is(JaForm::Imperative)
        })
}

fn is_polite_signal(tokens: &[Token], at: usize, terminal: bool) -> bool {
    let token = &tokens[at];
    let polite_aux = token.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(token, SemClass::DesuMasuLemma)
        && !is_clipped_deshou(token);
    let honorific_kudasaru = (token.is(pos::VERB) || token.is(pos::VERB_NON_INDEPENDENT))
        && token.lemma.as_ref() == "下さる"
        && (token.form.is(JaForm::Imperative) || !terminal);
    (polite_aux || honorific_kudasaru) && !is_subordinated(tokens, at + 1)
}

pub fn sentence_is_polite(tokens: &[Token], index: usize) -> bool {
    let top = top_level_positions(tokens, index);
    let terminal = ends_in_terminal(tokens, &top);
    top.iter().any(|&at| is_polite_signal(tokens, at, terminal))
}

pub fn is_humbled_by_me(tokens: &[Token], pronoun: usize) -> bool {
    is_first_person_token(&tokens[pronoun])
        && tokens.get(pronoun + 1).is_some_and(Token::has_pejorative_person_lemma)
}

fn is_humble_first_person(tokens: &[Token], index: usize) -> bool {
    is_humbled_by_me(tokens, index)
        || (is_first_person_token(&tokens[index]) && sentence_is_polite(tokens, index))
}

pub fn mark_humble_pronouns(tokens: &mut [Token]) {
    let humble: Vec<bool> =
        (0..tokens.len()).map(|index| is_humble_first_person(tokens, index)).collect();
    for (token, humble) in tokens.iter_mut().zip(humble) {
        token.mark.humble_pronoun = humble;
    }
}

pub fn humble_korean(token: &Token, plain: &str) -> Option<&'static str> {
    if !token.mark.humble_pronoun {
        return None;
    }
    let index = CommonList::HumblePlainForms.words().iter().position(|&from| from == plain)?;
    CommonList::HumbleForms.words().get(index).copied()
}
