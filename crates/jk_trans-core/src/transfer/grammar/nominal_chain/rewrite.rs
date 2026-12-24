use crate::transfer::layers::StemLayers;
use super::*;

pub mod function_at;
use self::function_at::function_rewrite_at;

pub fn rewrite_shaped_nante(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<(Vec<Token>, Bunsetsu)> {
    let head = tokens.get(bunsetsu.content.end.checked_sub(1)?)?;
    if !head.is(pos::ADJECTIVAL_NOUN_GENERAL) || bunsetsu.function.start >= bunsetsu.function.end {
        return None;
    }
    if quote_next.head_is_nominal {
        return None;
    }
    let first = &tokens[bunsetsu.function.start];
    if !first.is_surface(pos::ADVERBIAL_PARTICLE, "なんて") {
        return None;
    }
    let da = da_token("だ", CForm::TERMINAL_GENERAL);
    let mut virtual_tokens = Vec::with_capacity(tokens.len() + 1);
    virtual_tokens.extend_from_slice(&tokens[..bunsetsu.function.start]);
    virtual_tokens.push(da);
    virtual_tokens.extend_from_slice(&tokens[bunsetsu.function.start..]);
    let mut virtual_bunsetsu = bunsetsu.clone();
    virtual_bunsetsu.function =
        NormalizedSpan::new(bunsetsu.function.start, bunsetsu.function.end + 1);
    virtual_bunsetsu.span = NormalizedSpan::new(bunsetsu.span.start, bunsetsu.span.end + 1);
    virtual_bunsetsu.drop_merged_pieces();
    Some((virtual_tokens, virtual_bunsetsu))
}

pub const RULE_HONORIFIC_DE_IRASSHARU: &str = "chain.honorific_de_irassharu";

fn da_token(surface: &str, form: CForm) -> Token {
    Token {
        surface: surface.into(),
        lemma: "だ".into(),
        pos: pos!("助動詞"),
        conjugation_type: ctype!("助動詞-ダ"),
        form,
        ..Token::default()
    }
}

fn desu_token(surface: &str, form: CForm) -> Token {
    Token {
        surface: surface.into(),
        lemma: "です".into(),
        pos: pos!("助動詞"),
        conjugation_type: ctype!("助動詞-デス"),
        form,
        ..Token::default()
    }
}

fn is_masu_surface(token: Option<&Token>, surface: &str) -> bool {
    token.is_some_and(|t| t.is_masu() && t.surface.as_ref() == surface)
}

fn irassharu_replacement(verb: &Token, slice: &[Token]) -> Option<(usize, Token)> {
    let replaced = match verb.surface.as_ref() {
        "いらっしゃる" => {
            let before_no = slice.get(2).is_some_and(|no| {
                no.is_explanatory_no()
            });
            if before_no || verb.form.is_plain(JaForm::Adnominal) {
                (2, da_token("な", CForm::ADNOMINAL_GENERAL))
            } else if verb.form.is_plain(JaForm::Terminal) {
                (2, da_token("だ", CForm::TERMINAL_GENERAL))
            } else {
                return None;
            }
        }
        "いらっしゃっ" | "いらし" if slice.get(2).is_some_and(|t| t.is_ta_aux()) => {
            (2, da_token("だっ", CForm::CONTINUATIVE_SOKUONBIN))
        }
        "いらっしゃい" | "いらし"
            if is_masu_surface(slice.get(2), "ます")
                && slice.get(3).is_some_and(|t| t.is_desu_volitional()) =>
        {
            (4, desu_token("でしょう", CForm::VOLITIONAL_GENERAL))
        }
        "いらっしゃい" | "いらし" if is_masu_surface(slice.get(2), "ます") => {
            (3, desu_token("です", CForm::TERMINAL_GENERAL))
        }
        "いらっしゃい" | "いらし" if is_masu_surface(slice.get(2), "まし") => {
            (3, desu_token("でし", CForm::CONTINUATIVE_GENERAL))
        }
        "いらっしゃい" | "いらし" if is_masu_surface(slice.get(2), "ましょう") => {
            (3, desu_token("でしょう", CForm::VOLITIONAL_GENERAL))
        }
        _ => return None,
    };
    Some(replaced)
}

fn honorific_irassharu_tail(chain: &mut NominalChainMatch) -> Option<()> {
    match chain.tail.clone() {
        NominalTail::Copula(mut inflection) if chain.particles.is_empty() => {
            if inflection.polarity != Polarity::Affirmative {
                return None;
            }
            inflection.set_rule(RULE_HONORIFIC_DE_IRASSHARU);
            inflection.ending.typed.copula_body = Some(CopulaBody::Honorific);
            chain.tail = NominalTail::Copula(inflection);
        }
        NominalTail::Predicate(stem, inflection)
            if chain.words.is_empty() && stem.kind == PredKind::Descriptive =>
        {
            let honorific = Stem::layered_regular(
                &stem,
                Layer::honorific_as(Join::Eu, "으시", PredKind::Descriptive),
            )
            .as_honorific_si();
            chain.tail = NominalTail::Predicate(honorific, inflection);
        }
        _ => return None,
    }
    Some(())
}

pub fn interpret_de_irassharu(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
    register: LineRegister,
) -> Option<NominalChainMatch> {
    let start = bunsetsu.function.start;
    let end = bunsetsu.function.end;
    if start == 0 || end < start + 2 || bunsetsu.content.is_empty() {
        return None;
    }
    let head = &tokens[bunsetsu.content.end - 1];
    let counts_people = head.surface.ends_with('人')
        || semantic_class::has_sym(head.surface.sym(), SemClass::HitoriFutariWord);
    if !((head.is(pos::NOUN) && (!head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) || counts_people))
        || head.is(pos::ADJECTIVAL_NOUN)
        || head.is(pos::SUFFIX_NOMINAL))
    {
        return None;
    }
    let first = &tokens[start];
    let verb = &tokens[start + 1];
    let de_is_copula = first.is_de_copula_or_case();
    if !de_is_copula || !verb.is_lemma(pos::VERB, "いらっしゃる") {
        return None;
    }
    let (consumed, replacement) = irassharu_replacement(verb, &tokens[start..end])?;
    let mut virtual_tokens: Vec<Token> = Vec::with_capacity(tokens.len());
    virtual_tokens.extend_from_slice(&tokens[..start]);
    virtual_tokens.push(replacement);
    virtual_tokens.extend_from_slice(&tokens[start + consumed..]);
    let mut virtual_bunsetsu = bunsetsu.clone();
    let shrink = consumed - 1;
    virtual_bunsetsu.function = NormalizedSpan::new(start, end - shrink);
    virtual_bunsetsu.span = NormalizedSpan::new(bunsetsu.span.start, bunsetsu.span.end - shrink);
    virtual_bunsetsu.drop_merged_pieces();
    let mut chain = interpret_nominal_chain_core(
        origins,
        &virtual_tokens,
        &virtual_bunsetsu,
        dictionary,
        quote_next,
        register,
    )?;
    honorific_irassharu_tail(&mut chain)?;
    if counts_people
        && let Some(word) = chain.words.last_mut()
        && let Some(base) = gloss_shape::people_count_head(&word.korean)
    {
        word.set_text(format!("{base} 분"));
    }
    chain.rule_id = RULE_HONORIFIC_DE_IRASSHARU;
    chain.effect = ChainEffect::Plain;
    Some(chain)
}

pub fn rewrite_ni_nante(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<(Vec<Token>, Bunsetsu)> {
    let head = tokens.get(bunsetsu.content.end.checked_sub(1)?)?;
    if !(head.is(pos::ADJECTIVAL_NOUN) || head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)) {
        return None;
    }
    let [ni, nante] = &tokens[bunsetsu.function.start..bunsetsu.function.end] else {
        return None;
    };
    if !ni.is_ni_case_or_copula() || !nante.is_surface(pos::ADVERBIAL_PARTICLE, "なんて") {
        return None;
    }
    let mut virtual_tokens = tokens.to_vec();
    virtual_tokens[bunsetsu.function.end - 1] = Token::new("は", "助詞-係助詞", "は");
    Some((virtual_tokens, bunsetsu.clone()))
}

pub fn rewrite_de_aru(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    from: usize,
) -> Option<(Vec<Token>, Bunsetsu)> {
    let start = from;
    let end = bunsetsu.function.end;
    if start >= end {
        return None;
    }
    let mut replaced: Vec<Token> = Vec::with_capacity(end - start);
    let mut changed = false;
    let mut index = start;
    let shaped_head = tokens[bunsetsu.content.end.saturating_sub(1)].is(pos::ADJECTIVAL_NOUN)
        || tokens[bunsetsu.content.end.saturating_sub(1)].is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE);
    while index < end {
        let previous = index.checked_sub(1).map(|before| &tokens[before]);
        if shaped_head
            && let Some(news) = nanka_not_that_rewrite(&tokens[index..end])
        {
            replaced.extend(news);
            index += 1;
            changed = true;
        } else if index > 0
            && let Some((consumed, news)) = predicate_yagaru_desu(&tokens[index - 1], &tokens[index..end])
        {
            replaced.extend(news);
            index += consumed;
            changed = true;
        } else if index > 0
            && tokens[index - 1].is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
            && let [de, aru, te, ..] = &tokens[index..end]
            && de.is_de_copula()
            && aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
            && aru.surface.as_ref() == "あっ"
            && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て")
        {
            let mut da = de.clone();
            da.surface = "だ".into();
            da.form = CForm::TERMINAL_GENERAL;
            replaced.push(da);
            index += 3;
            changed = true;
        } else if let Some((consumed, news)) = function_rewrite_at(previous, &tokens[index..end]) {
            replaced.extend(news);
            index += consumed;
            changed = true;
        } else {
            replaced.push(tokens[index].clone());
            index += 1;
        }
    }
    if !changed {
        return None;
    }
    let mut virtual_tokens: Vec<Token> = Vec::with_capacity(tokens.len());
    virtual_tokens.extend_from_slice(&tokens[..start]);
    let new_end = start + replaced.len();
    virtual_tokens.extend(replaced);
    virtual_tokens.extend_from_slice(&tokens[end..]);
    let mut virtual_bunsetsu = bunsetsu.clone();
    virtual_bunsetsu.function = NormalizedSpan::new(bunsetsu.function.start, new_end);
    virtual_bunsetsu.span = NormalizedSpan::new(bunsetsu.span.start, new_end);
    virtual_bunsetsu.drop_merged_pieces();
    Some((virtual_tokens, virtual_bunsetsu))
}

pub fn nanka_not_that_follows(rest: &[Token]) -> bool {
    let is_ja = Token::is_fused_copula;
    let is_de = |t: &Token| {
        t.is_de_copula_or_case()
    };
    match rest {
        [ja, nai, ..] if is_ja(ja) => {
            nai.is(pos::ADJECTIVE_NON_INDEPENDENT) || nai.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        }
        [de, wa, nai, ..] if is_de(de) && wa.is_lemma(pos::BINDING_PARTICLE, "は") => {
            nai.is(pos::ADJECTIVE_NON_INDEPENDENT)
        }
        _ => false,
    }
}

fn nanka_not_that_rewrite(slice: &[Token]) -> Option<Vec<Token>> {
    let [nanka, rest @ ..] = slice else {
        return None;
    };
    if !nanka.is_surface(pos::ADVERBIAL_PARTICLE, "なんか") || !nanka_not_that_follows(rest) {
        return None;
    }
    let na = da_token("な", CForm::ADNOMINAL_GENERAL);
    let n = Token {
        surface: "ん".into(),
        lemma: "の".into(),
        pos: pos!("助詞-準体助詞"),
        kana: "なんか".into(),
        ..Token::default()
    };
    Some(vec![na, n])
}

fn yagaru_as_desu(slice: &[Token]) -> Option<(usize, Vec<Token>)> {
    let verb = slice.get(1)?;
    let masu = |surface: &str| {
        slice.get(2).is_some_and(|t| t.is_masu() && t.surface.as_ref() == surface)
    };
    match verb.surface.as_ref() {
        "やがる" => Some((2, vec![desu_token("です", CForm::TERMINAL_GENERAL)])),
        "やがっ" if slice.get(2).is_some_and(|t| t.is_ta_aux()) => {
            Some((2, vec![desu_token("でし", CForm::CONTINUATIVE_GENERAL)]))
        }
        "やがり" if masu("ます") => Some((3, vec![desu_token("です", CForm::TERMINAL_GENERAL)])),
        "やがり" if masu("まし") => Some((3, vec![desu_token("でし", CForm::CONTINUATIVE_GENERAL)])),
        "やがり" if masu("ましょう") => Some((3, vec![desu_token("でしょう", CForm::VOLITIONAL_GENERAL)])),
        _ => None,
    }
}

fn predicate_yagaru_desu(previous: &Token, slice: &[Token]) -> Option<(usize, Vec<Token>)> {
    let [de, verb, masu, ..] = slice else {
        return None;
    };
    let plain_form = previous.form.is(JaForm::Terminal) || previous.form.is(JaForm::Adnominal);
    (de.is_surface(pos::CONJUNCTIVE_PARTICLE, "で")
        && verb.is_lemma(pos::AUX_VERB, "やがる")
        && verb.surface.as_ref() == "やがり"
        && masu.is_masu()
        && (previous.is(pos::AUX_VERB) || previous.is(pos::ADJECTIVE) || previous.is(pos::VERB))
        && plain_form)
        .then(|| yagaru_as_desu(slice))
        .flatten()
}

fn plain_token(surface: &str, lemma: &str, pos: &'static str, conjugation_type: &str, form: CForm) -> Token {
    Token {
        surface: surface.into(),
        lemma: lemma.into(),
        pos: crate::token::Pos::of(pos),
        conjugation_type: CType::of(conjugation_type),
        form,
        ..Token::default()
    }
}

fn polite_negative_tail() -> Vec<Token> {
    vec![
        plain_token("あり", "有る", "動詞-非自立可能", "五段-ラ行", CForm::CONTINUATIVE_GENERAL),
        plain_token("ませ", "ます", "助動詞", "助動詞-マス", CForm::IRREALIS_GENERAL),
        plain_token("ん", "ず", "助動詞", "助動詞-ヌ", CForm::TERMINAL_HATSUONBIN),
    ]
}

fn polite_negative_ka(next: Option<&Token>, tail: &mut Vec<Token>) -> usize {
    match next {
        Some(ka) if ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") => {
            tail.push(plain_token("か", "か", "助詞-終助詞", "", CForm::EMPTY));
            1
        }
        _ => 0,
    }
}
