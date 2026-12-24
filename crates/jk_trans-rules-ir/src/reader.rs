use std::path::{Path, PathBuf};

use crate::limits::MAX_MODULE_DEPTH;
use crate::mod_edge::MODULE_PATH_SEPARATOR;
use crate::path_key::{PathKey, lexical_clean, relative_below, resolve_parents, spelled_path};
use crate::rewrite_syntax::Stage;

const RULES_SUFFIX: &str = ".rules";

named_enum!(Phase {
    Lexical = "lexical",
    Analysis = "analysis",
    Grammar = "grammar",
    Branch = "branch",
    Chain = "chain",
    Generate = "generate",
    Tables = "tables",
    Common = "common",
    Nominal = "nominal",
    Context = "context",
    Text = "text"
});

named_enum!(Reader.root {
    Lexical = "data/rewrite/lexical.rules",
    Analysis = "data/rewrite/analysis.rules",
    Grammar = "data/rewrite/grammar.rules",
    Branch = "data/rewrite/branch.rules",
    Common = "data/rules/common.rules",
    Chain = "data/rules/chain.rules",
    ChainOrder = "data/rules/chain.order",
    Tables = "data/rules/tables.rules",
    Text = "data/rules/text.rules",
    Generate = "data/rules/generate.rules",
    Lexicon = "data/rules/lexicon.rules",
    Context = "data/rules/context.rules",
    Nominal = "data/rules/nominal.rules",
    Classes = "data/rules/classes.rules",
    Maps = "data/rules/maps.rules"
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileRole {
    Root,
    Child,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reload {
    Hot,
    BakedOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputFormat {
    Rules,
    ChainOrder,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Imports {
    Header,
    Forbidden,
}

#[derive(Clone, Copy, Debug)]
pub struct ReaderSpec {
    pub reader: Reader,
    pub head: Phase,
    pub input: InputFormat,
    pub max_depth: u8,
    pub imports: Imports,
    pub reload: Reload,
}

impl ReaderSpec {
    const fn rules(
        reader: Reader,
        head: Phase,
        max_depth: u8,
        imports: Imports,
        reload: Reload,
    ) -> Self {
        ReaderSpec { reader, head, input: InputFormat::Rules, max_depth, imports, reload }
    }

    const fn nested_rewrite(reader: Reader, head: Phase) -> Self {
        Self::rules(reader, head, MAX_MODULE_DEPTH, Imports::Header, Reload::Hot)
    }

    const fn one_level(reader: Reader, head: Phase, imports: Imports, reload: Reload) -> Self {
        Self::rules(reader, head, 1, imports, reload)
    }

    const fn root_only(reader: Reader, head: Phase) -> Self {
        Self::rules(reader, head, 0, Imports::Header, Reload::Hot)
    }

    const fn chain_order(reader: Reader) -> Self {
        let raw = Self::rules(reader, Phase::Chain, 0, Imports::Forbidden, Reload::BakedOnly);
        ReaderSpec { input: InputFormat::ChainOrder, ..raw }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Owner {
    pub reader: Reader,
    pub relative: String,
    pub role: FileRole,
}

impl Phase {
    pub fn rewrite_stage(self) -> Option<Stage> {
        Stage::from_name(self.name())
    }
}

impl Reader {
    pub const fn spec(self) -> ReaderSpec {
        use Imports::{Forbidden, Header};
        use Reload::{BakedOnly, Hot};
        match self {
            Reader::Lexical => ReaderSpec::nested_rewrite(self, Phase::Lexical),
            Reader::Analysis => ReaderSpec::nested_rewrite(self, Phase::Analysis),
            Reader::Grammar => ReaderSpec::nested_rewrite(self, Phase::Grammar),
            Reader::Branch => ReaderSpec::one_level(self, Phase::Branch, Header, Hot),
            Reader::Common => ReaderSpec::one_level(self, Phase::Common, Header, Hot),
            Reader::Classes => ReaderSpec::one_level(self, Phase::Common, Header, Hot),
            Reader::Maps => ReaderSpec::one_level(self, Phase::Common, Forbidden, BakedOnly),
            Reader::Chain => ReaderSpec::root_only(self, Phase::Chain),
            Reader::ChainOrder => ReaderSpec::chain_order(self),
            Reader::Tables => ReaderSpec::one_level(self, Phase::Tables, Header, Hot),
            Reader::Lexicon => ReaderSpec::one_level(self, Phase::Tables, Forbidden, BakedOnly),
            Reader::Generate => ReaderSpec::one_level(self, Phase::Generate, Forbidden, Hot),
            Reader::Context => ReaderSpec::one_level(self, Phase::Context, Forbidden, Hot),
            Reader::Nominal => ReaderSpec::one_level(self, Phase::Nominal, Forbidden, BakedOnly),
            Reader::Text => ReaderSpec::one_level(self, Phase::Text, Forbidden, Hot),
        }
    }

    pub const fn head(self) -> Phase {
        self.spec().head
    }

    pub fn is_rules_file(self) -> bool {
        self.root().ends_with(RULES_SUFFIX)
    }

    pub fn directory(self) -> &'static str {
        let root = self.root();
        root.strip_suffix(RULES_SUFFIX).unwrap_or(root)
    }

    pub fn generation_inputs(self) -> [&'static str; 2] {
        [self.directory(), self.root()]
    }

    pub fn rewrite_stage(self) -> Option<Stage> {
        self.head().rewrite_stage()
    }

    pub const fn of_rewrite_stage(stage: Stage) -> Reader {
        match stage {
            Stage::Lexical => Reader::Lexical,
            Stage::Analysis => Reader::Analysis,
            Stage::Grammar => Reader::Grammar,
            Stage::Branch => Reader::Branch,
        }
    }

    pub fn owner_of(tree: &Path, path: &Path) -> Option<Owner> {
        let below = resolve_parents(&relative_below(path, tree)?)?;
        let relative = spelled_path(&below);
        Reader::ALL.iter().find_map(|&reader| reader.owned(&relative))
    }

    pub fn file_tree(path: &Path) -> Option<(PathBuf, Owner)> {
        let path = lexical_clean(path);
        let owned = |tree: &Path| {
            Reader::owner_of(tree, &path).map(|owner| (tree.to_path_buf(), owner))
        };
        path.ancestors().skip(1).find_map(owned)
    }

    pub fn walk_tree(dir: &Path) -> Option<TreeWalkStart> {
        let dir = lexical_clean(dir);
        dir.ancestors().skip(1).find_map(|tree| {
            let relative = relative_below(&dir, tree)?;
            let below = resolve_parents(&relative).filter(|below| !below.as_os_str().is_empty())?;
            let levels = Reader::walk_levels(&below)?;
            Some(TreeWalkStart { tree: tree.to_path_buf(), start: tree.join(&below), levels })
        })
    }

    pub fn tree_root_levels() -> usize {
        Reader::walk_levels(Path::new("")).unwrap_or_default()
    }

    fn walk_levels(relative: &Path) -> Option<usize> {
        let dir = PathKey::of(relative);
        let rules_readers = Reader::ALL.into_iter().filter(|reader| reader.is_rules_file());
        rules_readers.filter_map(|reader| reader.levels_from(&dir)).max()
    }

    fn levels_from(self, dir: &PathKey) -> Option<usize> {
        let own = PathKey::of_spelled(self.directory());
        let max_depth = usize::from(self.spec().max_depth);
        if own == *dir || own.is_below(dir) {
            Some(own.depth() - dir.depth() + max_depth)
        } else if dir.is_below(&own) {
            Some(max_depth.saturating_sub(dir.depth() - own.depth()))
        } else {
            None
        }
    }

    fn owned(self, relative: &str) -> Option<Owner> {
        let key = PathKey::of_spelled(relative);
        if key == PathKey::of_spelled(self.root()) {
            return Some(self.owner(relative, FileRole::Root));
        }
        let below = key.is_below(&PathKey::of_spelled(self.directory()));
        let is_child = below && self.is_rules_file() && key.ends_with(RULES_SUFFIX);
        is_child.then(|| self.owner(relative, FileRole::Child))
    }

    fn owner(self, relative: &str, role: FileRole) -> Owner {
        Owner { reader: self, relative: relative.to_owned(), role }
    }
}

pub struct TreeWalkStart {
    pub tree: PathBuf,
    pub start: PathBuf,
    pub levels: usize,
}

pub fn rewrite_readers() -> impl Iterator<Item = (Stage, Reader)> {
    Stage::ALL.into_iter().map(|stage| (stage, Reader::of_rewrite_stage(stage)))
}

pub fn module_path(parent: &str, name: &str) -> String {
    let relative = name.replace(MODULE_PATH_SEPARATOR, "/");
    format!("{}/{relative}{RULES_SUFFIX}", parent.strip_suffix(RULES_SUFFIX).unwrap_or(parent))
}
