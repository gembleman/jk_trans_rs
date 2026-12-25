use crate::symbol_map::{ROMAN_READING, UNIT_READING};
use crate::transfer::grammar::nominal_chain::hanja_char_syllable;

pub use jk_trans_text::hangul::*;

fn compound_unit_reading(unit: &str) -> Option<&'static str> {
    let (numerator, denominator) = unit.rsplit_once('/')?;
    let spoken_first = UNIT_READING.get(numerator)?;
    match denominator {
        "h" => Some(spoken_first),
        _ => UNIT_READING.get(denominator),
    }
}

fn closing_sign_reading(unit: &str) -> Option<&'static str> {
    let (at, sign) = unit.char_indices().next_back()?;
    if sign.is_ascii_alphabetic() {
        return None;
    }
    UNIT_READING.get(&unit[at..])
}

fn unit_reading(unit: &str) -> Option<&'static str> {
    UNIT_READING
        .get(unit)
        .or_else(|| compound_unit_reading(unit))
        .or_else(|| closing_sign_reading(unit))
}

fn trailing_kanji_reading(text: &str) -> Option<&'static str> {
    let kanji = text.chars().rev().find(|&c| c != '々')?;
    hanja_char_syllable(kanji)
}

pub fn coda(text: &str) -> Coda {
    let reading = trailing_unit(text)
        .and_then(unit_reading)
        .or_else(|| ROMAN_READING.get(trailing_latin_letters(text)))
        .or_else(|| trailing_kanji_reading(text));
    match reading {
        Some(reading) => jk_trans_text::hangul::coda(reading),
        None => jk_trans_text::hangul::coda(text),
    }
}

pub fn has_coda(text: &str) -> bool {
    coda(text) != Coda::None
}

pub fn josa<'a>(text: &str, with_coda: &'a str, without_coda: &'a str) -> &'a str {
    if has_coda(text) {
        with_coda
    } else {
        without_coda
    }
}

pub fn contracted_pronoun(text: &str) -> Option<&'static str> {
    match text {
        "나" => Some("내"),
        "저" => Some("제"),
        "너" => Some("네"),
        _ => None,
    }
}

pub fn copula_past_stem(text: &str) -> &'static str {
    josa(text, "이었", "였")
}

pub fn josa_ro(text: &str) -> &'static str {
    match coda(text) {
        Coda::Other => "으로",
        Coda::None | Coda::Rieul => "로",
    }
}
