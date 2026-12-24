use crate::token::{ctype, pos, CopulaForm};
use super::*;

pub mod bare_ending;
pub mod insistent;
pub mod tte_chain;

pub use bare_ending::bare_function_ending;
pub use insistent::parse_insistent_chain;
pub use tte_chain::quote_particle_chain;

pub fn is_arigatou_token(token: &Token) -> bool {
    token.is_lemma(pos::INTERJECTION, "有り難う")
}

pub fn is_arigatou_next(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(is_arigatou_token)
        || (input.ctx.next.is_comma()
            && input
                .ctx
                .next
                .next_next_content_first_token
                .is_some_and(is_arigatou_token))
}

pub fn is_emotion_token(token: &Token) -> bool {
    let surface = token.surface.as_ref();
    match token.lemma_base() {
        word if semantic_class::has(word, SemClass::PquoteEmotionLemma) => true,
        "良い" => {
            surface.starts_with("よかっ")
                || surface.starts_with("良かっ")
                || surface.starts_with("よろしかっ")
        }
        "済む" => semantic_class::has(surface, SemClass::PcIsEmotionToken),
        _ => false,
    }
}

pub fn honorific_dekiru_te_emotion(
    content_tokens: &[Token],
    function_tokens: &[Token],
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<Vec<Token>> {
    let [prefix, verb, dekiru] = content_tokens else {
        return None;
    };
    if !prefix.is_go_prefix()
        || !(verb.is(pos::VERB) && verb.form.is_stem_continuative())
        || !dekiru.is_lemma(pos::VERB_NON_INDEPENDENT, "出来る")
        || !matches!(function_tokens, [te] if te.is_te_de())
        || !emotion_follows(ctx)
    {
        return None;
    }
    let mut plain = content_tokens.to_vec();
    let mut suru = dekiru.clone();
    suru.lemma = "為る".into();
    plain[2] = suru;
    Some(plain)
}

pub fn emotion_follows(ctx: &crate::transfer::grammar::NeighborContext<'_>) -> bool {
    ctx.next.content_first_token.is_some_and(is_emotion_token)
        || (ctx.next.is_comma()
            && ctx.next.next_next_content_first_token.is_some_and(is_emotion_token))
}

fn is_honorific_or_request_verb(name: &str) -> bool {
    semantic_class::has(name, SemClass::PcIsHonorificOrRequestVerb)
}

fn is_potential_with_particle_yo(token: &Token) -> bool {
    token.conjugation_type.is(ctype::SHIMO_ICHIDAN)
        && token.surface.ends_with('よ')
        && token.orth_base != token.lemma
}

fn is_own_command_verb(token: &Token) -> bool {
    let volitional_misparse = token.conjugation_type.is(ctype::GODAN) && token.surface.ends_with('ろ');
    let honorific_or_request =
        is_honorific_or_request_verb(token.lemma.as_str()) || is_honorific_or_request_verb(&token.orth_base);
    token.form.is(JaForm::Imperative)
        && !volitional_misparse
        && !honorific_or_request
        && !is_potential_with_particle_yo(token)
}

fn is_ichidan_yo_command(token: &Token) -> bool {
    let ichidan = token.conjugation_type.is(ctype::MODERN_ICHIDAN);
    ichidan
        && token.surface.ends_with('よ')
        && token.lemma.sense_free().ends_with('る')
        && token.lemma.as_ref() != "居る"
        && is_own_command_verb(token)
}

fn is_colloquial_invitation(input: &ChainInput<'_>) -> bool {
    let [token] = input.content else {
        return false;
    };
    if !is_ichidan_yo_command(token) {
        return false;
    }
    let next = &input.ctx.next;
    let spoken_tail = next.lengthened_next() || next.is_question_punct();
    let repeated = next.content_first_token.is_some_and(|following| following.surface == token.surface);
    let invitation_verb = semantic_class::has_sym(token.lemma.sym(), SemClass::YoInvitationVerb);
    spoken_tail || repeated || (invitation_verb && command_is_sentence_final(input))
}

fn command_is_sentence_final(input: &ChainInput<'_>) -> bool {
    if input.head_is_suru_command() { input.closes_or_bracket() } else { input.closes_comma_or_bracket() }
}

#[derive(Clone, Copy)]
pub enum InsistentTail {
    TteBa,
    TsuuNo,
    QuoteNo(FrameEnding),
    Ttara,
    TteNnara,
    TsutteDarou { polite: bool },
}

pub fn is_tsuu_rentai(token: &Token) -> bool {
    token.is_tsuu_aux() && token.form.is_plain(JaForm::Adnominal)
}

pub fn quote_no_particle(tokens: &[Token]) -> Option<Particle> {
    let [tsuu, no, particle] = tokens else {
        return None;
    };
    if !is_tsuu_rentai(tsuu) || !no.is_surface(pos::NOMINALIZING_PARTICLE, "の") {
        return None;
    }
    if particle.is_lemma(pos::BINDING_PARTICLE, "は") {
        Some(Particle::Topic)
    } else if particle.is_surface(pos::CASE_PARTICLE, "が") {
        Some(Particle::Subject)
    } else if particle.is_surface(pos::CASE_PARTICLE, "に") {
        Some(Particle::Dative)
    } else if particle.is_surface(pos::BINDING_PARTICLE, "も") {
        Some(Particle::Also)
    } else if particle.is_surface(pos::CASE_PARTICLE, "を") {
        Some(Particle::Object)
    } else {
        None
    }
}

pub fn quote_no_tail_kind(tokens: &[Token]) -> Option<FrameEnding> {
    quote_no_particle(tokens).map(ir::quote_no)
}

pub fn is_bakari_thinking_verb(t: &Token) -> bool {
    t.is(pos::VERB)
        && semantic_class::has_sym(t.lemma.sym(), SemClass::PcIsBakariThinkingVerb)
}

pub fn bakari_text(
    site: &crate::transfer::grammar::ClauseSite,
    thinking_follow: bool,
) -> Option<&'static str> {
    if thinking_follow || (site.is_final() && !site.is_comma()) {
        Some(" 줄로만")
    } else if site.is_comma() || site.kind() == Some(BunsetsuKind::Predicate) {
        Some(" 듯")
    } else {
        None
    }
}

pub fn tsuu_n_idiom_kind(tokens: &[Token], is_final: bool) -> Option<FrameEnding> {
    let [tsuu, n, rest @ ..] = tokens else {
        return None;
    };
    if !is_tsuu_rentai(tsuu)
        || !n.is(pos::NOMINALIZING_PARTICLE)
        || !semantic_class::has_sym(n.surface.sym(), SemClass::PquoteNominalizerSurface)
    {
        return None;
    }
    let light = |t: &Token| t.is_plain_final_particle(SemClass::PquoteLightALemma);
    let da = |t: &Token| t.is_copula(CopulaForm::Plain);
    let desu = |t: &Token| t.is_copula(CopulaForm::Polite);
    let declarative = QuoteMood::Declarative;
    match rest {
        [d] | [d, _] if is_final && da(d) && (rest.len() == 1 || light(&rest[1])) => {
            Some(ir::quote_tte_suffix(declarative, " 거야"))
        }
        [d] | [d, _] if is_final && desu(d) && (rest.len() == 1 || light(&rest[1])) => {
            Some(ir::quote_tte_suffix(declarative, " 거예요"))
        }
        [] if is_final && n.surface.as_ref() == "の" => {
            Some(ir::quote_tte_suffix(declarative, " 거야"))
        }
        [p] if is_final && n.surface.as_ref() == "の" && light(p) => {
            Some(ir::quote_tte_suffix(declarative, " 거야"))
        }
        [ka] if is_final && n.surface.as_ref() == "の" && ka.is_surface(pos::FINAL_PARTICLE, "か") => {
            Some(ir::quote_tte_suffix(declarative, " 거냐"))
        }
        [no, ni]
            if n.surface.as_ref() != "の"
                && no.surface.as_ref() == "の"
                && ni.is_surface(pos::CASE_PARTICLE, "に") =>
        {
            Some(ir::quote_no(Particle::Dative))
        }
        _ => None,
    }
}

pub fn nante_no_tail_kind(tokens: &[Token]) -> Option<FrameEnding> {
    let [nante, no, particle] = tokens else {
        return None;
    };
    if !nante.is_nante_particle() || !no.is_surface(pos::NOMINALIZING_PARTICLE, "の") {
        return None;
    }
    if particle.is_lemma(pos::BINDING_PARTICLE, "は") {
        Some(ir::quote_no(Particle::Topic))
    } else if particle.is_surface(pos::CASE_PARTICLE, "が") {
        Some(ir::quote_no(Particle::Subject))
    } else if particle.is_surface(pos::BINDING_PARTICLE, "も") {
        Some(ir::quote_no(Particle::Also))
    } else if particle.is_surface(pos::CASE_PARTICLE, "を") {
        Some(ir::quote_no(Particle::Object))
    } else {
        None
    }
}

pub fn quote_particle_tail_kind(particle: &Token) -> Option<FrameEnding> {
    if particle.is_lemma(pos::BINDING_PARTICLE, "は") {
        Some(ir::quote_focus(Particle::Topic))
    } else if particle.is_surface(pos::ADVERBIAL_PARTICLE, "しか") {
        Some(ir::quote_focus(Particle::Bakke))
    } else if particle.is_surface(pos::BINDING_PARTICLE, "も") {
        Some(ir::quote_focus(Particle::Also))
    } else if particle.is(pos::ADVERBIAL_PARTICLE)
        && semantic_class::has_exact_lemma(particle, SemClass::PquoteSuraSaeLemma)
    {
        Some(ir::quote_focus(Particle::EvenJocha))
    } else {
        None
    }
}

pub fn insistent_tail_from(
    tokens: &[Token],
    is_sentence_final: bool,
    ttara_ok: bool,
) -> Option<(InsistentTail, usize)> {
    let ttara = |last: &Token| last.is_surface(pos::ADVERBIAL_PARTICLE, "ったら");
    if ttara_ok && tokens.last().is_some_and(ttara) {
        return Some((InsistentTail::Ttara, 1));
    }
    quoted_no_tail(tokens)
        .or_else(|| is_sentence_final.then(|| tsutte_darou_tail(tokens)).flatten())
        .or_else(|| tsuu_n_da_tail(tokens))
        .or_else(|| tsuu_no_ka_tail(tokens))
        .or_else(|| closing_tsuu_tail(tokens, is_sentence_final))
}

fn quoted_no_tail(tokens: &[Token]) -> Option<(InsistentTail, usize)> {
    let last_three = tokens.last_chunk::<3>()?;
    quote_no_tail_kind(last_three)
        .or_else(|| nante_no_tail_kind(last_three))
        .map(|kind| (InsistentTail::QuoteNo(kind), 3))
}

fn tsutte_darou_tail(tokens: &[Token]) -> Option<(InsistentTail, usize)> {
    [4usize, 5].into_iter().find_map(|consumed| {
        let start = tokens.len().checked_sub(consumed)?;
        let [tsuu, te, no, darou, rest @ ..] = &tokens[start..] else {
            return None;
        };
        let matched = is_tsutte_pair(tsuu, te)
            && no.is_surface(pos::NOMINALIZING_PARTICLE, "ん")
            && darou.is_copula_volitional()
            && closes_tsutte_darou(rest);
        matched.then(|| {
            let polite = darou.has_desu_lemma();
            (InsistentTail::TsutteDarou { polite }, consumed)
        })
    })
}

fn is_tsutte_pair(tsuu: &Token, te: &Token) -> bool {
    let teru_form = tsuu.is_tsuu_aux()
        && tsuu.form == CForm::CONTINUATIVE_SOKUONBIN
        && te.is_lemma(pos::AUX_VERB, "てる")
        && te.surface.as_ref() == "て";
    teru_form
        || (tsuu.is_surface(pos::ADVERBIAL_PARTICLE, "つ")
            && te.is_tsuu_aux()
            && te.surface.as_ref() == "って")
}

fn closes_tsutte_darou(rest: &[Token]) -> bool {
    match rest {
        [] => true,
        [last] => {
            last.is_surface(pos::CONJUNCTIVE_PARTICLE, "が")
                || last.is_final_particle_of(SemClass::PquoteLightBLemma)
        }
        _ => false,
    }
}

fn is_light_after_n_da(token: &Token) -> bool {
    token.is_plain_final_particle(SemClass::PquoteLightCLemma)
}

fn tsuu_n_da_tail(tokens: &[Token]) -> Option<(InsistentTail, usize)> {
    let light = tokens.len() >= 4 && tokens.last().is_some_and(is_light_after_n_da);
    let [.., tsuu, no, da] = &tokens[..tokens.len() - usize::from(light)] else {
        return None;
    };
    let explanatory = is_tsuu_rentai(tsuu)
        && no.is_surface(pos::NOMINALIZING_PARTICLE, "ん")
        && da.is_da_aux();
    if !explanatory {
        return None;
    }
    if da.surface.as_ref() == "だ" {
        return Some((InsistentTail::QuoteNo(ir::quote_nda(light)), 3 + usize::from(light)));
    }
    let nnara = !light && da.surface.as_ref() == "なら" && da.form.is_plain(JaForm::Conditional);
    nnara.then_some((InsistentTail::TteNnara, 3))
}

fn tsuu_no_ka_tail(tokens: &[Token]) -> Option<(InsistentTail, usize)> {
    let [.., tsuu, no, ka] = tokens else {
        return None;
    };
    let asked = is_tsuu_rentai(tsuu)
        && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
        && ka.is_surface(pos::FINAL_PARTICLE, "か");
    asked.then(|| (InsistentTail::QuoteNo(ir::quote_no_ka(false)), 3))
}

fn closing_tsuu_tail(tokens: &[Token], is_sentence_final: bool) -> Option<(InsistentTail, usize)> {
    let [.., tte, last] = tokens else {
        return None;
    };
    if is_tte_or_tsuu(tte) && last.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") {
        return Some((InsistentTail::TteBa, 2));
    }
    let tsuu_no =
        is_sentence_final && is_tsuu_rentai(tte) && last.is_surface(pos::FINAL_PARTICLE, "の");
    tsuu_no.then_some((InsistentTail::TsuuNo, 2))
}

pub fn is_quote_tone(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE)
        && !token.has_wave_dash()
        && semantic_class::has_exact_lemma(token, SemClass::LightFinalParticle)
}

pub fn is_tte_or_tsuu(token: &Token) -> bool {
    token.is_tte_surface_quote()
}

pub fn request_quote_stem(
    stem: Stem,
    infl: &Inflection,
    input: &ChainInput<'_>,
    soft: bool,
) -> (Stem, Polarity) {
    if infl.polarity == Polarity::Negative {
        return (prohibit_stem(&stem), Polarity::Affirmative);
    }
    let control = input
        .content
        .last()
        .is_some_and(|verb| verb.is(pos::VERB) && semantic_class::has_sym(verb.lemma.sym(), SemClass::PcRequestControlVerb));
    if control || soft || stem.outer_is_progressive() {
        return (stem, infl.polarity);
    }
    let request = Stem::layered_regular(&stem, Layer::phrase(Join::A, " 달", PredKind::Action));
    (request, infl.polarity)
}

pub fn settle_te_prefix(prefix: &[Token], infl: Inflection) -> Inflection {
    let ends_voice_renyou = prefix.last().is_some_and(|last| {
        last.is_causative_aux()
            && last.form.is_plain(JaForm::Continuative)
    });
    if ends_voice_renyou && ir::has_relation(infl.ending, Rel::And) {
        return Inflection { ending: FrameEnding::DECLARATIVE.keep_marks(infl.ending), ..infl };
    }
    infl
}

pub fn ends_with_attempt_imperative(tokens: &[Token]) -> bool {
    let body = match tokens.split_last() {
        Some((last, rest)) if last.is_surface(pos::FINAL_PARTICLE, "よ") => rest,
        _ => tokens,
    };
    body.last().is_some_and(|t| t.is_lemma(pos::VERB, "見る") && t.form.is(JaForm::Imperative))
}
