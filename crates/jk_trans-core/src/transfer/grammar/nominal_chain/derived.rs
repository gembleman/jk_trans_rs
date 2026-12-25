use crate::transfer::bunsetsu::AcceptedPrefix;
use crate::transfer::carry_log::{self, CarryStage};
use crate::transfer::layers::StemLayers;
use crate::transfer::rule_log::SpanSite;
use super::*;
use crate::transfer::grammar::predicate_chain::head_janai::{de_as_da, negation_goes_on};
use crate::transfer::grammar::predicate_chain::stem::{ACTIVE_SURU_SUFFIX, StemRole, VoiceTail, sahen_verb_stem};
use crate::transfer::grammar::predicate_chain::voice;

pub fn interpret_possessive_de_yoi(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    let [no, de, yoi, ..] = bunsetsu.function(tokens) else {
        return None;
    };
    let head = bunsetsu.content(tokens).last()?;
    if !no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
        || !de.is_da_aux()
        || de.surface.as_ref() != "で"
        || !yoi.is_lemma(pos::ADJECTIVE, "良い")
        || semantic_class::has_sym(yoi.surface.sym(), SemClass::IkuSurface)
        || !(head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::SUFFIX_NOMINAL))
    {
        return None;
    }
    if yoi.form == CForm::CONTINUATIVE_SOKUONBIN
        && matches!(&bunsetsu.function(tokens)[3..], [ta]
            if ta.is_ta_aux()
                && ta.form.function.ends_clause())
        && !ctx.next.is_question_punct()
    {
        return None;
    }
    let start = bunsetsu.function.start + 2;
    let tail = Bunsetsu::one_token_content(
        start,
        bunsetsu.function.end,
        BunsetsuKind::Predicate,
        SegRule::Predicate,
    );
    let stem = Stem::lexical("괜찮", PredKind::Descriptive);
    let chain = interpret_suffix_adjective_chain(tokens, &tail, dictionary, ctx, None, &stem)?;
    let mut words = translate_content_words(dictionary, bunsetsu.content(tokens));
    let particles = if head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) || head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
    {
        if let Some(adnominal) = shaped_adnominal_text(dictionary, head) {
            words.last_mut()?.set_text(adnominal);
        }
        vec![
            ParticleKind::NominalizerNoAdnominal,
            ParticleKind::Instrumental,
        ]
    } else {
        vec![ParticleKind::NominalizerNo, ParticleKind::Instrumental]
    };
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        words,
        particles,
        tail: NominalTail::Predicate(chain.stem, chain.inflection),
        rule_id: "chain.possessive_de_yoi",
        effect: ChainEffect::Plain,
    })
}

fn is_iya_head(head: &Token) -> bool {
    head.is_lemma(pos::ADJECTIVAL_NOUN_GENERAL, "嫌")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LikenessSuffix {
    Ppoi,
    Rashii,
    Tarashii,
    RashiiAux,
}

impl LikenessSuffix {
    fn of(suffix: &Token) -> Option<Self> {
        if suffix.is_lemma(pos::SUFFIX_ADJECTIVAL, "ぽい") {
            return Some(Self::Ppoi);
        }
        if suffix.is_lemma(pos::SUFFIX_ADJECTIVAL, "たらしい") {
            return Some(Self::Tarashii);
        }
        if suffix.is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい") {
            return Some(Self::Rashii);
        }
        let aux = suffix.is_lemma(pos::AUX_VERB, "らしい")
            && semantic_class::has_sym(suffix.surface.sym(), SemClass::RashiiInflectedSurface);
        aux.then_some(Self::RashiiAux)
    }

    fn accepts_head(self, head: &Token) -> bool {
        head.is_nominal_word()
            || match self {
                Self::Ppoi => false,
                Self::RashiiAux => is_iya_head(head),
                Self::Rashii => head.is(pos::SYMBOL_CHARACTER) || is_iya_head(head),
                Self::Tarashii => {
                    head.is(pos::SYMBOL_CHARACTER)
                        || is_iya_head(head)
                        || head.is(pos::ADJECTIVAL_NOUN)
                }
            }
    }
}

struct LikenessStem {
    words: Vec<NominalWord>,
    text: String,
    rule_id: &'static str,
}

impl LikenessStem {
    fn absorbing_words(text: String, rule_id: &'static str) -> Self {
        Self { words: Vec::new(), text, rule_id }
    }
}

fn rashii_stem(head: &Token, content_tokens: &[Token], noun: &str) -> String {
    match head.lemma.as_ref() {
        "嫌" => "야하".to_owned(),
        "女性" => format!("{noun}스럽"),
        _ => suffix_rashii_stem(content_tokens, noun),
    }
}

fn rashii_aux_text(noun: &str, past_aux: bool) -> String {
    if past_aux { format!("{noun}이었던 것 같") } else { format!("{noun}인 것 같") }
}

fn likeness_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    head: &Token,
    likeness: LikenessSuffix,
    past_aux: bool,
) -> Option<LikenessStem> {
    let lexical = if likeness == LikenessSuffix::Ppoi {
        lexical_ppoi_stem(content_tokens)
    } else {
        None
    };
    let words = translate_content_words(dictionary, content_tokens);
    if let Some(lexical) = lexical {
        return Some(LikenessStem::absorbing_words(lexical.text, "chain.ppoi_lexical_tail"));
    }
    let noun = join_nominal_words(&words)?;
    let (text, rule_id) = match likeness {
        LikenessSuffix::Ppoi => {
            return Some(LikenessStem { words, text: "같".to_owned(), rule_id: "chain.ppoi_tail" });
        }
        LikenessSuffix::RashiiAux if is_iya_head(head) => {
            ("야하".to_owned(), "chain.rashii_suffix_tail")
        }
        LikenessSuffix::RashiiAux => (rashii_aux_text(&noun, past_aux), "chain.rashii_aux_tail"),
        LikenessSuffix::Tarashii => (tarashii_stem(head, &noun)?, "chain.rashii_suffix_tail"),
        LikenessSuffix::Rashii => {
            (rashii_stem(head, content_tokens, &noun), "chain.rashii_suffix_tail")
        }
    };
    Some(LikenessStem::absorbing_words(text, rule_id))
}

fn opens_with_datta_rashii(function: &[Token]) -> bool {
    matches!(function, [da, ta, rashii, _, ..]
        if da.is_copula(CopulaForm::PlainPast)
            && ta.is_ta_aux_surface()
            && rashii.is_lemma(pos::AUX_VERB, "らしい"))
}

pub fn interpret_suffix_adjective_nominal(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    if bunsetsu.kind != BunsetsuKind::Nominal || bunsetsu.merged_from.is_some() {
        return None;
    }
    let function = bunsetsu.function(tokens);
    let past_aux = opens_with_datta_rashii(function);
    let offset = if past_aux { 2 } else { 0 };
    let [suffix, _, ..] = &function[offset..] else {
        return None;
    };
    let content_tokens = bunsetsu.content(tokens);
    let last = content_tokens.last()?;
    let likeness = LikenessSuffix::of(suffix).filter(|likeness| likeness.accepts_head(last))?;
    let LikenessStem { words, text, rule_id } =
        likeness_stem(dictionary, content_tokens, last, likeness, past_aux)?;
    let stem = Stem::lexical(text, PredKind::Descriptive);
    let suffix_start = bunsetsu.function.start + offset;
    let tail = Bunsetsu::one_token_content(
        suffix_start,
        bunsetsu.function.end,
        BunsetsuKind::Predicate,
        SegRule::Predicate,
    );
    let chain = interpret_suffix_adjective_chain(tokens, &tail, dictionary, ctx, None, &stem)?;
    Some(NominalChainMatch {
        words,
        tail: NominalTail::Predicate(chain.stem, chain.inflection),
        rule_id,
        ..Default::default()
    })
}

pub fn interpret_orphan_rashiku_nai(
    tokens: &[Token],
    segment: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    if segment.kind != BunsetsuKind::Independent
        || segment.own_op() != Some(ConstructionOp::RashikuNai)
    {
        return None;
    }
    if let Some(index) = segment.span.start.checked_sub(1) {
        let previous = &tokens[index];
        if !(previous.is(pos::SUPPLEMENTARY_SYMBOL)
            || previous.is(pos::INTERJECTION)
            || crate::transfer::bunsetsu::starts_rashii_without_noun(tokens, segment.span.start))
        {
            return None;
        }
    }
    let start = segment.span.start;
    let stem = Stem::new("답".to_owned(), PredKind::Descriptive);
    let tail = Bunsetsu::one_token_content(
        start,
        segment.span.end,
        BunsetsuKind::Predicate,
        SegRule::Predicate,
    );
    let chain = interpret_suffix_adjective_chain(tokens, &tail, dictionary, ctx, None, &stem)?;
    Some(NominalChainMatch {
        tail: NominalTail::Predicate(chain.stem, chain.inflection),
        rule_id: "chain.rashii_orphan_nai",
        ..Default::default()
    })
}

pub fn derived_verb_base_stem(dictionary: &Dictionary, verb: &Token) -> Option<Stem> {
    let entry = realize_content_word(dictionary, verb)?;
    if !entry.shape.has(GlossShape::PREDICATE) || entry.shape.has(GlossShape::PUNCT) {
        return None;
    }
    Stem::from_entry(entry, PredKind::Action)
}

pub fn ppanashi_text(
    dictionary: &Dictionary,
    content: &[Token],
    carried: Option<&AcceptedPrefix>,
    site: SpanSite<'_>,
) -> Option<(String, PpanashiForm)> {
    let [verb, last] = content else {
        return None;
    };
    if !(verb.is(pos::VERB) && last.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "放し")) {
        return None;
    }
    let stage = CarryStage::PpanashiText;
    let lexical = match_compound_noun_carried(dictionary, content, 0, stage, carried, site);
    if let Some((word, 2)) = lexical
        && gloss_shape::ends_chae(&word.korean)
    {
        let transitive = gloss_shape::ends_keep_chae(&word.korean);
        let keizoku = gloss_shape::starts_keizoku(&word.korean);
        return Some((word.korean, PpanashiForm::LexicalChae { transitive, keizoku }));
    }
    let stem = derived_verb_base_stem(dictionary, verb)?;
    if is_progressive_result_state_content(std::slice::from_ref(verb)) {
        return Some((format!("{} 있는 채", stem.a_form()), PpanashiForm::ResultState));
    }
    if semantic_class::has_sym(verb.lemma.sym(), SemClass::PpanashiIntransitiveLemma) {
        return Some((format!("{} 있는 채", stem.attach("고")), PpanashiForm::Intransitive));
    }
    Some((format!("{} 둔 채", stem.a_form()), PpanashiForm::KeepTransitive))
}

const PLAIN_PROGRESSIVE: PpanashiForm = PpanashiForm::Progressive { suru_bare: false };

fn is_suru_of_any_verb_class(token: &Token) -> bool {
    token.is(pos::VERB) && token.lemma.as_ref() == "為る"
}

fn result_state_progressive(verb: &Token, entry: EntryRef<'_>) -> Option<(String, PpanashiForm)> {
    let text = if verb.lemma.as_ref() == "寝る" {
        "계속 누워 있는 채".to_owned()
    } else if semantic_class::has_sym(verb.lemma.sym(), SemClass::KomoruVerb) {
        "계속 틀어박혀 있는 채".to_owned()
    } else {
        let stem = Stem::from_entry(entry, PredKind::Action)?;
        format!("계속 {} 있는 채", stem.a_form())
    };
    Some((text, PpanashiForm::ResultState))
}

fn verb_progressive(dictionary: &Dictionary, verb: &Token) -> Option<(String, PpanashiForm)> {
    if semantic_class::has_sym(verb.lemma.sym(), SemClass::PpanashiTransitiveKeep)
        || is_progressive_result_state_content(std::slice::from_ref(verb))
    {
        return None;
    }
    let entry = realize_content_word(dictionary, verb)?;
    if !entry.shape.has(GlossShape::PREDICATE) || entry.shape.has(GlossShape::PUNCT) {
        return None;
    }
    if semantic_class::has_sym(verb.lemma.sym(), SemClass::PpanashiResultStateLemma) {
        return result_state_progressive(verb, entry);
    }
    if entry.kind == Some(PredKind::Descriptive) {
        let stem = Stem::from_entry(entry, PredKind::Descriptive)?;
        let text = format!("계속 {} 상태", stem.attach_eu("ㄴ"));
        return Some((text, PpanashiForm::DescriptiveState));
    }
    let stem = derived_verb_base_stem(dictionary, verb)?;
    Some((format!("계속 {} 중", stem.attach("는")), PLAIN_PROGRESSIVE))
}

fn suru_noun_progressive(
    dictionary: &Dictionary,
    noun: &Token,
) -> Option<(String, PpanashiForm)> {
    let words = translate_content_words(dictionary, std::slice::from_ref(noun));
    if words.iter().any(|word| word.unknown) {
        return None;
    }
    let noun = join_nominal_words(&words)?;
    Some((format!("계속 {noun}하는 중"), PLAIN_PROGRESSIVE))
}

fn sahen_verb_progressive(dictionary: &Dictionary, head: &[Token]) -> Option<(String, PpanashiForm)> {
    let stem = sahen_verb_stem(
        dictionary,
        head,
        &mut Vec::new(),
        ACTIVE_SURU_SUFFIX,
        PredKind::Action,
        VoiceTail::Absent,
        StemRole::Base,
    )?;
    Some((format!("계속 {} 중", stem.attach("는")), PLAIN_PROGRESSIVE))
}

fn modified_sahen_progressive(dictionary: &Dictionary, head: &[Token]) -> Option<(String, PpanashiForm)> {
    let modifiers = &head[..head.len() - 2];
    let compound_at = modifiers
        .iter()
        .rposition(|token| is_counter_pos(token) || token.is(pos::ADVERBIAL_CAPABLE))
        .map_or(0, |at| at + 1);
    let (adverbial, compound) = head.split_at(compound_at);
    let (progressive, form) = sahen_verb_progressive(dictionary, compound)?;
    if adverbial.is_empty() {
        return Some((progressive, form));
    }
    let words = translate_content_words(dictionary, adverbial);
    if words.iter().any(|word| word.unknown) {
        return None;
    }
    Some((format!("{} {progressive}", join_nominal_words(&words)?), form))
}

fn noun_progressive(dictionary: &Dictionary, noun: &Token) -> Option<(String, PpanashiForm)> {
    let mut verb = noun.clone();
    verb.pos = pos!("動詞-一般");
    verb.lemma = format!("{}る", noun.surface.as_ref()).into();
    if let Some(stem) = derived_verb_base_stem(dictionary, &verb) {
        return Some((format!("계속 {} 중", stem.attach("는")), PLAIN_PROGRESSIVE));
    }
    suru_noun_progressive(dictionary, noun)
}

fn joined_voice_row_stem(dictionary: &Dictionary, verb: &Token, aux: &Token) -> Option<Stem> {
    let candidate = format!("{}{}", verb.surface.as_ref(), aux.lemma.as_ref());
    dictionary
        .lookup(&candidate, "動詞")
        .and_then(|entry| crate::transfer::accept_content_entry(entry, &candidate))
        .filter(|entry| {
            entry.shape.has(GlossShape::PREDICATE) && !entry.shape.has(GlossShape::PUNCT)
        })
        .and_then(|entry| Stem::from_entry(entry, PredKind::Action))
}

fn passive_progressive(
    dictionary: &Dictionary,
    verb: &Token,
    aux: &Token,
) -> Option<(String, PpanashiForm)> {
    if is_suru_of_any_verb_class(verb) {
        return Some(("계속 당하는 중".to_owned(), PpanashiForm::PassiveProgressive));
    }
    let passive = match joined_voice_row_stem(dictionary, verb, aux) {
        Some(stem) => stem,
        None => {
            let base = derived_verb_base_stem(dictionary, verb)?;
            voice::passive_stem(&base, false, None, None)
        }
    };
    Some((format!("계속 {} 중", passive.attach("는")), PpanashiForm::PassiveProgressive))
}

fn causative_progressive(
    dictionary: &Dictionary,
    verb: &Token,
    voices: &[Token],
) -> Option<(String, PpanashiForm)> {
    let (causative, passive) = voices.split_first()?;
    let caused = match joined_voice_row_stem(dictionary, verb, causative) {
        Some(stem) => stem,
        None => {
            let base = derived_verb_base_stem(dictionary, verb)?;
            voice::causative_stem(&base, false)
        }
    };
    let undergone = match passive {
        [] => caused,
        _ => voice::passive_stem(&caused, false, None, None),
    };
    Some((format!("계속 {} 중", undergone.attach("는")), PLAIN_PROGRESSIVE))
}

fn suru_voice_progressive(
    dictionary: &Dictionary,
    noun: &Token,
    voice_aux: &Token,
) -> Option<(String, PpanashiForm)> {
    let words = translate_content_words(dictionary, std::slice::from_ref(noun));
    if words.iter().any(|word| word.unknown) {
        return None;
    }
    let noun = join_nominal_words(&words)?;
    let (voiced, form) = if voice_aux.is_causative_aux() {
        ("시키는", PLAIN_PROGRESSIVE)
    } else {
        ("당하는", PpanashiForm::PassiveProgressive)
    };
    Some((format!("계속 {noun}{voiced} 중"), form))
}

pub fn ppanashi_progressive_text(
    dictionary: &Dictionary,
    content: &[Token],
    site: SpanSite<'_>,
) -> Option<(String, PpanashiForm)> {
    let (last, head) = content.split_last()?;
    if !last.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "放し") {
        return None;
    }
    let whole = match_compound_noun(dictionary, content, 0, site);
    if matches!(whole, Some((_, len)) if len == content.len()) {
        return None;
    }
    match head {
        [verb] if is_suru_of_any_verb_class(verb) => {
            Some(("계속 하는 중".to_owned(), PpanashiForm::Progressive { suru_bare: true }))
        }
        [verb] if verb.is(pos::VERB) => verb_progressive(dictionary, verb),
        [noun] if noun.is(pos::NOUN) => noun_progressive(dictionary, noun),
        [noun, suru] if is_suru_of_any_verb_class(suru) && noun.is(pos::NOUN) => {
            sahen_verb_progressive(dictionary, head).or_else(|| suru_noun_progressive(dictionary, noun))
        }
        [noun, suru, aux] if is_suru_of_any_verb_class(suru) && noun.is(pos::NOUN) => {
            suru_voice_progressive(dictionary, noun, aux)
        }
        [_, .., noun, suru] if is_suru_of_any_verb_class(suru) && noun.is(pos::NOUN) => {
            modified_sahen_progressive(dictionary, head)
        }
        [verb, voices @ ..] if verb.is(pos::VERB) && voices.first().is_some_and(Token::is_causative_aux) => {
            causative_progressive(dictionary, verb, voices)
        }
        [verb, aux] if verb.is(pos::VERB) && aux.is(pos::AUX_VERB) => {
            passive_progressive(dictionary, verb, aux)
        }
        _ => None,
    }
}

pub fn apply_derived_tail(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
    quote_next: QuoteNextContext<'_>,
) {
    if bunsetsu.rule_id == SegRule::DictCompound
        && tokens[..bunsetsu.content.end]
            .last()
            .is_some_and(|last| last.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "過ぎ"))
        && matches!(
            bunsetsu.function(tokens),
            [ni] if ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI
        )
        && matches!(chain.tail, NominalTail::Copula(_))
    {
        chain.tail = NominalTail::None;
        chain.particles = vec![ParticleKind::Dative { personal: false }];
        return;
    }
    if let [head] = bunsetsu.content(tokens)
        && crate::transfer::bunsetsu::is_kana_ippai_noun(head)
        && matches!(bunsetsu.function(tokens), [no] if no.is_surface(pos::CASE_PARTICLE, "の"))
        && chain.tail == NominalTail::None
        && chain.particles == [ParticleKind::Genitive]
        && let Some(word) = chain.words.last_mut()
        && word.is_sourced(&["一杯"], LexVia::ShapedRoot)
    {
        word.set_text("가득한");
        chain.particles.clear();
        return;
    }
    if let [head] = bunsetsu.content(tokens)
        && crate::transfer::bunsetsu::is_kana_ippai_noun(head)
        && matches!(bunsetsu.function(tokens), [de] if de.is_surface(pos::CASE_PARTICLE, "で"))
        && chain.tail == NominalTail::None
        && chain.particles == [ParticleKind::Instrumental]
        && let Some(word) = chain.words.last_mut()
        && word.is_sourced(&["一杯"], LexVia::ShapedRoot)
    {
        word.set_text("가득해서");
        chain.particles.clear();
        return;
    }
    if !matches!(bunsetsu.own_op(), Some(ConstructionOp::Derived(_))) {
        return;
    }
    let [only] = bunsetsu.function(tokens) else {
        return;
    };
    let Some(word) = chain.words.last_mut() else {
        return;
    };
    let progressive = matches!(
        word.ppanashi(),
        Some((
            PpanashiForm::Progressive { .. }
                | PpanashiForm::PassiveProgressive
                | PpanashiForm::DescriptiveState,
            _
        ))
    );
    let is_ppanashi = word.ppanashi().is_some();
    if only.is_da_aux() && only.form == CForm::CONTINUATIVE_NI {
        if quote_next.next_is_naru() && matches!(chain.tail, NominalTail::Copula(_)) {
            chain.tail = NominalTail::None;
            chain.particles = vec![ParticleKind::Complement];
        }
    } else if only.is_da_aux()
        && only.surface.as_ref() == "で"
        && !quote_next.is_comma()
        && !progressive
        && matches!(chain.tail, NominalTail::Copula(_))
    {
        let josa = crate::hangul::josa_ro(&word.korean);
        word.push_text(josa);
        chain.tail = NominalTail::None;
    } else if is_ppanashi
        && only.is_surface(pos::CASE_PARTICLE, "の")
        && chain.particles == [ParticleKind::Genitive]
    {
        chain.particles.clear();
        chain.tail = NominalTail::Copula(Inflection::plain(
            FrameEnding::ADNOMINAL,
            "chain.derived_adnominal",
        ));
    }
}

pub fn interpret_garu_nominal(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    if bunsetsu.kind != BunsetsuKind::Nominal || bunsetsu.merged_from.is_some() {
        return None;
    }
    let [garu, ..] = bunsetsu.function(tokens) else {
        return None;
    };
    if !garu.is_lemma(pos::SUFFIX_VERBAL, "がる") || !garu.surface.starts_with('が') {
        return None;
    }
    let [head] = bunsetsu.content(tokens) else {
        return None;
    };
    let shaped_head = head.is(pos::ADJECTIVAL_NOUN)
        || matches!(head.pos.as_ref(), "名詞-普通名詞-形状詞可能" | "名詞-普通名詞-サ変形状詞可能");
    if !shaped_head {
        return None;
    }
    let passive = bunsetsu.function(tokens).get(1).is_some_and(|next| {
        next.is_passive_aux()
    });
    let (text, content_len) = if passive {
        (shaped_adjective_stem(dictionary, head)?.attach("게 여겨지"), 2)
    } else if head.lemma.as_ref() == "粋" {
        ("허세 부리".to_owned(), 1)
    } else {
        (format!("{}하", shaped_adjective_stem(dictionary, head)?.a_form()), 1)
    };
    derived_verb_nominal(tokens, bunsetsu, dictionary, ctx, text, content_len, "chain.garu_shaped")
}

pub fn derived_verb_nominal(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    text: String,
    content_len: usize,
    rule_id: &'static str,
) -> Option<NominalChainMatch> {
    let stem = Stem::regular(text, PredKind::Action);
    let start = bunsetsu.function.start;
    let tail = Bunsetsu::leaf(
        start,
        start + content_len,
        bunsetsu.function.end,
        BunsetsuKind::Predicate,
        SegRule::Predicate,
    );
    let chain = interpret_suffix_adjective_chain(tokens, &tail, dictionary, ctx, None, &stem)?;
    Some(NominalChainMatch {
        tail: NominalTail::Predicate(chain.stem, chain.inflection),
        rule_id,
        ..Default::default()
    })
}

pub fn interpret_buru_nominal(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    if bunsetsu.kind != BunsetsuKind::Nominal || bunsetsu.merged_from.is_some() {
        return None;
    }
    let [buru, ..] = bunsetsu.function(tokens) else {
        return None;
    };
    let function = bunsetsu.function(tokens);
    let surface_ok = match buru.surface.as_ref() {
        "ぶる" => true,
        word if semantic_class::has(word, SemClass::BuruInflectedSurface) => function.len() > 1,
        _ => false,
    };
    if !buru.is_lemma(pos::SUFFIX_VERBAL, "振る")
        || !surface_ok
        || function.get(1).is_some_and(|next| {
            next.is_passive_aux()
        })
    {
        return None;
    }
    let content_tokens = bunsetsu.content(tokens);
    let last = content_tokens.last()?;
    let text = if last.lemma.as_ref() == "勿体" {
        "뜸 들이".to_owned()
    } else if last.is(pos::ADJECTIVAL_NOUN_LIKE) {
        let [head] = content_tokens else {
            return None;
        };
        format!("{} 척하", shaped_adjective_stem(dictionary, head)?.attach_eu("ㄴ"))
    } else if last.is(pos::NOUN) && !semantic_class::has_sym(last.surface.sym(), SemClass::BuruHitObject) {
        let words = translate_content_words(dictionary, content_tokens);
        if words.iter().any(|word| word.unknown) {
            return None;
        }
        format!("{}인 척하", join_nominal_words(&words)?)
    } else {
        return None;
    };
    derived_verb_nominal(tokens, bunsetsu, dictionary, ctx, text, 1, "chain.buru_nominal")
}

pub use crate::transfer::lexicon::SHAPED_POS;

const DISCOURSE_ADVERB_POS: &str = "副詞";

pub const HI_ADVERB_ROOTS: [&str; 21] = [
    "조용", "적당", "충분", "완전", "단순", "특별", "소중", "완벽", "긴밀", "열심", "불쌍", "얌전", "무사",
    "자세", "정확", "소홀", "무한", "당연", "꾸준", "아득", "상당",
];

pub fn hi_adverb(stem: &str) -> Option<String> {
    let root = stem.strip_suffix('하')?;
    HI_ADVERB_ROOTS.contains(&root).then(|| format!("{root}히"))
}

pub fn discourse_adverb_desu_ne_tail(
    dictionary: &Dictionary,
    content_surface: &str,
    function_tokens: &[Token],
    quote_next: QuoteNextContext<'_>,
    bunsetsu: &Bunsetsu,
) -> Option<NominalChainMatch> {
    if !semantic_class::has(content_surface, SemClass::SentenceAdverbSurface) {
        return None;
    }
    let content_len = bunsetsu.content.end - bunsetsu.content.start;
    let found = carry_log::lookup_once(
        CarryStage::DerivedLookup,
        bunsetsu.accepted.as_ref(),
        dictionary,
        content_len,
        || {
            dictionary
                .phrase(content_surface)
                .or_else(|| dictionary.lookup(content_surface, DISCOURSE_ADVERB_POS))
        },
    );
    let korean = found?.korean;
    let boundary =
        quote_next.is_final_or_comma();
    if !boundary {
        return None;
    }
    if let [ne] = function_tokens
        && ne.is_lemma(pos::FINAL_PARTICLE, "ね")
        && content_surface != "まあ"
    {
        return Some(NominalChainMatch::fixed(
            format!("{korean} 말이야"),
            "lex.discourse_adverb_tail",
        ));
    }
    let (polite, rest): (bool, &[Token]) = match function_tokens {
        [first, rest @ ..]
            if first.is_copula(CopulaForm::Polite) =>
        {
            (true, rest)
        }
        [first, rest @ ..] if first.is_copula(CopulaForm::Plain) => {
            (false, rest)
        }
        _ => return None,
    };
    let has_ne_tail = match rest {
        [ne] => ne.is_lemma(pos::FINAL_PARTICLE, "ね"),
        [yo, ne] => yo.is_lemma(pos::FINAL_PARTICLE, "よ") && ne.is_lemma(pos::FINAL_PARTICLE, "ね"),
        _ => false,
    };
    if !has_ne_tail {
        return None;
    }
    let tail_word = if polite { "말이죠" } else { "말이야" };
    Some(NominalChainMatch::fixed(format!("{korean} {tail_word}"), "lex.discourse_adverb_tail"))
}

#[derive(Clone, Copy)]
struct KaraCause {
    past: bool,
    len: usize,
    asked: bool,
}

fn is_kara_token(token: &Token) -> bool {
    token.surface.as_ref() == "から" && (token.is(pos::CONJUNCTIVE_PARTICLE) || token.is(pos::CASE_PARTICLE))
}

struct NegationBody {
    words: Vec<NominalWord>,
    particles: Vec<ParticleKind>,
    stem: Stem,
    bare_copula: bool,
}

impl NegationBody {
    fn stem_only(stem: Stem) -> Self {
        Self { words: Vec::new(), particles: Vec::new(), stem, bare_copula: false }
    }
}

fn kara_cause_prefix(function: &[Token]) -> Option<KaraCause> {
    match function {
        [da, kara, ..]
            if da.is_copula(CopulaForm::Plain) && is_kara_token(kara) =>
        {
            Some(KaraCause { past: false, len: 2, asked: false })
        }
        [da, ta, kara, ..]
            if da.is_copula(CopulaForm::PlainPast)
                && ta.is_ta_aux_surface() && is_kara_token(kara) =>
        {
            Some(KaraCause { past: true, len: 3, asked: false })
        }
        _ => None,
    }
}

fn is_nominalized_before_particle(after_nai: &[Token]) -> bool {
    let after_tense = match after_nai {
        [ta, rest @ ..] if ta.is_lemma(pos::AUX_VERB, "た") => rest,
        rest => rest,
    };
    matches!(
        after_tense,
        [no, particle, ..]
            if no.is_lemma(pos::NOMINALIZING_PARTICLE, "の")
                && (particle.is(pos::BINDING_PARTICLE)
                    || particle.is(pos::CASE_PARTICLE)
                    || particle.is(pos::ADVERBIAL_PARTICLE))
    )
}

fn nai_offset(body: &[Token], lead: usize, demonstrative: bool) -> Option<usize> {
    let licensed = |rest: &[Token]| lead > 0 || !rest.is_empty();
    match body {
        [ja, nai, rest @ ..]
            if ja.is_da_aux()
                && ja.surface.as_ref() == "じゃ"
                && nai.is_nai_adjective()
                && licensed(rest) =>
        {
            Some(1)
        }
        [de, wa, nai, rest @ ..]
            if de.is_da_aux()
                && de.surface.as_ref() == "で"
                && wa.is_lemma(pos::BINDING_PARTICLE, "は")
                && nai.is_nai_adjective()
                && licensed(rest) =>
        {
            Some(2)
        }
        [de, nai, rest @ ..]
            if (demonstrative
                || is_nominalized_before_particle(rest)
                || rest.first().is_some_and(Token::is_ni_case_or_copula))
                && de.is_da_aux()
                && de.surface.as_ref() == "で"
                && nai.is_nai_adjective()
                && licensed(rest) =>
        {
            Some(1)
        }
        _ => None,
    }
}

fn shaped_negation_base(dictionary: &Dictionary, head: &Token, content_tokens: &[Token]) -> Option<Stem> {
    if !head.is(pos::ADJECTIVAL_NOUN_LIKE) || content_tokens.len() != 1 {
        return None;
    }
    shaped_adjective(dictionary, head)?.stem()
}

fn dokoro_noun(dictionary: &Dictionary, head: &Token, content_tokens: &[Token]) -> Option<String> {
    if !(head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::ADJECTIVAL_NOUN)) {
        return None;
    }
    let words = translate_content_words(dictionary, content_tokens);
    let noun = join_nominal_words(&words)?;
    let quantity = content_tokens.iter().any(|token| token.is(pos::NOUN_NUMERAL) || token.is(pos::NOUN_COMMON_COUNTER_CAPABLE));
    Some(if head.is(pos::NOUN_COMMON_SURU_CAPABLE) && !quantity {
        format!("{noun}할 때")
    } else {
        format!("{noun} 정도")
    })
}

fn dokoro_negation(dictionary: &Dictionary, head: &Token, content_tokens: &[Token]) -> Option<NegationBody> {
    let noun = dokoro_noun(dictionary, head, content_tokens)?;
    Some(NegationBody::stem_only(
        Stem::new(format!("{noun}가 아니"), PredKind::Descriptive).marked(PredOp::Negate(NegKind::Copula)),
    ))
}

fn dokoro_existence_negation(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    function: &[Token],
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    let (dokoro, tail) = function.split_first()?;
    let (inflection, _) = existence_negation_inflection(dokoro, tail, ctx)?;
    let noun = dokoro_noun(dictionary, content_tokens.last()?, content_tokens)?;
    Some(NominalChainMatch {
        words: vec![NominalWord::plain(noun, "chain.dokoro_existence_negation")],
        tail: NominalTail::Copula(inflection),
        rule_id: "chain.dokoro_existence_negation",
        ..Default::default()
    })
}

fn existence_negation_inflection(
    before: &Token,
    tail: &[Token],
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<(Inflection, usize)> {
    let mut tail = tail.to_vec();
    let negative_at = match tail.as_slice() {
        [ja, ..] if ja.is_ja_contracted() => 1,
        [de, wa, ..] if de.is_da_aux() && de.surface.as_ref() == "で" && wa.is_lemma(pos::BINDING_PARTICLE, "は") => 2,
        _ => return None,
    };
    if !tail.get(negative_at).is_some_and(|ari| ari.is(pos::VERB) && ari.lemma.as_ref() == "有る") {
        return None;
    }
    if negative_at == 2 {
        de_as_da(&mut tail[0]);
    }
    let inflection = interpret_ja_tail_after_head(before, &tail, ctx.next.quote_next())
        .filter(|found| found.polarity == Polarity::Negative)?;
    Some((inflection, negative_at))
}

fn kara_existence_negation(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    shaped_base: Option<&Stem>,
    function: &[Token],
    cause: KaraCause,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    let tail = &function[cause.len..];
    let (inflection, negative_at) = existence_negation_inflection(&function[cause.len - 1], tail, ctx)?;
    let asked = cause.asked && !negation_goes_on(&tail[negative_at + 1..]);
    let base = match shaped_base {
        Some(base) => base.clone(),
        None => {
            let words = translate_content_words(dictionary, content_tokens);
            Stem::regular(format!("{}이", join_nominal_words(&words)?), PredKind::Copula)
        }
    };
    let noun = if asked { format!("{} 그런 거", base.cause_form(crate::hangul::has_coda)) } else { format!("{} 때문", base.attach("기")) };
    Some(NominalChainMatch {
        words: vec![NominalWord::plain(noun, "chain.kara_existence_negation")],
        tail: NominalTail::Copula(inflection),
        rule_id: "chain.kara_existence_negation",
        ..Default::default()
    })
}

fn headed_negation(body: NegationBody, head: NominalChainMatch) -> NominalChainMatch {
    let mut words = body.words;
    if let Some(last) = words.last_mut() {
        for particle in body.particles {
            let josa = if particle == ParticleKind::Topic {
                crate::hangul::josa(&last.korean, "은", "는")
            } else {
                crate::hangul::josa(&last.korean, "이", "가")
            };
            last.push_text(josa);
        }
    }
    words.extend(head.words);
    NominalChainMatch { words, rule_id: "chain.ja_nai_delegate", ..head }
}

fn kara_negation(
    dictionary: &Dictionary,
    head: &Token,
    content_tokens: &[Token],
    shaped_base: Option<Stem>,
    cause: KaraCause,
) -> Option<NegationBody> {
    if !(head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::ADJECTIVAL_NOUN) || head.is(pos::SUFFIX_NOMINAL)) {
        return None;
    }
    let stem = if let Some(base) = shaped_base {
        if gloss_shape::stem_ends_copula_i(&base.text) {
            return None;
        }
        let (base, join, tail) = if cause.asked {
            (base, Join::A, "서 그런 거 아니")
        } else if cause.past {
            (base.past(), Join::Go, "기 때문이 아니")
        } else {
            (base, Join::Go, "기 때문이 아니")
        };
        let layer = Layer::new(LayerOp::Negate(NegKind::Copula), join, tail, PredKind::Descriptive);
        Stem::layered(&base, layer)
    } else {
        let words = translate_content_words(dictionary, content_tokens);
        let noun = join_nominal_words(&words)?;
        let negated = if cause.asked {
            format!("{noun}{} 그런 거 아니", crate::hangul::josa(&noun, "이라서", "라서"))
        } else if cause.past {
            format!("{noun}{}기 때문이 아니", crate::hangul::copula_past_stem(&noun))
        } else {
            format!("{noun}이기 때문이 아니")
        };
        Stem::new(negated, PredKind::Descriptive)
            .marked(PredOp::Negate(NegKind::Copula))
    };
    Some(NegationBody::stem_only(stem))
}

fn shaped_negation(base: Stem) -> Option<NegationBody> {
    if gloss_shape::stem_ends_copula_i(&base.text) {
        return None;
    }
    Some(NegationBody::stem_only(negate_stem_layered(&base)))
}

fn bare_noun_negation(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    head: &Token,
    content_tokens: &[Token],
) -> Option<NegationBody> {
    let words = translate_content_words(dictionary, content_tokens);
    let noun = join_nominal_words(&words)?;
    let particle = negated_copula_subject_kind(&noun);
    if head.is(pos::NOUN_AUX_STEM) || (head.lemma.as_ref() == "そう" && content_tokens.len() == 1) {
        return None;
    }
    let mut words = words;
    let particles = if let [only] = content_tokens
        && only.is_lemma(pos::NOUN, "訳")
        && (previous_licenses_wake_formal_nominal(tokens, bunsetsu)
            || bunsetsu.content.start.checked_sub(1).is_some_and(|before| {
                tokens[before].is(pos::PARTICLE)
                    && semantic_class::has_sym(tokens[before].surface.sym(), SemClass::ToTteSurface)
            }))
        && let Some(word) = words.first_mut()
    {
        word.set_text("게");
        Vec::new()
    } else {
        vec![particle]
    };
    Some(NegationBody {
        words,
        particles,
        stem: Stem::new("아니", PredKind::Descriptive).marked(PredOp::Negate(NegKind::Copula)),
        bare_copula: true,
    })
}

fn nai_tail_bunsetsu(bunsetsu: &Bunsetsu, nai_at: usize) -> Bunsetsu {
    Bunsetsu::one_token_content(
        nai_at,
        bunsetsu.function.end,
        BunsetsuKind::Predicate,
        SegRule::Predicate,
    )
}

fn is_naku_te_final_tail(tokens: &[Token], nai_at: usize, function_end: usize) -> bool {
    semantic_class::has_sym(tokens[nai_at].surface.sym(), SemClass::NakuSurface)
        && matches!(
            tokens.get(nai_at + 1..function_end),
            Some([te, finals @ ..])
                if te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て")
                    && finals.iter().all(|t| t.is(pos::FINAL_PARTICLE) && semantic_class::has_sym(t.lemma.sym(), SemClass::FinalNeNaYoSaZo))
        )
}

pub fn interpret_ja_nai_delegate(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    if !matches!(bunsetsu.kind, BunsetsuKind::Nominal | BunsetsuKind::Adverbial) || bunsetsu.merged_from.is_some() {
        return None;
    }
    let demonstrative_base = match bunsetsu.content(tokens) {
        [head] if bunsetsu.kind == BunsetsuKind::Adverbial => Some(demonstrative_adverb_stem(dictionary, head)?),
        _ if bunsetsu.kind == BunsetsuKind::Adverbial => return None,
        _ => None,
    };
    let function = bunsetsu.function(tokens);
    let dokoro = function.first().is_some_and(|token| token.is_lemma(pos::ADVERBIAL_PARTICLE, "どころ"));
    let kara_cause = kara_cause_prefix(function);
    let lead = if dokoro { 1 } else { kara_cause.as_ref().map_or(0, |cause| cause.len) };
    if demonstrative_base.is_some() && has_negative_te(function) {
        return None;
    }
    let offset = nai_offset(&function[lead..], lead, demonstrative_base.is_some()).map(|at| at + lead);
    if offset.is_none() && dokoro {
        return dokoro_existence_negation(dictionary, bunsetsu.content(tokens), function, ctx);
    }
    if offset.is_none() && let Some(cause) = kara_cause && !cause.past {
        let content_tokens = bunsetsu.content(tokens);
        let head = content_tokens.last()?;
        let shaped_base = shaped_negation_base(dictionary, head, content_tokens);
        let asked = ctx.next.is_question_punct() && !function.iter().any(Token::is_copula_volitional);
        let cause = KaraCause { asked, ..cause };
        return kara_existence_negation(dictionary, content_tokens, shaped_base.as_ref(), function, cause, ctx);
    }
    let offset = offset?;
    if lead == 0 && crate::transfer::grammar::is_question_quote(function) && ctx.next.is_final() {
        return None;
    }
    let content_tokens = bunsetsu.content(tokens);
    let head = content_tokens.last()?;
    let shaped_base = demonstrative_base.or_else(|| shaped_negation_base(dictionary, head, content_tokens));
    let body = if dokoro {
        dokoro_negation(dictionary, head, content_tokens)?
    } else if let Some(cause) = kara_cause {
        let asked = ctx.next.is_question_punct()
            && !function.iter().any(Token::is_copula_volitional)
            && !negation_goes_on(&function[offset + 1..]);
        kara_negation(dictionary, head, content_tokens, shaped_base, KaraCause { asked, ..cause })?
    } else if let Some(base) = shaped_base {
        shaped_negation(base)?
    } else if head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::SUFFIX_NOMINAL) {
        bare_noun_negation(tokens, bunsetsu, dictionary, head, content_tokens)?
    } else {
        return None;
    };
    let nai_at = bunsetsu.function.start + offset;
    let tail = nai_tail_bunsetsu(bunsetsu, nai_at);
    let chain = interpret_suffix_adjective_chain(tokens, &tail, dictionary, ctx, None, &body.stem)?;
    if let Some(head) = chain.nominal_copula_head() {
        return Some(headed_negation(body, head));
    }
    let mut inflection = chain.inflection;
    if body.bare_copula && is_naku_te_final_tail(tokens, nai_at, bunsetsu.function.end) {
        inflection.replace_ending(ir::AND_REPLACE);
    }
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: body.words,
        particles: body.particles,
        tail: NominalTail::Predicate(chain.stem, inflection),
        rule_id: "chain.ja_nai_delegate",
    })
}

fn opens_quotation(rest: &[Token]) -> bool {
    matches!(rest, [to, ..] if to.is(pos::CASE_PARTICLE) && to.surface.as_ref() == "と")
}

pub(super) fn past_copula_shaped_base(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    head: &Token,
    datta: &Token,
    owned_by_modifier: bool,
) -> Option<Stem> {
    if content_tokens.len() == 1 {
        if !head.is(pos::ADJECTIVAL_NOUN_LIKE) {
            return None;
        }
        return shaped_adjective(dictionary, head)?.stem();
    }
    if !reads_joined_shaped(dictionary, content_tokens, datta, !owned_by_modifier) {
        return None;
    }
    shaped_adjective(dictionary, &prefixed_shaped_head(content_tokens)?)?.stem()
}

#[derive(Clone, Copy)]
struct ExtentLead {
    len: usize,
    gloss: &'static str,
}

impl ExtentLead {
    const NONE: Self = Self { len: 0, gloss: "" };

    fn of(kind: BunsetsuKind, function: &[Token]) -> Self {
        let [particle, ..] = function else {
            return Self::NONE;
        };
        if kind != BunsetsuKind::Nominal || !particle.is(pos::ADVERBIAL_PARTICLE) {
            return Self::NONE;
        }
        match particle.surface.as_ref() {
            "くらい" if particle.lemma_untagged() == "同じくらい" => Self { len: 1, gloss: "만큼" },
            "くらい" | "ぐらい" => Self { len: 1, gloss: " 정도" },
            "まで" => Self { len: 1, gloss: "까지" },
            _ => Self::NONE,
        }
    }
}

fn is_taro_aux(token: &Token) -> bool {
    token.is_ta_aux() && semantic_class::has_sym(token.surface.sym(), SemClass::TaroSurface)
}

struct CopulaOpening<'t> {
    copula: &'t Token,
    inflected_at: usize,
}

fn copula_opening(function: &[Token]) -> Option<CopulaOpening<'_>> {
    dearu_before_ni(function)
        .or_else(|| past_copula_opening(function).map(|copula| CopulaOpening { copula, inflected_at: 0 }))
}

pub fn reads_as_past_copula(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let function = bunsetsu.function(tokens);
    let lead = ExtentLead::of(bunsetsu.kind, function);
    copula_opening(&function[lead.len..]).is_some()
        && bunsetsu.content(tokens).last().is_some_and(takes_past_copula)
}

fn dearu_before_ni(function: &[Token]) -> Option<CopulaOpening<'_>> {
    let [copula, aru, rest @ ..] = function else {
        return None;
    };
    let ni = match rest {
        [ta, ni, ..] if ta.is_ta_aux_surface() => ni,
        [ni, ..] => ni,
        [] => return None,
    };
    (is_dearu_pair(copula, aru) && ni.is_ni_case_or_copula())
        .then_some(CopulaOpening { copula, inflected_at: 1 })
}

fn past_copula_opening(function: &[Token]) -> Option<&Token> {
    let [datta, ta, rest @ ..] = function else {
        return None;
    };
    let past = ta.is_ta_aux_surface();
    let taro = is_taro_aux(ta);
    let tari = ta.is_lemma(pos::ADVERBIAL_PARTICLE, "たり");
    if !(datta.is_copula(CopulaForm::PlainPast)
        && ((past || tari) && !rest.is_empty() || taro))
    {
        return None;
    }
    if taro && opens_quotation(rest) {
        return None;
    }
    Some(datta)
}

fn takes_past_copula(head: &Token) -> bool {
    (head.is_nominal_word() || head.is(pos::ADJECTIVAL_NOUN))
        && !(head.is(pos::NOUN_AUX_STEM) || head.is(pos::ADJECTIVAL_NOUN_AUX_STEM))
}

fn past_copula_noun_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    lead_gloss: &str,
) -> Option<Stem> {
    let words = translate_content_words(dictionary, content_tokens);
    let noun = format!("{}{lead_gloss}", join_nominal_words(&words)?);
    Some(Stem::regular(format!("{noun}이"), PredKind::Copula))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NounCopula {
    LeftToNominal,
    Taken,
}

fn past_copula_nominal_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    datta: &Token,
    lead: ExtentLead,
    owned_by_modifier: bool,
    noun_copula: NounCopula,
) -> Option<Stem> {
    let head = content_tokens.last()?;
    if !takes_past_copula(head) {
        return None;
    }
    if lead.len == 0
        && let Some(base) = past_copula_shaped_base(dictionary, content_tokens, head, datta, owned_by_modifier)
    {
        let refused = noun_copula == NounCopula::LeftToNominal && gloss_shape::stem_ends_copula_i(&base.text);
        return (!refused).then_some(base);
    }
    past_copula_noun_stem(dictionary, content_tokens, lead.gloss)
}

fn compound_tail_of(bunsetsu: &Bunsetsu) -> Option<&ConstructionMatch> {
    bunsetsu
        .construction
        .as_ref()
        .filter(|construction| matches!(construction.op, ConstructionOp::CompoundTail(_)))
}

pub fn interpret_compound_tail_nominal(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    compound_tail_of(bunsetsu)?;
    interpret_past_copula_delegate(tokens, bunsetsu, dictionary, ctx)
}

pub fn interpret_past_copula_delegate(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    if !matches!(bunsetsu.kind, BunsetsuKind::Nominal | BunsetsuKind::Adverbial)
        || bunsetsu.merged_from.is_some() && compound_tail_of(bunsetsu).is_none()
    {
        return None;
    }
    let function = bunsetsu.function(tokens);
    let lead = ExtentLead::of(bunsetsu.kind, function);
    let opening = copula_opening(&function[lead.len..])?;
    let noun_copula = if opening.inflected_at > 0 || compound_tail_of(bunsetsu).is_some() {
        NounCopula::Taken
    } else {
        NounCopula::LeftToNominal
    };
    let content_tokens = bunsetsu.content(tokens);
    let (stem, lead_len) = if bunsetsu.kind == BunsetsuKind::Adverbial {
        let [head] = content_tokens else {
            return None;
        };
        (demonstrative_adverb_stem(dictionary, head)?, opening.inflected_at)
    } else {
        let owned_by_modifier = is_adnominally_headed(tokens, bunsetsu);
        let stem = past_copula_nominal_stem(
            dictionary,
            content_tokens,
            opening.copula,
            lead,
            owned_by_modifier,
            noun_copula,
        )?;
        (stem, lead.len + opening.inflected_at)
    };
    finish_past_copula_delegate(tokens, bunsetsu, dictionary, ctx, &stem, lead_len)
}

fn negation_precedes_in_sentence(tokens: &[Token], before: usize) -> bool {
    tokens[..before]
        .iter()
        .rev()
        .take_while(|token| !token.is(pos::PERIOD))
        .any(|token| token.is_nai_adjective() || token.is_lemma(pos::VERB, "違う"))
}

fn has_negative_te(function: &[Token]) -> bool {
    function
        .windows(2)
        .any(|pair| pair[0].is_nai_adjective() && pair[0].surface.as_ref() == "なく" && pair[1].is_te_de())
}

pub fn interpret_demonstrative_adverb_delegate(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    if bunsetsu.kind != BunsetsuKind::Adverbial || ctx.suru_passive.is_some() {
        return None;
    }
    interpret_past_copula_delegate(tokens, bunsetsu, dictionary, ctx)
        .or_else(|| interpret_ja_nai_delegate(tokens, bunsetsu, dictionary, ctx))
        .or_else(|| interpret_demonstrative_copula_delegate(tokens, bunsetsu, dictionary, ctx))
}

fn interpret_demonstrative_copula_delegate(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<NominalChainMatch> {
    if bunsetsu.merged_from.is_some() {
        return None;
    }
    let [head] = bunsetsu.content(tokens) else {
        return None;
    };
    let function = bunsetsu.function(tokens);
    let [copula, rest @ ..] = function else {
        return None;
    };
    if !(copula.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(copula, SemClass::DaDesuJaLemma)
        && !copula.form.is(JaForm::Volitional))
    {
        return None;
    }
    if rest.iter().any(Token::is_nai_adjective) {
        return None;
    }
    if matches!(rest, [to, mo, ..] if to.is(pos::PARTICLE) && to.surface.as_ref() == "と"
        && mo.is(pos::BINDING_PARTICLE) && mo.lemma.as_ref() == "も")
    {
        return None;
    }
    let quotes_with_tte = matches!(rest, [tte, ..] if tte.is_surface(pos::ADVERBIAL_PARTICLE, "って"));
    if quotes_with_tte && !ctx.next.quote.licenses_tte_quote() {
        return None;
    }
    if rest.is_empty()
        && (negation_follows(tokens, bunsetsu.function.end)
            || negation_precedes_in_sentence(tokens, bunsetsu.span.start))
    {
        return None;
    }
    let stem = demonstrative_adverb_stem(dictionary, head)?;
    let mut chain = finish_past_copula_delegate(tokens, bunsetsu, dictionary, ctx, &stem, 0)?;
    if copula.is_desu_aux()
        && let NominalTail::Predicate(_, inflection) = &mut chain.tail
    {
        inflection.polite = true;
    }
    Some(chain)
}

fn finish_past_copula_delegate(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    stem: &Stem,
    lead: usize,
) -> Option<NominalChainMatch> {
    let datta_at = bunsetsu.function.start + lead;
    let tail = Bunsetsu {
        construction: compound_tail_of(bunsetsu).cloned(),
        ..Bunsetsu::one_token_content(
            datta_at,
            bunsetsu.function.end,
            BunsetsuKind::Predicate,
            SegRule::Predicate,
        )
    };
    let taro_token = tokens
        .get(datta_at + 1)
        .filter(|taro| is_taro_aux(taro));
    let (virtual_tokens, tail) = if let Some(taro) = taro_token {
        let mut expanded = tokens.to_vec();
        let mut darou = expanded[datta_at + 1].clone();
        darou.surface = if taro.surface.as_ref() == "たろ" { "だろ" } else { "だろう" }.into();
        darou.lemma = "だ".into();
        darou.conjugation_type = ctype!("助動詞-ダ");
        darou.form = CForm::VOLITIONAL_GENERAL;
        expanded[datta_at + 1].surface = "た".into();
        expanded[datta_at + 1].form = CForm::TERMINAL_GENERAL;
        expanded.insert(datta_at + 2, darou);
        let widened = Bunsetsu {
            span: NormalizedSpan::new(tail.span.start, tail.span.end + 1),
            function: NormalizedSpan::new(tail.function.start, tail.function.end + 1),
            ..tail
        };
        (Some(expanded), widened)
    } else {
        (None, tail)
    };
    let tokens = virtual_tokens.as_deref().unwrap_or(tokens);
    let chain = interpret_suffix_adjective_chain(tokens, &tail, dictionary, ctx, None, stem)?;
    if let Some(nominal) = chain.nominal_copula_head() {
        return Some(NominalChainMatch { rule_id: "chain.past_copula_delegate", ..nominal });
    }
    let mut inflection = chain.inflection;
    if virtual_tokens.is_some() && ctx.next.punct.is_exclaim_punct
        && inflection.ending.same_shape(FrameEnding::CONFIRM)
    {
        inflection.replace_ending(FrameEnding::REMINDER);
    }
    Some(NominalChainMatch {
        tail: NominalTail::Predicate(chain.stem, inflection),
        rule_id: "chain.past_copula_delegate",
        ..Default::default()
    })
}

pub fn teki_name_like(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    if tokens[bunsetsu.content.start].is(pos::PRONOUN)
        || tokens[bunsetsu.content.start].is(pos::NOUN_PROPER)
    {
        return true;
    }
    let teki_index = bunsetsu.content.end - 1;
    teki_index > bunsetsu.content.start
        && tokens[teki_index - 1].is(pos::SUFFIX_NOMINAL)
        && semantic_class::has_sym(tokens[teki_index - 1].lemma.sym(), SemClass::HonorificBasicSuffix)
}

pub fn teki_person_noun(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let teki_index = bunsetsu.content.end - 1;
    teki_index > bunsetsu.content.start && is_dative_personal(&tokens[teki_index - 1])
}
