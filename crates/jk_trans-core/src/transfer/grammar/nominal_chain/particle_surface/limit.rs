use super::*;
use crate::transfer::table_eval::static_tables::{PARTICLE_DEGREE_REF, PARTICLE_EMPHASIS_REF, PARTICLE_LIMIT_REF};

#[derive(Clone, Copy)]
pub enum CopulaScope {
    Any,
    Closing { quoted: bool },
}

fn is_explanatory_no_or_n(token: &Token) -> bool {
    token.is(pos::PARTICLE)
        && semantic_class::has_sym(token.surface.sym(), SemClass::ExplanatoryNoSurface)
}

fn closes_clause(copula: &Token, after: Option<&Token>) -> bool {
    match copula.copula_form() {
        Some(CopulaForm::PlainPast | CopulaForm::PolitePast) => {
            after.is_some_and(Token::is_ta_aux_surface)
        }
        Some(_) => true,
        None => {
            (copula.is_da_or_desu_aux()
                && copula.surface.as_ref() == "な"
                && after.is_some_and(is_explanatory_no_or_n))
                || (copula.is_de_copula() && after.is_some_and(is_aru_predicative))
        }
    }
}

pub fn affirmed_copula_at(tokens: &[Token], at: usize, scope: CopulaScope) -> bool {
    let Some(copula) = tokens.get(at) else {
        return false;
    };
    let after = tokens.get(at + 1);
    let in_scope = match scope {
        CopulaScope::Any => copula.is_da_or_desu_aux(),
        CopulaScope::Closing { quoted } => {
            copula.is_mitai_stem()
                || closes_clause(copula, after) && (quoted || !after.is_some_and(Token::is_enumeration_to))
        }
    };
    in_scope && !after.is_some_and(|next| next.is(pos::BINDING_PARTICLE) || next.is_nai())
}

pub fn recognize_limit_particles(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_LIMIT_REF, probe).into()
}

pub fn recognize_emphasis_particles(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_EMPHASIS_REF, probe).into()
}

pub fn not_only_tail_len(tokens: &[Token], dake_index: usize) -> Option<usize> {
    let after = |offset: usize| tokens.get(dake_index + offset);
    let copula = after(1).filter(|de| de.is(pos::AUX_VERB) && de.has_da_or_desu_lemma())?;
    let topic = after(2).is_some_and(|wa| wa.is_lemma(pos::BINDING_PARTICLE, "は"));
    let negation_offset = if topic { 3 } else { 2 };
    let negation = after(negation_offset)?;
    let closes_phrase = after(negation_offset + 1).is_none_or(|tail| !tail.is(pos::PARTICLE));
    (copula.surface.as_ref() == "で" && negation.is_nai() && negation.form.is_stem_continuative() && closes_phrase)
        .then_some(negation_offset + 1)
}

pub fn recognize_degree_particles(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_DEGREE_REF, probe).into()
}

pub fn is_compared_nominal(token: &Token) -> bool {
    (token.is(pos::NOUN) || token.is(pos::PRONOUN)) && !is_quantity_word(token)
}

pub fn is_quantity_word(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL)
        || super::super::reading::is_counter_pos(token)
        || crate::transfer::lexicon::starts_with_kanji_numeral(token)
        || token.surface.chars().any(|c| c.is_ascii_digit())
}
