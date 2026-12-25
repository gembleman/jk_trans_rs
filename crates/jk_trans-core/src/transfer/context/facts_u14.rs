use std::sync::OnceLock;

use super::facts::{BoolFact, OptFact};
use super::facts_native_u14::{DouKaSuruKind, NyanNounKind, SonnaKotoKind, TooriKind};
use super::*;
use crate::transfer::grammar::nominal_chain::{DouKaSuruRole, KotoHead, KotoOutcome, KotoRole, SonnaKotoRole, TooriRole};
use crate::transfer::grammar::nominal_chain::{is_fault_noun, is_toori_token};

bitflags::bitflags! {
    #[derive(Clone, Copy)]
    struct PairWords: u8 {
        const TAME = 1 << 0;
        const KOTO = 1 << 1;
        const TOORI = 1 << 2;
        const DOU = 1 << 3;
    }
}

impl PairWords {
    fn of_token(token: &Token) -> PairWords {
        let mut words = PairWords::empty();
        words.set(PairWords::TAME, token.is_tame_noun() || is_fault_noun(token));
        words.set(PairWords::KOTO, token.is_koto_noun());
        words.set(PairWords::TOORI, is_toori_token(token));
        words.set(PairWords::DOU, token.is_lemma(pos::ADVERB, "どう"));
        words
    }
}

#[derive(Clone, Copy)]
pub struct RoleSite<'a> {
    pub flags: &'a LineFlags,
    pub tokens: &'a [Token],
    pub origins: Origins<'a>,
    pub segments: &'a [Bunsetsu],
}

impl grammar::PairRoles<'_> {
    pub fn lex_role(&self) -> Option<grammar::nominal_chain::LexRole> {
        self.lazy.get_optional(OptFact::LEX_ROLE)
    }

    pub fn nyan_noun(&self) -> Option<bool> {
        self.lazy.get_optional::<NyanNounKind>(OptFact::NYAN_NOUN_KIND).map(NyanNounKind::bare)
    }

    pub fn nani_determiner(&self) -> Option<&'static str> {
        let (env, index) = self.lazy.env_and_index()?;
        env.data().genitive_drops.determiner(env.tokens, env.segments, index)
    }

    pub fn quality_adnominal(&self) -> Option<&'static str> {
        let (env, index) = self.lazy.env_and_index()?;
        env.data().genitive_drops.quality_adnominal(env.tokens, env.segments, index)
    }

    pub fn modifies_thing_noun(&self) -> bool {
        self.lazy.env_and_index().is_some_and(|(env, index)| {
            env.data().genitive_drops.modifies_thing_noun(env.tokens, env.segments, index)
        })
    }

    pub fn genitive_drops_when_spoken(&self) -> bool {
        self.lazy.env_and_index().is_some_and(|(env, index)| {
            env.data().genitive_drops.drops_when_spoken(env.tokens, env.segments, index)
        })
    }

    pub fn genitive_kept_by_model(&self) -> bool {
        self.lazy.env_and_index().is_some_and(|(env, index)| {
            env.data().genitive_drops.kept_by_model(env.tokens, env.segments, index)
        })
    }
}

impl RoleSite<'_> {
    pub fn tame(&self, index: usize) -> Option<TameRole> {
        self.flags.env(self.tokens, self.origins, self.segments).optional_fact(OptFact::TAME_ROLE, index)
    }

    pub fn de_mo(&self, index: usize) -> Option<DeMoRole> {
        self.flags.env(self.tokens, self.origins, self.segments).optional_fact(OptFact::DE_MO_ROLE, index)
    }

    pub fn toori(&self, index: usize) -> Option<TooriRole> {
        let kind: Option<TooriKind> =
            self.flags.env(self.tokens, self.origins, self.segments).optional_fact(OptFact::TOORI_KIND, index);
        kind.map(TooriKind::role)
    }

    pub fn dou_ka_suru(&self, index: usize) -> Option<DouKaSuruRole> {
        let kind: Option<DouKaSuruKind> =
            self.flags.env(self.tokens, self.origins, self.segments).optional_fact(OptFact::DOU_KA_SURU_KIND, index);
        kind.map(DouKaSuruKind::role)
    }

    pub fn sonna_koto(&self, index: usize) -> Option<SonnaKotoRole> {
        let kind: Option<SonnaKotoKind> =
            self.flags.env(self.tokens, self.origins, self.segments).optional_fact(OptFact::SONNA_KOTO_KIND, index);
        kind.map(SonnaKotoKind::role)
    }

    pub fn until_koto(&self, index: usize) -> Option<KotoRole> {
        let found = self.flags.env(self.tokens, self.origins, self.segments).fact(BoolFact::UNTIL_KOTO, index);
        found.then(|| KotoRole {
            kind: KotoHead::Thing,
            form: KotoOutcome::Word,
            koto_end: self.segments[index].span.end,
            cause: false,
        })
    }

    pub fn toori_head(&self, index: usize) -> bool {
        self.flags.env(self.tokens, self.origins, self.segments).fact(BoolFact::TOORI_HEAD, index)
    }
}

#[derive(Default)]
pub struct HeadPairMemo {
    koto_heads: OnceLock<Vec<OnceLock<Option<KotoRole>>>>,
    words: OnceLock<PairWords>,
}

#[derive(Clone, Copy)]
pub struct HeadPairs<'a> {
    site: RoleSite<'a>,
}

impl<'a> HeadPairs<'a> {
    pub fn of(site: RoleSite<'a>) -> Self {
        Self { site }
    }

    pub fn at(&self, index: usize) -> SegmentHeadPair<'a> {
        SegmentHeadPair { site: self.site, index }
    }
}

#[derive(Clone, Copy)]
pub struct SegmentHeadPair<'a> {
    site: RoleSite<'a>,
    index: usize,
}

impl SegmentHeadPair<'_> {
    fn line_has(&self, word: PairWords) -> bool {
        let site = &self.site;
        let found = || {
            let words = site.tokens.iter().map(PairWords::of_token);
            words.fold(PairWords::empty(), PairWords::union)
        };
        site.flags.head_pairs.words.get_or_init(found).contains(word)
    }

    pub fn tame_head(&self) -> Option<TameRole> {
        self.line_has(PairWords::TAME).then(|| self.site.tame(self.index))?
    }

    pub fn koto_head(&self) -> Option<KotoRole> {
        if !self.line_has(PairWords::KOTO) {
            return None;
        }
        let site = &self.site;
        let compute = || grammar::nominal_chain::koto_role(site.tokens, site.segments, self.index);
        let cells = site.flags.head_pairs.koto_heads.get_or_init(|| {
            site.segments.iter().map(|_| OnceLock::new()).collect()
        });
        match cells.get(self.index) {
            Some(cell) => *cell.get_or_init(compute),
            None => compute(),
        }
    }

    pub fn until_koto(&self) -> Option<KotoRole> {
        self.line_has(PairWords::KOTO).then(|| self.site.until_koto(self.index))?
    }

    pub fn sonna_koto(&self) -> Option<SonnaKotoRole> {
        self.line_has(PairWords::KOTO).then(|| self.site.sonna_koto(self.index))?
    }

    pub fn dou_ka_suru(&self) -> Option<DouKaSuruRole> {
        self.line_has(PairWords::DOU).then(|| self.site.dou_ka_suru(self.index))?
    }

    pub fn toori(&self) -> Option<TooriRole> {
        self.line_has(PairWords::TOORI).then(|| self.site.toori(self.index))?
    }

    pub fn toori_head(&self) -> bool {
        self.line_has(PairWords::TOORI) && self.site.toori_head(self.index)
    }
}
