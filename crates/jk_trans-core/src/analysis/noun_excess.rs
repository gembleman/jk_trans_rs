use crate::ja_form::{CForm, JaForm};
use crate::semantic_class::{self, SemClass};
use crate::token::{CType, CopulaForm, Token, pos};
use crate::transfer::normalize::NormalizedToken;

const EXCESS_VERB: &str = "過ぎる";
const EXCESS_SUFFIX: &str = "過ぎ";
const EXCESS_ADVERB: &str = "余りに";
pub const REASON_PARTICLE: &str = "から";
const EXCESS_KANA: &str = "スギ";
const POLITE_AUX: &str = "ます";
pub const POLITE_COPULA: &str = "です";

enum ExcessReading {
    Voice,
    VoiceEnd,
    VoicePast,
    VoicePolitePast,
    AdverbOnly,
    PoliteCopula,
    Reason,
    Denied,
    PolitelyDenied,
    Copula(&'static str, &'static str, CForm),
}

const LONGEST_FOLLOW: usize = 2;
const CONNECTIVE_COPULA: ExcessReading = ExcessReading::Copula("で", "デ", CForm::CONTINUATIVE_GENERAL);
const TERMINAL_COPULA: ExcessReading = ExcessReading::Copula("だ", "ダ", CForm::TERMINAL_GENERAL);

pub fn read_noun_excess(tokens: &[NormalizedToken]) -> Option<Vec<NormalizedToken>> {
    if !tokens.iter().any(|token| marks_excess(&token.token)) {
        return None;
    }
    let mut result: Vec<NormalizedToken> = Vec::with_capacity(tokens.len() + 1);
    for (at, token) in tokens.iter().enumerate() {
        let mut token = token.clone();
        for distance in 1..=LONGEST_FOLLOW {
            if let Some(reading) = at.checked_sub(distance).and_then(|before| excess_reading(tokens, before)) {
                follow_excess(&mut token.token, &reading, distance);
            }
        }
        let closes_polite_excess = at
            .checked_sub(1)
            .and_then(|before| excess_reading(tokens, before))
            .is_some_and(|reading| matches!(reading, ExcessReading::VoicePolitePast));
        match excess_reading(tokens, at) {
            Some(reading) => write_excess(token, reading, &mut result),
            None if closes_polite_excess => result.extend(polite_past(token)),
            None => result.push(token),
        }
    }
    Some(result)
}

pub fn is_fronted_excess(token: &Token) -> bool {
    token.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, EXCESS_SUFFIX) && token.orth_base.as_ref() == EXCESS_ADVERB
}

pub fn takes_excess(host: &Token) -> bool {
    host.is(pos::NOUN_COMMON_GENERAL)
        || host.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        || host.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
        || host.is(pos::NOUN_COMMON_SURU_CAPABLE)
        || host.is(pos::ADJECTIVAL_NOUN_GENERAL)
        || host.is(pos::SUFFIX_ADJECTIVAL_NOUN)
        || host.is(pos::SUFFIX_NOMINAL_GENERAL)
}

pub fn is_voice(token: &Token) -> bool {
    token.is_passive_aux() || token.is_causative_aux()
}

fn negates_voice(tokens: &[NormalizedToken], at: usize) -> bool {
    tokens[at].token.is_lemma(pos::AUX_VERB, "ない")
        && at.checked_sub(1).is_some_and(|before| is_voice(&tokens[before].token))
}

fn marks_excess(token: &Token) -> bool {
    (token.is(pos::VERB_NON_INDEPENDENT) && token.lemma.as_ref() == EXCESS_VERB)
        || token.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, EXCESS_SUFFIX)
}

fn excess_reading(tokens: &[NormalizedToken], at: usize) -> Option<ExcessReading> {
    let excess = &tokens[at].token;
    if !marks_excess(excess) {
        return None;
    }
    let host = &tokens[at.checked_sub(1)?].token;
    let is_verb = excess.is(pos::VERB_NON_INDEPENDENT);
    if is_voice(host) || negates_voice(tokens, at - 1) {
        return if is_verb { Some(ExcessReading::Voice) } else { voice_excess_closing(&tokens[at + 1..]) };
    }
    if !takes_excess(host) {
        return None;
    }
    let next = tokens.get(at + 1).map(|next| &next.token);
    let ends_sentence = closes_sentence(next);
    if !is_verb {
        return Some(if ends_sentence { TERMINAL_COPULA } else { ExcessReading::AdverbOnly });
    }
    let joins_noun = next.is_some_and(|next| {
        next.is_da_or_desu_aux() || next.is_surface(pos::ADVERBIAL_PARTICLE, "か") || next.is_lemma(pos::AUX_VERB, "らしい")
    });
    if joins_noun {
        return Some(ExcessReading::AdverbOnly);
    }
    match excess.form.function {
        JaForm::Terminal => Some(TERMINAL_COPULA),
        JaForm::Adnominal if ends_sentence => Some(TERMINAL_COPULA),
        JaForm::Adnominal => Some(ExcessReading::Copula("な", "ナ", CForm::ADNOMINAL_GENERAL)),
        JaForm::Conditional => Some(ExcessReading::Copula("なら", "ナラ", CForm::CONDITIONAL_GENERAL)),
        JaForm::Irrealis if next.is_some_and(Token::is_nai) => Some(ExcessReading::Denied),
        JaForm::Irrealis if !next.is_some_and(Token::is_te_de) => None,
        JaForm::Irrealis | JaForm::Continuative => continuative_reading(next, tokens.get(at + 2).map(|after| &after.token)),
        _ => None,
    }
}

fn closes_sentence(next: Option<&Token>) -> bool {
    next.is_none_or(|next| next.is(pos::FINAL_PARTICLE) || next.is(pos::SUPPLEMENTARY_SYMBOL))
}

fn voice_excess_closing(rest: &[NormalizedToken]) -> Option<ExcessReading> {
    let next = rest.first().map(|next| &next.token);
    if closes_sentence(next) {
        return Some(ExcessReading::VoiceEnd);
    }
    let copula = next?;
    let after = rest.get(1).map(|after| &after.token);
    let closes = copula.form.is(JaForm::Terminal)
        && (closes_sentence(after) || after.is_some_and(|after| after.is_surface(pos::ADVERBIAL_PARTICLE, "って")));
    if !closes {
        return None;
    }
    if copula.is_copula(CopulaForm::Polite) {
        return Some(ExcessReading::VoicePolitePast);
    }
    copula.is_da_aux().then_some(ExcessReading::VoicePast)
}

fn continuative_reading(next: Option<&Token>, after: Option<&Token>) -> Option<ExcessReading> {
    let Some(next) = next else {
        return Some(CONNECTIVE_COPULA);
    };
    if next.is_lemma(pos::AUX_VERB, POLITE_AUX) {
        if !next.form.is(JaForm::Irrealis) {
            return Some(ExcessReading::PoliteCopula);
        }
        return after.is_some_and(is_polite_negator).then_some(ExcessReading::PolitelyDenied);
    }
    if next.is_ta_aux() || next.is_lemma(pos::ADVERBIAL_PARTICLE, "たり") {
        return Some(ExcessReading::Copula("だっ", "ダッ", CForm::CONTINUATIVE_SOKUONBIN));
    }
    if next.is_te_de() {
        let holds_state = after.is_some_and(|after| {
            after.is(pos::BINDING_PARTICLE) || after.is(pos::VERB_NON_INDEPENDENT)
        });
        return Some(if holds_state { CONNECTIVE_COPULA } else { ExcessReading::Reason });
    }
    (!next.is(pos::AUX_VERB)).then_some(CONNECTIVE_COPULA)
}

fn is_polite_negator(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "ず") && token.surface.as_ref() == "ん"
}

fn deny(next: &mut Token) {
    next.pos = pos!("形容詞-非自立可能");
    next.lemma = "無い".into();
    next.conjugation_type = ctype!("形容詞");
}

fn make_polite_copula(token: &mut Token) {
    token.lemma = POLITE_COPULA.into();
    token.conjugation_type = ctype!("助動詞-デス");
}

fn make_past(token: &mut Token) {
    token.lemma = "た".into();
    token.conjugation_type = ctype!("助動詞-タ");
    token.form = CForm::TERMINAL_GENERAL;
}

fn cut_after_first_char(surface: &str) -> Option<usize> {
    surface.char_indices().nth(1).map(|(offset, _)| offset)
}

fn polite_past(copula: NormalizedToken) -> Vec<NormalizedToken> {
    let Some(cut) = cut_after_first_char(&copula.token.surface) else {
        return vec![copula];
    };
    let middle = copula.source_range.start + cut;
    let mut polite = copula.clone();
    polite.source_range.end = middle;
    polite.token.surface = copula.token.surface[..cut].into();
    polite.token.lemma = POLITE_AUX.into();
    polite.token.conjugation_type = ctype!("助動詞-マス");
    polite.token.form = CForm::CONTINUATIVE_GENERAL;
    let mut past = copula;
    past.source_range.start = middle;
    past.token.surface = past.token.surface[cut..].into();
    make_past(&mut past.token);
    vec![polite, past]
}

fn follow_excess(next: &mut Token, reading: &ExcessReading, distance: usize) {
    match (reading, distance) {
        (ExcessReading::PoliteCopula, 1) => make_polite_copula(next),
        (ExcessReading::VoicePast, 1) => make_past(next),
        (ExcessReading::Reason, 1) => next.lemma = REASON_PARTICLE.into(),
        (ExcessReading::Denied, 1) => deny(next),
        (ExcessReading::PolitelyDenied, 1) => {
            deny(next);
            next.form = CForm::TERMINAL_GENERAL;
        }
        (ExcessReading::PolitelyDenied, 2) => {
            make_polite_copula(next);
            next.form = CForm::TERMINAL_GENERAL;
        }
        _ => {}
    }
}

fn write_excess(excess: NormalizedToken, reading: ExcessReading, result: &mut Vec<NormalizedToken>) {
    let (surface, kana, form) = match reading {
        ExcessReading::Voice => {
            if let Some(voice) = result.last_mut() {
                voice.token.form = excess.token.form;
            }
            result.push(pending_adverb(excess));
            return;
        }
        ExcessReading::VoiceEnd => {
            if let Some(voice) = result.last_mut() {
                voice.token.form = CForm::TERMINAL_GENERAL;
            }
            result.push(pending_adverb(excess));
            return;
        }
        ExcessReading::AdverbOnly
        | ExcessReading::PoliteCopula
        | ExcessReading::VoicePast
        | ExcessReading::VoicePolitePast => {
            result.push(pending_adverb(excess));
            return;
        }
        ExcessReading::Reason => ("だ", "ダ", CForm::TERMINAL_GENERAL),
        ExcessReading::Denied | ExcessReading::PolitelyDenied => ("じゃ", "ジャ", CForm::CONTINUATIVE_FUSION),
        ExcessReading::Copula(surface, kana, form) => (surface, kana, form),
    };
    let Some(cut) = cut_after_first_char(&excess.token.surface) else {
        result.push(pending_adverb(excess));
        return;
    };
    let middle = excess.source_range.start + cut;
    let mut copula = excess.clone();
    copula.source_range.end = middle;
    copula.token = Token {
        surface: excess.token.surface[..cut].into(),
        lemma: "だ".into(),
        pos: pos!("助動詞"),
        conjugation_type: ctype!("助動詞-ダ"),
        form,
        kana: kana.into(),
        lemma_kana: "ダ".into(),
        pron: kana.into(),
        goshu: "和",
        orth_base: surface.into(),
        ..Token::default()
    };
    let mut rest = excess;
    rest.source_range.start = middle;
    rest.token.surface = rest.token.surface[cut..].into();
    result.push(copula);
    result.push(pending_adverb(rest));
}

fn pending_adverb(mut excess: NormalizedToken) -> NormalizedToken {
    excess.token = Token {
        surface: excess.token.surface,
        lemma: EXCESS_SUFFIX.into(),
        pos: pos!("接尾辞-形状詞的"),
        conjugation_type: CType::EMPTY,
        form: CForm::EMPTY,
        kana: EXCESS_KANA.into(),
        lemma_kana: EXCESS_KANA.into(),
        pron: EXCESS_KANA.into(),
        goshu: "和",
        orth_base: EXCESS_ADVERB.into(),
        ..Token::default()
    };
    excess
}

pub fn write_adverb(excess: &mut Token) {
    excess.lemma = EXCESS_ADVERB.into();
    excess.pos = pos!("副詞");
}

pub fn is_excess_adverb(token: &Token, next: Option<&Token>) -> bool {
    semantic_class::has_base(&token.lemma, SemClass::ExcessAdverb)
        && !(token.is(pos::NOUN) && next.is_some_and(|after| after.is(pos::PARTICLE)))
}
