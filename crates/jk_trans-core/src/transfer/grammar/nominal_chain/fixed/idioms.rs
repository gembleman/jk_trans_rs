use super::*;
use super::super::reading::{is_quantity_tomo_head, is_tomo_suffix};
use super::super::stages::first_hit;
use crate::noun_class::{self, NounClass};
use crate::noun_facet;

const TARI_PERSON_FACET: &str = "person";
const TARI_BEARING_FACET: &str = "bearing";
const TARI_ROLE_STANCE_FACET: &str = "role_stance";

#[derive(Clone, Copy)]
pub struct FixedIdiomProbe<'a> {
    origins: Origins<'a>,
    tokens: &'a [Token],
    bunsetsu: &'a Bunsetsu,
    dictionary: &'a Dictionary,
    quote_next: QuoteNextContext<'a>,
}

impl<'a> FixedIdiomProbe<'a> {
    fn content(&self) -> &'a [Token] {
        &self.tokens[self.bunsetsu.content.start..self.bunsetsu.content.end]
    }

    fn tail(&self) -> &'a [Token] {
        &self.tokens[self.bunsetsu.content.end..self.bunsetsu.function.end]
    }

    fn function(&self) -> &'a [Token] {
        self.bunsetsu.function(self.tokens)
    }

    fn single_content(&self) -> Option<&'a Token> {
        match self.content() {
            [only_content] => Some(only_content),
            _ => None,
        }
    }

    fn content_words(&self, tokens: &[Token]) -> Vec<NominalWord> {
        translate_content_words(self.dictionary, tokens)
    }
}

pub(in crate::transfer::grammar::nominal_chain) fn nominal_fixed_idioms(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> NominalStageStep {
    let probe = FixedIdiomProbe { origins, tokens, bunsetsu, dictionary, quote_next };
    first_hit!(|member| member(&probe);
        "IdiomDeYokatta" => try_de_yokatta,
        "GenkiDeNe" => try_genki_de_ne,
        "Koso" => try_koso,
        "NounDe" => try_noun_de,
        "HeadcountDe" => try_headcount_de,
        "TariAdnominal" => try_tari_adnominal,
        "NoGotoku" => try_no_gotoku,
        "Gotoki" => try_gotoki,
        "HitoriDe" => try_hitori_de,
        "AmariNiMo" => try_amari_ni_mo,
        "NanToQuote" => try_nan_to_quote,
        "NanTeAsk" => try_nan_te_ask,
        "SoreNara" => try_sore_nara,
        "NanNara" => try_nan_nara,
        "WhYara" => try_wh_embedded,
        "KuraiKiri" => try_kurai_kiri,
        "FutariKiri" => try_futari_kiri,
        "QuantityTomo" => try_quantity_tomo,
        "IsshoNiDup" => try_issho_ni_dup,
        "IsshoNi" => try_issho_ni,
        "ParticleIdiom" => try_particle_idiom,
        "TadaDeSae" => try_tada_de_sae,
        "NanDattaTara" => try_nan_datta_tara,
    )
    .flatten()
    .map_or(NominalStageStep::Pass, |chain| NominalStageStep::decided(Some(chain)))
}

fn try_de_yokatta(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    interpret_de_yokatta(p.origins, p.tokens, p.bunsetsu, p.dictionary, p.quote_next)
}

fn try_genki_de_ne(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    if let [de, ne] = p.tail()
        && only_content.is_lemma(pos::NOUN, "元気")
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && ne.is_surface(pos::FINAL_PARTICLE, "ね")
        && (p.quote_next.is_final())
    {
        return Some(NominalChainMatch::fixed("잘 지내", "lex.genki_de_ne"));
    }
    None
}

fn try_koso(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let korean = koso_idiom(p.tokens, p.bunsetsu)?;
    Some(NominalChainMatch::fixed(korean, "lex.koso_idiom"))
}

fn try_noun_de(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let korean = noun_de_idiom(p.tokens, p.bunsetsu)?;
    Some(NominalChainMatch::fixed(korean, "lex.noun_de_idiom"))
}

fn try_headcount_de(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    compound_headcount_de(p.tokens, p.bunsetsu, p.dictionary)
}

fn try_tari_adnominal(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let [tari] = p.tail() else { return None };
    if !(tari.is(pos::AUX_VERB)
        && tari.lemma.as_ref().starts_with("たり")
        && tari.form.is_plain(JaForm::Adnominal)
        && matches!(
            p.quote_next.kind(),
            Some(BunsetsuKind::Nominal | BunsetsuKind::Predicate)
        ))
    {
        return None;
    }
    if let Some(only_content) = p.single_content()
        && only_content.is_lemma(pos::PRONOUN, "何")
    {
        return Some(NominalChainMatch::fixed("이 무슨", "lex.nantaru"));
    }
    if let Some(head) = p.single_content()
        && let Some(chain) = tari_head_predicate(p, head, tari)
    {
        return Some(chain);
    }
    if let Some(chain) = tari_role_head(p, tari) {
        return Some(chain);
    }
    Some(NominalChainMatch {
        words: p.content_words(p.content()),
        tail: NominalTail::Copula(Inflection::plain(FrameEnding::ADNOMINAL, "chain.tari_adnominal")),
        rule_id: "chain.tari_adnominal",
        ..Default::default()
    })
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum TariHeadClass {
    Bearing,
    RoleStance,
}

fn has_noun_facet(token: &Token, facet: &'static str) -> bool {
    let facets = noun_facet::facet_ids(std::iter::once(facet));
    noun_facet::token_has_noun_facet(token, 0, &facets)
}

fn is_tari_role_holder(host: &Token) -> bool {
    host.is(pos::NOUN)
        && !host.is(pos::NOUN_PROPER)
        && (has_noun_facet(host, TARI_PERSON_FACET)
            || noun_class::token_noun_classes(host)
                .iter()
                .any(|class| matches!(class, NounClass::Person | NounClass::Group | NounClass::Org)))
}

fn tari_head_class(head: &Token) -> Option<TariHeadClass> {
    if !head.is(pos::NOUN) || head.is(pos::NOUN_PROPER) {
        return None;
    }
    if has_noun_facet(head, TARI_PERSON_FACET) {
        None
    } else if has_noun_facet(head, TARI_BEARING_FACET) {
        Some(TariHeadClass::Bearing)
    } else if has_noun_facet(head, TARI_ROLE_STANCE_FACET) {
        Some(TariHeadClass::RoleStance)
    } else {
        None
    }
}

fn tari_role_head(p: &FixedIdiomProbe, copula: &Token) -> Option<NominalChainMatch> {
    if !is_tari_copula_adnominal(copula) {
        return None;
    }
    let class = tari_head_class(p.quote_next.next_content_last_token()?)?;
    if !is_tari_role_holder(p.content().last()?) {
        return None;
    }
    let noun = join_nominal_words(&p.content_words(p.content()))?;
    let (text, rule_id) = match class {
        TariHeadClass::Bearing => (format!("{noun}다운"), "chain.tari_bearing"),
        TariHeadClass::RoleStance => {
            (format!("{noun}{}서의", crate::hangul::josa_ro(&noun)), "chain.tari_role_stance")
        }
    };
    Some(NominalChainMatch::fixed(text, rule_id))
}

fn tari_head_predicate(
    p: &FixedIdiomProbe,
    head: &Token,
    copula: &Token,
) -> Option<NominalChainMatch> {
    if head.is(pos::ADJECTIVAL_NOUN_TARI) {
        return interpret_shaped(p.origins, p.tokens, p.bunsetsu, head, p.dictionary, p.quote_next)
            .or_else(|| tari_basic_adjective(p, head));
    }
    if !is_tari_copula_adnominal(copula) {
        return None;
    }
    tari_basic_adjective(p, head)
}

fn tari_basic_adjective(p: &FixedIdiomProbe, head: &Token) -> Option<NominalChainMatch> {
    let words = p.content_words(p.content());
    let [word] = words.as_slice() else { return None };
    let korean = match word.kind {
        WordKind::Unknown => sino_last_resort_reading(&word.korean)?,
        _ => word.korean.clone(),
    };
    basic_hada_adjective_adnominal(head, &korean)
}

fn is_gotoshi_form(t: &Token, form: JaForm) -> bool {
    t.is(pos::AUX_VERB) && t.lemma.as_ref() == "ごとし" && t.form.is_plain(form)
}

fn is_gotoshi(t: &Token) -> bool {
    is_gotoshi_form(t, JaForm::Terminal)
}

fn is_gotoki(t: &Token) -> bool {
    is_gotoshi_form(t, JaForm::Adnominal)
}

fn is_gotoku(t: &Token) -> bool {
    is_gotoshi_form(t, JaForm::Continuative)
}

fn is_genitive_no(t: &Token) -> bool {
    t.is_lemma(pos::CASE_PARTICLE, "の")
}

fn try_no_gotoku(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    if let [no, gotoku] = p.tail()
        && is_genitive_no(no)
        && is_gotoku(gotoku)
    {
        return Some(NominalChainMatch {
            words: p.content_words(p.content()),
            particles: vec![ParticleKind::LikeText("처럼")],
            rule_id: "chain.no_gotoku",
            ..Default::default()
        });
    }
    None
}

fn is_no_gotoshi(tokens: &[Token]) -> bool {
    match tokens {
        [no, gotoshi] => is_genitive_no(no) && is_gotoshi(gotoshi),
        [no, gotoshi, da] => is_genitive_no(no) && is_gotoshi(gotoshi) && da.is_da_aux(),
        _ => false,
    }
}

fn gotoki_suffix(p: &FixedIdiomProbe) -> Option<&'static str> {
    let quote_next = p.quote_next;
    let function_tokens = match p.tail() {
        [no, rest @ ..]
            if is_genitive_no(no) && matches!(rest, [g] | [g, _] if is_gotoki(g)) =>
        {
            rest
        }
        other => other,
    };
    match function_tokens {
        tokens
            if is_no_gotoshi(tokens)
                && (quote_next.ends_utterance() || quote_next.is_comma()) =>
        {
            Some("같다")
        }
        [gotoki, ni] if is_gotoki(gotoki) && ni.is_surface(pos::CASE_PARTICLE, "に") => {
            Some("같은 것에게")
        }
        [gotoki] if is_gotoki(gotoki) && quote_next.head_is_nominal => Some("같은"),
        [gotoki, ga]
            if is_gotoki(gotoki) && ga.is(pos::PARTICLE) && ga.surface.as_ref() == "が" =>
        {
            Some("같은 것이")
        }
        [gotoki, de] if is_gotoki(gotoki) && de.is_de_copula_or_case() => Some("같은 것으로"),
        [gotoki] if is_gotoki(gotoki) && quote_next.is_final_or_comma() => Some("같은 것"),
        [gotoki, no]
            if is_gotoki(gotoki)
                && no.is_surface(pos::CASE_PARTICLE, "の")
                && quote_next.head_is_nominal =>
        {
            Some("같은")
        }
        _ => None,
    }
}

fn try_gotoki(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    if !p.tail().iter().take(2).any(|token| token.is(pos::AUX_VERB)) {
        return None;
    }
    let suffix = gotoki_suffix(p)?;
    let mut words = p.content_words(p.content());
    words.push(NominalWord::plain(suffix, "lex.gotoki"));
    Some(NominalChainMatch {
        words,
        rule_id: "chain.gotoki",
        ..Default::default()
    })
}

fn try_hitori_de(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    if let [only_function] = p.tail()
        && only_function.is_surface(pos::CASE_PARTICLE, "で")
        && only_content.lemma.as_ref() == "一人"
    {
        return Some(NominalChainMatch::fixed("혼자", "lex.native_numeral"));
    }
    None
}

fn try_amari_ni_mo(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    if let [ni, mo] = p.tail()
        && only_content.is_lemma(pos::ADJECTIVAL_NOUN, "余り")
        && ni.is_da_aux()
        && ni.form == CForm::CONTINUATIVE_NI
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
    {
        return Some(NominalChainMatch::fixed("너무나도", "lex.amarinimo"));
    }
    None
}

fn try_nan_to_quote(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    if let [to] = p.tail()
        && only_content.is_lemma(pos::PRONOUN, "何")
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && p.quote_next.quote.licenses_tte_quote()
    {
        let word = NominalChainMatch::fixed("뭐", "lex.nan_to_quote");
        return Some(word.with_particles(vec![ParticleKind::NanteQuote]));
    }
    None
}

fn try_nan_te_ask(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    if let [te] = p.tail()
        && only_content.is_lemma(pos::PRONOUN, "何")
        && te.is(pos::ADVERBIAL_PARTICLE)
        && te.surface.as_ref() == "て"
        && p.quote_next.nante_ask()
    {
        return Some(NominalChainMatch::fixed("뭐라고", "lex.nan_te_ask"));
    }
    None
}

fn try_sore_nara(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    let [condition, rest @ ..] = p.tail() else {
        return None;
    };
    if !(only_content.is_lemma(pos::PRONOUN, "其れ")
        && condition.is_da_aux()
        && condition.form.is_plain(JaForm::Conditional))
    {
        return None;
    }
    match rest {
        [] => Some(NominalChainMatch::fixed("그럼", "lex.sore_nara")),
        [ba] if ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") => {
            Some(NominalChainMatch::fixed("그렇다면", "lex.sore_nara"))
        }
        _ => None,
    }
}

fn try_nan_nara(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    if let [only_function] = p.tail()
        && only_function.is_da_aux()
        && only_content.is_lemma(pos::PRONOUN, "何")
        && only_function.form.is_plain(JaForm::Conditional)
    {
        return Some(NominalChainMatch::fixed("뭣하면", "lex.nan_nara"));
    }
    None
}

fn try_wh_embedded(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    let (asking, after) = p.function().split_first()?;
    let wondered = asking.is_surface(pos::ADVERBIAL_PARTICLE, "やら")
        && after.is_empty()
        && p.quote_next.next_is_uncertain_verb();
    if !wondered && asking.mark.retag != Some(crate::token::RetagMark::IndirectQuestion) {
        return None;
    }
    let focus = match after {
        [] => "",
        [only] => match only.surface.as_ref() {
            "は" => "는",
            "を" => "를",
            "も" => "도",
            "が" => "가",
            _ => return None,
        },
        _ => return None,
    };
    let korean = match only_content.surface.as_ref() {
        "誰" | "だれ" => "누군지",
        "何" | "なに" | "なん" => "뭔지",
        "どこ" => "어딘지",
        "いつ" => "언제인지",
        "どれ" => "어느 건지",
        "どちら" | "どっち" => "어느 쪽인지",
        "どなた" => "누구신지",
        _ => return None,
    };
    Some(NominalChainMatch::fixed(format!("{korean}{focus}"), "lex.wh_embedded"))
}

fn try_kurai_kiri(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    kurai_kiri_de_fixed(p.tokens, p.bunsetsu, p.dictionary)
}

fn try_futari_kiri(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let korean = futari_kiri_korean(p.tokens, p.bunsetsu)?;
    Some(NominalChainMatch::fixed(korean, "lex.futari_kiri"))
}

const UNIVERSAL_QUANTIFIER_KOREAN: &str = "모두";

struct QuantityTomoHead<'a> {
    head: &'a [Token],
    particle: Option<ParticleKind>,
}

impl<'a> QuantityTomoHead<'a> {
    fn plain(head: &'a [Token]) -> Self {
        Self { head, particle: None }
    }
}

fn totality_particle_kind(particle: &Token) -> Option<ParticleKind> {
    if particle.is_surface(pos::CASE_PARTICLE, "が") {
        Some(ParticleKind::Subject)
    } else if particle.is_surface(pos::CASE_PARTICLE, "を") {
        Some(ParticleKind::Object)
    } else if particle.is_lemma(pos::BINDING_PARTICLE, "は") {
        Some(ParticleKind::Topic)
    } else if particle.is_surface(pos::CASE_PARTICLE, "の") {
        Some(ParticleKind::Genitive)
    } else {
        None
    }
}

fn quantity_tomo_head<'a>(p: &FixedIdiomProbe<'a>) -> Option<QuantityTomoHead<'a>> {
    match (p.content(), p.function()) {
        (head, [to, mo])
            if to.is_surface(pos::CASE_PARTICLE, "と") && mo.is_surface(pos::BINDING_PARTICLE, "も") =>
        {
            Some(QuantityTomoHead::plain(head))
        }
        ([head @ .., tomo], []) if is_tomo_suffix(tomo) => Some(QuantityTomoHead::plain(head)),
        ([head @ .., tomo], [particle]) if is_tomo_suffix(tomo) => Some(QuantityTomoHead {
            head,
            particle: Some(totality_particle_kind(particle)?),
        }),
        _ => None,
    }
}

fn modifies_formal_noun(tokens: &[Token], verb_index: usize) -> bool {
    let auxiliaries = tokens[verb_index + 1..].iter().take_while(|token| token.is(pos::AUX_VERB));
    let clause_end = verb_index + 1 + auxiliaries.count();
    tokens[clause_end - 1].form.is_plain(JaForm::Adnominal)
        && tokens
            .get(clause_end)
            .is_some_and(|head| semantic_class::has_exact_lemma(head, SemClass::FormalNounLemma))
}

fn reports_hearsay(p: &FixedIdiomProbe) -> bool {
    let verb_index = p.bunsetsu.function.end;
    let Some(verb) = p.tokens.get(verb_index) else { return false };
    semantic_class::has_exact_lemma(verb, SemClass::QuoteVerbSay)
        && (verb.is_godan_potential_verb()
            || p.tokens.get(verb_index + 1).is_some_and(|aux| aux.is_passive_aux()))
        && !modifies_formal_noun(p.tokens, verb_index)
}

fn try_quantity_tomo(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let QuantityTomoHead { head, particle } = quantity_tomo_head(p)?;
    if !is_quantity_tomo_head(head) || reports_hearsay(p) {
        return None;
    }
    let mut words = p.content_words(head);
    let totality_word = if particle.is_some() { UNIVERSAL_QUANTIFIER_KOREAN } else { "다" };
    let already_universal =
        words.last().is_some_and(|word| word.korean.ends_with(UNIVERSAL_QUANTIFIER_KOREAN));
    if !already_universal {
        words.push(NominalWord::plain(totality_word, "lex.quantity_tomo"));
    }
    Some(NominalChainMatch {
        words,
        particles: particle.into_iter().collect(),
        rule_id: "chain.quantity_tomo",
        ..Default::default()
    })
}

fn try_issho_ni_dup(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let tokens = p.tokens;
    let start = p.bunsetsu.content.start;
    if let [ishho, ni] = &tokens[start..p.bunsetsu.function.end]
        && ishho.is(pos::NOUN)
        && ishho.lemma.as_ref() == "一緒"
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && start >= 2
        && tokens[start - 2].lemma.as_ref() == "皆"
        && tokens[start - 1].is_surface(pos::CASE_PARTICLE, "で")
    {
        return Some(NominalChainMatch::fixed("", "lex.issho_ni_dup"));
    }
    None
}

fn try_issho_ni(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let [prefix @ .., ishho] = p.content() else { return None };
    if !(ishho.is(pos::NOUN)
        && ishho.lemma.as_ref() == "一緒"
        && matches!(p.function(), [ni] if ni.is_surface(pos::CASE_PARTICLE, "に")))
    {
        return None;
    }
    if prefix.is_empty() {
        return Some(NominalChainMatch::fixed("같이", "lex.issho_ni"));
    }
    if matches!(prefix, [honorific] if honorific.is_go_prefix()) {
        return Some(NominalChainMatch::fixed("함께", "lex.issho_ni"));
    }
    if matches!(prefix, [futari] if is_futari_token(futari)) {
        return Some(NominalChainMatch::fixed("둘이 함께", "lex.issho_ni"));
    }
    let mut words = p.content_words(prefix);
    if words.iter().all(|word| !word.unknown) && !words.is_empty() {
        words.push(NominalWord::plain("같이", "lex.issho_ni"));
        return Some(NominalChainMatch {
            words,
            rule_id: "chain.issho_ni",
            ..Default::default()
        });
    }
    None
}

fn try_particle_idiom(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    let [particle] = p.function() else { return None };
    if !(particle.is(pos::ADVERBIAL_PARTICLE) || particle.is(pos::CONJUNCTIVE_PARTICLE)) {
        return None;
    }
    let korean = match (only_content.lemma.as_ref(), p.function()) {
        ("何", [yara]) if yara.is_surface(pos::ADVERBIAL_PARTICLE, "やら") => "뭔가",
        ("残念", [nagara]) if nagara.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") => {
            "유감스럽게도"
        }
        ("勝手", [nagara]) if nagara.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") => {
            "멋대로지만"
        }
        ("陰", [nagara]) if nagara.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") => "남몰래",
        _ => return None,
    };
    Some(NominalChainMatch::fixed(korean, "lex.fixed_particle_idiom"))
}

fn try_tada_de_sae(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    if let [de, sae] = p.function()
        && only_content.is(pos::NOUN)
        && semantic_class::has_sym(only_content.surface.sym(), SemClass::TadaSurface)
        && de.is_de_copula_or_case()
        && sae.is_surface(pos::ADVERBIAL_PARTICLE, "さえ")
    {
        return Some(NominalChainMatch::fixed("안 그래도", "lex.tada_de_sae"));
    }
    None
}

fn try_nan_datta_tara(p: &FixedIdiomProbe) -> Option<NominalChainMatch> {
    let only_content = p.single_content()?;
    if let [datt, tara] = p.tail()
        && only_content.is_lemma(pos::PRONOUN, "何")
        && datt.is_copula(CopulaForm::PlainPast)
        && tara.is_tara_aux()
    {
        return Some(NominalChainMatch::fixed("뭣하면", "lex.nan_nara"));
    }
    None
}
