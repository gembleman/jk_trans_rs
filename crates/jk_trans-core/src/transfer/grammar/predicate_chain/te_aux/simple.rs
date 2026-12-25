use crate::conjugate::Stem;
use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::HashMap;
use crate::hangul::{Syllable, jong, jung};
use crate::layer::{Layer, TeAuxKind};
use crate::table_schema::{TE_AUX_SIMPLE, TE_IKU_DEPARTING, TE_MOTION_LINK};
use jk_trans_rules_ir::chain_ir::TE_AUX_OPS;

pub struct SimpleTeAux {
    pub lemma: &'static str,
    pub kind: TeAuxKind,
    pub op: &'static str,
}

impl SimpleTeAux {
    pub fn layer(&self, stem: &Stem) -> Layer {
        te_aux_layer(self.kind, stem)
    }
}

fn te_aux_layer(kind: TeAuxKind, stem: &Stem) -> Layer {
    if kind == TeAuxKind::Completive && fuses_with_aux(stem) {
        Layer::te_aux_glued(kind)
    } else {
        Layer::te_aux(kind)
    }
}

fn fuses_with_aux(stem: &Stem) -> bool {
    stem.is_bare() && (stem.text.ends_with('잊') || stem.text.ends_with('잃'))
}

const LEMMA_CELL: usize = 0;
const HOST_CELL: usize = 0;
const TAIL_CELL: usize = 5;
const STEM_CELL: usize = 1;
const MOTION_CELL: usize = 2;
const TENSE_CELL: usize = 3;
const LINK_CELL: usize = 6;
const PAST: &str = "past";
const OPEN: &str = "open";
const LIGHT_STEM: &str = "하";
const NOUN_VERB_HOST: &str = "為る";
const PHRASE_PARTICLES: [char; 3] = ['に', 'を', 'が'];
const HELPER_STEM: &str = "주";
const ANY: char = '*';
const ANY_HOST: &str = "*";
const ANY_HELPER_COMPOUND: &str = "*주";

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::EnumString)]
pub enum Departure {
    #[strum(serialize = "고 가")]
    AfterDone,
    #[strum(serialize = "다 가")]
    Meanwhile,
    #[strum(serialize = "었다 가")]
    AfterStay,
}

static SIMPLE_ROWS: DataTable<Vec<SimpleTeAux>> = DataTable::new(load_simple_rows);
static DEPARTING_HOSTS: DataTable<HashMap<&'static str, Departure>> =
    DataTable::new(load_departing_hosts);

fn load_departing_hosts() -> Result<HashMap<&'static str, Departure>, String> {
    let mut hosts = HashMap::default();
    for row in data_table::load_rows(&TE_IKU_DEPARTING)? {
        let departure = row
            .cell(TAIL_CELL)
            .parse::<Departure>()
            .map_err(|_| row.cell_error(TAIL_CELL, "Departure tail"))?;
        if hosts.insert(row.cell(HOST_CELL), departure).is_some() {
            return Err(row.cell_error(HOST_CELL, "an earlier row has the same host"));
        }
    }
    Ok(hosts)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
pub enum MotionLink {
    Apart,
    Dropped,
}

type MotionLinkKey<'a> = (&'a str, &'a str, &'a str, &'a str);

static MOTION_LINKS: DataTable<HashMap<MotionLinkKey<'static>, MotionLink>> =
    DataTable::new(load_motion_links);

fn load_motion_links() -> Result<HashMap<MotionLinkKey<'static>, MotionLink>, String> {
    data_table::load_rows(&TE_MOTION_LINK)?.iter().map(motion_link_of).collect()
}

fn motion_link_of(row: &Row<'static>) -> Result<(MotionLinkKey<'static>, MotionLink), String> {
    let (host, stem) = (row.cell(HOST_CELL), row.cell(STEM_CELL));
    let link = row
        .cell(LINK_CELL)
        .parse::<MotionLink>()
        .map_err(|_| row.cell_error(LINK_CELL, "MotionLink name"))?;
    let any_compound = stem == ANY_HELPER_COMPOUND;
    let well_formed = match link {
        MotionLink::Apart if any_compound => host == ANY_HOST,
        MotionLink::Apart => !host.contains(ANY) && !stem.contains(ANY),
        MotionLink::Dropped => any_compound && !host.contains(ANY),
    };
    if !well_formed {
        return Err(row.cell_error(STEM_CELL, "`*주` pooled as apart or per host as dropped"));
    }
    Ok(((host, stem, row.cell(MOTION_CELL), row.cell(TENSE_CELL)), link))
}

fn compounds_helper(korean_stem: &str) -> bool {
    korean_stem.strip_suffix(HELPER_STEM).is_some_and(|head| match head.strip_suffix(' ') {
        Some(verb) => verb.chars().next_back().is_some_and(joins_helper),
        None => !head.is_empty(),
    })
}

fn joins_helper(last: char) -> bool {
    Syllable::from_char(last).is_some_and(|syllable| {
        syllable.jong == jong::NONE
            && matches!(syllable.jung, jung::A | jung::AE | jung::EO | jung::E | jung::YEO | jung::WA | jung::WO)
    })
}

fn phrase_verb(base: &str) -> Option<&str> {
    base.rfind(PHRASE_PARTICLES).map(|at| base[at..].trim_start_matches(PHRASE_PARTICLES))
}

pub fn motion_link(
    host: &str,
    retagged_base: Option<&str>,
    korean_stem: &str,
    motion: &str,
    past: bool,
) -> Option<MotionLink> {
    let verb = korean_stem.rsplit(' ').next().unwrap_or(korean_stem);
    let tense = if past { PAST } else { OPEN };
    let rows = MOTION_LINKS.get();
    let row_of = |host, stem| rows.get(&(host, stem, motion, tense)).copied();
    if let Some(link) = row_of(host, verb) {
        return Some(link);
    }
    if let Some(link) = retagged_base
        .and_then(|base| row_of(base, verb).or_else(|| row_of(phrase_verb(base)?, verb)))
    {
        return Some(link);
    }
    if let Some(base) = retagged_base
        && verb != LIGHT_STEM
        && rows.keys().all(|row| row.0 != base)
        && let Some(link) = row_of(NOUN_VERB_HOST, verb)
    {
        return Some(link);
    }
    let helper = compounds_helper(korean_stem).then_some(ANY_HELPER_COMPOUND)?;
    row_of(host, helper).or_else(|| row_of(ANY_HOST, helper))
}

pub fn departure_of(lemma: &str) -> Option<Departure> {
    DEPARTING_HOSTS.get().get(lemma).copied()
}

fn load_simple_rows() -> Result<Vec<SimpleTeAux>, String> {
    data_table::load_unique_rows(
        &TE_AUX_SIMPLE,
        simple_row_of,
        |earlier, value| earlier.lemma == value.lemma,
        LEMMA_CELL,
        "an earlier row has the same lemma",
    )
}

fn simple_row_of(row: &Row<'static>) -> Result<SimpleTeAux, String> {
    let kind = row.cell(1).parse::<TeAuxKind>().map_err(|_| row.cell_error(1, "TeAuxKind name"))?;
    let op = row.cell(2);
    if !TE_AUX_OPS.contains(&op) {
        return Err(row.cell_error(2, "op name listed in TE_AUX_OPS"));
    }
    Ok(SimpleTeAux { lemma: row.cell(0), kind, op })
}

pub fn find(lemma: &str) -> Option<&'static SimpleTeAux> {
    SIMPLE_ROWS.get().iter().find(|row| row.lemma == lemma)
}

pub fn completive_layer(stem: &Stem) -> Layer {
    te_aux_layer(TeAuxKind::Completive, stem)
}

pub fn check() -> Result<(), String> {
    SIMPLE_ROWS.check()?;
    MOTION_LINKS.check()?;
    DEPARTING_HOSTS.check()
}
