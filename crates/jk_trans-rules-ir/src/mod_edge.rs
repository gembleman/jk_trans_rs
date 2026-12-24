pub const MODULE_PATH_SEPARATOR: &str = "::";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileLink {
    Mod,
    Stable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EdgeSite {
    pub item_index: u32,
    pub line: u32,
    pub column: u32,
    pub width: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ModEdge {
    File { link: FileLink, path: String, site: EdgeSite },
    RustSteps { names: Vec<String>, site: EdgeSite },
}

pub fn path_components(path: &str) -> impl Iterator<Item = &str> {
    path.split(MODULE_PATH_SEPARATOR)
}
