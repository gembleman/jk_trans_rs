use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use jk_trans_rules_ir::store::{Bump, Store};
use jk_trans_rules_ir::value_text::{ValueFault, written_value};
use crate::repeated_values::repeated_message;

use crate::act_ast::ParsedAction;
use crate::act_census;
use crate::act_resolve;
use crate::cst::{self, FileItem, Site, SourceId, SourceSpan};
use crate::unified::{ActCell, RewriteCtxInput, RewriteLineInput, RewriteRuleInput, RewriteSlotInput, RuleCell};
use crate::census;
use crate::format;
use crate::rewrite_walk::{SourceNames, Walk, WalkError, WalkItem};
use crate::rewrite_ir::{self as ir, CommonBody, CommonDeclIR, CommonKindIR, OwnedRewriteIR, SliceId, SlotIR, SpanPair, StrId};
use crate::cell_parse::{self as cp, Lists};
use crate::cond_parse;
use crate::rewrite_syntax::{self as rs, token_cond as tc};
use crate::cond_profile::{COMMON, GUARD, Profile, REWRITE};
use crate::syntax::{CommonKind, CtxKind, Phase, Spanned, SyntaxError, column, is_ident, split_atom, split_name};
use crate::uses;

const WHOLE_FILE_LINE: usize = 0;
const CELL_SEPARATOR: &str = " ; ";
const CELL_CONTROLS: [char; 3] = ['\t', '\n', '\r'];

mod cell_span;
mod common;
mod errors;
mod alternatives;
mod resolver;
mod rule_row;
mod rule_ir;
mod provenance;
mod slots;
mod names;
mod context;
mod act_pass;
mod actions;
mod reject;
mod anchor_text;
mod rewrite;
mod ir_builder;
mod ir_reader;

use self::cell_span::{AsSpan, CellSpan};
use self::errors::*;
use self::alternatives::*;
use self::resolver::*;
use self::rule_row::*;
use self::slots::*;
use self::names::*;
use self::context::*;
use self::act_pass::*;
use self::actions::*;
use self::reject::*;
use self::anchor_text::*;
use self::rewrite::*;

pub use self::common::{
    CommonDecl, CommonIR, CommonLists, check_uses, declared_lists, fix_uses_text,
    registry_of, resolve_common_modules, to_lists,
};
pub use self::provenance::{ProvPlace, ProvItem, RuleProv, Provenance, prov_items};
pub use self::rewrite::{rewrite_walk_error, resolve_rewrite, resolve_rewrite_prov, stage_plan};
pub use self::ir_builder::Builder;
pub use self::ir_reader::Reader;
