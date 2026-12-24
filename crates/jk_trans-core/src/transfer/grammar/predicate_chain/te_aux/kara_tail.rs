use super::*;
use crate::token::{CopulaForm, pos};

const RULE_COPULA: &str = "chain.te_kara_copula";
const THEN_IS: &str = "고 난 다음이";

fn te_kara_copula(state: &ChainState, input: &ChainInput<'_>) -> Option<Inflection> {
    let tail_start = state.cursor + 2;
    let tail = input.tokens.get(tail_start..)?;
    let [first, particles @ ..] = tail else {
        return None;
    };
    let da = first.is_copula(CopulaForm::Plain);
    let desu = first.is_copula(CopulaForm::Polite);
    let ka = first.is(pos::PARTICLE) && first.lemma.as_ref() == "か";
    if !(da || desu || ka) {
        return None;
    }
    let site = MoodSite::Copula { bare: false, interrogative_head: false };
    let mood = if ka {
        let run_before = mood_token_before(input.tokens, tail_start);
        match final_particle_mood(run_before, tail, site) {
            Some((mood, consumed)) if consumed == tail.len() => mood,
            _ if particles.is_empty() && input.ctx.next.is_final() => FrameEnding::QUESTION,
            _ => return None,
        }
    } else if particles.is_empty() {
        FrameEnding::DECLARATIVE
    } else {
        let run_before = mood_token_before(input.tokens, tail_start + 1);
        match final_particle_mood(run_before, particles, site) {
            Some((mood, consumed)) if consumed == particles.len() => mood,
            _ => return None,
        }
    };
    let mood = if ka && mood == FrameEnding::QUESTION { FrameEnding::WONDER } else { mood };
    Some(state.inflection(mood, RULE_COPULA).with_polite(desu))
}

pub fn copula_tail_proposal(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let mood = te_kara_copula(state, input)?;
    let relayed = Stem::layered(&state.baked_stem(), Layer::phrase(Join::Go, THEN_IS, PredKind::Copula));
    let notes = vec![Note::new(state.cursor, input.tokens.len(), "TeKaraCopula")];
    Some(Proposal::Done(relayed, mood, notes))
}
