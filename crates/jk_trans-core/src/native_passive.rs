use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::sahen_passive::{BADA_PASSIVE_STEM, DANG_PASSIVE_STEM};
use crate::table_schema::NATIVE_PASSIVE_FORMS;

const VERB_COLUMN: usize = 0;
const FORM_COLUMN: usize = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativePassiveForm {
    Bada,
    Dang,
}

impl NativePassiveForm {
    fn parse(text: &str) -> Option<Self> {
        match text {
            BADA_PASSIVE_STEM => Some(Self::Bada),
            DANG_PASSIVE_STEM => Some(Self::Dang),
            _ => None,
        }
    }
}

type VerbForms = HashMap<&'static str, NativePassiveForm>;

fn load_table() -> Result<VerbForms, String> {
    let rows = data_table::load_rows(&NATIVE_PASSIVE_FORMS)?;
    let mut forms = HashMap::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        let form = NativePassiveForm::parse(row.cell(FORM_COLUMN))
            .ok_or_else(|| row.cell_error(FORM_COLUMN, "받·당하"))?;
        if forms.insert(row.cell(VERB_COLUMN), form).is_some() {
            return Err(row.cell_error(VERB_COLUMN, "an earlier row has the same verb"));
        }
    }
    Ok(forms)
}

pub(crate) static TABLE: DataTable<VerbForms> = DataTable::new(load_table);

pub fn native_passive_form(verb: &str) -> Option<NativePassiveForm> {
    TABLE.get().get(verb).copied()
}
