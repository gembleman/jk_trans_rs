use crate::conjugate::PredKind;
use crate::data_table::DataTable;
use crate::ko_gloss::{GlossCache, KoGloss};
use crate::table_schema::GLOSS_MORPHS;

fn load_table() -> Result<GlossCache<'static>, String> {
    GlossCache::parse(GLOSS_MORPHS.text())
}

pub(crate) static TABLE: DataTable<GlossCache<'static>> = DataTable::new(load_table);

pub(crate) fn analysis(gloss: &str) -> Option<KoGloss> {
    TABLE.get().get(gloss)
}

pub fn predicate_kind(dictionary_form: &str) -> Option<PredKind> {
    analysis(dictionary_form).and_then(KoGloss::pred_kind)
}
