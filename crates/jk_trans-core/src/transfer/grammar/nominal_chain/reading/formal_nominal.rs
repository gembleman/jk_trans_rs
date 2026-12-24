use super::*;

pub fn tokoro_locative_context(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    if bunsetsu.content.start == 0 {
        return false;
    }
    let previous = &tokens[bunsetsu.content.start - 1];
    let is_deictic_adnominal = previous.is(pos::ADNOMINAL)
        && semantic_class::has_sym(previous.lemma.sym(), SemClass::AdnominalNaLemma);
    let is_negation_or_desire_adnominal = previous.is(pos::AUX_VERB)
        && previous.form.is(JaForm::Adnominal)
        && semantic_class::has_sym(previous.lemma.sym(), SemClass::NegationDesireAuxLemma);
    let is_non_past_na_adnominal = previous.is_da_aux()
        && previous.surface.as_ref() == "な"
        && previous.form.is(JaForm::Adnominal);
    let is_predicate_adnominal = (previous.is(pos::ADJECTIVE) || previous.is(pos::VERB))
        && previous.form.is(JaForm::Adnominal);
    is_deictic_adnominal
        || is_negation_or_desire_adnominal
        || previous.is_surface(pos::CASE_PARTICLE, "の")
        || ends_demonstrative_iu(tokens, bunsetsu.content.start - 1)
        || is_non_past_na_adnominal
        || is_predicate_adnominal
}

pub fn ends_demonstrative_iu(tokens: &[Token], at: usize) -> bool {
    let is_iu = |verb: &Token, has_form: fn(CForm) -> bool| {
        verb.is(pos::VERB) && verb.lemma.as_ref() == "言う" && has_form(verb.form)
    };
    let is_adverb = |index: Option<usize>| {
        index
            .and_then(|index| tokens.get(index))
            .is_some_and(|token| token.is(pos::ADVERB) && demonstrative_iu_korean(token).is_some())
    };
    let token = &tokens[at];
    if is_iu(token, |form| form.is_plain(JaForm::Adnominal)) {
        return is_adverb(at.checked_sub(1));
    }
    token.is_ta_aux()
        && token.form.is_plain(JaForm::Adnominal)
        && at >= 1
        && is_iu(&tokens[at - 1], |form| form == CForm::CONTINUATIVE_SOKUONBIN)
        && is_adverb(at.checked_sub(2))
}

pub fn previous_licenses_wake_formal_nominal(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    if bunsetsu.content.start == 0 {
        return false;
    }
    let previous = &tokens[bunsetsu.content.start - 1];
    let is_predicate_or_auxiliary_plain = (previous.is(pos::VERB) || previous.is(pos::ADJECTIVE) || previous.is(pos::AUX_VERB))
        && previous.form.function.ends_clause();
    let is_suffix_adnominal = previous.is(pos::SUFFIX) && previous.form.is(JaForm::Adnominal);
    let is_deictic_adnominal = previous.is(pos::ADNOMINAL) && previous.is_deictic_adnominal_lemma();
    is_predicate_or_auxiliary_plain || is_suffix_adnominal || is_deictic_adnominal
}

pub fn wake_negated_text(tokens: &[Token], bunsetsu: &Bunsetsu, content_tokens: &[Token]) -> Option<&'static str> {
    let [only_content] = content_tokens else {
        return None;
    };
    if !only_content.is_lemma(pos::NOUN, "訳") {
        return None;
    }
    if wake_negated_without_clause(tokens, bunsetsu) {
        return Some("그런 건");
    }
    let function = bunsetsu.function(tokens);
    let negated_copula = function.first().is_some_and(|first| first.opens_negated_copula());
    (negated_copula && previous_licenses_wake_formal_nominal(tokens, bunsetsu)).then_some("거")
}

pub fn wake_negated_without_clause(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let function = bunsetsu.function(tokens);
    let Some(first) = function.first() else {
        return false;
    };
    if !first.opens_negated_copula() {
        return false;
    }
    let negation_scan_end = (bunsetsu.function.end + 1).min(tokens.len());
    let negated = tokens[bunsetsu.content.end..negation_scan_end].iter().any(|token| {
        token.is_nai_or_exist_predicate()
    });
    if !negated {
        return false;
    }
    wake_without_clause_before(tokens, bunsetsu)
}

fn wake_without_clause_before(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let start = bunsetsu.content.start;
    if start == 0 {
        return true;
    }
    let previous = &tokens[start - 1];
    previous.is(pos::SUPPLEMENTARY_SYMBOL)
        || (previous.is_surface(pos::ADVERBIAL_PARTICLE, "って")
            && start >= 2
            && tokens[start - 2].is_surface(pos::CONJUNCTIVE_PARTICLE, "から"))
}

pub fn wake_jan_without_clause(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    matches!(bunsetsu.function(tokens), [jan] if jan.surface.as_ref() == "じゃん") && wake_without_clause_before(tokens, bunsetsu)
}

pub fn wake_janai_ka_without_clause(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    matches!(bunsetsu.function(tokens), [ja, nai, ka]
        if semantic_class::has_sym(ja.surface.sym(), SemClass::JaDewaSurface)
            && nai.is_lemma_untagged(pos::ADJECTIVE, "無い")
            && ka.surface.as_ref() == "か")
        && wake_without_clause_before(tokens, bunsetsu)
}

type ParticleTest = fn(&Token) -> bool;

const WAKE_NAI_IDIOM_PARTICLES: [ParticleTest; 2] = [Token::is_ga_case_particle, Token::is_ha_particle];
const HAZU_BARE_PARTICLES: [ParticleTest; 3] = [Token::is_ga_case_particle, Token::is_ha_particle, Token::is_mo_particle];

fn is_bare_or_one_of(function_tokens: &[Token], particles: &[ParticleTest]) -> bool {
    match function_tokens {
        [] => true,
        [only] => particles.iter().any(|is_particle| is_particle(only)),
        _ => false,
    }
}

pub fn wake_followed_by_nai_idiom(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let function_tokens = &tokens[bunsetsu.content.end..bunsetsu.function.end];
    if !is_bare_or_one_of(function_tokens, &WAKE_NAI_IDIOM_PARTICLES) {
        return false;
    }
    let Some(next) = tokens.get(bunsetsu.function.end) else {
        return false;
    };
    next.is_nai_or_exist_predicate()
}

pub fn hazu_followed_by_nai_idiom(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let function_tokens = &tokens[bunsetsu.content.end..bunsetsu.function.end];
    if !is_bare_or_one_of(function_tokens, &HAZU_BARE_PARTICLES) {
        return false;
    }
    let mut next_index = bunsetsu.function.end;
    if tokens.get(next_index).is_some_and(|t| t.is(pos::COMMA)) {
        next_index += 1;
    }
    while tokens.get(next_index).is_some_and(is_ellipsis_token) {
        next_index += 1;
    }
    let Some(next) = tokens.get(next_index) else {
        return false;
    };
    next.is_lemma_untagged(pos::ADJECTIVE, "無い")
        || next.is_nai_adjective()
        || next.is_exist_verb()
}

pub fn hazu_closes_sentence(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let after_clause = bunsetsu.content.start.checked_sub(1).is_some_and(|before| {
        let previous = &tokens[before];
        previous.is_no_case_particle()
            || previous.is(pos::ADNOMINAL)
            || (previous.is(pos::VERB) || previous.is(pos::ADJECTIVE) || previous.is(pos::AUX_VERB))
                && previous.form.function.ends_clause()
    });
    after_clause
        && bunsetsu.function(tokens).is_empty()
        && tokens.get(bunsetsu.function.end).is_none_or(|next| {
            next.is(pos::SUPPLEMENTARY_SYMBOL) && !next.is(pos::COMMA)
        })
}

pub fn hazu_copula_connective(function_tokens: &[Token]) -> bool {
    let is_copula = |t: &Token| t.is_da_or_desu_aux();
    let is_conn = |t: &Token| {
        (t.is(pos::CONJUNCTIVE_PARTICLE) || t.is(pos::CASE_PARTICLE))
            && semantic_class::has_sym(t.surface.sym(), SemClass::ReadingHazuConnectiveSurface)
    };
    let copula_tokens = match function_tokens {
        [na, no, ..]
            if na.is(pos::AUX_VERB)
                && na.surface.as_ref() == "な"
                && no.is(pos::PARTICLE)
                && semantic_class::has_sym(no.surface.sym(), SemClass::TailNominalizer)
                && function_tokens
                    .get(2)
                    .is_some_and(|t| is_copula(t) && t.surface.as_ref() != "な") =>
        {
            &function_tokens[2..]
        }
        other => other,
    };
    let is_past_ta = |t: &Token| t.is_ta_aux();
    let is_connective_tail = |tail: &[Token]| match tail {
        [k, particles @ ..] if is_conn(k) => particles.iter().all(|t| t.is(pos::FINAL_PARTICLE)),
        [no, ni] => {
            no.is(pos::PARTICLE)
                && no.surface.as_ref() == "の"
                && ni.is(pos::PARTICLE)
                && ni.surface.as_ref() == "に"
        }
        _ => false,
    };
    match copula_tokens {
        [c] if is_copula(c) && c.form.is_plain(JaForm::Adnominal) => true,
        [c, ta, ..] if is_copula(c) && is_past_ta(ta) => true,
        [c, tail @ ..] => is_copula(c) && is_connective_tail(tail),
        [] => false,
    }
}

pub fn hazu_demonstrative_ellipsis(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    if bunsetsu.content.start == 0 {
        return false;
    }
    let function_tokens = &tokens[bunsetsu.content.end..bunsetsu.function.end];
    if !is_bare_or_one_of(function_tokens, &HAZU_BARE_PARTICLES) {
        return false;
    }
    let previous = &tokens[bunsetsu.content.start - 1];
    if !(previous.is(pos::ADNOMINAL)
        && semantic_class::has_sym(previous.surface.sym(), SemClass::SonnaFamilyAdnominal))
    {
        return false;
    }
    match tokens.get(bunsetsu.function.end) {
        None => true,
        Some(next) => {
            next.is(pos::COMMA)
                || is_ellipsis_token(next)
                || (next.is(pos::SUPPLEMENTARY_SYMBOL)
                    && next.surface.chars().all(|c| matches!(c, '!' | '?' | '―' | '─' | '—' | '.')))
        }
    }
}

fn is_ellipsis_token(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) && token.surface.chars().all(|c| matches!(c, '…' | '‥'))
}

pub fn wake_followed_by_wakaranai(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let function_tokens = &tokens[bunsetsu.content.end..bunsetsu.function.end];
    if !is_bare_or_one_of(function_tokens, &[Token::is_ga_case_particle]) {
        return false;
    }
    let Some(verb) = tokens.get(bunsetsu.function.end) else {
        return false;
    };
    if !verb.is_lemma(pos::VERB, "分かる") {
        return false;
    }
    let is_neg = |token: &Token| {
        token.is(pos::AUX_VERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::NegativeAuxLemma)
    };
    tokens
        .get(bunsetsu.function.end + 1)
        .is_some_and(is_neg)
        || tokens
            .get(bunsetsu.function.end + 2)
            .is_some_and(is_neg)
}
