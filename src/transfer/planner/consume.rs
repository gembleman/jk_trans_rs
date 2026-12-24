use crate::semantic_class::{self, SemClass};
use crate::token::{joined_surface, pos};
use super::*;
use crate::transfer::orphan_hosts::is_wonder_kashira;
use crate::transfer::spoken_gloss::{WordSite, voice_token_word};

fn spoken_symbol_text(tokens: &[Token], index: usize) -> String {
    let token = &tokens[index];
    let stretched_vowel = token.is(pos::SUPPLEMENTARY_SYMBOL_GENERAL)
        && token.surface.chars().count() == 1
        && token.surface.chars().all(|c| matches!(c, 'あ' | 'い' | 'う' | 'え' | 'お'))
        && index > 0
        && is_small_kana_tail(&tokens[index - 1]);
    stretched_vowel
        .then(|| kana::transliterate_kana(&token.surface))
        .flatten()
        .unwrap_or_else(|| token.surface.to_string())
}

impl TransferPlanner<'_> {
    pub(super) fn consume(&mut self, tokens: &[Token], index: usize) -> usize {
        self.handle_gap_before(index);
        if let Some(consumed) = self.consume_stage(tokens, index) {
            return consumed;
        }
        self.consume_default_word(tokens, index)
    }

    pub(super) fn consume_mata_ha(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let token = &tokens[index];
        if token.is_lemma(pos::CONJUNCTION, "又")
            && let Some(next) = tokens.get(index + 1)
            && next.is_lemma(pos::BINDING_PARTICLE, "は")
            && !self.line.gap_before(index + 1)
        {
            self.push_node(
                PlanOrigin::Tokens(NormalizedSpan::new(index, index + 2)),
                PlanNodeKind::word("또는"),
                "lex.mata_ha",
            );
            return Some(2);
        }
        None
    }

    pub(super) fn consume_degree_particle(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let token = &tokens[index];
        if token.is(pos::ADVERBIAL_PARTICLE) && semantic_class::has_exact_lemma(token, SemClass::DakeKuraiHodoLemma) {
            let rank_after_numeral =
                index > 0 && tokens[index - 1].is(pos::NOUN_NUMERAL) && !self.line.gap_before(index);
            let status_before_particle = tokens.get(index + 1).is_some_and(|next| {
                next.is(pos::CASE_PARTICLE) && semantic_class::has_sym(next.surface.sym(), SemClass::GaWoCaseSurface)
            });
            let degree = if token.surface.as_ref() != "位" {
                "정도"
            } else if rank_after_numeral {
                "위"
            } else if status_before_particle {
                "지위"
            } else {
                "정도"
            };
            self.push_token_tagged(
                index,
                PlanNodeKind::word(degree),
                "lex.degree_particle",
                NodeTag::DegreeParticle,
            );
            return Some(1);
        }
        None
    }

    pub(super) fn consume_numeral(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let token = &tokens[index];
        if token.is(pos::NOUN_NUMERAL) {
            let limit = self.line.joined_until(index, tokens.len());
            let slice: &[Token] = &tokens[index..limit];
            if let Some(lexeme) = match_numeral_lexeme(self.dictionary, slice, 0) {
                if lexeme.unknown {
                    self.note_unknown(&lexeme.korean, index);
                }
                self.push_node_tagged(
                    PlanOrigin::Tokens(NormalizedSpan::new(index, index + lexeme.len)),
                    PlanNodeKind::word(lexeme.korean),
                    lexeme.rule_id,
                    NodeTag::of_word(lexeme.kind),
                );
                return Some(lexeme.len);
            }
        }
        None
    }

    pub(super) fn consume_kana_tail(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let token = &tokens[index];
        let stutter_fragment = token.is_stutter_start() || token.mark.stutter_filler;
        if !stutter_fragment && is_small_kana_tail(token) {
            let kind = PlanNodeKind::KanaTail(token.surface.to_string());
            self.push_token_tagged(index, kind, "chain.kana_tail", NodeTag::KanaTail);
            return Some(1);
        }
        None
    }

    pub(super) fn consume_stutter_start(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let token = &tokens[index];
        if !token.is_stutter_start() {
            return None;
        }
        let (repeat_count, literal) = match token.mark.stutter {
            Some(StutterMark::Start { repeat, literal }) => (repeat, literal),
            _ => (1, false),
        };
        let mut end = index + 1;
        while end < tokens.len() && tokens[end].mark.stutter_filler {
            end += 1;
        }
        let surface = joined_surface(&tokens[index..end]);
        let fallback = kana::transliterate_kana(&surface);
        let kind = PlanNodeKind::StutterStart { repeat_count, fallback, literal };
        self.push_token_tagged(index, kind, "chain.stutter_start", NodeTag::StutterStart);
        Some(1)
    }

    pub(super) fn consume_stutter_filler(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        if !tokens[index].mark.stutter_filler {
            return None;
        }
        self.push_token_tagged(index, PlanNodeKind::StutterFiller, "chain.stutter_filler", NodeTag::StutterFiller);
        Some(1)
    }

    pub(super) fn consume_punctuation(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let token = &tokens[index];
        if !is_punctuation(token) {
            return None;
        }
        let before_neg = token.mark.before_neg;
        let kind = PlanNodeKind::Punctuation {
            text: if before_neg {
                token.kana.to_string()
            } else {
                spoken_symbol_text(tokens, index)
            },
            opening: is_opening_punctuation(&token.surface),
            placement: if before_neg { PunctPlacement::BeforeNegation } else { PunctPlacement::Plain },
        };
        self.push_token_tagged(index, kind, "punct", NodeTag::Punct);
        Some(1)
    }

    pub(super) fn consume_honorific_prefix(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let token = &tokens[index];
        if token.is_go_prefix()
            && !self.line.gap_before(index + 1)
            && !self.line.origins().barrier_before(index + 1)
            && tokens.get(index + 1).is_some_and(|next| {
                next.is(pos::NOUN) || next.is(pos::VERB) || next.is(pos::ADJECTIVE) || next.is(pos::ADJECTIVAL_NOUN)
            })
        {
            let kind = PlanNodeKind::word(String::new());
            self.push_token(index, kind, "lex.drop_honorific_prefix");
            return Some(1);
        }
        None
    }

    fn consume_default_word(&mut self, tokens: &[Token], index: usize) -> usize {
        let token = &tokens[index];
        let mut word = grammar::nominal_chain::default_word(self.dictionary, token);
        let site = WordSite::of_token(self.line.register(), tokens, index, self.line.origins());
        voice_token_word(&mut word, tokens, index, site);
        let unknown = word.unknown;
        let nante = word.unknown && token.is_surface(pos::ADVERBIAL_PARTICLE, "なんて");
        if word.unknown {
            self.note_unknown(&word.korean, index);
        }
        let tag = NodeTag::of_word(word.kind);
        let kind = PlanNodeKind::Word {
            text: word.korean,
            explicitly_spaced: word.spaced,
            lex: word.lex,
        };
        self.push_token_tagged(index, kind, word.rule_id, tag);
        if is_wonder_kashira(token) && let Some(consumed) = self.plan_question_ka(tokens, index) {
            return consumed;
        }
        if nante && let Some(consumed) = self.plan_nante(tokens, index) {
            self.state.resolve_unknown_at(index);
            return consumed;
        }
        if unknown {
            return self.consume_unknown_word(tokens, index);
        }
        1
    }

    fn consume_unknown_word(&mut self, tokens: &[Token], index: usize) -> usize {
        self.unknown_tail_stage(tokens, index).unwrap_or(1)
    }

    pub(super) fn tail_orphan_no(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        if tokens[index].is_surface(pos::PARTICLE, "の") {
            return self.plan_orphan_no(tokens, index);
        }
        None
    }

    pub(super) fn tail_you_ni(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        self.plan_you_ni_tail(tokens, index).then_some(1)
    }

    pub(super) fn tail_te_chain(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let token = &tokens[index];
        if token.is_surface(pos::PARTICLE, "て") || token.is_surface(pos::CONJUNCTIVE_PARTICLE, "で") {
            return self.plan_te_chain(tokens, index);
        }
        None
    }

    pub(super) fn tail_polite_main(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        self.plan_polite_tail(tokens, index, TailPass::Main)
    }

    pub(super) fn tail_polite_copula(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        if tokens[index].is(pos::NOMINALIZING_PARTICLE) {
            return self.plan_polite_tail(tokens, index, TailPass::Copula);
        }
        None
    }

    pub(super) fn tail_note_late_candidate(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        self.note_late_tail_candidate(tokens, index);
        None
    }

    pub(super) fn tail_polite_late(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        if self.options.late_tails {
            return self.plan_polite_tail(tokens, index, TailPass::Late);
        }
        None
    }
}
