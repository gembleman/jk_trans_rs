use crate::fast_hash::HashMap;

use jk_trans_rules_ir::form_set;
pub use jk_trans_rules_ir::form_set::FormSet;

use crate::data_table::{self, DataTable};
use crate::table_schema::JA_FORM;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, strum::IntoStaticStr, strum::EnumString)]
pub enum JaForm {
    Terminal,
    Adnominal,
    Continuative,
    Irrealis,
    Conditional,
    Realis,
    Imperative,
    Volitional,
    Stem,
    KuGohou,
    None,
}

impl JaForm {
    pub fn closes_quote(self) -> bool {
        self.ends_clause() || matches!(self, JaForm::Imperative | JaForm::Volitional)
    }

    pub fn ends_clause(self) -> bool {
        matches!(self, JaForm::Terminal | JaForm::Adnominal)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, strum::EnumString)]
pub enum FormVariant {
    General,
    IOnbin,
    UOnbin,
    Sokuonbin,
    Hatsuonbin,
    Fusion,
    Omission,
    Auxiliary,
    Sa,
    Se,
    To,
    Ni,
    #[strum(disabled)]
    Empty,
}

impl FormVariant {
    const COUNT: usize = FormVariant::Empty as usize + 1;
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, strum::EnumString)]
pub enum FormNature {
    Plain,
    Fused,
    Classical,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FusedMorpheme {
    Ba,
    Ha,
    Wa,
    Unknown,
}

impl FusedMorpheme {
    fn named(name: &str) -> Option<FusedMorpheme> {
        Some(match name {
            "ば" => FusedMorpheme::Ba,
            "は" => FusedMorpheme::Ha,
            "わ" => FusedMorpheme::Wa,
            UNKNOWN_FUSED_MARK => FusedMorpheme::Unknown,
            _ => return None,
        })
    }
}

const UNKNOWN_FUSED_MARK: &str = "-";

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct CForm {
    pub function: JaForm,
    pub variant: FormVariant,
}

impl Default for CForm {
    fn default() -> Self {
        CForm::EMPTY
    }
}

impl std::fmt::Debug for CForm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_str(), formatter)
    }
}

impl std::fmt::Display for CForm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl CForm {
    pub const EMPTY: CForm = CForm { function: JaForm::None, variant: FormVariant::Empty };
    pub const ADNOMINAL_GENERAL: CForm = CForm::new(JaForm::Adnominal, FormVariant::General);
    pub const ADNOMINAL_HATSUONBIN: CForm = CForm::new(JaForm::Adnominal, FormVariant::Hatsuonbin);
    pub const CONDITIONAL_FUSION: CForm = CForm::new(JaForm::Conditional, FormVariant::Fusion);
    pub const CONDITIONAL_GENERAL: CForm = CForm::new(JaForm::Conditional, FormVariant::General);
    pub const CONTINUATIVE_FUSION: CForm = CForm::new(JaForm::Continuative, FormVariant::Fusion);
    pub const CONTINUATIVE_GENERAL: CForm = CForm::new(JaForm::Continuative, FormVariant::General);
    pub const CONTINUATIVE_HATSUONBIN: CForm = CForm::new(JaForm::Continuative, FormVariant::Hatsuonbin);
    pub const CONTINUATIVE_I_ONBIN: CForm = CForm::new(JaForm::Continuative, FormVariant::IOnbin);
    pub const CONTINUATIVE_NI: CForm = CForm::new(JaForm::Continuative, FormVariant::Ni);
    pub const CONTINUATIVE_SOKUONBIN: CForm = CForm::new(JaForm::Continuative, FormVariant::Sokuonbin);
    pub const CONTINUATIVE_U_ONBIN: CForm = CForm::new(JaForm::Continuative, FormVariant::UOnbin);
    pub const IMPERATIVE_GENERAL: CForm = CForm::new(JaForm::Imperative, FormVariant::General);
    pub const IRREALIS_GENERAL: CForm = CForm::new(JaForm::Irrealis, FormVariant::General);
    pub const IRREALIS_SA: CForm = CForm::new(JaForm::Irrealis, FormVariant::Sa);
    pub const IRREALIS_SE: CForm = CForm::new(JaForm::Irrealis, FormVariant::Se);
    pub const STEM_SA: CForm = CForm::new(JaForm::Stem, FormVariant::Sa);
    pub const TERMINAL_GENERAL: CForm = CForm::new(JaForm::Terminal, FormVariant::General);
    pub const TERMINAL_HATSUONBIN: CForm = CForm::new(JaForm::Terminal, FormVariant::Hatsuonbin);
    pub const VOLITIONAL_GENERAL: CForm = CForm::new(JaForm::Volitional, FormVariant::General);

    pub const fn new(function: JaForm, variant: FormVariant) -> CForm {
        CForm { function, variant }
    }

    pub fn is(self, function: JaForm) -> bool {
        self.function == function
    }

    pub fn is_plain(self, function: JaForm) -> bool {
        self.function == function && self.nature() != FormNature::Fused
    }

    pub fn is_stem_continuative(self) -> bool {
        self == CForm::CONTINUATIVE_GENERAL
    }

    pub fn is_adjective_adverbial(self) -> bool {
        self.is_stem_continuative() || self == CForm::CONTINUATIVE_U_ONBIN || self == CForm::CONTINUATIVE_NI
    }

    pub fn is_continuative_surface(self, ichidan_conjugation: bool) -> bool {
        self.is_stem_continuative() || (ichidan_conjugation && self.is_stem_irrealis())
    }

    pub fn is_dictionary_form(self) -> bool {
        self == CForm::TERMINAL_GENERAL || self == CForm::ADNOMINAL_GENERAL
    }

    pub fn is_stem_irrealis(self) -> bool {
        self == CForm::IRREALIS_GENERAL
    }

    pub fn fuses_ba(self) -> bool {
        self.fused() == Some(FusedMorpheme::Ba)
    }

    pub fn is_empty(self) -> bool {
        self == CForm::EMPTY
    }

    pub fn nature(self) -> FormNature {
        if self == CForm::EMPTY {
            return FormNature::Plain;
        }
        TABLE.get().natures[self.slot()]
    }

    pub fn fused(self) -> Option<FusedMorpheme> {
        if self == CForm::EMPTY {
            return None;
        }
        TABLE.get().fused[self.slot()]
    }

    pub fn parse(spelling: &str) -> Result<CForm, String> {
        if spelling.is_empty() {
            return Ok(CForm::EMPTY);
        }
        TABLE.get().by_spelling.get(spelling).copied().ok_or_else(|| format!("unknown inflected form: {spelling}"))
    }

    pub fn as_str(self) -> &'static str {
        if self == CForm::EMPTY {
            return "";
        }
        TABLE.get().spellings[self.slot()].unwrap_or_else(|| {
            panic!("{}: inflected form without a spelling {:?} {:?}", JA_FORM.file, self.function, self.variant)
        })
    }

    pub fn is_in(self, set: FormSet) -> bool {
        set.contains_index(TABLE.get().indices[self.slot()])
    }

    pub const DENSE_COUNT: usize = FUNCTION_COUNT * FormVariant::COUNT;

    #[inline(always)]
    pub fn dense_id(&self) -> u16 {
        self.slot() as u16
    }

    fn slot(self) -> usize {
        self.function as usize * FormVariant::COUNT + self.variant as usize
    }
}

pub struct FormTable {
    by_spelling: HashMap<&'static str, CForm>,
    spellings: Vec<Option<&'static str>>,
    indices: Vec<usize>,
    natures: Vec<FormNature>,
    fused: Vec<Option<FusedMorpheme>>,
}

const FUNCTION_COUNT: usize = JaForm::None as usize + 1;

fn fused_morpheme(nature: FormNature, cell: &str) -> Option<Option<FusedMorpheme>> {
    match nature {
        FormNature::Fused => FusedMorpheme::named(cell).map(Some),
        FormNature::Plain | FormNature::Classical => (cell == UNKNOWN_FUSED_MARK).then_some(None),
    }
}

fn load_table() -> Result<FormTable, String> {
    let mut table = FormTable {
        by_spelling: HashMap::default(),
        spellings: vec![None; FUNCTION_COUNT * FormVariant::COUNT],
        indices: vec![form_set::empty_index(); FUNCTION_COUNT * FormVariant::COUNT],
        natures: vec![FormNature::Plain; FUNCTION_COUNT * FormVariant::COUNT],
        fused: vec![None; FUNCTION_COUNT * FormVariant::COUNT],
    };
    let rows = data_table::load_rows(&JA_FORM)?;
    let row_count = rows.len();
    for (index, row) in rows.into_iter().enumerate() {
        if form_set::row_spelling(index) != Some(row.cell(0)) {
            return Err(row.error("row order differs from the table the rules were compiled with (build needed)"));
        }
        let loaded = form_set::FormRowMeaning { spelling: row.cell(0), function: row.cell(1), nature: row.cell(4), fused: row.cell(5) };
        if form_set::row_meaning(index) != Some(loaded) {
            return Err(row.error("inflection function, nature and fusion columns differ from the table the rules were compiled with (build needed)"));
        }
        let function = row.cell(1).parse::<JaForm>().map_err(|_| row.cell_error(1, "unknown inflection function"))?;
        let variant = row.cell(3).parse::<FormVariant>().map_err(|_| row.cell_error(3, "unknown inflection variant"))?;
        let nature = row.cell(4).parse::<FormNature>().map_err(|_| row.cell_error(4, "unknown inflected form nature"))?;
        let fused = fused_morpheme(nature, row.cell(5)).ok_or_else(|| row.cell_error(5, "fused morpheme does not match the nature"))?;
        let form = CForm { function, variant };
        if table.by_spelling.insert(row.cell(0), form).is_some() || table.spellings[form.slot()].is_some() {
            return Err(row.error("duplicate key"));
        }
        table.spellings[form.slot()] = Some(row.cell(0));
        table.indices[form.slot()] = index;
        table.natures[form.slot()] = nature;
        table.fused[form.slot()] = fused;
    }
    if form_set::row_spelling(row_count).is_some() {
        return Err(format!("{}: fewer rows than the table the rules were compiled with (build needed)", JA_FORM.file));
    }
    Ok(table)
}

pub static TABLE: DataTable<FormTable> = DataTable::new(load_table);
