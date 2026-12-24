use crate::semantic_class::{self, SemClass};
use crate::token::{CopulaForm, pos};
use crate::ja_form::{CForm, JaForm};
use super::*;
use crate::transfer::grammar::nominal_chain::{is_first_person_content, is_second_person_content};
use crate::transfer::construction::{KamoPrefix, KamoShireru, kamo_adverb_shape};
use crate::transfer::spoken_gloss::{WordSite, voice_content_words};

fn has_copula_quote_tail(function: &[Token]) -> bool {
    match function {
        [da, to, ..] if da.is_copula(CopulaForm::Plain) && to.is_enumeration_to() => true,
        [ja, nai, rest @ ..]
            if ja.is_ja_contracted()
                && nai.is_nai_adjective()
                && nai.form.is(JaForm::Terminal)
                && match rest {
                    [quote] => {
                        quote.is_enumeration_to()
                            || quote.is_surface(pos::ADVERBIAL_PARTICLE, "って")
                    }
                    [ka, quote] => {
                        ka.is_lemma(pos::FINAL_PARTICLE, "か")
                            && (quote.is_enumeration_to()
                                || quote.is_surface(pos::ADVERBIAL_PARTICLE, "って"))
                    }
                    _ => false,
                } =>
        {
            true
        }
        [da, ta, to, ..]
            if da.is_copula(CopulaForm::PlainPast)
                && ta.is_ta_aux()
                && to.is_enumeration_to() =>
        {
            true
        }
        _ => false,
    }
}

fn has_de_wa_nai_quote_tail(function: &[Token]) -> bool {
    matches!(
        function,
        [de, wa, nai, rest @ ..]
            if de.is_de_copula_or_case()
                && wa.is_lemma(pos::BINDING_PARTICLE, "は")
                && nai.is_nai_adjective()
                && nai.form.is(JaForm::Terminal)
                && match rest {
                    [quote] => quote.is_enumeration_to(),
                    [ka, quote] => {
                        ka.is_lemma(pos::FINAL_PARTICLE, "か") && quote.is_enumeration_to()
                    }
                    _ => false,
                }
    )
}

fn adverbial_sentence_cues(tokens: &[Token], bunsetsu: &Bunsetsu, next: &NextContext<'_>) -> grammar::SentenceCues {
    let head_asks = bunsetsu
        .content
        .end
        .checked_sub(1)
        .is_some_and(|head| {
            grammar::interrogative_cue(tokens, head) && !grammar::is_indefinite_interrogative(tokens, head)
        });
    grammar::SentenceCues {
        wh_before: head_asks,
        wh_scope_before: head_asks,
        concessive_cue: next.sentence.concessive_cue,
        tte_reported: next.sentence.tte_reported,
        tte_insisted: next.sentence.tte_insisted,
        ..Default::default()
    }
}

fn adverbial_quote_next<'a>(tokens: &[Token], bunsetsu: &Bunsetsu, next: &NextContext<'a>) -> QuoteNextContext<'a> {
    let has_copula_quote_tail = has_copula_quote_tail(bunsetsu.function(tokens));
    let has_de_wa_nai_quote_tail = has_de_wa_nai_quote_tail(bunsetsu.function(tokens));
    QuoteNextContext::adverbial(
        next.site.adverbial_view(),
        adverbial_sentence_cues(tokens, bunsetsu, next),
        grammar::QuoteFollow {
            facts: next.quote.facts.carried_only(),
            nominal_head: next.quote.nominal_head,
            tte_quote_withheld: next.quote.tte_quote_withheld
                || !(has_copula_quote_tail || has_de_wa_nai_quote_tail),
            copula_quote_withheld: next.quote.copula_quote_withheld || !has_copula_quote_tail,
        },
        grammar::FollowCues {
            facts: next.follow.facts.carried_only(),
            orphan_no_follows: next.follow.orphan_no_follows,
            ..Default::default()
        },
        next.darou_quote_site(),
        grammar::nominal_chain::AdverbialNextCues {
            is_shireru: next.next_is_shireru(),
            is_time_head: next.quote_cue(grammar::QuoteCue::TimeHead),
            is_remote_copula_quote: next.quote_cue(grammar::QuoteCue::RemoteCopulaQuote),
        },
    )
}

fn naze_nara_phrase(content: &Token, function: &[Token]) -> Option<NominalChainMatch> {
    if content.is_lemma(pos::ADVERB, "何故")
        && let [only_function] = function
        && only_function.is_da_aux()
        && only_function.form.is_plain(JaForm::Conditional)
    {
        return Some(NominalChainMatch::fixed("왜냐하면", "lex.naze_nara"));
    }
    None
}

fn kanarazu_shimo_phrase(content: &Token, function: &[Token]) -> Option<NominalChainMatch> {
    if content.is_lemma(pos::ADVERB, "必ず")
        && let [only_function] = function
        && only_function.is_surface(pos::ADVERBIAL_PARTICLE, "しも")
    {
        return Some(NominalChainMatch::fixed("반드시", "lex.kanarazu_shimo"));
    }
    None
}

fn sugu_nidemo_phrase(content: &Token, function: &[Token]) -> Option<NominalChainMatch> {
    if content.is_lemma(pos::ADVERB, "直ぐ")
        && let [ni, de, mo] = function
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && de.is_da_aux()
        && de.form.is_plain(JaForm::Continuative)
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
    {
        return Some(NominalChainMatch::fixed("당장이라도", "lex.sugu_nidemo"));
    }
    None
}

fn yoku_phrase(content: &Token, bare: bool, next: &NextContext<'_>) -> Option<NominalChainMatch> {
    if content.is(pos::ADVERB) && content.lemma.as_str() == "良く" && bare {
        let text = if next.kind() == Some(BunsetsuKind::Predicate) && next.next_is_frequency_verb() {
            "자주"
        } else {
            "잘"
        };
        return Some(NominalChainMatch::fixed(text, "lex.yoku"));
    }
    None
}

fn single_adverb_phrase(
    dictionary: &Dictionary,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
    next: &NextContext<'_>,
) -> Option<NominalChainMatch> {
    let [only_content] = &tokens[bunsetsu.content.start..bunsetsu.content.end] else {
        return None;
    };
    if let Some(chain) = discourse_adverb_desu_ne_tail(
        dictionary,
        only_content.surface.as_ref(),
        bunsetsu.function(tokens),
        quote_next,
        bunsetsu,
    ) {
        return Some(chain);
    }
    let function = &tokens[bunsetsu.content.end..bunsetsu.function.end];
    naze_nara_phrase(only_content, function)
        .or_else(|| kanarazu_shimo_phrase(only_content, function))
        .or_else(|| sugu_nidemo_phrase(only_content, function))
        .or_else(|| yoku_phrase(only_content, bunsetsu.content.end == bunsetsu.function.end, next))
}

const ONLY_SUFFIX: &str = "뿐";

fn adverb_kamo(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    words: &[grammar::nominal_chain::NominalWord],
    case_free_noun: Option<&str>,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let [adverb] = words else {
        return None;
    };
    let host = case_free_noun.unwrap_or(&adverb.korean);
    let mut shape = kamo_adverb_shape(
        bunsetsu.content(tokens),
        bunsetsu.function(tokens),
        KamoShireru::from(quote_next.next_is_shireru()),
        quote_next.kind() == Some(BunsetsuKind::Predicate),
    )?;
    let mut host = host.to_owned();
    if shape.prefix == KamoPrefix::Dake {
        shape.prefix = KamoPrefix::None;
        host.push_str(ONLY_SUFFIX);
    }
    grammar::nominal_chain::kamo_nominal_from_base(grammar::nominal_chain::kamo_noun_base(&host), &host, &shape)
}

pub fn interpret_adverbial_chain(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    next: NextContext<'_>,
    site: WordSite,
    demonstrative_delegate: impl FnOnce() -> Option<NominalChainMatch>,
) -> Option<NominalChainMatch> {
    if bunsetsu.content.is_empty() {
        return None;
    }
    let quote_next = adverbial_quote_next(tokens, bunsetsu, &next);
    if let Some(chain) = grammar::nominal_chain::interpret_sou_rashii(tokens, bunsetsu, quote_next) {
        return Some(chain);
    }
    if let Some(chain) = grammar::nominal_chain::interpret_demonstrative_adverb_predicate(
        tokens, bunsetsu, quote_next,
    ) {
        return Some(chain);
    }
    if let Some(chain) = demonstrative_delegate() {
        return Some(chain);
    }
    if let Some(chain) = single_adverb_phrase(dictionary, tokens, bunsetsu, quote_next, &next) {
        return Some(chain);
    }
    let content_tokens = &tokens[bunsetsu.content.start..bunsetsu.content.end];
    let mut words: Vec<grammar::nominal_chain::NominalWord> = content_tokens
        .iter()
        .map(|token| grammar::nominal_chain::default_word(dictionary, token))
        .collect();
    let case_free_noun = grammar::nominal_chain::adverbial_noun_stem(&words, content_tokens);
    if let Some(noun) = &case_free_noun
        && let Some(tail) =
            grammar::nominal_chain::adverb_copula_de_tail(tokens, bunsetsu, quote_next)
    {
        words[0].set_text(noun.as_str());
        let mut chain = NominalChainMatch {
            model_kept_genitive: false,
            spoken_drops_genitive: false,
            effect: grammar::nominal_chain::ChainEffect::Plain,
            words,
            particles: Vec::new(),
            tail,
            rule_id: "chain.adverbial",
        };
        let function = bunsetsu.function(tokens);
        grammar::nominal_chain::predicate_over_adverb_gloss(
            &mut chain,
            content_tokens,
            function,
            dictionary,
        );
        voice_content_words(&mut chain.words, content_tokens, site);
        return Some(chain);
    }
    if let Some(chain) = adverb_kamo(tokens, bunsetsu, &words, case_free_noun.as_deref(), quote_next) {
        return Some(chain);
    }
    let (mut particles, tail) =
        interpret_adverbial_particles(origins, tokens, bunsetsu, quote_next)?;
    let effect = if tail == grammar::nominal_chain::NominalTail::None {
        grammar::nominal_chain::drop_adverb_case(
            &mut words,
            content_tokens,
            &mut particles,
            &next,
        )
    } else {
        grammar::nominal_chain::ChainEffect::Plain
    };
    if let Some(noun) = case_free_noun
        && !particles.is_empty()
        && !grammar::nominal_chain::function_opens_with_de(tokens, bunsetsu)
    {
        words[0].set_text(noun);
    }
    let mut chain = NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect,
        words,
        particles,
        tail,
        rule_id: "chain.adverbial",
    };
    let function = bunsetsu.function(tokens);
    grammar::nominal_chain::predicate_over_adverb_gloss(
        &mut chain,
        content_tokens,
        function,
        dictionary,
    );
    voice_content_words(&mut chain.words, content_tokens, site);
    Some(chain)
}

pub fn is_punctuation(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) || token.is(pos::SYMBOL)
}

pub fn is_mark_punctuation(token: &Token) -> bool {
    is_punctuation(token) && !token.is(pos::SYMBOL_CHARACTER)
}

pub fn is_small_kana_tail(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL_GENERAL) && kana::is_small_kana_run(&token.surface)
}

fn word_follows_mark(origins: Origins, tokens: &[Token], mark_index: usize) -> bool {
    let after = mark_index + 1;
    tokens.get(after).is_some_and(|word| !is_punctuation(word) && !origins.gap_before(after))
}

pub fn final_run_closes_before(origins: Origins, tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_none_or(|next| {
        !next.is_particle_or_aux()
            && !(next.is_word_joining_mark() && word_follows_mark(origins, tokens, index))
    })
}

pub fn is_ne_class_only_function(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let function_tokens = &tokens[segment.function.start..segment.function.end];
    if function_tokens.is_empty() {
        return false;
    }
    function_tokens.iter().enumerate().all(|(i, token)| {
        if i == 0 {
            token.is_lemma(pos::FINAL_PARTICLE, "ね") && !token.has_wave_dash()
        } else {
            token.is(pos::SUPPLEMENTARY_SYMBOL)
        }
    })
}

fn is_person_set_or_adverbial_word(previous: &Token) -> bool {
    semantic_class::has_exact_lemma(previous, SemClass::PhrasePersonSetLemma)
        || semantic_class::has_sym(previous.surface.sym(), SemClass::PhrasePersonSetSurface)
}

const VOCATIVE_MAX_TOKENS: usize = 3;

#[derive(Clone, Copy)]
enum DoushitaMood {
    Plain,
    Polite,
    Wondering,
    Conjecture,
    PoliteConjecture,
    Indirect,
    Quoted,
    Reported,
    ReportedPolite,
}

struct DoushitaKorean {
    state: &'static str,
    occurrence: &'static str,
    thing: &'static str,
    topic: &'static str,
}

impl DoushitaKorean {
    fn alike(words: &'static str) -> Self {
        Self { state: words, occurrence: words, thing: words, topic: words }
    }
}

impl DoushitaMood {
    fn korean(self) -> DoushitaKorean {
        let (state, occurrence, thing, topic) = match self {
            Self::Plain => ("왜 그래", "무슨 일이야", "어떻게 된 거야", "어쨌어"),
            Self::Polite => ("왜 그래요", "무슨 일이에요", "어떻게 된 거예요", "어쨌어요"),
            Self::Wondering => ("무슨 일이지", "무슨 일이지", "어떻게 된 걸까", "어쨌을까"),
            Self::Conjecture => ("왜 그러지", "무슨 일이지", "어떻게 된 거지", "어쨌지"),
            Self::PoliteConjecture => {
                ("무슨 일일까요", "무슨 일일까요", "어떻게 된 걸까요", "어쨌을까요")
            }
            Self::Indirect => ("무슨 일인지", "무슨 일인지", "어떻게 된 건지", "어쨌는지"),
            Self::Quoted => {
                ("무슨 일인가 하고", "무슨 일인가 하고", "어떻게 된 건가 하고", "어쨌나 하고")
            }
            Self::Reported => return DoushitaKorean::alike("어쨌다는 거야"),
            Self::ReportedPolite => return DoushitaKorean::alike("어쨌다는 거예요"),
        };
        DoushitaKorean { state, occurrence, thing, topic }
    }
}

#[derive(Clone, Copy)]
enum DoushitaLead {
    State,
    Occurrence,
    Topic,
}

pub fn doushita_phrase(tokens: &[Token], start: usize) -> Option<(&'static str, usize)> {
    if !tokens.get(start).is_some_and(is_dou_adverb) {
        return None;
    }
    let lead = doushita_lead(tokens, start)?;
    let close = doushita_close(tokens, start + 1)?;
    let consumed = close.end - start;
    let korean = close.mood.korean();
    let bare_common_noun_before = start > 0 && {
        let previous = &tokens[start - 1];
        previous.is(pos::NOUN_COMMON_GENERAL) && !is_person_set_or_adverbial_word(previous)
    };
    if !bare_common_noun_before {
        let words = match lead {
            DoushitaLead::State => korean.state,
            DoushitaLead::Occurrence => korean.occurrence,
            DoushitaLead::Topic => korean.topic,
        };
        return Some((words, consumed));
    }
    tokens.get(close.end).is_none_or(is_punctuation).then_some((korean.thing, consumed))
}

struct DoushitaClose {
    mood: DoushitaMood,
    end: usize,
}

fn is_dou_adverb(token: &Token) -> bool {
    token.is_lemma(pos::ADVERB, "どう")
        && semantic_class::has_sym(token.surface.sym(), SemClass::PhraseDouSurface)
}

fn is_phrase_particle(token: &Token) -> bool {
    token.is(pos::CASE_PARTICLE)
        || token.is(pos::BINDING_PARTICLE)
        || token.is(pos::ADVERBIAL_PARTICLE)
}

fn is_thing_marker(token: &Token) -> bool {
    token.is_surface(pos::BINDING_PARTICLE, "は") || token.is_surface(pos::CASE_PARTICLE, "を")
}

fn doushita_lead(tokens: &[Token], start: usize) -> Option<DoushitaLead> {
    let Some(mut at) = start.checked_sub(1) else {
        return Some(DoushitaLead::State);
    };
    if tokens[at].is(pos::COMMA) && at > 0 && is_thing_marker(&tokens[at - 1]) {
        at -= 1;
    }
    let previous = &tokens[at];
    if previous.is(pos::CONJUNCTION) {
        return None;
    }
    if !is_phrase_particle(previous) || previous.surface.as_ref() == "より" {
        return Some(DoushitaLead::State);
    }
    particle_lead(tokens, at)
}

fn particle_lead(tokens: &[Token], at: usize) -> Option<DoushitaLead> {
    let particle = &tokens[at];
    let host_at = at.checked_sub(1)?;
    let host = &tokens[host_at];
    if particle.is(pos::BINDING_PARTICLE) {
        if is_phrase_particle(host) {
            return particle_lead(tokens, host_at);
        }
        return topic_lead(&tokens[..at], particle);
    }
    if points_at_thing(host) {
        return None;
    }
    if particle.is_surface(pos::CASE_PARTICLE, "で") {
        return Some(DoushitaLead::Occurrence);
    }
    if particle.is_surface(pos::CASE_PARTICLE, "から") {
        let after_action = host.is(pos::CONJUNCTIVE_PARTICLE) || is_deictic_place(host);
        return (!after_action).then_some(DoushitaLead::State);
    }
    if particle.is_surface(pos::CASE_PARTICLE, "に") {
        return is_time_or_place(host).then_some(DoushitaLead::Occurrence);
    }
    if particle.is_surface(pos::ADVERBIAL_PARTICLE, "まで") {
        if is_time_or_place(host) {
            return Some(DoushitaLead::Occurrence);
        }
        return is_person_host(host).then_some(DoushitaLead::State);
    }
    if particle.is_surface(pos::CASE_PARTICLE, "が") {
        return Some(DoushitaLead::Topic);
    }
    None
}

fn topic_lead(before: &[Token], particle: &Token) -> Option<DoushitaLead> {
    let host = before.last()?;
    let contrasts = particle.surface.as_ref() == "は";
    if ends_with_speech_participant(before) {
        return Some(DoushitaLead::State);
    }
    if is_time_or_place(host) {
        return Some(if contrasts { DoushitaLead::Occurrence } else { DoushitaLead::State });
    }
    if contrasts {
        return Some(DoushitaLead::Topic);
    }
    is_person_host(host).then_some(DoushitaLead::State)
}

fn ends_with_speech_participant(before: &[Token]) -> bool {
    (1..=2).filter_map(|length| before.len().checked_sub(length)).any(|from| {
        is_first_person_content(&before[from..]) || is_second_person_content(&before[from..])
    })
}

fn points_at_thing(token: &Token) -> bool {
    semantic_class::has_exact_lemma(token, SemClass::DeicticThingPronoun)
        || semantic_class::has_sym(token.surface.sym(), SemClass::KoreArePronounSurface)
}

fn is_deictic_place(token: &Token) -> bool {
    semantic_class::has_sym(token.lemma.sym(), SemClass::DeicticPlacePronounNear)
}

fn is_time_or_place(token: &Token) -> bool {
    let is_time_noun = token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !is_person_set_or_adverbial_word(token)
        && !semantic_class::has_sym(token.lemma.sym(), SemClass::TimeStateNoun)
        && !semantic_class::has_sym(token.lemma.sym(), SemClass::TimeHeadNoun)
        && !semantic_class::has_sym(token.lemma.sym(), SemClass::YoriTimeReferenceNoun);
    is_time_noun
        || semantic_class::has_sym(token.lemma.sym(), SemClass::FromTimeSpanLemma)
        || is_deictic_place(token)
}

fn is_person_host(token: &Token) -> bool {
    token.is(pos::PRONOUN)
        || token.is(pos::NOUN_PROPER_PERSON)
        || token.is(pos::SUFFIX_NOMINAL)
        || semantic_class::has_sym(token.lemma.sym(), SemClass::Person)
        || is_person_set_or_adverbial_word(token)
}

fn is_suru(token: &Token, has_form: fn(CForm) -> bool) -> bool {
    token.is_lemma(pos::VERB, "為る") && has_form(token.form)
}

fn is_ka_particle(token: &Token) -> bool {
    token.is_surface(pos::PARTICLE, "か")
}

fn ends_sentence(token: &Token) -> bool {
    is_punctuation(token) && !token.is(pos::COMMA)
}

fn quote_continues(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_some_and(|token| {
        token.is_surface(pos::CASE_PARTICLE, "と") || token.is_tte_quote()
    }) && tokens.get(at + 1).is_some_and(|next| !ends_sentence(next))
}

fn quoted_close(at: usize) -> DoushitaClose {
    DoushitaClose { mood: DoushitaMood::Quoted, end: at + 1 }
}

fn is_completive_aux(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "ちゃう") || token.is_lemma(pos::AUX_VERB, "ちまう")
}

fn is_yo_final(token: &Token) -> bool {
    token.is_surface(pos::FINAL_PARTICLE, "よ")
}

fn is_phrase_no_particle(token: &Token) -> bool {
    token.is(pos::PARTICLE)
        && semantic_class::has_sym(token.surface.sym(), SemClass::PhraseNoParticleSurface)
        && token.lemma.as_ref() == "の"
}

fn is_vocative_word(token: &Token) -> bool {
    (token.is(pos::NOUN)
        && !token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !token.is(pos::NOUN_AUX_STEM)
        && !token.is_formal_noun())
        || token.is(pos::PREFIX)
        || token.is(pos::SUFFIX_NOMINAL)
}

fn at_clause_end(tokens: &[Token], at: usize) -> bool {
    if tokens.get(at).is_none_or(is_punctuation) {
        return true;
    }
    let vocative = tokens
        .iter()
        .skip(at)
        .take(VOCATIVE_MAX_TOKENS)
        .take_while(|token| is_vocative_word(token))
        .count();
    vocative > 0 && tokens.get(at + vocative).is_none_or(is_punctuation)
}

fn index_past_optional(
    tokens: &[Token],
    at: usize,
    is_optional: impl FnOnce(&Token) -> bool,
) -> usize {
    at + usize::from(tokens.get(at).is_some_and(is_optional))
}

fn clause_end_at_or_past(
    tokens: &[Token],
    at: usize,
    is_closer: impl FnOnce(&Token) -> bool,
) -> Option<usize> {
    if at_clause_end(tokens, at) {
        return Some(at);
    }
    (tokens.get(at).is_some_and(is_closer) && at_clause_end(tokens, at + 1)).then_some(at + 1)
}

fn close_at(tokens: &[Token], end: usize, mood: DoushitaMood) -> Option<DoushitaClose> {
    at_clause_end(tokens, end).then_some(DoushitaClose { mood, end })
}

fn quotable_close(tokens: &[Token], at: usize, mood: DoushitaMood) -> Option<DoushitaClose> {
    let end = index_past_optional(tokens, at, |token| token.is(pos::FINAL_PARTICLE));
    if quote_continues(tokens, end) {
        return Some(quoted_close(end));
    }
    close_at(tokens, end, mood)
}

fn polite_close(tokens: &[Token], at: usize) -> Option<DoushitaClose> {
    let end = index_past_optional(tokens, at, is_ka_particle);
    close_at(tokens, end, DoushitaMood::Polite)
}

fn spells_honorific_polite_past(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_some_and(|token| is_suru(token, |form| form == CForm::IRREALIS_SA))
        && tokens.get(at + 1).is_some_and(|token| token.is_lemma(pos::AUX_VERB, "れる"))
        && tokens.get(at + 2).is_some_and(Token::is_masu)
        && tokens.get(at + 3).is_some_and(Token::is_ta_aux_surface)
}

fn explanatory_no_close(tokens: &[Token], at: usize) -> Option<DoushitaClose> {
    if let Some(end) = clause_end_at_or_past(tokens, at, |token| {
        is_yo_final(token) || token.is_surface(pos::FINAL_PARTICLE, "さ")
    }) {
        return Some(DoushitaClose { mood: DoushitaMood::Plain, end });
    }
    let copula = tokens.get(at)?;
    if copula.is_copula(CopulaForm::Plain) {
        let end = index_past_optional(tokens, at + 1, |token| {
            is_yo_final(token) || token.is_surface(pos::FINAL_PARTICLE, "い")
        });
        return close_at(tokens, end, DoushitaMood::Plain);
    }
    if copula.is_copula(CopulaForm::Polite) {
        return polite_close(tokens, at + 1);
    }
    wondering_close(tokens, at)
}

fn wondering_close(tokens: &[Token], at: usize) -> Option<DoushitaClose> {
    let head = tokens.get(at)?;
    let past_ka = index_past_optional(tokens, at + 1, is_ka_particle);
    if head.is_surface(pos::FINAL_PARTICLE, "かしら") {
        return quotable_close(tokens, at + 1, DoushitaMood::Wondering);
    }
    if head.is_copula(CopulaForm::Conjecture) {
        return quotable_close(tokens, past_ka, DoushitaMood::Conjecture);
    }
    if head.is_copula(CopulaForm::PoliteConjecture) {
        return quotable_close(tokens, past_ka, DoushitaMood::PoliteConjecture);
    }
    if is_ka_particle(head) {
        return after_ka_close(tokens, at + 1);
    }
    None
}

fn after_ka_close(tokens: &[Token], at: usize) -> Option<DoushitaClose> {
    if tokens.get(at).is_none_or(ends_sentence) {
        return Some(DoushitaClose { mood: DoushitaMood::Wondering, end: at });
    }
    let next = &tokens[at];
    if next.is_surface(pos::FINAL_PARTICLE, "い") {
        return close_at(tokens, at + 1, DoushitaMood::Plain);
    }
    if next.is(pos::FINAL_PARTICLE) {
        return quotable_close(tokens, at, DoushitaMood::Wondering);
    }
    if quote_continues(tokens, at) {
        return Some(quoted_close(at));
    }
    Some(DoushitaClose { mood: DoushitaMood::Indirect, end: at })
}

fn plain_past_close(tokens: &[Token], at: usize) -> Option<DoushitaClose> {
    if let Some(end) = clause_end_at_or_past(tokens, at, is_yo_final) {
        return Some(DoushitaClose { mood: DoushitaMood::Plain, end });
    }
    let explains = |token: &Token| {
        is_phrase_no_particle(token)
            || semantic_class::has_sym(token.lemma.sym(), SemClass::WakeNoun)
    };
    if let Some(close) = reported_close(tokens, at) {
        return Some(close);
    }
    if !tokens.get(at).is_some_and(explains) {
        return None;
    }
    explanatory_no_close(tokens, at + 1)
}

fn reported_close(tokens: &[Token], at: usize) -> Option<DoushitaClose> {
    let quote = tokens.get(at)?;
    let quotes =
        quote.is_surface(pos::PARTICLE, "と") || quote.is_surface(pos::PARTICLE, "って");
    if !quotes || !tokens.get(at + 1)?.is_say_verb() {
        return None;
    }
    let after_no = index_past_optional(tokens, at + 2, is_phrase_no_particle);
    let close = explanatory_no_close(tokens, after_no)?;
    let mood = match close.mood {
        DoushitaMood::Plain => DoushitaMood::Reported,
        DoushitaMood::Polite => DoushitaMood::ReportedPolite,
        _ => return None,
    };
    Some(DoushitaClose { mood, end: close.end })
}

fn suru_past_close(tokens: &[Token], at: usize) -> Option<DoushitaClose> {
    let at = index_past_optional(tokens, at, is_completive_aux);
    let head = tokens.get(at)?;
    if head.is_masu() && head.form.is_plain(JaForm::Continuative) {
        if !tokens.get(at + 1).is_some_and(Token::is_ta_aux_surface) {
            return None;
        }
        return polite_close(tokens, at + 2);
    }
    if !head.is_ta_aux_surface() {
        return None;
    }
    plain_past_close(tokens, at + 1)
}

fn doushita_close(tokens: &[Token], suru_at: usize) -> Option<DoushitaClose> {
    let suru = tokens.get(suru_at)?;
    if spells_honorific_polite_past(tokens, suru_at) {
        return polite_close(tokens, suru_at + 4);
    }
    if !is_suru(suru, CForm::is_stem_continuative) {
        return None;
    }
    suru_past_close(tokens, suru_at + 1)
}
