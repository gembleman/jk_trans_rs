use super::*;
use jk_trans_rules_ir::nominal_guard;
use super::super::super::guard::{copula_special, explanation_no_arm, negative_arm};
use super::super::super::stages::first_hit;
use super::super::guard::{CopulaSite, ExplanationSite};

struct NegativeTail<'a, 't> {
    input: &'a CopulaInput<'t>,
    tail: &'t [Token],
}

struct ExplanationNo<'a, 't> {
    negative: &'a NegativeTail<'a, 't>,
    no: &'t Token,
    rest: &'t [Token],
}

impl<'a, 't> NegativeTail<'a, 't> {
    fn site<'s>(&'s self, state: &'s CopulaState) -> CopulaSite<'s, 't, nominal_guard::NegativeArm> {
        CopulaSite::negative_arm(self.input, state, self.tail)
    }
}

impl<'a, 't> ExplanationNo<'a, 't> {
    fn site<'s>(&'s self, state: &'s CopulaState) -> ExplanationSite<'s, 't> {
        ExplanationSite::new(self.negative.input, state, self.rest, self.no.surface.as_ref())
    }

    fn run_before(&self) -> Option<&'t Token> {
        let slice = self.negative.input.slice;
        mood_token_before(slice, slice.len() - self.rest.len())
    }
}

pub fn copula_special_tails(input: CopulaInput<'_>, state: &mut CopulaState) -> CopulaStep {
    if state.ending.is_some() {
        return Ok(());
    }
    first_hit!(site = &CopulaSite::at_cursor(&input, &*state),
        |member| { member(&input, &mut *state); state.ending.is_some() };
        copula_special::NEGATIVE_TAIL => negative_tail,
        copula_special::DAKE_ONLY => dake_only,
        copula_special::TO_DE_MO => to_de_mo,
        copula_special::TO_NO => to_no,
        copula_special::NADO_TO => nado_to,
        copula_special::NANTE_TAIL => nante_tail,
        copula_special::NANTE_VARIANTS => nante_variants,
        copula_special::CAUSE_TAIL => cause_tail,
        copula_special::TAIL_CONNECTIVE => tail_connective,
    );
    Ok(())
}

fn negative_tail(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let slice = input.slice;
    let scan = NegativeTail { input, tail: &slice[state.cursor..] };
    first_hit!(site = &scan.site(&*state), |member| member(&scan, &mut *state);
        negative_arm::NEGATIVE_DAROU => negative_darou,
        negative_arm::WONDER_VOLITIONAL => wonder_volitional,
        negative_arm::WONDER_WISH => wonder_wish,
        negative_arm::DESU_KA_NE => desu_ka_ne,
        negative_arm::KA_NE => ka_ne,
        negative_arm::DOKORO_KA => dokoro_ka,
        negative_arm::KA_REMINDER => ka_reminder,
        negative_arm::DESU_KA_REMINDER => desu_ka_reminder,
        negative_arm::POLITE_DESU => polite_desu,
        negative_arm::EXPLANATION_NO => explanation_no,
    );
}

fn negative_darou(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let CopulaInput { quote_next, slice, head, sentence_final, .. } = *scan.input;
    let [darou, rest @ ..] = scan.tail else {
        return false;
    };
    let Some(found) = nominal_darou_tail(
        DarouPlace::CopulaNegative,
        darou,
        rest,
        state.polite,
        sentence_final,
        quote_next,
        head,
    ) else {
        return false;
    };
    state.cursor = slice.len();
    state.polite = found.polite;
    state.ending = Some(found.ending);
    true
}

fn wonder_volitional(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let CopulaInput { quote_next, slice, .. } = *scan.input;
    let tail = scan.tail;
    let ([ka, to] | [ka, to, _]) = tail else {
        return false;
    };
    if !((quote_next.thought_follow().is_some()
        || (quote_next.quote.wonder_follow() && !quote_next.quote.licenses_tte_quote()))
        && (ka.is(pos::FINAL_PARTICLE) || ka.is(pos::ADVERBIAL_PARTICLE))
        && !ka.has_wave_dash()
        && (to.is(pos::CASE_PARTICLE) || to.is(pos::CONJUNCTIVE_PARTICLE))
        && match tail {
            [_, _, ha] => ha.is_ha_or_mo(),
            _ => true,
        })
    {
        return false;
    }
    state.cursor = slice.len();
    state.ending = Some(match tail {
        [_, _, ha] if ha.surface.as_ref() == "は" => ir::WONDER_VOLITIONAL_TOPIC,
        [_, _, _] => ir::WONDER_VOLITIONAL_ALSO,
        _ => ir::WONDER_VOLITIONAL,
    });
    true
}

fn wonder_wish(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let CopulaInput { quote_next, slice, .. } = *scan.input;
    let [ka, to] = scan.tail else {
        return false;
    };
    if !((ka.is(pos::FINAL_PARTICLE) || ka.is(pos::ADVERBIAL_PARTICLE))
        && !ka.has_wave_dash()
        && (to.is(pos::CASE_PARTICLE) || to.is(pos::CONJUNCTIVE_PARTICLE))
        && quote_next.kind().is_none_or(|kind| kind == BunsetsuKind::Symbol))
    {
        return false;
    }
    state.cursor = slice.len();
    state.ending = Some(FrameEnding::WONDER_WISH);
    true
}

fn desu_ka_ne(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let [desu, ka, ne] = scan.tail else {
        return false;
    };
    if !(desu.is(pos::AUX_VERB)
        && ka.is(pos::FINAL_PARTICLE)
        && !ka.has_wave_dash()
        && ne.is(pos::FINAL_PARTICLE)
        && !ne.has_wave_dash())
    {
        return false;
    }
    state.cursor = scan.input.slice.len();
    state.polite = true;
    state.ending = Some(FrameEnding::WONDER);
    true
}

fn ka_ne(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let [ka, ne] = scan.tail else {
        return false;
    };
    if !(ka.is(pos::FINAL_PARTICLE) && !ka.has_wave_dash() && ne.is(pos::FINAL_PARTICLE) && !ne.has_wave_dash()) {
        return false;
    }
    state.cursor = scan.input.slice.len();
    state.ending = Some(FrameEnding::WONDER);
    true
}

fn dokoro_ka(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let [dokoro, ka] = scan.tail else {
        return false;
    };
    if !(dokoro.is(pos::ADVERBIAL_PARTICLE) && (ka.is(pos::ADVERBIAL_PARTICLE) || ka.is(pos::FINAL_PARTICLE)))
    {
        return false;
    }
    state.cursor = scan.input.slice.len();
    state.ending = Some(FrameEnding::NEG_DOKORO_KA);
    true
}

fn ka_reminder(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let [ka] = scan.tail else {
        return false;
    };
    if !ka.is(pos::FINAL_PARTICLE) || ka.has_wave_dash() {
        return false;
    }
    close_reminder_or_asking(scan, state);
    true
}

fn close_reminder_or_asking(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, is_predicate_path, .. } = *scan.input;
    let negates_with_masen = slice[..state.cursor].iter().any(Token::is_masu);
    if !is_predicate_path && (negates_with_masen || quote_next.is_question_punct()) {
        state.ending = Some(FrameEnding::QUESTION);
    } else {
        state.polarity = Polarity::Affirmative;
        state.ending = Some(FrameEnding::REMINDER);
    }
    state.cursor = slice.len();
}

fn desu_ka_reminder(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let [desu, ka] = scan.tail else {
        return false;
    };
    if !(desu.is(pos::AUX_VERB) && ka.is(pos::FINAL_PARTICLE) && !ka.has_wave_dash()) {
        return false;
    }
    state.polite = true;
    close_reminder_or_asking(scan, state);
    true
}

fn polite_desu(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let [desu, ..] = scan.tail else {
        return false;
    };
    if !(desu.is_copula(CopulaForm::Polite)) {
        return false;
    }
    state.polite = true;
    state.cursor += 1;
    true
}

fn is_argument_marker(token: &Token) -> bool {
    (token.is(pos::CASE_PARTICLE) && matches!(token.surface.as_ref(), "が" | "を"))
        || (token.is(pos::BINDING_PARTICLE) && matches!(token.surface.as_ref(), "は" | "も"))
}

fn explanation_no(scan: &NegativeTail<'_, '_>, state: &mut CopulaState) -> bool {
    let [no, rest @ ..] = scan.tail else {
        return false;
    };
    if !no.is(pos::NOMINALIZING_PARTICLE) {
        return false;
    }
    if matches!(rest, [marker] if is_argument_marker(marker)) {
        state.ending = Some(FrameEnding::ADNOMINAL);
        return true;
    }
    let explanation = ExplanationNo { negative: scan, no, rest };
    first_hit!(site = &explanation.site(&*state), |member| member(&explanation, &mut *state);
        "ExplanationTail" => explanation_tail,
        explanation_no_arm::NOT_THAT_VOLITIONAL => not_that_volitional,
        explanation_no_arm::KA_MO_SHIRERU => ka_mo_shireru,
        explanation_no_arm::KA_YO => ka_yo,
        "NoKa" => no_ka,
        explanation_no_arm::ISNT_COPULA => isnt_copula,
        explanation_no_arm::KA_FINAL_MOOD => ka_final_mood,
        explanation_no_arm::NO_FINAL_MOOD => no_final_mood,
    );
    true
}

fn explanation_tail(scan: &ExplanationNo<'_, '_>, state: &mut CopulaState) -> bool {
    let CopulaInput { quote_next, slice, head, .. } = *scan.negative.input;
    let Some((tail_ending, tail_polite, _)) = explanation_tail_ending(scan.rest, &quote_next, &quote_next.quote)
    else {
        return false;
    };
    state.cursor = slice.len();
    state.polite = state.polite || tail_polite;
    state.ending = Some(mark_bare_noun_if_formal(tail_ending, head));
    true
}

fn not_that_volitional(scan: &ExplanationNo<'_, '_>, state: &mut CopulaState) -> bool {
    let CopulaInput { quote_next, slice, head, sentence_final, .. } = *scan.negative.input;
    if !(matches!(scan.rest.first(), Some(t) if t.is(pos::AUX_VERB) && t.form.is(JaForm::Volitional))) {
        return false;
    }
    let Some((tail_ending, tail_polite, _)) = not_that_tail_ending(
        scan.negative.tail,
        false,
        false,
        sentence_final,
        quote_next.is_question_punct(),
    ) else {
        return false;
    };
    let (ending, guess_polite) = ir::guess_after_negation(tail_ending);
    state.cursor = slice.len();
    state.polite = state.polite || tail_polite || guess_polite;
    state.ending = Some(mark_bare_noun_if_formal(ending, head));
    true
}

fn ka_mo_shireru(scan: &ExplanationNo<'_, '_>, state: &mut CopulaState) -> bool {
    let slice = scan.negative.input.slice;
    if let [ka, mo] = scan.rest
        && ka.is(pos::ADVERBIAL_PARTICLE)
        && mo.is(pos::BINDING_PARTICLE)
    {
        state.cursor = slice.len();
        state.ending = Some(ir::embedded_question(false, &[ir::Particle::Also]));
        return true;
    }
    false
}

fn ka_yo(scan: &ExplanationNo<'_, '_>, state: &mut CopulaState) -> bool {
    let slice = scan.negative.input.slice;
    if let [ka, yo] = scan.rest
        && ka.is(pos::FINAL_PARTICLE)
        && yo.is(pos::FINAL_PARTICLE)
    {
        state.cursor = slice.len();
        state.ending = Some(FrameEnding::QUESTION);
        return true;
    }
    false
}

fn no_ka(scan: &ExplanationNo<'_, '_>, state: &mut CopulaState) -> bool {
    let CopulaInput { quote_next, slice, sentence_final, .. } = *scan.negative.input;
    let Some(tail_ending) = copula_no_ka_tail(scan.rest, false, quote_next, sentence_final) else {
        return false;
    };
    state.cursor = slice.len();
    state.ending = Some(tail_ending);
    true
}

const NEGATED_PREDICATE_RHETORICAL_QUESTION: FrameEnding = FrameEnding {
    typed: crate::transfer::ir::Typed { rhetorical: true, ..FrameEnding::QUESTION.typed },
    ..FrameEnding::QUESTION
};

fn isnt_copula(scan: &ExplanationNo<'_, '_>, state: &mut CopulaState) -> bool {
    let CopulaInput { quote_next, slice, is_predicate_path, .. } = *scan.negative.input;
    let formal = slice[..state.cursor].iter().any(|t| t.is_lemma(pos::BINDING_PARTICLE, "は"));
    if let [ka] = scan.rest
        && ka.is(pos::FINAL_PARTICLE)
        && !ka.has_wave_dash()
        && (formal || (ka.is_lemma(pos::FINAL_PARTICLE, "か") && !quote_next.is_question_punct()))
    {
        state.cursor = slice.len();
        state.ending = Some(if is_predicate_path {
            NEGATED_PREDICATE_RHETORICAL_QUESTION
        } else {
            FrameEnding::ISNT_COPULA
        });
        return true;
    }
    false
}

fn ka_final_mood(scan: &ExplanationNo<'_, '_>, state: &mut CopulaState) -> bool {
    let CopulaInput { slice, head, .. } = *scan.negative.input;
    let rest = scan.rest;
    if let Some((mood, consumed)) = final_particle_mood(
        scan.run_before(),
        rest,
        MoodSite::Copula {
            bare: false,
            interrogative_head: is_interrogative_pronoun_head(head),
        },
    ) && consumed == rest.len()
        && matches!(rest.first(), Some(ka) if ka.is(pos::FINAL_PARTICLE))
    {
        state.cursor = slice.len();
        state.ending = Some(mood);
        return true;
    }
    false
}

fn no_final_mood(scan: &ExplanationNo<'_, '_>, state: &mut CopulaState) -> bool {
    let slice = scan.negative.input.slice;
    let rest = scan.rest;
    if !rest[0].is_lemma(pos::FINAL_PARTICLE, "か")
        && let Some((mood, consumed)) = final_particle_mood(
            scan.run_before(),
            rest,
            MoodSite::Copula { bare: false, interrogative_head: false },
        )
        && consumed == rest.len()
    {
        state.cursor = slice.len();
        state.ending = Some(mood);
        return true;
    }
    false
}

fn dake_only(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let slice = input.slice;
    if let [dake] = &slice[state.cursor..]
        && dake.is(pos::ADVERBIAL_PARTICLE)
    {
        state.cursor = slice.len();
        state.ending = Some(ir::ONLY_BARE);
    }
}

fn to_de_mo(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let slice = input.slice;
    if let [to, de, mo] = &slice[state.cursor..]
        && to.is(pos::CASE_PARTICLE)
        && de.is(pos::CASE_PARTICLE)
        && mo.is(pos::BINDING_PARTICLE)
    {
        state.cursor = slice.len();
        state.ending = Some(if input.quote_next.quote.licenses_tte_quote() {
            ir::quotative(QuoteMood::Declarative)
        } else {
            ir::quote_focus(Particle::EvenRado)
        });
    }
}

fn to_no(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let slice = input.slice;
    if let [to, no] = &slice[state.cursor..]
        && to.is(pos::CASE_PARTICLE)
        && no.is(pos::PARTICLE)
        && !no.is(pos::NOMINALIZING_PARTICLE)
    {
        state.cursor = slice.len();
        state.ending = Some(ir::quote_adnominal(QuoteMood::Declarative));
    }
}

fn nado_to(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    if let [nado, to, tail @ ..] = &slice[state.cursor..]
        && nado.is(pos::ADVERBIAL_PARTICLE)
        && to.is(pos::CASE_PARTICLE)
        && let Some(kind) = match tail {
            [] if quote_next.quote.nante_quote() || quote_next.quote.licenses_tte_quote() => Some(ir::quote_nado("고")),
            [] if quote_next.is_final() => Some(FrameEnding::NANTE),
            [] => Some(ir::quote_nado("는 둥")),
            [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は") => Some(ir::quote_focus(Particle::Topic)),
            [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も") => Some(ir::quote_focus(Particle::Also)),
            [iu] if iu.is(pos::VERB) && iu.lemma.as_ref() == "言う" && iu.form.is(JaForm::Adnominal) => {
                Some(ir::quote_nado("는"))
            }
            _ => None,
        }
    {
        state.cursor = slice.len();
        state.ending = Some(kind);
    }
}

fn nante_tail(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let slice = input.slice;
    if let Some(kind) = nante_tail_kind(&slice[state.cursor..]) {
        state.cursor = slice.len();
        state.ending = Some(kind);
    }
}

fn nante_variants(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    let CopulaState { cursor, polarity, .. } = *state;
    if nante_tail_kind(&slice[cursor..]).is_some() {
        let nante_only = matches!(&slice[cursor..], [nante] if nante.is_surface(pos::ADVERBIAL_PARTICLE, "なんて"));
        if nante_only && quote_next.quote.nante_quote_neg_thought() {
            state.cursor = slice.len();
            state.ending = Some(ir::quote_focus(Particle::Topic));
        } else if nante_only && quote_next.quote.nante_quote() {
            state.cursor = slice.len();
            state.ending = Some(ir::quotative(QuoteMood::Declarative));
        } else if polarity == Polarity::Negative
            && !quote_next.quote.nante_quote()
            && let Some(kind) = nante_tail_kind(&slice[cursor..])
        {
            state.cursor = slice.len();
            state.ending = Some(kind);
        }
    }
}

fn cause_tail(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, sentence_final, .. } = *input;
    let CopulaState { cursor, polite, .. } = *state;
    if let Some((kind, tail_polite)) = copula_cause_tail(&slice[cursor..], sentence_final, quote_next) {
        state.cursor = slice.len();
        state.polite = polite || tail_polite;
        state.ending = Some(kind);
    }
}

fn tail_connective(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    let utterance_ends = quote_next.ends_utterance();
    let cursor = state.cursor;
    let tail = &slice[cursor..];
    let go_malgo_ok = cursor > 0
        && slice[cursor - 1].is(pos::AUX_VERB)
        && slice[cursor - 1].form.is(JaForm::Terminal)
        && match slice[cursor - 1].lemma.as_ref() {
            "です" => utterance_ends || quote_next.is_comma(),
            "だ" => quote_next.kind().is_some() && quote_next.is_terminal_punct() && !quote_next.punct.ellipsis_only_next,
            _ => false,
        };
    if let Some(conn) = copula_tail_connective(tail, utterance_ends, quote_next.is_comma())
        && (conn != ir::GO_MALGO || go_malgo_ok)
    {
        let conn = if conn == ir::CAUSAL_QUOTE {
            quote_next.quote.reason_quoted(quote_next.says_concessively()).unwrap_or(conn)
        } else {
            conn
        };
        state.cursor = slice.len();
        state.ending = Some(finalize_connective(conn, tail, &quote_next));
    }
}
