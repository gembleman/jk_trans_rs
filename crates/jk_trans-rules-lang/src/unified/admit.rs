use super::error::UnifiedError;

pub(crate) struct Admitted<T> {
    pub(crate) items: Vec<T>,
    pub(crate) errors: Vec<UnifiedError>,
}
