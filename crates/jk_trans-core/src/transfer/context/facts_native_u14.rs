use super::facts::{
    AtCommaFactReads, ContextEnumNative, ContextSegNative, FactData, encode_de_mo_role_value,
    encode_dou_ka_suru_kind_value, encode_lex_role_value, encode_nyan_noun_kind_value,
    encode_sonna_koto_kind_value, encode_tame_role_value, encode_toori_kind_value,
};
use super::*;
use crate::transfer::grammar::nominal_chain::{DouKaSuruRole, SonnaKotoRole, TooriDemo, TooriRole};

const TAME_TAIL_OFFSET: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooriKind {
    As,
    DemoSore,
    DemoKono,
    DemoAno,
    DemoDono,
    Following,
    Street,
}

impl TooriKind {
    fn of(role: TooriRole) -> Self {
        match role {
            TooriRole::As => TooriKind::As,
            TooriRole::Following => TooriKind::Following,
            TooriRole::Street => TooriKind::Street,
            TooriRole::Demonstrative(TooriDemo::Sore) => TooriKind::DemoSore,
            TooriRole::Demonstrative(TooriDemo::Kono) => TooriKind::DemoKono,
            TooriRole::Demonstrative(TooriDemo::Ano) => TooriKind::DemoAno,
            TooriRole::Demonstrative(TooriDemo::Dono) => TooriKind::DemoDono,
        }
    }

    pub fn role(self) -> TooriRole {
        match self {
            TooriKind::As => TooriRole::As,
            TooriKind::Following => TooriRole::Following,
            TooriKind::Street => TooriRole::Street,
            TooriKind::DemoSore => TooriRole::Demonstrative(TooriDemo::Sore),
            TooriKind::DemoKono => TooriRole::Demonstrative(TooriDemo::Kono),
            TooriKind::DemoAno => TooriRole::Demonstrative(TooriDemo::Ano),
            TooriKind::DemoDono => TooriRole::Demonstrative(TooriDemo::Dono),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DouKaSuruKind {
    Event,
    EventHonorific,
    Strange,
}

impl DouKaSuruKind {
    fn of(role: DouKaSuruRole) -> Self {
        match role {
            DouKaSuruRole::Event { honorific: false } => DouKaSuruKind::Event,
            DouKaSuruRole::Event { honorific: true } => DouKaSuruKind::EventHonorific,
            DouKaSuruRole::Strange => DouKaSuruKind::Strange,
        }
    }

    pub fn role(self) -> DouKaSuruRole {
        match self {
            DouKaSuruKind::Event => DouKaSuruRole::Event { honorific: false },
            DouKaSuruKind::EventHonorific => DouKaSuruRole::Event { honorific: true },
            DouKaSuruKind::Strange => DouKaSuruRole::Strange,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SonnaKotoKind {
    Plain,
    Topic,
}

impl SonnaKotoKind {
    fn of(role: SonnaKotoRole) -> Self {
        if role.topic { SonnaKotoKind::Topic } else { SonnaKotoKind::Plain }
    }

    pub fn role(self) -> SonnaKotoRole {
        SonnaKotoRole { topic: self == SonnaKotoKind::Topic }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NyanNounKind {
    Bare,
    Copula,
}

impl NyanNounKind {
    fn of(bare: bool) -> Self {
        if bare { NyanNounKind::Bare } else { NyanNounKind::Copula }
    }

    pub fn bare(self) -> bool {
        self == NyanNounKind::Bare
    }
}

fn ends_bare_at(reads: &AtCommaFactReads, index: usize) -> bool {
    let Some(next) = reads.segments.get(index) else {
        return true;
    };
    let is_comma = next.kind == BunsetsuKind::Symbol && reads.at_comma(index);
    grammar::ends_bare_after(Some(next.content_kind), is_comma)
}

pub(super) fn tame_role_value(reads: &AtCommaFactReads, at: usize) -> u8 {
    let (tokens, segments) = (reads.tokens, reads.segments);
    let ends_bare = || ends_bare_at(reads, at + TAME_TAIL_OFFSET);
    encode_tame_role_value(tame_role(tokens, segments, at, ends_bare))
}

pub(super) fn enum_native(native: ContextEnumNative, env: &FactData, at: usize) -> u8 {
    let (tokens, segments) = (env.tokens, env.segments);
    match native {
        ContextEnumNative::DeMoRoleValue => encode_de_mo_role_value(de_mo_role(tokens, segments, at)),
        ContextEnumNative::LexRoleValue => {
            encode_lex_role_value(grammar::nominal_chain::lex_role(tokens, segments, at))
        }
        ContextEnumNative::TooriKindValue => {
            encode_toori_kind_value(grammar::nominal_chain::toori_role(tokens, segments, at).map(TooriKind::of))
        }
        ContextEnumNative::DouKaSuruKindValue => encode_dou_ka_suru_kind_value(
            grammar::nominal_chain::dou_ka_suru_role(tokens, segments, at).map(DouKaSuruKind::of),
        ),
        ContextEnumNative::SonnaKotoKindValue => encode_sonna_koto_kind_value(
            grammar::nominal_chain::sonna_koto_role(tokens, segments, at).map(SonnaKotoKind::of),
        ),
        ContextEnumNative::NyanNounKindValue => {
            encode_nyan_noun_kind_value(nyan_noun_tail_at(tokens, segments, at).map(NyanNounKind::of))
        }
        _ => unreachable!("enum native outside the u14 set"),
    }
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    match native {
        ContextSegNative::UntilKotoFound => {
            grammar::nominal_chain::until_koto_role(env.tokens, env.segments, at).is_some()
        }
        _ => unreachable!("not a u14 native"),
    }
}
