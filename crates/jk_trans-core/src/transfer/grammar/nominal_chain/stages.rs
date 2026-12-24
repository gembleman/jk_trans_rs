use super::guard::GuardSite;
use super::particle::{Recognition, Step};
use super::resemblance::ResemblanceRead;
use super::NominalStageStep;
use crate::semantic_class::SemClass;
use crate::transfer::stage_counts;
use jk_trans_rules_ir::nominal_guard::{GuardContext, GuardRow};

pub(super) trait StageResult {
    fn is_hit(&self) -> bool;
}

impl<T> StageResult for Option<T> {
    fn is_hit(&self) -> bool {
        self.is_some()
    }
}

impl StageResult for bool {
    fn is_hit(&self) -> bool {
        *self
    }
}

impl StageResult for NominalStageStep {
    fn is_hit(&self) -> bool {
        matches!(self, NominalStageStep::Decide(_))
    }
}

impl StageResult for ResemblanceRead {
    fn is_hit(&self) -> bool {
        matches!(self, ResemblanceRead::Read(_))
    }
}

impl StageResult for Recognition {
    fn is_hit(&self) -> bool {
        !matches!(self, Recognition::Pass)
    }
}

impl StageResult for Step {
    fn is_hit(&self) -> bool {
        !matches!(self, Step::NoMatch)
    }
}

pub(super) trait MemberLabel {
    fn label(&self) -> &'static str;
}

pub(super) trait Admit<S: ?Sized>: MemberLabel {
    fn admits(&self, stage: &'static str, site: &S) -> bool;
}

impl MemberLabel for &'static str {
    fn label(&self) -> &'static str {
        self
    }
}

impl<S: ?Sized> Admit<S> for &'static str {
    fn admits(&self, _stage: &'static str, _site: &S) -> bool {
        true
    }
}

impl<X: GuardContext, C: Copy + 'static> MemberLabel for GuardRow<X, C> {
    fn label(&self) -> &'static str {
        self.label
    }
}

impl<S: GuardSite> Admit<S> for GuardRow<S::Context, SemClass> {
    fn admits(&self, stage: &'static str, site: &S) -> bool {
        let holds = self.atoms.iter().all(|&atom| site.holds(atom));
        stage_counts::record(stage_counts::NOMINAL_GUARD_REJECT, || format!("{stage}/{}", self.label), !holds);
        holds
    }
}

#[inline]
pub(super) fn record_member(stage: &'static str, label: &'static str, hit: bool) {
    stage_counts::record(stage_counts::NOMINAL_MEMBER, || format!("{stage}/{label}"), hit);
    if hit {
        crate::transfer::rule_log::push_branch("nominal", || label.to_string());
    }
}

macro_rules! first_hit {
    (|$member:ident| $call:expr; $($entries:tt)+) => {
        first_hit!(
            @stage &(),
            $crate::transfer::grammar::nominal_chain::stages::StageResult::is_hit,
            |$member| $call; $($entries)+
        )
    };
    (|$member:ident| $call:expr, hit = $hit:expr; $($entries:tt)+) => {
        first_hit!(@stage &(), $hit, |$member| $call; $($entries)+)
    };
    (site = $site:expr, |$member:ident| $call:expr; $($entries:tt)+) => {
        first_hit!(
            @stage $site,
            $crate::transfer::grammar::nominal_chain::stages::StageResult::is_hit,
            |$member| $call; $($entries)+
        )
    };
    (@stage $site:expr, $hit:expr, |$member:ident| $call:expr;
        $first:expr => $first_func:path $(, $key:expr => $func:path)* $(,)?) => {'stage: {
        use $crate::transfer::grammar::nominal_chain::stages::{Admit, MemberLabel, record_member};
        let stage = MemberLabel::label(&$first);
        first_hit!(@member 'stage, stage, $site, $hit, |$member| $call; $first => $first_func);
        $(first_hit!(@member 'stage, stage, $site, $hit, |$member| $call; $key => $func);)*
        None
    }};
    (@member $block:lifetime, $stage:ident, $site:expr, $hit:expr, |$member:ident| $call:expr;
        $key:expr => $func:path) => {
        let admitted = Admit::admits(&$key, $stage, $site);
        let result = if admitted {
            let $member = $func;
            let _rewriting = jk_trans_lexicon::lex_record::RewriteRuleScope::enter(
                $stage,
                MemberLabel::label(&$key),
            );
            Some($call)
        } else {
            None
        };
        let hit = result.as_ref().is_some_and($hit);
        record_member($stage, MemberLabel::label(&$key), hit);
        if hit {
            break $block result;
        }
    };
}

pub(super) use first_hit;
