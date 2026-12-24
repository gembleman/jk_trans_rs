pub struct DataRow<'a> {
    pub number: usize,
    pub text: &'a str,
}

pub fn data_rows(text: &str) -> impl Iterator<Item = DataRow<'_>> {
    text.lines().enumerate().filter_map(|(index, raw)| {
        let line = raw.trim_start_matches('\u{feff}').trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            None
        } else {
            Some(DataRow { number: index + 1, text: line })
        }
    })
}

pub fn split_token(token: &str) -> (&str, &str) {
    token.split_once(':').unwrap_or((token, ""))
}

pub fn row_error(file: &str, number: usize, message: &str) -> String {
    format!("{file} line {number}: {message}")
}
