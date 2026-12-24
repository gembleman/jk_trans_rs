use crate::sense_keys;
use crate::token::{e_row_end_to_u_row, pos};
use crate::transfer::inflection::{InflectionRole, REQUEST_BEFORE_QUOTE_RULE};
use super::*;
use crate::transfer::ir::{AdnTense, FinalMood, NomKind, QuoteMood, Role};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EndSite {
    NominalHead,
    EnumerativeComma,
    Closed,
    BeforePredicate,
    BeforeSymbol,
    Runon,
    BeforeQuoteVerb,
    BeforeQuote,
    SentenceEnd,
    LineEnd,
    VerbRenyouLineEnd,
    Comma,
    BracketBoundary,
    BracketBeforeNominal,
    NextNominal,
    NextBareNominal,
    BeforeAdverbial,
    BeforeIndependent,
    BeforeAnd,
}

#[derive(Clone, Copy, Debug)]
pub struct EndLabel {
    pub site: EndSite,
    pub role: Role,
    pub rule_id: &'static str,
    pub note: &'static str,
    pub inflection_role: InflectionRole,
}

impl EndLabel {
    const fn with_inflection_role(self, inflection_role: InflectionRole) -> Self {
        EndLabel { inflection_role, ..self }
    }
}

pub type SiteLabels = &'static [EndLabel];

const fn label(site: EndSite, role: Role, rule_id: &'static str, note: &'static str) -> EndLabel {
    EndLabel { site, role, rule_id, note, inflection_role: InflectionRole::Plain }
}

const ADNOMINAL: Role = Role::Adnominal(AdnTense::Tensed);
const DECLARATIVE: Role = Role::Final(FinalMood::Declarative);
const QUOTE: Role = Role::Quote(QuoteMood::Declarative);
const ADVERBIAL: Role = Role::Adverbial(None);
const AND: Role = Role::Relation(Rel::And);

pub const REQUEST_SITES: SiteLabels = &[
    label(EndSite::BeforeQuote, Role::Final(FinalMood::Request), REQUEST_BEFORE_QUOTE_RULE, "Request")
        .with_inflection_role(InflectionRole::RequestBeforeQuote),
    label(EndSite::SentenceEnd, Role::Final(FinalMood::Request), "chain.request", "Request"),
];

pub const BARE_FINAL_SITES: SiteLabels =
    &[label(EndSite::SentenceEnd, DECLARATIVE, "chain.predicate_bare", "BareFinal")];

pub const BARE_VERB_RENYOU_FINAL_SITES: SiteLabels = &[
    label(EndSite::VerbRenyouLineEnd, AND, "chain.verb_renyou_line_end", "BareLineEnd"),
    label(EndSite::SentenceEnd, DECLARATIVE, "chain.predicate_bare", "BareFinal"),
];

pub const BARE_SHUSHI_SITES: SiteLabels = &[
    label(EndSite::BeforeAnd, AND, "chain.before_katsu", "BeforeKatsu"),
    label(
        EndSite::EnumerativeComma,
        Role::Nominal(NomKind::Eum),
        "chain.enumerative_nominal",
        "EnumerativeNoun",
    ),
    label(
        EndSite::BracketBeforeNominal,
        ADNOMINAL,
        "chain.bracket_adnominal",
        "BareBracketAdnominal",
    ),
    label(
        EndSite::BracketBoundary,
        DECLARATIVE,
        "chain.bracket_final",
        "BareBracketFinal",
    ),
    label(
        EndSite::Comma,
        DECLARATIVE,
        "chain.predicate_bare",
        "BareComma",
    ),
    label(
        EndSite::BeforeSymbol,
        DECLARATIVE,
        "chain.symbol_final",
        "BareSymbolFinal",
    ),
];

pub const BARE_STEM_SITES: SiteLabels = &[
    label(EndSite::BeforeAnd, AND, "chain.before_katsu", "BeforeKatsu"),
    label(EndSite::Comma, DECLARATIVE, "chain.predicate_bare", "BareStemComma"),
    label(EndSite::NextNominal, ADNOMINAL, "chain.adnominal_after_chain", "BareStemAdnominal"),
];

pub const BARE_RUNON_SITES: SiteLabels = &[
    label(EndSite::BeforeQuoteVerb, QUOTE, "chain.bare_quote_runon", "BareQuoteRunon"),
    label(EndSite::Runon, DECLARATIVE, "chain.bare_runon", "BareRunon"),
];

pub const BARE_RENTAI_SITES: SiteLabels = &[
    label(EndSite::BeforeAnd, AND, "chain.before_katsu", "BeforeKatsu"),
    label(
        EndSite::EnumerativeComma,
        Role::Nominal(NomKind::Eum),
        "chain.enumerative_nominal",
        "EnumerativeNoun",
    ),
    label(
        EndSite::BracketBeforeNominal,
        ADNOMINAL,
        "chain.bracket_adnominal",
        "BareBracketAdnominal",
    ),
    label(
        EndSite::BracketBoundary,
        DECLARATIVE,
        "chain.bracket_final",
        "BareBracketFinal",
    ),
    label(
        EndSite::NominalHead,
        ADNOMINAL,
        "chain.bare_adnominal",
        "BareAdnominal",
    ),
    label(
        EndSite::Comma,
        DECLARATIVE,
        "chain.predicate_bare",
        "BareComma",
    ),
    label(
        EndSite::BeforeSymbol,
        DECLARATIVE,
        "chain.symbol_final",
        "BareSymbolFinal",
    ),
    label(
        EndSite::BeforePredicate,
        ADVERBIAL,
        "chain.sugoi_adverbial",
        "BareSugoi",
    ),
    label(
        EndSite::BeforeAdverbial,
        ADVERBIAL,
        "chain.sugoi_adverbial",
        "BareSugoi",
    ),
];

pub const BARE_RENYOU_SITES: SiteLabels = &[
    label(EndSite::BeforeAnd, AND, "chain.before_katsu", "BeforeKatsu"),
    label(EndSite::Comma, AND, "chain.predicate_bare", "BareComma"),
    label(EndSite::BeforeIndependent, ADVERBIAL, "chain.naku_adverbial", "BareNaku"),
    label(EndSite::BeforePredicate, ADVERBIAL, "chain.predicate_bare", "BareAdverbial"),
    label(EndSite::NextNominal, ADVERBIAL, "chain.predicate_bare", "BareAdverbial"),
    label(EndSite::BeforeAdverbial, ADVERBIAL, "chain.predicate_bare", "BareAdverbial"),
];

pub const FALLBACK_CLOSED_SITES: SiteLabels = &[
    label(EndSite::BeforeAnd, AND, "chain.before_katsu", "BeforeKatsu"),
    label(
        EndSite::EnumerativeComma,
        Role::Nominal(NomKind::Eum),
        "chain.enumerative_nominal",
        "EnumerativeNoun",
    ),
    label(EndSite::Closed, DECLARATIVE, "", "FallbackClosed"),
];

pub const FALLBACK_NARU_SITES: SiteLabels =
    &[label(EndSite::BeforePredicate, ADVERBIAL, "chain.negative_naru_adverbial", "FallbackNaru")];

pub const FALLBACK_NAKU_SITES: SiteLabels = &[
    label(EndSite::BeforePredicate, ADVERBIAL, "chain.negative_naku_adverbial", "FallbackNaku"),
    label(EndSite::BeforeAdverbial, ADVERBIAL, "chain.negative_naku_adverbial", "FallbackNaku"),
    label(EndSite::NextNominal, ADVERBIAL, "chain.negative_naku_adverbial", "FallbackNaku"),
];

pub const FALLBACK_ADNOMINAL_SITES: SiteLabels = &[
    label(EndSite::NominalHead, ADNOMINAL, "chain.adnominal_after_chain", "FallbackAdnominal"),
    label(EndSite::BeforePredicate, ADNOMINAL, "chain.adnominal_after_chain", "FallbackAdnominal"),
];

pub const BARE_APPEARANCE_SITES: SiteLabels = &[
    label(EndSite::NominalHead, ADNOMINAL, "chain.appearance_adnominal", "AppearanceNominalHead"),
    label(EndSite::NextBareNominal, ADNOMINAL, "chain.appearance_adnominal", "AppearanceAdnominal"),
    label(EndSite::Runon, DECLARATIVE, "chain.appearance_runon", "AppearanceRunon"),
];

pub const FALLBACK_SYMBOL_SITES: SiteLabels = &[
    label(
        EndSite::BracketBeforeNominal,
        ADNOMINAL,
        "chain.bracket_adnominal_after_chain",
        "FallbackBracketAdnominal",
    ),
    label(EndSite::BeforeSymbol, DECLARATIVE, "chain.bracket_final_after_chain", "FallbackBracketFinal"),
];

pub const FALLBACK_RUNON_SITES: SiteLabels = &[
    label(EndSite::BeforeQuoteVerb, QUOTE, "chain.negative_quote_runon", "FallbackQuoteRunon"),
    label(EndSite::Runon, DECLARATIVE, "chain.negative_runon", "FallbackRunon"),
];

fn contrast_pair(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    let (Some(head), Some(second)) = (input.content.last(), next.content_first_token) else {
        return false;
    };
    if next.kind() != Some(BunsetsuKind::Predicate) {
        return false;
    }
    let verb_or_adj = |t: &Token| t.is(pos::VERB) || t.is(pos::ADJECTIVE);
    if !verb_or_adj(head) || !verb_or_adj(second) {
        return false;
    }
    let is_nai = |t: &Token| semantic_class::has_sym(
        t.lemma.untagged_sym(),
        SemClass::NonexistenceAdjective,
    ) && (t.is(pos::ADJECTIVE) || t.is(pos::AUX_VERB));
    let negated = next.follow.function_has_negation()
        || next.content_second_token.is_some_and(is_nai)
        || next.function_first_token.is_some_and(is_nai);
    if head.lemma == second.lemma {
        let head_negated = input.tokens.iter().any(is_nai) || function_has_negation(input.tokens);
        return negated && !head_negated;
    }
    head.is(pos::ADJECTIVE)
        && second.is(pos::ADJECTIVE)
        && ((semantic_class::has_sym(head.lemma.sym(), SemClass::AntonymAdjA)
            && semantic_class::has_sym(second.lemma.sym(), SemClass::AntonymAdjB))
            || (semantic_class::has_sym(head.lemma.sym(), SemClass::AntonymAdjB)
                && semantic_class::has_sym(second.lemma.sym(), SemClass::AntonymAdjA)))
}

fn follows_content_bunsetsu(input: &ChainInput<'_>) -> bool {
    input.prev_last().is_some_and(|before| !before.is(pos::SUPPLEMENTARY_SYMBOL))
}

const VERB_DICTIONARY_POS: &str = "動詞";

fn renyou_line_end_ambiguous(input: &ChainInput<'_>) -> bool {
    let mut content = input.content.iter().rev();
    let Some(head) = content.next() else {
        return false;
    };
    head.is_exist_verb()
        || content.next().is_some_and(Token::is_go_prefix)
        || e_row_end_to_u_row(head.surface.as_ref())
            .is_some_and(|form| input.dictionary.has_exact_pos_entry(&form, VERB_DICTIONARY_POS))
}

pub fn content_word_follows(input: &ChainInput<'_>) -> bool {
    input.ctx.next.content_first_token.is_some_and(|token| !token.is_particle_or_aux())
        && !input.after_token.is_some_and(Token::is_particle_or_aux)
}

pub fn next_is_lone_suffix(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|token| token.is(pos::SUFFIX))
        && input.ctx.next.content_second_token.is_none()
}

pub fn next_is_existence_word(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|token| matches!(token.lemma.as_ref(), "有る" | "無い" | "ない"))
}

pub fn opens_new_clause(input: &ChainInput<'_>) -> bool {
    !input.ctx.next.is_final()
        && !input.ctx.next.is_comma()
        && matches!(
            input.ctx.next.kind(),
            Some(
                BunsetsuKind::Predicate
                    | BunsetsuKind::Nominal
                    | BunsetsuKind::Adverbial
                    | BunsetsuKind::Independent
            )
        )
        && content_word_follows(input)
        && !next_is_lone_suffix(input)
        && !next_is_existence_word(input)
        && !input.next_first().is_some_and(|token| {
            token.is(pos::VERB_NON_INDEPENDENT)
                || token.is(pos::ADJECTIVE_NON_INDEPENDENT)
                || token.is(pos::SUPPLEMENTARY_SYMBOL)
        })
}

fn marks_verb_argument(input: &ChainInput<'_>, prev: &Token) -> bool {
    if prev.is(pos::CASE_PARTICLE) {
        return match prev.surface.as_ref() {
            "を" | "が" | "に" => true,
            "と" => input.content.last().is_some_and(|head| {
                head.lemma.as_ref() == "成る"
                    || semantic_class::has_any(head.lemma.as_ref(), &[SemClass::QuoteVerbThink])
            }),
            _ => false,
        };
    }
    prev.is_lemma(pos::AUX_VERB, "だ") && prev.surface.as_ref() == "に"
        || prev.is(pos::ADJECTIVE) && prev.form.is_adjective_adverbial()
}

pub fn has_verbal_argument(input: &ChainInput<'_>) -> bool {
    let is_object_marker = |token: &Token| token.is_surface(pos::CASE_PARTICLE, "を");
    input.content.iter().any(|token| is_object_marker(token) || token.lemma.as_str().contains('を'))
        || input.prev_last().is_some_and(|prev| marks_verb_argument(input, prev))
}

pub fn at_site(input: &ChainInput<'_>, site: EndSite) -> bool {
    let next = &input.ctx.next;
    let runon = || {
        !input.ctx.next.head_is_nominal
            && matches!(
                next.kind(),
                Some(BunsetsuKind::Predicate | BunsetsuKind::Adverbial | BunsetsuKind::Independent)
            )
            && content_word_follows(input)
            && !contrast_pair(input)
    };
    match site {
        EndSite::BeforeQuoteVerb => {
            runon()
                && next.kind() == Some(BunsetsuKind::Predicate)
                && next.content_first_token.is_some_and(|t| {
                    t.is(pos::VERB)
                        && semantic_class::has_any(
                            t.lemma.as_ref(),
                            &[SemClass::QuoteVerbSay, SemClass::QuoteVerbThink],
                        )
                })
        }
        EndSite::NominalHead => input.ctx.next.head_is_nominal,
        EndSite::EnumerativeComma => {
            next.is_comma()
                && next
                    .next_next_content_first_token
                    .is_some_and(|head| head.is_lemma(pos::NOUN, sense_keys::NADO_DEUNG))
        }
        EndSite::Closed => closing::terminal_ending(input.closes_or_comma()).is_some(),
        EndSite::BeforePredicate => next.kind() == Some(BunsetsuKind::Predicate),
        EndSite::BeforeSymbol => next.kind() == Some(BunsetsuKind::Symbol),
        EndSite::Runon => runon(),
        EndSite::BeforeQuote => {
            input.ctx.next.is_final()
                && next.kind() == Some(BunsetsuKind::Symbol)
                && next
                    .content_first_token
                    .is_some_and(|t| semantic_class::has_sym(t.surface.sym(), SemClass::OpenQuoteBracketSurface))
        }
        EndSite::SentenceEnd => input.ctx.next.is_final(),
        EndSite::LineEnd => next.is_line_end() && follows_content_bunsetsu(input),
        EndSite::VerbRenyouLineEnd => {
            at_site(input, EndSite::LineEnd) && !renyou_line_end_ambiguous(input)
        }
        EndSite::Comma => next.is_comma(),
        EndSite::BracketBoundary => next.is_bracket_boundary(),
        EndSite::BracketBeforeNominal => {
            next.bracket_modifies_noun
                && next.next_next_kind == Some(BunsetsuKind::Nominal)
                && next.next_next_content_nonempty()
        }
        EndSite::NextNominal => next.kind() == Some(BunsetsuKind::Nominal),
        EndSite::NextBareNominal => {
            next.kind() == Some(BunsetsuKind::Nominal) && next.function_first_token.is_none()
        }
        EndSite::BeforeAdverbial => next.kind() == Some(BunsetsuKind::Adverbial),
        EndSite::BeforeIndependent => next.kind() == Some(BunsetsuKind::Independent),
        EndSite::BeforeAnd => {
            next.content_first_token.is_some_and(|token| token.is_lemma(pos::CONJUNCTION, "且つ"))
        }
    }
}

pub fn bare_end_site(input: &ChainInput<'_>, sites: SiteLabels) -> Option<EndLabel> {
    sites.iter().find(|label| at_site(input, label.site)).copied()
}

pub fn bracketed_modifier_ending(input: &ChainInput<'_>) -> (FrameEnding, &'static str) {
    let head = input.ctx.next.next_next_content_first_token;
    if head.is_some_and(|noun| semantic_class::has_sym(noun.lemma.sym(), SemClass::ActionLabelNoun)) {
        return (FrameEnding::NOMINALIZED, "chain.bracket_label_nominalized");
    }
    adnominal_kind_before(head)
}

pub fn plain_ending(role: Role) -> Option<FrameEnding> {
    match role {
        Role::Adnominal(AdnTense::Tensed) => Some(FrameEnding::ADNOMINAL),
        Role::Final(FinalMood::Declarative) => Some(FrameEnding::DECLARATIVE),
        Role::Final(FinalMood::Request) => Some(FrameEnding::REQUEST),
        Role::Adverbial(None) => Some(FrameEnding::ADVERBIAL),
        Role::Nominal(NomKind::Gi) => Some(FrameEnding::NOMINALIZED),
        Role::Nominal(NomKind::Eum) => Some(FrameEnding::NOMINALIZED_EUM),
        Role::Quote(mood) => Some(ir::quotative(mood)),
        Role::Relation(rel) => Some(ir::relation(rel)),
        _ => None,
    }
}
