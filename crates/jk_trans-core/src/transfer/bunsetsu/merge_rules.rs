use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::transfer::context::is_comma_span;
use jk_trans_rules_ir::generate_schema::MergeSlot;
use super::*;

#[derive(Clone, Copy)]
pub enum MergedContent {
    Head,
    HeadThroughSecond,
    WholeSpan,
    ThroughNo,
    FunctionOnly,
}

#[derive(Clone, Copy)]
pub enum HostReading {
    Merged,
    Nominal,
}

pub struct MergeRule {
    from: BunsetsuKind,
    requires_content: bool,
    kind: BunsetsuKind,
    host: HostReading,
    rule_id: SegRule,
    content: MergedContent,
    detect: Detect,
}

type ConstructionDetect = fn(&[Token], &[Bunsetsu], usize, Origins) -> Option<FoundMerge>;

type LexiconDetect = fn(&[Token], &[Bunsetsu], usize, MergeContext) -> Option<FoundMerge>;

#[derive(Clone, Copy)]
pub struct MergeContext<'a> {
    pub origins: Origins<'a>,
    pub collocations: &'a Dictionary,
    pub words: &'a LineWords,
}

#[derive(Clone, Copy)]
enum Detect {
    Len(fn(&[Token], &[Bunsetsu], usize) -> Option<usize>),
    Construction(ConstructionDetect),
    Table(MergeSlot),
    Lexicon(LexiconDetect),
}

impl Detect {
    fn merge_at(
        self,
        tokens: &[Token],
        segments: &[Bunsetsu],
        at: usize,
        context: MergeContext,
    ) -> Option<FoundMerge> {
        let origins = context.origins;
        match self {
            Detect::Len(len) => len(tokens, segments, at).map(FoundMerge::plain),
            Detect::Construction(detect) => detect(tokens, segments, at, origins),
            Detect::Table(slot) => table_slot(tokens, segments, at, slot, context.words),
            Detect::Lexicon(detect) => detect(tokens, segments, at, context),
        }
    }
}

const fn row(
    from: BunsetsuKind,
    kind: BunsetsuKind,
    host: HostReading,
    rule_id: SegRule,
    content: MergedContent,
    detect: Detect,
) -> MergeRule {
    MergeRule { from, requires_content: false, kind, host, rule_id, content, detect }
}

impl MergeRule {
    const fn requiring_content(self) -> Self {
        Self { requires_content: true, ..self }
    }
}

const fn predicate_construction_row(detect: Detect) -> MergeRule {
    row(
        BunsetsuKind::Predicate,
        BunsetsuKind::Predicate,
        HostReading::Merged,
        SegRule::Construction,
        MergedContent::Head,
        detect,
    )
}

pub const MERGE_RULES: &[MergeRule] = &[
    predicate_construction_row(Detect::Lexicon(construction_merge_match)),
    predicate_construction_row(Detect::Len(ability_tame_merge_len)),
    predicate_construction_row(Detect::Len(predicate_toiu_merge_len)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Nominal, HostReading::Merged,
        SegRule::ToiuNominal, MergedContent::Head,
        Detect::Len(nominal_toiu_merge_len)),
    row(BunsetsuKind::Predicate, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::TokoroDa, MergedContent::Head,
        Detect::Construction(tokoro_da_match)).requiring_content(),
    row(BunsetsuKind::Nominal, BunsetsuKind::Predicate, HostReading::Nominal,
        SegRule::ChigaiNai, MergedContent::Head,
        Detect::Construction(chigai_nai_merge_match)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Nominal, HostReading::Merged,
        SegRule::CompoundParticle, MergedContent::Head,
        Detect::Lexicon(compound_particle_merge_match)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Predicate, HostReading::Nominal,
        SegRule::FrameNominal, MergedContent::Head,
        Detect::Lexicon(nominal_frame_merge)).requiring_content(),
    row(BunsetsuKind::Nominal, BunsetsuKind::Predicate, HostReading::Nominal,
        SegRule::HearsaySouNominal, MergedContent::Head,
        Detect::Construction(nominal_hearsay_sou_merge_match)),
    row(BunsetsuKind::Independent, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::HearsaySouNominal, MergedContent::FunctionOnly,
        Detect::Construction(nominal_hearsay_sou_merge_match)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::AppearanceNominal, MergedContent::Head,
        Detect::Table(MergeSlot::AppearanceSou)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Predicate, HostReading::Nominal,
        SegRule::ObligationNominal, MergedContent::Head,
        Detect::Construction(nominal_obligation_merge_match)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Predicate, HostReading::Nominal,
        SegRule::CopulaEru, MergedContent::Head,
        Detect::Table(MergeSlot::CopulaEruNominal)),
    row(BunsetsuKind::Independent, BunsetsuKind::Predicate, HostReading::Nominal,
        SegRule::CopulaEru, MergedContent::Head,
        Detect::Table(MergeSlot::CopulaEruIndependent)),
    row(BunsetsuKind::Predicate, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::SugiNominal, MergedContent::HeadThroughSecond,
        Detect::Construction(sugi_nominal_merge_match)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Predicate, HostReading::Nominal,
        SegRule::SugiNominal, MergedContent::HeadThroughSecond,
        Detect::Construction(sugi_nominal_merge_match)),
    row(BunsetsuKind::Predicate, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::GachiSuffix, MergedContent::Head,
        Detect::Table(MergeSlot::Gachi)),
    row(BunsetsuKind::Predicate, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::AdjElongation, MergedContent::Head,
        Detect::Len(adj_elongation_merge_len)),
    row(BunsetsuKind::Predicate, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::YoiEasy, MergedContent::Head,
        Detect::Table(MergeSlot::YoiEasy)),
    row(BunsetsuKind::Predicate, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::KiGaSuru, MergedContent::Head,
        Detect::Table(MergeSlot::KiGaSuru)).requiring_content(),
    row(BunsetsuKind::Predicate, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::Predicate, MergedContent::Head,
        Detect::Table(MergeSlot::TeAuxNasai)),
    row(BunsetsuKind::Independent, BunsetsuKind::Nominal, HostReading::Merged,
        SegRule::DemonstrativeYou, MergedContent::WholeSpan,
        Detect::Construction(demonstrative_you_merge_match)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Nominal, HostReading::Merged,
        SegRule::ShapedYouNi, MergedContent::Head,
        Detect::Table(MergeSlot::ShapedYouNi)).requiring_content(),
    row(BunsetsuKind::Adverbial, BunsetsuKind::Independent, HostReading::Merged,
        SegRule::DemonstrativeIu, MergedContent::WholeSpan,
        Detect::Len(demonstrative_iu_merge_len)),
    row(BunsetsuKind::Adverbial, BunsetsuKind::Nominal, HostReading::Merged,
        SegRule::DemonstrativeNo, MergedContent::ThroughNo,
        Detect::Construction(demonstrative_iu_no_merge_match)),
    row(BunsetsuKind::Independent, BunsetsuKind::Nominal, HostReading::Merged,
        SegRule::DemonstrativeNo, MergedContent::ThroughNo,
        Detect::Construction(demonstrative_adnominal_no_merge_match)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Nominal, HostReading::Merged,
        SegRule::ResemblanceNo, MergedContent::Head,
        Detect::Construction(resemblance_no_merge_match)).requiring_content(),
    row(BunsetsuKind::Nominal, BunsetsuKind::Predicate, HostReading::Nominal,
        SegRule::PermissionDeNominal, MergedContent::Head,
        Detect::Construction(nominal_permission_de_merge_match)),
    row(BunsetsuKind::Adverbial, BunsetsuKind::Predicate, HostReading::Nominal,
        SegRule::PermissionDeNominal, MergedContent::Head,
        Detect::Construction(nominal_permission_de_merge_match)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Nominal, HostReading::Merged,
        SegRule::ResemblanceMitai, MergedContent::Head,
        Detect::Construction(resemblance_mitai_merge_match)).requiring_content(),
    predicate_construction_row(Detect::Table(MergeSlot::HearsaySouNaNo)),
    predicate_construction_row(Detect::Table(MergeSlot::NagaraNiShite)),
    predicate_construction_row(Detect::Table(MergeSlot::CompoundTail)),
    row(BunsetsuKind::Nominal, BunsetsuKind::Nominal, HostReading::Merged,
        SegRule::Construction, MergedContent::Head,
        Detect::Lexicon(copula_compound_tail_match)).requiring_content(),
    row(BunsetsuKind::Nominal, BunsetsuKind::Independent, HostReading::Merged,
        SegRule::SoreNiShitemo, MergedContent::WholeSpan,
        Detect::Len(sore_ni_shitemo_merge_len)).requiring_content(),
    row(BunsetsuKind::Predicate, BunsetsuKind::Predicate, HostReading::Merged,
        SegRule::ConstructionTable, MergedContent::Head,
        Detect::Table(MergeSlot::Last)),
    predicate_construction_row(Detect::Lexicon(koto_after_merged_host_match)),
];

pub fn merge_segments(
    tokens: &[Token],
    mut segments: Vec<Bunsetsu>,
    context: MergeContext,
    rule: &MergeRule,
) -> Vec<Bunsetsu> {
    loop {
        let before = segments.len();
        segments = merge_segments_once(tokens, segments, context, rule);
        if segments.len() == before {
            return segments;
        }
    }
}

struct MergedParts {
    content: NormalizedSpan,
    function: NormalizedSpan,
    end: usize,
    tail: Option<Bunsetsu>,
}

fn through_no_parts(tokens: &[Token], first: &Bunsetsu, last: &Bunsetsu) -> MergedParts {
    let no_at = (first.span.start..last.span.end)
        .find(|&at| tokens[at].is(pos::NOMINALIZING_PARTICLE));
    let tail_cut = no_at.and_then(|no_at| {
        (no_at + 2..last.span.end).find(|&at| {
            (tokens[at].is(pos::VERB) || tokens[at].is(pos::ADJECTIVE))
                && !semantic_class::has(
                    tokens[at].lemma_untagged(),
                    SemClass::NaiAruSuruUntaggedLemma,
                )
                && tokens[at - 1].is_da_aux()
                && tokens[at - 1].surface.as_ref() == "で"
        })
    });
    let end = tail_cut.unwrap_or(last.span.end);
    let no_end = no_at.map_or(end, |no_at| no_at + 1);
    MergedParts {
        content: NormalizedSpan::new(first.span.start, no_end),
        function: NormalizedSpan::new(no_end, end),
        end,
        tail: tail_cut.map(|cut| {
            Bunsetsu::one_token_content(
                cut,
                last.span.end,
                BunsetsuKind::Predicate,
                SegRule::Predicate,
            )
        }),
    }
}

fn merged_parts(tokens: &[Token], content: MergedContent, originals: &[Bunsetsu]) -> MergedParts {
    let first = &originals[0];
    let last = &originals[originals.len() - 1];
    let untailed = |content: NormalizedSpan, function: NormalizedSpan| MergedParts {
        content,
        function,
        end: last.span.end,
        tail: None,
    };
    match content {
        MergedContent::Head => untailed(
            first.content.clone(),
            NormalizedSpan::new(first.content.end, last.span.end),
        ),
        MergedContent::HeadThroughSecond => {
            let second = &originals[1];
            untailed(
                NormalizedSpan::new(first.content.start, second.content.end),
                NormalizedSpan::new(second.content.end, last.span.end),
            )
        }
        MergedContent::WholeSpan => untailed(
            NormalizedSpan::new(first.span.start, last.span.end),
            NormalizedSpan::new(last.span.end, last.span.end),
        ),
        MergedContent::ThroughNo => through_no_parts(tokens, first, last),
        MergedContent::FunctionOnly => untailed(
            NormalizedSpan::new(first.span.start, first.span.start),
            NormalizedSpan::new(first.span.start, last.span.end),
        ),
    }
}

fn merge_segments_once(
    tokens: &[Token],
    segments: Vec<Bunsetsu>,
    context: MergeContext,
    rule: &MergeRule,
) -> Vec<Bunsetsu> {
    let origins = context.origins;
    let mut merges: Vec<(usize, FoundMerge)> = Vec::new();
    let mut index = 0;
    while index < segments.len() {
        if segments[index].kind == rule.from
            && (!rule.requires_content || !segments[index].content.is_empty())
            && let Some(found) = rule.detect.merge_at(tokens, &segments, index, context)
            && !merge_crosses_gap(&segments, index, found.len, origins)
        {
            let span_count = found.len;
            merges.push((index, found));
            index += span_count;
        } else {
            index += 1;
        }
    }
    if merges.is_empty() {
        return segments;
    }
    let mut result = Vec::with_capacity(segments.len());
    let mut remaining = segments.into_iter();
    let mut consumed = 0;
    for (start, FoundMerge { len: span_count, construction, frame, absorbs }) in merges {
        result.extend(remaining.by_ref().take(start - consumed));
        let originals: Vec<Bunsetsu> = remaining.by_ref().take(span_count).collect();
        consumed = start + span_count;
        let first = &originals[0];
        let parts = merged_parts(tokens, rule.content, &originals);
        let span = NormalizedSpan::new(first.span.start, parts.end);
        let inherited = inherit_construction(&span, &originals.iter().collect::<Vec<_>>());
        let construction = match construction {
            Some(matched) => Some(ConstructionMatch { inner: inherited.map(Box::new), ..matched }),
            None => inherited,
        };
        let content_kind = match rule.host {
            HostReading::Merged => rule.kind,
            HostReading::Nominal => first.content_kind,
        };
        let accepted = first.accepted_in(&parts.content, CarrySite::MergeRule);
        result.push(Bunsetsu {
            span,
            content: parts.content,
            function: parts.function,
            kind: rule.kind,
            content_kind,
            rule_id: rule.rule_id,
            merged_from: Some(originals),
            construction,
            frame_match: frame,
            absorbs,
            accepted,
        });
        result.extend(parts.tail);
    }
    result.extend(remaining);
    result
}

pub fn toiu_no_function_ok(function: &[Token]) -> bool {
    let [no, rest @ ..] = function else {
        return false;
    };
    if !(no.is(pos::NOMINALIZING_PARTICLE) && no.surface.as_ref() == "の") {
        return false;
    }
    match rest {
        [] => true,
        [particle] => {
            (particle.is(pos::PARTICLE)
                && semantic_class::has_sym(particle.surface.sym(), SemClass::HaGaWoMoSurface))
                || (particle.is(pos::AUX_VERB)
                    && semantic_class::has_sym(particle.surface.sym(), SemClass::DaDesuDeshouSurface))
        }
        [to, mo] => {
            to.is_surface(pos::CASE_PARTICLE, "と") && mo.is_surface(pos::BINDING_PARTICLE, "も")
        }
        _ => false,
    }
}

pub fn nominal_toiu_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    let first_function = span_tokens(tokens, &first.function);
    let last = first_function.last()?;
    if !last.is_quote_particle() || first_function.iter().any(|t| t.is_lemma(pos::ADJECTIVE, "良い")) {
        return None;
    }
    if at > 0 && resemblance_mitai_merge_len(tokens, segments, at - 1).is_some() {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Predicate)?;
    let iu = only_token(tokens, &second.content)?;
    if !is_toiu_say_verb(iu) || !second.function(tokens).is_empty() {
        return None;
    }
    let modifies_noun = seg_at(segments, at + 2, BunsetsuKind::Nominal).is_some()
        || modifies_past_comma(tokens, segments, at + 2, iu);
    modifies_noun.then_some(2)
}

fn modifies_past_comma(tokens: &[Token], segments: &[Bunsetsu], at: usize, iu: &Token) -> bool {
    let [comma, phrase, ..] = segments.get(at..).unwrap_or(&[]) else {
        return false;
    };
    iu.form.is_plain(JaForm::Adnominal)
        && iu.surface.as_ref() == "いう"
        && is_comma_span(tokens, &comma.span)
        && tokens.get(phrase.span.start).is_some_and(|first| {
            first.is(pos::NOUN | pos::ADJECTIVE | pos::ADJECTIVAL_NOUN | pos::PREFIX)
        })
}
