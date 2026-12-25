use crate::token::{CopulaForm, joined_surface, pos};
use crate::ja_form::JaForm;
use super::*;
use crate::transfer::carry_log::CarrySite;
use crate::transfer::inflection::Inflection;
use crate::transfer::ir::FrameEnding;
use crate::transfer::grammar::nominal_chain::{
    NominalTail, ParticleKind, QuoteNextContext, interpret_function_part, is_dearu_pair,
};
use crate::transfer::normalize::NormalizedSpan;
use crate::transfer::table_eval::static_tables::{
    CommaBackchannelRowIn, CommaJoinedRowIn, ORPHAN_COMMA_BACKCHANNEL_REF, ORPHAN_COMMA_JOINED_REF,
};
use jk_trans_rules_ir::generate_schema::{NoChainAsk, OrphanSiteCond};

pub(in crate::transfer) fn orphan_comma_translation(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    next_kind: Option<BunsetsuKind>,
    comma_previous: Option<CommaPrevious>,
    tail_follows: bool,
    quote_verb_in_reach: bool,
) -> Option<OrphanComma> {
    let site = CommaSite::new(
        origins, tokens, segment, next_kind, comma_previous, tail_follows, quote_verb_in_reach,
    );
    if let Some(orphan) = comma_tte_marks(&site) {
        return Some(orphan);
    }
    if let Some(orphan) = comma_toka_and_tte_host(&site) {
        return Some(orphan);
    }
    if !site.after_comma && !site.after_ellipsis && !site.sentence_start {
        return None;
    }
    if let Some(orphan) = comma_sentence_start_idioms(&site) {
        return Some(orphan);
    }
    if let Some(orphan) = comma_orphan_da_forms(&site) {
        return Some(orphan);
    }
    if let Some(orphan) = comma_orphan_no_chain(&site) {
        return Some(orphan);
    }
    if let Some(orphan) = comma_nominal_host(&site) {
        return Some(orphan);
    }
    if let Some(orphan) = comma_wonder_tails(&site) {
        return Some(orphan);
    }
    if let Some(orphan) = comma_after_stop(&site) {
        return Some(orphan);
    }
    if site.after_ellipsis {
        return None;
    }
    if let Some(orphan) = comma_after_comma(&site) {
        return Some(orphan);
    }
    comma_sentence_start_backchannel(&site)
}

#[derive(Clone, Copy)]
struct CommaSite<'a> {
    origins: Origins<'a>,
    tokens: &'a [Token],
    segment: &'a Bunsetsu,
    next_kind: Option<BunsetsuKind>,
    comma_previous: Option<CommaPrevious>,
    tail_follows: bool,
    quote_verb_in_reach: bool,
    start: usize,
    previous: Option<&'a Token>,
    after_comma: bool,
    sentence_start: bool,
    after_ellipsis: bool,
    quote_start: bool,
    span: &'a [Token],
    next: Option<&'a Token>,
    next_is_break: bool,
    asks: bool,
    after_dots: bool,
    after_stop: bool,
    interjection_before: bool,
    before_previous: Option<&'a Token>,
}

impl<'a> CommaSite<'a> {
    fn new(
        origins: Origins<'a>,
        tokens: &'a [Token],
        segment: &'a Bunsetsu,
        next_kind: Option<BunsetsuKind>,
        comma_previous: Option<CommaPrevious>,
        tail_follows: bool,
        quote_verb_in_reach: bool,
    ) -> Self {
        let neighbours = Neighbours::around(tokens, &segment.span);
        let (start, previous, next) = (segment.span.start, neighbours.previous, neighbours.next);
        let after_comma = neighbours.after_comma();
        let sentence_start = previous
            .is_none_or(|previous| previous.is(pos::PERIOD) || previous.is(pos::BRACKET_OPEN));
        let after_ellipsis = previous.is_some_and(|previous| {
            previous.is(pos::SUPPLEMENTARY_SYMBOL)
                && !origins.token_cue(tokens, start - 1, TokenCue::Vacant)
                && is_ellipsis_run(&previous.surface)
        });
        let quote_start = previous.is_none_or(|previous| previous.is(pos::PERIOD));
        let after_dots = neighbours.after_two_dots();
        let interjection_before = !after_comma
            || comma_previous.is_some_and(|before| {
                matches!(before.kind, BunsetsuKind::Independent | BunsetsuKind::Adverbial)
            });
        Self {
            origins,
            tokens,
            segment,
            next_kind,
            comma_previous,
            tail_follows,
            quote_verb_in_reach,
            start,
            previous,
            after_comma,
            sentence_start,
            after_ellipsis,
            quote_start,
            span: bunsetsu::span_tokens(tokens, &segment.span),
            next,
            next_is_break: neighbours.next_is_punctuation(),
            asks: next.is_some_and(|mark| mark.is_question_mark()),
            after_dots,
            after_stop: sentence_start && previous.is_some() && !after_dots,
            interjection_before,
            before_previous: neighbours.before_previous,
        }
    }
}

const TTE_BEFORE_INTERROGATIVE: (&str, &str) = ("이라는 게", "라는 게");

enum QuotedNextReading {
    NamesNoun,
    TopicQuestion,
    QuoteParticle,
}

fn interrogative_head_follows(tokens: &[Token], end: usize) -> bool {
    tokens.get(end).is_some_and(grammar::is_interrogative_word)
        && !tokens.get(end + 1).is_some_and(|after| after.is(pos::NOUN))
}

fn adverbial_head(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL) || token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
}

impl CommaSite<'_> {
    fn after_ellipsis_or_dots(&self) -> bool {
        self.after_ellipsis || self.after_dots
    }

    fn after_pause_mark(&self) -> bool {
        self.after_comma || self.after_ellipsis_or_dots()
    }

    fn after_pause_mark_or_stop(&self) -> bool {
        self.after_pause_mark() || self.after_stop
    }

    fn before_previous_is(&self, surface: &str) -> bool {
        self.before_previous.is_some_and(|before| before.surface.as_ref() == surface)
    }

    fn quoted_next_reading(&self) -> QuotedNextReading {
        match self.next {
            Some(next) if is_quote_modified_noun(next) => QuotedNextReading::NamesNoun,
            _ if self.quote_verb_in_reach => QuotedNextReading::QuoteParticle,
            _ if interrogative_head_follows(self.tokens, self.segment.span.end) => {
                QuotedNextReading::TopicQuestion
            }
            Some(next) if adverbial_head(next) => QuotedNextReading::QuoteParticle,
            _ => QuotedNextReading::NamesNoun,
        }
    }

    fn quote_verb_follows(&self) -> bool {
        self.quote_verb_in_reach
            || self.next.is_some_and(|verb| {
                self.next_kind == Some(BunsetsuKind::Predicate)
                    && verb.is(pos::VERB)
                    && grammar::predicate_chain::takes_tte_quote(verb)
            })
    }

    fn quote_particle(&self) -> OrphanComma {
        let noun_host = self.comma_previous.is_some_and(|before| before.plain_noun);
        if noun_host && self.quote_verb_follows() {
            OrphanComma::Josa("이라고", "라고")
        } else if say_ka_closes_sentence(self.tokens, self.segment.span.end) {
            OrphanComma::quote_josa()
        } else {
            OrphanComma::Word("하고")
        }
    }
}

fn comma_is_desu(token: &Token) -> bool {
    token.is_copula(CopulaForm::Polite)
}

fn comma_is_yo(token: &Token) -> bool {
    token.is_surface(pos::FINAL_PARTICLE, "よ")
}

fn comma_is_ne(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE) && token.lemma.as_ref() == "ね"
}

fn comma_is_na(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE) && token.lemma.as_ref() == "な"
}

pub(in crate::transfer) use jk_trans_core::transfer::orphan_hosts::{comma_is_ne_or_na, is_orphan_da_past, is_wonder_ka_na, is_wonder_tail, orphan_bare_tail, orphan_no_chain};

fn comma_is_ka(token: &Token) -> bool {
    token.is_surface(pos::FINAL_PARTICLE, "か")
}

fn comma_is_wa(token: &Token) -> bool {
    token.is_surface(pos::FINAL_PARTICLE, "わ")
}

fn comma_is_tte(token: &Token) -> bool {
    token.surface.as_ref() == "って" && (token.is(pos::PARTICLE) || token.is(pos::AUX_VERB))
}

fn comma_is_darou(token: &Token) -> bool {
    token.is_copula(CopulaForm::Conjecture)
}

fn comma_is_deshou_full(token: &Token) -> bool {
    token.is_desu_volitional() && token.surface.as_ref() == "でしょう"
}

fn comma_is_deshi(token: &Token) -> bool {
    token.is_copula(CopulaForm::PolitePast)
}

fn comma_is_datt(token: &Token) -> bool {
    token.is_copula(CopulaForm::PlainPast)
}

fn comma_is_n(token: &Token) -> bool {
    token.is_surface(pos::NOMINALIZING_PARTICLE, "ん")
}

fn comma_tte_marks(site: &CommaSite<'_>) -> Option<OrphanComma> {
    if !matches!(site.span, [tte] if comma_is_tte(tte)) {
        return None;
    }
    tte_after_host_mark(site)
        .or_else(|| tte_opening_quote(site))
        .or_else(|| tte_after_stop_mark(site))
}

fn tte_after_host_mark(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { origins, tokens, segment, next_kind, previous, start, .. } = *site;
    let mark = previous.filter(|_| is_tte_host_mark_at(origins, tokens, start - 1))?;
    tte_after_break_mark(origins, tokens, segment, next_kind, mark)
}

fn tte_opening_quote(site: &CommaSite<'_>) -> Option<OrphanComma> {
    if !site.quote_start || !site.next.is_some_and(|next| next.is(pos::COMMA)) {
        return None;
    }
    let after_comma = site.segment.span.end + 1;
    if site.tokens.get(after_comma).is_none_or(is_punctuation) {
        return Some(OrphanComma::Word("라고"));
    }
    if site.previous.is_some() && names_the_words_before(site.tokens, after_comma) {
        return Some(OrphanComma::Word("라는"));
    }
    if echoes_words_as_question(site.tokens, after_comma) {
        return Some(OrphanComma::Word("라니"));
    }
    let quotes = voices_the_words_before(site.tokens, after_comma);
    Some(OrphanComma::Word(if quotes { "라고" } else { "아니" }))
}

fn voices_the_words_before(tokens: &[Token], head: usize) -> bool {
    for (at, token) in tokens.iter().enumerate().skip(head) {
        if token.is(pos::VERB) {
            return !is_demonstrative_say(tokens, at)
                && !semantic_class::has_sym(token.lemma.sym(), SemClass::QuoteVerbFactive)
                && (semantic_class::has_sym(token.lemma.sym(), SemClass::SpeechVerbLemma)
                    || semantic_class::has_sym(token.lemma.sym(), SemClass::QuoteVerbRemoteTo));
        }
        let acts = tokens.get(at + 1).is_some_and(|suru| suru.is_lemma(pos::VERB, "為る"));
        if acts && token.is(pos::NOUN) {
            return semantic_class::has_sym(token.lemma.sym(), SemClass::QuoteActNoun);
        }
        let leads_to_a_verb = token.is(pos::NOUN)
            || token.is(pos::PRONOUN)
            || token.is(pos::PARTICLE)
            || token.is(pos::ADVERB)
            || token.is(pos::SUFFIX);
        if !leads_to_a_verb {
            return false;
        }
    }
    false
}

fn is_demonstrative_say(tokens: &[Token], at: usize) -> bool {
    let after_demonstrative = at.checked_sub(1).is_some_and(|before| {
        tokens[before].is(pos::ADVERB)
            && matches!(tokens[before].surface.as_ref(), "そう" | "こう" | "ああ" | "どう")
    });
    after_demonstrative
        && tokens[at].surface.as_ref() == "いう"
        && tokens.get(at + 1).is_some_and(|next| next.is(pos::NOUN))
}

fn names_the_words_before(tokens: &[Token], head: usize) -> bool {
    let after = tokens.get(head + 1);
    let is_deed = after.is_some_and(|suru| suru.is_lemma(pos::VERB, "為る"));
    let new_topic = tokens[head].lemma.as_ref() == "話"
        && after.is_some_and(|after| after.is(pos::PARTICLE));
    is_quote_modified_noun(&tokens[head]) && !is_deed && !new_topic
}

fn echoes_words_as_question(tokens: &[Token], head: usize) -> bool {
    let asks_what =
        tokens[head].is(pos::PRONOUN) && tokens[head].lemma.as_ref() == "何";
    asks_what
        && tokens.get(head + 1).is_none_or(|after| {
            is_punctuation(after)
                || after.is(pos::PARTICLE)
                || after.is(pos::AUX_VERB)
                || after.is_say_verb()
        })
}

fn tte_after_stop_mark(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let previous = site.previous;
    let follows_stop = previous.is_none_or(|previous| {
        (previous.is(pos::PERIOD) || previous.is(pos::COMMA))
            && !is_closing_bracket_punct(&previous.surface)
    });
    if !follows_stop {
        return None;
    }
    tte_that_koto_wa(site).or_else(|| match previous {
        Some(_) => tte_after_punctuation(site),
        None => tte_at_text_start(site),
    })
}

fn tte_that_koto_wa(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { tokens, segment, after_comma, next, .. } = *site;
    if !after_comma
        && let Some(koto) = next
        && koto.is(pos::NOUN)
        && koto.lemma.as_ref() == "事"
        && tokens
            .get(segment.span.end + 1)
            .is_some_and(|ha| ha.is_lemma(pos::BINDING_PARTICLE, "は"))
    {
        return Some(OrphanComma::WordAbsorbing("그 말은", 2));
    }
    None
}

fn tte_after_punctuation(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { next_kind, after_comma, next, next_is_break, .. } = *site;
    if next_is_break || (!after_comma && next_kind == Some(BunsetsuKind::Predicate)) {
        return Some(OrphanComma::Word("라고"));
    }
    if !after_comma && next_kind == Some(BunsetsuKind::Nominal) {
        let asks_what = next.is_some_and(|what| what.is(pos::PRONOUN) && what.lemma.as_ref() == "何");
        return Some(OrphanComma::Word(if asks_what { "라는 게" } else { "라는" }));
    }
    None
}

fn is_plain_follower_of_tte(next: Option<&Token>, next_kind: Option<BunsetsuKind>) -> bool {
    match next {
        None => true,
        Some(next) if is_punctuation(next) => true,
        Some(next) if next.is(pos::PRONOUN) => true,
        Some(next) if next.is(pos::NOUN) => {
            !semantic_class::has_exact_lemma(next, SemClass::OrphanCommaNextNounWide)
        }
        Some(next) if next.is(pos::VERB) => {
            next_kind == Some(BunsetsuKind::Predicate)
                && !grammar::predicate_chain::takes_tte_quote(next)
        }
        Some(next) => next.is(pos::INTERJECTION) || next.is(pos::ADVERB) || next.is(pos::CONJUNCTION),
    }
}

fn tte_at_text_start(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { tokens, segment, next_kind, next, .. } = *site;
    let end = segment.span.end;
    if let (Some(koto), Some(de)) = (next, tokens.get(end + 1))
        && koto.is(pos::NOUN)
        && semantic_class::has_exact_lemma(koto, SemClass::OrphanKotoToku)
        && de.surface.as_ref() == "で"
        && (de.is(pos::PARTICLE) || de.is(pos::AUX_VERB))
    {
        return Some(OrphanComma::WordAbsorbing("그런 거니까", 2));
    }
    if let (Some(iu), Some(ka)) = (next, tokens.get(end + 1))
        && iu.is_say_verb()
        && ka.is_surface(pos::FINAL_PARTICLE, "か")
    {
        return Some(OrphanComma::WordAbsorbing("그보다", 2));
    }
    if is_plain_follower_of_tte(next, next_kind) {
        return Some(OrphanComma::Word("아니"));
    }
    next.is_some_and(|next| {
        next.is(pos::NOUN) && semantic_class::has_exact_lemma(next, SemClass::OrphanCommaNextNounYa)
    })
    .then_some(OrphanComma::Word("그런"))
}

fn comma_toka_and_tte_host(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { tokens, segment, next_kind, previous, span, next, next_is_break, .. } = *site;
    if let Some(previous) = previous
        && is_non_closing_punct(previous)
    {
        match span {
            [to, ka]
                if to.is_surface(pos::CASE_PARTICLE, "と")
                    && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
                    && (next_is_break || next_kind == Some(BunsetsuKind::Predicate)) =>
            {
                return Some(OrphanComma::Word("라든가"));
            }
            [to, ka, ha]
                if to.is_surface(pos::CASE_PARTICLE, "と")
                    && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
                    && ha.is_lemma(pos::BINDING_PARTICLE, "は")
                    && next_is_break =>
            {
                return Some(OrphanComma::Word("라든가는"));
            }
            [dake, ja]
                if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ")
                    && ja.surface.as_ref() == "じゃ"
                    && (ja.is(pos::CASE_PARTICLE) || ja.is_da_aux()) =>
            {
                return Some(OrphanComma::Word("만으로는"));
            }
            [de]
                if is_orphan_de(de)
                    && (previous.is(pos::PERIOD)
                        || previous.is(pos::COMMA)
                        || is_ellipsis_run(&previous.surface))
                    && next.is_some_and(|next| matches!(next.surface.as_ref(), "?" | "、" | ",")) =>
            {
                return Some(OrphanComma::Word("그래서"));
            }
            _ => {}
        }
    }
    if let [tte] = span
        && tte.is_tte_surface_quote()
        && let Some(previous) = previous
        && is_nominal_tte_host(previous)
    {
        let josa: (&'static str, &'static str) = match next {
            Some(next)
                if next.is(pos::NOUN)
                    && !semantic_class::has_exact_lemma(next, SemClass::OrphanTteNextNoun)
                    && tokens
                        .get(segment.span.end + 1)
                        .is_some_and(|da| da.is_da_or_desu_aux()) =>
            {
                ("이라는 건", "라는 건")
            }
            Some(next) if next.is(pos::NOUN) => ("이라는", "라는"),
            Some(next) if next.is(pos::PRONOUN) => ("은", "는"),
            Some(next) if next.is(pos::ADJECTIVE) => ("이라는 건", "라는 건"),
            Some(next) if next.is(pos::VERB) && next_kind == Some(BunsetsuKind::Predicate) => ("이라고", "라고"),
            Some(next) if next.is(pos::COMMA) => ("이라고", "라고"),
            Some(next) if is_punctuation(next) => ("이라니", "라니"),
            None => ("이라니", "라니"),
            Some(next) if next.is(pos::INTERJECTION) || next.is(pos::ADVERB) || next.is(pos::ADNOMINAL) => ("은", "는"),
            _ => return None,
        };
        return Some(OrphanComma::Josa(josa.0, josa.1));
    }
    None
}

fn comma_sentence_start_idioms(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { tokens, segment, after_comma, sentence_start, after_ellipsis, span, .. } = *site;
    if sentence_start
        && let [nante] = span
        && nante.is_surface(pos::ADVERBIAL_PARTICLE, "なんて")
        && let Some(iu) = tokens.get(segment.span.end)
        && iu.is_say_verb()
        && iu.form.is(JaForm::Adnominal)
        && tokens.get(segment.span.end + 1).is_some_and(|noun| noun.is(pos::NOUN))
    {
        return Some(OrphanComma::WordAbsorbing("이 무슨", 1));
    }
    if (after_comma || after_ellipsis)
        && span.first().is_some_and(|first| first.is(pos::AUX_VERB))
        && span.last().is_some_and(|last| last.surface.as_ref().ends_with("っけ"))
    {
        let text = joined_surface(span);
        let recall = match &*text {
            "だっけ" => Some("였더라"),
            "でしたっけ" => Some("였던가요"),
            "だったんだっけ" | "だったっけ" => Some("였던가"),
            _ => None,
        };
        if let Some(korean) = recall {
            return Some(OrphanComma::Word(korean));
        }
    }
    None
}

fn comma_orphan_da_forms(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite {
        tokens, segment, comma_previous, tail_follows, after_comma, span, next_is_break, before_previous, ..
    } = *site;
    if after_comma
        && next_is_break
        && let Some(te_de) = before_previous
        && te_de.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(te_de.surface.sym(), SemClass::TeDeSurface)
        && let [tail] = span
        && semantic_class::has_sym(tail.surface.sym(), SemClass::RuTaSurface)
    {
        return Some(OrphanComma::Word(if tail.surface.as_ref() == "た" { "있었어" } else { "있어" }));
    }
    if after_comma
        && next_is_break
        && let [da] = span
        && is_orphan_da_terminal(da)
        && let Some(host) = before_previous
        && host.surface.as_ref() != "や"
        && (host.is(pos::CONJUNCTION)
            || host.is(pos::CASE_PARTICLE)
            || host.is(pos::BINDING_PARTICLE)
            || host.is(pos::ADVERBIAL_PARTICLE))
    {
        let quoted = tokens[segment.span.end..]
            .iter()
            .find(|token| !is_comma_or_ellipsis_surface(token))
            .is_some_and(|after| {
                semantic_class::has_sym(after.surface.sym(), SemClass::ToTteSurface)
            });
        let fragment_host =
            semantic_class::has_sym(host.surface.sym(), SemClass::OrphanDakeTokaSurface);
        return Some(OrphanComma::Word(if quoted || fragment_host { "야" } else { "말이야" }));
    }
    if after_comma
        && next_is_break
        && before_previous.is_some_and(|host| host.lemma.as_ref() == "目(後)")
        && let [da] = span
        && is_orphan_da_terminal(da)
    {
        return Some(OrphanComma::Word("야"));
    }
    if after_comma
        && let Some(before) = comma_previous
        && before.orphan_bare_host
        && let Some(tail) = orphan_bare_tail(
            tokens,
            segment,
            before.polite_host,
            before.copula_host,
        )
        && (tail.adnominal || before.orphan_no_host)
    {
        return Some(OrphanComma::Word(tail.korean));
    }
    if after_comma
        && tail_follows
        && comma_previous.is_some_and(|before| !before.nominal_host)
        && is_orphan_da_past(span)
    {
        return Some(OrphanComma::Word("였던"));
    }
    None
}

fn comma_orphan_no_chain(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { tokens, segment, comma_previous, sentence_start, span, .. } = *site;
    if let Some(no) = orphan_no_chain(tokens, segment) {
        if site.after_pause_mark() {
            if let Some(before) = comma_previous {
                if before.orphan_no_host {
                    return Some(OrphanComma::Word(no.korean));
                }
                if before.plain_noun && no.ask != NoChainAsk::KaNa {
                    return Some(OrphanComma::Copula(no.copula, no.copula));
                }
                if no.ask == NoChainAsk::NanDesuKa && site.after_ellipsis_or_dots() {
                    return Some(OrphanComma::Word("뭔데요"));
                }
            } else if no.ask == NoChainAsk::NanDesuKa {
                return Some(OrphanComma::Word("뭐예요"));
            }
        } else if sentence_start && no.ask == NoChainAsk::NanDesuKa {
            return Some(OrphanComma::Word("뭐예요"));
        }
    }
    if site.after_ellipsis_or_dots()
        && let Some(before) = comma_previous
        && before.kind == BunsetsuKind::Nominal
        && (before.plain_noun || before.nominal_host)
        && let [desu, ka] = span
        && comma_is_desu(desu)
        && comma_is_ka(ka)
    {
        return Some(OrphanComma::Word("말인가요"));
    }
    None
}

type CodaPair = (&'static str, &'static str);

fn comma_nominal_host(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let before = site.comma_previous.filter(|_| site.after_pause_mark())?;
    if before.nominal_host && !(before.case_host && site.span.first().is_some_and(comma_is_desu)) {
        return nominal_host_copula(site);
    }
    (before.predicate_like && is_droppable_after_predicate(site.span))
        .then_some(OrphanComma::Copula("", ""))
}

fn nominal_host_copula(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { after_comma, span, next_is_break, .. } = *site;
    if let [datt, ta] = span
        && comma_is_datt(datt)
        && ta.is_ta_aux_surface()
    {
        return Some(OrphanComma::CopulaRegister("이었어", "였어", ("이었다", "였다")));
    }
    if after_comma
        && next_is_break
        && let [da] = span
        && is_orphan_da_terminal(da)
    {
        return Some(OrphanComma::CopulaRegister("이야", "야", ("이다", "다")));
    }
    let (with_coda, without_coda) = nominal_host_copula_forms(site)?;
    Some(OrphanComma::Copula(with_coda, without_coda))
}

fn nominal_host_copula_forms(site: &CommaSite<'_>) -> Option<CodaPair> {
    let CommaSite { tokens, start, after_comma, span, next_is_break, asks, .. } = *site;
    match span {
        [da, yo] if is_orphan_da_terminal(da) && comma_is_yo(yo) => Some(("이야", "야")),
        [da, ne] if is_orphan_da_terminal(da) && comma_is_ne(ne) => Some(("이네", "네")),
        [da, yo, tail] if is_orphan_da_terminal(da) && comma_is_yo(yo) && comma_is_ne_or_na(tail) => {
            Some(("이지", "지"))
        }
        [desu] if comma_is_desu(desu) => Some(("이에요", "예요")),
        [desu, ka] if comma_is_desu(desu) && comma_is_ka(ka) => Some(("인가요", "인가요")),
        [desu, yo] if comma_is_desu(desu) && comma_is_yo(yo) => Some(("이에요", "예요")),
        [desu, yo, ne] if comma_is_desu(desu) && comma_is_yo(yo) && comma_is_ne(ne) => Some(("이죠", "죠")),
        [desu, ne] if comma_is_desu(desu) && comma_is_ne(ne) && !site.before_previous_is("で") => {
            Some(if asks { ("이죠", "죠") } else { ("이네요", "네요") })
        }
        [darou] if comma_is_darou(darou) && next_is_break && site.after_ellipsis_or_dots() => {
            if grammar::has_interrogative_before(tokens, start) {
                Some(("일까", "일까"))
            } else {
                Some(("이지", "지"))
            }
        }
        [da] if is_orphan_da_terminal(da) && next_is_break && after_comma => Some(("이야", "야")),
        [darou] if comma_is_darou(darou) && next_is_break && after_comma => Some(("이지", "지")),
        [darou, ne] if comma_is_darou(darou) && comma_is_ne(ne) && next_is_break && after_comma => Some(("이지", "지")),
        [ga] if after_comma
            && next_is_break
            && ga.is_surface(pos::PARTICLE, "が")
            && !site.before_previous.is_some_and(|host| host.is(pos::PRONOUN)) =>
        {
            Some(("이", "가"))
        }
        [wo] if after_comma && next_is_break && wo.is_surface(pos::PARTICLE, "を") => Some(("을", "를")),
        [darou, ka] if comma_is_darou(darou) && comma_is_ka(ka) && next_is_break => Some(("일까", "일까")),
        [deshou, ka] if comma_is_deshou_full(deshou) && comma_is_ka(ka) && next_is_break => {
            Some(("일까요", "일까요"))
        }
        [deshi, ta] if comma_is_deshi(deshi) && ta.is_ta_aux_surface() => Some(("이었어요", "였어요")),
        [datt, ta] if comma_is_datt(datt) && ta.is_ta_aux_surface() => Some(if asks {
            ("이었어", "였어")
        } else {
            ("이었다", "였다")
        }),
        [na, n, da] if na.is_plain_adnominal_da() && comma_is_n(n) && is_orphan_da_terminal(da) => {
            Some(("인 거야", "인 거야"))
        }
        _ => None,
    }
}

fn is_droppable_after_predicate(span: &[Token]) -> bool {
    match span {
        [da, yo] if is_orphan_da_terminal(da) && comma_is_yo(yo) => true,
        [da, ne] if is_orphan_da_terminal(da) && comma_is_ne(ne) => true,
        [da, yo, tail] if is_orphan_da_terminal(da) && comma_is_yo(yo) && comma_is_ne_or_na(tail) => true,
        _ => false,
    }
}

fn comma_wonder_tails(site: &CommaSite<'_>) -> Option<OrphanComma> {
    comma_wonder_ka_na(site)
        .or_else(|| comma_da_to_before_omou(site))
        .or_else(|| comma_past_wonder(site))
        .or_else(|| comma_word_after_loose_host(site))
}

fn comma_wonder_ka_na(site: &CommaSite<'_>) -> Option<OrphanComma> {
    if !site.next_is_break || !is_wonder_tail(site.span) {
        return None;
    }
    let bracketed = site.previous.is_some_and(|previous| previous.is(pos::BRACKET_OPEN));
    if bracketed && site.span.len() == 1 {
        return None;
    }
    if site.after_pause_mark()
        && site.comma_previous.is_some_and(|before| {
            !before.nominal_host
                && (before.predicate_like || before.kind == BunsetsuKind::Independent)
        })
    {
        return Some(OrphanComma::Word("려나"));
    }
    let plain_na = matches!(site.span, [ka, na] if is_wonder_ka_na(ka, na) && na.surface.as_ref() == "な");
    if !site.after_pause_mark_or_stop() || plain_na {
        return None;
    }
    if !site.after_stop && site.comma_previous.is_some_and(|before| before.nominal_host) {
        return Some(OrphanComma::Copula("일까", "일까"));
    }
    Some(OrphanComma::Word("려나"))
}

fn comma_da_to_before_omou(site: &CommaSite<'_>) -> Option<OrphanComma> {
    if site.after_pause_mark()
        && site.comma_previous.is_some()
        && let [da, to] = site.span
        && is_orphan_da_terminal(da)
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && site.next.is_some_and(|verb| {
            verb.is(pos::VERB) && semantic_class::has_exact_lemma(verb, SemClass::OrphanOmouLemma)
        })
    {
        return Some(OrphanComma::Word("라고"));
    }
    None
}

fn comma_past_wonder(site: &CommaSite<'_>) -> Option<OrphanComma> {
    if site.after_pause_mark()
        && let Some(before) = site.comma_previous
        && let [da, ta, wonder @ ..] = site.span
        && da.is_copula(CopulaForm::PlainPast)
        && ta.is_ta_aux()
        && is_wonder_tail(wonder)
        && site.next_is_break
    {
        if before.nominal_host {
            return Some(OrphanComma::Copula("이었을까", "였을까"));
        }
        if before.predicate_like
            || matches!(before.kind, BunsetsuKind::Independent | BunsetsuKind::Adverbial)
        {
            return Some(OrphanComma::Word("였을까"));
        }
    }
    None
}

fn comma_word_after_loose_host(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { comma_previous, after_comma, span, next_is_break, .. } = *site;
    let before = comma_previous
        .filter(|before| after_comma && !before.nominal_host && !before.predicate_like)?;
    let word = match span {
        [da, yo] if is_orphan_da_terminal(da) && comma_is_yo(yo) && before.adnominal_word => Some("거야"),
        [deshou, ka]
            if comma_is_deshou_full(deshou)
                && comma_is_ka(ka)
                && next_is_break
                && before.kind == BunsetsuKind::Adverbial =>
        {
            Some("일까요")
        }
        [darou, ka]
            if comma_is_darou(darou) && comma_is_ka(ka) && next_is_break && before.kind == BunsetsuKind::Adverbial =>
        {
            Some("일까")
        }
        [desu, yo] if comma_is_desu(desu) && comma_is_yo(yo) && before.kind == BunsetsuKind::Adverbial => {
            Some("말이에요")
        }
        [desu, yo]
            if comma_is_desu(desu)
                && comma_is_yo(yo)
                && before.kind == BunsetsuKind::Independent
                && !before.adnominal_word
                && !site.before_previous_is("そう") =>
        {
            Some("이에요")
        }
        [desu, yo, ne]
            if comma_is_desu(desu)
                && comma_is_yo(yo)
                && comma_is_ne(ne)
                && before.kind == BunsetsuKind::Independent =>
        {
            if site.before_previous_is("そう") { Some("죠") } else { Some("그렇죠") }
        }
        _ => None,
    };
    word.map(OrphanComma::Word)
}

struct StoppedTail<'s, 'a> {
    site: &'s CommaSite<'a>,
    before: CommaPrevious,
}

impl StoppedTail<'_, '_> {
    fn attached(&self, with_coda: &'static str, without_coda: &'static str) -> OrphanComma {
        if self.site.after_comma || self.site.after_dots {
            OrphanComma::Copula(with_coda, without_coda)
        } else {
            OrphanComma::StopCopula(with_coda, without_coda)
        }
    }

    fn attached_to_noun_or_standalone(
        &self,
        with_coda: &'static str,
        without_coda: &'static str,
    ) -> OrphanComma {
        if self.before.plain_noun {
            self.attached(with_coda, without_coda)
        } else {
            OrphanComma::Word(without_coda)
        }
    }

    fn copula_reading(&self, tail: &str) -> Option<OrphanComma> {
        let CommaSite { after_comma, after_ellipsis, next_is_break, after_stop, .. } = *self.site;
        let before = self.before;
        match tail {
            "だっけ" if after_stop => {
                Some(self.attached_to_noun_or_standalone("이었던가", "였던가"))
            }
            "だったよね" => Some(self.attached_to_noun_or_standalone("이었지", "였지")),
            "です" if next_is_break && (after_stop || after_ellipsis) && before.plain_noun => {
                Some(self.attached("이에요", "예요"))
            }
            "ですか" if next_is_break && after_stop && before.plain_noun => {
                Some(self.attached("인가요", "인가요"))
            }
            "だし" if before.plain_noun => Some(self.attached("이고", "고")),
            "だし" if before.predicate_like || before.kind == BunsetsuKind::Adverbial => {
                Some(OrphanComma::Word("이고"))
            }
            "ですかね" if next_is_break => {
                Some(self.attached_to_noun_or_standalone("일까요", "일까요"))
            }
            "だった" if after_comma && next_is_break && self.site.before_previous_is("どう") => {
                Some(OrphanComma::Word("어땠어"))
            }
            _ => None,
        }
    }

    fn particle_reading(&self, tail: &str) -> Option<OrphanComma> {
        let CommaSite {
            next_kind, after_comma, after_ellipsis, next, next_is_break, after_stop, ..
        } = *self.site;
        let before = self.before;
        match tail {
            "よね" if before.plain_noun => Some(self.attached("이지", "지")),
            "よね" if before.predicate_like => Some(OrphanComma::Word("거지")),
            "には" if after_stop => Some(OrphanComma::Josa("한테는", "한테는")),
            "とも" if after_stop && next_kind == Some(BunsetsuKind::Predicate) => {
                Some(OrphanComma::Word("라고도"))
            }
            "で" if after_comma
                && before.plain_noun
                && next.is_some_and(|ii| ii.is(pos::ADJECTIVE) && ii.lemma.as_ref() == "良い") =>
            {
                Some(OrphanComma::Copula("이면", "면"))
            }
            "か" if next_is_break && before.plain_noun => Some(self.attached("인가", "인가")),
            "か" if next_is_break && before.predicate_like => Some(OrphanComma::Word("건가")),
            "で" if after_ellipsis && before.plain_noun && next_is_break => {
                Some(OrphanComma::StopCopula("에", "에"))
            }
            _ => None,
        }
    }
}

fn comma_after_stop(site: &CommaSite<'_>) -> Option<OrphanComma> {
    if !site.after_pause_mark_or_stop() {
        return None;
    }
    let before = site.comma_previous?;
    if !site.span.iter().all(|token| token.is(pos::PARTICLE) || token.is(pos::AUX_VERB)) {
        return None;
    }
    let text = joined_surface(site.span);
    let stopped = StoppedTail { site, before };
    stopped.copula_reading(&text).or_else(|| stopped.particle_reading(&text))
}

fn comma_after_comma(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { next_kind, after_comma, span, next_is_break, .. } = *site;
    if !after_comma {
        return None;
    }
    match span {
        [to] if to.is_surface(pos::CASE_PARTICLE, "と") => comma_bare_to(site),
        [to, ka] if to.is_surface(pos::CASE_PARTICLE, "と") && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か") => {
            next_is_break.then_some(OrphanComma::Word("라든가"))
        }
        [to, ha]
            if to.is_surface(pos::CASE_PARTICLE, "と") && ha.is_lemma(pos::BINDING_PARTICLE, "は") =>
        {
            matches!(next_kind, Some(BunsetsuKind::Predicate | BunsetsuKind::Adverbial))
                .then_some(OrphanComma::Word("하고는"))
        }
        [to, mo]
            if to.is_surface(pos::CASE_PARTICLE, "と") && mo.is_surface(pos::BINDING_PARTICLE, "も") =>
        {
            (next_kind == Some(BunsetsuKind::Predicate)).then_some(OrphanComma::Word("하고도"))
        }
        [tte] if comma_is_tte(tte) => comma_bare_tte(site),
        _ => comma_copula_after_noun(site),
    }
}

fn comma_bare_to(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { tokens, segment, next_kind, next, .. } = *site;
    if let Some(iu) = next
        && iu.is_say_verb()
        && iu.form.is(JaForm::Adnominal)
        && tokens.get(segment.span.end + 1).is_some_and(|after| {
            (!after.is(pos::PARTICLE) && !after.is(pos::AUX_VERB))
                || after.is_surface(pos::NOMINALIZING_PARTICLE, "の")
        })
    {
        return Some(OrphanComma::WordAbsorbing("라는", 1));
    }
    (next_kind == Some(BunsetsuKind::Predicate)).then(|| site.quote_particle())
}

fn comma_bare_tte(site: &CommaSite<'_>) -> Option<OrphanComma> {
    match site.next_kind {
        Some(BunsetsuKind::Nominal) => Some(match site.quoted_next_reading() {
            QuotedNextReading::NamesNoun => OrphanComma::Word("라는"),
            QuotedNextReading::TopicQuestion => {
                let (with_coda, without_coda) = TTE_BEFORE_INTERROGATIVE;
                OrphanComma::Josa(with_coda, without_coda)
            }
            QuotedNextReading::QuoteParticle => site.quote_particle(),
        }),
        Some(BunsetsuKind::Predicate) => Some(site.quote_particle()),
        _ => None,
    }
}

fn comma_copula_after_noun(site: &CommaSite<'_>) -> Option<OrphanComma> {
    if !site
        .comma_previous
        .is_some_and(|before| before.kind == BunsetsuKind::Nominal && before.plain_noun)
    {
        return None;
    }
    let copula = match site.span {
        [de] if de.is_desho_casual() => Some(("이잖아", "잖아")),
        [de, u] if de.is_desho_casual() && u.is_lemma(pos::AUX_VERB, "う") => Some(("이잖아", "잖아")),
        [ka, na] if comma_is_ka(ka) && comma_is_na(na) => Some(("일까", "일까")),
        [na, no, ka, na2]
            if na.is_plain_adnominal_da()
                && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                && comma_is_ka(ka)
                && comma_is_na(na2) =>
        {
            Some(("인 걸까", "인 걸까"))
        }
        [desu, wa] if comma_is_desu(desu) && comma_is_wa(wa) => Some(("이에요", "예요")),
        [desu, wa, yo] if comma_is_desu(desu) && comma_is_wa(wa) && comma_is_yo(yo) => Some(("이에요", "예요")),
        [desu, wa, ne] if comma_is_desu(desu) && comma_is_wa(wa) && comma_is_ne(ne) => Some(("이네요", "네요")),
        _ => None,
    };
    copula.map(|(with_coda, without_coda)| OrphanComma::Copula(with_coda, without_coda))
}

fn comma_sentence_start_backchannel(site: &CommaSite<'_>) -> Option<OrphanComma> {
    let CommaSite { after_comma, sentence_start, span, next_is_break, interjection_before, .. } = *site;
    let sentence_start_lead = sentence_start && !after_comma;
    let holds = |cond: OrphanSiteCond| match cond {
        OrphanSiteCond::SentenceStart => sentence_start_lead,
        OrphanSiteCond::InterjectionBefore => interjection_before,
        OrphanSiteCond::NextBreak => next_is_break,
        OrphanSiteCond::HeadClauseEnd => span.first().is_some_and(|head| {
            head.form.is_plain(JaForm::Terminal) || head.form.is_plain(JaForm::Adnominal)
        }),
        OrphanSiteCond::WaParticle
        | OrphanSiteCond::NoParticle
        | OrphanSiteCond::NaNominalizer
        | OrphanSiteCond::RenyouEnd => false,
    };
    if sentence_start_lead {
        let joined = joined_surface(span);
        let input = CommaJoinedRowIn { text: &joined, fact: fact_cell(&holds) };
        if let Some(word) = selected_word(ORPHAN_COMMA_JOINED_REF, &input) {
            return Some(OrphanComma::Word(word));
        }
    }
    let input = CommaBackchannelRowIn {
        first: span.first(),
        second: span.get(1),
        third: span.get(2),
        fourth: span.get(3),
        fact: fact_cell(&holds),
    };
    selected_word(ORPHAN_COMMA_BACKCHANNEL_REF, &input).map(OrphanComma::Word)
}



pub(in crate::transfer) fn detached_explanation_tail(span: &[Token]) -> Option<Inflection> {
    let (head, tail) = span.split_first()?;
    if !head.is_surface(pos::NOMINALIZING_PARTICLE, "ん") || head.lemma.as_ref() != "の" {
        return None;
    }
    let da =
        |token: &Token| is_orphan_da_terminal(token) && token.form.is_plain(JaForm::Terminal);
    let desu = |token: &Token| {
        token.is_surface(pos::AUX_VERB, "です")
            && token.has_desu_lemma()
            && token.form.is_plain(JaForm::Terminal)
    };
    let (ending, polite) = match tail {
        [copula, ne] if da(copula) && comma_is_ne(ne) => (FrameEnding::EXCLAMATIVE, false),
        [copula, yo, last]
            if da(copula) && comma_is_yo(yo) && comma_is_ne_or_na(last) =>
        {
            (FrameEnding::CONFIRM, false)
        }
        [copula, ne] if desu(copula) && comma_is_ne(ne) => (FrameEnding::EXCLAMATIVE, true),
        [copula, yo, ne] if desu(copula) && comma_is_yo(yo) && comma_is_ne(ne) => {
            (FrameEnding::CONFIRM, true)
        }
        _ => return None,
    };
    Some(Inflection::plain(ending, "chain.detached_explanation").with_polite(polite))
}













pub(in crate::transfer) fn next_is_naru(tokens: &[Token], segment: &Bunsetsu) -> bool {
    tokens
        .get(segment.span.end)
        .is_some_and(|next| {
            next.is(pos::VERB)
                && semantic_class::has_sym(next.lemma.sym(), SemClass::NaruComplementVerb)
        })
}

pub(in crate::transfer) fn verb_de_aru_translation(
    tokens: &[Token],
    segment: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &NeighborContext<'_>,
) -> Option<String> {
    if segment.kind != BunsetsuKind::Predicate || segment.content.is_empty() {
        return None;
    }
    let last = &tokens[segment.content.end - 1];
    if !last.is(pos::VERB) || !last.form.is(JaForm::Terminal) {
        return None;
    }
    let (de, rest) = match segment.function(tokens) {
        [de, rest @ ..] => (de, rest),
        _ => return None,
    };
    let is_de = de.is_de_copula();
    let (prospective, formal) = match rest {
        [aro] => {
            let is_aro = aro.is_lemma(pos::VERB_NON_INDEPENDENT, "有る");
            (is_aro && aro.surface.as_ref() == "あろう", false)
        }
        [ari, masu] => (
            false,
            ari.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
                && ari.surface.as_ref() == "あり"
                && masu.is_masu()
                && masu.surface.as_ref() == "ます",
        ),
        _ => return None,
    };
    if !is_de || !(prospective || formal) {
        return None;
    }
    let bare = Bunsetsu {
        span: segment.content.clone(),
        content: segment.content.clone(),
        function: NormalizedSpan::new(segment.content.end, segment.content.end),
        kind: BunsetsuKind::Predicate,
        content_kind: segment.content_kind,
        rule_id: SegRule::Predicate,
        merged_from: None,
        construction: None,
        frame_match: None,
        absorbs: None,
        accepted: segment.accepted,
    };
    let chain = interpret_predicate_chain(tokens, &bare, dictionary, ctx, None)?;
    if !chain.unknown.is_empty() || chain.stem.kind != crate::conjugate::PredKind::Action {
        return None;
    }
    if formal {
        return Some(format!("{}겠습니다", chain.stem.text));
    }
    let next = ctx.next.quote_next();
    let closes = next.is_final_or_comma();
    let tail = if closes { "이다" } else { "인" };
    Some(format!("{} 것{tail}", chain.stem.attach_eu("ㄹ")))
}

pub(in crate::transfer) fn same_noun_de_end(tokens: &[Token], segment: &Bunsetsu) -> Option<usize> {
    let permission = segment.kind == BunsetsuKind::Predicate
        && matches!(
            segment.own_op(),
            Some(crate::transfer::construction::ConstructionOp::PermissionDe { .. })
        )
        && segment.merged_from.is_none();
    if !(permission || segment.kind == BunsetsuKind::Nominal) || segment.content.is_empty() {
        return None;
    }
    let content = segment.content(tokens);
    let start = segment.content.start;
    let n = content.len();
    let person_like = |token: &Token| {
        token.is(pos::PRONOUN) || token.is(pos::NOUN_PROPER) || token.is(pos::SUFFIX_NOMINAL)
    };
    if !content.last().is_some_and(person_like) || start < n + 1 {
        return None;
    }
    let topic = &tokens[start - 1];
    let earlier = &tokens[start - 1 - n..start - 1];
    if !topic.is_lemma(pos::BINDING_PARTICLE, "は")
        || earlier.iter().zip(content).any(|(a, b)| a.surface != b.surface)
    {
        return None;
    }
    let de = tokens.get(segment.content.end)?;
    let de_ok = de.surface.as_ref() == "で" && (de.is(pos::CASE_PARTICLE) || de.is(pos::AUX_VERB));
    let after_de = segment.content.end + 1;
    let plain = segment.kind == BunsetsuKind::Nominal && segment.span.end == after_de;
    let good = permission
        && tokens.get(after_de).is_some_and(|head| head.lemma.as_ref() == "良い");
    (de_ok && (plain || good)).then_some(segment.content.end + 1)
}

const PERCENT_READING_TAIL: &str = "트";

fn without_closing_tag(text: &str) -> &str {
    let Some(open) = text.strip_suffix('>').and_then(|head| head.rfind("</")) else {
        return text;
    };
    let name = &text[open + 2..text.len() - 1];
    if name.chars().all(|character| character.is_ascii_alphanumeric()) {
        &text[..open]
    } else {
        text
    }
}

pub(in crate::transfer) fn quoted_josa_form<'a>(text: &str, with_coda: &'a str, without_coda: &'a str) -> &'a str {
    let text = without_closing_tag(text);
    let bare = text.trim_end_matches(|c| CLOSING_BRACKET_PUNCT.contains(c));
    if let (Some(with_coda), Some(without_coda)) = (with_coda.strip_prefix('@'), without_coda.strip_prefix('@')) {
        if bare.ends_with(['다', '냐', '자', '라']) {
            if with_coda.ends_with("든가") {
                return "든가";
            }
            return if with_coda.ends_with('는') { "는" } else { "고" };
        }
        return hangul::josa(bare, with_coda, without_coda);
    }
    let coda_probe = if bare.ends_with('%') { PERCENT_READING_TAIL } else { text };
    if with_coda.starts_with("으로") && without_coda.starts_with('로') {
        return if hangul::coda(coda_probe) == hangul::Coda::Other { with_coda } else { without_coda };
    }
    hangul::josa(coda_probe, with_coda, without_coda)
}


pub(in crate::transfer) fn closing_bracket_to_iu_noun(
    tokens: &[Token],
    segment: &Bunsetsu,
) -> bool {
    let [to] = bunsetsu::span_tokens(tokens, &segment.span) else {
        return false;
    };
    let after_bracket = segment
        .span
        .start
        .checked_sub(1)
        .is_some_and(|at| closes_quotation(&tokens[at]));
    let iu_before_noun = tokens.get(segment.span.end).is_some_and(|iu| {
        iu.is_say_verb() && iu.form.is(JaForm::Adnominal)
    }) && tokens.get(segment.span.end + 1).is_some_and(|noun| {
        (noun.is(pos::NOUN) && bunsetsu::is_toiu_appositive_head(noun)) || noun.is(pos::PREFIX)
    });
    let koto_dekiru = bunsetsu::is_koto_dekiru_at(tokens, segment.span.end + 1);
    to.is_surface(pos::CASE_PARTICLE, "と") && after_bracket && iu_before_noun && !koto_dekiru
}

pub(in crate::transfer) enum BracketResemblance {
    Like { end: usize },
    Same,
}

pub(in crate::transfer) fn bracket_resemblance(
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<BracketResemblance> {
    let previous = tokens.get(segment.span.start.checked_sub(1)?)?;
    let [no] = bunsetsu::span_tokens(tokens, &segment.span) else { return None };
    let you = segment.span.end;
    if !no.is_surface(pos::CASE_PARTICLE, "の")
        || !is_punctuation(previous)
        || !(is_closing_bracket_punct(&previous.surface) || is_ellipsis_run(&previous.surface))
        || !tokens.get(you)?.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様")
    {
        return None;
    }
    let adverbial = tokens.get(you + 1).is_some_and(Token::is_ni_case_or_copula)
        && tokens.get(you + 2).is_none_or(|after| !after.is(pos::PARTICLE));
    Some(if adverbial { BracketResemblance::Like { end: you + 2 } } else { BracketResemblance::Same })
}

type BracketJosa = Option<(&'static str, &'static str)>;

fn bracket_quote_verb_within(tokens: &[Token], end: usize) -> bool {
    for token in tokens.get(end..tokens.len().min(end + 4)).unwrap_or_default() {
        if token.is(pos::VERB) {
            return is_bracket_quote_verb(token.lemma.as_ref());
        }
        if ![pos::NOUN, pos::PRONOUN, pos::ADVERB, pos::PREFIX].iter().any(|&class| token.is(class)) {
            break;
        }
    }
    false
}

fn bracket_datte_quotes(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let end = segment.span.end;
    bracket_quote_verb_within(tokens, end)
        || tokens.get(end).is_some_and(|next| next.is(pos::NOUN) && is_quote_modified_noun(next))
}

pub(in crate::transfer) fn after_plain_copula(span: &[Token]) -> Option<&[Token]> {
    match span {
        [de, aru, rest @ ..] if is_dearu_pair(de, aru) => Some(rest),
        [da, rest @ ..] if is_orphan_da_terminal(da) => Some(rest),
        _ => None,
    }
}

fn bracket_da_to_josa(tokens: &[Token], segment: &Bunsetsu) -> BracketJosa {
    let end = segment.span.end;
    let quote_verb_follows = bracket_quote_verb_within(tokens, end);
    let next = tokens.get(end);
    let shite_follows = matches!(tokens.get(end..end + 2), Some([shi, te])
        if shi.is_lemma(pos::VERB, "為る")
            && shi.form.is(JaForm::Continuative)
            && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て")
            && tokens.get(end + 2).is_none_or(is_punctuation));
    let ok = next.is_none_or(is_punctuation) || quote_verb_follows || shite_follows;
    ok.then_some(("이라고", "라고"))
}

fn bracket_nante_josa(tokens: &[Token], segment: &Bunsetsu) -> BracketJosa {
    let end = segment.span.end;
    let next = tokens.get(end);
    if next.is_none_or(is_punctuation) {
        return Some(("이라니", "라니"));
    }
    let neg_thought = next.is_some_and(grammar::predicate_chain::nante_thought_verb)
        && grammar::predicate_chain::function_has_negation(
            &tokens[end + 1..tokens.len().min(end + 4)],
        );
    if neg_thought {
        Some(("이라고는", "라고는"))
    } else if next.is_some_and(Token::is_noun_or_pronoun)
        && !tokens.get(end + 1).is_some_and(|wo| wo.is_surface(pos::CASE_PARTICLE, "を"))
    {
        Some(("이라는", "라는"))
    } else {
        Some(("이라고", "라고"))
    }
}

fn bracket_tte_josa(tokens: &[Token], segment: &Bunsetsu) -> BracketJosa {
    let end = segment.span.end;
    Some(match tokens.get(end) {
        Some(next) if next.is(pos::NOUN) && is_quote_modified_noun(next) => ("이라는", "라는"),
        _ if interrogative_head_follows(tokens, end) => TTE_BEFORE_INTERROGATIVE,
        Some(next) if next.is(pos::PRONOUN) => ("이라니", "라니"),
        _ => ("이라고", "라고"),
    })
}

fn only_as_josa(tokens: &[Token], segment: &Bunsetsu) -> BracketJosa {
    if tokens.get(segment.span.end).is_some_and(|verb| verb.is_lemma(pos::VERB, "見る")) {
        return Some(("으로밖에", "로밖에"));
    }
    bracket_to_is_quote(tokens, segment).then_some(("이라고밖에", "라고밖에"))
}

fn bracket_ya_josa(tokens: &[Token], segment: &Bunsetsu) -> BracketJosa {
    let start = segment.span.start;
    let previous = &tokens[start - 1];
    let next = tokens.get(segment.span.end)?;
    if previous.surface.as_ref() == "]"
        && next.surface.as_ref() == "かに"
        && start.checked_sub(2).is_some_and(|at| tokens[at].is(pos::ADVERB))
    {
        return None;
    }
    let nominal = |token: &Token| {
        token.is(pos::NOUN)
            || token.is(pos::PRONOUN)
            || token.is(pos::PREFIX)
            || token.is(pos::BRACKET_OPEN)
    };
    (nominal(next)
        || next.is(pos::COMMA)
            && tokens.get(segment.span.end + 1).is_some_and(nominal))
    .then_some(("과", "와"))
}

fn degree_adjective_follows(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let mut rest = tokens[segment.span.end..].iter().filter(|token| !token.is(pos::COMMA));
    let first = rest.next();
    let predicate = if first.is_some_and(|token| token.is(pos::ADVERB)) { rest.next() } else { first };
    predicate.is_some_and(|token| token.is(pos::ADJECTIVE))
}

pub(in crate::transfer) enum ClosingBracketJosa {
    Attached(&'static str, &'static str),
    Particles(Vec<ParticleKind>),
}

fn attached(josa: (&'static str, &'static str)) -> ClosingBracketJosa {
    ClosingBracketJosa::Attached(josa.0, josa.1)
}

pub(in crate::transfer) fn closing_bracket_josa_translation(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<ClosingBracketJosa> {
    let start = segment.span.start;
    if start == 0 {
        return None;
    }
    let previous = &tokens[start - 1];
    let is_percent = is_spoken_sign(previous);
    if !(is_punctuation(previous) && (is_closing_bracket_punct(&previous.surface) || is_percent)) {
        return None;
    }
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    match span {
        rest if is_wonder_tail(rest) => Some(attached(("일까", "일까"))),
        [ka, mo, desu] if is_kamo(ka, mo) && desu.is_copula(CopulaForm::Polite) => {
            Some(attached(("일지도 몰라요", "일지도 몰라요")))
        }
        [ka, mo, sentence_ending @ ..]
            if is_kamo(ka, mo)
                && sentence_ending.iter().all(|token| token.is(pos::FINAL_PARTICLE))
                && is_break_at(tokens, segment.span.end) =>
        {
            Some(attached(("일지도 몰라", "일지도 몰라")))
        }
        [kurai, wonder @ ..]
            if kurai.is(pos::ADVERBIAL_PARTICLE)
                && semantic_class::has_sym(kurai.surface.sym(), SemClass::KuraiSurface)
                && is_wonder_tail(wonder) =>
        {
            Some(attached(("정도일까", "정도일까")))
        }
        [ni] if ni.is_surface(pos::CASE_PARTICLE, "に") && next_is_naru(tokens, segment) => {
            Some(attached(("이", "가")))
        }
        [okeru] if okeru.is_surface(pos::CASE_PARTICLE, "における") => Some(attached(("에서의", "에서의"))),
        [to, no]
            if to.is_surface(pos::CASE_PARTICLE, "と")
                && no.is_surface(pos::CASE_PARTICLE, "の")
                && tokens.get(segment.span.end).is_some_and(names_symmetric_relation) =>
        {
            Some(attached(("과의", "와의")))
        }
        [to] if to.is_surface(pos::CASE_PARTICLE, "と") && next_is_naru(tokens, segment) => {
            Some(attached(("이", "가")))
        }
        [to] if to.is_surface(pos::CASE_PARTICLE, "と") && is_percent && degree_adjective_follows(tokens, segment) => {
            Some(attached(("로", "로")))
        }
        _ if matches!(after_plain_copula(span), Some([to]) if to.is_enumeration_to()) => {
            bracket_da_to_josa(tokens, segment).map(attached)
        }
        _ if matches!(
            after_plain_copula(span),
            Some([tte]) if tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
        ) && bracket_datte_quotes(tokens, segment) =>
        {
            bracket_tte_josa(tokens, segment).map(attached)
        }
        [desu, no, ne]
            if desu.is_copula(CopulaForm::Polite)
                && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                && ne.is_surface(pos::FINAL_PARTICLE, "ね") =>
        {
            Some(attached(("이네요", "네요")))
        }
        [nante] if nante.is_nante_particle() => bracket_nante_josa(tokens, segment).map(attached),
        [tte]
            if tte.surface.as_ref() == "って"
                && (tte.is(pos::PARTICLE) || tte.is_tsuu_aux()) =>
        {
            bracket_tte_josa(tokens, segment).map(attached)
        }
        [to] if to.is_surface(pos::CASE_PARTICLE, "と") => {
            let quotes = bracket_to_is_quote(tokens, segment);
            Some(attached(if quotes { ("이라고", "라고") } else { ("과", "와") }))
        }
        [to, mo] if to.is_surface(pos::CASE_PARTICLE, "と") && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            bracket_to_is_quote(tokens, segment).then_some(("이라고도", "라고도")).map(attached)
        }
        [to, shika] if to.is_surface(pos::CASE_PARTICLE, "と") && shika.is_surface(pos::ADVERBIAL_PARTICLE, "しか") => {
            only_as_josa(tokens, segment).map(attached)
        }
        [ya] if ya.is_surface(pos::ADVERBIAL_PARTICLE, "や") => bracket_ya_josa(tokens, segment).map(attached),
        _ => bracket_josa_fallback(origins, tokens, segment, quote_next, span),
    }
}

fn is_to_led(span: &[Token]) -> bool {
    span.first().is_some_and(|token| token.surface.starts_with('と'))
}

fn bracket_josa_fallback(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
    span: &[Token],
) -> Option<ClosingBracketJosa> {
    let general = || bracket_particles(origins, tokens, segment, quote_next).map(ClosingBracketJosa::Particles);
    let table = || crate::case_frame::lookup_bracket_josa(span).map(attached);
    if is_to_led(span) { table().or_else(general) } else { general().or_else(table) }
}

fn ends_with_ka_or_kamo(span: &[Token]) -> bool {
    match span {
        [.., ka, mo] => ka.surface.as_ref() == "か" && mo.is_surface(pos::BINDING_PARTICLE, "も"),
        [.., ka] => ka.surface.as_ref() == "か",
        [] => false,
    }
}

fn is_kamo(ka: &Token, mo: &Token) -> bool {
    ka.is_lemma(pos::PARTICLE, "か") && mo.is_surface(pos::BINDING_PARTICLE, "も")
}

fn is_shirenai_lemma(token: &Token) -> bool {
    token.is_lemma(pos::VERB, "知れる")
}

fn is_ka_or_kamo_shirenai(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    let shirenai_follows = tokens.get(segment.span.end).is_some_and(is_shirenai_lemma);
    span.iter().any(|token| token.is_surface(pos::FINAL_PARTICLE, "か"))
        || (shirenai_follows && ends_with_ka_or_kamo(span))
}

fn is_break_at(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_none_or(|token| is_punctuation(token) && !token.is(pos::BRACKET_OPEN))
}

fn ends_with_ka_before_break(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    span.last().is_some_and(|token| token.surface.as_ref() == "か")
        && is_break_at(tokens, segment.span.end)
}

fn reads_head_noun_class(function: &[Token]) -> bool {
    function.first().is_some_and(|particle| particle.is_surface(pos::CASE_PARTICLE, "で"))
}

fn is_noun_head(token: &Token) -> bool {
    token.is(pos::NOUN) && !token.has_formal_noun_lemma()
}

fn quoted_head<'a>(tokens: &'a [Token], close: usize, function: &[Token]) -> Option<&'a Token> {
    let closer = tokens.get(close)?;
    if !reads_head_noun_class(function) || !is_closing_bracket_punct(&closer.surface) {
        return Some(closer);
    }
    let host = bracket_opener(tokens, close)
        .and_then(|opener| opener.checked_sub(1))
        .map(|before| &tokens[before])
        .filter(|before| is_noun_head(before));
    let content_end = bracket_content(tokens, close).last().filter(|last| is_noun_head(last));
    Some(host.or(content_end).unwrap_or(closer))
}

fn bracket_particles(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<Vec<ParticleKind>> {
    let start = segment.span.start;
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    if is_ka_or_kamo_shirenai(tokens, segment)
        || ends_with_ka_before_break(tokens, segment)
        || span.iter().any(|token| token.is_surface(pos::NOMINALIZING_PARTICLE, "の"))
    {
        return None;
    }
    let head = quoted_head(tokens, start.checked_sub(1)?, span)?;
    let mut josa = segment.clone();
    josa.recontent(NormalizedSpan::new(start, start), CarrySite::CommaJosa);
    josa.function = segment.span.clone();
    let (particles, tail) = interpret_function_part(origins, tokens, &josa, head, quote_next)?;
    (tail == NominalTail::None && !particles.is_empty()).then_some(particles)
}

fn is_bracket_quote_verb(lemma: &str) -> bool {
    semantic_class::has_any(lemma, &[SemClass::QuoteVerbCore, SemClass::QuoteVerbCall, SemClass::QuoteVerbBracketExtra])
}

fn is_listed_quote_verb(token: &Token) -> bool {
    is_bracket_quote_verb(token.lemma.as_ref())
}

fn is_listed_or_governed_quote_verb(token: &Token) -> bool {
    if is_listed_quote_verb(token) {
        return true;
    }
    let key = grammar::headword_government_key_of(token, false);
    crate::verb_government::any_row_governs_quote(key)
}

const BRACKET_CONTENT_SCAN_TOKENS: usize = 64;

fn bracket_opener(tokens: &[Token], close: usize) -> Option<usize> {
    let floor = close.saturating_sub(BRACKET_CONTENT_SCAN_TOKENS);
    let mut nested = 0;
    for at in (floor..close).rev() {
        if tokens[at].is(pos::BRACKET_CLOSE) {
            nested += 1;
        } else if tokens[at].is(pos::BRACKET_OPEN) {
            if nested == 0 {
                return Some(at);
            }
            nested -= 1;
        }
    }
    None
}

fn bracket_content(tokens: &[Token], close: usize) -> &[Token] {
    match bracket_opener(tokens, close) {
        Some(opener) => &tokens[opener + 1..close],
        None => &tokens[close.saturating_sub(BRACKET_CONTENT_SCAN_TOKENS)..close],
    }
}

fn is_nominal_content_end(token: &Token) -> bool {
    let nominal_class = token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::SUFFIX_NOMINAL)
        || token.is(pos::SYMBOL_CHARACTER);
    nominal_class && !token.is(pos::AUX_STEM) && !token.has_formal_noun_lemma()
}

fn is_nominal_bracket_content(content: &[Token]) -> bool {
    let is_empty_placeholder = content.is_empty();
    (is_empty_placeholder || content.last().is_some_and(is_nominal_content_end))
        && !content.iter().any(is_subject_marker)
}

fn ends_sentence_at(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_none_or(|token| {
        token.is(pos::PERIOD)
            || token.is(pos::FINAL_PARTICLE)
            || token.is(pos::BRACKET_CLOSE)
            || semantic_class::has_sym(token.surface.sym(), SemClass::EllipsisPeriodMark)
    })
}

fn token_after_comma(tokens: &[Token], at: usize) -> Option<&Token> {
    let comma_width = usize::from(tokens.get(at).is_some_and(|token| token.is(pos::COMMA)));
    tokens.get(at + comma_width)
}

fn names_symmetric_relation(token: &Token) -> bool {
    semantic_class::has_text(token.lemma.text(), SemClass::SymmetricRelation)
}

fn bracket_to_is_quote(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let close = segment.span.start - 1;
    let end = segment.span.end;
    if !closes_quotation(&tokens[close]) {
        let clause_reported = !is_nominal_bracket_content(bracket_content(tokens, close))
            && tokens.get(end).is_some_and(|verb| verb.is(pos::VERB) && is_listed_or_governed_quote_verb(verb));
        return clause_reported || bracket_quote_verb_follows(tokens, end, is_listed_quote_verb);
    }
    if token_after_comma(tokens, end).is_some_and(opens_quotation) {
        return false;
    }
    if ends_sentence_at(tokens, end) {
        return true;
    }
    if is_nominal_bracket_content(bracket_content(tokens, close)) {
        return bracket_quote_verb_follows(tokens, end, is_listed_or_governed_quote_verb);
    }
    !tokens.get(end).is_some_and(names_symmetric_relation)
}

fn quote_suru_ends_clause(tokens: &[Token], noun_end: usize) -> bool {
    let mut rest = tokens.iter().skip(noun_end);
    let mut next = rest.next();
    if next.is_some_and(|token| token.is_surface(pos::CASE_PARTICLE, "に")) {
        next = rest.next();
    }
    next.is_none_or(|token| is_punctuation(token) || token.is_lemma(pos::VERB, "為る"))
}

fn closes_quotation(token: &Token) -> bool {
    matches!(token.surface.as_ref(), "」" | "』" | "”")
}

fn opens_quotation(token: &Token) -> bool {
    matches!(token.surface.as_ref(), "「" | "『" | "“")
}

fn is_role_shite(tokens: &[Token], at: usize, quoted: bool) -> bool {
    let quote_continues =
        quoted && tokens.get(at + 2).is_some_and(|after| after.is(pos::COMMA));
    tokens[at].is_lemma(pos::VERB, "為る")
        && tokens.get(at + 1).is_some_and(|te| te.is_te_de())
        && !quote_continues
}

fn is_subject_marker(token: &Token) -> bool {
    token.is_surface(pos::CASE_PARTICLE, "が") || token.is_lemma(pos::BINDING_PARTICLE, "は")
}

fn is_subject_noun_or_marker(tokens: &[Token], at: usize) -> bool {
    (tokens[at].is_noun_or_pronoun() && tokens.get(at + 1).is_some_and(is_subject_marker))
        || (is_subject_marker(&tokens[at]) && at > 0 && tokens[at - 1].is_noun_or_pronoun())
}

const BRACKET_QUOTE_SCAN_TOKENS: usize = 8;

fn is_object_phrase_token(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::SUFFIX)
        || token.is_surface(pos::CASE_PARTICLE, "の")
}

fn is_object_phrase_before_wo(tokens: &[Token], at: usize) -> bool {
    is_object_phrase_token(&tokens[at])
        && tokens[at..]
            .iter()
            .find(|token| !is_object_phrase_token(token))
            .is_some_and(|token| token.is_surface(pos::CASE_PARTICLE, "を"))
}

fn bracket_quote_verb_follows(
    tokens: &[Token],
    start: usize,
    is_quote_verb: fn(&Token) -> bool,
) -> bool {
    let quoted = start >= 2 && closes_quotation(&tokens[start - 2]);
    let mut object_skipped = false;
    for (offset, token) in tokens.iter().enumerate().skip(start).take(BRACKET_QUOTE_SCAN_TOKENS) {
        if token.is(pos::VERB) {
            let as_role = is_role_shite(tokens, offset, quoted);
            let bare_suru_object = object_skipped && token.is_lemma(pos::VERB, "為る");
            return !as_role && !bare_suru_object && is_quote_verb(token);
        }
        if (token.is(pos::NOUN) || token.is(pos::ADJECTIVAL_NOUN))
            && semantic_class::has_sym(token.lemma.sym(), SemClass::QuoteSuru)
        {
            if tokens.get(offset + 1).is_some_and(|next| next.is_surface(pos::CASE_PARTICLE, "を")) {
                continue;
            }
            return quote_suru_ends_clause(tokens, offset + 1);
        }
        if is_subject_noun_or_marker(tokens, offset) {
            continue;
        }
        if offset > start && token.is_surface(pos::CASE_PARTICLE, "を") {
            object_skipped = true;
            continue;
        }
        if is_object_phrase_before_wo(tokens, offset) {
            continue;
        }
        if !(token.is(pos::ADVERB)
            || token.is(pos::PREFIX)
            || token.is(pos::ADJECTIVE) && token.form.is(JaForm::Continuative))
        {
            return false;
        }
    }
    false
}
