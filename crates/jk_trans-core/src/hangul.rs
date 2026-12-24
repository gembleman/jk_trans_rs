use crate::symbol_map::UNIT_READING;

pub use jk_trans_text::hangul::*;

pub fn coda(text: &str) -> Coda {
    match trailing_unit(text).and_then(|unit| UNIT_READING.get(unit)) {
        Some(reading) => coda(reading),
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
