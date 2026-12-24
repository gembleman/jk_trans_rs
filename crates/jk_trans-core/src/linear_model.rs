use crate::data_table::DataTable;

pub use jk_trans_text::linear_model::*;

pub fn binary_model(
    weights: &'static DataTable<LinearModels>,
    name: &str,
) -> Result<&'static BinaryModel, String> {
    weights.check()?;
    weights.get().binary(name)
}
