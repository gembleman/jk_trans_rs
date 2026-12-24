use jk_trans_rules_ir::text_ir::fixed::TextTableIR;

use super::chain_ir_static::static_rule_table;
use super::rules_loaded;

static_rule_table!(TextTables, TEXT_TABLES, TextTableIR, rules_loaded::text_tables);
