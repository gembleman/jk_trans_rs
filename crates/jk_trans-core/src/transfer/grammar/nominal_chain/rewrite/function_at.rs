use super::*;
use super::super::stages::first_hit;

type Rewritten = Option<(usize, Vec<Token>)>;

#[derive(Clone, Copy)]
pub struct RewriteCall<'a> {
    previous: Option<&'a Token>,
    slice: &'a [Token],
    first: &'a Token,
}

#[derive(Clone, Copy)]
pub struct CopulaVerbCall<'a> {
    previous: Option<&'a Token>,
    slice: &'a [Token],
    first: &'a Token,
    verb: &'a Token,
}

pub fn function_rewrite_at(previous: Option<&Token>, slice: &[Token]) -> Rewritten {
    let call = RewriteCall { previous, slice, first: slice.first()? };
    first_hit!(|member| member(&call);
        "NanteToka" => try_nante_toka,
        "KaraShite" => try_kara_shite,
        "Maseneu" => try_maseneu,
        "DeWaAru" => try_de_wa_aru,
        "PlainCopulaKa" => try_plain_copula_ka,
        "DeWaGozaranu" => try_de_wa_gozaranu,
        "DePoliteCopula" => try_de_polite_copula,
        "DeCopulaVerb" => try_de_copula_verb,
    )
    .flatten()
}

fn bare_word(surface: &'static str, pos: &'static str) -> Token {
    plain_token(surface, surface, pos, "", CForm::EMPTY)
}

fn bare_na() -> Token {
    plain_token("な", "だ", "助動詞", "", CForm::ADNOMINAL_GENERAL)
}

fn nominal_no() -> Token {
    plain_token("の", "の", "助詞-準体助詞", "", CForm::EMPTY)
}

fn is_past_ta(token: Option<&Token>) -> bool {
    token.is_some_and(|t| t.is_ta_aux())
}

fn is_nu(token: Option<&Token>) -> bool {
    token.is_some_and(|t| t.is(pos::AUX_VERB) && semantic_class::has_sym(t.surface.sym(), SemClass::NuNAuxSurface))
}

fn negative_polite_tail(first: &Token) -> Vec<Token> {
    let mut tail = polite_negative_tail();
    let topic = plain_token("は", "は", "助詞-係助詞", "", CForm::EMPTY);
    tail.splice(0..0, [first.clone(), topic]);
    tail
}

fn try_nante_toka(call: &RewriteCall<'_>) -> Rewritten {
    let RewriteCall { slice, first, .. } = *call;
    let [_, no, particle, ..] = slice else {
        return None;
    };
    let toka_follows = particle.is_lemma(pos::BINDING_PARTICLE, "は")
        || particle.is_surface(pos::CASE_PARTICLE, "が")
        || particle.is_surface(pos::BINDING_PARTICLE, "も")
        || particle.is_surface(pos::CASE_PARTICLE, "を");
    if !first.is_surface(pos::ADVERBIAL_PARTICLE, "なんて")
        || !no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
        || !toka_follows
    {
        return None;
    }
    let toka = [bare_word("と", "助詞-格助詞"), bare_word("か", "助詞-副助詞"), particle.clone()];
    Some((3, toka.to_vec()))
}

fn try_kara_shite(call: &RewriteCall<'_>) -> Rewritten {
    let RewriteCall { slice, first, .. } = *call;
    let [_, shi, te, ..] = slice else {
        return None;
    };
    (first.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && shi.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
        && shi.surface.as_ref() == "し"
        && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て"))
    .then(|| (3, vec![first.clone()]))
}

fn try_maseneu(call: &RewriteCall<'_>) -> Rewritten {
    let RewriteCall { slice, first, .. } = *call;
    let nu = slice.get(1)?;
    if !first.is_masu_mase()
        || !nu.is_lemma(pos::AUX_VERB, "ず")
        || nu.surface.as_ref() != "ぬ"
    {
        return None;
    }
    let mut n = nu.clone();
    n.surface = "ん".into();
    n.form = CForm::TERMINAL_HATSUONBIN;
    Some((2, vec![first.clone(), n]))
}

fn try_de_wa_aru(call: &RewriteCall<'_>) -> Rewritten {
    let RewriteCall { slice, first, .. } = *call;
    let [_, wa, aru, rest @ ..] = slice else {
        return None;
    };
    if !first.is_de_copula_or_case()
        || !wa.is_lemma(pos::BINDING_PARTICLE, "は")
        || !aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        || aru.surface.as_ref() != "ある"
    {
        return None;
    }
    match rest {
        [ka, mo, ..] if ka.is_ka_particle() && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            Some((3, Vec::new()))
        }
        [no, ka, ..] if no.is(pos::NOMINALIZING_PARTICLE) && ka.is_ka_particle() => {
            Some((3, vec![bare_na()]))
        }
        [ka, ..] if ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") => {
            Some((3, vec![bare_na(), nominal_no()]))
        }
        [mai, ..] if mai.is_lemma(pos::AUX_VERB, "まい") => {
            let nai = plain_token("ない", "無い", "形容詞-非自立可能", "", CForm::TERMINAL_GENERAL);
            let darou = plain_token("だろう", "だ", "助動詞", "", CForm::VOLITIONAL_GENERAL);
            Some((4, vec![first.clone(), wa.clone(), nai, darou]))
        }
        _ => None,
    }
}

fn try_plain_copula_ka(call: &RewriteCall<'_>) -> Rewritten {
    let RewriteCall { slice, first, .. } = *call;
    (first.is_copula(CopulaForm::Plain)
        && first.form.is_plain(JaForm::Terminal)
        && slice.get(1).is_some_and(|ka| ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か")))
    .then(|| (1, vec![bare_na(), nominal_no()]))
}

fn try_de_wa_gozaranu(call: &RewriteCall<'_>) -> Rewritten {
    let RewriteCall { slice, first, .. } = *call;
    let [_, wa, gozara, nu, ..] = slice else {
        return None;
    };
    if !first.is_de_copula_or_case()
        || !wa.is_lemma(pos::BINDING_PARTICLE, "は")
        || !gozara.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る")
        || gozara.surface.as_ref() != "ござら"
        || !nu.is(pos::AUX_VERB)
        || !semantic_class::has_sym(nu.surface.sym(), SemClass::NuNAuxSurface)
    {
        return None;
    }
    let mut tail = polite_negative_tail();
    tail.splice(0..0, [first.clone(), wa.clone()]);
    let extra = polite_negative_ka(slice.get(4), &mut tail);
    Some((4 + extra, tail))
}

fn try_de_polite_copula(call: &RewriteCall<'_>) -> Rewritten {
    let RewriteCall { slice, first, .. } = *call;
    let verb = slice.get(1)?;
    if !(first.is_da_aux() || first.is_surface(pos::CASE_PARTICLE, "で"))
        || first.surface.as_ref() != "で"
        || !verb.is_copula(CopulaForm::Polite)
    {
        return None;
    }
    let ka_follows = slice.get(2).is_some_and(|ka| ka.is_lemma(pos::FINAL_PARTICLE, "か"));
    let consumed = if ka_follows { 3 } else { 2 };
    Some((consumed, vec![bare_word("で", "助詞-格助詞")]))
}

fn try_de_copula_verb(call: &RewriteCall<'_>) -> Rewritten {
    let RewriteCall { previous, slice, first } = *call;
    let verb = slice.get(1)?;
    let de_is_copula = first.is_de_copula()
        || (first.is_surface(pos::CASE_PARTICLE, "で")
            && (verb.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る")
                || verb.is_lemma(pos::AUX_VERB, "やがる")));
    if !de_is_copula {
        return None;
    }
    let verb_call = CopulaVerbCall { previous, slice, first, verb };
    first_hit!(|member| member(&verb_call);
        "Yagaru" => try_yagaru,
        "MasenPolite" => try_masen_polite,
        "GozaranuPlain" => try_gozaranu_plain,
        "AruForms" => try_aru_forms,
        "GozaruForms" => try_gozaru_forms,
    )
    .flatten()
}

fn try_yagaru(call: &CopulaVerbCall<'_>) -> Rewritten {
    call.verb.is_lemma(pos::AUX_VERB, "やがる").then(|| yagaru_as_desu(call.slice)).flatten()
}

fn try_masen_polite(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { slice, first, verb, .. } = *call;
    let aru_or_gozaru = verb.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        || verb.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る");
    (semantic_class::has_sym(verb.surface.sym(), SemClass::AriGozaiSurface)
        && aru_or_gozaru
        && slice.get(2).is_some_and(Token::is_masu_mase)
        && is_nu(slice.get(3)))
    .then(|| (4, negative_polite_tail(first)))
}

fn try_gozaranu_plain(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { slice, first, verb, .. } = *call;
    if !verb.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る")
        || verb.surface.as_ref() != "ござら"
        || !is_nu(slice.get(2))
    {
        return None;
    }
    let mut tail = negative_polite_tail(first);
    let extra = polite_negative_ka(slice.get(3), &mut tail);
    Some((3 + extra, tail))
}

fn try_aru_forms(call: &CopulaVerbCall<'_>) -> Rewritten {
    if !call.verb.is_lemma(pos::VERB_NON_INDEPENDENT, "有る") {
        return None;
    }
    first_hit!(|member| member(call);
        "AttaTarou" => try_atta_tarou,
        "AruClauseEnd" => try_aru_clause_end,
        "AttaPast" => try_atta_past,
        "AttaTari" => try_atta_tari,
        "Arou" => try_arou,
        "AriMasu" => try_ari_masu,
        "AriMashi" => try_ari_mashi,
        "AriMashou" => try_ari_mashou,
        "AriNagara" => try_ari_nagara,
        "AtteTe" => try_atte_te,
        "AriBare" => try_ari_bare,
    )
    .flatten()
}

fn try_gozaru_forms(call: &CopulaVerbCall<'_>) -> Rewritten {
    if !call.verb.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る") {
        return None;
    }
    first_hit!(|member| member(call);
        "Gozaru" => try_gozaru,
        "Gozarou" => try_gozarou,
        "Gozatta" => try_gozatta,
        "Gozaimasu" => try_gozaimasu,
        "Gozaimashi" => try_gozaimashi,
        "Gozaimashou" => try_gozaimashou,
    )
    .flatten()
}

fn try_atta_tarou(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { slice, verb, .. } = *call;
    let ta = slice.get(2).filter(|t| {
        t.is_ta_aux() && semantic_class::has_sym(t.surface.sym(), SemClass::TaroSurface)
    });
    let ta = ta.filter(|_| verb.surface.as_ref() == "あっ")?;
    let darou = if ta.surface.as_ref() == "たろ" { "だろ" } else { "だろう" };
    let mut plain_ta = ta.clone();
    plain_ta.surface = "た".into();
    plain_ta.form = CForm::TERMINAL_GENERAL;
    let atta = da_token("だっ", CForm::CONTINUATIVE_SOKUONBIN);
    Some((3, vec![atta, plain_ta, da_token(darou, CForm::VOLITIONAL_GENERAL)]))
}

fn try_aru_clause_end(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { slice, verb, .. } = *call;
    if verb.surface.as_ref() != "ある" || !verb.form.function.ends_clause() {
        return None;
    }
    let ka_mo = slice.get(2).is_some_and(|ka| {
        ka.is_ka_particle() && slice.get(3).is_some_and(|mo| mo.is_surface(pos::BINDING_PARTICLE, "も"))
    });
    let nara = slice
        .get(2)
        .is_some_and(|t| t.is_da_aux() && t.form.is_plain(JaForm::Conditional));
    if ka_mo || nara {
        return Some((2, Vec::new()));
    }
    if slice.get(2).is_some_and(|ka| ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")) {
        let na = da_token("な", CForm::ADNOMINAL_GENERAL);
        return Some((2, vec![na, nominal_no()]));
    }
    let before_no = slice
        .get(2)
        .is_some_and(|no| no.is_explanatory_no());
    let token = if before_no || verb.form.is_plain(JaForm::Adnominal) {
        da_token("な", CForm::ADNOMINAL_GENERAL)
    } else {
        da_token("だ", CForm::TERMINAL_GENERAL)
    };
    Some((2, vec![token]))
}

fn try_atta_past(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { slice, verb, .. } = *call;
    let past_or_tara = is_past_ta(slice.get(2)) || slice.get(2).is_some_and(Token::is_tara_aux);
    (verb.surface.as_ref() == "あっ" && past_or_tara)
        .then(|| (2, vec![da_token("だっ", CForm::CONTINUATIVE_SOKUONBIN)]))
}

fn try_atta_tari(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { slice, verb, .. } = *call;
    let tari = slice.get(2).is_some_and(|t| t.is_lemma(pos::ADVERBIAL_PARTICLE, "たり"));
    (verb.surface.as_ref() == "あっ" && tari)
        .then(|| (2, vec![da_token("だっ", CForm::CONTINUATIVE_SOKUONBIN)]))
}

fn try_arou(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { previous, slice, verb, .. } = *call;
    let to_follows = slice.get(2).is_some_and(|to| to.is_enumeration_to());
    let tomo_follows =
        slice.get(2).is_some_and(|tomo| tomo.is_surface(pos::CONJUNCTIVE_PARTICLE, "とも"));
    let explanatory_host = previous.is_some_and(Token::is_explanatory_no);
    let concessive = tomo_follows || (to_follows && !explanatory_host);
    (verb.surface.as_ref() == "あろう" && verb.form.is(JaForm::Volitional) && !concessive)
        .then(|| (2, vec![da_token("だろう", CForm::VOLITIONAL_GENERAL)]))
}

fn ari_polite(call: &CopulaVerbCall<'_>, masu: &str, desu: Token) -> Rewritten {
    (call.verb.surface.as_ref() == "あり" && is_masu_surface(call.slice.get(2), masu))
        .then(|| (3, vec![desu]))
}

fn try_ari_masu(call: &CopulaVerbCall<'_>) -> Rewritten {
    ari_polite(call, "ます", desu_token("です", CForm::TERMINAL_GENERAL))
}

fn try_ari_mashi(call: &CopulaVerbCall<'_>) -> Rewritten {
    ari_polite(call, "まし", desu_token("でし", CForm::CONTINUATIVE_GENERAL))
}

fn try_ari_mashou(call: &CopulaVerbCall<'_>) -> Rewritten {
    ari_polite(call, "ましょう", desu_token("でしょう", CForm::VOLITIONAL_GENERAL))
}

fn try_ari_nagara(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { slice, verb, .. } = *call;
    let nagara = slice.get(2).is_some_and(|t| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら"));
    (verb.surface.as_ref() == "あり" && nagara).then(|| (2, Vec::new()))
}

fn try_atte_te(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { slice, first, verb, .. } = *call;
    (verb.surface.as_ref() == "あっ"
        && slice.len() == 3
        && slice[2].is_surface(pos::CONJUNCTIVE_PARTICLE, "て"))
    .then(|| (3, vec![first.clone()]))
}

fn try_ari_bare(call: &CopulaVerbCall<'_>) -> Rewritten {
    let CopulaVerbCall { slice, first, verb, .. } = *call;
    let bare = slice.get(2).is_none_or(|t| !t.is(pos::AUX_VERB) && !t.is(pos::VERB));
    (verb.surface.as_ref() == "あり" && bare).then(|| (2, vec![first.clone()]))
}

fn try_gozaru(call: &CopulaVerbCall<'_>) -> Rewritten {
    (call.verb.surface.as_ref() == "ござる")
        .then(|| (2, vec![desu_token("です", CForm::TERMINAL_GENERAL)]))
}

fn try_gozarou(call: &CopulaVerbCall<'_>) -> Rewritten {
    (call.verb.surface.as_ref() == "ござろう" && call.verb.form.is(JaForm::Volitional))
        .then(|| (2, vec![desu_token("でしょう", CForm::VOLITIONAL_GENERAL)]))
}

fn try_gozatta(call: &CopulaVerbCall<'_>) -> Rewritten {
    (call.verb.surface.as_ref() == "ござっ" && is_past_ta(call.slice.get(2)))
        .then(|| (2, vec![desu_token("でし", CForm::CONTINUATIVE_GENERAL)]))
}

fn gozai_polite(call: &CopulaVerbCall<'_>, masu: &str, desu: Token) -> Rewritten {
    (call.verb.surface.as_ref() == "ござい" && is_masu_surface(call.slice.get(2), masu))
        .then(|| (3, vec![desu]))
}

fn try_gozaimasu(call: &CopulaVerbCall<'_>) -> Rewritten {
    gozai_polite(call, "ます", desu_token("です", CForm::TERMINAL_GENERAL))
}

fn try_gozaimashi(call: &CopulaVerbCall<'_>) -> Rewritten {
    gozai_polite(call, "まし", desu_token("でし", CForm::CONTINUATIVE_GENERAL))
}

fn try_gozaimashou(call: &CopulaVerbCall<'_>) -> Rewritten {
    gozai_polite(call, "ましょう", desu_token("でしょう", CForm::VOLITIONAL_GENERAL))
}
