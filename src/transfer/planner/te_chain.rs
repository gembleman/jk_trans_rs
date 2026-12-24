use crate::token::pos;
use crate::ja_form::JaForm;
use super::*;
use crate::conjugate::{PredKind, Stem};
use crate::layer::TeAuxKind;
use jk_trans_lexicon::lex_record::LexRecords;
use crate::transfer::sentence_idiom::{attachable_previous, occupied_span};

struct TeHost {
    at: usize,
    previous: usize,
    stem_text: String,
    a_form: String,
    adjective: bool,
}

#[derive(Clone, Copy)]
enum TeFollow {
    AdjectiveSa,
    Boundary,
    CopulaTail,
    ParticleMo,
    Aux,
}

impl TransferPlanner<'_> {
    pub(super) fn plan_te_chain(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let host = self.te_host(tokens, index)?;
        match self.te_follow(&host, tokens, index + 1) {
            TeFollow::AdjectiveSa => self.te_adjective_sa(&host, tokens, index),
            TeFollow::Boundary => {
                Some(self.commit_te(&host, format!("{}고", host.stem_text), index, index + 1))
            }
            TeFollow::CopulaTail => self.te_copula_tail(&host, tokens, index),
            TeFollow::ParticleMo => {
                Some(self.commit_te(&host, format!("{}도", host.a_form), index, index + 2))
            }
            TeFollow::Aux => self.te_aux(&host, tokens, index),
        }
    }

    fn te_host(&self, tokens: &[Token], index: usize) -> Option<TeHost> {
        let at = self.state.nodes.len() - 1;
        if index == 0 || !self.state.nodes[at].is_unknown_word() {
            return None;
        }
        let previous = attachable_previous(&self.state.nodes, at)?;
        let PlanNodeKind::Word { text, .. } = self.state.nodes[previous].kind() else {
            return None;
        };
        let korean = text.trim().to_owned();
        if self.state.nodes[previous].tag() != NodeTag::Word || !korean.ends_with('다') || korean.chars().count() < 2 {
            return None;
        }
        let (_, previous_end) = occupied_span(&self.state.nodes[previous])?;
        let last = &tokens[previous_end - 1];
        let renyou = last.form.is(JaForm::Continuative);
        let adjective = last.is(pos::ADJECTIVE) && renyou;
        let verb = last.is(pos::VERB) && renyou;
        if !adjective && !verb {
            return None;
        }
        let stem_text = korean.trim_end_matches('다').to_owned();
        let kind = if adjective { PredKind::Descriptive } else { PredKind::Action };
        let a_form = Stem::new(stem_text.clone(), kind).a_form();
        Some(TeHost { at, previous, stem_text, a_form, adjective })
    }

    fn te_follow(&self, host: &TeHost, tokens: &[Token], next: usize) -> TeFollow {
        let boundary = self.boundary_at(tokens, next);
        let token = tokens.get(next);
        let is_copula = token.is_some_and(|t| {
            semantic_class::has_sym(t.surface.sym(), SemClass::DaDesuSurface)
        });
        if host.adjective && !boundary && !is_copula {
            TeFollow::AdjectiveSa
        } else if boundary {
            TeFollow::Boundary
        } else if is_copula && token.is_some_and(|t| t.is(pos::AUX_VERB)) {
            TeFollow::CopulaTail
        } else if token.is_some_and(|t| t.is(pos::PARTICLE) && t.surface.as_ref() == "も")
            && !self.line.gap_before(next)
        {
            TeFollow::ParticleMo
        } else {
            TeFollow::Aux
        }
    }

    fn te_adjective_sa(&mut self, host: &TeHost, tokens: &[Token], index: usize) -> Option<usize> {
        let resolved = tokens.get(index + 1).is_some_and(|t| {
            t.is(pos::NOUN)
                || t.is(pos::PRONOUN)
                || t.is(pos::VERB)
                || t.is(pos::ADJECTIVE)
                || t.is(pos::ADJECTIVAL_NOUN)
                || t.is(pos::ADVERB)
                || t.is(pos::ADNOMINAL)
                || !grammar::nominal_chain::default_word(self.dictionary, t).unknown
        });
        if !resolved {
            return None;
        }
        Some(self.commit_te(host, format!("{}서", host.a_form), index, index + 1))
    }

    fn te_copula_tail(&mut self, host: &TeHost, tokens: &[Token], index: usize) -> Option<usize> {
        let next = index + 1;
        if self.line.gap_before(next) {
            return None;
        }
        let particle = tokens.get(next + 1).map(|t| t.surface.as_ref());
        let has_final_particle = !self.line.gap_before(next + 1)
            && tokens.get(next + 1).is_some_and(|t| t.is(pos::PARTICLE))
            && particle.is_some_and(|p| crate::transfer::rewrite_table::CommonList::ToneParticleSurfaces.contains(p))
            && self.boundary_at(tokens, next + 2);
        let end = if has_final_particle { next + 2 } else { next + 1 };
        if !has_final_particle && !self.boundary_at(tokens, next + 1) {
            return None;
        }
        let stem_text = &host.stem_text;
        let joined = if tokens[next].surface.as_ref() == "だ" {
            format!("{stem_text}고 말이야")
        } else {
            format!("{stem_text}고요")
        };
        Some(self.commit_te(host, joined, index, end))
    }

    fn te_aux(&mut self, host: &TeHost, tokens: &[Token], index: usize) -> Option<usize> {
        let next = index + 1;
        let aux = tokens.get(next).filter(|t| {
            (t.is(pos::VERB) || t.is(pos::AUX_VERB))
                && semantic_class::has_base(&t.lemma, SemClass::TechainAuxLemma)
        })?;
        if self.line.gap_before(next) {
            return None;
        }
        let korean = if semantic_class::has_base(&aux.lemma, SemClass::TechainIruLemma) {
            format!("{}고", host.stem_text)
        } else {
            host.a_form.clone()
        };
        let width = self.commit_te(host, korean, index, next);
        if semantic_class::has_base(&aux.lemma, SemClass::TechainShimauLemma) {
            let word = grammar::nominal_chain::default_word(self.dictionary, aux);
            let text = format!("{}다", TeAuxKind::Completive.korean_stem());
            let kind = PlanNodeKind::Word {
                text,
                explicitly_spaced: word.spaced,
                lex: LexRecords::default(),
            };
            self.push_token_tagged(next, kind, word.rule_id, NodeTag::of_word(word.kind));
            return Some(width + 1);
        }
        Some(width)
    }

    fn commit_te(&mut self, host: &TeHost, korean: String, index: usize, end: usize) -> usize {
        self.set_host(host.previous, korean);
        self.cover(host.at, index, end, "idiom.te_chain");
        end - index
    }

    fn set_host(&mut self, previous: usize, korean: String) {
        if let PlanNodeKind::Word { text, .. } = self.state.nodes[previous].kind_mut() {
            *text = korean;
        }
    }
}
