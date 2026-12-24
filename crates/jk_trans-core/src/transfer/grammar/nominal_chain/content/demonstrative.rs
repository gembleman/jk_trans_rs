use super::*;
use crate::symbol_map::{DEMONSTRATIVE_CERTAIN, DEMONSTRATIVE_STEM};
use crate::transfer::grammar::is_interrogative_word;
use crate::transfer::grammar::tail::darou::is_ka_final_lemma_without_wave_mark as is_ka;
use super::super::stages::first_hit;

pub struct DemonstrativeScan<'t> {
    tokens: &'t [Token],
    bunsetsu: &'t Bunsetsu,
    quote_next: QuoteNextContext<'t>,
    head: &'t Token,
    function: &'t [Token],
}

pub struct StemScan<'a, 't> {
    scan: &'a DemonstrativeScan<'t>,
    stem_text: &'static str,
}

impl StemScan<'_, '_> {
    fn final_predicate(&self, mood: FrameEnding, rule_id: &'static str) -> NominalChainMatch {
        let stem = Stem::new(self.stem_text, PredKind::Descriptive);
        NominalChainMatch::predicate(stem, Inflection::plain(mood, rule_id), rule_id)
    }
}

pub fn interpret_demonstrative_adverb_predicate(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let content_tokens = &tokens[bunsetsu.content.start..bunsetsu.content.end];
    let [head] = content_tokens else {
        return None;
    };
    if !head.is(pos::ADVERB) {
        return None;
    }
    let function = bunsetsu.function(tokens);
    let scan = DemonstrativeScan { tokens, bunsetsu, quote_next, head, function };
    if let Some(found) = fixed_form(&scan) {
        return Some(found);
    }
    let stem_scan = StemScan { scan: &scan, stem_text: demonstrative_stem_text(head)? };
    if let Some(found) = stem_form(&stem_scan) {
        return Some(found);
    }
    let copula_start = copula_entry_point(tokens, bunsetsu.content.end, true)?;
    let stem = Stem::new(stem_scan.stem_text, PredKind::Descriptive);
    let inflection = parse_copula_chain(tokens, copula_start, bunsetsu, quote_next, false, true)?;
    Some(NominalChainMatch::predicate(stem, inflection, "chain.demonstrative_adverb_predicate"))
}

fn fixed_form(scan: &DemonstrativeScan<'_>) -> Option<NominalChainMatch> {
    first_hit!(|member| member(scan);
        "YoroshikuNe" => yoroshiku_ne,
        "DouQuestion" => dou_question,
        "DouYara" => dou_yara,
        "DouDemo" => dou_demo,
        "DouKa" => dou_ka,
        "CertainKimatteru" => certain_kimatteru,
    )
    .flatten()
}

fn stem_form(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    first_hit!(|member| member(scan);
        "DaElongated" => da_elongated,
        "SouKaMo" => sou_ka_mo,
        "JanaiKaMo" => janai_ka_mo,
        "SouKaExclamative" => sou_ka_exclamative,
        "SouNeExclamative" => sou_ne_exclamative,
        "WonderFinal" => wonder_final,
        "NaNoDaExclamative" => na_no_da_exclamative,
        "OrphanNoPast" => orphan_no_past,
        "DouDaQuestion" => dou_da_question,
    )
    .flatten()
}

fn demonstrative_stem_text(head: &Token) -> Option<&'static str> {
    DEMONSTRATIVE_STEM.get_sym(head.lemma.text().sym())
}

fn yoroshiku_ne(scan: &DemonstrativeScan<'_>) -> Option<NominalChainMatch> {
    if scan.head.lemma.as_ref() == "宜しく"
        && let [ne] = scan.function
        && ne.is_ne_final_without_wave_mark()
        && scan.quote_next.is_final()
    {
        return Some(NominalChainMatch::fixed("잘 부탁해", "lex.yoroshiku_ne"));
    }
    None
}

fn dou_question(scan: &DemonstrativeScan<'_>) -> Option<NominalChainMatch> {
    if scan.head.lemma.as_ref() == "どう" && scan.function.is_empty() && scan.quote_next.is_question_punct() {
        return Some(NominalChainMatch::fixed("어때", "lex.dou_question"));
    }
    None
}

fn dou_yara(scan: &DemonstrativeScan<'_>) -> Option<NominalChainMatch> {
    if scan.head.lemma.as_ref() == "どう"
        && let [yara] = scan.function
        && yara.is_surface(pos::ADVERBIAL_PARTICLE, "やら")
    {
        return Some(NominalChainMatch::fixed("아무래도", "lex.douyara"));
    }
    None
}

fn dou_demo(scan: &DemonstrativeScan<'_>) -> Option<NominalChainMatch> {
    if scan.head.lemma.as_ref() == "どう"
        && match scan.function {
            [demo] => demo.surface.as_ref() == "でも",
            [de, mo] => {
                de.surface.as_ref() == "で" && mo.is_surface(pos::BINDING_PARTICLE, "も")
            }
            _ => false,
        }
    {
        return Some(NominalChainMatch::fixed("아무래도", "lex.dou_demo"));
    }
    None
}

fn dou_ka(scan: &DemonstrativeScan<'_>) -> Option<NominalChainMatch> {
    if scan.head.lemma.as_ref() == "どう"
        && let [ka] = scan.function
        && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
    {
        let previous_is_touten = scan.bunsetsu.content.start > 0
            && scan.tokens[scan.bunsetsu.content.start - 1]
                .is(pos::COMMA);
        let followed_by_pause_or_end =
            scan.quote_next.is_final_or_comma();
        if (scan.bunsetsu.content.start == 0 || previous_is_touten) && followed_by_pause_or_end {
            return Some(NominalChainMatch::fixed("부디", "lex.douka"));
        }
    }
    None
}

fn certain_kimatteru(scan: &DemonstrativeScan<'_>) -> Option<NominalChainMatch> {
    if scan.quote_next.follow.next_is_kimatteru()
        && let [ni] = scan.function
        && ni.is_ni_case_or_copula()
        && let Some(korean) = DEMONSTRATIVE_CERTAIN.get_sym(scan.head.lemma.text().sym())
    {
        return Some(NominalChainMatch::fixed(korean, "lex.demonstrative_certain"));
    }
    None
}

fn da_elongated(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    if let [da] = scan.scan.function
        && da.is_da_aux()
        && da.surface.as_ref() == "だ〜"
        && let Some(korean) = match scan.stem_text {
            "그렇" => Some("그래~"),
            "이렇" => Some("이래~"),
            "저렇" => Some("저래~"),
            "어떻" => Some("어때~"),
            _ => None,
        }
    {
        return Some(NominalChainMatch::fixed(korean, "lex.demonstrative_da_elongated"));
    }
    None
}

fn sou_ka_mo(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    if scan.scan.head.lemma.as_ref() == "そう"
        && let [ka, mo, tail @ ..] = scan.scan.function
        && ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か")
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
        && let Some(chain) = kamo_conjecture_from_base(
            Stem::new(scan.stem_text, PredKind::Descriptive),
            false,
            scan.scan.quote_next.next_is_shireru(),
            tail,
        )
    {
        return Some(chain);
    }
    None
}

fn janai_ka_mo(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    if let [ja, nai, ka, mo, tail @ ..] = scan.scan.function
        && ja.is_ja_contracted()
        && nai.is_nai_adjective()
        && nai.form.is(JaForm::Terminal)
        && (ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") || ka.is_lemma(pos::FINAL_PARTICLE, "か"))
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
        && let Some(chain) = kamo_no_shaped(
            Stem::new(scan.stem_text, PredKind::Descriptive),
            scan.stem_text,
            KamoNoShape::NegativeGuess,
            scan.scan.quote_next.next_is_shireru(),
            tail,
        )
    {
        return Some(chain);
    }
    None
}

fn sou_ka_exclamative(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    if scan.scan.head.lemma.as_ref() == "そう"
        && let [ka] = scan.scan.function
        && ka.is_lemma(pos::FINAL_PARTICLE, "か")
        && !scan.scan.quote_next.is_question_punct()
    {
        return Some(NominalChainMatch::fixed("그렇구나", "lex.sou_ka_exclamative"));
    }
    None
}

fn sou_ne_exclamative(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    if scan.scan.head.lemma.as_ref() == "そう"
        && let [ne] = scan.scan.function
        && ne.is_ne_final_without_wave_mark()
    {
        return Some(scan.final_predicate(FrameEnding::EXCLAMATIVE, "chain.sou_ne_exclamative"));
    }
    None
}

fn wonder_final(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    let is_na = |t: &Token| t.is_lemma(pos::FINAL_PARTICLE, "な") && !t.has_wave_dash();
    let is_kashira = |t: &Token| t.is_lemma(pos::FINAL_PARTICLE, "かしら") && !t.has_wave_dash();
    let is_wonder_final = match scan.scan.function {
        [a, b] => is_ka(a) && is_na(b),
        [a] => is_kashira(a),
        _ => false,
    };
    is_wonder_final
        .then(|| scan.final_predicate(FrameEnding::WONDER, "chain.demonstrative_adverb_wonder"))
}

fn is_colloquial_explanatory_n(token: &Token) -> bool {
    token.is_explanatory_no()
        && semantic_class::has_sym(token.surface.sym(), SemClass::ParticleNSurface)
}

fn na_no_da_exclamative(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    if let [na, n, da] = scan.scan.function
        && !is_interrogative_word(scan.scan.head)
        && na.is_da_aux()
        && na.form.is_plain(JaForm::Adnominal)
        && is_colloquial_explanatory_n(n)
        && da.is_copula(CopulaForm::Plain)
    {
        return Some(scan.final_predicate(FrameEnding::EXCLAMATIVE, "chain.demonstrative_adverb_exclamative"));
    }
    None
}

fn orphan_no_past(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    if scan.scan.quote_next.follow.orphan_no_follows
        && let [da, ta] = scan.scan.function
        && da.is_copula(CopulaForm::PlainPast)
        && ta.is_ta_aux()
    {
        let stem = Stem::new(scan.stem_text, PredKind::Descriptive);
        let inflection = Inflection::plain(FrameEnding::ADNOMINAL, "chain.demonstrative_adverb_orphan_no")
            .with_tense(Tense::Past);
        return Some(NominalChainMatch::predicate(
            stem,
            inflection,
            "chain.demonstrative_adverb_orphan_no",
        ));
    }
    None
}

fn dou_da_question(scan: &StemScan<'_, '_>) -> Option<NominalChainMatch> {
    if scan.scan.head.lemma.as_ref() == "どう"
        && let [da] = scan.scan.function
        && da.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(da, SemClass::DaJaLemma)
        && semantic_class::has_sym(da.surface.sym(), SemClass::DaJaDyaSurface)
        && (scan.scan.quote_next.is_final_or_comma() || scan.scan.quote_next.punct.ellipsis_only_next)
    {
        return Some(NominalChainMatch::fixed("어때", "lex.dou_da_question"));
    }
    None
}
