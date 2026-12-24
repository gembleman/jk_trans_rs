use crate::semantic_class::{self, SemClass};
use super::*;
use jk_trans_text::hangul;

const SAY_WONDER: &str = "고 할까";
const CONTRACTED_WONDERS: [(char, &str); 2] = [('라', "랄까"), ('다', "달까")];

pub(super) fn says_wondering(tokens: &[Token]) -> bool {
    tokens.windows(3).enumerate().any(|(at, run)| {
        run[0].is(pos::PARTICLE)
            && run[1].is_say_verb()
            && run[2].is_surface(pos::PARTICLE, "か")
            && !tokens.get(at + run.len()).is_some_and(|next| next.is_question_mark() || is_know_verb(next))
    })
}

fn is_know_verb(token: &Token) -> bool {
    token.is(pos::VERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::UnderstandKnowVerb)
}

pub(super) fn contract_say_wonder(text: &str, sink: &mut EditSink) -> Option<String> {
    let mut result = String::new();
    let mut copied = 0;
    for (at, _) in text.match_indices(SAY_WONDER) {
        let end = at + SAY_WONDER.len();
        let light = text[..at].chars().next_back();
        let Some((quoted, contracted)) = CONTRACTED_WONDERS.into_iter().find(|&(quoted, _)| Some(quoted) == light)
        else {
            continue;
        };
        if text[end..].starts_with(hangul::is_hangul_syllable) {
            continue;
        }
        let start = at - quoted.len_utf8();
        result.push_str(&text[copied..start]);
        result.push_str(contracted);
        sink.report(Producer::SayWonder, start, end - start, contracted);
        copied = end;
    }
    (copied > 0).then(|| result + &text[copied..])
}
