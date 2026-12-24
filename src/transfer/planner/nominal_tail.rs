use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::ja_form::JaForm;
use super::*;
use crate::hangul;
use crate::symbols::{SymbolId, symbol_of};
use crate::transfer::sentence_idiom::{
    attachable_previous, korean_before_marks, occupied_span,
    previous_korean, set_previous_korean,
};
use crate::transfer::table_eval::columns::{EnumAfterIn, EnumIn, RunIn};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, expect_column};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{NOMINAL_TAIL_REF, NominalTailRow, NominalTailRowIn};
use jk_trans_rules_ir::generate_schema::{Closing, NominalHost};
use jk_trans_rules_ir::table_ir::fixed::TailRealization;
use jk_trans_rules_ir::table_ref::col;

expect_column!(NominalTailRow::TAIL: col::SurfaceRun);

const RULE: &str = "idiom.nominal_tail";

struct TailSite {
    previous: usize,
    start: usize,
    end: usize,
    paused: bool,
}

fn is_present_adnominal_predicate(token: &Token) -> bool {
    (token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB))
        && !token.is_ta_aux()
        && token.form.is(JaForm::Adnominal)
}

fn modifies_tokoro(token: &Token) -> bool {
    token.is(pos::ADNOMINAL)
        || token.is_surface(pos::CASE_PARTICLE, "の")
        || (token.is(pos::NOUN) && !token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
        || ((token.is(pos::ADJECTIVE) || token.is(pos::SUFFIX_ADJECTIVAL))
            && token.form.is(JaForm::Adnominal))
}

impl TransferPlanner<'_> {
    fn tail_host_fits(&self, tokens: &[Token], site: &TailSite, host: NominalHost) -> bool {
        if site.paused || host == NominalHost::Pause {
            return site.paused && host == NominalHost::Pause && self.paused_host_fits(tokens, site);
        }
        if site.end - site.start != 1 {
            return false;
        }
        let token = &tokens[site.start];
        match host {
            NominalHost::Degree => self.follows_degree_particle(site),
            NominalHost::Kurai => self.follows_degree_particle(site) && token.lemma.as_ref() == "くらい",
            NominalHost::Place => token.is(pos::PRONOUN) && semantic_class::has_sym(token.surface.sym(), SemClass::PlacePronounSurface),
            NominalHost::What => {
                token.is(pos::PRONOUN)
                    && token.lemma.as_ref() == "何"
                    && self.previous_korean_is(site.previous, "뭐")
            }
            NominalHost::Tokoro | NominalHost::TokoroAdn => self.tokoro_host_fits(tokens, site, host),
            NominalHost::Pause => false,
        }
    }

    fn paused_host_fits(&self, tokens: &[Token], site: &TailSite) -> bool {
        tokens[site.end - 1].is_noun_or_pronoun()
            && previous_korean(&self.state.nodes[site.previous]).is_some_and(|korean| !korean.trim().is_empty() && !korean.trim_end().ends_with('다'))
    }

    fn follows_degree_particle(&self, site: &TailSite) -> bool {
        self.state.nodes[site.previous].tag() == NodeTag::DegreeParticle
    }

    fn previous_korean_is(&self, previous: usize, word: &str) -> bool {
        previous_korean(&self.state.nodes[previous]).is_some_and(|korean| korean.trim() == word)
    }

    fn tokoro_host_fits(&self, tokens: &[Token], site: &TailSite, host: NominalHost) -> bool {
        let start = site.start;
        let token = &tokens[start];
        if !token.is(pos::NOUN) || token.surface.as_ref() != "ところ" || start == 0 || self.line.gap_before(start) {
            return false;
        }
        if !self.previous_korean_is(site.previous, "곳") {
            return false;
        }
        let before = &tokens[start - 1];
        let line_starts_with_bracket_noun = !before.surface.chars().last().is_some_and(char::is_alphanumeric);
        if line_starts_with_bracket_noun {
            return false;
        }
        if host == NominalHost::TokoroAdn {
            return is_present_adnominal_predicate(before);
        }
        modifies_tokoro(before)
    }

    fn nominal_closing(&self, tokens: &[Token], end: usize) -> Closing {
        if self.boundary_at(tokens, end) { Closing::Boundary } else { Closing::Joined }
    }

    fn lookup_nominal_tail(
        &self,
        tokens: &[Token],
        index: usize,
        site: &TailSite,
    ) -> ShapeLookup<NominalTailRow> {
        let run = self.surface_run(tokens, index);
        let symbols: Vec<SymbolId> = run.iter().map(|(_, surface)| symbol_of(surface)).collect();
        let fits = |host: NominalHost| self.tail_host_fits(tokens, site, host);
        let closing = |consumed: usize| self.nominal_closing(tokens, index + consumed);
        let input = NominalTailRowIn {
            tail: RunIn { tokens: &tokens[index..], symbols: &symbols },
            host: EnumIn::Fits(&fits),
            closing: EnumAfterIn(&closing),
        };
        table_eval::select(NOMINAL_TAIL_REF, &input)
    }

    pub(super) fn plan_nominal_tail(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let at = self.state.nodes.len().checked_sub(1)?;
        if index == 0 || !self.state.nodes[at].is_unknown_word() || self.line.gap_before(index) {
            return None;
        }
        let adjacent = attachable_previous(&self.state.nodes, at).filter(|&previous| matches!(self.state.nodes[previous].kind(), PlanNodeKind::Word { .. }));
        let site = if let Some(previous) = adjacent {
            let (start, end) = occupied_span(&self.state.nodes[previous])?;
            TailSite { previous, start, end, paused: false }
        } else {
            let (previous, _) = korean_before_marks(&self.state.nodes, at)?;
            let (start, end) = occupied_span(&self.state.nodes[previous])?;
            let marks = &self.state.nodes[previous + 1..at];
            let pause_only = !marks.is_empty()
                && marks.iter().all(|node| match node.kind() {
                    PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. } => {
                        !text.is_empty() && text.chars().all(|c| matches!(c, '…' | '‥' | '、' | ',' | '・'))
                    }
                    kind if kind.is_blank() => true,
                    _ => false,
                });
            if !pause_only {
                return None;
            }
            TailSite { previous, start, end, paused: true }
        };
        let TailSite { previous, end, paused, .. } = site;
        if !paused && end != index {
            return None;
        }
        let found = self.lookup_nominal_tail(tokens, index, &site);
        let ShapeLookup::Selected(Chosen { row, consumed }) = found else { return None };
        let realization = row.out();
        let stop = index + consumed;
        if let (TailRealization::Attach { with_coda, without_coda }, false) = (realization, paused) {
            let kind = PlanNodeKind::QuotedJosa { with_coda, without_coda };
            self.cover_as(at, index, stop, kind, RULE);
            return Some(consumed);
        }
        let text = previous_korean(&self.state.nodes[previous])?.to_owned();
        let korean = text.trim_start();
        let lead = &text[..text.len() - korean.len()];
        let new_text = match realization {
            TailRealization::Replace(word) => format!("{lead}{word}"),
            TailRealization::Attach { with_coda, without_coda } => {
                let suffix = if with_coda == without_coda { with_coda } else { hangul::josa(korean, with_coda, without_coda) };
                format!("{lead}{korean}{suffix}")
            }
        };
        set_previous_korean(&mut self.state.nodes[previous], new_text);
        self.cover(at, index, stop, RULE);
        Some(consumed)
    }
}
