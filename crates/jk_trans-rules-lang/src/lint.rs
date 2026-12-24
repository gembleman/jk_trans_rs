use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use jk_trans_rules_ir::form_set::FormSet;

use crate::diag::{Diagnostic, ProofStatus, Severity, Span};
use crate::frontend::{ProvPlace, Provenance, RuleProv};
use crate::rewrite_ir::{
    AnchorField, AnchorIR, CompareIR, CompareMode, CondIR, CondRange, OperandIR, PredicateIR, QuantIR, RejectAtomIR, RewriteIR, RuleIR, SliceId, ColumnSide, SlotActionIR, SlotIR, TermIR, TextKey,
};
use crate::rewrite_syntax::token_cond::{class_hit, class_set_hit, class_span_hit, class_span_set_hit, slice_chars};
use crate::anchor::{is_function_pos, most_selective_anchor, AnchorCandidate, RuleAnchor};
use crate::rewrite_syntax::MAX_SLOTS;

pub mod field;
pub mod general_form;
pub mod guard;
mod order;
pub mod replay;
pub mod row_derivation;
pub mod split_surface;

pub use field::{Column, Field, TestField};

mod universe;
mod search;
mod model;
mod joint;
mod rule;
mod compiled;
mod compile;
mod combo;
mod report;
mod analysis;
mod reject_pass;
mod shadow;
mod parallel;

use self::universe::*;
use self::search::*;
use self::model::*;
use self::joint::*;
use self::rule::*;
use self::compiled::*;
use self::compile::*;
use self::combo::*;
use self::analysis::*;
use self::reject_pass::*;
use self::shadow::*;

pub use self::universe::{Cmp, OpaqueTest, DictTest, bits_members, Universe, JointTests};
pub use self::model::Model;
pub use self::joint::{Unreal, Groups, ELONGATION_ATOM, ends_kanji, lemma_base_text, JointSeeds, JointPool, Candidate, take_joint_tests};
pub use self::rule::{anchor_of, anchor_derivable};
pub use self::report::{Origin, Summary, Report, summary_json};
pub use self::analysis::lint;
