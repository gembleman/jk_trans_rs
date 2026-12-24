use crate::conjugate::Stem;
use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::{HashMap, HashSet};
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
const PAST: &str = "past";
const OPEN: &str = "open";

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

type MotionLinkKey<'a> = (&'a str, &'a str, &'a str, &'a str);

static ACTS_THEN_MOVES: DataTable<HashSet<MotionLinkKey<'static>>> =
    DataTable::new(load_acts_then_moves);

fn load_acts_then_moves() -> Result<HashSet<MotionLinkKey<'static>>, String> {
    let rows = data_table::load_rows(&TE_MOTION_LINK)?;
    Ok(rows
        .iter()
        .map(|row| (row.cell(HOST_CELL), row.cell(STEM_CELL), row.cell(MOTION_CELL), row.cell(TENSE_CELL)))
        .collect())
}

pub fn acts_then_moves(host: &str, korean_stem: &str, motion: &str, past: bool) -> bool {
    let verb = korean_stem.rsplit(' ').next().unwrap_or(korean_stem);
    ACTS_THEN_MOVES.get().contains(&(host, verb, motion, if past { PAST } else { OPEN }))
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
    ACTS_THEN_MOVES.check()?;
    DEPARTING_HOSTS.check()
}
