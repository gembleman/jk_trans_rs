use crate::token::pos;
use crate::transfer::context::punct::QUESTION_MARKS;
use super::*;
use crate::hangul;
use crate::data_table::{self, DataTable, Row};
use crate::table_schema::{COPULA_RESIDUE_TAIL, DEFAULT_SURFACE};
use crate::transfer::grammar::nominal_chain::{ChainEffect, NominalChainMatch, NominalTail, NominalWord};
use crate::transfer::grammar::predicate_chain::ka_closing;
use crate::transfer::inflection::Polarity;
use crate::transfer::sentence_idiom::{
    attachable_previous, is_boundary, korean_before_marks,
    previous_korean, sentence_start, set_previous_korean, occupied_span, word_text,
};

impl TransferPlanner<'_> {
    pub(super) fn plan_copula_residue(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let at = self.state.nodes.len().checked_sub(1)?;
        if !self.state.nodes[at].is_unknown_word() {
            return None;
        }
        let first = &tokens[index];
        match first.surface.as_ref() {
            "て" if first.is(pos::PARTICLE) => self.plan_quote_te(tokens, at, index),
            "を" if first.is(pos::PARTICLE) => self.plan_ellipsis_wo(tokens, at, index),
            _ => {
                for (end, surface) in self.surface_run(tokens, index).iter().rev() {
                    if self.copula_pattern(tokens, at, index, end, surface) {
                        return Some(end - index);
                    }
                }
                None
            }
        }
    }

    fn opens_kamo_shirenai(&self, tokens: &[Token], end: usize, includes_ka: bool) -> bool {
        let ka_at = if includes_ka { end - 1 } else { end };
        let is_ka = |token: &Token| token.is(pos::PARTICLE) && token.lemma_base() == "か";
        let is_mo = |token: &Token| token.is(pos::PARTICLE) && token.lemma_base() == "も";
        tokens.get(ka_at).is_some_and(is_ka) && tokens.get(ka_at + 1).is_some_and(is_mo)
    }

    fn noun_before(&self, tokens: &[Token], at: usize) -> Option<usize> {
        let previous = attachable_previous(&self.state.nodes, at)?;
        let (_, end) = occupied_span(&self.state.nodes[previous])?;
        tokens[end - 1].is_noun_or_pronoun().then_some(previous)
    }

    fn attach_run(&mut self, at: usize, previous: usize, from: usize, to: usize, suffix: &str) {
        if let Some(korean) = previous_korean(&self.state.nodes[previous]).map(str::to_owned) {
            set_previous_korean(&mut self.state.nodes[previous], format!("{korean}{suffix}"));
        }
        self.cover(at, from, to, "idiom.copula_tail");
    }

    fn copula_pattern(&mut self, tokens: &[Token], at: usize, index: usize, end: usize, surface: &str) -> bool {
        match surface {
            "でしか" => {
                let Some(previous) = attachable_previous(&self.state.nodes, at) else {
                    return false;
                };
                let Some((_, previous_end)) = occupied_span(&self.state.nodes[previous]) else {
                    return false;
                };
                let last = &tokens[previous_end - 1];
                if last.is(pos::PRONOUN)
                    && semantic_class::has_sym(
                        last.surface.sym(),
                        SemClass::ShikaPlacePronounSurface,
                    )
                    && word_text(&self.state.nodes[previous]).is_some()
                {
                    self.attach_run(at, previous, index, end, "서밖에");
                    return true;
                }
                false
            }
            _ if semantic_class::has(surface, SemClass::DeWaNaiSurface) => {
                if self.opens_kamo_shirenai(tokens, end, surface.ends_with('か')) {
                    return false;
                }
                let next_is_question =
                    tokens.get(end).is_some_and(|token| token.surface.starts_with(QUESTION_MARKS));
                self.plan_de_wa_nai(tokens, at, index, end, surface, next_is_question)
            }
            "では" => {
                if !tokens[index].is(pos::PARTICLE) {
                    return false;
                }
                let Some(previous) = self.noun_before(tokens, at) else {
                    return false;
                };
                let Some((_, previous_end)) = occupied_span(&self.state.nodes[previous]) else {
                    return false;
                };
                if tokens[previous_end - 1].surface.as_ref() == "以外" {
                    self.attach_run(at, previous, index, end, "에서는");
                    return true;
                }
                false
            }
            _ if semantic_class::has(surface, SemClass::NaNoSurface) => {
                self.plan_na_no(tokens, at, index, end, surface)
            }
            _ if semantic_class::has(surface, SemClass::NanCopulaSurface) => {
                self.plan_nan(tokens, at, index, end, surface)
            }
            _ => false,
        }
    }

    fn plan_de_wa_nai(
        &mut self,
        tokens: &[Token],
        at: usize,
        index: usize,
        end: usize,
        surface: &str,
        next_is_question: bool,
    ) -> bool {
        let Some(previous) = at.checked_sub(1) else {
            return false;
        };
        let Some((_, previous_end)) = occupied_span(&self.state.nodes[previous]) else {
            return false;
        };
        let de_is_copula_or_particle = tokens[index].is(pos::AUX_VERB) || tokens[index].is(pos::PARTICLE);
        if previous_end != index || !de_is_copula_or_particle {
            return false;
        }
        let last = &tokens[previous_end - 1];
        let particle_like =
            semantic_class::has_sym(last.surface.sym(), SemClass::DegreeParticleSurface);
        let noun = self.noun_before(tokens, at);
        if noun.is_none() && !(particle_like && word_text(&self.state.nodes[previous]).is_some()) {
            return false;
        }
        let tail = residue_tail(ResidueKind::DeWaNai, surface);
        let question = if tail.question && !next_is_question { "?" } else { "" };
        let text = format!("{}{question}", tail.korean);
        let asked = ka_closing::asks_in_bare_form(tokens, index)
            && (next_is_question || (tail.question && self.boundary_at(tokens, end)));
        if let Some(noun) = noun.filter(|_| !asked)
            && let Some(korean) = previous_korean(&self.state.nodes[noun]).map(str::to_owned)
        {
            set_previous_korean(
                &mut self.state.nodes[noun],
                crate::semantic_class::negated_copula_subject(&korean),
            );
        }
        self.cover_as(at, index, end, PlanNodeKind::word(text), "idiom.de_wa_arimasen");
        true
    }

    fn plan_na_no(&mut self, tokens: &[Token], at: usize, index: usize, end: usize, surface: &str) -> bool {
        let tail = residue_tail(ResidueKind::NaNo, surface);
        if !tail.connective && !self.boundary_at(tokens, end) {
            return false;
        }
        if let Some(previous) = self.noun_before(tokens, at)
            && let Some(korean) = previous_korean(&self.state.nodes[previous]).map(str::to_owned)
        {
            let suffix = hangul::josa(&korean, tail.korean, tail.korean_no_coda);
            self.attach_run(at, previous, index, end, suffix);
            return true;
        }
        if tail.connective && (at == 0 || is_boundary(Some(&self.state.nodes[at - 1]))) {
            self.cover_as(at, index, end, PlanNodeKind::word(tail.korean), "idiom.nano_ni");
            return true;
        }
        false
    }

    fn plan_nan(&mut self, tokens: &[Token], at: usize, index: usize, end: usize, surface: &str) -> bool {
        let tail = residue_tail(ResidueKind::Nan, surface);
        if let Some(previous) = self.noun_before(tokens, at)
            && let Some(korean) = previous_korean(&self.state.nodes[previous]).map(str::to_owned)
        {
            let suffix = hangul::josa(&korean, tail.korean, tail.korean_no_coda);
            self.attach_run(at, previous, index, end, suffix);
            return true;
        }
        let after_closing = previous_nonblank_node(&self.state.nodes, at)
            .map(|previous| &self.state.nodes[previous])
            .is_some_and(|node| {
                matches!(node.kind(), PlanNodeKind::Punctuation { text, .. }
                    if text.chars().any(|c| matches!(c, '」' | '』' | ')' | '】' | ']')))
            });
        if !tail.standalone.is_empty()
            && !after_closing
            && sentence_start(&self.state.nodes, at, false)
        {
            self.cover_as(at, index, end, PlanNodeKind::word(tail.standalone), "idiom.nan_what");
            return true;
        }
        false
    }

    fn plan_quote_te(&mut self, tokens: &[Token], at: usize, index: usize) -> Option<usize> {
        let previous = self.noun_before(tokens, at)?;
        let korean = previous_korean(&self.state.nodes[previous])?.to_owned();
        let next = tokens.get(index + 1)?;
        if self.boundary_at(tokens, index + 1) {
            return None;
        }
        let suffix = if next.is(pos::VERB)
            && semantic_class::has_base(&next.lemma, SemClass::QuoteVerbLemma)
        {
            hangul::josa(&korean, "이라고", "라고")
        } else if semantic_class::has_sym(next.surface.sym(), SemClass::QuoteNounSurface) {
            hangul::josa(&korean, "이라는", "라는")
        } else {
            return None;
        };
        self.attach_run(at, previous, index, index + 1, suffix);
        Some(1)
    }

    fn plan_ellipsis_wo(&mut self, tokens: &[Token], at: usize, index: usize) -> Option<usize> {
        let (previous, korean) = korean_before_marks(&self.state.nodes, at)?;
        let (_, previous_end) = occupied_span(&self.state.nodes[previous])?;
        let ellipsis = self.state.nodes[previous + 1..at]
            .iter()
            .any(|node| matches!(node.kind(), PlanNodeKind::Punctuation { text, .. } if text.contains('…')));
        if !ellipsis || previous_end > index || !tokens[previous_end - 1].is_noun_or_pronoun() {
            return None;
        }
        let suffix = hangul::josa(&korean, "을", "를");
        self.cover_as(at, index, index + 1, PlanNodeKind::QuotedJosa { with_coda: suffix, without_coda: suffix }, "idiom.ellipsis_wo");
        Some(1)
    }

    pub(super) fn settle_de_shika(&mut self, tokens: &[Token], from: usize) {
        if from < 2 || from >= self.state.nodes.len() {
            return;
        }
        let shika = from - 1;
        let previous = shika - 1;
        if !self.state.nodes[shika].is_unknown_word() {
            return;
        }
        let (Some((start, end)), Some((_, previous_end)), Some((next_start, next_end))) =
            (
                occupied_span(&self.state.nodes[shika]),
                occupied_span(&self.state.nodes[previous]),
                occupied_span(&self.state.nodes[from]),
            )
        else {
            return;
        };
        if end - start != 1
            || tokens[start].surface.as_ref() != "しか"
            || previous_end != start
            || next_start != end
            || !tokens[previous_end - 1].is(pos::AUX_VERB)
        {
            return;
        }
        let PlanNodeKind::Nominal(chain) = self.state.nodes[previous].kind() else {
            return;
        };
        if !matches!(chain.tail, NominalTail::Copula(_)) || !chain.particles.is_empty() || chain.words.is_empty() {
            return;
        }
        let PlanNodeKind::Predicate(predicate) = self.state.nodes[from].kind() else {
            return;
        };
        let is_nai = tokens[next_start..next_end].iter().any(|token| token.lemma_untagged() == "無い");
        let is_negated_aru = predicate.stem.text == "있" && predicate.inflection.polarity == Polarity::Negative;
        if !(is_nai || is_negated_aru) {
            return;
        }
        let mut inflection = predicate.inflection.clone();
        inflection.polarity = Polarity::Affirmative;
        let only = NominalChainMatch {
            model_kept_genitive: false,
            spoken_drops_genitive: false,
            effect: ChainEffect::Plain,
            words: vec![NominalWord { korean: "뿐".to_owned(), spaced: true, ..NominalWord::default() }],
            particles: Vec::new(),
            tail: NominalTail::Copula(inflection),
            rule_id: "idiom.de_shika",
        };
        if let PlanNodeKind::Nominal(chain) = self.state.nodes[previous].kind_mut() {
            chain.tail = NominalTail::None;
            if let Some(last) = chain.words.last_mut() {
                last.push_text("일");
            }
        }
        self.state.nodes.splice(
            shika..from + 1,
            [PlanNode::plain_over_tokens(
                NormalizedSpan::new(start, next_end),
                PlanNodeKind::Nominal(only),
                "idiom.de_shika",
                NodeTag::Other,
            )],
        );
        self.state.resolve_unknown_at(start);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
enum ResidueKind {
    DeWaNai,
    NaNo,
    Nan,
}

impl ResidueKind {
    const ALL: [Self; 3] = [Self::DeWaNai, Self::NaNo, Self::Nan];
}

struct ResidueTail {
    kind: ResidueKind,
    surface: &'static str,
    korean: &'static str,
    korean_no_coda: &'static str,
    standalone: &'static str,
    question: bool,
    connective: bool,
}

static COPULA_RESIDUE_TAILS: DataTable<Vec<ResidueTail>> = DataTable::new(load_residue_tails);

fn load_residue_tails() -> Result<Vec<ResidueTail>, String> {
    let tails = data_table::load_rows(&COPULA_RESIDUE_TAIL)?
        .iter()
        .map(residue_tail_of)
        .collect::<Result<Vec<_>, _>>()?;
    for kind in ResidueKind::ALL {
        if !tails.iter().any(|tail| tail.kind == kind && tail.surface == DEFAULT_SURFACE) {
            return Err(format!("{}: each kind needs a default row (*)", COPULA_RESIDUE_TAIL.file));
        }
    }
    Ok(tails)
}

fn residue_tail_of(row: &Row<'static>) -> Result<ResidueTail, String> {
    let kind = row.cell(0).parse::<ResidueKind>()
        .map_err(|_| row.cell_error(0, "kind must be de_wa_nai, na_no or nan"))?;
    Ok(ResidueTail {
        kind,
        surface: row.cell(1),
        korean: row.cell(2),
        korean_no_coda: row.cell(3),
        standalone: row.cell(4),
        question: data_table::flag_cell(row, 5)?,
        connective: data_table::flag_cell(row, 6)?,
    })
}

fn residue_tail(kind: ResidueKind, surface: &str) -> &'static ResidueTail {
    let tails = COPULA_RESIDUE_TAILS.get();
    tails
        .iter()
        .find(|tail| tail.kind == kind && tail.surface == surface)
        .or_else(|| tails.iter().find(|tail| tail.kind == kind && tail.surface == DEFAULT_SURFACE))
        .expect("the default row of each kind is checked at load")
}

pub(in crate::transfer) fn check_copula_residue() -> Result<(), String> {
    COPULA_RESIDUE_TAILS.check()
}
