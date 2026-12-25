use super::*;
use crate::transfer::decision::{self, DecisionPoint};
use crate::transfer::grammar::token_may_govern_ni;
use super::copula::is_focus_particle;
use crate::noun_facet;
use crate::sense_keys::IKURA_AMURI_TAG;

const PLACE_FACET: &str = "place";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TooriDemo {
    Sore,
    Kono,
    Ano,
    Dono,
}

impl TooriDemo {
    fn from_adnominal(surface: &str) -> Option<Self> {
        match surface {
            "その" => Some(Self::Sore),
            "この" => Some(Self::Kono),
            "あの" => Some(Self::Ano),
            "どの" => Some(Self::Dono),
            _ => None,
        }
    }

    pub fn korean(self) -> &'static str {
        match self {
            Self::Sore => "그대로",
            Self::Kono => "이대로",
            Self::Ano => "저대로",
            Self::Dono => "어느 대로",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TooriRole {
    As,
    Demonstrative(TooriDemo),
    Following,
    Street,
}

pub fn is_toori_token(token: &Token) -> bool {
    token.is_lemma(pos::NOUN_COMMON_COUNTER_CAPABLE, "通り")
}

struct ToriSite<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    index: usize,
    segment: &'a Bunsetsu,
    function: &'a [Token],
    cursor: usize,
    alone: bool,
    copula_first: bool,
}

impl<'a> ToriSite<'a> {
    fn token_before(&self, back: usize) -> Option<&'a Token> {
        self.cursor.checked_sub(back).map(|position| &self.tokens[position])
    }
}

fn is_nominal_prefix(before: &[Token]) -> bool {
    before
        .iter()
        .all(|token| (token.is(pos::NOUN) && !token.is(pos::NOUN_NUMERAL)) || token.is(pos::PRONOUN))
}

fn is_empty_copula_or_ni_function(function: &[Token]) -> bool {
    match function {
        [] => true,
        [first, ..] if first.is(pos::AUX_VERB) => true,
        [ni] => ni.is_ni_case_or_copula(),
        _ => false,
    }
}

fn is_reference_point_function(function: &[Token]) -> bool {
    function.first().is_none_or(|first| {
        first.is(pos::AUX_VERB) || first.is_ni_case_or_copula() || first.is_de_copula_or_case()
    })
}

pub fn toori_role(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
) -> Option<TooriRole> {
    let segment = segments.get(index)?;
    if segment.kind != BunsetsuKind::Nominal {
        return None;
    }
    let content = segment.content(tokens);
    let position = content.iter().position(is_toori_token)?;
    if position > 0 {
        let nominal = is_nominal_prefix(&content[..position]);
        return (position + 1 == content.len() && nominal).then_some(TooriRole::As);
    }
    let start = segment.content.start;
    let function = segment.function(tokens);
    let comma = start > 0 && tokens[start - 1].is(pos::COMMA);
    let site = ToriSite {
        tokens,
        segments,
        index,
        segment,
        function,
        cursor: if comma { start - 1 } else { start },
        alone: content.len() == 1,
        copula_first: matches!(function, [first, ..] if first.is(pos::AUX_VERB)),
    };
    let previous = site.token_before(1).filter(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL));
    if comma {
        return (previous.is_some() && is_empty_copula_or_ni_function(function)).then_some(TooriRole::As);
    }
    let Some(previous) = previous else {
        return (site.alone && !site.copula_first).then_some(TooriRole::Street);
    };
    if previous.is(pos::PARTICLE) {
        return toori_after_particle(&site, previous);
    }
    toori_after_word(&site, previous)
}

fn toori_after_no(site: &ToriSite) -> Option<TooriRole> {
    let follows = site.token_before(2).is_some_and(|token| {
        semantic_class::has_sym(token.lemma.sym(), SemClass::IkaTsugiNoun) && token.is(pos::NOUN)
    });
    if follows {
        return (site.alone && is_empty_copula_or_ni_function(site.function)).then_some(TooriRole::Following);
    }
    let head = genitive_noun_head(site.tokens, site.segments, site.index).filter(|_| site.alone)?;
    if is_place_noun(head) {
        return Some(TooriRole::Street);
    }
    let as_sense = as_sense_follows(site.tokens, site.segment);
    Some(if as_sense { TooriRole::As } else { TooriRole::Street })
}

fn toori_after_particle(site: &ToriSite, previous: &Token) -> Option<TooriRole> {
    if previous.is_surface(pos::PARTICLE, "の") {
        return toori_after_no(site);
    }
    let reference_point = previous.is_surface(pos::ADVERBIAL_PARTICLE, "まで")
        && !site.token_before(2).is_some_and(is_place_noun);
    if reference_point && site.alone && is_reference_point_function(site.function) {
        return Some(TooriRole::As);
    }
    let case_like = previous.is(pos::CASE_PARTICLE)
        || previous.is(pos::BINDING_PARTICLE)
        || previous.is(pos::ADVERBIAL_PARTICLE);
    (case_like && site.alone && !site.copula_first).then_some(TooriRole::Street)
}

fn is_quoted_iu(site: &ToriSite, previous: &Token) -> bool {
    previous.is(pos::VERB)
        && previous.surface.as_ref() == "いう"
        && site.token_before(2).is_some_and(|token| {
            token.is_surface(pos::PARTICLE, "と") || token.is_surface(pos::PARTICLE, "って")
        })
}

fn toori_after_word(site: &ToriSite, previous: &Token) -> Option<TooriRole> {
    if is_quoted_iu(site, previous) {
        return site.alone.then_some(TooriRole::Street);
    }
    if (previous.is(pos::VERB) || previous.is(pos::AUX_VERB) || previous.is(pos::ADJECTIVE))
        && previous.form.is(JaForm::Adnominal)
    {
        return Some(TooriRole::As);
    }
    if previous.is(pos::ADNOMINAL) || previous.is(pos::INTERJECTION_FILLER) {
        return TooriDemo::from_adnominal(previous.surface.as_ref()).map(TooriRole::Demonstrative);
    }
    None
}

fn genitive_noun_head<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    index: usize,
) -> Option<&'a Token> {
    let head = segments.get(index.checked_sub(1)?)?;
    let word = head.content(tokens).last()?;
    let nominal = word.is(pos::NOUN) && !word.is(pos::NOUN_NUMERAL);
    let kind_ok = matches!(head.kind, BunsetsuKind::Nominal | BunsetsuKind::Adverbial);
    let genitive = matches!(
        head.function(tokens),
        [no] if no.is_surface(pos::CASE_PARTICLE, "の")
    );
    (kind_ok && (nominal || word.is(pos::ADVERB)) && genitive).then_some(word)
}

fn is_place_noun(word: &Token) -> bool {
    let place = noun_facet::facet_ids(std::iter::once(PLACE_FACET));
    noun_facet::token_has_noun_facet(word, 0, &place)
}

fn as_sense_follows(tokens: &[Token], segment: &Bunsetsu) -> bool {
    match segment.function(tokens) {
        [] => !tokens
            .get(segment.function.end)
            .is_some_and(|next| next.is(pos::NOUN)),
        [first, ..] => {
            first.is(pos::AUX_VERB)
                || first.is_ni_case_or_copula()
                || first.is_surface(pos::CASE_PARTICLE, "の")
        }
    }
}

pub fn toori_head(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let Some(head) = segments.get(index) else {
        return false;
    };
    matches!(
        head.content(tokens),
        [word] if word.is(pos::NOUN) && semantic_class::has_sym(word.lemma.sym(), SemClass::IkaTsugiNoun)
    ) && matches!(head.function(tokens), [no] if no.is_surface(pos::CASE_PARTICLE, "の"))
        && toori_role(tokens, segments, index + 1) == Some(TooriRole::Following)
}

pub fn apply_toori_head(chain: &mut NominalChainMatch) {
    if chain.tail == NominalTail::None
        && chain.particles == [ParticleKind::Genitive]
        && !chain.words.iter().any(|word| word.unknown)
    {
        chain.words = vec![NominalWord::plain("다음과", "lex.toori_head")];
        chain.particles.clear();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LexRole {
    SoreNi,
    SoreYoriMo,
    SakiFirst,
    SakiForward,
    KoreKaraSaki,
    MaeTime,
    NanTomo,
    TabiNi,
}

pub fn is_tabi_ni(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && matches!(
            segment.content(tokens),
            [tabi] if tabi.is_lemma(pos::NOUN, "度") && semantic_class::has_sym(tabi.surface.sym(), SemClass::TabiSurface)
        )
        && matches!(segment.function(tokens), [ni] if ni.is_surface(pos::CASE_PARTICLE, "に"))
}

pub fn next_predicate_first<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    from: usize,
) -> Option<&'a Token> {
    scan_next_predicate(tokens, segments, from, SkipAdnominal::No)
}

fn next_predicate_through_adnominals<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    from: usize,
) -> Option<&'a Token> {
    scan_next_predicate(tokens, segments, from, SkipAdnominal::Yes)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum SkipAdnominal {
    No,
    Yes,
}

fn scan_next_predicate<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    from: usize,
    skip_adnominal: SkipAdnominal,
) -> Option<&'a Token> {
    for segment in segments.iter().skip(from).take(4) {
        match segment.kind {
            BunsetsuKind::Predicate => {
                return segment.content(tokens).iter().find(|token| !token.is(pos::PREFIX));
            }
            BunsetsuKind::Nominal | BunsetsuKind::Adverbial => {}
            BunsetsuKind::Independent
                if skip_adnominal == SkipAdnominal::Yes
                    && segment.content(tokens).iter().all(|token| token.is(pos::ADNOMINAL)) => {}
            _ => return None,
        }
    }
    None
}

pub fn at_sentence_start(tokens: &[Token], mut pos: usize) -> bool {
    while pos > 0 {
        let previous = &tokens[pos - 1];
        if previous.is(pos::INTERJECTION)
            || previous.is(pos::CONJUNCTION)
            || previous.is(pos::COMMA)
            || previous.is(pos::BRACKET_OPEN)
            || previous.is_stutter_start()
        {
            pos -= 1;
            continue;
        }
        return previous.is(pos::PERIOD)
            || semantic_class::has_sym(previous.surface.sym(), SemClass::SentenceCloseMark);
    }
    true
}

pub fn at_clause_start(tokens: &[Token], mut pos: usize) -> bool {
    while pos > 0 {
        let previous = &tokens[pos - 1];
        if previous.is(pos::INTERJECTION) || previous.is(pos::CONJUNCTION) {
            pos -= 1;
            continue;
        }
        return previous.is(pos::COMMA) || at_sentence_start(tokens, pos);
    }
    true
}

struct LexSite<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    index: usize,
    segment: &'a Bunsetsu,
    function: &'a [Token],
    previous: Option<&'a Token>,
}

impl LexSite<'_> {
    fn start(&self) -> usize {
        self.segment.span.start
    }

    fn ni_only(&self) -> bool {
        matches!(self.function, [ni] if ni.is_surface(pos::CASE_PARTICLE, "に"))
    }

    fn next_segment(&self) -> Option<&Bunsetsu> {
        self.segments.get(self.index + 1)
    }
}

pub fn lex_role(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<LexRole> {
    let segment = segments.get(index)?;
    if segment.kind != BunsetsuKind::Nominal {
        return None;
    }
    let [word] = segment.content(tokens) else {
        return None;
    };
    let site = LexSite {
        tokens,
        segments,
        index,
        segment,
        function: segment.function(tokens),
        previous: segment.span.start.checked_sub(1).map(|position| &tokens[position]),
    };
    if is_tabi_ni(tokens, segment) {
        return tabi_ni_role(&site);
    }
    if word.is_lemma(pos::PRONOUN, "其れ") && is_yori_mo_function(site.function) {
        return Some(LexRole::SoreYoriMo);
    }
    if word.is_lemma(pos::PRONOUN, "其れ") && site.ni_only() {
        return sore_ni_role(&site);
    }
    if word.is_lemma(pos::NOUN, "先") && site.ni_only() {
        return saki_ni_role(&site);
    }
    if word.is_lemma(pos::NOUN, "先") && site.function.is_empty() {
        return kore_kara_saki_role(&site);
    }
    if word.is_lemma(pos::NOUN, "前") && word.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) {
        return mae_time_role(&site);
    }
    if word.is_lemma(pos::PRONOUN, "何") && is_to_mo_function(site.function) {
        return nan_tomo_role(&site);
    }
    None
}

fn is_yori_mo_function(function: &[Token]) -> bool {
    matches!(function, [yori, mo]
        if yori.is_surface(pos::CASE_PARTICLE, "より") && mo.is_surface(pos::BINDING_PARTICLE, "も"))
}

fn is_to_mo_function(function: &[Token]) -> bool {
    matches!(function, [to, mo]
        if to.is_surface(pos::CASE_PARTICLE, "と") && mo.is_surface(pos::BINDING_PARTICLE, "も"))
}

fn is_adnominal_or_terminal_predicate(token: &Token) -> bool {
    (token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB))
        && (token.form.is(JaForm::Adnominal) || token.form.is(JaForm::Terminal))
}

fn tabi_ni_role(site: &LexSite) -> Option<LexRole> {
    let after_predicate = site.previous.is_some_and(is_adnominal_or_terminal_predicate);
    let after_noun_no = site.previous.is_some_and(|token| token.is_surface(pos::CASE_PARTICLE, "の"))
        && site.index > 0
        && genitive_pair_candidate(site.tokens, site.segments, site.index - 1);
    (after_predicate || after_noun_no).then_some(LexRole::TabiNi)
}

fn comma_segment_follows(site: &LexSite) -> bool {
    site.next_segment().is_some_and(|next| {
        next.kind == BunsetsuKind::Symbol
            && site.tokens.get(next.span.start).is_some_and(|mark| mark.is(pos::COMMA))
    })
}

fn follows_listed_reason(site: &LexSite) -> bool {
    let before = &site.tokens[..site.start()];
    let clause = match before {
        [clause @ .., mark] if mark.is(pos::COMMA) => clause,
        _ => before,
    };
    clause.last().is_some_and(|token| token.is_surface(pos::CONJUNCTIVE_PARTICLE, "し"))
}

fn sore_ni_role(site: &LexSite) -> Option<LexRole> {
    if !at_sentence_start(site.tokens, site.start()) && !follows_listed_reason(site) {
        return None;
    }
    if comma_segment_follows(site) {
        return Some(LexRole::SoreNi);
    }
    match next_predicate_first(site.tokens, site.segments, site.index + 1) {
        Some(head) if takes_sore_ni_as_argument(site, head) => None,
        _ => Some(LexRole::SoreNi),
    }
}

fn argument_intervenes(site: &LexSite) -> bool {
    site.segments
        .iter()
        .skip(site.index + 1)
        .take_while(|segment| segment.kind != BunsetsuKind::Predicate)
        .any(|segment| segment.kind == BunsetsuKind::Nominal)
}

fn minds_it(site: &LexSite) -> bool {
    site.segments.get(site.index + 1).is_some_and(|next| {
        matches!(
            &site.tokens[next.span.start..next.span.end],
            [ki, wo] if ki.is_lemma(pos::NOUN, "気") && wo.is_surface(pos::CASE_PARTICLE, "を")
        )
    })
}

fn takes_sore_ni_as_argument(site: &LexSite, head: &Token) -> bool {
    let adjacent = !argument_intervenes(site);
    if semantic_class::has_sym(head.lemma.sym(), SemClass::SoreNiDativeVerb) || minds_it(site) {
        return true;
    }
    let directly_governed = site.next_segment().is_some_and(|next| next.kind == BunsetsuKind::Predicate)
        && token_may_govern_ni(head);
    directly_governed
        || adjacent
            && (head.is(pos::NOUN) || semantic_class::has_sym(head.lemma.sym(), SemClass::SoreNiLightVerb))
}

fn blocks_saki_ni(token: &Token, from_person: bool) -> bool {
    token.is(pos::PARTICLE)
        && match token.surface.as_ref() {
            "から" => !from_person,
            _ => semantic_class::has_sym(token.surface.sym(), SemClass::NoMadeSurface),
        }
}

fn saki_ni_blocked_before(site: &LexSite) -> bool {
    let from_person = site
        .start()
        .checked_sub(2)
        .is_some_and(|position| super::head::is_personal(&site.tokens[position]));
    site.previous.is_some_and(|token| {
        token.is(pos::ADNOMINAL) || token.is(pos::NOUN) || blocks_saki_ni(token, from_person)
    })
}

fn saki_ni_role(site: &LexSite) -> Option<LexRole> {
    if saki_ni_blocked_before(site) {
        return None;
    }
    let head = next_predicate_through_adnominals(site.tokens, site.segments, site.index + 1)?;
    if head.is_lemma(pos::VERB, "進む") {
        return Some(LexRole::SakiForward);
    }
    let spatial = semantic_class::has_sym(head.lemma.sym(), SemClass::SpatialVerb);
    if head.is(pos::NOUN) || (head.is(pos::VERB) && !spatial) {
        return Some(LexRole::SakiFirst);
    }
    None
}

fn kore_kara_saki_role(site: &LexSite) -> Option<LexRole> {
    let before = site.segments.get(site.index.checked_sub(1)?)?;
    let kore = matches!(before.content(site.tokens), [kore] if kore.is_lemma(pos::PRONOUN, "此れ"));
    let kara = matches!(before.function(site.tokens), [kara] if kara.is_surface(pos::PARTICLE, "から"));
    (kore && kara && before.span.end == site.start()).then_some(LexRole::KoreKaraSaki)
}

fn is_mae_time_function_head(token: &Token) -> bool {
    token.is(pos::PARTICLE) && semantic_class::has_sym(token.surface.sym(), SemClass::NiWaMoKaraNoSurface)
}

fn spatial_verb_follows(site: &LexSite) -> bool {
    next_predicate_first(site.tokens, site.segments, site.index + 1).is_some_and(|head| {
        head.is(pos::VERB) && semantic_class::has_sym(head.lemma.sym(), SemClass::SpatialVerb)
    })
}

fn mae_reads_as_time(site: &LexSite) -> bool {
    let function_first = site.function.first();
    match site.previous {
        Some(token) if token.is_surface(pos::PARTICLE, "の") => false,
        Some(token) if token.is_surface(pos::PARTICLE, "より") => true,
        Some(token)
            if token.is(pos::ADNOMINAL)
                && semantic_class::has_sym(token.surface.sym(), SemClass::SonoAnoSurface) =>
        {
            true
        }
        _ => {
            at_clause_start(site.tokens, site.start())
                && function_first.is_some_and(|token| {
                    semantic_class::has_sym(token.surface.sym(), SemClass::WaNiMoKaraSurface)
                })
        }
    }
}

fn mae_time_role(site: &LexSite) -> Option<LexRole> {
    if !site.function.first().is_none_or(is_mae_time_function_head) || spatial_verb_follows(site) {
        return None;
    }
    mae_reads_as_time(site).then_some(LexRole::MaeTime)
}

fn is_negated_nan_tomo_predicate(tokens: &[Token], next: &Bunsetsu) -> bool {
    match next.content(tokens) {
        [verb] if verb.is_lemma(pos::VERB, "思う") => next.function(tokens).first().is_some_and(|token| {
            token.is(pos::AUX_VERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::NaiNuAuxLemma)
        }),
        [adjective] => adjective.is_lemma_untagged(pos::ADJECTIVE, "無い"),
        _ => false,
    }
}

fn nan_tomo_role(site: &LexSite) -> Option<LexRole> {
    let next = site.next_segment()?;
    if next.kind != BunsetsuKind::Predicate || next.span.start != site.segment.span.end {
        return None;
    }
    is_negated_nan_tomo_predicate(site.tokens, next).then_some(LexRole::NanTomo)
}

const COMPARISON_MARKER_REACH: usize = 3;

pub fn comparative_much_adverb_text(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let [head] = segment.content(tokens) else {
        return None;
    };
    if !segment.function.is_empty() || !head.is(pos::ADVERB) {
        return None;
    }
    let surface = head.surface.as_ref();
    let text = match surface {
        "ずっと_延ばし" => "훨~씬",
        _ if (surface.starts_with('ず')
            && surface.ends_with("っと")
            && surface["ず".len()..surface.len() - "っと".len()].chars().all(|c| c == 'ー'))
            || is_comparative_much_adverb_at(tokens, segment.content.start) =>
        {
            "훨씬"
        }
        _ => return None,
    };
    let reads_comparison = match comparison_marker_before(tokens, segment.span.start)? {
        ComparisonMarker::Yori => true,
        ComparisonMarker::HouGa => {
            is_polarity_adverb(head) || !is_adverbial_noun_head(tokens, segment.span.end)
        }
    };
    reads_comparison.then_some(text)
}

pub fn follows_comparison_marker(tokens: &[Token], start: usize) -> bool {
    comparison_marker_before(tokens, start).is_some()
}

#[derive(Clone, Copy)]
enum ComparisonMarker {
    Yori,
    HouGa,
}

fn comparison_marker_before(tokens: &[Token], start: usize) -> Option<ComparisonMarker> {
    let mut at = start;
    for _ in 0..COMPARISON_MARKER_REACH {
        at = at.checked_sub(1)?;
        if let Some(marker) = comparison_marker_at(tokens, at) {
            return Some(marker);
        }
        let token = &tokens[at];
        if !(token.is_surface(pos::BINDING_PARTICLE, "も") || token.is(pos::COMMA)) {
            return None;
        }
    }
    None
}

fn comparison_marker_at(tokens: &[Token], at: usize) -> Option<ComparisonMarker> {
    let token = &tokens[at];
    if token.surface.as_ref() == "より"
        && (token.is(pos::PARTICLE) || token.is_lemma(pos::VERB, "因る"))
    {
        return Some(ComparisonMarker::Yori);
    }
    let hou_ga = token.is_surface(pos::CASE_PARTICLE, "が")
        && at.checked_sub(1).is_some_and(|before| is_hou_reading_noun(tokens, before));
    hou_ga.then_some(ComparisonMarker::HouGa)
}

pub fn ikura_adverb_text(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let span = &tokens[segment.span.start..segment.span.end];
    let first = span.first()?;
    if !(first.is(pos::ADVERB) && first.lemma_untagged() == "幾ら") {
        return None;
    }
    let (rule_choice, rule) = ikura_rule_choice(span)?;
    let chosen = decision::settle(
        DecisionPoint::Ikura,
        segment.span.start,
        segment.span.end,
        rule_choice,
        rule,
    );
    match chosen {
        decision::IKURA_AAMURI_GEURAEDO => Some("아무리 그래도"),
        decision::IKURA_AMURI => Some("아무리"),
        decision::IKURA_EOLMA if first.lemma.as_str().ends_with(IKURA_AMURI_TAG) => Some("얼마"),
        _ => None,
    }
}

fn ikura_rule_choice(span: &[Token]) -> Option<(&'static str, &'static str)> {
    if span.len() == 5 {
        let joined = joined_surface(span);
        return (joined =="いくらなんでも")
            .then_some((decision::IKURA_AAMURI_GEURAEDO, "ikura_nan_demo"));
    }
    let [only] = span else {
        return None;
    };
    Some(if only.lemma.as_str().ends_with(IKURA_AMURI_TAG) {
        (decision::IKURA_AMURI, "concessive_tag")
    } else {
        (decision::IKURA_EOLMA, "dictionary")
    })
}

pub fn dou_ka_adverb_text(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let span = &tokens[segment.span.start..segment.span.end];
    let [dou, ka, particle @ ..] = span else {
        return None;
    };
    if !dou.is_lemma(pos::ADVERB, "どう") || !ka.is_surface(pos::ADVERBIAL_PARTICLE, "か") {
        return None;
    }
    if !particle.is_empty() {
        return None;
    }
    let rest = &tokens[segment.span.end..];
    let end = rest.iter().position(|t| t.is(pos::PERIOD)).unwrap_or(rest.len());
    rest[..end]
        .iter()
        .any(|t| {
            semantic_class::has_sym(t.lemma.sym(), SemClass::NegaiVerbLemma)
                || semantic_class::has_sym(t.surface.sym(), SemClass::NegaiRequestSurface)
        })
        .then_some("부디")
}

pub fn dou_kana_question_text(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<&'static str> {
    let [dou, ka, na] = &tokens[segment.span.start..segment.span.end] else {
        return None;
    };
    if !dou.is_lemma(pos::ADVERB, "どう")
        || !ka.is(pos::PARTICLE)
        || ka.lemma.as_ref() != "か"
        || !na.is(pos::FINAL_PARTICLE)
        || na.lemma.as_ref() != "な"
    {
        return None;
    }
    origins
        .token_after(tokens, segment.span.end)
        .is_some_and(|next| next.is(pos::PERIOD) && next.is_question_mark())
        .then_some("어때")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DouKaSuruRole {
    Event { honorific: bool },
    Strange,
}

pub fn dou_ka_suru_role(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
) -> Option<DouKaSuruRole> {
    let adverb_index = match segments.get(index)?.kind {
        BunsetsuKind::Adverbial => index,
        BunsetsuKind::Predicate => index.checked_sub(1)?,
        _ => return None,
    };
    let adverb = segments.get(adverb_index)?;
    let verb = segments.get(adverb_index + 1)?;
    if adverb.kind != BunsetsuKind::Adverbial
        || verb.kind != BunsetsuKind::Predicate
        || verb.merged_from.is_some()
        || dou_ka_adverb_text(tokens, adverb).is_some()
    {
        return None;
    }
    let [dou, ka] = &tokens[adverb.span.start..adverb.span.end] else {
        return None;
    };
    if !dou.is_lemma(pos::ADVERB, "どう") || !ka.is_surface(pos::ADVERBIAL_PARTICLE, "か") {
        return None;
    }
    let [suru] = verb.content(tokens) else {
        return None;
    };
    let honorific_verb = semantic_class::has_sym(suru.lemma.sym(), SemClass::HonorificSuruVerb);
    if suru.lemma.as_ref() != "為る" && !honorific_verb {
        return None;
    }
    let function = verb.function(tokens);
    let is_ta = |token: &Token| token.is_ta_aux();
    if super::predicate_chain::progressive_prefix_len(function, 0).is_some() {
        return Some(DouKaSuruRole::Strange);
    }
    let (honorific, rest) = match function {
        [passive, rest @ ..]
            if passive.is_passive_aux() =>
        {
            (true, rest)
        }
        _ => (honorific_verb, function),
    };
    let rest = match rest {
        [masu, rest @ ..] if masu.is_masu() => rest,
        _ => rest,
    };
    match rest {
        [ta, ..] if is_ta(ta) => Some(DouKaSuruRole::Event { honorific }),
        _ => None,
    }
}

pub fn dou_ka_suru_event_function(function: &[Token]) -> Vec<Token> {
    let mut kept = Vec::with_capacity(function.len());
    let mut seen_ta = false;
    for (position, token) in function.iter().enumerate() {
        let is_passive = position == 0
            && token.is_passive_aux();
        if is_passive || (!seen_ta && token.is_ta_aux()) {
            seen_ta |= !is_passive;
            continue;
        }
        kept.push(token.clone());
    }
    kept
}

pub fn apply_number_amari(
    tokens: &[Token],
    segment: &Bunsetsu,
    chain: &mut NominalChainMatch,
) {
    let after_number = segment.content(tokens).windows(2).any(|pair| {
        (pair[1].is(pos::NOUN) || pair[1].is(pos::SUFFIX))
            && pair[1].lemma.as_ref() == "余り"
            && (pair[0].is(pos::NOUN_NUMERAL)
                || pair[0].is(pos::SUFFIX_NOMINAL_COUNTER)
                || pair[0].is(pos::NOUN_COMMON_COUNTER_CAPABLE))
    });
    if !after_number {
        return;
    }
    let Some(position) = chain.words.iter().position(|word| word.is_untouched(&["余り"])) else {
        return;
    };
    let Some(previous) = position.checked_sub(1) else {
        return;
    };
    let text = chain.words[previous].korean.clone();
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return;
    }
    let (number, unit) = text.split_at(digits);
    let text = if unit.is_empty() { format!("{number}여") } else { format!("{number}여 {unit}") };
    chain.words[previous].set_text(text);
    chain.words.remove(position);
}

pub fn apply_lex_role(chain: &mut NominalChainMatch, role: LexRole) {
    if chain.tail != NominalTail::None || chain.words.iter().any(|word| word.unknown) {
        return;
    }
    let fixed = |text: &str, rule: &'static str, chain: &mut NominalChainMatch| {
        chain.words = vec![NominalWord::plain(text, rule)];
        chain.particles.clear();
    };
    match role {
        LexRole::SoreNi => fixed("게다가", "lex.sore_ni", chain),
        LexRole::SoreYoriMo => fixed("그것보다", "lex.sore_yori_mo", chain),
        LexRole::SakiFirst => fixed("먼저", "lex.saki_ni", chain),
        LexRole::SakiForward => fixed("앞으로", "lex.saki_ni", chain),
        LexRole::KoreKaraSaki => fixed("앞으로", "lex.kore_kara_saki", chain),
        LexRole::NanTomo => {
            fixed("아무렇지도", "lex.nan_tomo", chain);
            chain.words[0].kind = WordKind::NanTomo;
        }
        LexRole::TabiNi => fixed("때마다", "lex.tabi_ni", chain),
        LexRole::MaeTime => {
            if let [word] = chain.words.as_mut_slice()
                && word.is_untouched(&["前"])
            {
                word.set_text("전");
                word.relabel("lex.mae_time");
                match chain.particles.as_slice() {
                    [ParticleKind::Topic] => chain.particles = vec![ParticleKind::TopicIn],
                    [ParticleKind::Additive] => chain.particles = vec![ParticleKind::AlsoIn],
                    _ => {}
                }
            }
        }
    }
}

fn apply_toori_predicate_stem(chain: &mut NominalChainMatch, role: TooriRole) -> bool {
    let TooriRole::Demonstrative(demo) = role else {
        return false;
    };
    let korean = demo.korean();
    let NominalTail::Predicate(stem, _) = &mut chain.tail else {
        return false;
    };
    let Some(rest) = stem.text.strip_prefix("대로") else {
        return false;
    };
    stem.text = format!("{korean}{rest}");
    true
}

fn apply_toori_word_prefix(word: &mut NominalWord, role: TooriRole) -> bool {
    let TooriRole::Demonstrative(demo) = role else {
        return false;
    };
    let korean = demo.korean();
    let Some(rest) = word.korean.strip_prefix("대로") else {
        return false;
    };
    let text = format!("{korean}{rest}");
    word.set_text(text);
    true
}

pub fn apply_toori(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
    role: TooriRole,
) -> bool {
    let content = bunsetsu.content(tokens);
    let Some(position) = content.iter().position(is_toori_token) else {
        return false;
    };
    if chain.words.is_empty() {
        return apply_toori_predicate_stem(chain, role);
    }
    if chain.words.len() != content.len() {
        return false;
    }
    if !chain.words[position].is_untouched(&["通り"]) {
        return position == 0 && apply_toori_word_prefix(&mut chain.words[0], role);
    }
    let function = bunsetsu.function(tokens);
    let ni_only = matches!(function, [ni] if ni.is_ni_case_or_copula());
    match role {
        TooriRole::Street => chain.words[position].set_text("거리"),
        TooriRole::As | TooriRole::Demonstrative(_) => {
            if position > 0 {
                chain.words[position - 1].push_text("대로");
                chain.words.remove(position);
            } else if let TooriRole::Demonstrative(demo) = role {
                chain.words[0].set_text(demo.korean());
            } else {
                chain.words[0].set_text("대로");
            }
            let de_only = matches!(function, [de] if is_closing_de(tokens, bunsetsu, de))
                && position + 1 == content.len()
                && (position == 0 || toori_as_head(&content[..position]))
                && matches!(role, TooriRole::As | TooriRole::Demonstrative(TooriDemo::Sore));
            if ni_only || de_only {
                chain.particles.clear();
                if de_only {
                    chain.tail = NominalTail::None;
                }
            }
        }
        TooriRole::Following => {
            if ni_only || (function.is_empty() && chain.tail == NominalTail::None) {
                chain.words[0].set_text("같이");
                chain.particles.clear();
            } else if let NominalTail::Copula(inflection) = chain.tail.clone()
                && chain.particles.is_empty()
            {
                chain.words.clear();
                chain.tail =
                    NominalTail::Predicate(Stem::lexical("같", PredKind::Descriptive), inflection);
            }
        }
    }
    true
}

fn is_closing_de(tokens: &[Token], bunsetsu: &Bunsetsu, de: &Token) -> bool {
    de.surface.as_ref() == "で"
        && (de.is(pos::CASE_PARTICLE) || de.is_da_aux())
        && !tokens.get(bunsetsu.function.end).is_some_and(|next| next.is(pos::PARTICLE))
}

fn toori_as_head(before: &[Token]) -> bool {
    let joined = joined_surface(before);
    semantic_class::ends_with_class(&joined, SemClass::ToriAsHead)
}

const ON_THE_OCCASION_GLOSS: &str = "김에";
const AS_IS_GLOSS: &str = "대로";

fn carries_case_already(korean: &str) -> bool {
    korean.ends_with(ON_THE_OCCASION_GLOSS)
        || korean.strip_suffix(AS_IS_GLOSS).is_some_and(|stem| !stem.is_empty())
}

pub fn drop_toori_compound_particle(tokens: &[Token], bunsetsu: &Bunsetsu, chain: &mut NominalChainMatch) {
    let content = bunsetsu.content(tokens);
    let function = bunsetsu.function(tokens);
    let [particle] = function else {
        return;
    };
    let is_ni = particle.is_ni_case_or_copula();
    let is_de = is_closing_de(tokens, bunsetsu, particle);
    if is_ni
        && content.last().is_some_and(|last| {
            last.is(pos::NOUN) && semantic_class::has_sym(last.surface.sym(), SemClass::MamaNoun)
        })
        && tokens.get(bunsetsu.function.end).is_some_and(|next| {
            next.is_lemma(pos::VERB_NON_INDEPENDENT, "為る") || next.is_lemma(pos::VERB_NON_INDEPENDENT, "成る")
        })
        && chain.tail == NominalTail::None
        && chain.words.last().is_some_and(|last| last.korean.ends_with("대로") || last.korean.ends_with("채로"))
    {
        chain.particles.clear();
        return;
    }
    if !(is_ni || is_de) || content.iter().any(|t| t.is(pos::NOUN_PROPER)) {
        return;
    }
    let Some(last) = chain.words.last() else {
        return;
    };
    let toori_closes = content.last().is_some_and(is_toori_token);
    let compound_head =
        content.len() >= 2 && toori_closes && toori_as_head(&content[..content.len() - 1]);
    let gloss_is_adverbial = (compound_head && last.korean.ends_with(AS_IS_GLOSS))
        || (carries_case_already(&last.korean) && (is_ni || toori_closes));
    if !gloss_is_adverbial {
        return;
    }
    chain.particles.clear();
    let ni_copula = matches!(
        &chain.tail,
        NominalTail::Copula(inflection) if super::content::is_affirmative_ni_form(inflection)
    );
    if is_de || ni_copula {
        chain.tail = NominalTail::None;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KiIdiom {
    Bothers,
    Mind,
    MindPast,
    Care,
    Take,
    Feel,
    Wake,
    Notice,
    Like,
    Careful,
    Worry,
    Settle,
    Click,
    Faint,
    Think,
    Seem,
}

impl KiIdiom {
    pub fn predicate_dictionary_form(self) -> &'static str {
        match self {
            KiIdiom::Bothers => "쓰이다",
            KiIdiom::Mind | KiIdiom::MindPast | KiIdiom::Feel | KiIdiom::Think => "들다",
            KiIdiom::Seem => "같다",
            KiIdiom::Care => "쓰다",
            KiIdiom::Take => "받아들이다",
            KiIdiom::Wake => "차리다",
            KiIdiom::Notice => "알아차리다",
            KiIdiom::Like => "들다",
            KiIdiom::Careful => "조심하다",
            KiIdiom::Worry => "쓰다",
            KiIdiom::Settle => "풀리다",
            KiIdiom::Click => "맞다",
            KiIdiom::Faint => "잃다",
        }
    }
}

const ADNOMINAL_CLAUSE_SUBJECT: &str = "の";

fn ki_case_hidden_by_focus(verb_lemma: &str) -> Option<&'static str> {
    match verb_lemma {
        "為る" | "済む" | "合う" | "付く" => Some("が"),
        "使う" | "付ける" => Some("を"),
        _ => None,
    }
}

fn ki_verb_index(tokens: &[Token], ki: usize) -> usize {
    let after_first_particle = ki + 2;
    let focus_follows = tokens.get(after_first_particle).is_some_and(is_focus_particle);
    let is_focus_alone = tokens.get(ki + 1).is_some_and(is_focus_particle);
    after_first_particle + usize::from(focus_follows && !is_focus_alone)
}

fn names_what_is_noticed(tokens: &[Token], ki: usize) -> bool {
    let [.., noun, particle] = &tokens[..ki] else {
        return false;
    };
    let is_notice_case =
        particle.is(pos::CASE_PARTICLE) && matches!(particle.surface.as_ref(), "に" | "を");
    is_notice_case && !noun.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
}

const DENIAL_REACH: usize = 2;

fn is_denied_after(tokens: &[Token], verb_index: usize) -> bool {
    tokens
        .iter()
        .skip(verb_index + 1)
        .take(DENIAL_REACH)
        .any(|token| ["ない", "ぬ", "ず"].contains(&token.lemma.as_ref()))
}

fn ki_feeling(modifying: &[Token], is_denied: bool) -> KiIdiom {
    let Some((last, before)) = modifying.split_last() else {
        return KiIdiom::Feel;
    };
    let is_class = |token: &Token, class| semantic_class::has_sym(token.lemma.sym(), class);
    let is_quoting = last.is_lemma(pos::VERB, "言う")
        || last.is_lemma_untagged(pos::AUX_VERB, "つう")
        || last.is_surface(pos::ADVERBIAL_PARTICLE, "って");
    if is_quoting || is_class(last, SemClass::KiDemonstrativeLemma) {
        return KiIdiom::Think;
    }
    if last.is_da_aux() && last.surface.as_ref() == "な" {
        return match before.last() {
            Some(stem) if is_class(stem, SemClass::KiMoodModifierLemma) => KiIdiom::Feel,
            Some(stem) if stem.is(pos::ADJECTIVAL_NOUN_AUX_STEM) => {
                if is_class(stem, SemClass::KiLikenessStemLemma) {
                    KiIdiom::Think
                } else {
                    KiIdiom::Feel
                }
            }
            _ => KiIdiom::Seem,
        };
    }
    if is_class(last, SemClass::KiMoodModifierLemma) {
        let is_judgement = !is_denied
            && is_class(last, SemClass::KiWeighedModifierLemma)
            && before.last().is_some_and(|token| token.is(pos::PARTICLE));
        return if is_judgement { KiIdiom::Seem } else { KiIdiom::Feel };
    }
    let is_i_adnominal = last.is(pos::ADNOMINAL) && last.surface.ends_with('い');
    let is_predicate = last.is(pos::ADJECTIVE) || last.is(pos::AUX_VERB) || last.is(pos::VERB);
    if is_i_adnominal || (is_predicate && last.form.is(JaForm::Adnominal)) {
        KiIdiom::Seem
    } else {
        KiIdiom::Feel
    }
}

fn evokes_a_mind(tokens: &[Token], ki: usize, verb_index: usize) -> bool {
    let modified = ki
        .checked_sub(1)
        .and_then(|index| tokens.get(index))
        .is_some_and(|previous| previous.is(pos::ADNOMINAL) || previous.form.is(JaForm::Adnominal));
    modified && tokens.get(verb_index + 1).is_some_and(Token::is_causative_aux)
}

fn ki_idiom_at(tokens: &[Token], ki: usize) -> Option<KiIdiom> {
    let noun = tokens.get(ki)?;
    let particle = tokens.get(ki + 1)?;
    let verb_index = ki_verb_index(tokens, ki);
    let verb = tokens.get(verb_index)?;
    let is_copula_ni = particle.is_da_aux() && particle.surface.as_ref() == "に";
    if !verb.is(pos::VERB) {
        return None;
    }
    let verb_lemma = verb.lemma_before_choice();
    let case = if particle.is_surface(pos::CASE_PARTICLE, ADNOMINAL_CLAUSE_SUBJECT) {
        "が"
    } else if particle.is(pos::CASE_PARTICLE) || is_copula_ni {
        particle.surface.as_ref()
    } else if is_focus_particle(particle) {
        ki_case_hidden_by_focus(verb_lemma)?
    } else {
        return None;
    };
    let is_ki = !is_copula_ni && noun.is_lemma(pos::NOUN, "気");
    let is_honki = noun.is_lemma(pos::NOUN, "本気");
    match (case, verb_lemma) {
        ("に", "成る") if is_ki => {
            let previous = ki.checked_sub(1).and_then(|index| tokens.get(index));
            match previous {
                Some(previous) if previous.is(pos::ADNOMINAL) => None,
                Some(previous)
                    if (previous.is(pos::VERB) || previous.is(pos::AUX_VERB))
                        && previous.form.is(JaForm::Adnominal) =>
                {
                    Some(if previous.is_ta_aux() {
                        KiIdiom::MindPast
                    } else {
                        KiIdiom::Mind
                    })
                }
                _ => Some(KiIdiom::Bothers),
            }
        }
        ("に", "為る") if is_ki && evokes_a_mind(tokens, ki, verb_index) => Some(KiIdiom::Mind),
        ("に", "為る" | "出来る") if is_ki => Some(KiIdiom::Care),
        ("に", "為る" | "出来る") if is_honki => Some(KiIdiom::Take),
        ("が", "為る") if is_ki => Some(ki_feeling(&tokens[..ki], is_denied_after(tokens, verb_index))),
        ("が", "付く") if is_ki => {
            let is_condition = tokens.get(verb_index + 1).is_some_and(|next| {
                (next.is_lemma(pos::AUX_VERB, "たら") && next.form.is(JaForm::Conditional))
                    || next.is_surface(pos::CONJUNCTIVE_PARTICLE, "と")
                    || next.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
            });
            let wake = match decision::forced(DecisionPoint::KiTsuku) {
                Some(forced) => forced == decision::KI_CHARIDA,
                None => is_condition && !names_what_is_noticed(tokens, ki),
            };
            Some(if wake { KiIdiom::Wake } else { KiIdiom::Notice })
        }
        ("に", "入る") if is_ki => {
            let previous = ki.checked_sub(1).and_then(|index| tokens.get(index));
            match previous {
                Some(previous) if previous.is(pos::ADNOMINAL) => None,
                _ => Some(KiIdiom::Like),
            }
        }
        ("を", "付ける") if is_ki => Some(KiIdiom::Careful),
        ("が", "付ける") if is_ki => Some(KiIdiom::Notice),
        ("を", "使う") if is_ki => Some(KiIdiom::Worry),
        ("が", "済む") if is_ki => Some(KiIdiom::Settle),
        ("が", "合う") if is_ki => Some(KiIdiom::Click),
        ("を", "失う") if is_ki => Some(KiIdiom::Faint),
        _ => None,
    }
}

pub fn ki_idiom_of_nominal(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<KiIdiom> {
    let ki = bunsetsu.content.end.checked_sub(1)?;
    let ends_before_verb = ki_verb_index(tokens, ki) == bunsetsu.span.end;
    if bunsetsu.kind != BunsetsuKind::Nominal || !ends_before_verb {
        return None;
    }
    ki_idiom_at(tokens, ki)
}

pub fn ki_idiom_of_predicate(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<KiIdiom> {
    let is_bare_verb = match bunsetsu.content(tokens) {
        [_] => true,
        [verb, nasaru] => crate::transfer::bunsetsu::is_nasaru_after_renyou(verb, nasaru),
        [verb, nai, sugiru] => crate::transfer::bunsetsu::merges_nai_sugiru(verb, nai, Some(sugiru)),
        _ => false,
    };
    if !is_bare_verb {
        return None;
    }
    let verb = bunsetsu.content.start;
    [2, 3].into_iter().find_map(|distance| {
        let ki = verb.checked_sub(distance)?;
        (ki_verb_index(tokens, ki) == verb).then(|| ki_idiom_at(tokens, ki)).flatten()
    })
}

pub fn apply_ki_idiom(chain: &mut NominalChainMatch, idiom: KiIdiom) {
    let (written, focus_after_case) = match chain.particles.as_slice() {
        &[written] => (written, None),
        &[case, focus] => (case, Some(focus)),
        _ => return,
    };
    if chain.words.is_empty() || chain.tail != NominalTail::None {
        return;
    }
    let (korean, particles) = match idiom {
        KiIdiom::Bothers | KiIdiom::Care => ("신경", Vec::new()),
        KiIdiom::Mind => ("마음", vec![ParticleKind::Subject]),
        KiIdiom::MindPast => ("기분", vec![ParticleKind::Subject]),
        KiIdiom::Take => ("진심으로", Vec::new()),
        KiIdiom::Feel => ("기분", vec![ParticleKind::Subject]),
        KiIdiom::Think => ("생각", vec![ParticleKind::Subject]),
        KiIdiom::Seem => ("것", Vec::new()),
        KiIdiom::Wake | KiIdiom::Faint => ("정신", vec![ParticleKind::Object]),
        KiIdiom::Like => ("마음", vec![ParticleKind::Dative { personal: false }]),
        KiIdiom::Careful | KiIdiom::Notice => {
            chain.words.pop();
            chain.particles.clear();
            return;
        }
        KiIdiom::Worry => ("신경", vec![ParticleKind::Object]),
        KiIdiom::Settle | KiIdiom::Click => ("마음", vec![ParticleKind::Subject]),
    };
    if let Some(word) = chain.words.last_mut() {
        word.set_text(korean);
        word.relabel("lex.ki_idiom");
    }
    if let Some(focus) = focus_after_case {
        chain.particles = with_focus_after_case(idiom, particles, focus);
        return;
    }
    chain.particles = match written {
        ParticleKind::TopicIn | ParticleKind::AlsoIn if idiom == KiIdiom::Like => vec![written],
        ParticleKind::Topic if idiom == KiIdiom::Seem => particles,
        ParticleKind::TopicIn => vec![ParticleKind::Topic],
        ParticleKind::AlsoIn => vec![ParticleKind::Additive],
        ParticleKind::Subject
        | ParticleKind::Object
        | ParticleKind::Dative { .. }
        | ParticleKind::Instrumental
        | ParticleKind::Genitive
        | ParticleKind::Complement
        | ParticleKind::Direction
        | ParticleKind::Locative
        | ParticleKind::Adverbial => particles,
        focus => vec![focus],
    };
}

fn with_focus_after_case(
    idiom: KiIdiom,
    idiom_particles: Vec<ParticleKind>,
    focus: ParticleKind,
) -> Vec<ParticleKind> {
    if idiom == KiIdiom::Like {
        [idiom_particles, vec![focus]].concat()
    } else {
        vec![focus]
    }
}

fn negates_existence_at(tokens: &[Token], index: usize) -> bool {
    match tokens.get(index..) {
        Some([nai, ..]) if nai.is_lemma_untagged(pos::ADJECTIVE, "無い") => true,
        Some([exist, mase, n, ..]) => exist.is_exist_verb() && mase.is_masu_mase() && n.is_zu_n(),
        _ => false,
    }
}

pub fn apply_shikata_ga_nai(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
) {
    let ([noun], [ga]) = (bunsetsu.content(tokens), bunsetsu.function(tokens)) else {
        return;
    };
    let is_idiom_noun = (noun.is_lemma(pos::NOUN, "仕様")
        && semantic_class::has_sym(noun.surface.sym(), SemClass::ShouyouNoun))
        || noun.is_lemma(pos::NOUN, "仕方");
    if !is_idiom_noun
        || !ga.is_surface(pos::CASE_PARTICLE, "が")
        || !negates_existence_at(tokens, bunsetsu.span.end)
        || chain.words.len() != 1
        || chain.tail != NominalTail::None
    {
        return;
    }
    chain.words[0].set_text("어쩔 수");
    chain.words[0].relabel("lex.shikata_ga_nai");
    chain.particles.clear();
}
