use super::*;
use std::borrow::Cow;
use std::sync::Arc;
use grammar::nominal_chain::{ChainEffect, KoJosaSlot, NominalWord, ParticleKind};
use crate::transfer::rule_log::{self, RuleEvent};
use crate::hada_verb;
use crate::kana::is_reduplicated_kana;
use crate::noun_class::{NounClass, has_facet_sense};
use crate::hangul::{self, jong};
use jk_trans_text::kanji_char::is_unified_kanji;
use crate::token::{joined_surface, pos};

#[derive(Clone, Copy)]
enum ShadeEnding {
    Eu(&'static str),
    Plain(&'static str),
}

const FAR_DEMONSTRATIVE: char = '저';
const MIN_ROOT_SYLLABLES: usize = 2;
const HADA_SYLLABLES: [char; 7] = ['하', '한', '할', '함', '합', '해', '했'];
const PREFIXES_BEFORE_VERB: [&str; 3] = ["너무 ", "안 ", "못 "];
const EPITHET_HEAD: &str = " 놈";

fn epithet_modifier(korean: &str) -> Option<&str> {
    let modifier = korean.strip_suffix(EPITHET_HEAD)?;
    let last = hangul::last_syllable(modifier)?;
    matches!(last.jong, jong::N | jong::L).then_some(modifier)
}

impl ShadeEnding {
    fn of(shade: ir::FinalShade, register: inflection::Register, asking: bool) -> Option<ShadeEnding> {
        use inflection::Register as R;
        match (shade, register, asking) {
            (ir::FinalShade::GivePromise, R::Casual, false) => Some(ShadeEnding::Eu("ㄹ게")),
            (ir::FinalShade::GivePromise, R::Haeyo, false) => Some(ShadeEnding::Eu("ㄹ게요")),
            (ir::FinalShade::GivePromise, R::Hapsyo, false) => Some(ShadeEnding::Plain("겠습니다")),
            (ir::FinalShade::GivePromiseAsking, R::Casual, _) => Some(ShadeEnding::Eu("ㄹ게")),
            (ir::FinalShade::GivePromiseAsking, R::Haeyo, _) => Some(ShadeEnding::Eu("ㄹ게요")),
            (ir::FinalShade::HumbleVolitional, R::Casual, false) => Some(ShadeEnding::Eu("ㄹ게")),
            (ir::FinalShade::HumbleVolitional, R::Plain, false) => Some(ShadeEnding::Plain("겠다")),
            (ir::FinalShade::HumbleVolitional, R::Haeyo, _) => Some(ShadeEnding::Eu("ㄹ게요")),
            (ir::FinalShade::HumbleVolitional, R::Hapsyo, _) => Some(ShadeEnding::Plain("겠습니다")),
            _ => None,
        }
    }

    fn inviting(
        register: inflection::Register,
        marked_by_ending: Option<bool>,
    ) -> Option<ShadeEnding> {
        match register {
            inflection::Register::Hapsyo => Some(ShadeEnding::Plain("겠습니까")),
            inflection::Register::Casual => Some(ShadeEnding::Eu("ㄹ래")),
            inflection::Register::Haeyo => marked_by_ending
                .map(|marked| ShadeEnding::Eu(if marked { "ㄹ래요" } else { "ㄹ까요" })),
            inflection::Register::Plain => None,
        }
    }

    fn asking_will(register: inflection::Register) -> Option<ShadeEnding> {
        match register {
            inflection::Register::Hapsyo => Some(ShadeEnding::Plain("겠습니까")),
            inflection::Register::Casual => Some(ShadeEnding::Eu("ㄹ래")),
            inflection::Register::Haeyo => Some(ShadeEnding::Eu("ㄹ래요")),
            inflection::Register::Plain => None,
        }
    }

    fn attach_to(self, stem: &crate::conjugate::Stem) -> String {
        match self {
            ShadeEnding::Eu(ending) => stem.attach_eu(ending),
            ShadeEnding::Plain(ending) => stem.attach(ending),
        }
    }
}

struct ChainNoun {
    text: TrackedText,
    end: NounEnd,
    has_word: bool,
    spaced_first: bool,
    tight_end: bool,
    parts: Option<PartMarks>,
}

struct PartMarks {
    node: u32,
    unit_start: Option<usize>,
    reads: Vec<(u32, Arc<str>)>,
}

const FIRST_PART: u32 = SiteId::WHOLE_NODE + 1;

impl ChainNoun {
    fn joined(empty: TrackedText, words: &[NominalWord], node: u32, tokens: &[Token]) -> Self {
        let parts = empty
            .is_collecting()
            .then(|| PartMarks { node, unit_start: None, reads: Vec::new() });
        let mut noun = Self {
            parts,
            text: empty,
            end: NounEnd::Other,
            has_word: false,
            spaced_first: false,
            tight_end: false,
        };
        for (at, word) in words.iter().enumerate() {
            let attached = noun.tight_end && word.tight_start;
            let korean = if attached { word.korean.as_str() } else { without_repeated_end(words, at, tokens) };
            if korean.len() < word.korean.len() && !korean.is_empty() {
                noun.push_word(&NominalWord { korean: korean.into(), ..word.clone() });
            } else if !korean.is_empty() {
                noun.push_word(word);
            }
            noun.end_part(word);
        }
        noun
    }

    fn end_part(&mut self, word: &NominalWord) {
        let (Some(parts), Some(read)) = (self.parts.as_mut(), word.lex.read()) else { return };
        let end = self.text.len();
        let start = parts.unit_start.take().unwrap_or(end);
        let part = FIRST_PART + u32::try_from(parts.reads.len()).unwrap_or_default();
        self.text.mark_site(SiteId { node: parts.node, part }, start..end);
        parts.reads.push((part, Arc::clone(read)));
    }

    fn push_word(&mut self, word: &NominalWord) {
        let separated = !self.has_word || !(self.tight_end && word.tight_start);
        if !self.has_word {
            self.spaced_first = word.spaced;
        } else if separated {
            self.text.push(' ');
        }
        let korean = word.korean.as_str();
        if let Some(parts) = self.parts.as_mut() {
            parts.unit_start.get_or_insert(self.text.len());
        }
        self.text.push_str(korean);
        self.end = NounEnd::of_word(korean, separated);
        self.has_word = true;
        self.tight_end = word.tight_end;
    }
}

struct ChainParticles<'a> {
    kinds: Cow<'a, [ParticleKind]>,
    head: ChainHead,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SoundWord {
    Reduplicated,
    Other,
}

impl SoundWord {
    fn of(adverb: &Token) -> Option<SoundWord> {
        let kana_word = !adverb.lemma_base_untagged().contains(is_unified_kanji);
        let reduplicated = is_reduplicated_kana(&adverb.surface);
        if !(adverb.is(pos::ADVERB) || adverb.is(pos::NOUN)) {
            None
        } else if reduplicated && kana_word {
            Some(SoundWord::Reduplicated)
        } else {
            (reduplicated || (kana_word && adverb.is(pos::ADVERB))).then_some(SoundWord::Other)
        }
    }

    fn joins_hada_after(self, text: &str) -> bool {
        let word_length = text.chars().rev().take_while(|c| c.is_alphabetic()).count();
        let mut last = text.chars().rev();
        let tail = [last.next(), last.next(), last.next(), last.next()];
        let demonstrative_pair = tail[1] == Some(FAR_DEMONSTRATIVE);
        let paired = word_length >= 4 && tail[0] == tail[2] && !demonstrative_pair;
        let doubled = word_length == 2 && tail[0] == tail[1];
        let closed = word_length >= 2
            && hangul::last_syllable(text)
                .is_some_and(|syllable| matches!(syllable.jong, jong::G | jong::L | jong::NG));
        paired || (self == SoundWord::Reduplicated && (doubled || closed))
    }
}

fn starts_with_hada(text: &str) -> bool {
    text.starts_with(HADA_SYLLABLES)
}

fn ends_with_hada_root(text: &str) -> bool {
    let word = text.rsplit(|c: char| !c.is_alphabetic()).next().unwrap_or_default();
    word.chars().count() >= MIN_ROOT_SYLLABLES
        && (hada_verb::is_hada_verb(word) || hada_verb::is_hada_adjective_only(word))
}

impl PlanRenderer<'_> {
    pub(super) fn render_predicate_chain(&mut self, predicate: PredicateChainMatch, suppress_space: bool) {
        debug_assert!(!predicate.rule_id.is_empty());
        let mut predicate = predicate;
        if self.particle_after_ellipsis
            && matches!(
                predicate.inflection.ending.typed.final_shade,
                Some(
                    ir::FinalShade::GivePromise | ir::FinalShade::GivePromiseAsking | ir::FinalShade::KeepPlain
                )
            )
        {
            predicate.inflection.set_rule("chain.te_auxiliary");
            predicate.inflection.ending.typed.final_shade = None;
        }
        predicate.inflection =
            self.rendered_inflection(&predicate.inflection, Some(&predicate.stem));
        let register = self.register_for(&predicate.inflection);
        let final_shade = predicate.inflection.ending.typed.final_shade;
        let marked_by_ending = (self.options.polite == PoliteStyle::ByEnding)
            .then_some(self.sentence_seal.question_mark);
        let text = if let Some(ending) =
            self.polite_closing_ending(&predicate.stem, &predicate.inflection, register)
        {
            predicate.stem.attach(ending)
        } else if let Some(ending) = final_shade
            .filter(|shade| *shade == ir::FinalShade::InvitationQuestion)
            .and_then(|_| ShadeEnding::inviting(register, marked_by_ending))
        {
            ending.attach_to(&inflection::negate_stem(&predicate.stem))
        } else if let Some(ending) = final_shade
            .filter(|shade| *shade == ir::FinalShade::WillQuestion)
            .and_then(|_| ShadeEnding::asking_will(register))
        {
            ending.attach_to(&predicate.stem)
        } else if let Some(ending) = final_shade.and_then(|shade| {
            ShadeEnding::of(shade, register, self.sentence_seal.question_mark)
        }) {
            ending.attach_to(&predicate.stem)
        } else {
            let speech = self.speech_style();
            match inflection::realize_in(&predicate.stem, &predicate.inflection, register, speech) {
                Some(realized) => self.asked_in_hapsyo(realized, &predicate.inflection, register),
                None => self.generator_miss(&predicate.inflection),
            }
        };
        if text.is_empty() {
            self.suppress_next_space = suppress_space;
            return;
        }
        let joins_sound_word = !PREFIXES_BEFORE_VERB.iter().any(|prefix| text.starts_with(prefix))
            && self
                .sound_word_before_doing_verb()
                .is_some_and(|word| {
                    word.joins_hada_after(self.text.as_str())
                        || (starts_with_hada(&text) && ends_with_hada_root(self.text.as_str()))
                });
        let output_start = self.text.len();
        self.append_word(&text, false, suppress_space || joins_sound_word);
        self.mark_light_verb_noun(&predicate.stem, output_start);
        if predicate.inflection.is_request_before_quote() {
            self.text.push(' ');
            self.previous = Previous::Whitespace;
        }
    }

    fn mark_noun_before_function_words(&mut self, noun: &mut ChainNoun) {
        let (start, end) = self.node_span;
        let tokens = self.tokens.get(start..end).unwrap_or_default();
        let function = tokens.iter().rev().take_while(|token| token.is_particle_or_aux()).count();
        let content = &tokens[..tokens.len() - function];
        if content.is_empty() || !noun.has_word {
            return;
        }
        noun.text.mark_site(SiteId { node: self.node_number, part: FIRST_PART }, 0..noun.text.len());
        self.part_reads.push((FIRST_PART, Arc::from(joined_surface(content).as_ref())));
    }

    fn mark_light_verb_noun(&mut self, stem: &crate::conjugate::Stem, output_start: usize) {
        if !self.text.is_collecting() {
            return;
        }
        let (start, end) = self.node_span;
        let tokens = self.tokens.get(start..end).unwrap_or_default();
        let Some(noun) = tokens.windows(2).position(|pair| {
            let verb = &pair[1];
            let is_light_verb = verb.is_lemma(pos::VERB, "為る") || verb.is_lemma(pos::VERB, "出来る");
            pair[0].is(pos::NOUN) && is_light_verb
        }) else {
            return;
        };
        let through_noun = joined_surface(&tokens[..=noun]);
        let marked = self.part_reads.iter().map(|(_, read)| read.len()).sum::<usize>();
        let Some(read) = through_noun.get(marked..).filter(|read| !read.is_empty()) else { return };
        let Some(korean) = stem.light_verb_noun() else { return };
        let Some(at) = self.text.get(output_start..).and_then(|output| output.find(korean)) else { return };
        let from = output_start + at;
        let part = FIRST_PART + u32::try_from(self.part_reads.len()).unwrap_or_default();
        self.text.mark_site(SiteId { node: self.node_number, part }, from..from + korean.len());
        self.part_reads.push((part, Arc::from(read)));
    }

    fn sound_word_before_doing_verb(&self) -> Option<SoundWord> {
        let start = self.node_span.0;
        self.tokens.get(start).filter(|token| token.is_lemma(pos::VERB, "為る"))?;
        let adverb = match self.tokens.get(..start)? {
            [.., adverb, to] if to.is_surface(pos::CASE_PARTICLE, "と") => adverb,
            [.., adverb] => adverb,
            [] => return None,
        };
        SoundWord::of(adverb)
    }

    fn log_chain_words(&self, chain: &NominalChainMatch) {
        if !rule_log::enabled() {
            return;
        }
        let (span_start, span_end) = self.node_span;
        let surface: String =
            joined_surface(self.tokens.get(span_start..span_end).unwrap_or_default()).into_owned();
        for word in &chain.words {
            rule_log::push(RuleEvent::Word {
                rule: word.rule_id,
                at: span_start as u32,
                surface: surface.clone(),
                korean: word.korean.clone(),
                lemma: word.trace_lemma().map(str::to_owned),
            });
        }
    }

    fn drop_epithet_head_before_person(&self, chain: &mut NominalChainMatch) {
        if chain.rendered_particles() != [ParticleKind::Genitive]
            || !matches!(chain.tail, NominalTail::None)
        {
            return;
        }
        let (start, end) = self.node_span;
        let [.., described, _] = self.tokens.get(start..end).unwrap_or_default() else { return };
        if described.is(pos::PRONOUN)
            || end >= self.tokens.len()
            || !has_facet_sense(self.tokens, end, NounClass::Person)
        {
            return;
        }
        let Some(word) = chain.words.last_mut() else { return };
        let Some(modifier) = epithet_modifier(&word.korean).map(str::to_owned) else { return };
        word.set_text(modifier);
        word.realized_particles = None;
        chain.particles.clear();
    }

    pub(super) fn render_nominal_chain(
        &mut self,
        mut chain: NominalChainMatch,
        suppress_space: bool,
    ) {
        debug_assert!(!chain.rule_id.is_empty());
        self.drop_epithet_head_before_person(&mut chain);
        self.log_chain_words(&chain);
        let (start, end) = self.node_span;
        let tokens = self.tokens.get(start..end).unwrap_or(&[]);
        let mut noun = ChainNoun::joined(self.text.empty_like(0), &chain.words, self.node_number, tokens);
        if let Some(parts) = noun.parts.take() {
            self.part_reads = parts.reads;
            if self.part_reads.is_empty() && !matches!(chain.tail, NominalTail::Predicate(..)) {
                self.mark_noun_before_function_words(&mut noun);
            }
        }
        let particles = self.chain_particles(&chain);
        if let NominalTail::Predicate(stem, inflection) = &chain.tail {
            self.append_noun_predicate(noun, &particles, stem, inflection, suppress_space);
        } else {
            self.append_noun_phrase(noun, &particles, &chain, suppress_space);
        }
    }

    fn chain_particles<'c>(&self, chain: &'c NominalChainMatch) -> ChainParticles<'c> {
        let (span_start, span_end) = self.node_span;
        let head = ChainHead::of_node(self.tokens.get(span_start..span_end).unwrap_or(&[]));
        let kinds =
            particles_after_parallel_item(self.tokens, span_start, chain.rendered_particles());
        ChainParticles { kinds, head }
    }

    fn fold_after_numeral(
        &self,
        noun: TrackedText,
        end: NounEnd,
        particles: &ChainParticles,
    ) -> TrackedText {
        let lead = crate::hangul::trailing_numeral(&self.text);
        let speech = self.speech_style();
        fold_chain_particles_after(lead, noun, end, &particles.kinds, particles.head, speech)
    }

    fn append_noun_predicate(
        &mut self,
        noun: ChainNoun,
        particles: &ChainParticles,
        stem: &crate::conjugate::Stem,
        inflection: &inflection::Inflection,
        suppress_space: bool,
    ) {
        let inflection = &self.rendered_inflection(inflection, Some(stem));
        let register = self.register_for(inflection);
        let Some(text) = inflection::realize_in(stem, inflection, register, self.speech_style()) else {
            self.append_generator_miss(inflection, suppress_space);
            return;
        };
        let text = self.asked_in_hapsyo(text, inflection, register);
        let asks_bare_negated_noun = inflection.ending.typed.asked_final
            && stem.outer_is_copula_neg()
            && matches!(particles.kinds[..], [ParticleKind::Subject | ParticleKind::Topic]);
        let unmarked = ChainParticles { kinds: Cow::Borrowed(&[]), head: particles.head };
        let particles = if asks_bare_negated_noun { &unmarked } else { particles };
        if noun.has_word {
            let mut phrase = self.fold_after_numeral(noun.text, noun.end, particles);
            phrase.push(' ');
            phrase.push_str(&text);
            self.append_tracked_word(phrase, noun.spaced_first, suppress_space);
        } else {
            self.append_word(&text, false, suppress_space);
        }
    }

    fn append_noun_phrase(
        &mut self,
        noun: ChainNoun,
        particles: &ChainParticles,
        chain: &NominalChainMatch,
        suppress_space: bool,
    ) {
        let stand_in = symbol_stand_in(chain.effect, &self.text);
        let (host, host_end) = match stand_in {
            Some(fake_noun) => {
                let mut fake = self.text.empty_like(fake_noun.len());
                fake.push_str(fake_noun);
                (fake, NounEnd::Other)
            }
            None => (noun.text, noun.end),
        };
        let host_len = host.len();
        let bare = self.fold_after_numeral(host, host_end, particles);
        self.genitive_is_noun_end = chain.particles.last() == Some(&ParticleKind::Genitive)
            && bare.len() == host_len
            && !chain.words.last().is_some_and(|word| word.adnominal_gloss);
        let Some(phrase) =
            self.with_copula_or_append_miss(bare, chain, noun.has_word, suppress_space)
        else {
            return;
        };
        match stand_in {
            Some(fake_noun) => self.attach_to_symbol(phrase, fake_noun),
            None => {
                self.append_tracked_word(phrase, noun.spaced_first, suppress_space);
                if chain.particles.last() == Some(&ParticleKind::Genitive) && !self.genitive_is_noun_end {
                    self.mark_genitive_end();
                }
            }
        }
    }

    fn with_copula_or_append_miss(
        &mut self,
        mut phrase: TrackedText,
        chain: &NominalChainMatch,
        has_word: bool,
        suppress_space: bool,
    ) -> Option<TrackedText> {
        let NominalTail::Copula(inflection) = &chain.tail else {
            return Some(phrase);
        };
        let inflection = &self.rendered_inflection(inflection, None);
        let register = self.register_for(inflection);
        let hints = copula_hints(chain, has_word, self.node_span.0);
        let numeral = self.numeral_heard_in(&phrase);
        let host = format!("{numeral}{}", phrase.as_str());
        let last = chain.particles.last();
        let slot = last.map(|particle| particle.josa_slot());
        let after_case = matches!(slot, Some(KoJosaSlot::Semantic | KoJosaSlot::FinalCase));
        let after_focus = matches!(last, Some(ParticleKind::Additive | ParticleKind::Emphasis));
        let copula_on = |host: &str| {
            let realized = inflection::realize_copula(host, inflection, register, hints)?;
            Some(self.asked_in_hapsyo(realized, inflection, register))
        };
        let asked = match copula_on(&host) {
            Some(asked)
                if slot == Some(KoJosaSlot::FinalCase) && polite_host(&asked, true).is_none() =>
            {
                copula_on(&format!("{host}{SAID_AFTER_CASE}")).map(seeking_agreement)
            }
            asked => asked,
        };
        let Some(mut asked) = asked else {
            self.append_generator_miss(inflection, suppress_space);
            return None;
        };
        if let Some(host) = polite_host(&asked, after_case)
            && (after_case || after_focus || host.ends_with("야말로"))
        {
            asked = format!("{host}요");
        }
        if let Some(rest) = asked.strip_prefix(&numeral) {
            asked = rest.to_owned();
        }
        let kept = common_prefix_length(&phrase, &asked);
        phrase.replace_from(kept, Producer::Copula, asked);
        Some(phrase)
    }

    fn numeral_heard_in(&self, noun: &str) -> String {
        let numeral = crate::hangul::trailing_numeral(&self.text);
        let heard = hangul::coda(&format!("{numeral}{noun}")) != hangul::coda(noun);
        if heard { numeral.to_owned() } else { String::new() }
    }

    fn append_generator_miss(&mut self, inflection: &inflection::Inflection, suppress_space: bool) {
        let surface = self.generator_miss(inflection);
        self.append_word(&surface, false, suppress_space);
    }

    fn attach_to_symbol(&mut self, mut phrase: TrackedText, fake_noun: &str) {
        if phrase.starts_with(fake_noun) {
            phrase.drain_front(fake_noun.len(), Producer::FakeNounStrip);
        }
        self.text.append_tracked(phrase);
        self.previous = Previous::Word;
    }
}

fn common_prefix_length(before: &str, after: &str) -> usize {
    let same = before.char_indices().zip(after.chars()).take_while(|((_, left), right)| left == right);
    same.last().map_or(0, |((at, last), _)| at + last.len_utf8())
}

fn symbol_stand_in(effect: ChainEffect, before: &str) -> Option<&'static str> {
    match effect {
        ChainEffect::BracketNegCopula | ChainEffect::SymbolCopula if !hangul::has_coda(before) => {
            Some("소")
        }
        ChainEffect::BracketNegCopula | ChainEffect::SymbolCopula => Some("값"),
        _ => None,
    }
}

const SAID_AFTER_CASE: &str = " 말";
const NOTICED_TO_AGREED: [(&str, &str); 2] = [("네요", "죠"), ("네", "지")];

fn seeking_agreement(said: String) -> String {
    NOTICED_TO_AGREED
        .into_iter()
        .find_map(|(noticed, agreed)| Some(format!("{}{agreed}", said.strip_suffix(noticed)?)))
        .unwrap_or(said)
}

fn polite_host(asked: &str, after_case: bool) -> Option<&str> {
    let after_vowel = asked.strip_suffix("예요");
    if !after_case {
        return after_vowel;
    }
    ["이에요", "인가요", "일까요"]
        .iter()
        .fold(after_vowel, |found, ending| found.or_else(|| asked.strip_suffix(ending)))
}

fn copula_hints(
    chain: &NominalChainMatch,
    has_word: bool,
    span_start: usize,
) -> inflection::CopulaHints {
    let orphan_negative = !has_word && chain.effect == ChainEffect::OrphanCopulaNegative;
    inflection::CopulaHints {
        orphan: copula_orphan(orphan_negative, span_start),
        hazu_teo: chain.words.last().is_some_and(|word| word.hazu_teo),
        dou_naru: chain
            .words
            .first()
            .is_some_and(|word| word.kind == grammar::nominal_chain::WordKind::DouNaru),
    }
}

fn copula_orphan(orphan_negative: bool, span_start: usize) -> inflection::CopulaOrphan {
    match (orphan_negative, span_start) {
        (false, _) => inflection::CopulaOrphan::Hosted,
        (true, 0) => inflection::CopulaOrphan::LineHead,
        (true, _) => inflection::CopulaOrphan::AfterNode,
    }
}
