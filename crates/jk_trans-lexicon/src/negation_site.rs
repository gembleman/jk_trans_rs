use std::sync::OnceLock;

use crate::fast_hash::HashMap;
use crate::table_schema::NEGATION_SITE;

const VERB_COLUMN: usize = 0;
const LIGHT_COLUMN: usize = 1;
const NOUN_SYLLABLES_COLUMN: usize = 2;
const SIDE_COLUMN: usize = 3;
const BEFORE_SIDE: &str = "before";
const INSIDE_SIDE: &str = "inside";
const LONG_SIDE: &str = "long";
const LONG_NOUN_SYLLABLES: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NegationSite {
    Before,
    Inside { noun_len: usize },
    Long,
}

#[derive(Default)]
struct NegationSites {
    verbs: HashMap<&'static str, (&'static str, &'static str)>,
    light_defaults: Vec<(&'static str, usize)>,
}

impl NegationSites {
    fn site(&self, verb: &str) -> NegationSite {
        if let Some(&(side, light)) = self.verbs.get(verb) {
            return match side {
                INSIDE_SIDE => NegationSite::Inside { noun_len: verb.len() - light.len() },
                LONG_SIDE => NegationSite::Long,
                _ => NegationSite::Before,
            };
        }
        let noun_before = |light: &str| verb.strip_suffix(light).filter(|noun| !noun.is_empty());
        self.light_defaults
            .iter()
            .find_map(|&(light, syllables)| {
                let noun = noun_before(light)?;
                let counted = noun.chars().count().min(LONG_NOUN_SYLLABLES);
                (counted == syllables).then_some(NegationSite::Inside { noun_len: noun.len() })
            })
            .unwrap_or(NegationSite::Before)
    }
}

pub fn check() -> Result<(), String> {
    sites_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

pub fn negation_site(verb: &str) -> NegationSite {
    sites_result().as_ref().unwrap_or_else(|error| panic!("{error}")).site(verb)
}

fn sites_result() -> &'static Result<NegationSites, String> {
    static SITES: OnceLock<Result<NegationSites, String>> = OnceLock::new();
    SITES.get_or_init(load_sites)
}

fn load_sites() -> Result<NegationSites, String> {
    let rows = NEGATION_SITE.rows(NEGATION_SITE.text())?;
    let mut sites = NegationSites::default();
    for row in rows.iter() {
        let verb = row.cell(VERB_COLUMN);
        let light = row.cell(LIGHT_COLUMN);
        let side = row.cell(SIDE_COLUMN);
        if ![BEFORE_SIDE, INSIDE_SIDE, LONG_SIDE].contains(&side) {
            return Err(format!("negation_site.tsv: unknown side {side}"));
        }
        if !verb.is_empty() {
            if side == INSIDE_SIDE && (light.is_empty() || !verb.ends_with(light)) {
                return Err(format!("negation_site.tsv: {verb} does not end with {light}"));
            }
            sites.verbs.insert(verb, (side, light));
            continue;
        }
        let syllables = row.cell(NOUN_SYLLABLES_COLUMN);
        let syllables = syllables
            .parse()
            .map_err(|_| format!("negation_site.tsv: bad noun_syllables {syllables}"))?;
        sites.light_defaults.push((light, syllables));
    }
    sites.light_defaults.sort_by_key(|&(light, _)| std::cmp::Reverse(light.len()));
    Ok(sites)
}
