use std::borrow::Cow;
use std::sync::OnceLock;

use crate::fast_hash::HashMap;
use crate::table_schema::NEGATIVE_ABILITY;

const HOST_COLUMN: usize = 0;
const NEXT_COLUMN: usize = 1;
const DENIAL_COLUMN: usize = 2;
const OTHER_VERBS: &str = "*";
const ABLE_VERB: &str = "出来る";
const LINK: &str = "て";
const LINKED_AUXILIARIES: [&str; 9] =
    ["行く", "来る", "見る", "居る", "貰う", "頂く", "上げる", "遣る", "置く"];

#[derive(Clone, Copy)]
pub enum BeforeVerb<'a> {
    Noun(&'a str),
    Link,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
pub enum AfterDenial {
    End,
    Past,
    Te,
    Become,
    Noun,
    No,
    Wonder,
    Other,
}

#[derive(Clone, Copy, Eq, PartialEq, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
enum Denial {
    Mot,
    Su,
}

type Denials = HashMap<(&'static str, AfterDenial), Denial>;

pub fn check() -> Result<(), String> {
    denials_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

pub fn denies_with_mot(before: BeforeVerb<'_>, verb: &str, after: AfterDenial) -> bool {
    let denials = denials_result().as_ref().unwrap_or_else(|error| panic!("{error}"));
    let able = verb == ABLE_VERB;
    let host: Cow<'_, str> = match before {
        BeforeVerb::Link if LINKED_AUXILIARIES.contains(&verb) => format!("{LINK}{verb}").into(),
        BeforeVerb::Noun(noun) if able => format!("{noun}{verb}").into(),
        _ => verb.into(),
    };
    let family = if able { ABLE_VERB } else { OTHER_VERBS };
    denials.get(&(&*host, after)).or_else(|| denials.get(&(family, after)))
        == Some(&Denial::Mot)
}

fn denials_result() -> &'static Result<Denials, String> {
    static DENIALS: OnceLock<Result<Denials, String>> = OnceLock::new();
    DENIALS.get_or_init(load_denials)
}

fn load_denials() -> Result<Denials, String> {
    let rows = NEGATIVE_ABILITY.rows(NEGATIVE_ABILITY.text())?;
    let mut denials = Denials::default();
    for row in rows.iter() {
        let after = row.cell(NEXT_COLUMN).parse::<AfterDenial>().map_err(|_| {
            format!("negative_ability.tsv: unknown next form {}", row.cell(NEXT_COLUMN))
        })?;
        let denial = row.cell(DENIAL_COLUMN).parse::<Denial>().map_err(|_| {
            format!("negative_ability.tsv: unknown denial {}", row.cell(DENIAL_COLUMN))
        })?;
        denials.insert((row.cell(HOST_COLUMN), after), denial);
    }
    Ok(denials)
}
