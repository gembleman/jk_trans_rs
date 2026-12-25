use std::cell::OnceCell;
use crate::ja_form::JaForm;
use crate::semantic_class::{self, SemClass};
use crate::token::CopulaForm;
use crate::transfer::context::punct::{
    EXCLAMATION_MARKS, SENTENCE_END_MARKS, STRICT_TERMINAL_PUNCT, is_closing_quote_surface,
    is_comma_surface,
};
use super::*;
use grammar::predicate_chain::ka_closing::{
    NodeSpan, ka_closing_of, node_asks_listener_to_give, node_asks_volitional_act,
};

const LINE_SEPARATOR: char = '|';

fn is_sentence_terminal_text(text: &str) -> bool {
    text.chars()
        .any(|character| STRICT_TERMINAL_PUNCT.contains(character) || character == LINE_SEPARATOR)
}

fn plan_sentence_question_mark_flags(nodes: &[PlanNode]) -> Vec<bool> {
    let mut flags = vec![false; nodes.len()];
    let mut sentence_start = 0;
    let mut index = 0;
    while index < nodes.len() {
        let is_terminal_punct = |kind: &PlanNodeKind| {
            matches!(kind, PlanNodeKind::Punctuation { text, .. } if is_sentence_terminal_text(text))
        };
        if !is_terminal_punct(nodes[index].kind()) {
            index += 1;
            continue;
        }
        let mut is_question = false;
        while index < nodes.len() && is_terminal_punct(nodes[index].kind()) {
            if let PlanNodeKind::Punctuation { text, .. } = nodes[index].kind()
                && text.chars().any(|character| matches!(character, '?'))
            {
                is_question = true;
            }
            index += 1;
        }
        for flag in &mut flags[sentence_start..index] {
            *flag = is_question;
        }
        sentence_start = index;
    }
    flags
}

fn segment_index_of(segments: &[Bunsetsu], token: usize) -> Option<usize> {
    let index = segments.partition_point(|segment| segment.span.end <= token);
    segments.get(index).filter(|segment| segment.span.start <= token).map(|_| index)
}

fn before_cue_at(
    facts: &line_facts::LineFacts<'_>,
    token: usize,
    cue: impl FnOnce(&grammar::BeforeCues<'_>) -> bool,
) -> bool {
    let Some(segment) = segment_index_of(&facts.segments, token) else {
        return false;
    };
    let env = facts.flags.env(facts.tokens, facts.origins, &facts.segments);
    cue(&grammar::BeforeCues::new(LazyFacts::anchored(env, segment, segment)))
}

fn third_person_subject_at(facts: &line_facts::LineFacts<'_>, token: usize) -> bool {
    before_cue_at(facts, token, |cues| cues.third_person_subject())
}

fn second_person_argument_at(facts: &line_facts::LineFacts<'_>, token: usize) -> bool {
    before_cue_at(facts, token, |cues| cues.second_person_argument())
}

fn in_ka_choice_pair_at(facts: &line_facts::LineFacts<'_>, token: usize) -> bool {
    segment_index_of(&facts.segments, token).is_some_and(|segment| {
        ka_choice_role(&facts.flags, facts.tokens, facts.origins, &facts.segments, segment).is_some()
    })
}

fn interjected_da_sentence(tokens: &[Token], end: usize) -> bool {
    let Some(noun) = end.checked_sub(2).and_then(|index| tokens.get(index)) else {
        return false;
    };
    let is_lead = |token: &Token| {
        token.is(pos::SUPPLEMENTARY_SYMBOL)
            || semantic_class::has_sym(token.surface.sym(), SemClass::InterjectedDaLead)
    };
    let opens_sentence = |token: &Token| {
        token.surface.chars().any(|character| SENTENCE_END_MARKS.contains(&character))
    };
    semantic_class::has_sym(noun.surface.sym(), SemClass::InterjectedDaNoun)
        && tokens[..end - 2].iter().rev().take_while(|token| !opens_sentence(token)).all(is_lead)
}

fn exclaimed_bare_verb_noda(tokens: &[Token], end: usize) -> bool {
    let Some([before, verb, nominalizer, _da]) =
        end.checked_sub(4).and_then(|from| tokens.get(from..end))
    else {
        return false;
    };
    let exclaimed = tokens.get(end).is_some_and(|token| {
        token.surface.chars().any(|character| EXCLAMATION_MARKS.contains(&character))
    });
    exclaimed
        && nominalizer.surface.as_ref() == "の"
        && verb.is(pos::VERB)
        && (verb.form.is(JaForm::Adnominal) || verb.form.is(JaForm::Terminal))
        && !before.is_te_de()
}

pub(super) fn da_follows_casual_word(tokens: &[Token], end: usize) -> bool {
    let Some([word, da]) = end.checked_sub(2).and_then(|from| tokens.get(from..end)) else {
        return false;
    };
    da.is_da_aux() && semantic_class::has_sym(word.surface.sym(), SemClass::CasualDaWord)
}

fn geot_head_before_copula(tokens: &[Token], nominalizer: usize) -> bool {
    matches!(
        nominalizer.checked_sub(2).and_then(|from| tokens.get(from..nominalizer)),
        Some([head, copula])
            if copula.is_da_aux()
                && semantic_class::has_sym(head.surface.sym(), SemClass::GeotHeadNoun)
    )
}

fn node_closes_sentence_with_bare_da(
    tokens: &[Token],
    (start, end): NodeSpan,
    unadorned_from_cut: impl FnOnce(usize) -> bool,
) -> bool {
    end > start
        && end.checked_sub(1).and_then(|index| tokens.get(index)).is_some_and(|token| {
            token.is_copula(CopulaForm::Plain) && token.kana.as_ref() == "ダ"
        })
        && !interjected_da_sentence(tokens, end)
        && !exclaimed_bare_verb_noda(tokens, end)
        && unadorned_from_cut(end)
        && !grammar::has_interrogative_before(tokens, end)
        && !end
            .checked_sub(2)
            .and_then(|index| tokens.get(index))
            .is_some_and(|token| token.surface.as_ref() == "ん")
        && !da_follows_casual_word(tokens, end)
}

fn ends_with_plain_da_pair(tokens: &[Token], end: usize) -> bool {
    end.checked_sub(2).is_some_and(|nominalizer| {
        tokens.get(nominalizer..end).is_some() && !geot_head_before_copula(tokens, nominalizer)
    })
}

fn quote_closes_before_sentence_end(tokens: &[Token], end: usize) -> bool {
    let rest = tokens.get(end..).unwrap_or_default();
    let closers =
        rest.iter().take_while(|token| is_closing_quote_surface(token.surface.as_ref())).count();
    closers > 0
        && rest
            .get(closers)
            .is_some_and(|token| !is_sentence_terminal_text(token.surface.as_ref()))
}

fn clause_closed_within_sentence(tokens: &[Token], end: usize) -> bool {
    tokens.get(end).is_some_and(|next| is_comma_surface(next.surface.as_ref()))
        || quote_closes_before_sentence_end(tokens, end)
}

fn sentence_seal_of(
    facts: &line_facts::LineFacts<'_>,
    span: NodeSpan,
    question_mark: bool,
    suffix_facts: &OnceCell<SentenceSuffixFacts>,
) -> SentenceSeal {
    let tokens = facts.tokens;
    let ka_closing = ka_closing_of(
        tokens,
        span,
        || third_person_subject_at(facts, span.1 - 1),
        || second_person_argument_at(facts, span.1 - 1),
        || in_ka_choice_pair_at(facts, span.1 - 1),
    )
    .filter(|_| !node_asks_listener_to_give(tokens, span));
    let unadorned_from_cut = |cut: usize| {
        suffix_facts
            .get_or_init(|| SentenceSuffixFacts::new(tokens, facts.origins))
            .unadorned_from_cut
            .get(cut)
            .copied()
            .unwrap_or(false)
    };
    let closes_with_bare_da = node_closes_sentence_with_bare_da(tokens, span, unadorned_from_cut);
    SentenceSeal {
        ka_closing,
        volitional_ask: ka_closing.is_some() && node_asks_volitional_act(tokens, span),
        question_mark,
        closes_with_bare_da,
        plain_da_tail: closes_with_bare_da
            && !question_mark
            && ends_with_plain_da_pair(tokens, span.1),
        clause_closed_within_sentence: clause_closed_within_sentence(tokens, span.1),
        ends_line: span.1 == tokens.len(),
    }
}

pub(super) fn seal_sentence_end(nodes: &mut [PlanNode], facts: &line_facts::LineFacts<'_>) {
    let question_marks = plan_sentence_question_mark_flags(nodes);
    let suffix_facts = OnceCell::new();
    for (node, question_mark) in nodes.iter_mut().zip(question_marks) {
        node.sentence_seal = match &node.origin {
            PlanOrigin::Tokens(origin) => {
                let span = (origin.start, origin.end);
                sentence_seal_of(facts, span, question_mark, &suffix_facts)
            }
            PlanOrigin::Residual(_) => SentenceSeal { question_mark, ..SentenceSeal::default() },
        };
    }
}
