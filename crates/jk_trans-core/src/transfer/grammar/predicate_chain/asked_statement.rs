use crate::Token;
use crate::ja_form::JaForm;
use crate::kana::is_small_kana_run;
use crate::token::pos;
use crate::transfer::context::is_dialogue_elongation;
use crate::transfer::grammar::{interrogative_cue, is_indefinite_interrogative, is_sentence_stop};
use crate::transfer::inflection::Inflection;
use crate::transfer::ir::{self, FinalMood, FinalShade, Frame, FrameEnding, Rel};

use super::ka_closing::NodeSpan;
use super::pattern::match_prohibition;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AskedStatement {
    Background,
    Explanation,
    Offer,
}

fn only_draws_out(token: &Token) -> bool {
    is_dialogue_elongation(token) || is_small_kana_run(&token.surface)
}

fn states_as_fact(predicate: &Token) -> bool {
    predicate.form.is(JaForm::Terminal) || predicate.form.is(JaForm::Adnominal)
}

fn asks_with_interrogative(tokens: &[Token], end: usize) -> bool {
    tokens[..end]
        .iter()
        .enumerate()
        .rev()
        .take_while(|(_, token)| !is_sentence_stop(token))
        .any(|(index, _)| {
            interrogative_cue(tokens, index) && !is_indefinite_interrogative(tokens, index)
        })
}

fn explains(tokens: &[Token], last: usize) -> bool {
    let copula = &tokens[last];
    let head = if copula.is_da_aux() || copula.has_desu_lemma() {
        if copula.is_copula_past() {
            return false;
        }
        last.checked_sub(1)
    } else {
        Some(last)
    };
    head.map(|index| &tokens[index]).is_some_and(|token| {
        token.is(pos::NOMINALIZING_PARTICLE) || token.is_surface(pos::FINAL_PARTICLE, "の")
    })
}

fn offers_to_give(tokens: &[Token], last: usize) -> bool {
    let verb = if tokens[last].is_masu() { last.checked_sub(1) } else { Some(last) };
    verb.map(|index| &tokens[index]).is_some_and(Token::is_give_benefactive_aux)
}

fn before_copula(tokens: &[Token], last: usize) -> Option<&Token> {
    let copula = &tokens[last];
    let head = if copula.is_da_aux() || copula.has_desu_lemma() { last.checked_sub(1)? } else { last };
    tokens.get(head)
}

fn agrees_with_sou(tokens: &[Token], last: usize) -> bool {
    before_copula(tokens, last).is_some_and(|token| token.is_lemma(pos::ADVERB, "そう"))
}

fn forbids_or_permits(tokens: &[Token], yo: usize) -> bool {
    let judges = before_copula(tokens, yo - 1)
        .is_some_and(|token| matches!(token.lemma.sense_free(), "駄目" | "良い"));
    judges
        || (0..yo).any(|start| {
            match_prohibition(&tokens[start..yo]).is_some_and(|span| start + span.len == yo)
        })
}

fn asked_statement(tokens: &[Token], (start, end): NodeSpan) -> Option<AskedStatement> {
    let node = tokens.get(start..end)?;
    let yo = start + node.iter().rposition(|token| !only_draws_out(token))?;
    let mark = tokens[end..].iter().find(|token| !only_draws_out(token))?;
    if !tokens[yo].is_lemma(pos::FINAL_PARTICLE, "よ") || !mark.is_question_mark() {
        return None;
    }
    let last = yo.checked_sub(1)?;
    let word = &tokens[last];
    let is_no_statement = (word.is_predicate_word() && !states_as_fact(word))
        || word.is_surface(pos::PARTICLE, "か")
        || word.is_lemma(pos::FINAL_PARTICLE, "なさい")
        || agrees_with_sou(tokens, last)
        || forbids_or_permits(tokens, yo)
        || asks_with_interrogative(tokens, yo);
    if is_no_statement {
        return None;
    }
    Some(if explains(tokens, last) {
        AskedStatement::Explanation
    } else if offers_to_give(tokens, last) {
        AskedStatement::Offer
    } else {
        AskedStatement::Background
    })
}

fn asked_ending(ending: FrameEnding, asked: AskedStatement) -> Option<FrameEnding> {
    if ir::quote_nda_spoken(ending).is_some() {
        return None;
    }
    let (Frame::Final(FinalMood::Assertive | FinalMood::Declarative), lead) =
        ending.frames.split_last()?
    else {
        return None;
    };
    let tail: &[Frame] = match (ending.typed.final_shade, asked) {
        (None | Some(FinalShade::GivePromise), AskedStatement::Offer) => {
            return Some(ending.with_final_shade(FinalShade::GivePromiseAsking));
        }
        (Some(_), _) => return None,
        (None, AskedStatement::Background) => &[Frame::Relation(Rel::Background)],
        (None, AskedStatement::Explanation) => ir::REASON_MON.frames,
    };
    let linked = ir::frames_ending(&[lead, tail].concat());
    Some(FrameEnding { trail: true, ..linked }.keep_marks(ending))
}

pub fn with_asked_statement(inflection: Inflection, tokens: &[Token], span: NodeSpan) -> Inflection {
    let ending = asked_statement(tokens, span)
        .and_then(|asked| asked_ending(inflection.ending, asked));
    match ending {
        Some(ending) => Inflection { ending, ..inflection },
        None => inflection,
    }
}
