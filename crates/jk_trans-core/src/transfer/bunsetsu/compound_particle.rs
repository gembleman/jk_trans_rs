use crate::token::{joined_surface, pos, te_wa_at};
use crate::ja_form::{CForm, JaForm};
use super::*;
use std::cell::Cell;
use std::sync::LazyLock;
use crate::teiru_aspect::SAHEN_LIGHT_VERB;
use crate::semantic_class::{self, SemClass};
use crate::transfer::surface_marks::is_closing_bracket_punct;
use crate::transfer::context::neighbor::modifies_past_comma;
use crate::transfer::grammar::nominal_chain::{at_clause_start, ki_idiom_of_nominal};
use crate::transfer::grammar::{is_interrogative_word, is_sentence_stop, predicate_chain};
use crate::transfer::lexicon::{CollocationNounKeys, CollocationVerbKeys};
use crate::transfer::table_eval::columns::{FactsIn, TokensIn};
use crate::transfer::table_eval::handle::Row;
use crate::transfer::table_eval::word_gate::LemmaGate;
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::table_eval::{self, HeadAt, RealizationFailure, enum_name};
use crate::transfer::table_eval::static_tables::{
    COMPOUND_PARTICLE_REF, CompoundParticleRow, CompoundParticleRowProbe,
};
use jk_trans_rules_ir::generate_schema::{
    CparticleCond, CparticleFlag, CparticleForm, CparticleKind, CparticleLead, CparticleShape,
};
use jk_trans_rules_ir::lexicon_rules::CollocCondSet;
use jk_trans_rules_ir::table_ir::fixed::CompoundParticleIR;

mod causal;
mod distributive;
mod expectation;

pub use distributive::tsuki_after_quantity;

#[derive(Clone, Copy)]
pub struct CompoundParticle {
    row: Row<CompoundParticleRow>,
    ir: &'static CompoundParticleIR,
}

impl CompoundParticle {
    pub fn is(self, kind: CparticleKind) -> bool {
        self.ir.kind == Some(kind)
    }

    fn has_form(self, form: CparticleForm) -> bool {
        self.ir.has_form(form)
    }

    pub fn row_id(self) -> &'static str {
        self.row.id()
    }
}

impl PartialEq for CompoundParticle {
    fn eq(&self, other: &Self) -> bool {
        self.row == other.row
    }
}

impl Eq for CompoundParticle {}

impl std::fmt::Debug for CompoundParticle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.row.id())
    }
}

fn lookup_compound_particle(
    stem: &str,
    head: &Token,
    segment: &[Token],
    head_at: Option<&HeadAt>,
    fact: &dyn Fn(CparticleCond) -> bool,
    first_function: &[Token],
    second_function: &[Token],
) -> Option<CompoundParticle> {
    let host_in_class = |name: &str| {
        head_at.is_some_and(|host| {
            SemClass::from_name(name)
                .is_some_and(|class| semantic_class::has_sym(host.head().lemma.untagged_sym(), class))
        })
    };
    let probe = CompoundParticleRowProbe {
        stem: Some(stem),
        verb: Some(Some(head)),
        fixed: Some(TokensIn::of(segment)),
        fact: Some(FactsIn { lemma: None, head: head_at, fact, class: &host_in_class }),
    };
    let tracing = pattern_trace::enabled();
    let yielded = Cell::new(0usize);
    let found = table_eval::matching(COMPOUND_PARTICLE_REF, &probe).find_map(|row| {
        let particle = CompoundParticle { row, ir: row.out() };
        let realized =
            compound_particle_realization(particle, head, first_function, second_function);
        if tracing {
            yielded.set(yielded.get() + 1);
            record_realization(particle, realized.as_ref().map(|realized| realized.shape));
        }
        realized.map(|_| particle)
    });
    if tracing && found.is_none() {
        let reason = if yielded.get() == 0 {
            RealizationFailure::NoCandidate
        } else {
            RealizationFailure::RealizationFailed
        };
        reason.record(Phase::Realize, "lookup_compound_particle", |record| {
            record.text("stem", stem).number("yielded", yielded.get());
        });
    }
    found
}

fn record_realization(particle: CompoundParticle, shape: Option<CparticleShape>) {
    pattern_trace::record(|record| {
        record.phase(Phase::Realize).event("realize").text("row", particle.row.id());
        match shape {
            Some(shape) => record.result(Outcome::Confirmed).text("shape", enum_name(shape)),
            None => record.result(Outcome::Rejected),
        };
    });
}

pub fn compound_particle_lemma(
    stem: &str,
    verb: &Token,
    head_function: &[Token],
) -> Option<CompoundParticle> {
    lookup_compound_particle(
        stem,
        verb,
        std::slice::from_ref(verb),
        None,
        &|_| false,
        &[],
        head_function,
    )
}

static UNGOVERNED_VERBS: LazyLock<LemmaGate> = LazyLock::new(|| {
    LemmaGate::of_rows(COMPOUND_PARTICLE_REF, CompoundParticleRow::VERB, |row| {
        row.out().has_flag(CparticleFlag::Ungoverned)
    })
});

struct MergeHeads {
    by_stem: Vec<(&'static str, LemmaGate)>,
    any_stem: LemmaGate,
}

fn head_verbs(selected: impl Fn(Row<CompoundParticleRow>) -> bool) -> LemmaGate {
    LemmaGate::of_rows(COMPOUND_PARTICLE_REF, CompoundParticleRow::VERB, selected)
}

static MERGE_HEADS: LazyLock<MergeHeads> = LazyLock::new(|| {
    let stem = CompoundParticleRow::STEM;
    let mut stems: Vec<&'static str> = table_eval::handle::rows(COMPOUND_PARTICLE_REF)
        .flat_map(|row| row.surface_keys(stem))
        .copied()
        .collect();
    stems.sort_unstable();
    stems.dedup();
    let by_stem = stems
        .into_iter()
        .map(|key| (key, head_verbs(|row| row.is_free(stem) || row.surface_keys(stem).contains(&key))))
        .collect();
    MergeHeads { by_stem, any_stem: head_verbs(|row| row.is_free(stem)) }
});

fn some_row_may_take(stem: &str, head: &Token) -> bool {
    let found = MERGE_HEADS.by_stem.binary_search_by(|(key, _)| (*key).cmp(stem));
    found.map_or(&MERGE_HEADS.any_stem, |at| &MERGE_HEADS.by_stem[at].1).admits(head)
}

pub fn is_ungoverned_compound_verb(stem: &str, verb: &Token) -> bool {
    if !pattern_trace::enabled() && !UNGOVERNED_VERBS.admits(verb) {
        return false;
    }
    let probe = CompoundParticleRowProbe {
        stem: Some(stem),
        verb: Some(Some(verb)),
        fixed: None,
        fact: None,
    };
    table_eval::matching(COMPOUND_PARTICLE_REF, &probe)
        .any(|row| row.out().has_flag(CparticleFlag::Ungoverned))
}

fn is_nominal_tail(rest: &[Token]) -> bool {
    let Some(first) = rest.first() else { return false };
    let first_ok = match first.surface.as_ref() {
        _ if semantic_class::has_sym(first.surface.sym(), SemClass::CparticleBlockSurface) => false,
        "と" => rest.get(1).is_none_or(|ka| ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")),
        _ => {
            (first.is_da_or_desu_aux())
                || first.is(pos::ADVERBIAL_PARTICLE)
                || first.is(pos::BINDING_PARTICLE)
                || first.is(pos::CASE_PARTICLE)
                || first.is(pos::FINAL_PARTICLE)
        }
    };
    let ends_with_no = rest.last().is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, "の"));
    first_ok
        && !ends_with_no
        && rest.iter().enumerate().all(|(index, token)| {
            token.is(pos::PARTICLE)
                || (token.is(pos::AUX_VERB)
                    && semantic_class::has_exact_lemma(token, SemClass::CparticleNominalAuxLemma))
                || (index > 0 && token.is(pos::VERB) && token.lemma.as_ref() == "有る")
                || (index > 0 && token.is(pos::ADJECTIVE) && token.lemma_untagged() == "無い")
        })
}

fn is_whole_te_wa(tokens: &[Token]) -> bool {
    te_wa_at(tokens, 0).is_some_and(|te_wa| te_wa.len == tokens.len())
}

fn te_focus_text(delimited: &[Token]) -> Option<&'static str> {
    let [focus] = delimited else { return None };
    is_focus_particle(focus).then(|| match focus.surface.as_ref() {
        "すら" | "さえ" => "조차",
        "のみ" => "만",
        "こそ" => "야말로",
        _ => "까지",
    })
}

pub fn compound_stem_start(function: &[Token]) -> usize {
    case_stem_start(function).unwrap_or_else(|| function.len().saturating_sub(1))
}

fn is_te_connective(token: &Token) -> bool {
    token.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て")
}

fn is_only_particle(token: &Token) -> bool {
    token.is(pos::ADVERBIAL_PARTICLE)
        && semantic_class::has_sym(token.lemma.sym(), SemClass::DakeBakariLemma)
}

fn is_focus_particle(token: &Token) -> bool {
    (token.is(pos::ADVERBIAL_PARTICLE) || token.is(pos::BINDING_PARTICLE))
        && semantic_class::has_sym(token.surface.sym(), SemClass::FocusParticleSurface)
}

fn is_limiting_particle(token: &Token) -> bool {
    is_only_particle(token) || is_focus_particle(token)
}

fn is_delimiter_particle(token: &Token) -> bool {
    token.is(pos::ADVERBIAL_PARTICLE) || token.is(pos::BINDING_PARTICLE)
}

fn has_delimiter_slot(head: &Token, head_function: &[Token]) -> bool {
    head_function.first().is_some_and(is_te_connective) || head.form.is_stem_continuative()
}

fn delimited_after_connective<'a>(head: &Token, head_function: &'a [Token]) -> &'a [Token] {
    match head_function {
        [te, rest @ ..] if is_te_connective(te) => rest,
        _ if has_delimiter_slot(head, head_function) => head_function,
        _ => &[],
    }
}

fn relocated_head_function(
    prefix: &[Token],
    second_function: &[Token],
    is_moved: fn(&Token) -> bool,
) -> Option<Vec<Token>> {
    let moved_start = prefix.iter().rposition(|token| !is_moved(token)).map_or(0, |last| last + 1);
    let moved = &prefix[moved_start..];
    if moved.is_empty() {
        return None;
    }
    let (connective, rest) = match second_function.split_first() {
        Some((te, rest)) if is_te_connective(te) => (&second_function[..1], rest),
        _ => (&second_function[..0], second_function),
    };
    Some(connective.iter().chain(moved).chain(rest).cloned().collect())
}

fn after_polite_stem(function: &[Token]) -> Option<&[Token]> {
    let (masu, rest) = function.split_first()?;
    let connects = rest.first().is_some_and(is_te_connective) || te_wa_at(rest, 0).is_some();
    (masu.is_masu() && masu.form.is_stem_continuative() && connects).then_some(rest)
}

pub fn compound_particle_shape(
    particle: CompoundParticle,
    head: &Token,
    head_function: &[Token],
) -> Option<CparticleShape> {
    use CparticleShape::*;
    if !head.is(pos::VERB) {
        return Some(Fixed);
    }
    let delimited = delimited_after_connective(head, head_function);
    match head_function {
        _ if is_whole_te_wa(head_function) => Some(TeHa),
        [te] if te.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て") => Some(Te),
        [te, mo] if te.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て") && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            Some(TeMo)
        }
        [tatte] if tatte.is_lemma(pos::CONJUNCTIVE_PARTICLE, "たって") => Some(Tatte),
        [te, wo]
            if te.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て") && wo.is_surface(pos::CASE_PARTICLE, "を") =>
        {
            Some(TeWo)
        }
        _ if matches!(delimited, [dake] if is_only_particle(dake)) => Some(TeDake),
        _ if matches!(
            delimited,
            [dake, ha] if is_only_particle(dake) && ha.is_lemma(pos::BINDING_PARTICLE, "は")
        ) =>
        {
            Some(TeDakeHa)
        }
        [te, no] if te.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て") && no.is_surface(pos::CASE_PARTICLE, "の") => {
            Some(TeNoAdnominal)
        }
        [te, ja, nai, tail @ ..]
            if te.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て")
                && ja.is_ja_contracted()
                && nai.is_nai_adjective()
                && nai.form.is_plain(JaForm::Continuative)
                && (tail.is_empty()
                    || matches!(tail, [te2] if te2.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て"))) =>
        {
            Some(TeJaNaku)
        }
        [te, de, ha, nai, tail @ ..]
            if te.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て")
                && de.surface.as_ref() == "で"
                && (de.is_da_aux() || de.is(pos::CASE_PARTICLE))
                && ha.is_lemma(pos::BINDING_PARTICLE, "は")
                && nai.is_nai_adjective()
                && nai.form.is_plain(JaForm::Continuative)
                && (tail.is_empty()
                    || matches!(tail, [te2] if te2.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て"))) =>
        {
            Some(TeJaNaku)
        }
        _ if te_focus_text(delimited).is_some() => Some(TeFocus),
        [te, rest @ ..]
            if te.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て") && is_nominal_tail(rest) =>
        {
            Some(TeNominalTail)
        }
        [masu] if masu.is_masu() && masu.form.is_plain(JaForm::Adnominal) => Some(BareAdnominal),
        [masu, closure @ ..] if masu.is_masu() && closes_conditional(masu.form, closure) => Some(ToBa),
        [ri] if particle.has_form(CparticleForm::LiteraryRi)
            && ri.is_lemma(pos::AUX_VERB, "り")
            && ri.form.is_plain(JaForm::Adnominal) =>
        {
            Some(BareAdnominal)
        }
        [] if particle.has_form(CparticleForm::VolitionalAdnominal) && head.form.is_plain(JaForm::Volitional) => {
            Some(VolitionalAdnominal)
        }
        [] if head.form.is_stem_continuative() => Some(Renyo),
        [] if head.form.function.ends_clause() => {
            Some(BareAdnominal)
        }
        [ta] if ta.is_ta_aux()
            && ta.form.function.ends_clause() =>
        {
            Some(TaAdnominal)
        }
        [zu] if zu.is_lemma(pos::AUX_VERB, "ず") && head.form.is(JaForm::Irrealis) => Some(Zu),
        _ if closes_conditional(head.form, head_function) => Some(ToBa),
        [causative, closure @ ..] if closes_causative_conditional(causative, closure) => {
            Some(CausativeCond)
        }
        _ => None,
    }
}

fn closes_conditional(form: CForm, closure: &[Token]) -> bool {
    match closure {
        [to] if to.is_surface(pos::CONJUNCTIVE_PARTICLE, "と") => form.is_plain(JaForm::Terminal),
        [ba] if ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") => form.is_plain(JaForm::Conditional),
        [tara] if tara.is_lemma(pos::AUX_VERB, "たら") && tara.form.is_plain(JaForm::Conditional) => {
            form.is(JaForm::Continuative)
        }
        _ => false,
    }
}

fn closes_causative_conditional(causative: &Token, closure: &[Token]) -> bool {
    causative.is_causative_aux()
        && match closure {
            [] => causative.form.fuses_ba(),
            [ta] if ta.is_lemma(pos::AUX_VERB, "たら") => {
                causative.form.is_stem_continuative() && ta.form.is_plain(JaForm::Conditional)
            }
            _ => closes_conditional(causative.form, closure),
        }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompoundSuffixLead {
    Bare,
    JosaRo,
    JosaEul,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompoundSuffix {
    pub shape: CparticleShape,
    pub lead: CompoundSuffixLead,
    pub text: &'static str,
    pub passive_text: Option<&'static str>,
    pub focus: Option<&'static str>,
}

fn lead_of(lead: CparticleLead) -> CompoundSuffixLead {
    match lead {
        CparticleLead::Bare => CompoundSuffixLead::Bare,
        CparticleLead::JosaRo => CompoundSuffixLead::JosaRo,
        CparticleLead::JosaEul => CompoundSuffixLead::JosaEul,
    }
}

pub fn compound_particle_suffix(
    particle: CompoundParticle,
    shape: CparticleShape,
    te_focus: Option<&'static str>,
) -> Option<CompoundSuffix> {
    let found = particle.ir.suffix(shape)?;
    Some(CompoundSuffix {
        shape,
        lead: lead_of(found.lead),
        text: found.text,
        passive_text: found.passive_text,
        focus: te_focus.filter(|_| found.focus),
    })
}

pub struct CompoundRealization {
    pub shape: CparticleShape,
    pub suffix: CompoundSuffix,
    pub delimiter_kept: bool,
}

pub fn compound_particle_realization(
    particle: CompoundParticle,
    head: &Token,
    first_function: &[Token],
    second_function: &[Token],
) -> Option<CompoundRealization> {
    match after_polite_stem(second_function) {
        Some(connective) => plain_realization(particle, head, first_function, connective)
            .filter(|realized| realized.shape != CparticleShape::TeNominalTail),
        None => plain_realization(particle, head, first_function, second_function),
    }
}

fn plain_realization(
    particle: CompoundParticle,
    head: &Token,
    first_function: &[Token],
    second_function: &[Token],
) -> Option<CompoundRealization> {
    let prefix = &first_function[..compound_stem_start(first_function)];
    let limiting = relocated_head_function(prefix, second_function, is_limiting_particle);
    if let Some(head_function) = &limiting
        && let Some((shape, suffix)) = realize_shape(particle, head, head_function)
        && !matches!(shape, CparticleShape::TeNominalTail | CparticleShape::Fixed)
    {
        return Some(CompoundRealization { shape, suffix, delimiter_kept: false });
    }
    if limiting.is_some() && !has_delimiter_slot(head, second_function) {
        return None;
    }
    let delimiter_kept = prefix.last().is_some_and(is_delimiter_particle);
    if let Some((shape, suffix)) = realize_shape(particle, head, second_function) {
        return Some(CompoundRealization { shape, suffix, delimiter_kept });
    }
    let moved = relocated_head_function(prefix, second_function, is_delimiter_particle)?;
    let (shape, suffix) = realize_shape(particle, head, &moved)?;
    (shape == CparticleShape::TeNominalTail)
        .then_some(CompoundRealization { shape, suffix, delimiter_kept })
}

fn realize_shape(
    particle: CompoundParticle,
    head: &Token,
    head_function: &[Token],
) -> Option<(CparticleShape, CompoundSuffix)> {
    let Some(shape) = compound_particle_shape(particle, head, head_function) else {
        RealizationFailure::ShapeUnavailable.record(Phase::Realize, "compound_particle_realization", |record| {
            record.text("row", particle.row.id()).number("head_function", head_function.len());
        });
        return None;
    };
    let delimited = delimited_after_connective(head, head_function);
    let te_focus = te_focus_text(delimited).filter(|_| shape == CparticleShape::TeFocus);
    let Some(suffix) = compound_particle_suffix(particle, shape, te_focus) else {
        RealizationFailure::RealizationFailed.record(Phase::Realize, "compound_particle_realization", |record| {
            record.text("row", particle.row.id()).text("shape", enum_name(shape));
        });
        return None;
    };
    Some((shape, suffix))
}

fn reject_merge(reason: RealizationFailure, first: &Bunsetsu, detail: &str) {
    reason.record(Phase::Merge, "compound_particle_merge_match", |record| {
        record.interval("g", first.span.start, first.span.end).text("detail", detail);
    });
}

fn case_stem_start(function: &[Token]) -> Option<usize> {
    let binding_run = function.iter().rev().take_while(|token| token.is(pos::BINDING_PARTICLE)).count();
    let start = function.len().checked_sub(binding_run + 1)?;
    let case = &function[start];
    let is_stem_case = case.is(pos::CASE_PARTICLE)
        && semantic_class::has_sym(case.surface.sym(), SemClass::CparticleCaseStemSurface);
    is_stem_case.then_some(start)
}

fn adjective_modifies_or_continues(tokens: &[Token], adjective_at: usize, stem_at: usize) -> bool {
    let adjective = &tokens[adjective_at];
    let following = tokens.get(adjective_at + 1);
    if adjective.form.is_plain(JaForm::Continuative) || adjective.form.is(JaForm::Irrealis) {
        return true;
    }
    let Some(head) = following.filter(|head| {
        head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::ADJECTIVAL_NOUN)
    }) else {
        return false;
    };
    let predicate_of_negated_copula = head.is_formal_noun()
        && tokens
            .get(adjective_at + 2)
            .is_some_and(|copula| {
                semantic_class::has_sym(copula.surface.sym(), SemClass::JaDewaSurface)
            });
    !predicate_of_negated_copula && !has_object_before_phrase(tokens, stem_at)
}

fn has_object_before_phrase(tokens: &[Token], stem_at: usize) -> bool {
    tokens[..stem_at]
        .iter()
        .rev()
        .take_while(|token| {
            !token.is_sentence_end_mark()
                && !(token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB))
        })
        .any(|token| token.is_surface(pos::CASE_PARTICLE, "を"))
}

pub fn is_compound_particle_te_before_adjective(
    tokens: &[Token],
    content_start: usize,
    content_end: usize,
    function_end: usize,
) -> bool {
    let is_lone_verb_with_te = content_start > 0
        && content_end == content_start + 1
        && function_end == content_end + 1
        && tokens[function_end - 1].is_te_de();
    if !is_lone_verb_with_te
        || !tokens[function_end].is(pos::ADJECTIVE_NON_INDEPENDENT)
        || tokens[function_end].is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "欲しい")
    {
        return false;
    }
    let Some(stem_at) = case_stem_start(&tokens[..content_start]) else {
        return false;
    };
    let stem_key = joined_surface(&tokens[stem_at..content_start]);
    let verb = &tokens[content_start];
    adjective_modifies_or_continues(tokens, function_end, stem_at)
        && compound_particle_lemma(&stem_key, verb, &tokens[content_end..function_end]).is_some()
}

pub fn te_mo_permission_head_at(tokens: &[Token], head_at: usize) -> bool {
    let Some(te_at) = head_at.checked_sub(2) else {
        return false;
    };
    let Some([te, mo, head]) = tokens.get(te_at..=head_at) else {
        return false;
    };
    te.is_te_de()
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
        && head.has_te_mo_permission_lemma()
        && !is_compound_particle_te_mo(tokens, te_at, head_at)
        && !opens_no_good_comes_frame(tokens, head_at)
}

fn modifies_entity_noun(tokens: &[Token], head_at: usize) -> bool {
    tokens[head_at].form.is_plain(JaForm::Adnominal)
        && tokens.get(head_at + 1).is_some_and(is_entity_noun_start)
}

fn is_entity_noun_start(token: &Token) -> bool {
    (token.is(pos::NOUN) || token.is(pos::PREFIX))
        && !token.is_formal_noun()
        && !predicate_chain::is_time_head_noun(token)
        && !predicate_chain::is_prospective_head_noun_in_any_sense(token)
}

fn opens_no_good_comes_frame(tokens: &[Token], head_at: usize) -> bool {
    let Some([noun, after @ ..]) = tokens.get(head_at + 1..) else {
        return false;
    };
    noun.is_koto_noun() && negated_existence_follows(after)
}

fn negated_existence_follows(tokens: &[Token]) -> bool {
    let Some(at) = tokens.iter().position(|token| !is_existence_subject_filler(token)) else {
        return false;
    };
    let predicate = &tokens[at];
    predicate.is_nai_negation()
        || predicate.is_exist_verb()
            && tokens[at + 1..]
                .iter()
                .take_while(|token| token.is(pos::AUX_VERB))
                .any(is_negation_lemma)
}

fn is_existence_subject_filler(token: &Token) -> bool {
    token.is(pos::BINDING_PARTICLE)
        || token.is(pos::ADVERBIAL_PARTICLE)
        || token.is(pos::PRONOUN)
        || token.is(pos::ADVERB)
        || token.is(pos::NOUN_NUMERAL)
        || token.is(pos::COUNTER)
        || token.is_surface(pos::CASE_PARTICLE, "が")
}

fn is_compound_particle_te_mo(tokens: &[Token], te_at: usize, head_at: usize) -> bool {
    let Some(verb_at) = te_at.checked_sub(1) else {
        return false;
    };
    let verb = &tokens[verb_at];
    if verb.lemma_base() == SAHEN_LIGHT_VERB && !modifies_entity_noun(tokens, head_at) {
        return false;
    }
    let Some(stem_at) = case_stem_start(&tokens[..verb_at]) else {
        return false;
    };
    let stem_key = joined_surface(&tokens[stem_at..verb_at]);
    compound_particle_lemma(&stem_key, verb, &tokens[te_at..te_at + 2]).is_some()
}

fn is_kana_toiu(token: &Token) -> bool {
    token.is(pos::VERB)
        && token.lemma.as_ref() == "言う"
        && token.surface.starts_with(['い', 'ゆ'])
}

fn is_eval_after(tokens: &[Token], at: usize) -> bool {
    match tokens.get(at..) {
        Some([mo, complement, ..]) if mo.is_surface(pos::PARTICLE, "も") => {
            complement.has_permission_lemma()
        }
        Some([complement, ..]) => complement.has_permission_lemma(),
        _ => false,
    }
}

fn is_first_or_finally_after(tokens: &[Token], at: usize) -> bool {
    tokens
        .get(at..)
        .and_then(|rest| rest.iter().find(|token| !token.is(pos::COMMA)))
        .is_some_and(|next| {
            semantic_class::has_sym(next.surface.sym(), SemClass::CparticlePointFinallySurface)
        })
}

fn ends_in_numeral_counter(content: &[Token]) -> bool {
    matches!(content, [.., number, counter]
        if number.is(pos::NOUN_NUMERAL)
            && (counter.is(pos::NOUN_COMMON_COUNTER_CAPABLE) || counter.is(pos::SUFFIX)))
}

fn is_counted_antecedent(segments: &[Bunsetsu], tokens: &[Token], at: usize) -> bool {
    ends_in_numeral_counter(span_tokens(tokens, &segments[at].content))
}

fn is_range_endpoint(segments: &[Bunsetsu], tokens: &[Token], at: usize) -> bool {
    let content = span_tokens(tokens, &segments[at].content);
    let is_time_noun = match content {
        [.., last] if last.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) => true,
        [.., number, counter] => {
            number.is(pos::NOUN_NUMERAL) && counter.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
        }
        _ => false,
    };
    is_time_noun || has_kara_start_before(segments, tokens, at)
}

fn has_kara_start_before(segments: &[Bunsetsu], tokens: &[Token], at: usize) -> bool {
    segments[..at]
        .iter()
        .rev()
        .take_while(|segment| segment.kind == BunsetsuKind::Nominal)
        .any(|segment| {
            span_tokens(tokens, &segment.function)
                .last()
                .is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, "から"))
        })
}

fn has_interrogative_word(tokens: &[Token], segment: &Bunsetsu) -> bool {
    span_tokens(tokens, &segment.content).iter().any(is_interrogative_word)
}

fn is_lone_counter(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let content = span_tokens(tokens, &segment.content);
    matches!(content, [only] if only.is(pos::NOUN_COMMON_COUNTER_CAPABLE))
}

fn is_host_modifier(tokens: &[Token], segment: &Bunsetsu) -> bool {
    if has_interrogative_word(tokens, segment) {
        return false;
    }
    let content = span_tokens(tokens, &segment.content);
    match span_tokens(tokens, &segment.function) {
        [] => matches!(content, [only] if only.is(pos::ADNOMINAL)),
        [genitive] => genitive.is_surface(pos::CASE_PARTICLE, "の"),
        _ => false,
    }
}

fn host_phrase_start(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> usize {
    let modifiers = segments[..at]
        .iter()
        .rev()
        .take_while(|segment| is_host_modifier(tokens, segment))
        .count();
    segments[at - modifiers].span.start
}

const COLLOCATION_PARTICLE: &str = "に";

fn is_dictionary_collocation(dictionary: &Dictionary, content: &[Token], verb: &Token) -> bool {
    let verb_keys = CollocationVerbKeys::new(verb);
    let verbs = verb_keys.lookup();
    CollocationNounKeys::new(content).heads().any(|head| {
        dictionary
            .collocation(&head.nouns(), COLLOCATION_PARTICLE, &verbs, CollocCondSet::NONE)
            .is_some()
    })
}

fn is_collocation_host(
    dictionary: &Dictionary,
    tokens: &[Token],
    host: &Bunsetsu,
    verb: &Token,
) -> bool {
    ki_idiom_of_nominal(tokens, host).is_some()
        || is_dictionary_collocation(dictionary, span_tokens(tokens, &host.content), verb)
}

fn starts_with_run(tokens: &[Token], run: &str) -> bool {
    let mut rest = run;
    for token in tokens {
        let Some(after) = rest.strip_prefix(token.surface.as_ref()) else {
            return false;
        };
        rest = after;
        if rest.is_empty() {
            return true;
        }
    }
    false
}

fn has_paired_form(tokens: &[Token], form: std::ops::Range<usize>) -> bool {
    let sentence_start =
        tokens[..form.start].iter().rposition(is_sentence_stop).map_or(0, |stop| stop + 1);
    let sentence_end = tokens[form.end..]
        .iter()
        .position(is_sentence_stop)
        .map_or(tokens.len(), |stop| form.end + stop);
    let run = joined_surface(&tokens[form.clone()]);
    (sentence_start..sentence_end)
        .filter(|&start| start != form.start)
        .any(|start| starts_with_run(&tokens[start..sentence_end], &run))
}

fn has_word_after(tokens: &[Token], at: usize) -> bool {
    tokens
        .get(at..)
        .and_then(|rest| rest.iter().find(|token| !token.is(pos::COMMA)))
        .is_some_and(|next| {
            !is_punctuation(next) && !next.is(pos::PARTICLE) && !next.is(pos::INTERJECTION)
        })
}

fn is_tari_to_suru(particle: CompoundParticle, first_content: &[Token]) -> bool {
    particle.is(CparticleKind::Suru)
        && first_content.last().is_some_and(|head| head.is(pos::ADJECTIVAL_NOUN_TARI))
}

fn modifies_following_nominal(tokens: &[Token], segments: &[Bunsetsu], from: usize) -> bool {
    let modifiers = segments
        .get(from..)
        .unwrap_or_default()
        .iter()
        .take_while(|segment| is_adnominal_predicate_segment(tokens, segment))
        .count();
    segments.get(from + modifiers).is_some_and(|segment| {
        segment.kind == BunsetsuKind::Nominal || is_noun_phrase_entry(tokens, segment)
    })
}

fn is_adnominal_predicate_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Predicate
        && span_tokens(tokens, &segment.content).last().is_some_and(|head| {
            (head.is(pos::ADJECTIVE) || head.is(pos::VERB)) && head.form.function.ends_clause()
        })
}

pub fn bracketed_host(tokens: &[Token], particle_at: usize) -> Option<&Token> {
    let closes = |token: &&Token| {
        !token.surface.is_empty() && is_closing_bracket_punct(&token.surface)
    };
    let mut before = tokens[..particle_at].iter().rev();
    before.next().filter(closes)?;
    before.find(|token| !closes(token))
}

pub fn compound_particle_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    context: MergeContext,
) -> Option<FoundMerge> {
    let first = &segments[at];
    let first_function = span_tokens(tokens, &first.function);
    let stem = first_function.last();
    let first_content = span_tokens(tokens, &first.content);
    let is_da_ni_stem = stem.is_some_and(|stem| {
        stem.is_da_aux() && stem.form == CForm::CONTINUATIVE_NI && stem.surface.as_ref() == "に"
    }) && first_content
        .last()
        .is_some_and(|token| token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE));
    let stem_tokens = match case_stem_start(first_function) {
        Some(start) => &first_function[start..],
        None if first_function.is_empty() => first_function,
        None if is_da_ni_stem => std::slice::from_ref(stem?),
        None => {
            reject_merge(RealizationFailure::StemUnavailable, first, "case_stem");
            return None;
        }
    };
    let stem_key = joined_surface(stem_tokens);
    let is_sore_to_idiom = stem_key == "と"
        && first_content
            .last()
            .is_some_and(|token| token.is_lemma(pos::PRONOUN, "其れ"));
    if is_sore_to_idiom {
        reject_merge(RealizationFailure::GuardFailed, first, "sore_to_idiom");
        return None;
    }

    let Some(second) = segments.get(at + 1) else {
        reject_merge(RealizationFailure::Boundary, first, "no_following_segment");
        return None;
    };
    let second_tokens = span_tokens(tokens, &second.span);
    let second_function = span_tokens(tokens, &second.function);
    let Some(head) = span_tokens(tokens, &second.content).first() else {
        reject_merge(RealizationFailure::Boundary, first, "empty_second_content");
        return None;
    };
    let is_lone_predicate = second.kind == BunsetsuKind::Predicate
        && only_token(tokens, &second.content).is_some();
    if head.is(pos::VERB) && !is_lone_predicate {
        reject_merge(RealizationFailure::GuardFailed, first, "verb_head_not_lone");
        return None;
    }
    if !pattern_trace::enabled() && !some_row_may_take(&stem_key, head) {
        return None;
    }
    let stem_at = first.function.start + first_function.len() - stem_tokens.len();
    let fact = |cond: CparticleCond| match cond {
        CparticleCond::RangeEndpoint => is_range_endpoint(segments, tokens, at),
        CparticleCond::StemOnly => stem_tokens.len() == first_function.len(),
        CparticleCond::ObjectBefore => has_object_before_phrase(tokens, stem_at),
        CparticleCond::EvalAfter => is_eval_after(tokens, second.span.end),
        CparticleCond::Counted => is_counted_antecedent(segments, tokens, at),
        CparticleCond::DistributiveQuantity => {
            distributive::distributive_quantity(tokens, segments, at, context.origins)
        }
        CparticleCond::TsukiPostposition => {
            distributive::tsuki_postposition(tokens, first, second, context.origins)
        }
        CparticleCond::OngoingActivityHost => {
            causal::ongoing_activity_host(tokens, first, context.origins)
        }
        CparticleCond::NegativeExpectationAfter => {
            let after = second.span.end;
            expectation::negative_expectation_after(tokens, segments, after, context.origins)
        }
        CparticleCond::FirstOrFinallyAfter => is_first_or_finally_after(tokens, second.span.end),
        CparticleCond::ClauseStart => {
            at_clause_start(tokens, host_phrase_start(tokens, segments, at))
        }
        CparticleCond::InterrogativeHost => has_interrogative_word(tokens, first),
        CparticleCond::LoneCounter => is_lone_counter(tokens, first),
        CparticleCond::PairedForm => has_paired_form(tokens, stem_at..second.span.end),
        CparticleCond::Collocation => {
            is_collocation_host(context.collocations, tokens, first, head)
        }
    };
    pattern_trace::record(|record| {
        record
            .phase(Phase::Merge)
            .event("compound_stem")
            .interval("g", stem_at, first.span.end)
            .text("stem", &stem_key)
            .number("stem_only", usize::from(stem_tokens.len() == first_function.len()));
    });
    let head_at = first_content.last().map(|noun| HeadAt::new(tokens, noun, first.content.end));
    let particle = lookup_compound_particle(
        &stem_key,
        head,
        second_tokens,
        head_at.as_ref(),
        &fact,
        first_function,
        second_function,
    )?;
    if is_tari_to_suru(particle, first_content) {
        reject_merge(RealizationFailure::GuardFailed, first, "tari_to_suru");
        return None;
    }
    let takes_da_ni = particle.is(CparticleKind::Tsuku)
        || semantic_class::has_untagged(&head.lemma, SemClass::RelationVerbLemma);
    if is_da_ni_stem && !takes_da_ni {
        reject_merge(RealizationFailure::GuardFailed, first, "da_ni_stem");
        return None;
    }
    let CompoundRealization { shape, .. } =
        compound_particle_realization(particle, head, first_function, second_function)?;
    if matches!(shape, CparticleShape::TeNominalTail)
        && second_function.last().is_some_and(|to| to.is_surface(pos::CASE_PARTICLE, "と"))
        && !tokens.get(second.span.end).is_some_and(is_kana_toiu)
    {
        reject_merge(RealizationFailure::GuardFailed, first, "quote_to_without_toiu");
        return None;
    }
    if particle.is(CparticleKind::Nishite)
        && matches!(shape, CparticleShape::TeHa)
        && te_wa_at(second_function, 0).is_some_and(|te_wa| te_wa.contracted)
        && !has_word_after(tokens, second.span.end)
    {
        reject_merge(RealizationFailure::GuardFailed, first, "nishite_contracted_te_wa");
        return None;
    }

    if matches!(
        shape,
        CparticleShape::BareAdnominal
            | CparticleShape::TaAdnominal
            | CparticleShape::VolitionalAdnominal
    ) {
        let truncated_okeru = particle.has_form(CparticleForm::LiteraryRi)
            && second_function.first().is_some_and(|ri| ri.is_lemma(pos::AUX_VERB, "り"));
        if !modifies_following_nominal(tokens, segments, at + 2)
            && !modifies_past_comma(tokens, second)
            && !truncated_okeru
        {
            reject_merge(RealizationFailure::GuardFailed, first, "adnominal_without_nominal");
            return None;
        }
    }

    pattern_trace::record(|record| {
        record
            .phase(Phase::Merge)
            .event("compound_particle")
            .result(Outcome::Confirmed)
            .text("row", particle.row.id())
            .text("shape", enum_name(shape))
            .interval("g", first.span.start, second.span.end);
    });

    let op = ConstructionOp::CompoundParticle { particle, second_rule: second.rule_id };
    Some(FoundMerge::own(2, second.content.clone(), op))
}
