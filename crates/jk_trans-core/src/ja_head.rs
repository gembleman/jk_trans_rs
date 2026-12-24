use crate::Token;
use crate::symbol_map::{GODAN_PAIR, JA_HEAD_CTYPE, JA_HEAD_POS, KANA_CONJ_TYPE, KANA_DICT_ENDING};
use crate::token::{CTYPE_ENTRIES, POS_ENTRIES};

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr, strum::EnumString)]
pub enum JaHead {
    Verb,
    IAdj,
    SpecialAux,
    Literary,
    Invariant,
    NaStem,
    TariStem,
    Noun,
    Uninflected,
}

impl JaHead {
    pub fn conjugates(self) -> bool {
        matches!(self, JaHead::Verb | JaHead::IAdj | JaHead::SpecialAux | JaHead::Literary)
    }

    pub fn of(token: &Token) -> JaHead {
        let found = if token.conjugation_type.is_empty() {
            JA_HEAD_POS.get(token.pos.as_str())
        } else {
            JA_HEAD_CTYPE.get(token.conjugation_type.as_str())
        };
        found.and_then(|name| name.parse::<JaHead>().ok()).unwrap_or(JaHead::Uninflected)
    }
}

pub fn godan_of(lower: &str) -> &str {
    GODAN_PAIR.get(lower).unwrap_or(lower)
}

fn last_kana(stem: &str) -> Option<&str> {
    let last = stem.chars().next_back()?;
    Some(&stem[stem.len() - last.len_utf8()..])
}

pub fn conj_row_of(stem: &str) -> Option<&'static str> {
    KANA_CONJ_TYPE.get(last_kana(stem)?)
}

pub fn dictionary_form_of(stem: &str) -> Option<String> {
    let kana = last_kana(stem)?;
    let ending = KANA_DICT_ENDING.get(kana)?;
    let kept = stem.len() - kana.len();
    Some(format!("{}{}", &stem[..kept], ending))
}

fn check_values(entries: impl Iterator<Item = (&'static str, &'static str)>) -> Result<(), String> {
    for (key, value) in entries {
        if value.parse::<JaHead>().is_err() {
            return Err(format!("{key}: unknown head class {value}"));
        }
    }
    Ok(())
}

fn check_pos_classes() -> Result<(), String> {
    check_values(JA_HEAD_POS.entries())?;
    for entry in POS_ENTRIES {
        let listed = entry
            .prefixes
            .iter()
            .any(|prefix| JA_HEAD_POS.entries().any(|(key, _)| key.starts_with(prefix)));
        if !listed {
            return Err(format!("prefix {1:?} of part-of-speech constant {0} is not in the ja_head_pos entry", entry.name, entry.prefixes));
        }
    }
    Ok(())
}

fn check_ctype_classes() -> Result<(), String> {
    check_values(JA_HEAD_CTYPE.entries())?;
    for entry in CTYPE_ENTRIES {
        let listed = entry
            .prefixes
            .iter()
            .any(|prefix| JA_HEAD_CTYPE.entries().any(|(key, _)| key.starts_with(prefix)));
        if !listed {
            return Err(format!("prefix {1:?} of conjugation type constant {0} is not in the ja_head_ctype entry", entry.name, entry.prefixes));
        }
    }
    Ok(())
}

pub fn check_tables() -> Result<(), String> {
    check_pos_classes()?;
    check_ctype_classes()
}
