use std::sync::LazyLock;

use crate::conjugate::{NegKind, PredKind, Stem};
use crate::hangul;
use crate::layer::Layer;

use super::generate_table::{
    Lead, copula_basic, copula_negative_core, copula_negative_declarative, copula_negative_general,
    copula_negative_wrap, copula_not_that, copula_quote, copula_special, final_text, focus_after, head_copula,
    lead_body, lead_final, lead_relation, negated_copula_stem, noun_clause_tail, not_that_body,
};
use super::inflection::{
    CopulaOrphan, Inflection, Polarity, Register, Tense, at_tense, copula_body, ends_with_gyeot,
    is_negated_iss_aux, realize_adverbial,
};
use super::ir::{
    AdnTense, FinalMood as FM, FixedMode, Frame as F, ModalKind as M, NomKind, Particle as P, Rel as R,
    Typed,
};
use super::stage_counts;

const LEAD_ENTRY_ROW: &str = "lead_entry/generate.lead_entry.final_then_body";
const COPULA_REALIZE_NEGATIVE_ROW: &str = "copula_realize/generate.copula_realize.negative";
const COPULA_REALIZE_POSITIVE_ROW: &str = "copula_realize/generate.copula_realize.positive";
const COPULA_POSITIVE_ROW: &str = "copula_positive/generate.copula_positive.special_or_stem";
const COPULA_ASSEMBLY_ROW: &str = "copula_assembly/generate.copula_assembly.stem";
const COPULA_NEGATIVE_ROW: &str = "copula_negative/generate.copula_negative.wrapped";

static ENTRY_STEM: LazyLock<Stem> = LazyLock::new(negated_copula_stem);

#[derive(Clone, Copy)]
pub struct Gen<'a> {
    pub stem: &'a Stem,
    pub tense: Tense,
    pub typed: &'a Typed,
    pub register: Register,
    pub negated_perfect: bool,
}

impl Gen<'_> {
    pub fn past(&self) -> bool {
        self.tense == Tense::Past
    }

    pub fn folded(&self) -> Stem {
        at_tense(self.stem, self.tense)
    }
}

fn trail_yo(base: String, register: Register) -> String {
    match register {
        Register::Haeyo | Register::Hapsyo => format!("{base}요"),
        Register::Plain | Register::Casual => base,
    }
}

pub fn realize_frame_ending(negated: &Stem, inflection: &Inflection, register: Register) -> Option<String> {
    let ending = &inflection.ending;
    if let [F::Adverbial(particle)] = ending.frames {
        return adverbial_text(negated, inflection, *particle);
    }
    let tense = inflection.tense;
    let negated_perfect = inflection.negated_perfect();
    let text = assemble(&Gen { stem: negated, tense, typed: &ending.typed, register, negated_perfect }, ending.frames)?;
    Some(if ending.trail { trail_yo(text, register) } else { text })
}

fn assemble(g: &Gen<'_>, frames: &[F]) -> Option<String> {
    let (mut text, rest) = lead(g, frames)?;
    append_tail(&mut text, rest)?;
    Some(text)
}

fn count_row(key: &'static str, selected: bool) {
    stage_counts::record(stage_counts::GENERATE_ROW, || key.to_string(), selected);
}

fn counted<'f>(key: &'static str, lead: Option<Lead<'f>>) -> Option<Lead<'f>> {
    stage_counts::record(stage_counts::GENERATE_COMMIT, || key.to_string(), lead.is_some());
    if let Some((_, left)) = &lead {
        stage_counts::record(stage_counts::GENERATE_LEFT, || format!("{key}/{}", left.len()), true);
    }
    lead
}

pub fn lead<'f>(g: &Gen<'_>, frames: &'f [F]) -> Option<Lead<'f>> {
    count_row(LEAD_ENTRY_ROW, true);
    counted(LEAD_ENTRY_ROW, lead_final(g, frames).or_else(|| lead_body(g, frames)))
}

pub fn lead_at_tense<'f>(g: &Gen<'_>, prefix: String, tense: Tense, frames: &'f [F]) -> Option<Lead<'f>> {
    let (text, left) = lead(&Gen { tense, ..*g }, frames)?;
    Some((format!("{prefix}{text}"), left))
}

pub fn not_that<'f>(g: &Gen<'_>, prefix: String, rest: &[F]) -> Option<Lead<'f>> {
    let (body, _) = not_that_body(g, rest)?;
    Some(consumed(format!("{prefix}{body}")))
}

pub fn sequence_then<'f>(g: &Gen<'_>, suffix: String) -> Option<Lead<'f>> {
    let (text, _) = lead_relation(g, R::Sequence, &[])?;
    Some(consumed(format!("{text}{suffix}")))
}

pub fn tailed<'f>(mut text: String, tail: &[F]) -> Option<Lead<'f>> {
    append_tail(&mut text, tail)?;
    Some(consumed(text))
}

pub fn negated_copula_assembly<'f>(
    g: &Gen<'_>,
    tense: Tense,
    register: Register,
    frames: &[F],
) -> Option<Lead<'f>> {
    let text = assemble(&Gen { stem: &ENTRY_STEM, tense, register, ..*g }, frames)?;
    Some(consumed(text))
}

pub fn copula_gen(typed: &Typed, tense: Tense, register: Register) -> Gen<'_> {
    Gen { stem: &ENTRY_STEM, tense, typed, register, negated_perfect: false }
}

pub fn copula_past_stem(noun: &str) -> Stem {
    Stem::regular(copula_body(noun, hangul::has_coda(noun), true), PredKind::Copula)
        .with_layer(&copula_nonpast_stem(noun), Layer::past(PredKind::Copula))
}

fn copula_nonpast_stem(noun: &str) -> Stem {
    Stem::regular(format!("{noun}이"), PredKind::Copula)
}

fn consumed<'f>(text: String) -> Lead<'f> {
    (text, &[])
}

pub fn copula_realize(
    noun: &str,
    inflection: &Inflection,
    register: Register,
    orphan: CopulaOrphan,
) -> Option<String> {
    let ending = &inflection.ending;
    let g = copula_gen(&ending.typed, inflection.tense, register);
    let negative = inflection.polarity == Polarity::Negative;
    let plain = ending.bare().typed == Typed::NONE;
    let rest = ending.frames;
    count_row(COPULA_REALIZE_NEGATIVE_ROW, negative);
    if !negative {
        count_row(COPULA_REALIZE_POSITIVE_ROW, true);
    }
    let bare = g.typed.bare();
    let lead = copula_basic(&g, noun, negative, orphan, rest)
        .or_else(|| copula_quote(&Gen { typed: &Typed::NONE, ..g }, noun, negative, orphan, rest))
        .or_else(|| {
            if negative && matches!(rest, [F::Adnominal(_), ..]) {
                return None;
            }
            let not_that = Gen { register: Register::Plain, typed: &bare, ..g };
            copula_not_that(&not_that, noun, rest)
        })
        .or_else(|| {
            if negative {
                copula_negative(&g, noun, orphan, plain, rest)
            } else {
                copula_positive(&g, noun, plain, rest)
            }
        });
    let row = if negative { COPULA_REALIZE_NEGATIVE_ROW } else { COPULA_REALIZE_POSITIVE_ROW };
    counted(row, lead).map(|(text, _)| text)
}

fn copula_positive<'f>(g: &Gen<'_>, noun: &str, plain: bool, rest: &'f [F]) -> Option<Lead<'f>> {
    count_row(COPULA_POSITIVE_ROW, true);
    let special = copula_special(&Gen { register: Register::Plain, ..*g }, noun, plain, rest);
    counted(COPULA_POSITIVE_ROW, special.or_else(|| copula_assembly(g, noun, rest)))
}

fn copula_assembly<'f>(g: &Gen<'_>, noun: &str, rest: &[F]) -> Option<Lead<'f>> {
    count_row(COPULA_ASSEMBLY_ROW, true);
    let stem = if g.past() { copula_past_stem(noun) } else { copula_nonpast_stem(noun) };
    let text = assemble(&Gen { stem: &stem, tense: Tense::NonPast, ..*g }, rest);
    counted(COPULA_ASSEMBLY_ROW, text.map(consumed))
}

fn copula_negative<'f>(
    g: &Gen<'_>,
    noun: &str,
    orphan: CopulaOrphan,
    plain: bool,
    rest: &[F],
) -> Option<Lead<'f>> {
    count_row(COPULA_NEGATIVE_ROW, true);
    let particled = g.typed.negation_adds_no_particle();
    let text = copula_negative_core(g, plain, rest)
        .and_then(|(body, _)| copula_negative_wrap(g, noun, &body, orphan, particled));
    counted(COPULA_NEGATIVE_ROW, text.map(consumed))
}

pub fn hosted_copula_negative<'f>(g: &Gen<'_>, noun: &str, tense: Tense, rest: &[F]) -> Option<Lead<'f>> {
    let typed = g.typed.bare();
    copula_negative(&Gen { tense, typed: &typed, ..*g }, noun, CopulaOrphan::Hosted, true, rest)
}

pub fn hosted_copula_positive<'f>(g: &Gen<'_>, noun: &str, tense: Tense, rest: &'f [F]) -> Option<Lead<'f>> {
    let typed = g.typed.bare();
    copula_positive(&Gen { tense, typed: &typed, ..*g }, noun, true, rest)
}

pub fn head_tail<'f>(g: &Gen<'_>, modifier: String, head: &str, tail: &'f [F]) -> Option<(String, &'f [F])> {
    let mut noun = format!("{modifier} {head}");
    let mut rest = tail;
    loop {
        match rest {
            [F::Focus(particle), more @ ..] => {
                let josa = focus_after(&noun, *particle)?;
                noun.push_str(&josa);
                rest = more;
            }
            [F::Fixed { text: "좋다", .. }, more @ ..] => {
                let good = Stem::regular("좋", PredKind::Descriptive);
                let conjugated = match more {
                    [F::Relation(R::And)] => good.attach("고"),
                    [F::Final(FM::Declarative)] => {
                        final_text(&good, &F::Final(FM::Declarative), false, g.register, Tense::NonPast)?
                    }
                    _ => return None,
                };
                return Some((format!("{noun} {conjugated}"), &[]));
            }
            [F::Fixed { text, mode: FixedMode::Attach }, more @ ..] => {
                noun.push_str(text);
                rest = more;
            }
            [F::Fixed { text, mode: FixedMode::Word }, more @ ..] => {
                noun.push(' ');
                noun.push_str(text);
                rest = more;
            }
            _ => break,
        }
    }
    Some(match rest {
        [F::Copula, after @ ..] => (head_copula(g, &noun, head, after)?, &[]),
        [F::Adverbial(None)] if head == "듯" => (format!("{noun}이"), &[]),
        [F::Adnominal(AdnTense::Tensed)] if head == "듯" => (format!("{noun}한"), &[]),
        _ => (noun, rest),
    })
}

pub fn noun_clause_or_head_tail<'f>(g: &Gen<'_>, modifier: String, head: &str, tail: &'f [F]) -> Option<Lead<'f>> {
    match noun_clause_tail(head, tail) {
        Some(clause) => Some(consumed(format!("{modifier} {clause}"))),
        None => head_tail(g, modifier, head, tail),
    }
}

pub fn negative_noun_clause<'f>(g: &Gen<'_>, head: &str, tail: &[F], rest: &'f [F]) -> Option<Lead<'f>> {
    noun_clause_tail(head, tail)
        .and_then(|_| copula_negative_declarative(g))
        .map(consumed)
        .or_else(|| copula_negative_general(g, rest))
}

pub fn is_noun_clause_shape(frames: &[F]) -> bool {
    matches!(frames, [F::Adnominal(AdnTense::Tensed), F::Head(head @ ("것" | "거")), tail @ ..]
        if noun_clause_tail(head, tail).is_some())
}

pub fn embedded_question_text(stem: &Stem, tense: Tense, prospective: bool) -> String {
    if tense == Tense::Past && prospective {
        stem.past().attach_eu("ㄹ지")
    } else if tense == Tense::Past {
        stem.past().attach("는지")
    } else if prospective {
        stem.attach_eu("ㄹ지")
    } else if is_negated_iss_aux(stem)
        || stem.korean_kind() == PredKind::Descriptive && !ends_with_gyeot(stem)
    {
        stem.attach_eu("ㄴ지")
    } else {
        stem.attach("는지")
    }
}

pub fn is_quote_shape(frames: &[F]) -> bool {
    match frames {
        [F::Quote(_), F::Relation(R::Sequence)] => false,
        [F::Quote(_), ..]
        | [F::Copula, F::Quote(_), ..]
        | [F::Negate, F::Quote(_)]
        | [F::Modal(M::Surprise), F::Quote(_)]
        | [F::Modal(M::Guess), F::Quote(_), F::Adnominal(_)]
        | [F::Modal(M::Guess), F::Relation(R::Background), F::Quote(_)]
        | [F::Nominal(NomKind::Gi), F::Focus(P::Only), F::Modal(M::Guess), F::Quote(_)]
        | [F::Relation(R::Sequence | R::After), F::Copula, F::Quote(_), ..]
        | [F::Adnominal(_), F::Head("것"), F::Copula, F::Modal(M::Guess), F::Quote(_), F::Adnominal(_)] => true,
        _ => false,
    }
}

fn append_tail(text: &mut String, rest: &[F]) -> Option<()> {
    let mut frames = rest.iter();
    while let Some(frame) = frames.next() {
        match frame {
            F::Focus(particle) => {
                let attached = focus_after(text, *particle)?;
                text.push_str(&attached);
            }
            F::Fixed { text: fixed, mode: FixedMode::Attach } => text.push_str(fixed),
            F::Fixed { text: fixed, mode: FixedMode::Word } => {
                text.push(' ');
                text.push_str(fixed);
            }
            F::Polite if frames.next() == Some(&F::Final(FM::Trail)) => text.push('요'),
            _ => return None,
        }
    }
    Some(())
}

pub fn realize_copula_ir(
    noun: &str,
    inflection: &Inflection,
    register: Register,
    orphan: CopulaOrphan,
) -> Option<String> {
    let text = copula_realize(noun, inflection, register, orphan)?;
    Some(if inflection.ending.trail { trail_yo(text, register) } else { text })
}

pub fn word_tail(frames: &[F]) -> Option<String> {
    let mut out = String::new();
    for frame in frames {
        let F::Fixed { text, mode: FixedMode::Word } = frame else { return None };
        out.push(' ');
        out.push_str(text);
    }
    Some(out)
}

fn adverbial_text(negated: &Stem, inflection: &Inflection, particle: Option<P>) -> Option<String> {
    let negative = inflection.polarity == Polarity::Negative;
    let folded = || at_tense(negated, inflection.tense);
    Some(match particle {
        None => {
            if inflection.ending.typed.hayaku && !negative && negated.text == "빠르" {
                "빨리".to_owned()
            } else if negative && matches!(negated.outer_negate_kind(), Some(NegKind::KotoExistence | NegKind::AdjEopt)) {
                format!("{}게", negated.text)
            } else {
                realize_adverbial(&folded())
            }
        }
        Some(focus) => {
            let base = realize_adverbial(&folded());
            let particle = focus_after(&base, focus)?;
            format!("{base}{particle}")
        }
    })
}
