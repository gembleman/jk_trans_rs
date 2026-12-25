use crate::token::pos;
use crate::ja_form::JaForm;
use crate::Token;
use crate::semantic_class::{self, SemClass};
use crate::transfer::bunsetsu::BunsetsuKind;
use crate::transfer::grammar::{ClauseSite, QuoteFollow, SentenceCues, ends_bare_after, predicate_chain};
use crate::transfer::ir::{self, FrameEnding};

pub fn darou_to_connective(
    ends_bare: bool,
    concessive_cue: bool,
    pair_follows: bool,
    quote_verb: bool,
    quote_after_break: bool,
) -> Option<FrameEnding> {
    let quote_follows = quote_verb || quote_after_break;
    if pair_follows || (concessive_cue && !quote_follows) {
        Some(ir::GUESS_EITHER)
    } else if concessive_cue && quote_follows {
        Some(ir::WONDER_VOLITIONAL)
    } else if quote_follows || ends_bare {
        Some(ir::GUESS_HAGO)
    } else {
        None
    }
}

fn comma_closed_concessive(ctx: &TailCtx<'_>, asking: bool) -> Option<FrameEnding> {
    (!asking && ctx.site.is_comma() && !ctx.darou.quote_verb).then_some(ir::GUESS_EITHER)
}

pub fn plain_guess_final(
    darou: &Token,
    sentence_final: bool,
    site: &ClauseSite,
    wh_in_clause: bool,
    darou_guess: bool,
) -> bool {
    let surface = darou.surface.as_ref();
    (surface == "だろう" || (surface == "でしょう" && darou_guess))
        && (sentence_final || site.is_closing_bracket_only())
        && !site.is_question_punct()
        && !site.punct.punct_run_has_question
        && (darou_guess || !site.punct.is_exclaim_punct)
        && !wh_in_clause
}

fn plain_guess_in_tail(darou: &Token, sentence_final: bool, ctx: &TailCtx<'_>) -> bool {
    plain_guess_final(darou, sentence_final, ctx.site, ctx.sentence.wh_scope_before, ctx.darou_guess)
}

fn cued_deshou_guess(darou: &Token, host: &DarouHost, ctx: &TailCtx<'_>) -> bool {
    !host.head_keeps_confirm
        && !host.head_asks
        && plain_guess_in_tail(darou, host.sentence_final, ctx)
}

pub fn literary_guess(darou: &Token, site: &ClauseSite, wh_in_clause: bool, wondering: bool) -> bool {
    darou.is_literary()
        && !site.is_question_punct()
        && !site.punct.punct_run_has_question
        && !wh_in_clause
        && !wondering
}

fn guess_confirm_final(darou: &Token, host: &DarouHost, ctx: &TailCtx<'_>) -> bool {
    semantic_class::has_sym(darou.surface.sym(), SemClass::DarouDeshouSurface)
        && (host.sentence_final || ctx.site.is_closing_bracket_only())
        && !ctx.site.is_question_punct()
        && !ctx.site.punct.punct_run_has_question
        && !ctx.sentence.wh_scope_before
        && !ctx.darou.wondering
        && !host.head_asks
        && !host.head_keeps_confirm
}

fn is_polite_self_question(darou: &Token, host: &DarouHost, ctx: &TailCtx<'_>) -> bool {
    darou.surface.as_ref() == "でしょう"
        && ctx.sentence.wh_scope_before
        && (host.sentence_final || ctx.site.is_closing_bracket_only())
}

fn is_yo(token: &Token) -> bool {
    token.is_lemma(pos::FINAL_PARTICLE, "よ")
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DarouQuoteSite {
    pub wondering: bool,
    pub sentence_final: bool,
    pub comma: bool,
    pub next_kind: Option<BunsetsuKind>,
    pub quote_verb: bool,
    pub clause_follows: bool,
    pub concessive_next: bool,
    pub say_next: bool,
    pub suppose_next: bool,
    pub formal_next: bool,
    pub quote_after_break: bool,
}

pub fn darou_quote_widened(tail: &[Token], site: DarouQuoteSite) -> Option<FrameEnding> {
    let is_light = |t: &Token| t.is_plain_final_particle(SemClass::FinalNaYoNeLemma);
    let is_to = |t: &Token| t.is_enumeration_to();
    let is_tte = |t: &Token| {
        t.is_tte_surface_quote()
    };
    if site.concessive_next {
        return None;
    }
    let (asked, rest) = match tail {
        [ka, rest @ ..] if is_ka_final_lemma_without_wave_mark(ka) => (true, rest),
        _ => (false, tail),
    };
    let wondering = site.wondering || asked;
    let rest = match rest {
        [light, rest @ ..] if is_light(light) && !rest.is_empty() => rest,
        _ => rest,
    };
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        To,
        ToTopic,
        ToAlso,
        Tte,
        Nante,
    }
    let mark = match rest {
        [to] if is_to(to) => Mark::To,
        [to, wa] if is_to(to) && wa.is_lemma(pos::BINDING_PARTICLE, "は") => Mark::ToTopic,
        [to, mo] if is_to(to) && mo.is_surface(pos::BINDING_PARTICLE, "も") => Mark::ToAlso,
        [tte] if is_tte(tte) => Mark::Tte,
        [tte, light] if is_tte(tte) && is_light(light) && (site.sentence_final || site.comma) => Mark::Tte,
        [nante] if nante.is_nante_particle() => Mark::Nante,
        _ => return None,
    };
    let predicate_follows = matches!(site.next_kind, Some(BunsetsuKind::Predicate));
    let closed = ends_bare_after(site.next_kind, site.comma)
        || (site.next_kind == Some(BunsetsuKind::Symbol) && site.quote_after_break);
    let context_ok = match mark {
        Mark::To | Mark::ToTopic | Mark::ToAlso => {
            site.quote_verb
                || closed
                || site.clause_follows
                || (wondering && matches!(site.next_kind, Some(BunsetsuKind::Predicate | BunsetsuKind::Nominal)))
        }
        Mark::Tte => {
            wondering
                || site.sentence_final
                || site.comma
                || site.quote_verb
                || site.clause_follows
                || site.next_kind == Some(BunsetsuKind::Symbol)
                || site.formal_next
        }
        Mark::Nante => wondering && (predicate_follows || site.clause_follows),
    };
    if !context_ok {
        return None;
    }
    let ending = if wondering {
        match mark {
            Mark::To | Mark::Tte | Mark::Nante => ir::WONDER_VOLITIONAL,
            Mark::ToTopic => ir::WONDER_VOLITIONAL_TOPIC,
            Mark::ToAlso => ir::WONDER_VOLITIONAL_ALSO,
        }
    } else if mark == Mark::Tte && site.formal_next {
        ir::GUESS_ADNOMINAL
    } else {
        match mark {
            Mark::To | Mark::Tte => ir::GUESS_QUOTE,
            Mark::ToTopic => ir::GUESS_QUOTE_TOPIC,
            Mark::ToAlso => ir::GUESS_QUOTE_ALSO,
            Mark::Nante => return None,
        }
    };
    Some(ending)
}

fn is_short_deshou_surface(surface: &str) -> bool {
    surface.strip_prefix("でしょ").is_some_and(|rest| rest.chars().all(|c| c == 'ー'))
}

pub fn is_short_deshou(token: &Token) -> bool {
    (token.is_desu_aux() && token.form.is(JaForm::Volitional)
        || token.is(pos::FINAL_PARTICLE) && token.lemma.as_ref() == "でしょ")
        && is_short_deshou_surface(token.surface.as_ref())
}

pub fn darou_widened_tail(
    darou: &Token,
    tail: &[Token],
    sentence_final: bool,
    exclaim: bool,
    comma_follows: bool,
    to_ok: bool,
    tte_ok: bool,
) -> Option<(FrameEnding, bool)> {
    let polite = darou.has_desu_lemma();
    let is_ne_na = |t: &Token| {
        let light = semantic_class::has_exact_lemma(t, SemClass::NeNaFinalLemma);
        t.is(pos::FINAL_PARTICLE) && light && !t.has_wave_dash()
    };
    let finals_ok = |more: &[Token]| {
        more.is_empty()
            || (sentence_final && predicate_chain::trailing_final_particles_only(more))
    };
    let is_ga_kedo = |t: &Token| {
        t.is_surface(pos::CONJUNCTIVE_PARTICLE, "が") || t.is_lemma(pos::CONJUNCTIVE_PARTICLE, "けれど")
    };
    let is_tte = |t: &Token| {
        t.is_tte_surface_quote()
    };
    match tail {
        [ka] if is_ka_final_lemma_without_wave_mark(ka) => Some((FrameEnding::WONDER, polite)),
        [ka, ne] if is_ka_final_lemma_without_wave_mark(ka) && is_ne_na(ne) && sentence_final => {
            Some((FrameEnding::WONDER, polite))
        }
        [ne] if is_ne_na(ne) => Some((FrameEnding::CONFIRM, polite)),
        [yo] if yo.is_lemma(pos::FINAL_PARTICLE, "よ") && sentence_final => {
            Some((FrameEnding::CONFIRM, polite))
        }
        [ga, more @ ..]
            if ga.is_surface(pos::CONJUNCTIVE_PARTICLE, "が")
                && !is_short_deshou(darou)
                && sentence_final
                && (matches!(more, [yo] if yo.is_lemma(pos::FINAL_PARTICLE, "よ"))
                    || (exclaim && more.is_empty())) =>
        {
            Some((FrameEnding::REMINDER, polite))
        }
        [conj, more @ ..] if is_ga_kedo(conj) && !is_short_deshou(darou) && finals_ok(more) => {
            Some((ir::GUESS_CONCESSIVE, false))
        }
        [shi, more @ ..] if shi.is_surface(pos::CONJUNCTIVE_PARTICLE, "し") && finals_ok(more) => {
            Some((ir::GUESS_AND, false))
        }
        [kara, more @ ..] if kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から") && finals_ok(more) => {
            if sentence_final {
                Some((ir::finalize(ir::GUESS_REASON), polite))
            } else {
                Some((ir::GUESS_REASON, false))
            }
        }
        [to] if to.is_surface(pos::CASE_PARTICLE, "と") && to_ok && !comma_follows => {
            Some((ir::GUESS_QUOTE, false))
        }
        [to, wa]
            if to_ok && to.is_surface(pos::CASE_PARTICLE, "と") && wa.is_lemma(pos::BINDING_PARTICLE, "は") =>
        {
            Some((ir::GUESS_QUOTE_TOPIC, false))
        }
        [tte] if tte_ok && is_tte(tte) => Some((ir::GUESS_QUOTE, false)),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub struct DarouSite {
    pub sentence_final: bool,
    pub comma: bool,
    pub question: bool,
    pub remind: bool,
}

pub fn darou_noun_tail(
    da: &Token,
    tail: &[Token],
    site: DarouSite,
) -> Option<(usize, Option<FrameEnding>, bool)> {
    if !da.is_copula_volitional() {
        return None;
    }
    let polite = da.has_desu_lemma();
    let DarouSite { sentence_final, comma, question, remind } = site;
    let surface = da.surface.as_ref();
    match tail {
        [] if sentence_final || comma => Some(match surface {
            "だろ" => (0, Some(FrameEnding::CONFIRM), false),
            "だろう" if question => (0, Some(FrameEnding::CONFIRM), false),
            "でしょ" if remind => (0, Some(FrameEnding::REMINDER), false),
            "でしょう" if question && remind => (0, Some(FrameEnding::REMINDER), true),
            _ => (0, None, polite),
        }),
        [t] if is_ka_final_lemma_without_wave_mark(t) => {
            Some((1, Some(FrameEnding::WONDER), polite))
        }
        [t] if t.is_plain_final_particle(SemClass::NeNaFinalLemma) => {
            Some((1, None, polite))
        }
        [t] if t.is_surface(pos::CONJUNCTIVE_PARTICLE, "が") && sentence_final && remind => {
            Some((1, Some(FrameEnding::REMINDER), polite))
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub struct TailCtx<'a> {
    pub site: &'a ClauseSite,
    pub sentence: &'a SentenceCues,
    pub quote: &'a QuoteFollow<'a>,
    pub darou: DarouQuoteSite,
    pub next_is_reaction: bool,
    pub reaction_after_ellipsis: bool,
    pub next_is_speech: bool,
    pub thought_follows: bool,
    pub darou_guess: bool,
}

impl TailCtx<'_> {
    fn asks_degree(&self, darou: &Token) -> bool {
        self.sentence.degree_scope_before
            && semantic_class::has_sym(darou.surface.sym(), SemClass::DarouDeshouSurface)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DarouPlace {
    Head,
    Explanation { past: bool },
    CopulaPast,
    CopulaNegative,
}

#[derive(Clone, Copy)]
pub struct DarouHost {
    pub place: DarouPlace,
    pub sentence_final: bool,
    pub head_asks: bool,
    pub head_keeps_confirm: bool,
    pub polite_base: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct DarouTail {
    pub consumed: usize,
    pub ending: FrameEnding,
    pub polite: bool,
}

pub fn is_ka_final_lemma_without_wave_mark(token: &Token) -> bool {
    token.is_lemma(pos::FINAL_PARTICLE, "か") && !token.has_wave_dash()
}

pub fn is_ne_na(token: &Token) -> bool {
    token.is_plain_final_particle(SemClass::NeNaFinalLemma)
}

fn tomo_at_clause_end(darou: &Token, sentence_final: bool, site: &ClauseSite) -> bool {
    if darou.has_desu_lemma() {
        sentence_final || site.is_comma()
    } else {
        site.kind().is_some() && site.is_terminal_punct() && !site.punct.ellipsis_only_next
    }
}

fn widened(darou: &Token, tail: &[Token], host: &DarouHost, ctx: &TailCtx<'_>) -> Option<(FrameEnding, bool)> {
    if let [tte] = tail
        && tte.is_tsuu_aux()
        && tte.is_tte_surface_quote()
        && tte.form.is_plain(JaForm::Adnominal)
        && !host.sentence_final
    {
        return Some((ir::GUESS_ADNOMINAL, false));
    }
    let reaction_follows = ctx.next_is_reaction || ctx.reaction_after_ellipsis;
    let sentence_final = host.sentence_final || ctx.site.is_closing_bracket_only();
    let to_ok = !ctx.sentence.wh_before && (ctx.thought_follows || ctx.site.is_final_or_symbol());
    let tte_ok = !ctx.sentence.wh_before
        && (sentence_final
            || ctx.site.is_comma()
            || ctx.next_is_speech
            || ctx.thought_follows
            || ctx.quote.tte_clause_follows());
    darou_widened_tail(darou, tail, sentence_final, reaction_follows, ctx.site.is_comma(), to_ok, tte_ok)
}

pub fn darou_tail(darou: &Token, tail: &[Token], host: &DarouHost, ctx: &TailCtx<'_>) -> Option<DarouTail> {
    match host.place {
        DarouPlace::Head => Some(head_tail(darou, tail, host, ctx)),
        _ if !darou.is_copula_volitional() => None,
        DarouPlace::Explanation { past } => explanation_tail(darou, tail, past, host, ctx),
        DarouPlace::CopulaPast => past_tail(darou, tail, host, ctx),
        DarouPlace::CopulaNegative => negative_tail(darou, tail, host, ctx),
    }
}

fn head_tail(darou: &Token, tail: &[Token], host: &DarouHost, ctx: &TailCtx<'_>) -> DarouTail {
    let head = HeadDarou { darou, tail, host, ctx, short: is_short_deshou(darou) };
    head.conjunctive_tail()
        .or_else(|| head.thought_quote_tail())
        .or_else(|| head.contrast_ni_tail())
        .or_else(|| head.to_connective_tail())
        .or_else(|| head.asked_quote_tail())
        .or_else(|| head.question_ka_tail())
        .or_else(|| head.na_quote_tail())
        .or_else(|| head.noted_quote_tail())
        .or_else(|| head.confirming_particle_tail())
        .or_else(|| head.reminder_tail())
        .or_else(|| head.widened_reading())
        .unwrap_or_else(|| head.bare_reading())
}

impl DarouTail {
    fn new(consumed: usize, ending: FrameEnding, polite: bool) -> Self {
        DarouTail { consumed, ending, polite }
    }
}

struct HeadDarou<'a> {
    darou: &'a Token,
    tail: &'a [Token],
    host: &'a DarouHost,
    ctx: &'a TailCtx<'a>,
    short: bool,
}

impl HeadDarou<'_> {
    fn asking(&self) -> bool {
        self.ctx.darou.wondering || self.host.head_asks
    }

    fn conjunctive_tail(&self) -> Option<DarouTail> {
        let [conj] = self.tail else {
            return None;
        };
        self.kedo_ga_tail(conj)
            .or_else(|| self.tomo_tail(conj))
            .or_else(|| self.kara_shi_tail(conj))
    }

    fn kedo_ga_tail(&self, conj: &Token) -> Option<DarouTail> {
        let concessive = conj.is(pos::CONJUNCTIVE_PARTICLE)
            && semantic_class::has_exact_lemma(conj, SemClass::KeredoGaLemma)
            && !self.short;
        if !concessive {
            return None;
        }
        let is_ga = conj.lemma.as_ref() == "が";
        let (ending, polite) = if is_ga && self.host.sentence_final {
            (FrameEnding::REMINDER, self.host.polite_base)
        } else if is_ga && self.ctx.sentence.concessive_cue {
            (ir::GUESS_EITHER, false)
        } else {
            (ir::GUESS_CONCESSIVE, false)
        };
        Some(DarouTail::new(1, ending, polite))
    }

    fn tomo_tail(&self, tomo: &Token) -> Option<DarouTail> {
        let matched = tomo.is_surface(pos::CONJUNCTIVE_PARTICLE, "とも")
            && tomo_at_clause_end(self.darou, self.host.sentence_final, self.ctx.site)
            && !self.short;
        matched.then(|| DarouTail::new(1, ir::finalize(ir::GO_MALGO), self.host.polite_base))
    }

    fn kara_shi_tail(&self, conj: &Token) -> Option<DarouTail> {
        let reason = conj.is(pos::CONJUNCTIVE_PARTICLE)
            && semantic_class::has_exact_lemma(conj, SemClass::KaraShiLemma);
        if !reason {
            return None;
        }
        Some(if conj.lemma.as_ref() == "し" {
            DarouTail::new(1, ir::GUESS_AND, false)
        } else if self.host.sentence_final {
            DarouTail::new(1, ir::finalize(ir::GUESS_REASON), self.host.polite_base)
        } else {
            DarouTail::new(1, ir::GUESS_REASON, false)
        })
    }

    fn thought_quote_tail(&self) -> Option<DarouTail> {
        let [to, rest @ ..] = self.tail else {
            return None;
        };
        let quoted_thought = to.is_surface(pos::CASE_PARTICLE, "と")
            && (rest.is_empty()
                || matches!(rest, [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も")))
            && self.ctx.thought_follows
            && !self.ctx.darou.wondering;
        if !quoted_thought {
            return None;
        }
        let ending = if self.tail.len() == 2 { ir::GUESS_QUOTE_ALSO } else { ir::GUESS_QUOTE };
        Some(DarouTail::new(self.tail.len(), ending, false))
    }

    fn contrast_ni_tail(&self) -> Option<DarouTail> {
        let [ni] = self.tail else {
            return None;
        };
        let deshou = self.darou.surface.sym();
        let contrast = semantic_class::has_sym(deshou, SemClass::DarouDeshouSurface)
            && ni.is(pos::PARTICLE)
            && ni.surface.as_ref() == "に";
        contrast.then(|| DarouTail::new(1, ir::GUESS_CONTRAST, false))
    }

    fn concedes_unquoted(&self) -> bool {
        let darou = &self.ctx.darou;
        matches!(darou.next_kind, Some(BunsetsuKind::Predicate | BunsetsuKind::Nominal))
            && !darou.quote_verb
            && !darou.formal_next
            && !darou.sentence_final
            && !self.ctx.next_is_speech
            && !self.ctx.thought_follows
            && !self.asking()
    }

    fn to_connective_tail(&self) -> Option<DarouTail> {
        let [to] = self.tail else {
            return None;
        };
        let quoting = to.is_surface(pos::CASE_PARTICLE, "と")
            && semantic_class::has_sym(self.darou.surface.sym(), SemClass::DarouDeshouSurface);
        if !quoting {
            return None;
        }
        let ctx = self.ctx;
        if ctx.darou.suppose_next && !ctx.sentence.wh_before && !ctx.quote.darou_pair_follows() {
            return Some(DarouTail::new(1, ir::GUESS_QUOTE, false));
        }
        darou_to_connective(
            ctx.site.ends_bare(),
            ctx.sentence.concessive_cue || ctx.darou.concessive_next || self.concedes_unquoted(),
            ctx.quote.darou_pair_follows(),
            ctx.quote.darou_quote_verb() || ctx.darou.say_next,
            ctx.quote.quote_after_break(),
        )
        .or_else(|| comma_closed_concessive(ctx, self.asking()))
        .map(|connective| DarouTail::new(1, connective, false))
    }

    fn asked_quote_tail(&self) -> Option<DarouTail> {
        let asking = self.asking();
        let site = DarouQuoteSite {
            wondering: asking,
            sentence_final: self.host.sentence_final || self.ctx.site.is_closing_bracket_only(),
            ..self.ctx.darou
        };
        let asks_or_ka =
            asking || self.tail.first().is_some_and(is_ka_final_lemma_without_wave_mark);
        let ending = darou_quote_widened(self.tail, site).filter(|_| asks_or_ka)?;
        Some(DarouTail::new(self.tail.len(), ending, false))
    }

    fn question_ka_tail(&self) -> Option<DarouTail> {
        let [ka, rest @ ..] = self.tail else {
            return None;
        };
        if !is_ka_final_lemma_without_wave_mark(ka) {
            return None;
        }
        let takes_ne = matches!(rest, [ne] if is_ne_na(ne)) && self.host.sentence_final;
        let consumed = if takes_ne { 2 } else { 1 };
        Some(DarouTail::new(consumed, FrameEnding::WONDER, self.host.polite_base))
    }

    fn na_quote_tail(&self) -> Option<DarouTail> {
        let [na, tte] = self.tail else {
            return None;
        };
        let quoted = is_ne_na(na)
            && tte.is_tte_surface_quote()
            && (self.host.sentence_final
                || self.ctx.site.is_comma()
                || self.ctx.next_is_speech
                || self.ctx.thought_follows
                || self.ctx.quote.tte_clause_follows());
        let ending = if self.asking() { ir::WONDER_GEOL } else { ir::GUESS_QUOTE };
        quoted.then(|| DarouTail::new(2, ending, false))
    }

    fn noted_quote_tail(&self) -> Option<DarouTail> {
        let [ne, quote] = self.tail else {
            return None;
        };
        if !is_ne_na(ne) || self.asking() || self.ctx.sentence.wh_before {
            return None;
        }
        let ctx = self.ctx;
        let thought = quote.is_surface(pos::CASE_PARTICLE, "と")
            && (ctx.thought_follows || ctx.site.is_final_or_symbol());
        let tte = quote.is_tte_surface_quote()
            && (self.host.sentence_final
                || ctx.site.is_comma()
                || ctx.next_is_speech
                || ctx.thought_follows
                || ctx.quote.tte_clause_follows());
        (thought || tte).then(|| DarouTail::new(2, ir::GUESS_HAGO, false))
    }

    fn confirming_particle_tail(&self) -> Option<DarouTail> {
        if let [light] = self.tail
            && (is_ne_na(light) || is_yo(light))
            && guess_confirm_final(self.darou, self.host, self.ctx)
        {
            return Some(DarouTail::new(1, FrameEnding::COPULA_GUESS, self.host.polite_base));
        }
        self.tail
            .first()
            .is_some_and(is_ne_na)
            .then(|| DarouTail::new(1, FrameEnding::CONFIRM, self.host.polite_base))
    }

    fn reminder_tail(&self) -> Option<DarouTail> {
        if self.ctx.sentence.wh_before {
            return None;
        }
        if self.short {
            let takes_ga =
                matches!(self.tail, [ga] if ga.is_surface(pos::CONJUNCTIVE_PARTICLE, "が"))
                && self.host.sentence_final;
            return Some(DarouTail::new(usize::from(takes_ga), FrameEnding::REMINDER, false));
        }
        let asked_deshou =
            self.darou.surface.as_ref() == "でしょう" && self.ctx.site.is_question_punct();
        asked_deshou.then(|| DarouTail::new(0, FrameEnding::REMINDER, self.host.polite_base))
    }

    fn widened_reading(&self) -> Option<DarouTail> {
        widened(self.darou, self.tail, self.host, self.ctx)
            .map(|(ending, polite)| DarouTail::new(self.tail.len(), ending, polite))
    }

    fn bare_reading(&self) -> DarouTail {
        let guess = self.tail.is_empty()
            && !self.host.head_keeps_confirm
            && !self.host.head_asks
            && (plain_guess_in_tail(self.darou, self.host.sentence_final, self.ctx)
                || literary_guess(
                    self.darou,
                    self.ctx.site,
                    self.ctx.sentence.wh_scope_before,
                    self.ctx.darou.wondering,
                ));
        let ending = if guess {
            FrameEnding::GUESS_WILL_FINAL
        } else if self.tail.is_empty() && self.ctx.asks_degree(self.darou) {
            FrameEnding::WONDER
        } else {
            FrameEnding::CONFIRM
        };
        DarouTail::new(0, ending, self.host.polite_base)
    }
}

fn explanation_tail(
    darou: &Token,
    tail: &[Token],
    past: bool,
    host: &DarouHost,
    ctx: &TailCtx<'_>,
) -> Option<DarouTail> {
    let wondering = ctx.sentence.wh_before || host.head_asks;
    let polite = darou.has_desu_lemma();
    let sentence_final = host.sentence_final;
    let quote_ok = |t: &Token| {
        (t.is_surface(pos::CASE_PARTICLE, "と")
            && (ctx.thought_follows
                || ctx.site.is_final_or_symbol()
                || (ctx.site.kind() == Some(BunsetsuKind::Predicate) && ctx.quote.licenses_tte_quote())))
            || ((t.is_tte_surface_quote())
                && (sentence_final
                    || ctx.site.is_comma()
                    || ctx.next_is_speech
                    || ctx.thought_follows
                    || ctx.quote.tte_clause_follows()))
    };
    let quote_conn = if wondering { ir::WONDER_GEOL } else { ir::GUESS_QUOTE };
    let asking = ctx.darou.wondering || host.head_asks;
    let site = DarouQuoteSite {
        wondering: asking,
        sentence_final: sentence_final || ctx.site.is_closing_bracket_only(),
        ..ctx.darou
    };
    let all = |(ending, polite): (FrameEnding, bool)| DarouTail { consumed: tail.len(), ending, polite };
    let quote_widened = || darou_quote_widened(tail, site).map(|ending| (ending, false));
    let guesses = !wondering && guess_confirm_final(darou, host, ctx);
    let found = match tail {
        [] if (asking || ctx.asks_degree(darou))
            && (sentence_final || ctx.site.is_comma() || ctx.site.is_closing_bracket_only()) =>
        {
            (FrameEnding::WONDER, polite)
        }
        [] if guesses => (FrameEnding::COPULA_GUESS, polite),
        [] if is_polite_self_question(darou, host, ctx) => (FrameEnding::WONDER, polite),
        [] => (FrameEnding::CONFIRM, polite),
        [light] if guesses && (is_ne_na(light) || is_yo(light)) => (FrameEnding::COPULA_GUESS, polite),
        [ne] if is_ne_na(ne) => {
            let ending = match (wondering, past) {
                (false, _) => FrameEnding::CONFIRM,
                (true, true) => FrameEnding::WONDER,
                (true, false) => FrameEnding::WONDER_GEOL,
            };
            (ending, polite)
        }
        [kedo, more @ ..]
            if !past
                && kedo.is_lemma(pos::CONJUNCTIVE_PARTICLE, "けれど")
                && !is_short_deshou(darou)
                && (more.is_empty() || (sentence_final && predicate_chain::trailing_final_particles_only(more))) =>
        {
            (ir::GUESS_CONCESSIVE, false)
        }
        [ga] if !past && sentence_final && ga.is_surface(pos::CONJUNCTIVE_PARTICLE, "が") => (FrameEnding::REMINDER, polite),
        [q] if !past && quote_ok(q) => (quote_conn, false),
        [ne, q] if !past && is_ne_na(ne) && quote_ok(q) => (quote_conn, false),
        _ if !wondering => widened(darou, tail, host, ctx).or_else(quote_widened)?,
        _ => quote_widened()?,
    };
    Some(all(found))
}

fn past_tail(darou: &Token, tail: &[Token], host: &DarouHost, ctx: &TailCtx<'_>) -> Option<DarouTail> {
    let is_de = darou.is_desu_aux();
    let is_full = darou.surface.as_ref() == "でしょう";
    let take = |consumed: usize, ending: FrameEnding, polite: bool| Some(DarouTail { consumed, ending, polite });
    match tail {
        [] if ctx.asks_degree(darou) => take(0, FrameEnding::WONDER, is_full || host.polite_base),
        [] if !is_de => {
            let short = darou.surface.as_ref() == "だろ" && !ctx.sentence.wh_before;
            let ending = if short {
                FrameEnding::REMINDER
            } else if plain_guess_in_tail(darou, host.sentence_final, ctx) {
                FrameEnding::GUESS_WILL_FINAL
            } else {
                FrameEnding::CONFIRM
            };
            take(0, ending, host.polite_base)
        }
        [] if cued_deshou_guess(darou, host, ctx) => {
            take(0, FrameEnding::GUESS_WILL_FINAL, is_full)
        }
        [] => take(0, FrameEnding::REMINDER, is_full),
        [ka] if is_ka_final_lemma_without_wave_mark(ka) => take(1, FrameEnding::WONDER, is_de),
        [ne] if is_ne_na(ne) => take(1, FrameEnding::COPULA_GUESS, is_de),
        [yo] if is_yo(yo) && guess_confirm_final(darou, host, ctx) => take(1, FrameEnding::COPULA_GUESS, is_de),
        [ni] if ni.is(pos::PARTICLE) && ni.surface.as_ref() == "に" => take(1, ir::GUESS_CONTRAST, false),
        rest => widened(darou, rest, host, ctx).and_then(|(ending, polite)| take(rest.len(), ending, polite)),
    }
}

fn is_negative_plain_tail(rest: &[Token], sentence_final: bool) -> bool {
    match rest {
        [] => true,
        [t] => is_ka_final_lemma_without_wave_mark(t) || is_ne_na(t)
            || (t.is_surface(pos::CONJUNCTIVE_PARTICLE, "が") && sentence_final),
        _ => false,
    }
}

fn negative_tail(darou: &Token, rest: &[Token], host: &DarouHost, ctx: &TailCtx<'_>) -> Option<DarouTail> {
    let sentence_final = host.sentence_final;
    let is_deshou = darou.is_desu_aux();
    let surface = darou.surface.as_ref();
    let take = |ending: FrameEnding, polite: bool| Some(DarouTail { consumed: rest.len(), ending, polite });
    match rest {
        [ni] if semantic_class::has(surface, SemClass::DarouDeshouSurface)
            && ni.is(pos::PARTICLE)
            && ni.surface.as_ref() == "に" => {
            take(ir::GUESS_CONTRAST, false)
        }
        [to] if surface == "だろう"
            && to.is(pos::PARTICLE)
            && to.surface.as_ref() == "と"
            && let Some(conn) = darou_to_connective(
                ctx.site.ends_bare(),
                ctx.sentence.concessive_cue,
                ctx.quote.darou_pair_follows(),
                ctx.quote.darou_quote_verb() || ctx.darou.say_next,
                ctx.quote.quote_after_break(),
            )
            .or_else(|| comma_closed_concessive(ctx, ctx.darou.wondering || host.head_asks)) =>
        {
            take(conn, false)
        }
        [ka] if is_deshou && is_ka_final_lemma_without_wave_mark(ka) =>
            take(FrameEnding::WONDER, true),
        [] if is_deshou && cued_deshou_guess(darou, host, ctx) => {
            take(FrameEnding::GUESS_WILL_FINAL, surface == "でしょう")
        }
        [] if is_deshou => take(FrameEnding::REMINDER, surface == "でしょう"),
        [ne] if is_ne_na(ne) => take(FrameEnding::COPULA_GUESS, darou.has_desu_lemma()),
        rest if darou.is_da_aux() && is_negative_plain_tail(rest, sentence_final) => {
            let is_ga = matches!(rest, [t] if t.is_surface(pos::CONJUNCTIVE_PARTICLE, "が"));
            let short_or_question = rest.is_empty() && (surface == "だろ" || ctx.site.is_question_punct());
            let ending = match rest {
                [t] if is_ka_final_lemma_without_wave_mark(t) => FrameEnding::WONDER,
                _ if (is_ga || short_or_question) && !ctx.sentence.wh_before => FrameEnding::REMINDER,
                [] if plain_guess_in_tail(darou, sentence_final, ctx) => {
                    FrameEnding::GUESS_WILL_FINAL
                }
                _ => FrameEnding::CONFIRM,
            };
            take(ending, host.polite_base)
        }
        rest => widened(darou, rest, host, ctx).and_then(|(ending, polite)| take(ending, polite)),
    }
}
