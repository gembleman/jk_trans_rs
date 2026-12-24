pub struct RustSplit {
    pub skeleton: String,
    pub data: String,
}

pub(crate) fn text(value: &str) -> String {
    format!("{value:?}")
}

pub(crate) fn option_text(value: Option<&str>) -> String {
    match value {
        Some(value) => format!("Some({})", text(value)),
        None => "None".to_string(),
    }
}

pub(crate) fn list<T>(items: &[T], each: impl Fn(&T) -> String) -> String {
    let parts: Vec<String> = items.iter().map(each).collect();
    format!("&[{}]", parts.join(", "))
}
