use super::*;
use crate::ja_head::JaHead;
use crate::transfer::chain_tail::{self, Follow};
use crate::transfer::generate::realize_frame_ending;
use crate::transfer::grammar::nominal_chain::HeadOrigin;
use crate::transfer::inflection::Register;
use crate::transfer::ir::Frame;

const RULE_NOMINALIZER: &str = "chain.nominalizer";

pub fn written_as_is(token: &Token) -> bool {
    token.orth_base.is_empty() || token.orth_base == token.surface
}

pub fn noun_head_listed(state: &ChainState, input: &ChainInput<'_>) -> bool {
    noun_head_at(state, input).is_some()
}

pub fn rest_ends_quote(state: &ChainState, input: &ChainInput<'_>) -> bool {
    input.tokens.get(state.cursor + 1..).and_then(<[Token]>::last).is_some_and(Token::is_quote_particle)
}

pub fn chain_tail_claims_rest(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let follow = Follow {
        next: input.next_first(),
        question: input.ctx.next.is_question_punct(),
        final_or_symbol: input.closes_or_symbol(),
    };
    let host_end = last_token_before(input, state.cursor);
    !input.ctx.retried_prefix
        && chain_tail::lookup(&input.tokens[state.cursor..], host_end, follow).is_some()
}

fn particle_run_keeps_noun_side(rest: &[Token], taken: usize) -> bool {
    taken == 0 || rest.get(taken).is_none_or(|token| !token.is(pos::AUX_VERB))
}

fn is_closed_inflection(token: &Token) -> bool {
    let closed_form = token.form.is(JaForm::Adnominal) || token.form.is(JaForm::Terminal);
    closed_form && !token.is_plain_adnominal_da()
}

fn is_auxiliary_or_particle(token: &Token) -> bool {
    token.is(pos::AUX_VERB) || token.is(pos::PARTICLE)
}

fn is_continuative_de(token: &Token, copula: &Inflection) -> bool {
    token.surface.as_ref() == "で" && copula.ending.frames.contains(&Frame::Relation(Rel::And))
}

fn is_means_copula(token: &Token) -> bool {
    token.is_de_copula()
}

pub fn ends_open_degree_means(tokens: &[Token], cut: usize) -> bool {
    let [.., head, copula] = &tokens[..cut] else { return false };
    is_means_copula(copula)
        && noun_head_row(head, Tense::Past, &no_tame_reading)
            .is_some_and(|row| row.tail == TailNeed::Open && row.follow == FollowRun::Any)
}

fn noun_side_follow(rest: &[Token], row: &NounHeadRow) -> Vec<Frame> {
    let means_by_copula = row.tail != TailNeed::Copula
        && row.follow == FollowRun::Any
        && rest.first().is_some_and(is_means_copula);
    let leading = means_by_copula.then_some(Frame::Focus(Particle::Means));
    let particles = rest[usize::from(means_by_copula)..].iter().map_while(follow_frame);
    leading.into_iter().chain(particles).collect()
}

fn nominalized_state(state: &ChainState, input: &ChainInput<'_>, taken: usize) -> ChainState {
    let mut next = state.clone();
    next.advance(input, 1 + taken);
    next.head = JaHead::Noun;
    next
}

fn clause_register(inflection: &Inflection) -> Register {
    if inflection.polite { Register::Haeyo } else { Register::Plain }
}

fn frames_after_head<'a>(row: &NounHeadRow, follow: &'a [Frame]) -> &'a [Frame] {
    match follow {
        [Frame::Focus(Particle::Dative), rest @ ..] if row.follow == FollowRun::AbsorbDative => rest,
        _ => follow,
    }
}

fn clause_copula_inflection(
    state: &ChainState,
    row: &NounHeadRow,
    follow: &[Frame],
    copula: Inflection,
) -> Option<Inflection> {
    let negative = copula.polarity == Polarity::Negative;
    let past = copula.tense == Tense::Past;
    let copula_ending =
        if copula.ending == FrameEnding::GUESS_WILL_FINAL { FrameEnding::CONFIRM } else { copula.ending };
    let follow = frames_after_head(row, follow);
    let ending = ir::noun_head_copula(row.head, follow, copula_ending, negative, past, copula.polite)?;
    let inflection = Inflection { polite: state.polite || copula.polite, ..state.inflection(ending, RULE_NOMINALIZER) };
    realize_frame_ending(&state.baked_stem(), &inflection, clause_register(&inflection))?;
    Some(inflection)
}

fn clause_bare_inflection(state: &ChainState, row: &NounHeadRow, follow: &[Frame]) -> Option<Inflection> {
    let ending = ir::noun_head_bare(row.head, frames_after_head(row, follow))?;
    let inflection = state.inflection(ending, RULE_NOMINALIZER);
    realize_frame_ending(&state.baked_stem(), &inflection, clause_register(&inflection))?;
    Some(inflection)
}

fn may_end_with_head(row: &NounHeadRow, input: &ChainInput<'_>) -> bool {
    let next_bunsetsu_continues_copula = input.next_first().is_some_and(is_auxiliary_or_particle);
    match row.tail {
        TailNeed::Copula => false,
        TailNeed::Open => !next_bunsetsu_continues_copula,
        TailNeed::Closing => input.closes_or_comma() && !next_bunsetsu_continues_copula,
    }
}

fn run_read_at(
    state: &ChainState,
    input: &ChainInput<'_>,
    row: &NounHeadRow,
    follow: &[Frame],
) -> Option<Inflection> {
    let adverbial = row.tail != TailNeed::Copula;
    let host_end = last_token_before(input, state.cursor);
    if adverbial && !host_end.is_some_and(is_closed_inflection) {
        return None;
    }
    let rest_len = input.tokens.len() - state.cursor - 1;
    if follow.len() == rest_len {
        return may_end_with_head(row, input).then(|| clause_bare_inflection(state, row, follow)).flatten();
    }
    let copula_token = &input.tokens[state.cursor + 1 + follow.len()];
    if adverbial && !is_auxiliary_or_particle(copula_token) {
        return None;
    }
    let nominalized = nominalized_state(state, input, follow.len());
    let copula = copula_reading(&nominalized, input, HeadOrigin::NounHeadRow)?;
    if adverbial && is_continuative_de(copula_token, &copula) {
        return None;
    }
    clause_copula_inflection(state, row, follow, copula)
}

pub fn match_nominalizer(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some(row) = noun_head_at(state, input) else {
        return Proposal::NoMatch;
    };
    let row = &row;
    let rest = &input.tokens[state.cursor + 1..];
    let follow = noun_side_follow(rest, row);
    let longest_run = if row.follow == FollowRun::Bare { 0 } else { follow.len() };
    let lone_means_declined = row.tail == TailNeed::Copula;
    (0..=longest_run)
        .rev()
        .filter(|&taken| particle_run_keeps_noun_side(rest, taken))
        .filter(|&taken| !(lone_means_declined && follow[..taken] == [Frame::Focus(Particle::Means)]))
        .filter(|&taken| row.tail != TailNeed::Copula || taken < rest.len())
        .find_map(|taken| run_read_at(state, input, row, &follow[..taken]))
        .map(|inflection| {
            let note = Note::new(state.cursor, input.tokens.len(), "Nominalizer");
            Proposal::Done(state.stem.clone(), inflection, vec![note])
        })
        .unwrap_or(Proposal::NoMatch)
}
