use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::SAHEN_PASSIVE_FORMS;
use crate::verb_transitivity::Transitivity;

const HOST_COLUMN: usize = 0;
const FORM_COLUMN: usize = 1;
const SOURCE_COLUMN: usize = 2;
const SUFFIX_FORM_COLUMN: usize = 3;
const DOER_FORM_COLUMN: usize = 5;
const NO_SUFFIX_FORM: &str = "-";
const LEXICAL_PREFIX: &str = "lexical:";
pub const DOE_PASSIVE_STEM: &str = "되";
pub const BADA_PASSIVE_STEM: &str = "받";
pub const DANG_PASSIVE_STEM: &str = "당하";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SahenPassiveForm {
    Doe,
    Bada,
    Dang,
    Lexical(&'static str),
    Active,
}

impl SahenPassiveForm {
    fn parse(text: &'static str) -> Option<Self> {
        match text {
            DOE_PASSIVE_STEM => Some(Self::Doe),
            BADA_PASSIVE_STEM => Some(Self::Bada),
            DANG_PASSIVE_STEM => Some(Self::Dang),
            "active" => Some(Self::Active),
            _ => text
                .strip_prefix(LEXICAL_PREFIX)
                .filter(|verb| verb.ends_with('다'))
                .map(Self::Lexical),
        }
    }

    fn parse_suffix(text: &'static str) -> Option<Option<Self>> {
        if text == NO_SUFFIX_FORM {
            return Some(None);
        }
        Self::parse(text).filter(|form| form.suffix_stem().is_some()).map(Some)
    }

    pub fn suffix_stem(self) -> Option<&'static str> {
        match self {
            Self::Doe => Some(DOE_PASSIVE_STEM),
            Self::Bada => Some(BADA_PASSIVE_STEM),
            Self::Dang => Some(DANG_PASSIVE_STEM),
            Self::Lexical(_) | Self::Active => None,
        }
    }

    fn is_received_suffix(self) -> bool {
        matches!(self, Self::Bada | Self::Dang)
    }

    pub fn for_host_particle(self, subject_marked: bool) -> Self {
        if subject_marked && self.is_received_suffix() { Self::Doe } else { self }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SahenSource {
    Corpus,
    Plain,
    Dict,
    Hand,
}

impl SahenSource {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "corpus" => Some(Self::Corpus),
            "plain" => Some(Self::Plain),
            "dict" => Some(Self::Dict),
            "hand" => Some(Self::Hand),
            _ => None,
        }
    }

    pub fn precedes_dictionary(self) -> bool {
        matches!(self, Self::Corpus)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SahenPassive {
    pub form: SahenPassiveForm,
    pub source: SahenSource,
    pub suffix_form: Option<SahenPassiveForm>,
    pub doer_form: Option<SahenPassiveForm>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SahenSubjectReading {
    Respectful,
    Patient,
    PatientUnlessAgentive,
}

impl SahenPassive {
    pub fn counted_for_doer(self, doer_written: bool, host: Option<Transitivity>) -> Self {
        if self.source != SahenSource::Plain {
            return self;
        }
        let form = if doer_written {
            self.doer_form
        } else {
            let own_action = host == Some(Transitivity::Intransitive) && self.takes_received_suffix();
            own_action.then_some(SahenPassiveForm::Doe)
        };
        form.map_or(self, |form| Self { form, suffix_form: Some(form), ..self })
    }

    pub fn yields_plain_passive(self) -> bool {
        let person_reading = match self.form {
            SahenPassiveForm::Lexical(_) => self.source == SahenSource::Hand,
            form => form.is_received_suffix(),
        };
        person_reading && self.suffix_form == Some(SahenPassiveForm::Doe)
    }

    fn takes_received_suffix(self) -> bool {
        let forms = [Some(self.form), self.suffix_form];
        forms.into_iter().flatten().any(SahenPassiveForm::is_received_suffix)
    }

    pub fn is_received(self) -> bool {
        self.takes_received_suffix()
            || matches!(self.form, SahenPassiveForm::Lexical(text)
                if text.ends_with("당하다") || text.ends_with("받다"))
    }

    fn attests_passive(self) -> bool {
        self.form != SahenPassiveForm::Active
    }
}

pub fn host_subject_reading(
    row: Option<SahenPassive>,
    transitivity: Option<Transitivity>,
) -> SahenSubjectReading {
    if row.is_some_and(SahenPassive::takes_received_suffix) {
        return SahenSubjectReading::Patient;
    }
    let passive_attested = row.is_some_and(SahenPassive::attests_passive);
    match transitivity {
        Some(Transitivity::Transitive) => SahenSubjectReading::Patient,
        Some(Transitivity::Intransitive) => SahenSubjectReading::Respectful,
        Some(Transitivity::Both) | None if passive_attested => {
            SahenSubjectReading::PatientUnlessAgentive
        }
        Some(Transitivity::Both) | None => SahenSubjectReading::Respectful,
    }
}

fn load_table() -> Result<HostForms, String> {
    let rows = data_table::load_rows(&SAHEN_PASSIVE_FORMS)?;
    let mut forms = HashMap::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        let source = SahenSource::parse(row.cell(SOURCE_COLUMN))
            .ok_or_else(|| row.cell_error(SOURCE_COLUMN, "corpus·plain·dict·hand"))?;
        let form = SahenPassiveForm::parse(row.cell(FORM_COLUMN))
            .ok_or_else(|| row.cell_error(FORM_COLUMN, "되·받·당하·active·lexical:<dictionary form>"))?;
        let suffix_form = SahenPassiveForm::parse_suffix(row.cell(SUFFIX_FORM_COLUMN))
            .ok_or_else(|| row.cell_error(SUFFIX_FORM_COLUMN, "되·받·당하·-"))?;
        let doer_form = SahenPassiveForm::parse(row.cell(DOER_FORM_COLUMN))
            .filter(|form| form.is_received_suffix());
        let passive = SahenPassive { form, source, suffix_form, doer_form };
        if forms.insert(row.cell(HOST_COLUMN), passive).is_some() {
            return Err(row.cell_error(HOST_COLUMN, "an earlier row has the same host"));
        }
    }
    Ok(forms)
}

type HostForms = HashMap<&'static str, SahenPassive>;

pub(crate) static TABLE: DataTable<HostForms> = DataTable::new(load_table);

pub fn passive_of_host(host: &str) -> Option<SahenPassive> {
    TABLE.get().get(host).copied()
}
