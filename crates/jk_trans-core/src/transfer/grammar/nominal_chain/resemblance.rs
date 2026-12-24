use jk_trans_text::kanji_char::is_unified_kanji;
use crate::transfer::layers::StemLayers;
use super::*;
use super::stages::first_hit;
use crate::transfer::grammar::tail::darou::is_ka_final_lemma_without_wave_mark as is_ka_final;

#[derive(Clone)]
pub struct Resemblance {
    adnominal: String,
    adverbial: String,
    stem: String,
    accepts_bare_rest: bool,
    rules: ResemblanceRuleIds,
}

#[derive(Clone)]
pub struct ResemblanceRuleIds {
    adnominal: &'static str,
    adverbial: &'static str,
    bare: &'static str,
    general: &'static str,
}

pub fn is_mitai_no(token: &Token) -> bool {
    token.surface.as_ref() == "の" && (token.is(pos::NOMINALIZING_PARTICLE) || token.is(pos::CASE_PARTICLE))
}

pub struct ResemblanceProbe<'a> {
    tokens: &'a [Token],
    bunsetsu: &'a Bunsetsu,
    rest_start: usize,
    rest: &'a [Token],
    forms: &'a Resemblance,
    quote_next: QuoteNextContext<'a>,
    is_mitai: bool,
}

pub enum ResemblanceRead {
    Pass,
    Read(Option<Box<NominalChainMatch>>),
}

pub fn interpret_resemblance(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    rest_start: usize,
    forms: Resemblance,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let rest: &[Token] = &tokens[rest_start..bunsetsu.function.end];
    if rest.is_empty() && !forms.accepts_bare_rest {
        return None;
    }
    let is_mitai = forms.rules.adnominal.starts_with("chain.resemblance_mitai")
        || forms.rules.adnominal.starts_with("chain.resemblance_orphan");
    let probe = ResemblanceProbe {
        tokens,
        bunsetsu,
        rest_start,
        rest,
        forms: &forms,
        quote_next,
        is_mitai,
    };
    if let Some(ResemblanceRead::Read(result)) = resemblance_stage(&probe) {
        return result.map(|result| *result);
    }
    None
}

fn resemblance_stage(probe: &ResemblanceProbe<'_>) -> Option<ResemblanceRead> {
    first_hit!(|member| member(probe);
        "ResemblanceDeYokatta" => try_de_yokatta,
        "MitaiTails" => try_mitai_tails,
        "AdnominalDa" => try_adnominal_da,
        "ContinuativeNi" => try_continuative_ni,
        "ContinuativeNiFinal" => try_continuative_ni_final,
        "KamoRest" => try_kamo_rest,
        "BareRest" => try_bare_rest,
        "CopulaChain" => try_copula_chain,
    )
}

impl ResemblanceProbe<'_> {
    fn nominalized(&self, pronoun: &str) -> String {
        format!("{} {pronoun}", self.forms.adnominal)
    }

    fn general_fixed(&self, text: String) -> NominalChainMatch {
        NominalChainMatch::fixed(text, self.forms.rules.general)
    }

    fn general_with_copula(&self, text: String, inflection: Inflection) -> NominalChainMatch {
        let mut found = self.general_fixed(text);
        found.tail = NominalTail::Copula(inflection);
        found
    }
}

fn try_de_yokatta(p: &ResemblanceProbe) -> ResemblanceRead {
    let ResemblanceProbe { tokens, bunsetsu, rest_start, rest, forms, quote_next, .. } = *p;
    if p.is_mitai
        && let [de, yoi, ta, ..] = rest
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && yoi.lemma.as_ref() == "良い"
        && yoi.form == CForm::CONTINUATIVE_SOKUONBIN
        && ta.is_ta_aux()
    {
        let mut da = rest[0].clone();
        da.surface = "だ".into();
        da.form = CForm::TERMINAL_GENERAL;
        let mut synthetic: Vec<Token> = tokens[..rest_start].to_vec();
        synthetic.push(da);
        synthetic.extend_from_slice(&tokens[rest_start + 3..]);
        let mut shortened = bunsetsu.clone();
        shortened.span.end -= 2;
        shortened.function.end -= 2;
        return ResemblanceRead::Read(shortened_de_yokatta(
            &synthetic,
            &shortened,
            rest_start,
            forms.clone(),
            quote_next,
        ));
    }
    ResemblanceRead::Pass
}

fn shortened_de_yokatta(
    synthetic: &[Token],
    shortened: &Bunsetsu,
    rest_start: usize,
    forms: Resemblance,
    quote_next: QuoteNextContext<'_>,
) -> Option<Box<NominalChainMatch>> {
    let mut found = interpret_resemblance(synthetic, shortened, rest_start, forms, quote_next)?;
    match found.tail.clone() {
        NominalTail::Predicate(stem, inflection) => {
            found.tail = NominalTail::Predicate(
                Stem::layered(&stem, Layer::phrase(Join::A, "서 다행이", PredKind::Copula)),
                inflection,
            );
            Some(Box::new(found))
        }
        _ => None,
    }
}

fn try_mitai_tails(p: &ResemblanceProbe) -> ResemblanceRead {
    if !p.is_mitai {
        return ResemblanceRead::Pass;
    }
    let fragmentary = is_fragmentary_head(p.tokens, p.bunsetsu, p.forms);
    let found = first_hit!(|member| member(p, fragmentary);
        "NegatedJanaiNominal" => try_negated_janai_nominal,
        "TailText" => try_tail_text,
        "JanaiReminder" => try_janai_reminder,
        "NoTail" => try_no_tail,
    )
    .flatten();
    match found {
        Some(found) => ResemblanceRead::Read(Some(Box::new(found))),
        None => ResemblanceRead::Pass,
    }
}

fn try_negated_janai_nominal(
    p: &ResemblanceProbe,
    _fragmentary: bool,
) -> Option<NominalChainMatch> {
    let ResemblanceProbe { rest, quote_next, .. } = *p;
    if let [no, ja, ..] = rest
        && is_mitai_no(no)
        && ja.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(ja, SemClass::DaJaLemma)
        && ja.has_ja_surface()
        && rest.get(2).is_some_and(|nai| nai.is_lemma_untagged(pos::ADJECTIVE, "無い"))
        && let Some(inflection) = interpret_ja_tail_after_head(no, &rest[1..], quote_next)
        && inflection.polarity == Polarity::Negative
    {
        return Some(p.general_with_copula(p.nominalized("것"), inflection));
    }
    None
}

fn guarded_tail_text(p: &ResemblanceProbe, fragmentary: bool) -> Option<String> {
    let ResemblanceProbe { rest, forms, quote_next, .. } = *p;
    if fragmentary {
        return None;
    }
    match rest {
        [to, ka] if to.is_surface(pos::CASE_PARTICLE, "と") && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か") => {
            Some(format!("{}다든가", forms.stem))
        }
        [na, no, to, ka] if is_nominalized_toka(na, no, to, ka) => Some(p.nominalized("것이라든가")),
        [na, no, to, ka, mo] if is_nominalized_toka(na, no, to, ka) && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            Some(p.nominalized("것도"))
        }
        [tte]
            if tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
                && (quote_next.is_comma() && !quote_next.is_terminal_punct()
                    || !quote_next.is_final_or_comma()
                        && matches!(
                            quote_next.kind(),
                            Some(
                                BunsetsuKind::Predicate
                                    | BunsetsuKind::Nominal
                                    | BunsetsuKind::Adverbial
                                    | BunsetsuKind::Independent
                            )
                        )) =>
        {
            Some(format!("{}다고", forms.stem))
        }
        [n] if n.is_da_aux()
            && n.surface.as_ref() == "ん"
            && n.form == CForm::CONTINUATIVE_HATSUONBIN =>
        {
            Some(forms.adnominal.clone())
        }
        [nya] if nya.is_lemma(pos::AUX_VERB, "ず") && nya.surface.as_ref() == "にゃ" => {
            Some(format!("{}다냥", forms.stem))
        }
        [ya, shi]
            if ya.is_lemma(pos::AUX_VERB, "や") && shi.is_surface(pos::CONJUNCTIVE_PARTICLE, "し") =>
        {
            Some(format!("{}고", forms.stem))
        }
        _ => None,
    }
}

fn is_nominalized_toka(na: &Token, no: &Token, to: &Token, ka: &Token) -> bool {
    na.is_da_aux()
        && na.surface.as_ref() == "な"
        && is_mitai_no(no)
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
}

fn plain_tail_text(p: &ResemblanceProbe) -> Option<String> {
    let ResemblanceProbe { rest, forms, quote_next, .. } = *p;
    match rest {
        [no, particle] if is_mitai_no(no) => match particle.surface.as_ref() {
            "が" if particle.is(pos::CASE_PARTICLE) => Some(p.nominalized("게")),
            "は" if particle.is(pos::BINDING_PARTICLE) => Some(p.nominalized("건")),
            "を" if particle.is(pos::CASE_PARTICLE) => Some(p.nominalized("걸")),
            "も" if particle.is(pos::BINDING_PARTICLE) => Some(p.nominalized("것도")),
            _ => None,
        },
        [na, mon]
            if na.is_da_aux()
                && na.form.is_plain(JaForm::Adnominal)
                && mon.is_lemma(pos::FINAL_PARTICLE, "もの")
                && mon.surface.as_ref() == "もん" =>
        {
            Some(p.nominalized("거"))
        }
        [na, ne]
            if na.is_da_aux()
                && na.form.is_plain(JaForm::Adnominal)
                && ne.is_lemma(pos::FINAL_PARTICLE, "ね")
                && ne.surface.as_ref() == "ね" =>
        {
            Some(p.nominalized("거지"))
        }
        [ni, ne]
            if ni.is_da_aux()
                && ni.form == CForm::CONTINUATIVE_NI
                && ne.is_lemma(pos::FINAL_PARTICLE, "ね")
                && ne.surface.as_ref() == "ね" =>
        {
            Some(format!("{} 말이야", forms.adverbial))
        }
        [to] if to.is_surface(pos::CASE_PARTICLE, "と") && quote_next.quote.licenses_tte_quote() => {
            Some(format!("{}다고", forms.stem))
        }
        _ => None,
    }
}

fn try_tail_text(p: &ResemblanceProbe, fragmentary: bool) -> Option<NominalChainMatch> {
    let text = guarded_tail_text(p, fragmentary).or_else(|| plain_tail_text(p))?;
    Some(p.general_fixed(text))
}

fn try_janai_reminder(p: &ResemblanceProbe, fragmentary: bool) -> Option<NominalChainMatch> {
    if let [ja, nai, reminder @ ..] = p.rest
        && !fragmentary
        && is_janai_pair(ja, nai)
        && let Some(polite) = janai_reminder_polite(reminder)
    {
        return Some(NominalChainMatch::predicate(
            Stem::lexical(p.forms.stem.clone(), PredKind::Descriptive),
            Inflection::plain(FrameEnding::REMINDER, "chain.resemblance_mitai_reminder")
                .with_polarity(Polarity::Negative)
                .with_polite(polite),
            "chain.resemblance_mitai_reminder",
        ));
    }
    None
}

fn try_no_tail(p: &ResemblanceProbe, fragmentary: bool) -> Option<NominalChainMatch> {
    let ResemblanceProbe { rest, forms, quote_next, .. } = *p;
    let [no, tail @ ..] = rest else { return None };
    if fragmentary || !is_mitai_no(no) {
        return None;
    }
    if tail.is_empty() {
        let text = if quote_next.head_is_nominal { forms.adnominal.clone() } else { p.nominalized("거") };
        return Some(p.general_fixed(text));
    }
    if let [de] = tail
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && de.form.is_plain(JaForm::Continuative)
    {
        let sequence =
            Inflection::plain(ir::relation(Rel::Sequence), "chain.resemblance_mitai_no_de");
        return Some(p.general_with_copula(p.nominalized("거"), sequence));
    }
    let inflection = interpret_ja_tail_after_head(no, tail, quote_next)?;
    Some(p.general_with_copula(p.nominalized("거"), inflection))
}

fn try_adnominal_da(p: &ResemblanceProbe) -> ResemblanceRead {
    if let [na] = p.rest
        && na.is_da_aux()
        && na.form.is_plain(JaForm::Adnominal)
    {
        return ResemblanceRead::Read(Some(Box::new(NominalChainMatch::fixed(
            p.forms.adnominal.clone(),
            p.forms.rules.adnominal,
        ))));
    }
    ResemblanceRead::Pass
}

fn try_continuative_ni(p: &ResemblanceProbe) -> ResemblanceRead {
    let [ni, rest @ ..] = p.rest else {
        return ResemblanceRead::Pass;
    };
    if !ni.is_da_aux() || ni.form != CForm::CONTINUATIVE_NI {
        return ResemblanceRead::Pass;
    }
    let delimiter = match rest {
        [] => "",
        [wa] if wa.is_lemma(pos::BINDING_PARTICLE, "は") => "",
        [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も") => "도",
        _ => return ResemblanceRead::Pass,
    };
    ResemblanceRead::Read(Some(Box::new(NominalChainMatch::fixed(
        format!("{}{delimiter}", p.forms.adverbial),
        p.forms.rules.adverbial,
    ))))
}

fn try_continuative_ni_final(p: &ResemblanceProbe) -> ResemblanceRead {
    if let [ni, particle] = p.rest
        && ni.is_da_aux()
        && ni.form == CForm::CONTINUATIVE_NI
        && particle.is_soft_final_particle()
        && p.quote_next.is_final()
    {
        return ResemblanceRead::Read(Some(Box::new(NominalChainMatch::fixed(
            format!("{} 말이야", p.forms.adverbial),
            p.forms.rules.adverbial,
        ))));
    }
    ResemblanceRead::Pass
}

fn try_kamo_rest(p: &ResemblanceProbe) -> ResemblanceRead {
    let shireru = KamoShireru::from(p.quote_next.next_is_shireru());
    let found = kamo_shape(p.rest, KamoHead::Nominal, shireru)
        .filter(|shape| shape.ka_lemma && shape.no_surface)
        .and_then(|shape| {
            let base = Stem::lexical(p.forms.stem.clone(), PredKind::Descriptive);
            kamo_nominal_from_base(base, &p.forms.stem, &shape)
        });
    match found {
        Some(chain) => ResemblanceRead::Read(Some(Box::new(chain))),
        None => ResemblanceRead::Pass,
    }
}

fn try_bare_rest(p: &ResemblanceProbe) -> ResemblanceRead {
    if p.forms.accepts_bare_rest && p.rest.is_empty() {
        return ResemblanceRead::Read(Some(Box::new(NominalChainMatch::predicate(
            Stem::lexical(p.forms.stem.clone(), PredKind::Descriptive),
            Inflection::plain(FrameEnding::DECLARATIVE, p.forms.rules.bare),
            p.forms.rules.bare,
        ))));
    }
    ResemblanceRead::Pass
}

fn is_nominalized_resemblance(tokens: &[Token], rest_start: usize) -> bool {
    tokens.get(rest_start).is_some_and(|na| {
        na.is_da_aux()
            && na.surface.as_ref() == "な"
            && na.form.is_plain(JaForm::Adnominal)
    }) && tokens
        .get(rest_start + 1)
        .is_some_and(|no| is_mitai_no(no) || no.is_lemma(pos::NOMINALIZING_PARTICLE, "の"))
}

fn is_wonder_subject_negation(ending: &FrameEnding) -> bool {
    ending.frames
        == [
            ir::Frame::Focus(ir::Particle::Subject),
            ir::Frame::Copula,
            ir::Frame::Negate,
            ir::Frame::Modal(ir::ModalKind::Wonder),
        ]
        && ending.typed == ir::Typed::NONE
}

fn is_likened_thing(p: &ResemblanceProbe) -> bool {
    matches!(p.rest, [no, ni] if is_mitai_no(no) && ni.is_surface(pos::CASE_PARTICLE, "に"))
        && !p.quote_next.is_final_or_comma()
}

fn copula_chain_match(p: &ResemblanceProbe) -> Option<NominalChainMatch> {
    let ResemblanceProbe { tokens, bunsetsu, rest_start, rest, forms, quote_next, is_mitai } = *p;
    let copula_start = if is_bare_tte_function(rest) {
        Some(rest_start)
    } else {
        copula_entry_point(tokens, rest_start, true)
    };
    let mut inflection = copula_start
        .and_then(|start| parse_copula_chain(tokens, start, bunsetsu, quote_next, false, true))
        .or_else(|| {
            let rest_head = rest.first().filter(|head| is_mitai && !head.is(pos::AUX_VERB))?;
            let hearsay = tokens[rest_start - 1].surface.as_ref() == "らしい";
            let orphan = forms.rules.general.starts_with("chain.resemblance_orphan");
            if !hearsay && (orphan || is_likened_thing(p)) {
                return None;
            }
            virtual_copula_inflection(tokens, bunsetsu, rest_start, rest_head, quote_next)
        })?;
    if is_nominalized_resemblance(tokens, rest_start)
        && is_wonder_subject_negation(&inflection.ending)
    {
        inflection.ending = ir::not_that(false, ir::NotThatEnd::WONDER_GE, false);
    }
    Some(NominalChainMatch::predicate(
        Stem::lexical(forms.stem.clone(), PredKind::Descriptive),
        inflection,
        forms.rules.general,
    ))
}

fn try_copula_chain(p: &ResemblanceProbe) -> ResemblanceRead {
    ResemblanceRead::Read(copula_chain_match(p).map(Box::new))
}

pub fn interpret_orphan_rashii(
    tokens: &[Token],
    segment: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let start = segment.span.start;
    let rashii = tokens.get(start)?;
    let is_rashii = (rashii.is_lemma(pos::AUX_VERB, "らしい")
        || rashii.is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい")
        || rashii.is_lemma(pos::SUFFIX_ADJECTIVAL, "ぽい"))
        && (rashii.is_modern_dictionary_form() || is_colloquial_past_stem(tokens, start));
    let after_boundary = start
        .checked_sub(1)
        .is_none_or(|before| is_punctuation(&tokens[before]) || tokens[before].is(pos::INTERJECTION));
    if !(is_rashii && after_boundary) {
        return None;
    }
    let mut anchored = segment.clone();
    anchored.recontent(NormalizedSpan::new(start, start + 1), CarrySite::ResemblanceAnchor);
    anchored.function = NormalizedSpan::new(start + 1, segment.span.end);
    if let [tte] = &tokens[start + 1..segment.span.end]
        && tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
    {
        return Some(NominalChainMatch::fixed("그런 것 같다고", "chain.rashii_orphan_quote"));
    }
    let stem = RashiiStem::new("그런 것 같".to_owned(), RashiiShape::Lexical);
    interpret_rashii(tokens, &anchored, stem, start + 1, quote_next)
}

fn is_colloquial_past_stem(tokens: &[Token], index: usize) -> bool {
    tokens[index].form == CForm::CONTINUATIVE_SOKUONBIN
        && tokens.get(index + 1).is_some_and(Token::is_ta_aux_surface)
}

pub fn rashii_rest_start(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<(usize, bool)> {
    let first = tokens.get(bunsetsu.function.start)?;
    if bunsetsu.function.start >= bunsetsu.function.end || bunsetsu.content.is_empty() {
        return None;
    }
    if first.is_copula(CopulaForm::PlainPast)
        && let Some(ta) = tokens.get(bunsetsu.function.start + 1)
        && ta.is_ta_aux_surface()
        && let Some(rashii) = tokens.get(bunsetsu.function.start + 2)
        && bunsetsu.function.start + 2 < bunsetsu.function.end
        && rashii.is_lemma(pos::AUX_VERB, "らしい")
        && rashii.is_modern_dictionary_form()
    {
        return Some((bunsetsu.function.start + 3, true));
    }
    let evidential = first.is_lemma(pos::AUX_VERB, "らしい")
        || (first.is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい")
            && tokens[..bunsetsu.content.end]
                .last()
                .is_some_and(|last| last.is(pos::ADJECTIVAL_NOUN_GENERAL) && last.lemma.as_ref() != "嫌"));
    let renyou_tail = &tokens[bunsetsu.function.start + 1..bunsetsu.function.end];
    let bare_renyou = evidential
        && first.form.is_stem_continuative()
        && matches!(renyou_tail, [] | [_] if renyou_tail.iter().all(Token::is_te_de));
    let colloquial_past = evidential && is_colloquial_past_stem(tokens, bunsetsu.function.start);
    ((evidential && first.is_modern_dictionary_form()) || bare_renyou || colloquial_past)
        .then_some((bunsetsu.function.start + 1, false))
}

pub fn lexical_rashii_stem(content: &[Token], noun: &str) -> Option<RashiiStem> {
    let surface = content.last()?.surface.as_ref();
    let lexical = |text: &str| Some(RashiiStem::new(text.to_owned(), RashiiShape::Lexical));
    match surface {
        word if semantic_class::has(word, SemClass::RashiiDapPersonNoun) => Some(RashiiStem::dap(noun)),
        word if semantic_class::has(word, SemClass::RashiiChildNoun) => lexical("아이 같"),
        word if semantic_class::has(word, SemClass::RashiiFoolNoun) => lexical("바보 같"),
        word if semantic_class::has(word, SemClass::RashiiSorePronoun) => lexical("그럴듯하"),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct RashiiStem {
    pub text: String,
    pub shape: RashiiShape,
}

#[derive(Clone, Debug)]
pub enum RashiiShape {
    Inferential { noun: String },
    Dap { noun: String },
    Lexical,
    Yaha,
    TiNa,
    ShapedAdnominal,
    Past,
}

impl RashiiStem {
    pub fn new(text: String, shape: RashiiShape) -> Self {
        Self { text, shape }
    }

    pub fn dap(noun: &str) -> Self {
        Self::new(format!("{noun}답"), RashiiShape::Dap { noun: noun.to_owned() })
    }

    pub fn inferential(noun: &str) -> Self {
        Self::new(format!("{noun}인 것 같"), RashiiShape::Inferential { noun: noun.to_owned() })
    }
}

pub fn tarashii_stem(last: &Token, noun: &str) -> Option<String> {
    if last.lemma.as_ref() == "嫌味" {
        return Some("비꼬는 듯하".to_owned());
    }
    if let Some(base) = gloss_shape::hada_root(noun) {
        return Some(format!("{base}스럽"));
    }
    if gloss_shape::is_predicate(noun) {
        return None;
    }
    Some(format!("{noun}스럽"))
}

pub fn suffix_rashii_stem(content: &[Token], noun: &str) -> String {
    match content.last().map(|t| t.surface.as_ref()) {
        Some("それ" | "其れ") => "그럴듯하".to_owned(),
        Some("バカ" | "ばか" | "馬鹿" | "あほ" | "アホ" | "阿呆") => "바보 같".to_owned(),
        _ => format!("{noun}답"),
    }
}

pub fn is_person_name_title_or_pronoun_head(
    content: &[Token],
    previous: Option<&Token>,
) -> bool {
    let Some(last) = content.last() else {
        return false;
    };
    let surface = joined_surface(content);
    let modified = previous.is_some_and(|p| {
        p.is_surface(pos::CASE_PARTICLE, "の")
            || p.is(pos::ADNOMINAL)
            || ((p.is(pos::VERB) || p.is(pos::ADJECTIVE) || p.is(pos::AUX_VERB))
                && p.form.is(JaForm::Adnominal))
    });
    let has_name = content.iter().any(|t| t.is(pos::NOUN_PROPER_PERSON));
    let is_ambiguous_title = semantic_class::has_sym(last.surface.sym(), SemClass::SamaDonoTitle);
    let honorific = semantic_class::has_sym(last.surface.sym(), SemClass::RashiiHonorific) && (has_name || !is_ambiguous_title);
    let katakana_name = !modified && matches!(content, [only] if only.is(pos::NOUN_COMMON_GENERAL)
        && only.surface.chars().count() >= 3
        && only.surface.chars().all(|c| ('\u{30A1}'..='\u{30FA}').contains(&c)));
    let kanji_name = !modified
        && (2..=3).contains(&content.len())
        && content.iter().all(|t| {
            t.is(pos::NOUN_COMMON_GENERAL)
                && t.surface.chars().count() == 1
                && t.surface.chars().all(is_unified_kanji)
        });
    has_name
        || honorific
        || (last.is(pos::PRONOUN) && semantic_class::has(&surface, SemClass::PersonPronoun))
        || katakana_name
        || kanji_name
}

pub fn has_person_subject_before(tokens: &[Token], start: usize, head: &str) -> bool {
    let before = &tokens[..start];
    let Some(at) = before.iter().rposition(|t| {
        (t.is(pos::CASE_PARTICLE) && t.surface.as_ref() == "が")
            || (t.is(pos::BINDING_PARTICLE) && t.surface.as_ref() == "は")
    }) else {
        return false;
    };
    let in_sentence = before[at..].iter().all(|t| {
        !(t.is(pos::SUPPLEMENTARY_SYMBOL)
            && (t.is_sentence_break_mark() || t.surface.as_ref() == "."))
    });
    let Some(subject) = at.checked_sub(1).map(|i| &before[i]) else {
        return false;
    };
    let is_person = subject.is(pos::NOUN_PROPER_PERSON)
        || semantic_class::has_sym(subject.surface.sym(), SemClass::RashiiHonorific)
        || semantic_class::has_sym(subject.surface.sym(), SemClass::PersonPronoun);
    in_sentence && is_person && !head.ends_with(subject.surface.as_ref())
}

pub fn interpret_sou_rashii(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let (rest_start, past) = rashii_rest_start(tokens, bunsetsu)?;
    if past {
        return None;
    }
    let [sou] = bunsetsu.content(tokens) else {
        return None;
    };
    if sou.is(pos::ADVERB) && sou.surface.as_ref() == "わざと" {
        let stem = RashiiStem::new("일부러인 티가 나".to_owned(), RashiiShape::TiNa);
        return interpret_rashii(tokens, bunsetsu, stem, rest_start, quote_next);
    }
    if !(sou.is(pos::ADVERB) && sou.surface.as_ref() == "そう") {
        return None;
    }
    let stem = RashiiStem::new("그런 것 같".to_owned(), RashiiShape::Lexical);
    interpret_rashii(tokens, bunsetsu, stem, rest_start, quote_next)
}

pub fn interpret_rashii(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    stem: RashiiStem,
    rest_start: usize,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let rest: &[Token] = &tokens[rest_start..bunsetsu.function.end];
    let te_rest = matches!(rest, [te] if te.is_te_de());
    if (rest.is_empty() || te_rest) && tokens[rest_start - 1].form.is_plain(JaForm::Continuative) {
        return Some(rashii_renyou(stem, te_rest, quote_next));
    }
    if rest.is_empty() {
        return Some(rashii_closing(stem, quote_next));
    }
    if let Some(hearsay) = rashii_hearsay(rest, &stem.shape, quote_next) {
        return Some(hearsay);
    }
    let inflection = copula_entry_point(tokens, rest_start, true)
        .and_then(|start| parse_copula_chain(tokens, start, bunsetsu, quote_next, false, true))
        .or_else(|| virtual_copula_inflection(tokens, bunsetsu, rest_start, &rest[0], quote_next))?;
    let kind = rashii_kind(&stem.shape);
    Some(NominalChainMatch::predicate(Stem::lexical(stem.text, kind), inflection, "chain.rashii"))
}

fn rashii_renyou(
    stem: RashiiStem,
    te_rest: bool,
    quote_next: QuoteNextContext<'_>,
) -> NominalChainMatch {
    let RashiiStem { text: stem, shape } = stem;
    let connective = !matches!(shape, RashiiShape::Dap { .. } | RashiiShape::Yaha)
        && (te_rest || quote_next.is_final_or_comma());
    let ending = if connective { ir::relation(Rel::Sequence) } else { FrameEnding::ADVERBIAL };
    let stem = match &shape {
        RashiiShape::Inferential { noun } if !connective => format!("{noun}답"),
        _ => stem,
    };
    if !connective && let Some(head) = stem.strip_suffix("것 같") {
        return NominalChainMatch::fixed(format!("{head}것처럼"), "chain.rashii_renyou");
    }
    NominalChainMatch::predicate(
        Stem::lexical(stem, PredKind::Descriptive),
        Inflection::plain(ending, "chain.rashii_renyou"),
        "chain.rashii_renyou",
    )
}

fn rashii_closing(stem: RashiiStem, quote_next: QuoteNextContext<'_>) -> NominalChainMatch {
    if quote_next.head_is_nominal {
        return NominalChainMatch::fixed(rashii_adnominal(&stem), "chain.rashii_adnominal");
    }
    let kind = rashii_kind(&stem.shape);
    NominalChainMatch::predicate(
        Stem::lexical(stem.text, kind),
        Inflection::plain(FrameEnding::DECLARATIVE, "chain.rashii"),
        "chain.rashii",
    )
}

fn rashii_adnominal(RashiiStem { text, shape }: &RashiiStem) -> String {
    match shape {
        RashiiShape::Dap { noun } => format!("{noun}다운"),
        RashiiShape::TiNa => format!("{text}는"),
        RashiiShape::Yaha => "야한".to_owned(),
        _ => format!("{text}은"),
    }
}

fn rashii_hearsay(
    rest: &[Token],
    shape: &RashiiShape,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    if let [yo] = rest
        && yo.is_surface(pos::FINAL_PARTICLE, "よ")
        && (quote_next.is_final())
        && let RashiiShape::Inferential { noun } = shape
        && !noun.is_empty()
    {
        let text = if crate::hangul::has_coda(noun) { format!("{noun}이래") } else { format!("{noun}래") };
        return Some(NominalChainMatch::fixed(text, "chain.rashii_hearsay"));
    }
    None
}

fn virtual_copula_inflection(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    rest_start: usize,
    rest_head: &Token,
    quote_next: QuoteNextContext<'_>,
) -> Option<Inflection> {
    let copula = virtual_copula(tokens, rest_start, rest_head);
    let mut virtual_tokens: Vec<Token> = tokens[..rest_start].to_vec();
    virtual_tokens.push(copula);
    virtual_tokens.extend_from_slice(&tokens[rest_start..]);
    let mut virtual_bunsetsu = bunsetsu.clone();
    let (function, span) = (&bunsetsu.function, &bunsetsu.span);
    virtual_bunsetsu.function = NormalizedSpan::new(function.start, function.end + 1);
    virtual_bunsetsu.span = NormalizedSpan::new(span.start, span.end + 1);
    virtual_bunsetsu.drop_merged_pieces();
    parse_copula_chain(&virtual_tokens, rest_start, &virtual_bunsetsu, quote_next, false, true)
}

fn virtual_copula(tokens: &[Token], rest_start: usize, rest_head: &Token) -> Token {
    let past_rest = rest_head.is_ta_aux_surface()
        && tokens[rest_start - 1].form == CForm::CONTINUATIVE_SOKUONBIN;
    let (virtual_form, form) = if past_rest {
        ("だっ", CForm::CONTINUATIVE_SOKUONBIN)
    } else if rest_head.is(pos::NOMINALIZING_PARTICLE) {
        ("な", CForm::ADNOMINAL_GENERAL)
    } else {
        ("だ", CForm::TERMINAL_GENERAL)
    };
    Token {
        surface: virtual_form.into(),
        lemma: "だ".into(),
        pos: pos!("助動詞"),
        conjugation_type: ctype!("助動詞-ダ"),
        form,
        ..Token::default()
    }
}

fn rashii_kind(shape: &RashiiShape) -> PredKind {
    if matches!(shape, RashiiShape::TiNa) { PredKind::Action } else { PredKind::Descriptive }
}

pub fn interpret_resemblance_no(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let content_tokens = bunsetsu.content(tokens);
    let head_text = match honorific_host_clause(content_tokens) {
        Some(clause) => clause,
        None => join_nominal_words(&translate_content_words(dictionary, content_tokens))?,
    };
    interpret_resemblance(
        tokens,
        bunsetsu,
        bunsetsu.content.end + ResemblanceKind::NoYou.consumed(),
        Resemblance {
            adnominal: format!("{head_text} 같은"),
            adverbial: format!("{head_text}처럼"),
            stem: format!("{head_text} 같"),
            accepts_bare_rest: false,
            rules: ResemblanceRuleIds {
                adnominal: "chain.resemblance_no_adnominal",
                adverbial: "chain.resemblance_no_adverbial",
                bare: "",
                general: "chain.resemblance_no",
            },
        },
        quote_next,
    )
}

pub fn honorific_host_clause(content: &[Token]) -> Option<String> {
    honorific_row_host(content).map(|host| format!("{} 것", host.clause_adnominal()))
}

pub fn shaped_adnominal_text(dictionary: &Dictionary, shaped: &Token) -> Option<String> {
    if let Some(adjective) = shaped_adjective(dictionary, shaped) {
        return Some(realize_adnominal(&adjective.stem()?, Tense::NonPast));
    }
    let words = translate_content_words(dictionary, std::slice::from_ref(shaped));
    let korean = join_nominal_words(&words)?;
    let syllables: Vec<char> = korean.chars().collect();
    let (first_half, second_half) = syllables.split_at(syllables.len() / 2);
    (korean.ends_with(['아', '어']) || (first_half == second_half && !first_half.is_empty()))
        .then(|| format!("{korean}하는"))
}

pub fn interpret_resemblance_mitai(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let content_tokens = bunsetsu.content(tokens);
    let shaped_prefix = honorific_host_clause(content_tokens).or_else(|| match content_tokens {
        [shaped] if shaped.is(pos::ADJECTIVAL_NOUN_GENERAL) => {
            shaped_adnominal_text(dictionary, shaped).map(|a| format!("{a} 것"))
        }
        [shaped] if shaped.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) => {
            shaped_adnominal_text(dictionary, shaped)
                .map(|a| format!("{a} 것"))
                .or_else(|| join_nominal_words(&translate_content_words(dictionary, content_tokens)))
        }
        _ => None,
    });
    if let Some(prefix) = shaped_prefix {
        let rest_start = bunsetsu.content.end + ResemblanceKind::Mitai.consumed();
        if matches!(content_tokens, [shaped] if shaped.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE))
            && let Some(polite) = janai_reminder_polite(&tokens[rest_start..bunsetsu.function.end])
        {
            return Some(NominalChainMatch::predicate(
                Stem::lexical(format!("{prefix} 같"), PredKind::Descriptive),
                Inflection::plain(FrameEnding::REMINDER, "chain.resemblance_mitai_reminder")
                    .with_polite(polite),
                "chain.resemblance_mitai_reminder",
            ));
        }
        return interpret_resemblance(
            tokens,
            bunsetsu,
            rest_start,
            Resemblance {
                adnominal: format!("{prefix} 같은"),
                adverbial: format!("{prefix}처럼"),
                stem: format!("{prefix} 같"),
                accepts_bare_rest: true,
                rules: ResemblanceRuleIds {
                    adnominal: "chain.resemblance_mitai_adnominal",
                    adverbial: "chain.resemblance_mitai_adverbial",
                    bare: "chain.resemblance_mitai_bare",
                    general: "chain.resemblance_mitai",
                },
            },
            quote_next,
        );
    }
    let words = translate_content_words(dictionary, content_tokens);
    let noun = join_nominal_words(&words)?;
    let ranged = likens_to_range(tokens, bunsetsu.content.end + 1);
    let noun = if ranged { format!("{noun}까지") } else { noun };
    interpret_resemblance(
        tokens,
        bunsetsu,
        bunsetsu.content.end + usize::from(ranged) + ResemblanceKind::Mitai.consumed(),
        Resemblance {
            adnominal: if ranged { format!("{noun}와 같은") } else { format!("{noun} 같은") },
            adverbial: format!("{noun}처럼"),
            stem: format!("{noun} 같"),
            accepts_bare_rest: true,
            rules: ResemblanceRuleIds {
                adnominal: "chain.resemblance_mitai_adnominal",
                adverbial: "chain.resemblance_mitai_adverbial",
                bare: "chain.resemblance_mitai_bare",
                general: "chain.resemblance_mitai",
            },
        },
        quote_next,
    )
}

fn is_fragmentary_head(tokens: &[Token], bunsetsu: &Bunsetsu, forms: &Resemblance) -> bool {
    if forms.rules.general.starts_with("chain.resemblance_orphan") {
        return bunsetsu
            .span
            .start
            .checked_sub(1)
            .is_some_and(|before| !tokens[before].is_sentence_end_mark());
    }
    matches!(bunsetsu.content(tokens), [only] if only.surface.chars().count() == 1 && !only.is(pos::NOUN))
}

fn is_janai_pair(ja: &Token, nai: &Token) -> bool {
    ja.is_fused_copula() && nai.is_nai_adjective()
}

fn janai_reminder_polite(rest: &[Token]) -> Option<bool> {
    let [ja, nai, tail @ ..] = rest else {
        return None;
    };
    if !is_janai_pair(ja, nai) {
        return None;
    }
    match tail {
        [] => Some(false),
        [ka] if is_ka_final(ka) => Some(false),
        [desu, ka] if desu.is_desu_aux() && is_ka_final(ka) => Some(true),
        _ => None,
    }
}

pub fn likens_to_range(tokens: &[Token], mitai: usize) -> bool {
    let Some(range) = mitai.checked_sub(1).map(|before| &tokens[before]) else {
        return false;
    };
    let after = tokens.get(mitai + 2);
    range.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
        && tokens.get(mitai + 1).filter(|copula| copula.is_da_aux()).is_some_and(|copula| {
            match copula.surface.as_ref() {
                "に" => !after.is_some_and(Token::states_impression),
                "な" => !after.is_some_and(|after| {
                    after.is(pos::PARTICLE) && matches!(after.surface.as_ref(), "の" | "ん" | "ので" | "のに" | "んで")
                }),
                _ => false,
            }
        })
}

fn follows_reason(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    bunsetsu.span.start.checked_sub(1).is_some_and(|before| {
        tokens[before].is(pos::CONJUNCTIVE_PARTICLE)
            && semantic_class::has_sym(tokens[before].surface.sym(), SemClass::ConjHeadSequence)
    })
}

pub fn interpret_resemblance_orphan(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let rest = bunsetsu.function(tokens);
    let guessed = if follows_reason(tokens, bunsetsu) { "그런 것" } else { "것" };
    if let Some(polite) = janai_reminder_polite(rest) {
        return Some(NominalChainMatch::predicate(
            Stem::lexical(format!("{guessed} 같"), PredKind::Descriptive),
            Inflection::plain(FrameEnding::REMINDER, "chain.resemblance_orphan_reminder")
                .with_polite(polite),
            "chain.resemblance_orphan_reminder",
        ));
    }
    let states_impression = tokens.get(bunsetsu.span.end).is_some_and(Token::states_impression);
    interpret_resemblance(
        tokens,
        bunsetsu,
        bunsetsu.content.end,
        Resemblance {
            adnominal: format!("{guessed} 같은"),
            adverbial: if states_impression {
                guessed.to_owned()
            } else {
                format!("{guessed}처럼")
            },
            stem: format!("{guessed} 같"),
            accepts_bare_rest: true,
            rules: ResemblanceRuleIds {
                adnominal: "chain.resemblance_orphan_adnominal",
                adverbial: "chain.resemblance_orphan_adverbial",
                bare: "chain.resemblance_orphan_bare",
                general: "chain.resemblance_orphan",
            },
        },
        quote_next,
    )
}
