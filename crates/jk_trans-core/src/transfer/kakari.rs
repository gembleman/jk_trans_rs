use std::ops::Range;
use crate::ja_form::JaForm;
use crate::semantic_class::{self, SemClass};
use crate::token::{pos, Token};
use super::bunsetsu::{Bunsetsu, BunsetsuKind};
use super::dependency;
use super::grammar::predicate_chain::quote_verb_licenses_remote_copula;

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
pub enum Level {
    #[strum(serialize = "Rel")]
    Relative,
    A,
    B,
    C,
    D,
}

impl Level {
    fn rank(self) -> u8 {
        match self {
            Level::Relative | Level::A => 0,
            Level::B => 1,
            Level::C => 2,
            Level::D => 3,
        }
    }

    fn above(self) -> Level {
        match self {
            Level::Relative | Level::A => Level::B,
            Level::B => Level::C,
            Level::C | Level::D => Level::D,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Link {
    Adnominal,
    Adverbial(Level),
    Final,
    None,
}

#[derive(Clone, Copy, Debug)]
pub struct KakariNode {
    pub head: Option<usize>,
    pub link: Link,
    pub level: Option<Level>,
}

#[derive(Default)]
pub struct KakariTree {
    nodes: Vec<KakariNode>,
}

impl KakariTree {
    pub fn build(tokens: &[Token], segments: &[Bunsetsu], adnominal: &[Option<usize>]) -> Self {
        let inside = tag_interiors(tokens, segments);
        let shapes: Vec<Shape> = (0..segments.len())
            .map(|index| shape_of(tokens, segments, &inside, index))
            .collect();
        let commas = comma_segments(tokens, segments);
        let adnominal = redirect_genitive_subjects(tokens, segments, &shapes, adnominal);
        let mut heads = vec![None; segments.len()];
        for sentence in sentence_ranges(tokens, segments, &shapes) {
            link_sentence(&sentence, &shapes, &adnominal, &commas, &mut heads);
        }
        let nodes = shapes
            .iter()
            .zip(&heads)
            .map(|(shape, &head)| KakariNode { head, link: shape.link, level: shape.level })
            .collect();
        KakariTree { nodes }
    }

    pub fn head(&self, index: usize) -> Option<usize> {
        self.nodes.get(index).and_then(|node| node.head)
    }

    pub fn link(&self, index: usize) -> Option<Link> {
        self.nodes.get(index).map(|node| node.link)
    }

    pub fn dependents(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        (0..index.min(self.nodes.len())).rev().filter(move |&dependent| self.head(dependent) == Some(index))
    }

    pub fn trace_suffix(&self, index: usize) -> String {
        let Some(node) = self.nodes.get(index) else {
            return String::new();
        };
        let head = node.head.map_or_else(|| "-".to_string(), |head| head.to_string());
        let level = node.level.map_or("-", <&str>::from);
        let link = match node.link {
            Link::Adnominal => "Adn".to_string(),
            Link::Adverbial(reach) => format!("Adv:{}", <&str>::from(reach)),
            Link::Final => "Final".to_string(),
            Link::None => "None".to_string(),
        };
        format!("i={index} h={head} L={level} k={link}")
    }
}

pub struct TracedSegments<'a> {
    pub segments: &'a [Bunsetsu],
    pub tree: &'a KakariTree,
}

#[derive(Clone, Copy)]
struct Shape {
    link: Link,
    level: Option<Level>,
    suspended: bool,
    attributive_adjective: bool,
    verb_only_argument: bool,
}

const TRANSPARENT: Shape = Shape {
    link: Link::None,
    level: None,
    suspended: false,
    attributive_adjective: false,
    verb_only_argument: false,
};

struct Tail<'a> {
    last: &'a Token,
    before: Option<&'a Token>,
    quoted: bool,
    final_particle: bool,
    adverbial_particle: bool,
    binding_particle: bool,
    nominal_argument: bool,
}

#[derive(Clone, Copy)]
struct Surroundings {
    closes: bool,
    quoted: bool,
    followed_by_comma: bool,
}

#[derive(Clone, Copy)]
struct Linkage {
    link: Link,
    level: Option<Level>,
    suspended: bool,
}

fn is_transparent(segment: &Bunsetsu) -> bool {
    segment.event().is_some()
        || segment.kind == BunsetsuKind::Symbol
        || (segment.kind == BunsetsuKind::Independent && segment.content.is_empty())
}

const TAG_OPEN: char = '<';
const TAG_CLOSE: char = '>';

fn has_symbol_mark(tokens: &[Token], segment: &Bunsetsu, mark: char) -> bool {
    segment.kind == BunsetsuKind::Symbol
        && tokens[segment.span.start..segment.span.end]
            .iter()
            .any(|token| token.surface.contains(mark))
}

fn is_sentence_break(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Symbol
        && tokens[segment.span.start..segment.span.end]
            .iter()
            .any(|token| token.is_sentence_break_mark() || token.surface.contains(TAG_OPEN))
}

fn is_comma_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Symbol
        && tokens[segment.span.start..segment.span.end].iter().any(|token| token.is(pos::COMMA))
}

fn comma_segments(tokens: &[Token], segments: &[Bunsetsu]) -> Vec<bool> {
    segments.iter().map(|segment| is_comma_segment(tokens, segment)).collect()
}

fn tag_interiors(tokens: &[Token], segments: &[Bunsetsu]) -> Vec<bool> {
    let mut inside = vec![false; segments.len()];
    let mut open = None;
    for (index, segment) in segments.iter().enumerate() {
        if has_symbol_mark(tokens, segment, TAG_CLOSE) {
            if let Some(start) = open.take() {
                inside[start + 1..index].fill(true);
            }
        } else if has_symbol_mark(tokens, segment, TAG_OPEN) {
            open = Some(index);
        } else if is_sentence_break(tokens, segment) {
            open = None;
        }
    }
    inside
}

fn is_quote_particle(token: &Token) -> bool {
    token.is_surface(pos::CASE_PARTICLE, "と") || token.is_surface(pos::PARTICLE, "って")
}

fn opens_with_quote(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.span.start < segment.span.end && is_quote_particle(&tokens[segment.span.start])
}

fn next_real(segments: &[Bunsetsu], index: usize) -> Option<&Bunsetsu> {
    segments[index + 1..].iter().find(|segment| segment.event().is_none())
}

fn closes_sentence(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    next_real(segments, index).is_none_or(|next| is_sentence_break(tokens, next))
}

fn segments_past_commas<'a>(
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    index: usize,
) -> impl Iterator<Item = &'a Bunsetsu> {
    segments[index + 1..].iter().filter(move |segment| !is_comma_segment(tokens, segment))
}

fn quote_opens_after(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    segments_past_commas(tokens, segments, index)
        .find(|segment| segment.event().is_none())
        .is_some_and(|next| opens_with_quote(tokens, next))
}

fn is_copula_connective_to(body: &[Token]) -> bool {
    let [.., da, to] = body else {
        return false;
    };
    da.is_da_or_desu_aux() && to.is_surface(pos::CONJUNCTIVE_PARTICLE, "と")
}

fn strip_final_particles(tokens: &[Token]) -> &[Token] {
    let kept = tokens.iter().rposition(|token| !token.is(pos::FINAL_PARTICLE));
    &tokens[..kept.map_or(0, |last| last + 1)]
}

fn closes_own_quote(tokens: &[Token], segment: &Bunsetsu) -> bool {
    strip_final_particles(&tokens[segment.span.start..segment.span.end])
        .last()
        .is_some_and(is_quote_particle)
}

pub fn quote_verb_follows(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    for segment in segments_past_commas(tokens, segments, index) {
        match segment.kind {
            BunsetsuKind::Predicate => {
                return quote_verb_licenses_remote_copula(
                    segment.content(tokens),
                    segment.function(tokens),
                );
            }
            BunsetsuKind::Nominal | BunsetsuKind::Adverbial => {
                if closes_own_quote(tokens, segment) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    false
}

fn tail_of<'a>(tokens: &'a [Token], segment: &Bunsetsu, quote_follows: bool) -> Option<Tail<'a>> {
    let whole = &tokens[segment.span.start..segment.span.end];
    let mut body = strip_final_particles(whole);
    let final_particle = body.len() < whole.len();
    let ends_in_quote = |body: &[Token]| {
        body.len() > 1
            && (body.last().is_some_and(is_quote_particle)
                || (quote_follows && is_copula_connective_to(body)))
    };
    let mut adverbial_particle = false;
    let mut binding_particle = false;
    if !ends_in_quote(body)
        && body.len() > 1
        && body.last().is_some_and(|token| token.is(pos::BINDING_PARTICLE) || token.is(pos::ADVERBIAL_PARTICLE))
    {
        adverbial_particle = body.last().is_some_and(|token| token.is(pos::ADVERBIAL_PARTICLE));
        binding_particle = body.last().is_some_and(|token| token.is(pos::BINDING_PARTICLE));
        body = &body[..body.len() - 1];
    }
    if binding_particle
        && body.len() > 1
        && body.last().is_some_and(|token| token.is(pos::ADVERBIAL_PARTICLE))
    {
        adverbial_particle = true;
        body = &body[..body.len() - 1];
    }
    let quoted = ends_in_quote(body);
    if quoted {
        body = &body[..body.len() - 1];
    }
    let last = body.last()?;
    let before = body.len().checked_sub(2).map(|at| &body[at]);
    let nominal_argument = ends_nominal_argument(last);
    Some(Tail {
        last,
        before,
        quoted,
        final_particle,
        adverbial_particle,
        binding_particle,
        nominal_argument,
    })
}

fn ends_nominal_argument(last: &Token) -> bool {
    last.is(pos::NOMINALIZING_PARTICLE) || last.is(pos::CASE_PARTICLE)
}

fn is_linking_ni(tail: &Tail) -> bool {
    tail.last.is_surface(pos::CASE_PARTICLE, "に")
        && tail.before.is_some_and(|before| {
            semantic_class::has_base(&before.lemma, SemClass::KakariLinkingNiLemma)
        })
}

fn is_continuative_copula(tail: &Tail) -> bool {
    let last = tail.last;
    if !last.is_da_or_desu_aux() || !last.form.is(JaForm::Continuative) {
        return false;
    }
    match last.surface.as_ref() {
        "に" => true,
        "で" => tail.binding_particle,
        _ => false,
    }
}

fn conjunction_level(token: &Token) -> Level {
    let surface = token.surface.sym();
    match token.surface.as_ref() {
        _ if semantic_class::has_sym(surface, SemClass::KakariConjunctionASurface) => Level::A,
        _ if semantic_class::has_sym(surface, SemClass::KakariConjunctionCSurface) => Level::C,
        _ => Level::B,
    }
}

fn form_level(token: &Token) -> Level {
    match token.form.function {
        JaForm::Terminal | JaForm::Imperative | JaForm::Volitional => Level::D,
        JaForm::Adnominal => Level::Relative,
        _ => Level::B,
    }
}

fn clause_level(tail: &Tail, followed_by_comma: bool) -> Option<Level> {
    let last = tail.last;
    if tail.quoted {
        return Some(Level::D);
    }
    if is_linking_ni(tail) {
        return Some(Level::B);
    }
    if is_continuative_copula(tail) {
        return None;
    }
    if tail.nominal_argument {
        return Some(Level::Relative);
    }
    if last.is(pos::CONJUNCTIVE_PARTICLE) {
        return Some(conjunction_level(last));
    }
    if last.is(pos::AUX_VERB) && last.surface.as_ref() == "ず" {
        return Some(Level::A);
    }
    if last.is(pos::ADJECTIVE) && last.form.is(JaForm::Continuative) {
        return semantic_class::has_untagged(&last.lemma, SemClass::NonexistenceAdjective)
            .then_some(Level::A)
            .or_else(|| followed_by_comma.then_some(Level::B));
    }
    Some(form_level(last))
}

fn is_suspended_predicate(tail: &Tail) -> bool {
    let last = tail.last;
    !tail.quoted
        && !tail.adverbial_particle
        && !tail.binding_particle
        && last.form.is(JaForm::Continuative)
        && last.is(pos::ADJECTIVE)
        && !semantic_class::has_untagged(&last.lemma, SemClass::NonexistenceAdjective)
}

fn is_predicative(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Predicate
        || tokens[segment.span.start..segment.span.end].iter().any(Token::is_da_or_desu_aux)
}

fn is_contrastive_base(token: &Token) -> bool {
    (token.is(pos::PARTICLE) && !token.is(pos::NOMINALIZING_PARTICLE))
        || token.is_da_or_desu_aux()
        || token.is(pos::ADVERB)
}

fn is_plain_topic(span: &[Token]) -> bool {
    let Some((topic, rest)) = span.split_last() else {
        return false;
    };
    topic.is_lemma(pos::BINDING_PARTICLE, "は") && !rest.last().is_some_and(is_contrastive_base)
}

fn reach_of(tokens: &[Token], segment: &Bunsetsu) -> Level {
    match segment.kind {
        BunsetsuKind::Independent => Level::D,
        _ => {
            let span = &tokens[segment.span.start..segment.span.end];
            if is_plain_topic(span) { Level::C } else { Level::A }
        }
    }
}

fn predicate_tail<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    index: usize,
) -> Option<Tail<'a>> {
    let segment = &segments[index];
    if !is_predicative(tokens, segment) {
        return None;
    }
    tail_of(tokens, segment, quote_verb_follows(tokens, segments, index))
}

fn own_level(segment: &Bunsetsu, tail: Option<Tail>, around: Surroundings) -> Option<Level> {
    let Some(tail) = tail else {
        let bare_noun = segment.kind == BunsetsuKind::Nominal && segment.function.is_empty();
        return (around.closes && bare_noun).then_some(Level::D);
    };
    if around.closes || tail.final_particle {
        return Some(Level::D);
    }
    clause_level(&Tail { quoted: around.quoted, ..tail }, around.followed_by_comma)
}

fn adverbial_reach(
    tokens: &[Token],
    segment: &Bunsetsu,
    level: Option<Level>,
    quoted: bool,
    nominal_argument: bool,
) -> Level {
    match level {
        _ if quoted => Level::A,
        Some(own) if !nominal_argument => own.above(),
        _ => reach_of(tokens, segment),
    }
}

fn linkage_of(
    tokens: &[Token],
    segment: &Bunsetsu,
    tail: Option<Tail>,
    around: Surroundings,
) -> Linkage {
    let trailing_adverbial_particle =
        tail.as_ref().is_some_and(|tail| tail.adverbial_particle && !tail.quoted);
    let nominal_argument = tail.as_ref().is_some_and(|tail| tail.nominal_argument);
    let suspended = around.followed_by_comma && tail.as_ref().is_some_and(is_suspended_predicate);
    let level = own_level(segment, tail, around);
    if dependency::is_adnominal_type(tokens, segment) {
        return Linkage { link: Link::Adnominal, level, suspended: false };
    }
    if trailing_adverbial_particle && !around.quoted && !around.closes {
        return Linkage { link: Link::Adverbial(Level::A), level: Some(Level::A), suspended: false };
    }
    if (level == Some(Level::D) && !around.quoted) || around.closes {
        return Linkage { link: Link::Final, level, suspended: false };
    }
    let reach = adverbial_reach(tokens, segment, level, around.quoted, nominal_argument);
    Linkage { link: Link::Adverbial(reach), level, suspended }
}

fn shape_of(tokens: &[Token], segments: &[Bunsetsu], inside: &[bool], index: usize) -> Shape {
    let segment = &segments[index];
    if inside[index] || is_transparent(segment) {
        return TRANSPARENT;
    }
    let closes = closes_sentence(tokens, segments, index);
    let followed_by_quote = quote_opens_after(tokens, segments, index);
    let followed_by_comma = segments.get(index + 1).is_some_and(|next| is_comma_segment(tokens, next));
    let tail = predicate_tail(tokens, segments, index);
    let quoted = followed_by_quote || tail.as_ref().is_some_and(|tail| tail.quoted);
    let around = Surroundings { closes, quoted, followed_by_comma };
    let Linkage { link, level, suspended } = linkage_of(tokens, segment, tail, around);
    Shape {
        link,
        level,
        suspended,
        attributive_adjective: is_attributive_adjective(tokens, segment),
        verb_only_argument: is_verb_only_argument(tokens, segment),
    }
}

fn is_attributive_adjective(tokens: &[Token], segment: &Bunsetsu) -> bool {
    if !dependency::is_adnominal_type(tokens, segment) {
        return false;
    }
    let last = &tokens[segment.span.end - 1];
    last.is(pos::ADJECTIVE)
        || (last.is_da_aux()
            && last.surface.as_ref() == "な"
            && !segment.content.is_empty()
            && tokens[segment.content.start].is(pos::ADJECTIVAL_NOUN))
}

fn is_verb_only_argument(tokens: &[Token], segment: &Bunsetsu) -> bool {
    if segment.span.is_empty() || !tokens[segment.span.end - 1].is(pos::CASE_PARTICLE) {
        return false;
    }
    let last = &tokens[segment.span.end - 1];
    let preceded_by_until = segment.span.start + 2 <= segment.span.end
        && tokens[segment.span.end - 2].is_surface(pos::ADVERBIAL_PARTICLE, "まで");
    match last.surface.as_ref() {
        _ if semantic_class::has_sym(last.surface.sym(), SemClass::WoHeSurface) => true,
        "に" => preceded_by_until,
        _ => false,
    }
}

fn is_genitive_noun(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && !segment.span.is_empty()
        && tokens[segment.span.end - 1].is_surface(pos::CASE_PARTICLE, "の")
}

fn is_verbal_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Predicate
        && !segment.content.is_empty()
        && (tokens[segment.content.start].is(pos::VERB)
            || dependency::is_noun_suru_verb(tokens, segment))
}

fn next_linked(segments: &[Bunsetsu], shapes: &[Shape], index: usize) -> Option<usize> {
    (index + 1..segments.len())
        .take_while(|&next| segments[next].kind != BunsetsuKind::Symbol)
        .find(|&next| shapes[next].link != Link::None)
}

fn genitive_subject_predicate(
    tokens: &[Token],
    segments: &[Bunsetsu],
    shapes: &[Shape],
    index: usize,
) -> Option<usize> {
    if shapes[index].link != Link::Adnominal || !is_genitive_noun(tokens, &segments[index]) {
        return None;
    }
    let predicate = next_linked(segments, shapes, index)?;
    let relative = shapes[predicate].level == Some(Level::Relative);
    (relative && is_verbal_predicate(tokens, &segments[predicate])).then_some(predicate)
}

fn redirect_genitive_subjects(
    tokens: &[Token],
    segments: &[Bunsetsu],
    shapes: &[Shape],
    adnominal: &[Option<usize>],
) -> Vec<Option<usize>> {
    (0..segments.len())
        .map(|index| {
            genitive_subject_predicate(tokens, segments, shapes, index).or(adnominal[index])
        })
        .collect()
}

fn sentence_ranges(tokens: &[Token], segments: &[Bunsetsu], shapes: &[Shape]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    for (index, shape) in shapes.iter().enumerate() {
        if shape.link == Link::Final || is_sentence_break(tokens, &segments[index]) {
            ranges.push(start..index + 1);
            start = index + 1;
        }
    }
    if start < shapes.len() {
        ranges.push(start..shapes.len());
    }
    ranges
}

fn link_sentence(
    sentence: &Range<usize>,
    shapes: &[Shape],
    adnominal: &[Option<usize>],
    commas: &[bool],
    heads: &mut [Option<usize>],
) {
    let Some(root) = sentence.clone().rev().find(|&index| shapes[index].link != Link::None) else {
        return;
    };
    for index in sentence.clone().rev().filter(|&index| index != root) {
        heads[index] = match shapes[index].link {
            Link::None => None,
            Link::Adnominal => adnominal[index].filter(|head| sentence.contains(head)).or(Some(root)),
            Link::Final => Some(root),
            Link::Adverbial(reach) => {
                Some(reaching_head(index, reach, sentence, shapes, commas, heads).unwrap_or(root))
            }
        };
    }
}

fn joins_without_comma(
    index: usize,
    head: usize,
    shapes: &[Shape],
    commas: &[bool],
) -> bool {
    shapes[index].level == Some(Level::B)
        && matches!(shapes[head].level, Some(Level::Relative | Level::B))
        && !(index + 1..head).any(|next| commas[next])
}

fn skips_attributive_adjective(index: usize, head: usize, shapes: &[Shape]) -> bool {
    shapes[head].attributive_adjective && shapes[index].verb_only_argument
}

fn reaching_head(
    index: usize,
    reach: Level,
    sentence: &Range<usize>,
    shapes: &[Shape],
    commas: &[bool],
    heads: &[Option<usize>],
) -> Option<usize> {
    let mut candidate = (index + 1..sentence.end).find(|&next| shapes[next].link != Link::None);
    let mut first_predicate = true;
    while let Some(head) = candidate {
        let parallel_relative =
            first_predicate && shapes[index].suspended && shapes[head].level == Some(Level::Relative);
        if (parallel_relative
            || shapes[head].level.is_some_and(|level| level.rank() >= reach.rank())
            || joins_without_comma(index, head, shapes, commas))
            && !skips_attributive_adjective(index, head, shapes)
        {
            return Some(head);
        }
        first_predicate &= shapes[head].level.is_none();
        candidate = heads[head];
    }
    None
}
