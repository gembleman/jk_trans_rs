use jk_trans_text::kanji_char::is_unified_kanji;
use crate::token::{ctype, pos};
use super::*;
use super::guard::{GuardSite, quote_holds, tail_holds};
use jk_trans_rules_ir::nominal_guard::{self, ScanAtom, ScanFlag, TokenField};
use crate::transfer::fail_reason::{FailReason, note as note_fail, token_label};
use crate::transfer::node_state::FailureType;

fn guessed_measure_tail() -> NominalTail {
    NominalTail::Copula(Inflection::plain(FrameEnding::ADNOMINAL, "chain.guessed_measure"))
}

pub fn interpret_function_part(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    quote_next: QuoteNextContext<'_>,
) -> Option<(Vec<ParticleKind>, NominalTail)> {
    let function_start = bunsetsu.content.end;
    let function_end = bunsetsu.function.end;
    if function_start == function_end {
        let guessed = semantic_class::has_sym(head.lemma.sym(), SemClass::GuessedMeasureWord)
            && tokens.get(function_end).is_some_and(Token::is_mitai_stem);
        let tail = if guessed { guessed_measure_tail() } else { NominalTail::None };
        return Some((Vec::new(), tail));
    }

    if quote_next.follow.next_is_kimatteru()
        && let [ni] = &tokens[function_start..function_end]
        && ni.is_ni_case_or_copula()
    {
        let inflection = Inflection::plain(
            ir::CERTAIN_FUTURE,
            "chain.kimaru_certain_nominal",
        );
        return Some((Vec::new(), NominalTail::Copula(inflection)));
    }

    scan_function_part(origins, tokens, bunsetsu, head, quote_next, function_end)
}

pub fn interpret_function_prefix(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    quote_next: QuoteNextContext<'_>,
    prefix_end: usize,
) -> Option<(Vec<ParticleKind>, NominalTail)> {
    scan_function_part(origins, tokens, bunsetsu, head, quote_next, prefix_end)
}

fn scan_function_part(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    quote_next: QuoteNextContext<'_>,
    scan_end: usize,
) -> Option<(Vec<ParticleKind>, NominalTail)> {
    let function_start = bunsetsu.content.end;
    FunctionScan {
        origins,
        tokens,
        bunsetsu,
        head,
        quote_next,
        function_start,
        function_end: bunsetsu.function.end,
        scan_end,
        index: function_start,
        particles: Vec::new(),
    }
    .run()
}

#[path = "particle_scan.rs"]
pub mod scan;

#[path = "particle_kind.rs"]
pub mod kind;
#[path = "particle_de.rs"]
pub mod de;
#[path = "particle_surface.rs"]
pub mod surface;

use self::kind::{ProbeFlags, match_particle_kind};
pub use self::kind::{ParticleProbe, Recognition};

pub struct FunctionScan<'a> {
    origins: Origins<'a>,
    tokens: &'a [Token],
    bunsetsu: &'a Bunsetsu,
    head: &'a Token,
    quote_next: QuoteNextContext<'a>,
    function_start: usize,
    function_end: usize,
    scan_end: usize,
    index: usize,
    particles: Vec<ParticleKind>,
}

pub enum Step {
    Next,
    Done(Option<NominalTail>),
    NoMatch,
}

impl FunctionScan<'_> {
    fn cur(&self) -> &Token {
        &self.tokens[self.index]
    }

    fn ahead(&self, k: usize) -> &Token {
        &self.tokens[self.index + k]
    }

    fn behind(&self, k: usize) -> &Token {
        &self.tokens[self.index - k]
    }

    fn at(&self, offset: usize) -> Option<&Token> {
        self.tokens.get(self.index + offset)
    }

    fn predicate_follows(&self) -> bool {
        let after = self.tokens.get(self.function_end..).unwrap_or_default();
        match after {
            [verb, ..] if verb.is(pos::VERB) => true,
            [_, suru, ..] => suru.is(pos::VERB) && suru.lemma.as_ref() == "為る",
            _ => false,
        }
    }

    fn run(mut self) -> Option<(Vec<ParticleKind>, NominalTail)> {
        while self.index < self.scan_end {
            if let Some(Step::Done(tail)) = self.step() {
                return tail.map(|tail| (self.particles, tail));
            }
        }
        if self.scan_end < self.function_end && self.index > self.scan_end {
            return None;
        }
        if !self.quote_next.next_is_naru() {
            if let [
                ..,
                ParticleKind::Comitative,
                ParticleKind::Merely,
                ParticleKind::Dative { .. },
            ] = self.particles.as_slice()
            {
                self.particles.truncate(self.particles.len() - 3);
                self.particles.push(ParticleKind::AsIfQuote);
            } else if let [ParticleKind::Merely, ParticleKind::Dative { .. }] =
                self.particles.as_slice()
                && self.dative_is_ungoverned()
            {
                self.particles.swap(0, 1);
            } else if let [ParticleKind::Merely, ParticleKind::Comitative] =
                self.particles.as_slice()
                && self.predicate_follows()
            {
                self.particles.swap(0, 1);
            }
        }
        if self.is_bare_time_dative() {
            self.particles.clear();
        } else if self.is_interval_dative() {
            self.particles = vec![ParticleKind::Instrumental];
        }
        let tail = if self.is_guessed_measure() {
            guessed_measure_tail()
        } else {
            NominalTail::None
        };
        Some((self.particles, tail))
    }

    fn is_guessed_measure(&self) -> bool {
        let measure = self.function_end.checked_sub(1).is_some_and(|last| {
            let last = &self.tokens[last];
            last.is_surface(pos::CASE_PARTICLE, "から")
                || last.is(pos::ADVERBIAL_PARTICLE)
                    && semantic_class::has_sym(last.lemma.sym(), SemClass::GuessedMeasureParticle)
        });
        measure
            && self.tokens.get(self.function_end).is_some_and(Token::is_mitai_stem)
            && !super::resemblance::likens_to_range(self.tokens, self.function_end)
    }

    fn frame_for_head(&self, preceding: &[ParticleKind]) -> Option<CaseRole> {
        head_ni_frame(&self.quote_next, self.head, self.tokens, self.bunsetsu, preceding)
    }

    fn dative_is_ungoverned(&self) -> bool {
        let Some((_, preceding)) = self.particles.split_last() else { return true };
        self.frame_for_head(preceding).is_none()
    }
}

impl GuardSite for FunctionScan<'_> {
    type Context = nominal_guard::FunctionScan;

    fn holds(&self, atom: ScanAtom<SemClass>) -> bool {
        match atom {
            ScanAtom::Token(TokenField::Surface, class) => semantic_class::has_text(&self.cur().surface, class),
            ScanAtom::Token(TokenField::Lemma, class) => semantic_class::has_text(self.cur().lemma.text(), class),
            ScanAtom::Tail(field, class) => tail_holds(self.tail(), field, class),
            ScanAtom::TailLen(cmp, expected) => cmp.holds(self.tail().len(), expected),
            ScanAtom::Quote(flag, polarity) => polarity.agrees_with(quote_holds(&self.quote_next, flag)),
            ScanAtom::PrevSurface(class) => semantic_class::has(self.prev_surface(), class),
            ScanAtom::Flag(flag, polarity) => polarity.agrees_with(self.flag_holds(flag)),
            ScanAtom::Offset(cmp, expected) => cmp.holds(self.index - self.function_start, expected),
            ScanAtom::ParticleCount(cmp, expected) => cmp.holds(self.particles.len(), expected),
        }
    }
}

impl FunctionScan<'_> {
    fn tail(&self) -> &[Token] {
        &self.tokens[self.index..self.function_end]
    }

    fn prev_surface(&self) -> &str {
        if self.index > self.function_start { self.behind(1).surface.as_ref() } else { "" }
    }

    fn flag_holds(&self, flag: ScanFlag) -> bool {
        match flag {
            ScanFlag::ParticlesOnlyObject => matches!(self.particles.as_slice(), [ParticleKind::Object]),
            ScanFlag::ParticlesOnlyTopic => matches!(self.particles.as_slice(), [ParticleKind::Topic]),
            ScanFlag::ParticlesOnlyFrom => matches!(self.particles.as_slice(), [ParticleKind::From(_)]),
            ScanFlag::ParticlesLastOrSomething => matches!(self.particles.last(), Some(ParticleKind::OrSomething)),
        }
    }

    fn is_bare_time_dative(&self) -> bool {
        let is_time_head = self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            && predicate_chain::is_time_head_noun(self.head);
        matches!(self.particles.as_slice(), [ParticleKind::Dative { personal: false }])
            && !self.quote_next.next_is_naru()
            && self.bunsetsu.content.end > 1
            && (self.head_is_adverbial_in_korean() || (!self.quote_next.is_comma() && is_time_head))
    }

    fn head_is_adverbial_in_korean(&self) -> bool {
        crate::semantic_class::has(
            self.head.lemma_base(),
            crate::semantic_class::SemClass::AdverbialHeadNoun,
        )
    }

    fn is_interval_dative(&self) -> bool {
        matches!(self.particles.as_slice(), [ParticleKind::Dative { personal: false }])
            && self.head.is(pos::SUFFIX)
            && crate::semantic_class::has(
                self.head.lemma_base(),
                crate::semantic_class::SemClass::IntervalHeadNoun,
            )
            && self.bunsetsu.content.end >= self.bunsetsu.content.start + 2
            && self.quantity_before_head()
    }

    fn quantity_before_head(&self) -> bool {
        let token = &self.tokens[self.bunsetsu.content.end - 2];
        token.is(pos::NOUN_NUMERAL)
            || super::reading::is_counter_pos(token)
            || crate::transfer::lexicon::starts_with_kanji_numeral(token)
    }

    fn nante_head_ok(&self) -> bool {
        (self.head.is(pos::NOUN) && !self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
            || self.head.is(pos::PRONOUN)
            || self.head.is(pos::SUFFIX_NOMINAL)
            || (is_latin_letter_token(self.head) && self.head.surface.as_ref() != "n")
    }

    fn advance_if(&mut self, matched: bool, width: usize) -> Step {
        if !matched {
            return Step::NoMatch;
        }
        self.index += width;
        Step::Next
    }

    fn take_if(&mut self, matched: bool, width: usize, particle: ParticleKind) -> Step {
        if matched {
            self.particles.push(particle);
        }
        self.advance_if(matched, width)
    }

    fn try_topic_quote(&mut self) -> Step {
        let matched = self.cur().is(pos::CASE_PARTICLE)
            && self.ahead(1).is(pos::BINDING_PARTICLE);
        self.take_if(matched, 2, ParticleKind::TopicQuote)
    }

    fn try_from_certain(&mut self) -> Step {
        if self.behind(1).is_surface(pos::PARTICLE, "から")
            && self.cur().is_ni_case_or_copula()
        {
            let inflection = Inflection::plain(ir::CERTAIN_FUTURE, "chain.kimaru_certain_nominal");
            return Step::Done(Some(NominalTail::Copula(inflection)));
        }
        Step::NoMatch
    }

    fn try_particle(&mut self) -> Step {
        let datte_ok = !self.quote_next.is_final() && !self.quote_next.quote.licenses_tte_quote();
        let nante_quoted = self.quote_next.quote.licenses_tte_quote();
        let predicate_follows = self.quote_next.kind() == Some(BunsetsuKind::Predicate);
        let quote_names_next_noun = self.quote_next.next_names_quoted_noun(self.head);
        let Some((kind, consumed)) = match_particle_kind(
            self.origins,
            self.tokens,
            self.index,
            self.head,
            self.function_end,
            ProbeFlags { datte_ok, nante_quoted, predicate_follows, quote_names_next_noun },
            &self.quote_next,
        ) else {
            note_fail(FailureType::UnsupportedGrammar, || {
                FailReason::Unsupported {
                    cursor: self.index - self.function_start,
                    token: token_label(self.cur()),
                }
            });
            return Step::Done(None);
        };
        self.particles.push(kind);
        self.index += consumed;
        Step::Next
    }
}

pub fn join_nominal_words(words: &[NominalWord]) -> Option<String> {
    join_nominal_words_with_head(words).map(|(noun, _)| noun)
}

pub fn join_nominal_words_with_head(words: &[NominalWord]) -> Option<(String, usize)> {
    let mut noun = String::new();
    let mut head_at = 0;
    let mut previous_tight_end = false;
    for word in words {
        head_at = noun.len();
        if word.korean.is_empty() {
            continue;
        }
        if !noun.is_empty() && !(previous_tight_end && word.tight_start) {
            noun.push(' ');
        }
        head_at = noun.len();
        noun.push_str(&word.korean);
        previous_tight_end = word.tight_end;
    }
    (!noun.is_empty()).then_some((noun, head_at))
}

pub fn joined_noun(dictionary: &Dictionary, tokens: &[Token]) -> Option<(String, bool)> {
    let words = translate_content_words(dictionary, tokens);
    let noun = join_nominal_words(&words)?;
    Some((noun, words.iter().any(|word| word.unknown)))
}

fn nominalizer_head(tokens: &[Token], index: usize) -> Option<&Token> {
    index.checked_sub(1).map(|before| &tokens[before]).filter(|token| token.is_explanatory_no())
}

fn base_role(key: BaseKey, tokens: &[Token], index: usize, head: &Token, verb: &NextVerb) -> Option<BaseRole> {
    let head = nominalizer_head(tokens, index).unwrap_or(head);
    let head_at = HeadAt::new(tokens, head, index);
    case_frame::lookup_base(key, verb, Some(&head_at), |atom| match atom {
        HeadAtom::Class(class) => semantic_class::has_sym(head.lemma.sym(), class),
        HeadAtom::Base(cond) => base_cond_holds(cond, tokens, index, head),
        HeadAtom::Cond(_) => false,
    })
}

fn janai_follows(tokens: &[Token], at: usize) -> bool {
    let is_nai = |t: &Token| {
        (t.is(pos::ADJECTIVE) && t.lemma_untagged() == "無い") || (t.is(pos::VERB) && t.lemma.as_ref() == "有る") || t.surface.as_ref() == "ない"
    };
    let is_ja = |t: &Token| {
        (t.is(pos::AUX_VERB) || t.is(pos::CASE_PARTICLE)) && t.has_ja_surface()
    };
    let is_de = |t: &Token| {
        t.is_de_copula_or_case()
    };
    match (tokens.get(at), tokens.get(at + 1), tokens.get(at + 2)) {
        (Some(ja), Some(nai), _) if is_ja(ja) && is_nai(nai) => true,
        (Some(de), Some(wa), Some(nai)) if is_de(de) && wa.is_lemma(pos::BINDING_PARTICLE, "は") && is_nai(nai) => true,
        _ => false,
    }
}

fn is_hiragana(c: char) -> bool {
    matches!(c, 'ぁ'..='ゟ')
}

fn n_head_ok(head: &Token) -> bool {
    head.is(pos::PRONOUN) || (head.is(pos::NOUN_COMMON) && !head.surface.chars().all(is_hiragana))
}

fn colloquial_te_head_ok(head: &Token, after: Option<&Token>) -> bool {
    let text = head.surface.as_ref();
    let (Some(first), Some(last)) = (text.chars().next(), text.chars().last()) else {
        return false;
    };
    if semantic_class::has_sym(head.surface.sym(), SemClass::ColloquialTeHeadSurface)
        || semantic_class::has_exact_lemma(head, SemClass::ColloquialTeHeadLemma)
        || head.is(pos::SUPPLEMENTARY_SYMBOL)
        || text.chars().all(|c| c.is_ascii() || is_hiragana(c))
        || is_hiragana(last)
        || matches!(last, 'ッ' | 'っ')
        || (text.chars().count() == 1 && matches!(first, 'ァ'..='ヿ'))
    {
        return false;
    }
    let nonverbal = |t: &Token| {
        [pos::SUPPLEMENTARY_SYMBOL, pos::FINAL_PARTICLE, pos::NOUN, pos::PRONOUN, pos::ADVERB, pos::ADNOMINAL]
        .iter()
        .any(|&class| t.is(class))
    };
    let Some(after) = after else {
        return true;
    };
    if nonverbal(after) {
        return true;
    }
    after.is(pos::VERB) && after.lemma.as_ref() != "言う" && is_unified_kanji(last)
}

fn quote_only_tail_ok(tokens: &[Token], at: usize, function_end: usize) -> bool {
    at == function_end
        || tokens.get(at).is_some_and(|tail| {
            tail.is_surface(pos::CASE_PARTICLE, "で")
                || (tail.is_da_or_desu_aux() && tail.surface.as_ref() != "じゃ")
        })
}
