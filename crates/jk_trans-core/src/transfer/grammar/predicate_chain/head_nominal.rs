
use super::*;
use super::interp::mirror_enum;
use super::tame::{TameReading, tame_reading};
use std::cell::OnceCell;
use crate::ja_head::JaHead;
use crate::transfer::ir::{AdnTense, FixedMode, Frame, HostLink, NomKind};
use crate::transfer::table_eval::columns::EnumIn;
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    NOUN_CLAUSE_FOLLOW_REF, NOUN_HEAD_REF, NounClauseFollowRowIn, NounHeadRowIn,
};
use jk_trans_rules_ir::generate_schema as schema;
use jk_trans_rules_ir::table_data::{self as data, FollowFrame, NounLink};
pub use jk_trans_rules_ir::table_data::{FollowRun, TailNeed};

mirror_enum!(pub(crate) fn particle_of(schema::Particle => Particle) {
    Topic, Also, Subject, Object, Genitive, Dative, Locative, Means, With, Only, Bakke, Until,
    EvenRado, EvenJocha, Koso
});
mirror_enum!(fn fixed_mode_of(schema::FixedMode => FixedMode) {
    Attach, Word, Replace, CopulaReplace
});

fn frame_of(found: &FollowFrame<'static>) -> Frame {
    match *found {
        FollowFrame::Focus(particle) => Frame::Focus(particle_of(particle)),
        FollowFrame::Fixed { text, mode } => Frame::Fixed { text, mode: fixed_mode_of(mode) },
    }
}

fn host_link_of(link: NounLink) -> HostLink {
    match link {
        NounLink::Tensed => HostLink::Adnominal(AdnTense::Tensed),
        NounLink::Prospective => HostLink::Adnominal(AdnTense::Prospective),
        NounLink::Past => HostLink::Adnominal(AdnTense::Past),
        NounLink::Gi => HostLink::Nominal(NomKind::Gi),
    }
}

#[derive(Clone, Copy)]
pub struct NounHeadRow {
    pub follow: FollowRun,
    pub tail: TailNeed,
    pub head: ir::NounHead,
}

fn noun_head_row_of(found: &data::NounHead<'static>) -> NounHeadRow {
    let head = ir::NounHead { lead: found.lead, link: host_link_of(found.link), word: found.word };
    NounHeadRow { follow: found.follow, tail: found.tail, head }
}

pub fn no_tame_reading() -> Option<TameReading> {
    None
}

fn tame_reading_fits(reading: &dyn Fn() -> Option<TameReading>, wanted: TameReading) -> bool {
    reading() == Some(wanted)
}

pub fn noun_head_row(
    token: &Token,
    host_tense: Tense,
    reading: &dyn Fn() -> Option<TameReading>,
) -> Option<NounHeadRow> {
    let fits = |wanted: TameReading| tame_reading_fits(reading, wanted);
    let input = NounHeadRowIn {
        token: Some(token),
        host: EnumIn::Value(schema::Tense::from(host_tense)),
        reading: EnumIn::Fits(&fits),
    };
    let ShapeLookup::Selected(Chosen { row, .. }) = table_eval::select(NOUN_HEAD_REF, &input) else {
        return None;
    };
    Some(noun_head_row_of(&row.out()))
}

pub fn gi_head_row(
    token: &Token,
    host_tense: Tense,
    reading: &dyn Fn() -> Option<TameReading>,
) -> Option<NounHeadRow> {
    noun_head_row(token, host_tense, reading)
        .filter(|row| row.head.link == HostLink::Nominal(NomKind::Gi))
}

pub fn noun_head_takes_copula(token: &Token) -> bool {
    [TameReading::Cause, TameReading::Purpose].into_iter().any(|reading| {
        gi_head_row(token, Tense::NonPast, &|| Some(reading))
            .is_some_and(|row| row.tail == TailNeed::Copula)
    })
}

pub fn tensed_noun_head_tail(token: &Token) -> Option<TailNeed> {
    noun_head_row(token, Tense::NonPast, &no_tame_reading)
        .filter(|row| row.head.link == HostLink::Adnominal(AdnTense::Tensed))
        .map(|row| row.tail)
}

pub fn noun_head_at(state: &ChainState, input: &ChainInput<'_>) -> Option<NounHeadRow> {
    let head = input.tokens.get(state.cursor)?;
    let tail = &input.tokens[state.cursor + 1..];
    let decided = OnceCell::new();
    let reading = || Some(*decided.get_or_init(|| tame_reading(state, input, tail)));
    noun_head_row(head, state.tense.reading(), &reading)
}

pub fn follow_frame(token: &Token) -> Option<Frame> {
    let input = NounClauseFollowRowIn { token: Some(token) };
    let ShapeLookup::Selected(Chosen { row, .. }) =
        table_eval::select(NOUN_CLAUSE_FOLLOW_REF, &input)
    else {
        return None;
    };
    Some(frame_of(&row.out()))
}

fn follow_frames(rest: &[Token]) -> Option<Vec<Frame>> {
    if rest.is_empty() {
        return None;
    }
    rest.iter().map(follow_frame).collect()
}

fn head_nominal_follow(state: &ChainState, rest: &[Token]) -> Option<Inflection> {
    let follow = follow_frames(rest)?;
    if follow.as_slice() == [Frame::Focus(Particle::Means)] {
        return None;
    }
    Some(state.inflection(ir::noun_clause_follow(&follow), "chain.head_nominal"))
}

fn is_literary_no_adnominal(state: &ChainState, input: &ChainInput<'_>, no: &Token) -> bool {
    !state.polite
        && state.head == JaHead::Literary
        && no.is_surface(pos::CASE_PARTICLE, "の")
        && state.cursor + 1 == input.tokens.len()
        && role::at_site(input, role::EndSite::NominalHead)
}

pub fn head_nominal(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some(no) = input.tokens.get(state.cursor) else {
        return Proposal::NoMatch;
    };
    if is_literary_no_adnominal(state, input, no) {
        let inflection = state.inflection(FrameEnding::ADNOMINAL, "chain.literary_no_adnominal");
        return Proposal::done_inflected_to_end(state.stem.clone(), inflection, state, input, "LiteraryNoAdnominal");
    }
    if !no.is_surface(pos::NOMINALIZING_PARTICLE, "の") {
        return Proposal::NoMatch;
    }
    input
        .tokens
        .get(state.cursor + 1..)
        .and_then(|rest| head_nominal_follow(state, rest))
        .map_or(Proposal::NoMatch, |inflection| {
            Proposal::done_inflected_to_end(state.stem.clone(), inflection, state, input, "HeadNominal")
        })
}
