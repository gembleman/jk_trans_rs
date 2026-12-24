pub use crate::rewrite_ir::StageKind as Stage;

#[derive(Clone, Copy, Debug)]
pub enum Step<R, B = &'static str> {
    Band(B),
    Stable(B),
    Rust(R),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    FileOrder,
    Longest,
}

impl Selection {
    pub const fn keyword(self) -> Option<&'static str> {
        match self {
            Selection::FileOrder => None,
            Selection::Longest => Some("longest"),
        }
    }

    pub fn from_keyword(keyword: &str) -> Option<Selection> {
        [Selection::Longest].into_iter().find(|selection| selection.keyword() == Some(keyword))
    }

    pub const fn is_longest(self) -> bool {
        matches!(self, Selection::Longest)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Band<N = &'static str> {
    pub name: N,
    pub selection: Selection,
}

#[derive(Clone, Debug, Default)]
pub struct StagePlan {
    pub steps: Vec<Step<String, Band<String>>>,
    pub guards: Vec<String>,
}

impl StagePlan {
    pub fn bands(&self) -> Vec<&Band<String>> {
        self.steps
            .iter()
            .filter_map(|step| match step {
                Step::Band(band) | Step::Stable(band) => Some(band),
                Step::Rust(_) => None,
            })
            .collect()
    }

    pub fn band_name(&self, index: usize) -> String {
        self.bands().get(index).map_or_else(|| format!("#{index}"), |band| band.name.clone())
    }
}

macro_rules! rust_steps {
    ($name:ident { $($variant:ident),* $(,)? }) => {
        #[derive(Clone, Copy, Debug)]
        pub enum $name {
            $($variant),*
        }

        impl $name {
            pub const NAMES: &'static [&'static str] = &[$(stringify!($variant)),*];

            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $(stringify!($variant) => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

rust_steps!(LexicalRust {
    NanteKotoNai,
    FormalNounRetag,
    RepeatedNounConcur,
    StageDirectionRenyou,
});

rust_steps!(AnalysisRust {
    MergeLickOnomatopoeia,
    ReadNounExcess,
});

rust_steps!(BranchRust {});

rust_steps!(GrammarRust {
    SpellExcessTail,
    FrontExcess,
    MergeKatakanaFragments,
    RejoinWordFinalLongMark,
    MergeStretchedKana,
    MarkStutterFragments,
    RetagTto,
    RetagKanaNameRuns,
    MergeBellyIppai,
    MergeBrokenCopulaMarks,
    RetagKatakanaSymbols,
});
