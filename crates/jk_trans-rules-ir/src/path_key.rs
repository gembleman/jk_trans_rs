use std::path::{Component, Path, PathBuf};

pub const PATH_SEPARATOR: char = '/';

pub fn lexical_clean(path: &Path) -> PathBuf {
    path.components().filter(|component| !matches!(component, Component::CurDir)).collect()
}

pub fn spelled_path(path: &Path) -> String {
    lexical_clean(path).to_string_lossy().replace('\\', "/")
}

pub fn name_key(name: &str) -> String {
    name.to_lowercase()
}

pub fn os_name_key(name: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) { name_key(name) } else { name.to_owned() }
}

fn os_component_key(component: Component<'_>) -> String {
    os_name_key(&component.as_os_str().to_string_lossy())
}

pub fn relative_below(path: &Path, dir: &Path) -> Option<PathBuf> {
    let (path, dir) = (lexical_clean(path), lexical_clean(dir));
    let mut rest = path.components();
    for wanted in dir.components() {
        let found = rest.next()?;
        if os_component_key(found) != os_component_key(wanted) {
            return None;
        }
    }
    Some(rest.as_path().to_path_buf())
}

pub fn resolve_parents(relative: &Path) -> Option<PathBuf> {
    let mut resolved = PathBuf::new();
    for component in lexical_clean(relative).components() {
        if component != Component::ParentDir {
            resolved.push(component);
        } else if matches!(resolved.components().next_back(), Some(Component::Normal(_))) {
            resolved.pop();
        } else {
            return None;
        }
    }
    Some(resolved)
}

pub fn normal_names(path: &Path) -> Option<Vec<String>> {
    let path = lexical_clean(path);
    let names = path.components().map(|component| match component {
        Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
        _ => None,
    });
    names.collect()
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PathKey(String);

impl PathKey {
    pub fn of(path: &Path) -> Self {
        Self::of_spelled(&spelled_path(path))
    }

    pub fn of_spelled(spelled: &str) -> Self {
        PathKey(name_key(spelled))
    }

    pub fn outside_tree(spelled: &str) -> Self {
        PathKey(os_name_key(spelled))
    }

    pub fn in_tree(tree: &str, below: &str) -> Self {
        let (tree, below) = (os_name_key(tree), name_key(below));
        PathKey(match (tree.is_empty(), below.is_empty()) {
            (true, _) => below,
            (_, true) => tree,
            _ => format!("{tree}{PATH_SEPARATOR}{below}"),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }

    pub fn first_below(&self) -> PathKey {
        if self.0.is_empty() {
            PathKey(String::new())
        } else {
            PathKey(format!("{}{PATH_SEPARATOR}", self.0))
        }
    }

    pub fn depth(&self) -> usize {
        if self.0.is_empty() { 0 } else { self.0.split(PATH_SEPARATOR).count() }
    }

    pub fn is_below(&self, dir: &PathKey) -> bool {
        self.0.starts_with(&dir.first_below().0)
    }

    pub fn ends_with(&self, suffix: &str) -> bool {
        self.0.ends_with(&name_key(suffix))
    }
}
