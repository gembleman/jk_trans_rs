use super::*;

#[derive(Clone, Copy)]
struct NegationHead {
    index: usize,
    polite: bool,
    polite_body: bool,
}

const CLOSE_SITE: MoodSite = MoodSite::Copula { bare: false, interrogative_head: false };

fn negation_head(tail: &[Token], head_len: usize) -> Option<NegationHead> {
    match tail.get(head_len..)? {
        [ari, mase, negative, ..]
            if ari.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
                && ari.form.is_stem_continuative()
                && mase.is_masu()
                && mase.form.is(JaForm::Irrealis)
                && negative.is_lemma(pos::AUX_VERB, "ず")
                && semantic_class::has_sym(negative.surface.sym(), SemClass::NuNAuxSurface) =>
        {
            Some(NegationHead { index: head_len + 3, polite: true, polite_body: true })
        }
        [nai, ..]
            if (nai.is_nai())
                && semantic_class::has_sym(nai.surface.sym(), SemClass::NonexistenceAdjective) =>
        {
            Some(NegationHead { index: head_len + 1, polite: false, polite_body: false })
        }
        _ => None,
    }
}

pub fn bakari_not_that_tail(
    tail: &[Token],
    input: &ChainInput<'_>,
) -> Option<BakariNegativeTail> {
    let head_len = bakari_ja_or_dewa_len(tail);
    if head_len == 0 {
        return None;
    }
    let head = negation_head(tail, head_len)?;
    if input
        .after_token
        .is_some_and(|next| next.is(pos::FINAL_PARTICLE) || next.is(pos::NOMINALIZING_PARTICLE) || next.is(pos::AUX_VERB))
    {
        return None;
    }
    let rest = &tail[head.index..];
    if let Some((closing, tail_polite)) = bakari_negative_link(rest, input) {
        return Some(BakariNegativeTail {
            consumed: tail.len(), polite: head.polite || tail_polite, closing,
            rhetorical_no: false, legacy_question: None,
        });
    }
    let rhetorical_no = matches!(rest, [no] if no.is_lemma(pos::FINAL_PARTICLE, "の"))
        && input.closes_or_terminal_punct();
    let no_head = rest.first().is_some_and(is_not_that_no);
    let direct_question = rest.first().is_some_and(is_ka_any);
    let closing_head = match rest {
        [desu, more @ ..] if super::super::ending::is_explanation_desu(desu) => more,
        _ => rest,
    };
    let structured = no_head
        || closing_head.first().is_some_and(|t| t.is(pos::FINAL_PARTICLE) && !is_ka_any(t))
        || head.polite_body && !rest.is_empty() && !direct_question;
    if !structured && !rhetorical_no {
        return legacy_not_that_tail(tail.len(), rest, head);
    }
    let closing_rest = if no_head { &rest[1..] } else { rest };
    let closing_lead = mood_token_before(tail, tail.len() - closing_rest.len());
    let (closing, tail_polite) = if rhetorical_no {
        (FrameEnding::REMINDER, false)
    } else if no_head {
        no_head_closing(closing_lead, closing_rest)?
    } else {
        plain_structured_closing(closing_lead, closing_rest)?
    };
    if !rhetorical_no && !is_not_that_closing(closing) {
        return None;
    }
    Some(BakariNegativeTail {
        consumed: tail.len(),
        polite: head.polite | tail_polite,
        closing,
        rhetorical_no,
        legacy_question: None,
    })
}

fn legacy_not_that_tail(consumed: usize, rest: &[Token], head: NegationHead) -> Option<BakariNegativeTail> {
    let mut polite = head.polite;
    let rest = match rest {
        [desu, more @ ..] if super::super::ending::is_explanation_desu(desu) => {
            polite = true;
            more
        }
        _ => rest,
    };
    let (question, light) = match rest {
        [ka, more @ ..] if is_ka_any(ka) => (true, more),
        _ => (false, rest),
    };
    if !light.is_empty() && (head.polite_body || !trailing_final_particles_only(light)) {
        return None;
    }
    Some(BakariNegativeTail {
        consumed,
        polite,
        closing: FrameEnding::DECLARATIVE,
        rhetorical_no: false,
        legacy_question: Some(question),
    })
}

fn no_head_closing(
    closing_lead: Option<&Token>,
    closing_rest: &[Token],
) -> Option<(FrameEnding, bool)> {
    let (run_before, rest, tail_polite) = match closing_rest {
        [da, more @ ..] if da.is_copula(CopulaForm::Plain) => (Some(da), more, false),
        [desu, more @ ..] if super::super::ending::is_explanation_desu(desu) => {
            (Some(desu), more, true)
        }
        _ => (closing_lead, closing_rest, false),
    };
    let ending = if matches!(rest, [ka] if is_ka_any(ka)) {
        FrameEnding::QUESTION
    } else {
        let (ending, consumed) = final_particle_mood(run_before, rest, CLOSE_SITE)?;
        if consumed != rest.len() {
            return None;
        }
        ending
    };
    Some((ending, tail_polite))
}

fn plain_structured_closing(
    closing_lead: Option<&Token>,
    closing_rest: &[Token],
) -> Option<(FrameEnding, bool)> {
    let (run_before, rest, tail_polite) = match closing_rest {
        [desu, tail @ ..] if super::super::ending::is_explanation_desu(desu) => {
            (Some(desu), tail, true)
        }
        _ => (closing_lead, closing_rest, false),
    };
    let (ending, consumed) = if matches!(rest, [ka] if is_ka_any(ka)) {
        (FrameEnding::QUESTION, 1)
    } else {
        final_particle_mood(run_before, rest, CLOSE_SITE)?
    };
    if consumed != rest.len() {
        return None;
    }
    Some((ending, tail_polite))
}

fn is_not_that_closing(closing: FrameEnding) -> bool {
    matches!(
        closing,
        FrameEnding::DECLARATIVE
            | FrameEnding::QUESTION
            | FrameEnding::ASSERTIVE
            | FrameEnding::EXCLAMATIVE
            | FrameEnding::CONFIRM
    )
}
