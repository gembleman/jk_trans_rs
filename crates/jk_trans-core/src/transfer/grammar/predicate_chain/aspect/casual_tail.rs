use super::*;

struct CasualTail<'a> {
    content: &'a [Token],
    function: &'a [Token],
    previous: Option<&'a Token>,
    next_content: Option<&'a Token>,
}

struct TeTail<'a> {
    tail: &'a CasualTail<'a>,
    te_at: usize,
    rest: &'a [Token],
}

type CasualStage = fn(&CasualTail) -> Option<Vec<Token>>;
type TeTailStage = fn(&TeTail) -> Option<Vec<Token>>;

const CASUAL_STAGES: &[CasualStage] = &[
    fused_topic_remainder,
    naide_na_to_ne,
    gari_ba_fusion,
    contracted_te_conditional,
    nasaru_command_quote,
    mite_yo_quote,
    fused_conditional,
    nanda_negation,
    de_ii_to_te,
    nai_to_da_to_nakya,
    kudasai_request,
    yo_to_ka_drop,
    te_followed_tail,
];

const TE_TAIL_STAGES: &[TeTailStage] = &[
    te_mi_na,
    te_idiom_na_to_ne,
    te_na_to_iru,
    te_mo_tone,
];

fn tone(tail: &[Token], surfaces: &[&str]) -> bool {
    tail.iter()
        .all(|t| t.is(pos::FINAL_PARTICLE) && surfaces.contains(&t.surface.as_ref()))
}

fn ne_token() -> Token {
    synthetic_token("ね", "ね", pos!("助詞-終助詞"))
}

pub(super) fn te_token(surface: &str) -> Token {
    synthetic_token(surface, "て", pos!("助詞-接続助詞"))
}

fn ba_token() -> Token {
    synthetic_token("ば", "ば", pos!("助詞-接続助詞"))
}

pub fn normalize_casual_tail(
    content: &[Token],
    function: &[Token],
    previous: Option<&Token>,
    next_content: Option<&Token>,
) -> Option<Vec<Token>> {
    let tail = CasualTail { content, function, previous, next_content };
    CASUAL_STAGES.iter().find_map(|stage| stage(&tail))
}

fn fused_topic_remainder(tail: &CasualTail) -> Option<Vec<Token>> {
    let at = tail.function.iter().position(is_fused_topic_remainder)?;
    let mut restored = tail.function.to_vec();
    restored[at].surface = "は".into();
    Some(restored)
}

fn naide_na_to_ne(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    if let [head @ .., nai, de, na] = function
        && (nai.is_lemma(pos::AUX_VERB, "ない") || nai.is_lemma(pos::AUX_VERB, "ず"))
        && (de.is_surface(pos::CONJUNCTIVE_PARTICLE, "で") || de.is_surface(pos::FINAL_PARTICLE, "で"))
        && na.is_surface(pos::FINAL_PARTICLE, "な")
        && head.iter().all(|t| !t.is(pos::PARTICLE))
    {
        let mut out = function[..function.len() - 2].to_vec();
        out.push(te_token("で"));
        out.push(ne_token());
        return Some(out);
    }
    None
}

fn gari_ba_fusion(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    let at = function.iter().position(|t| {
        t.is_lemma(pos::SUFFIX_VERBAL, "がる") && t.surface.as_ref() == "がりゃ" && t.form.fuses_ba()
    })?;
    let mut out = function[..at].to_vec();
    out.push(Token {
        surface: "がれ".into(),
        lemma: "がる".into(),
        pos: pos!("接尾辞-動詞的"),
        conjugation_type: ctype!("五段-ラ行"),
        form: CForm::CONDITIONAL_GENERAL,
        ..Token::default()
    });
    out.push(ba_token());
    out.extend_from_slice(&function[at + 1..]);
    Some(out)
}

fn contracted_te_conditional(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    let (at, te_surface, (aux_surface, aux_lemma, aux_type)) =
        function.iter().enumerate().find_map(|(at, fused)| {
            if !fused.is(pos::AUX_VERB)
                || !is_conditional_fusion(fused, function.get(at + 1).or(tail.next_content))
            {
                return None;
            }
            match (fused.lemma.as_ref(), fused.surface.as_ref()) {
                ("てる", "てりゃ") => Some((at, "て", ("いれ", "居る", "上一段-ア行"))),
                ("てる", "でりゃ") => Some((at, "で", ("いれ", "居る", "上一段-ア行"))),
                ("とく", "ときゃ") => Some((at, "て", ("おけ", "置く", "五段-カ行"))),
                ("とく", "どきゃ") => Some((at, "で", ("おけ", "置く", "五段-カ行"))),
                _ => None,
            }
        })?;
    let mut out = function[..at].to_vec();
    out.extend([
        te_token(te_surface),
        Token {
            surface: aux_surface.into(),
            lemma: aux_lemma.into(),
            pos: pos!("動詞-非自立可能"),
            conjugation_type: CType::of(aux_type),
            form: CForm::CONDITIONAL_GENERAL,
            ..Token::default()
        },
        ba_token(),
    ]);
    out.extend_from_slice(&function[at + 1..]);
    Some(out)
}

fn nasaru_command_quote(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    if let Some(at) = function.iter().position(|t| t.is_lemma(pos::VERB_NON_INDEPENDENT, "為さる") && t.form.is(JaForm::Imperative))
        && at >= 2
        && function[at - 2].is_te_de()
        && function[at - 1].is(pos::VERB_NON_INDEPENDENT)
        && function[at - 1].form.is_stem_continuative()
        && function
            .get(at + 1)
            .is_some_and(|q| q.is_quote_particle())
        && let Some((surface, conjugation_type)) = match function[at - 1].lemma.as_ref() {
            "置く" => Some(("おけ", "五段-カ行")),
            "見る" => Some(("みろ", "上一段-マ行")),
            "来る" => Some(("こい", "カ行変格")),
            "行く" => Some(("いけ", "五段-カ行")),
            "上げる" => Some(("あげろ", "下一段-ガ行")),
            _ => None,
        }
    {
        let mut command = function[at - 1].clone();
        command.surface = surface.into();
        command.conjugation_type = CType::of(conjugation_type);
        command.form = CForm::IMPERATIVE_GENERAL;
        let mut out = function[..at - 1].to_vec();
        out.push(command);
        out.extend_from_slice(&function[at + 1..]);
        return Some(out);
    }
    None
}

fn mite_yo_quote(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    if let Some(at) = function.iter().position(|t| t.is_surface(pos::FINAL_PARTICLE, "よ"))
        && at >= 2
        && function[at - 2].is_te_de()
        && function[at - 1].is(pos::VERB_NON_INDEPENDENT)
        && function[at - 1].form.is(JaForm::Imperative)
        && function[at - 1].lemma.as_ref() == "見る"
        && !function[at - 1].surface.ends_with(['ろ', 'よ', 'い'])
        && function.get(at + 1).is_some_and(|q| q.is_surface(pos::CASE_PARTICLE, "と"))
    {
        let mut out = function[..at].to_vec();
        out.extend_from_slice(&function[at + 1..]);
        return Some(out);
    }
    None
}

fn fused_conditional(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    let (at, host, unfused) = function.iter().enumerate().find_map(|(at, fused)| {
        if !fused.form.fuses_ba() {
            return None;
        }
        let host = fusion_host(fused, at.checked_sub(1).and_then(|before| function.get(before)))?;
        Some((at, host, unfused_conditional(fused, host)?))
    })?;
    let mut out = function[..at].to_vec();
    if host == FusionHost::ContractedTe {
        out.push(te_token("て"));
    }
    out.extend([unfused, ba_token()]);
    out.extend_from_slice(&function[at + 1..]);
    Some(out)
}

fn nanda_negation_site<'a>(tail: &CasualTail<'a>) -> Option<(usize, bool, bool, &'a [Token])> {
    let (content, function) = (tail.content, tail.function);
    (0..function.len()).find_map(|at| {
        let before =
            at.checked_sub(1).map_or_else(|| content.last(), |before| function.get(before))?;
        let verb = before.is(pos::VERB) && before.form.is(JaForm::Irrealis);
        let mase = before.is_masu_mase();
        if !verb && !mase {
            return None;
        }
        match &function[at..] {
            [nanda, rest @ ..] if nanda.is(pos::AUX_VERB) && nanda.surface.as_ref() == "なんだ" => {
                Some((at, mase, false, rest))
            }
            [nanda, rest @ ..] if nanda.is(pos::AUX_VERB) && nanda.surface.as_ref() == "なんだら" => {
                Some((at, mase, true, rest))
            }
            [na, n, da, rest @ ..]
                if na.is_da_aux()
                    && na.surface.as_ref() == "な"
                    && na.form.is(JaForm::Adnominal)
                    && n.is(pos::NOMINALIZING_PARTICLE)
                    && n.surface.as_ref() == "ん"
                    && da.is_da_aux()
                    && da.form.is(JaForm::Terminal) =>
            {
                Some((at, mase, false, rest))
            }
            _ => None,
        }
    })
}

fn nanda_negation(tail: &CasualTail) -> Option<Vec<Token>> {
    let (at, mase, conditional, rest) = nanda_negation_site(tail)?;
    let aux = |surface: &str, lemma: &str, kind: &str, form: CForm| Token {
        surface: surface.into(),
        lemma: lemma.into(),
        pos: pos!("助動詞"),
        conjugation_type: CType::of(kind),
        form,
        ..Token::default()
    };
    let mut out = tail.function[..at].to_vec();
    if mase {
        out.push(aux("ん", "ず", "助動詞-ヌ", CForm::TERMINAL_HATSUONBIN));
        out.push(aux("でし", "です", "助動詞-デス", CForm::CONTINUATIVE_GENERAL));
    } else {
        out.push(aux("なかっ", "ない", "助動詞-ナイ", CForm::CONTINUATIVE_SOKUONBIN));
    }
    if conditional {
        out.push(aux("たら", "たら", "助動詞-タ", CForm::CONDITIONAL_GENERAL));
    } else {
        out.push(aux("た", "た", "助動詞-タ", CForm::TERMINAL_GENERAL));
    }
    out.extend_from_slice(rest);
    Some(out)
}

fn de_ii_to_te(tail: &CasualTail) -> Option<Vec<Token>> {
    if let [de, ii, rest @ ..] = tail.function
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && ii.has_permission_lemma()
        && ii.form.function.ends_clause()
        && tail
            .content
            .last()
            .is_some_and(|verb| verb.is(pos::VERB) && verb.form.is(JaForm::Continuative))
    {
        let mut out = vec![te_token("で"), ii.clone()];
        out.extend_from_slice(rest);
        return Some(out);
    }
    None
}

fn nai_to_da_to_nakya(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    if let Some(i) = function.iter().position(|t| t.is_lemma(pos::AUX_VERB, "ない"))
        && let [nai, to, da, rest @ ..] = &function[i..]
        && nai.form.is_plain(JaForm::Terminal)
        && to.is(pos::PARTICLE)
        && to.surface.as_ref() == "と"
        && da.is_da_aux()
        && da.form.is_plain(JaForm::Terminal)
        && function[..i].iter().all(|t| !t.is(pos::PARTICLE) || t.is_te_de())
        && rest.iter().all(|t| {
            (t.is(pos::FINAL_PARTICLE)
                && ["ね", "よ", "な", "もん"].contains(&t.surface.as_ref()))
                || (t.is(pos::PARTICLE) && t.surface.as_ref() == "し")
        })
    {
        let nakya = Token {
            surface: "なきゃ".into(),
            lemma: "ない".into(),
            pos: pos!("助動詞"),
            conjugation_type: ctype!("助動詞-ナイ"),
            form: CForm::CONDITIONAL_FUSION,
            ..Token::default()
        };
        let mut out = function[..i].to_vec();
        out.push(nakya);
        out.extend_from_slice(&function[i + 2..]);
        return Some(out);
    }
    None
}

fn kudasai_request(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    if let Some(idx) = function.iter().position(|t| t.lemma.as_ref() == "下さる")
        && idx > 0
        && function[idx - 1].is_te_de()
        && let Some(next) = function.get(idx + 1)
        && (is_kudasai_mase(next)
            || (next.is_desu_aux() && next.form.is_plain(JaForm::Terminal)))
        && only_request_trailing(&function[idx + 2..])
    {
        let mut out = function[..idx].to_vec();
        let mut kudasai = function[idx].clone();
        kudasai.form = CForm::IMPERATIVE_GENERAL;
        out.push(kudasai);
        out.extend_from_slice(&function[idx + 2..]);
        return Some(out);
    }
    None
}

fn yo_to_ka_drop(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    if let [.., yo, to, ka] = function
        && yo.is_surface(pos::FINAL_PARTICLE, "よ")
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
        && function
            .len()
            .checked_sub(4)
            .and_then(|i| function.get(i))
            .or(tail.content.last())
            .is_some_and(|prev| {
                (prev.is(pos::VERB) || prev.is(pos::AUX_VERB) || prev.is(pos::ADJECTIVE)) && prev.form.is(JaForm::Terminal)
            })
    {
        let mut out = function[..function.len() - 3].to_vec();
        out.extend_from_slice(&function[function.len() - 2..]);
        return Some(out);
    }
    None
}

fn te_followed_tail(tail: &CasualTail) -> Option<Vec<Token>> {
    let function = tail.function;
    let te_at = match function {
        [te, ..] if te.is_te_de() => 0,
        [su, te, ..] if su.is_lemma(pos::VERB, "為る") && te.is_te_de() => 1,
        [voice, te, ..]
            if voice.is(pos::AUX_VERB)
                && voice.has_voice_lemma()
                && te.is_te_de() =>
        {
            1
        }
        _ => return None,
    };
    let te_tail = TeTail { tail, te_at, rest: &function[te_at + 1..] };
    TE_TAIL_STAGES.iter().find_map(|stage| stage(&te_tail))
}

fn te_mi_na(te_tail: &TeTail) -> Option<Vec<Token>> {
    if let [mi, na, rest @ ..] = te_tail.rest
        && mi.is_lemma(pos::VERB, "見る")
        && mi.surface.as_ref() == "み"
        && mi.form.is(JaForm::Continuative)
        && na.is_surface(pos::FINAL_PARTICLE, "な")
        && tone(rest, &["ね", "よ"])
    {
        let mut out = te_tail.tail.function[..te_tail.te_at + 2].to_vec();
        out.push(te_token("て"));
        out.extend_from_slice(rest);
        return Some(out);
    }
    None
}

fn te_idiom_na_to_ne(te_tail: &TeTail) -> Option<Vec<Token>> {
    let previous = te_tail.tail.previous;
    if te_tail.te_at == 0
        && let [na] = te_tail.rest
        && na.is_surface(pos::FINAL_PARTICLE, "な")
        && let Some(verb) = te_tail.tail.content.last()
        && verb.is(pos::VERB)
        && (verb.lemma.as_ref() == "頑張る"
            || (verb.lemma.as_ref() == "付ける"
                && previous.is_some_and(|p| p.surface.as_ref() == "を" || p.surface.as_ref() == "気"))
            || (verb.lemma.as_ref() == "為る"
                && previous.is_some_and(|p| {
                    semantic_class::has_sym(p.surface.sym(), SemClass::CasualTailAdverbSurface)
                })))
    {
        let mut out = te_tail.tail.function[..te_tail.te_at + 1].to_vec();
        out.push(ne_token());
        return Some(out);
    }
    None
}

fn te_na_to_iru(te_tail: &TeTail) -> Option<Vec<Token>> {
    if te_tail.te_at == 0
        && let [na, rest @ ..] = te_tail.rest
        && na.is_surface(pos::FINAL_PARTICLE, "な")
        && te_tail.tail.content.last().is_some_and(|verb| {
            verb.is(pos::VERB)
                && (semantic_class::has_sym(verb.lemma.sym(), SemClass::PcTeNaToIru) || rest.first().is_some_and(|yo| yo.is_surface(pos::FINAL_PARTICLE, "よ")))
        })
        && tone(rest, &["ね", "よ"])
    {
        let iru = Token {
            surface: "い".into(),
            lemma: "居る".into(),
            pos: pos!("動詞-非自立可能"),
            conjugation_type: ctype!("上一段-ア行"),
            form: CForm::CONTINUATIVE_GENERAL,
            ..Token::default()
        };
        let mut out = te_tail.tail.function[..te_tail.te_at + 1].to_vec();
        out.push(iru);
        out.push(te_token("て"));
        out.extend_from_slice(rest);
        return Some(out);
    }
    None
}

fn te_mo_tone(te_tail: &TeTail) -> Option<Vec<Token>> {
    if let [mo, rest @ ..] = te_tail.rest
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
        && !rest.is_empty()
        && tone(rest, &["ね", "よ", "な", "のう"])
    {
        return Some(te_tail.tail.function[..te_tail.te_at + 2].to_vec());
    }
    None
}
