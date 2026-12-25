use super::*;

#[derive(Clone, Copy, Eq, PartialEq)]
enum PromiseTail {
    Bare,
    Yo,
    Wa,
    Ne,
    WaNe,
    Ze,
}

struct PromiseShape {
    polite: bool,
    tail: PromiseTail,
}

pub struct PromiseFacts<'a> {
    pub content_tokens: &'a [Token],
    pub function_tokens: &'a [Token],
    pub speaker_cue_before: bool,
    pub future_cue_before: bool,
    pub habitual_before: bool,
    pub also_marked_before: bool,
    pub first_person_before: bool,
    pub potential: bool,
    pub honorific_si: bool,
}

fn promise_shape(tokens: &[Token]) -> Option<PromiseShape> {
    let (polite, tail) = match tokens {
        [masu, tail @ ..] if masu.is_masu() && masu.form.is_plain(JaForm::Terminal) => {
            (true, tail)
        }
        _ => (false, tokens),
    };
    let tail = match tail {
        [] => PromiseTail::Bare,
        [particle] if particle.is(pos::FINAL_PARTICLE) => match particle.lemma.as_ref() {
            "よ" => PromiseTail::Yo,
            "わ" => PromiseTail::Wa,
            "ね" => PromiseTail::Ne,
            "ぜ" => PromiseTail::Ze,
            _ => return None,
        },
        [wa, ne] if wa.is_lemma(pos::FINAL_PARTICLE, "わ") && ne.is_lemma(pos::FINAL_PARTICLE, "ね") => PromiseTail::WaNe,
        _ => return None,
    };
    Some(PromiseShape { polite, tail })
}

fn is_try_verb(token: &Token) -> bool {
    token.is(pos::VERB_NON_INDEPENDENT) && semantic_class::has_exact_lemma(token, SemClass::MiruMiseruLemma)
}

const PROMISE_EXEMPT_CLASSES: [SemClass; 2] =
    [SemClass::Nonvolitional, SemClass::PromiseExemptAct];

fn has_volitional_head(content_tokens: &[Token]) -> bool {
    content_tokens.last().is_some_and(|head| {
        head.is(pos::VERB) && !head.is_godan_potential_verb() && !head.is_kana_potential_of_godan()
    })
}

fn has_exempt_class(content_tokens: &[Token], exempt_classes: &[SemClass]) -> bool {
    content_tokens.iter().any(|token| {
        semantic_class::has_any_sym(token.lemma.untagged_sym(), exempt_classes)
            || token.has_potential_spelling_class(exempt_classes)
            || token.phrase_head_verb().is_some_and(|verb| semantic_class::has_any(verb, exempt_classes))
    })
}

pub fn names_volitional_act(content_tokens: &[Token], exempt_classes: &[SemClass]) -> bool {
    has_volitional_head(content_tokens) && !has_exempt_class(content_tokens, exempt_classes)
}

pub fn volitional_act(content_tokens: &[Token], potential: bool, honorific: bool) -> bool {
    !potential && !honorific && is_volitional_act(content_tokens)
}

pub fn is_honorific_predicate(stem: &Stem, content_tokens: &[Token]) -> bool {
    stem.is_honorific_si()
        || content_tokens.last().is_some_and(|head| {
            semantic_class::has_sym(head.lemma.sym(), SemClass::HonorificLexemeVerb)
        })
}

fn offers_act(content_tokens: &[Token], shape: &PromiseShape) -> bool {
    !shape.polite
        && matches!(shape.tail, PromiseTail::Yo | PromiseTail::Wa)
        && has_untagged_class(content_tokens, SemClass::PromiseYoAct)
}

fn has_untagged_class(content_tokens: &[Token], class: SemClass) -> bool {
    content_tokens.iter().any(|token| semantic_class::has_sym(token.lemma.untagged_sym(), class))
}

fn is_intention_think(head: &Token) -> bool {
    head.lemma.as_ref() == "為る" && head.orth_base.as_ref() == "思う"
}

fn is_humble_resolve_verb(content_tokens: &[Token]) -> bool {
    let verb = match content_tokens {
        [.., verb, suru] if crate::transfer::bunsetsu::is_humble_suru_aux(suru) => verb,
        [.., verb] => verb,
        [] => return false,
    };
    semantic_class::has_sym(verb.lemma.sym(), SemClass::HumbleIntentVerb)
}

fn is_plain_masu(token: &Token) -> bool {
    token.is_masu() && token.form.is_plain(JaForm::Terminal)
}

pub fn asks_hearers_will(content_tokens: &[Token], function_tokens: &[Token], joint_action_before: bool) -> bool {
    let Some(head) = content_tokens.last() else {
        return false;
    };
    let (attempt, tail) = match function_tokens {
        [te, attempt, rest @ ..] if te.is_te_de() && is_try_verb(attempt) => (Some(attempt), rest),
        all => (None, all),
    };
    let closing = attempt.unwrap_or(head);
    let asks_with_ka = |token: &Token| token.is_surface(pos::FINAL_PARTICLE, "か");
    let polite = match tail {
        [] => false,
        [ka] if asks_with_ka(ka) => false,
        [ka, softener] if asks_with_ka(ka) && softener.is_surface(pos::FINAL_PARTICLE, "い") => false,
        [masu] if is_plain_masu(masu) => true,
        [masu, ka] if is_plain_masu(masu) && asks_with_ka(ka) => true,
        _ => return false,
    };
    let form_fits = if polite { closing.form.is_stem_continuative() } else { closing.form.is_plain(JaForm::Terminal) };
    form_fits
        && (attempt.is_some_and(|token| token.lemma.as_ref() == "見る")
            || joint_action_before
            || !polite && semantic_class::has_sym(head.lemma.sym(), SemClass::WillAskedVerb))
}

fn form_matches(token: &Token, shape: &PromiseShape) -> bool {
    if shape.polite {
        token.form.is_stem_continuative()
    } else {
        token.form.is_plain(JaForm::Terminal)
    }
}

fn attempt_form_matches(attempt: &Token, shape: &PromiseShape) -> bool {
    let adnominal_before_particle =
        !shape.polite && shape.tail != PromiseTail::Bare && attempt.form.is_plain(JaForm::Adnominal);
    form_matches(attempt, shape) || adnominal_before_particle
}

pub fn is_bare_show_resolve(content_tokens: &[Token], function_tokens: &[Token]) -> bool {
    let (te, show) = match function_tokens {
        [.., te, show] if show.form.is_plain(JaForm::Terminal) => (te, show),
        [.., te, show, masu] if is_plain_masu(masu) && show.form.is_stem_continuative() => (te, show),
        _ => return false,
    };
    content_tokens.last().is_some_and(|head| head.is(pos::VERB))
        && te.is_te_de()
        && show.is(pos::VERB_NON_INDEPENDENT)
        && show.lemma.as_ref() == "見せる"
}

pub fn open_promise(facts: PromiseFacts<'_>) -> bool {
    let PromiseFacts {
        content_tokens,
        function_tokens,
        speaker_cue_before,
        future_cue_before,
        habitual_before,
        also_marked_before,
        first_person_before,
        potential,
        honorific_si,
    } = facts;
    if honorific_si {
        return false;
    }
    let Some(head) = content_tokens.last() else {
        return false;
    };
    if !head.is(pos::VERB) {
        return false;
    }
    if let Some(progressive_len) = progressive_prefix_len(function_tokens, 0) {
        return !habitual_before
            && !also_marked_before
            && has_untagged_class(content_tokens, SemClass::PromiseOngoingAct)
            && promise_shape(&function_tokens[progressive_len..])
                .is_some_and(|shape| shape.tail != PromiseTail::Bare);
    }
    if let [te, going, rest @ ..] = function_tokens
        && te.is_te_de()
        && going.is_lemma(pos::VERB_NON_INDEPENDENT, "行く")
    {
        return !habitual_before
            && names_volitional_act(content_tokens, &PROMISE_EXEMPT_CLASSES)
            && promise_shape(rest).is_some_and(|shape| {
                let offered = match shape.tail {
                    PromiseTail::Yo => first_person_before,
                    PromiseTail::Ne | PromiseTail::Wa | PromiseTail::WaNe => {
                        has_untagged_class(content_tokens, SemClass::PromiseYoAct)
                    }
                    PromiseTail::Bare | PromiseTail::Ze => false,
                };
                offered && !shape.polite && attempt_form_matches(going, &shape)
            });
    }
    if let [te, attempt, rest @ ..] = function_tokens
        && te.is_te_de()
        && is_try_verb(attempt)
    {
        return promise_shape(rest).is_some_and(|shape| {
            attempt_form_matches(attempt, &shape)
                && (shape.polite || shape.tail != PromiseTail::Bare || (speaker_cue_before && !habitual_before))
        });
    }
    if potential || is_intention_think(head) || !has_volitional_head(content_tokens) {
        return false;
    }
    let Some(shape) = promise_shape(function_tokens) else {
        return false;
    };
    if !form_matches(head, &shape) {
        return false;
    }
    if offers_act(content_tokens, &shape) {
        return !habitual_before || shape.tail == PromiseTail::Wa && speaker_cue_before;
    }
    if has_exempt_class(content_tokens, &PROMISE_EXEMPT_CLASSES) {
        return false;
    }
    match (shape.polite, shape.tail) {
        (_, PromiseTail::Ne | PromiseTail::WaNe) | (false, PromiseTail::Ze) => true,
        (true, PromiseTail::Bare) => {
            (!habitual_before && (speaker_cue_before || future_cue_before)) || is_humble_resolve_verb(content_tokens)
        }
        (false, PromiseTail::Yo | PromiseTail::Wa) => speaker_cue_before || (future_cue_before && !habitual_before),
        _ => false,
    }
}
