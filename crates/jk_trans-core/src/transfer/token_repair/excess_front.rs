use super::*;
use crate::analysis::noun_excess::{
    POLITE_COPULA, REASON_PARTICLE, is_excess_adverb, is_fronted_excess, is_voice, takes_excess, write_adverb,
};
use crate::ja_form::{CForm, JaForm};

const REASON_KANA: &str = "カラ";

struct CopulaSurface {
    form: CForm,
    surface: &'static str,
}

const COPULA_SURFACES: [CopulaSurface; 6] = [
    CopulaSurface { form: CForm::TERMINAL_GENERAL, surface: "だ" },
    CopulaSurface { form: CForm::ADNOMINAL_GENERAL, surface: "な" },
    CopulaSurface { form: CForm::CONDITIONAL_GENERAL, surface: "なら" },
    CopulaSurface { form: CForm::CONTINUATIVE_SOKUONBIN, surface: "だっ" },
    CopulaSurface { form: CForm::CONTINUATIVE_GENERAL, surface: "で" },
    CopulaSurface { form: CForm::CONTINUATIVE_FUSION, surface: "じゃ" },
];

pub fn front_excess(tokens: &mut SlottedTokens, document: &NormalizedDocument) {
    for excess in 1..tokens.len() {
        if !is_fronted_excess(&tokens[excess]) {
            continue;
        }
        let copula = excess > 1 && tokens[excess - 1].is_da_or_desu_aux();
        if copula {
            spell_copula(&mut tokens[excess - 1]);
        }
        for after in excess + 1..tokens.len().min(excess + 3) {
            spell_follower(&mut tokens[after]);
        }
        let host = excess - 1 - usize::from(copula);
        if follows_excess_adverb(tokens, host) {
            tokens.blank_into(excess, host);
            let start = phrase_start(tokens, document, host);
            tokens.rotate_right(start..excess + 1, 1);
            continue;
        }
        write_adverb(&mut tokens[excess]);
        let start = phrase_start(tokens, document, host);
        tokens.rotate_right(start..excess + 1, 1);
    }
}

fn follows_excess_adverb(tokens: &SlottedTokens, host: usize) -> bool {
    (0..host)
        .rev()
        .take_while(|&at| !tokens[at].is(pos::SUPPLEMENTARY_SYMBOL) && !tokens[at].is(pos::CONJUNCTIVE_PARTICLE))
        .any(|at| is_excess_adverb(&tokens[at], tokens.get(at + 1)))
}

fn spell_follower(token: &mut Token) {
    if token.is_lemma(pos::CONJUNCTIVE_PARTICLE, REASON_PARTICLE) {
        token.surface = REASON_PARTICLE.into();
        token.kana = REASON_KANA.into();
    } else if token.is_lemma(pos::AUX_VERB, POLITE_COPULA) {
        if token.surface.as_ref() == "ん" {
            token.surface = POLITE_COPULA.into();
        } else if let Some(rest) = token.surface.strip_prefix('ま') {
            token.surface = format!("で{rest}").as_str().into();
        }
    } else if token.is_lemma(pos::ADJECTIVE, "無い") && token.surface.as_ref() == "ませ" {
        token.surface = "ない".into();
    }
}

fn spell_copula(copula: &mut Token) {
    if let Some(known) = COPULA_SURFACES.iter().find(|known| known.form == copula.form) {
        copula.surface = known.surface.into();
    }
}

fn phrase_start(tokens: &SlottedTokens, document: &NormalizedDocument, host: usize) -> usize {
    let mut start = host;
    if start > 0 && tokens[start].is_lemma(pos::AUX_VERB, "ない") && is_voice(&tokens[start - 1]) {
        start -= 1;
    }
    while start > 0 && is_voice(&tokens[start]) {
        start -= 1;
    }
    if start < host || !takes_excess(&tokens[host]) {
        return start;
    }
    while start > 0 && !tokens.gap_before(document, start) && compounds(&tokens[host], &tokens[start - 1]) {
        start -= 1;
    }
    while start > 0 && !tokens.gap_before(document, start) && modifies(&tokens[start - 1]) {
        start -= 1;
    }
    start
}

fn compounds(host: &Token, before: &Token) -> bool {
    let quality = host.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        || host.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
        || host.is(pos::ADJECTIVAL_NOUN_GENERAL);
    before.is(pos::PREFIX)
        || before.is(pos::ADJECTIVAL_NOUN_GENERAL)
        || (!quality && before.is(pos::NOUN_COMMON) && !before.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
}

fn modifies(token: &Token) -> bool {
    (token.is(pos::ADJECTIVE) && token.form.is(JaForm::Adnominal)) || token.is(pos::ADNOMINAL)
}
