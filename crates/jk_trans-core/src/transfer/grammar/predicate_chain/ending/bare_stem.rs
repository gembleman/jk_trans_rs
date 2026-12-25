use crate::sense_keys;
use crate::token::PosClass;
use crate::transfer::lexicon::{is_arabic_digit_token, is_kanji_numeral_token};
use super::*;

type BareEnding = Option<(FrameEnding, &'static str)>;

enum BareStep {
    Pass,
    Done(BareEnding),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum BareShape {
    Appearance,
    AdjectiveStem,
    Terminal,
    Adnominal,
    VerbRenyou,
    Continuative,
    Other,
}

struct BareQuery<'a, 'i> {
    input: &'a ChainInput<'i>,
    stem_kind: PredKind,
    shape: BareShape,
}

struct RenyouQuery<'a, 'i> {
    input: &'a ChainInput<'i>,
    stem_kind: PredKind,
    label: Option<role::EndLabel>,
}

type PreludeStage = fn(&ChainInput<'_>) -> BareStep;
type ShapeStage = fn(&BareQuery<'_, '_>) -> BareStep;
type RenyouStage = fn(&RenyouQuery<'_, '_>) -> BareStep;

const PRELUDE_STAGES: &[PreludeStage] = &[
    try_fused_conditional,
    try_kagiri_nominalized,
    try_kagiri_adnominal,
];

const SHAPE_STAGES: &[ShapeStage] = &[
    try_absence_manner,
    try_final_manner,
    try_final_site,
    try_nyan_tail,
    try_orphan_no_adnominal,
    try_plain_site,
    try_leave_to_punct_shift,
    try_adjective_stem,
    try_appearance,
    try_renyou,
];

const RENYOU_STAGES: &[RenyouStage] = &[
    try_clause_opening_manner,
    try_renyou_comma,
    try_honorific_prefix_stop,
    try_stacked_adjectives,
    try_descriptive_adverbial,
    try_verb_renyou_link,
];

pub fn bare_stem_ending(stem_kind: PredKind, input: &ChainInput<'_>) -> BareEnding {
    for stage in PRELUDE_STAGES {
        if let BareStep::Done(ending) = stage(input) {
            return ending;
        }
    }
    let query = BareQuery::new(stem_kind, input);
    for stage in SHAPE_STAGES {
        if let BareStep::Done(ending) = stage(&query) {
            return ending;
        }
    }
    None
}

impl<'a, 'i> BareQuery<'a, 'i> {
    fn new(stem_kind: PredKind, input: &'a ChainInput<'i>) -> Self {
        BareQuery { input, stem_kind, shape: BareShape::of(input) }
    }
}

impl BareShape {
    fn of(input: &ChainInput<'_>) -> Self {
        if input.tokens.last().is_some_and(Token::is_appearance_sou) {
            return Self::Appearance;
        }
        let Some(form) = input.head_cform() else {
            return Self::Other;
        };
        if form.is(JaForm::Continuative) {
            return if input.head_is_verb() && form.is_stem_continuative() {
                Self::VerbRenyou
            } else {
                Self::Continuative
            };
        }
        if form.is(JaForm::Stem) && is_alone_adjective(input) {
            return Self::AdjectiveStem;
        }
        let next_token = input.next_first();
        let is_terminal = form.is_plain(JaForm::Terminal);
        let shushi_adnominal = is_terminal
            && (input.ctx.shushi_adnominal
                || next_token.is_some_and(|t| {
                    t.is_lemma(pos::ADVERBIAL_PARTICLE, "のみ")
                        || t.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
                }));
        if form.is_plain(JaForm::Adnominal) || shushi_adnominal {
            Self::Adnominal
        } else if is_terminal {
            Self::Terminal
        } else {
            Self::Other
        }
    }

    fn is_bare_fallback(self) -> bool {
        matches!(self, Self::Appearance | Self::AdjectiveStem)
    }

    fn is_plain_form(self) -> bool {
        matches!(self, Self::Terminal | Self::Adnominal)
    }

    fn is_renyou(self) -> bool {
        matches!(self, Self::VerbRenyou | Self::Continuative)
    }

    fn final_sites(self) -> role::SiteLabels {
        match self {
            Self::VerbRenyou => role::BARE_VERB_RENYOU_FINAL_SITES,
            _ => role::BARE_FINAL_SITES,
        }
    }
}

fn is_alone_adjective(input: &ChainInput<'_>) -> bool {
    input.content.len() == 1 && head_is_last(input, pos::ADJECTIVE)
}

fn labelled_ending(label: role::EndLabel) -> BareEnding {
    Some((role::plain_ending(label.role)?, label.rule_id))
}

fn head_is_last(input: &ChainInput<'_>, class: PosClass) -> bool {
    input.content.last().is_some_and(|head| head.is(class))
}

fn try_fused_conditional(input: &ChainInput<'_>) -> BareStep {
    if input.head_cform().is_some_and(CForm::fuses_ba)
        && (head_is_last(input, pos::VERB) || head_is_last(input, pos::ADJECTIVE))
    {
        return BareStep::Done(Some((ir::relation(Rel::Condition), "chain.conditional_fused")));
    }
    BareStep::Pass
}

fn try_kagiri_nominalized(input: &ChainInput<'_>) -> BareStep {
    if head_is_last(input, pos::ADJECTIVE)
        && input.next_first().is_some_and(|t| t.lemma.as_ref() == sense_keys::KAGIRI_GEUJI)
    {
        return BareStep::Done(Some((FrameEnding::NOMINALIZED, "chain.kagiri_nominalized")));
    }
    BareStep::Pass
}

fn try_kagiri_adnominal(input: &ChainInput<'_>) -> BareStep {
    if input.head_cform().is_some_and(|form| form.is_plain(JaForm::Adnominal))
        && input.next_first().is_some_and(|t| t.lemma.as_ref() == sense_keys::KAGIRI_HANEOPS)
    {
        return BareStep::Done(Some((FrameEnding::ADNOMINAL, "chain.kagiri_adnominal")));
    }
    BareStep::Pass
}

fn takes_absence_manner(noun: &Token) -> bool {
    (noun.is(pos::NOUN) || noun.is(pos::PRONOUN))
        && !matches!(noun.lemma.sense_free(), "筈" | "訳")
}

fn is_absence_of_noun(before: &[Token]) -> bool {
    let (noun_at, focused) = match before {
        [.., mo] if mo.is_mo_particle() => (before.len().checked_sub(2), true),
        _ => (before.len().checked_sub(1), false),
    };
    let Some(noun_at) = noun_at else {
        return false;
    };
    let host = &before[noun_at];
    let honorific = noun_at.checked_sub(1).is_some_and(|at| before[at].is(pos::PREFIX));
    let until = focused && host.is_surface(pos::ADVERBIAL_PARTICLE, "まで");
    !honorific && (until || takes_absence_manner(host))
}

fn parallel_absence_follows(after: &[Token]) -> bool {
    let sentence = after.iter().take_while(|token| token.surface.as_ref() != "。");
    let mut tokens = sentence.skip_while(|token| !token.is_mo_particle());
    tokens.next().is_some() && tokens.any(Token::is_nai)
}

fn is_lexical_absence_adjective(naku: &Token, stem_kind: PredKind) -> bool {
    stem_kind == PredKind::Existence
        && naku.is(pos::ADJECTIVE)
        && !naku.is_nai_adjective()
        && naku.lemma.sense_free().ends_with("無い")
}

pub fn absence_manner_closes(stem_kind: PredKind, input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    let closes_phrase = next.is_comma()
        || matches!(next.kind(), None | Some(BunsetsuKind::Symbol));
    if !closes_phrase || !matches!(next.relation, None | Some(Rel::And)) {
        return false;
    }
    let Some((env, index)) = next.lazy.env_and_index() else {
        return false;
    };
    let end = env.segments[index].span.end;
    let Some((naku, before)) = env.tokens[..end].split_last() else {
        return false;
    };
    if naku.form != CForm::CONTINUATIVE_GENERAL {
        return false;
    }
    let absent_noun = naku.is_nai_adjective()
        && is_absence_of_noun(before)
        && !parallel_absence_follows(&env.tokens[end..]);
    absent_noun || is_lexical_absence_adjective(naku, stem_kind)
}

fn try_absence_manner(query: &BareQuery<'_, '_>) -> BareStep {
    if !absence_manner_closes(query.stem_kind, query.input) {
        return BareStep::Pass;
    }
    BareStep::Done(Some((FrameEnding::ADVERBIAL, "chain.absence_manner")))
}

fn try_final_manner(query: &BareQuery<'_, '_>) -> BareStep {
    let input = query.input;
    let is_manner = matches!(query.shape, BareShape::Continuative)
        && head_is_last(input, pos::ADJECTIVE)
        && input.tokens.is_empty()
        && input.head_cform().is_some_and(CForm::is_adjective_adverbial)
        && input.content.last().is_some_and(|head| makes_manner(head.lemma_untagged()))
        && (input.ctx.prev.previous_explicit_ga_content_last_token.is_none() || input.ctx.next.changes_state_after_pause())
        && role::bare_end_site(input, query.shape.final_sites()).is_some();
    if !is_manner {
        return BareStep::Pass;
    }
    let is_fast = input
        .content
        .last()
        .is_some_and(|head| ["早い", "速い"].contains(&head.lemma_untagged()));
    let ending = if is_fast { FrameEnding::ADVERBIAL.with_hayaku() } else { FrameEnding::ADVERBIAL };
    BareStep::Done(Some((ending, "chain.predicate_ku_final")))
}

fn makes_manner(adjective: &str) -> bool {
    !["多い", "遠い"].contains(&adjective) && !adjective.ends_with("ない") && !adjective.ends_with("無い")
}

fn try_final_site(query: &BareQuery<'_, '_>) -> BareStep {
    match role::bare_end_site(query.input, query.shape.final_sites()) {
        Some(label) => BareStep::Done(labelled_ending(label)),
        None => BareStep::Pass,
    }
}

fn try_nyan_tail(query: &BareQuery<'_, '_>) -> BareStep {
    if query.input.ctx.next.follow.nyan_tail() {
        return BareStep::Done(Some((FrameEnding::DECLARATIVE, "chain.predicate_bare")));
    }
    BareStep::Pass
}

fn try_orphan_no_adnominal(query: &BareQuery<'_, '_>) -> BareStep {
    if query.input.ctx.next.follow.orphan_no_follows && query.shape.is_plain_form() {
        return BareStep::Done(Some((FrameEnding::ADNOMINAL, "chain.orphan_no_adnominal")));
    }
    BareStep::Pass
}

fn try_plain_site(query: &BareQuery<'_, '_>) -> BareStep {
    if !query.shape.is_plain_form() {
        return BareStep::Pass;
    }
    BareStep::Done(plain_site_ending(query.input, query.shape == BareShape::Adnominal))
}

fn plain_site_ending(input: &ChainInput<'_>, is_rentai: bool) -> BareEnding {
    let sites = if is_rentai { role::BARE_RENTAI_SITES } else { role::BARE_SHUSHI_SITES };
    let label = role::bare_end_site(input, sites)
        .or_else(|| role::bare_end_site(input, role::BARE_RUNON_SITES))?;
    match label.site {
        role::EndSite::BracketBeforeNominal => Some(role::bracketed_modifier_ending(input)),
        role::EndSite::BracketBoundary
        | role::EndSite::EnumerativeComma
        | role::EndSite::BeforeSymbol
        | role::EndSite::Runon
        | role::EndSite::BeforeQuoteVerb => labelled_ending(label),
        role::EndSite::NominalHead => Some(nominal_head_ending(input)),
        role::EndSite::Comma => comma_ending(input, is_rentai, label),
        role::EndSite::BeforePredicate | role::EndSite::BeforeAdverbial => {
            if input.head_is_sugoi_adverbial() {
                labelled_ending(label)
            } else {
                labelled_ending(role::bare_end_site(input, role::BARE_RUNON_SITES)?)
            }
        }
        _ => None,
    }
}

fn nominal_head_ending(input: &ChainInput<'_>) -> (FrameEnding, &'static str) {
    let kind = adnominal_kind_before_wake(
        input,
        input.adnominal_head_first(),
        head_is_last(input, pos::VERB),
    );
    if kind.0 == FrameEnding::ADNOMINAL
        && head_is_last(input, pos::ADJECTIVE)
        && input.next_first().is_some_and(|t| t.is_lemma(pos::NOUN, "内"))
        && input.next_function_first().is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "に"))
    {
        return (FrameEnding::ADNOMINAL_PROSPECTIVE, "chain.uchi_adnominal_prospective");
    }
    kind
}

fn comma_ending(input: &ChainInput<'_>, is_rentai: bool, label: role::EndLabel) -> BareEnding {
    if is_rentai
        && input.ctx.prev.previous_nominal_bare_no()
        && input.ctx.next.next_next_kind == Some(BunsetsuKind::Nominal)
    {
        return Some(adnominal_kind_before(input.ctx.next.next_next_content_first_token));
    }
    labelled_ending(label)
}

fn try_leave_to_punct_shift(query: &BareQuery<'_, '_>) -> BareStep {
    if query.shape.is_bare_fallback() && query.input.ctx.next.comma_before_shift_tail() {
        return BareStep::Done(None);
    }
    BareStep::Pass
}

fn try_adjective_stem(query: &BareQuery<'_, '_>) -> BareStep {
    if query.shape != BareShape::AdjectiveStem {
        return BareStep::Pass;
    }
    match role::bare_end_site(query.input, role::BARE_STEM_SITES) {
        Some(label) => BareStep::Done(labelled_ending(label)),
        None => BareStep::Pass,
    }
}

fn try_appearance(query: &BareQuery<'_, '_>) -> BareStep {
    if query.shape != BareShape::Appearance {
        return BareStep::Pass;
    }
    match role::bare_end_site(query.input, role::BARE_APPEARANCE_SITES) {
        Some(label) => BareStep::Done(labelled_ending(label)),
        None => BareStep::Pass,
    }
}

fn try_renyou(query: &BareQuery<'_, '_>) -> BareStep {
    if !query.shape.is_renyou() {
        return BareStep::Pass;
    }
    let renyou = RenyouQuery {
        input: query.input,
        stem_kind: query.stem_kind,
        label: role::bare_end_site(query.input, role::BARE_RENYOU_SITES),
    };
    for stage in RENYOU_STAGES {
        if let BareStep::Done(ending) = stage(&renyou) {
            return BareStep::Done(ending);
        }
    }
    BareStep::Done(None)
}

impl RenyouQuery<'_, '_> {
    fn site(&self) -> Option<role::EndSite> {
        self.label.map(|label| label.site)
    }
}

const CLAUSE_MANNER_ADJECTIVES: &[&str] = &["大人しい", "早い", "速い", "珍しい"];
const COMPARATIVE_ADVERBS: &[&str] = &["もっと", "もう少し"];

fn manner_opens_clause(input: &ChainInput<'_>) -> bool {
    let Some(next) = input.ctx.next.next_next_content_first_token else {
        return false;
    };
    let adverb_of_action = next.is(pos::ADVERB)
        && next.lemma_untagged() != "より"
        && !input.ctx.next.state_after_next_next;
    let before_action = next.is(pos::VERB) || adverb_of_action;
    let before_phrase = before_action
        || !next.is(pos::ADJECTIVE | pos::ADJECTIVAL_NOUN | pos::CONJUNCTION | pos::SUPPLEMENTARY_SYMBOL)
            && head_is_single_adjective(input, CLAUSE_MANNER_ADJECTIVES);
    match input.prev_last() {
        None => before_phrase,
        Some(prev) if prev.is(pos::SUPPLEMENTARY_SYMBOL | pos::INTERJECTION) => before_phrase,
        Some(prev) => {
            prev.is(pos::ADVERB) && COMPARATIVE_ADVERBS.contains(&prev.lemma_untagged()) && next.is(pos::VERB)
        }
    }
}

fn manner_ending(input: &ChainInput<'_>) -> (FrameEnding, &'static str) {
    if head_is_single_adjective(input, &["早い", "速い"]) {
        return (FrameEnding::ADVERBIAL.with_hayaku(), "chain.predicate_hayaku");
    }
    if head_is_single_adjective(input, &["旨い"]) {
        return (FrameEnding::ADVERBIAL_WELL, "chain.predicate_umaku");
    }
    (FrameEnding::ADVERBIAL, "chain.clause_opening_manner")
}

fn try_clause_opening_manner(renyou: &RenyouQuery<'_, '_>) -> BareStep {
    let input = renyou.input;
    let is_manner = renyou.stem_kind == PredKind::Descriptive
        && input.head_single_token.is_some_and(|head| {
            head.is(pos::ADJECTIVE) && !head.is(pos::ADJECTIVE_NON_INDEPENDENT)
        })
        && input.head_cform().is_some_and(CForm::is_adjective_adverbial);
    if renyou.site() == Some(role::EndSite::Comma) && is_manner && manner_opens_clause(input) {
        return BareStep::Done(Some(manner_ending(input)));
    }
    BareStep::Pass
}

fn try_renyou_comma(renyou: &RenyouQuery<'_, '_>) -> BareStep {
    match renyou.label {
        Some(label) if label.site == role::EndSite::Comma => {
            BareStep::Done(linked_ending(renyou.input, labelled_ending(label)))
        }
        Some(label) if label.site == role::EndSite::BeforeAnd => BareStep::Done(labelled_ending(label)),
        _ => BareStep::Pass,
    }
}

fn linked_ending(input: &ChainInput<'_>, ending: BareEnding) -> BareEnding {
    let (ending, rule_id) = ending?;
    let linked = match input.tokens.last().or(input.content.last()) {
        Some(last) if ir::is_relation(ending, Rel::And) => stem_relation(last),
        _ => ending,
    };
    Some((linked, rule_id))
}

fn try_honorific_prefix_stop(renyou: &RenyouQuery<'_, '_>) -> BareStep {
    if renyou.input.has_honorific_prefix {
        return BareStep::Done(None);
    }
    BareStep::Pass
}

fn next_is_naru(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|token| token.lemma.as_ref() == "成る")
}

fn head_is_single_adjective(input: &ChainInput<'_>, lemmas: &[&str]) -> bool {
    input.head_single_token.is_some_and(|token| {
        token.is(pos::ADJECTIVE) && lemmas.contains(&token.lemma.as_ref())
    })
}

fn precedes_adverbial_use(renyou: &RenyouQuery<'_, '_>) -> bool {
    let before_independent_word = renyou.site() == Some(role::EndSite::BeforeIndependent)
        && role::content_word_follows(renyou.input);
    before_independent_word
        || matches!(
            renyou.site(),
            Some(
                role::EndSite::BeforePredicate
                    | role::EndSite::NextNominal
                    | role::EndSite::BeforeAdverbial
            )
        )
}

fn describes_the_same_noun(input: &ChainInput<'_>) -> bool {
    let Some(next) = input.next_first() else {
        return false;
    };
    let links_by_copula = || {
        input
            .next_function_first()
            .is_some_and(|copula| copula.is_da_aux() && matches!(copula.surface.as_ref(), "な" | "で"))
    };
    let shape = next.is(pos::ADJECTIVAL_NOUN) || next.is(pos::ADJECTIVAL_CAPABLE);
    let plain_adjective = next.is(pos::ADJECTIVE)
        && !next.is(pos::ADJECTIVE_NON_INDEPENDENT)
        && !next.form.is(JaForm::Stem)
        && input.head_single_token.is_some_and(|head| head.lemma != next.lemma);
    let adnominal_adjective = next.is(pos::ADNOMINAL)
        && semantic_class::has_sym(next.lemma.sym(), SemClass::StackedAdnominalAdjective);
    plain_adjective || adnominal_adjective || (shape && links_by_copula())
}

fn try_stacked_adjectives(renyou: &RenyouQuery<'_, '_>) -> BareStep {
    let input = renyou.input;
    let stacked = renyou.stem_kind == PredKind::Descriptive
        && input.head_cform().is_some_and(CForm::is_adjective_adverbial)
        && input.head_single_token.is_some_and(|head| {
            head.is(pos::ADJECTIVE)
                && !head.is(pos::ADJECTIVE_NON_INDEPENDENT)
                && !semantic_class::has_untagged(&head.lemma, SemClass::StackedDegreeAdjective)
        })
        && describes_the_same_noun(input);
    if stacked {
        BareStep::Done(Some((ir::relation(Rel::And), "chain.stacked_adjectives")))
    } else {
        BareStep::Pass
    }
}

fn try_descriptive_adverbial(renyou: &RenyouQuery<'_, '_>) -> BareStep {
    let input = renyou.input;
    if !(matches!(renyou.stem_kind, PredKind::Descriptive | PredKind::Existence)
        && input.head_cform().is_some_and(CForm::is_adjective_adverbial)
        && precedes_adverbial_use(renyou))
    {
        return BareStep::Pass;
    }
    if head_is_single_adjective(input, &["早い", "速い"]) && !next_is_naru(input) {
        return BareStep::Done(Some((FrameEnding::ADVERBIAL.with_hayaku(), "chain.predicate_hayaku")));
    }
    if head_is_single_adjective(input, &["旨い"]) && !next_is_naru(input) {
        return BareStep::Done(Some((FrameEnding::ADVERBIAL_WELL, "chain.predicate_umaku")));
    }
    BareStep::Done(renyou.label.and_then(labelled_ending))
}

fn next_is_sano_suru(input: &ChainInput<'_>) -> bool {
    role::at_site(input, role::EndSite::BeforePredicate)
        && input.next_first().is_some_and(|token| token.is(pos::NOUN))
        && input
            .ctx
            .next
            .content_second_token
            .or_else(|| input.next_function_first())
            .is_some_and(|token| token.is_lemma(pos::VERB_NON_INDEPENDENT, "為る"))
}

fn next_is_case_or_topic_nominal(input: &ChainInput<'_>) -> bool {
    role::at_site(input, role::EndSite::NextNominal)
        && input.next_function_first().is_some_and(|token| {
            (token.is(pos::CASE_PARTICLE)
                && semantic_class::has_sym(token.surface.sym(), SemClass::CaseParticleSurface))
                || (token.is(pos::BINDING_PARTICLE)
                    && semantic_class::has_sym(token.surface.sym(), SemClass::BindingWaMoSurface))
        })
}

fn next_is_mixed_manner_nominal(input: &ChainInput<'_>) -> bool {
    role::at_site(input, role::EndSite::NextNominal)
        && input.next_function_first().is_none()
        && input
            .ctx
            .next
            .next_next_content_first_token
            .is_some_and(|token| token.lemma.as_ref() == sense_keys::MAJIRI_NI_SEOKKEO)
}

fn next_is_adjective_predicate(input: &ChainInput<'_>) -> bool {
    role::at_site(input, role::EndSite::BeforePredicate)
        && input.next_first().is_some_and(|token| {
            token.is(pos::ADJECTIVE) && !token.is(pos::ADJECTIVE_NON_INDEPENDENT)
        })
}

fn next_is_na_shaped_nominal(input: &ChainInput<'_>) -> bool {
    role::at_site(input, role::EndSite::NextNominal)
        && input.next_first().is_some_and(|token| {
            token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        })
        && input
            .next_function_first()
            .is_some_and(|token| token.is(pos::AUX_VERB) && token.surface.as_ref() == "な")
}

fn next_is_numeral_nominal(input: &ChainInput<'_>) -> bool {
    role::at_site(input, role::EndSite::NextNominal)
        && input
            .next_first()
            .is_some_and(|token| is_kanji_numeral_token(token) || is_arabic_digit_token(token))
}

fn next_is_plain_verb_predicate(input: &ChainInput<'_>) -> bool {
    role::at_site(input, role::EndSite::BeforePredicate)
        && input.next_first().is_some_and(|token| {
            token.is(pos::VERB_GENERAL) || token.is(pos::VERB_NON_INDEPENDENT)
        })
}

fn content_is_verbal_noun_suru(input: &ChainInput<'_>) -> bool {
    matches!(input.content, [.., host, suru]
        if (host.is(pos::NOUN) || host.is(pos::ADJECTIVAL_NOUN))
            && suru.is(pos::VERB_NON_INDEPENDENT)
            && matches!(suru.lemma.as_ref(), "為る" | "出来る"))
}

fn renyou_clause_link(input: &ChainInput<'_>) -> (FrameEnding, &'static str) {
    let lists_same_verb = input.ctx.next.next_next_content_first_token.is_some_and(|verb| {
        verb.is(pos::VERB) && input.content.last().is_some_and(|head| head.lemma == verb.lemma)
    });
    if input.te_state_change_head() && !lists_same_verb {
        (ir::INFINITIVE, "chain.verb_renyou_changed_state")
    } else {
        (ir::relation(Rel::And), "chain.verb_renyou_and")
    }
}

fn try_verb_renyou_link(renyou: &RenyouQuery<'_, '_>) -> BareStep {
    let input = renyou.input;
    if !(input.head_is_verb() && input.head_cform().is_some_and(CForm::is_stem_continuative)) {
        return BareStep::Pass;
    }
    let next_first_is_suffix = role::next_is_lone_suffix(input);
    let links_clauses = next_is_sano_suru(input)
        || next_is_case_or_topic_nominal(input)
        || next_is_adjective_predicate(input)
        || next_is_na_shaped_nominal(input)
        || next_is_numeral_nominal(input)
        || next_is_mixed_manner_nominal(input);
    if links_clauses && !next_first_is_suffix {
        return BareStep::Done(Some(renyou_clause_link(input)));
    }
    if head_is_last(input, pos::VERB_GENERAL)
        && next_is_plain_verb_predicate(input)
        && !next_first_is_suffix
    {
        return BareStep::Done(Some((ir::INFINITIVE, "chain.verb_renyou_compound")));
    }
    if role::opens_new_clause(input)
        && (role::has_verbal_argument(input) || content_is_verbal_noun_suru(input))
    {
        return BareStep::Done(Some(renyou_clause_link(input)));
    }
    BareStep::Pass
}
