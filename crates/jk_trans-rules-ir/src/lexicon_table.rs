use crate::reader::{Reader, module_path};

const PARADIGM_MODULE: &str = "paradigm";

named_enum! {
    LexiconTable {
        ParadigmSuffix = "paradigm_suffix",
        ParadigmWhole = "paradigm_whole",
        ParadigmLastWord = "paradigm_last_word",
        ParadigmSupplement = "paradigm_supplement",
        GlossRole = "gloss_role",
        CollocationDerived = "collocation_derived",
        Collocation = "collocation",
        Compound = "compound",
        ClassCost = "class_cost",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capability {
    Hot,
    Baked,
}

#[derive(Clone, Copy, Debug)]
pub struct LexiconClaim {
    pub table: LexiconTable,
    pub module: &'static str,
    pub capability: Capability,
}

impl LexiconClaim {
    const fn paradigm(table: LexiconTable) -> Self {
        LexiconClaim { table, module: PARADIGM_MODULE, capability: Capability::Baked }
    }

    const fn own_module(table: LexiconTable, capability: Capability) -> Self {
        LexiconClaim { table, module: table.name(), capability }
    }

    pub fn module_file(&self, lexicon_root: &str) -> String {
        module_path(lexicon_root, self.module)
    }
}

pub const LEXICON_CLAIMS: &[LexiconClaim] = &[
    LexiconClaim::paradigm(LexiconTable::ParadigmSuffix),
    LexiconClaim::paradigm(LexiconTable::ParadigmWhole),
    LexiconClaim::paradigm(LexiconTable::ParadigmLastWord),
    LexiconClaim::paradigm(LexiconTable::ParadigmSupplement),
    LexiconClaim::own_module(LexiconTable::GlossRole, Capability::Baked),
    LexiconClaim::own_module(LexiconTable::CollocationDerived, Capability::Hot),
    LexiconClaim::own_module(LexiconTable::Collocation, Capability::Hot),
    LexiconClaim::own_module(LexiconTable::Compound, Capability::Baked),
    LexiconClaim::own_module(LexiconTable::ClassCost, Capability::Baked),
];

const fn each_table_claimed_once(claims: &[LexiconClaim]) -> bool {
    let mut table = 0;
    while table < LexiconTable::ALL.len() {
        let mut claimed = 0;
        let mut claim = 0;
        while claim < claims.len() {
            claimed += (claims[claim].table as usize == LexiconTable::ALL[table] as usize) as usize;
            claim += 1;
        }
        if claimed != 1 {
            return false;
        }
        table += 1;
    }
    true
}

const fn same_text(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    if left.len() != right.len() {
        return false;
    }
    let mut at = 0;
    while at < left.len() {
        if left[at] != right[at] {
            return false;
        }
        at += 1;
    }
    true
}

const fn mixes_capability(claim: &LexiconClaim, claims: &[LexiconClaim]) -> bool {
    let mut other = 0;
    while other < claims.len() {
        let differs = claims[other].capability as u8 != claim.capability as u8;
        if differs && same_text(claims[other].module, claim.module) {
            return true;
        }
        other += 1;
    }
    false
}

const fn modules_keep_one_capability(claims: &[LexiconClaim]) -> bool {
    let mut claim = 0;
    while claim < claims.len() {
        if mixes_capability(&claims[claim], claims) {
            return false;
        }
        claim += 1;
    }
    true
}

const _: () = assert!(each_table_claimed_once(LEXICON_CLAIMS), "each lexicon table must have exactly one claim");
const _: () = assert!(modules_keep_one_capability(LEXICON_CLAIMS), "one lexicon module does not mix Hot and Baked");

pub fn is_hot_module(path: &str) -> bool {
    let root = Reader::Lexicon.root();
    LEXICON_CLAIMS
        .iter()
        .any(|claim| claim.capability == Capability::Hot && claim.module_file(root) == path)
}
