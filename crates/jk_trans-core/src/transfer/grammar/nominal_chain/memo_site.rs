use std::cell::Cell;

use jk_trans_rules_ir::generate_schema::{
    DeCond, DeDefaultCond, DeFinishCond, FromCond, GenitiveDropCond, GenitivePairCond, KotoHeadCond,
    KotoRoleCond,
};

use super::memo;

pub(super) trait CondIndex: Copy {
    fn index(self) -> usize;
}

macro_rules! impl_cond_index {
    ($($cond:ty),+ $(,)?) => {
        $(
            impl CondIndex for $cond {
                fn index(self) -> usize {
                    self as usize
                }
            }
        )+
    };
}

impl_cond_index!(
    DeCond,
    DeDefaultCond,
    DeFinishCond,
    FromCond,
    GenitiveDropCond,
    GenitivePairCond,
    KotoHeadCond,
    KotoRoleCond,
);

pub(super) fn cond_slots<const N: usize>() -> [Cell<Option<bool>>; N] {
    std::array::from_fn(|_| Cell::new(None))
}

pub(super) trait MemoSite {
    type Cond: CondIndex;

    fn slots(&self) -> &[Cell<Option<bool>>];

    fn judge(&self, cond: Self::Cond) -> bool;

    fn holds(&self, cond: Self::Cond) -> bool {
        memo(&self.slots()[cond.index()], || self.judge(cond))
    }
}
