use std::collections::{BTreeMap, BTreeSet, HashSet};

pub const CLASS_WORDS: usize = 14;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassDef {
    pub name: String,
    pub parents: Vec<String>,
    pub members: Vec<String>,
    pub sense: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ClassTable {
    pub names: Vec<String>,
    pub symbols: Vec<u32>,
    pub bits: Vec<[u128; CLASS_WORDS]>,
    pub present: Vec<u64>,
    pub sense_mask: [u128; CLASS_WORDS],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassProgram {
    pub classes: Vec<ClassDef>,
}

impl ClassProgram {
    pub fn from_defs(defs: Vec<ClassDef>) -> ClassProgram {
        let index: BTreeMap<&str, usize> = defs.iter().enumerate().map(|(at, def)| (def.name.as_str(), at)).collect();
        let mut members: Vec<Vec<String>> = defs.iter().map(|def| def.members.clone()).collect();
        for (child, def) in defs.iter().enumerate() {
            for ancestor in ancestors_of(&defs, &index, child) {
                members[ancestor].extend(def.members.iter().cloned());
            }
        }
        let classes = defs
            .into_iter()
            .zip(members)
            .map(|(def, members)| ClassDef { members: dedup_in_order(members), ..def })
            .collect();
        ClassProgram { classes }
    }

    pub fn class_named(&self, name: &str) -> Option<&ClassDef> {
        self.classes.iter().find(|class| class.name == name)
    }

    pub fn names(&self) -> HashSet<String> {
        self.classes.iter().map(|class| class.name.clone()).collect()
    }

    pub fn words(&self) -> BTreeSet<&str> {
        self.classes.iter().flat_map(|class| class.members.iter().map(String::as_str)).collect()
    }
}

fn dedup_in_order(words: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    words.into_iter().filter(|word| seen.insert(word.clone())).collect()
}

fn ancestors_of(defs: &[ClassDef], index: &BTreeMap<&str, usize>, start: usize) -> Vec<usize> {
    let parents_of = |at: usize| defs[at].parents.iter().filter_map(|parent| index.get(parent.as_str()).copied());
    let mut found: Vec<usize> = Vec::new();
    let mut pending: Vec<usize> = parents_of(start).collect();
    while let Some(next) = pending.pop() {
        if next == start || found.contains(&next) {
            continue;
        }
        found.push(next);
        pending.extend(parents_of(next));
    }
    found.sort_unstable();
    found
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapDef {
    pub name: String,
    pub entries: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapProgram {
    pub maps: Vec<MapDef>,
}

impl MapProgram {
    pub fn map_named(&self, name: &str) -> Option<&MapDef> {
        self.maps.iter().find(|map| map.name == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkDef {
    pub name: String,
    pub trigger: String,
    pub after: String,
    pub alt: String,
    pub exempt_ops: Option<String>,
    pub before: Option<String>,
    pub negates: Option<String>,
}

pub struct ForkSource {
    pub id: &'static str,
    pub trigger: &'static str,
    pub after: &'static str,
    pub alt: &'static str,
    pub exempt_ops: Option<&'static str>,
    pub before: Option<&'static str>,
    pub negates: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForkProgram {
    pub forks: Vec<ForkDef>,
}
