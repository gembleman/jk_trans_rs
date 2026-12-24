use crate::data_table::{self, DataTable, Row};
use crate::table_schema::{DEFAULT_SURFACE, IDIOM_VALUE};

#[derive(Clone, Copy, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum Idiom {
    KuraiDe,
    Koso,
    MamaIru,
    CaseDe,
    NounDe,
    KotoJosa,
    ChaiNaiStem,
    YoriAlso,
    Nado,
    DemonstrativeDeMo,
    DeMoNee,
    DemonstrativeKata,
    TameBare,
    TameCase,
    TameAux,
    TameBinding,
    WakeSubject,
    HonorificVerb,
    ShotaiDe,
    ShotaiDeAnyPos,
    ReceiveConverse,
    ExpulsionPassive,
    GiveConverse,
    ReturnReply,
}

impl Idiom {
    const ALL: [Self; 24] = [
        Self::KuraiDe,
        Self::Koso,
        Self::MamaIru,
        Self::CaseDe,
        Self::NounDe,
        Self::KotoJosa,
        Self::ChaiNaiStem,
        Self::YoriAlso,
        Self::Nado,
        Self::DemonstrativeDeMo,
        Self::DeMoNee,
        Self::DemonstrativeKata,
        Self::TameBare,
        Self::TameCase,
        Self::TameAux,
        Self::TameBinding,
        Self::WakeSubject,
        Self::HonorificVerb,
        Self::ShotaiDe,
        Self::ShotaiDeAnyPos,
        Self::ReceiveConverse,
        Self::ExpulsionPassive,
        Self::GiveConverse,
        Self::ReturnReply,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum KeyKind {
    Lemma,
    Surface,
    Role,
    KoreanStem,
}

pub struct IdiomRow {
    idiom: Idiom,
    key_kind: KeyKind,
    key: &'static str,
    pub korean: &'static str,
    korean_alt: Option<&'static str>,
}

impl IdiomRow {
    pub fn pick(&self, alt: bool) -> &'static str {
        match self.korean_alt {
            Some(korean_alt) if alt => korean_alt,
            _ => self.korean,
        }
    }
}

const KEY_CELL: usize = 2;

static IDIOM_VALUES: DataTable<Vec<IdiomRow>> = DataTable::new(load_idiom_values);

fn load_idiom_values() -> Result<Vec<IdiomRow>, String> {
    data_table::load_unique_rows(
        &IDIOM_VALUE,
        idiom_row_of,
        |earlier, value| {
            earlier.idiom == value.idiom
                && earlier.key_kind == value.key_kind
                && earlier.key == value.key
        },
        KEY_CELL,
        "an earlier row has the same (idiom, key_kind, key)",
    )
}

fn idiom_row_of(row: &Row<'static>) -> Result<IdiomRow, String> {
    let idiom = row.cell(0).parse::<Idiom>().map_err(|_| row.cell_error(0, "idiom kind"))?;
    let key_kind = row
        .cell(1)
        .parse::<KeyKind>()
        .map_err(|_| row.cell_error(1, "lemma·surface·role·korean_stem"))?;
    Ok(IdiomRow {
        idiom,
        key_kind,
        key: row.cell(2),
        korean: row.cell(3),
        korean_alt: Some(row.cell(4)).filter(|korean_alt| !korean_alt.is_empty()),
    })
}

pub fn idiom_value(
    idiom: Idiom,
    key_kind: KeyKind,
    key: &str,
) -> Option<&'static IdiomRow> {
    let find = |probe: &str| {
        IDIOM_VALUES
            .get()
            .iter()
            .find(|row| row.idiom == idiom && row.key_kind == key_kind && row.key == probe)
    };
    find(key).or_else(|| find(DEFAULT_SURFACE))
}

pub fn check_idiom_values() -> Result<(), String> {
    IDIOM_VALUES.check()?;
    let rows = IDIOM_VALUES.get();
    if Idiom::ALL.iter().all(|&idiom| rows.iter().any(|row| row.idiom == idiom)) {
        Ok(())
    } else {
        Err(format!("{}: there must be a row for every idiom kind", IDIOM_VALUE.file))
    }
}
