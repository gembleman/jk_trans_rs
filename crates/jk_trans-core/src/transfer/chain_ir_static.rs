use jk_trans_rules_ir::chain_ir::fixed::ChainGroup;

use super::rules_loaded;

macro_rules! static_rule_table {
    ($wrapper:ident, $table:ident, $item:ty, $active:path) => {
        pub struct $wrapper;

        impl std::ops::Deref for $wrapper {
            type Target = [$item];

            fn deref(&self) -> &[$item] {
                $active()
            }
        }

        pub static $table: $wrapper = $wrapper;
    };
}

pub(super) use static_rule_table;

static_rule_table!(RuleGroups, RULE_GROUPS, ChainGroup, rules_loaded::chain_groups);
