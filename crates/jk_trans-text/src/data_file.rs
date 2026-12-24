use std::path::Path;

pub fn read_under(root: &Path, relative: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(relative)).map_err(|error| error.to_string())
}
