use super::*;
use crate::transfer::grammar::nominal_chain::content::word_stages::is_teki_token;

struct PermissionSite<'a> {
    noun: &'a str,
    case_stem: &'a str,
    content_tokens: &'a [Token],
    ctx: &'a crate::transfer::grammar::NeighborContext<'a>,
    rest: &'a [Token],
    head: &'a Token,
    after_dake: bool,
    resemblance_lead: bool,
    kamau_neg: bool,
    conditional: bool,
    adnominally_modified: bool,
    shaped_host: Option<Stem>,
}

const PERMISSION_OK_ADJECTIVE: &str = "괜찮다";

type PermissionStage = fn(&PermissionSite) -> Option<Stem>;

static PERMISSION_STAGES: [(&str, PermissionStage); 9] = [
    ("kamau_negated", stem_kamau_negated),
    ("like_good", stem_like_good),
    ("only_enough", stem_only_enough),
    ("thing_becomes", stem_thing_becomes),
    ("later", stem_later),
    ("really_good", stem_really_good),
    ("looks_good", stem_looks_good),
    ("adjectival_noun", stem_adjectival_noun),
    ("conditional_noun", stem_conditional_noun),
];

pub fn interpret_permission_de_nominal(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let content_tokens = bunsetsu.content(tokens);
    let mut words = translate_content_words(dictionary, content_tokens);
    let unknown: Vec<String> =
        words.iter().filter(|word| word.unknown).map(|word| word.korean.clone()).collect();
    if let Some(stem) =
        crate::transfer::grammar::nominal_chain::adverbial_noun_stem(&words, content_tokens)
    {
        words[0].set_text(stem);
    }
    let adnominally_modified = bunsetsu
        .content
        .start
        .checked_sub(1)
        .is_some_and(|before| closes_adnominal_modifier(&tokens[before]));
    let raw_noun = join_nominal_words(&words)?;

    let record = bunsetsu.construction.as_ref()?;
    let ConstructionOp::PermissionDe { verb, lead } = record.op else {
        return None;
    };
    let case_stem = instrumental_stem(&raw_noun);
    let noun = colloquial_demonstrative(raw_noun);
    let (noun, case_stem) = if lead == PermissionLead::Kara {
        let noun = format!("{noun}부터");
        (noun.clone(), noun)
    } else {
        (noun, case_stem)
    };
    let rest = bunsetsu.function_after(tokens, &record.tail)?;
    let head = &tokens[record.tail.end - 1];
    let conditional =
        crate::transfer::bunsetsu::closes_conditional_permission(tokens, record.tail.end - 1);

    let kamau_neg = is_negated_kamau_permission(verb, head, rest);
    let site = PermissionSite {
        noun: &noun,
        case_stem: &case_stem,
        content_tokens,
        ctx,
        rest,
        head,
        after_dake: lead == PermissionLead::Dake,
        resemblance_lead: lead == PermissionLead::Resemblance,
        kamau_neg,
        conditional,
        adnominally_modified,
        shaped_host: adjectival_capable_stem(dictionary, content_tokens),
    };
    let stem = permission_stem(&site);

    let content = chain_content(verb, head, rest, kamau_neg);
    let input = ChainInput {
        merged: bunsetsu.merged_from.is_some(),
        ..nominal_host_input(bunsetsu, rest, content, None, ctx, dictionary)
    };
    let (final_stem, inflection) = parse_function_chain(&stem, &input, chain_trace)?;
    Some(PredicateChainMatch::unrecorded(
        final_stem,
        inflection,
        "chain.permission_de_nominal",
        unknown,
    ))
}

fn closes_adnominal_modifier(token: &Token) -> bool {
    let inflected = token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB);
    token.is_surface(pos::CASE_PARTICLE, "の")
        || token.is(pos::ADNOMINAL)
        || (inflected && token.form.is(JaForm::Adnominal))
}

fn colloquial_demonstrative(noun: String) -> String {
    match noun.as_str() {
        "이것" => "이거".to_string(),
        "그것" => "그거".to_string(),
        "저것" => "저거".to_string(),
        _ => noun,
    }
}

fn instrumental_stem(noun: &str) -> String {
    match noun.strip_suffix('것') {
        Some(prefix) => format!("{prefix}걸"),
        None => noun.to_string(),
    }
}

fn chain_content<'a>(
    verb: PermissionVerb,
    head: &'a Token,
    rest: &[Token],
    kamau_neg: bool,
) -> &'a [Token] {
    if kamau_neg || (rest.is_empty() && head.form.fuses_ba()) {
        std::slice::from_ref(head)
    } else if rest.is_empty()
        || verb != PermissionVerb::Yoi
        || rest.first().is_some_and(|t| t.is(pos::FINAL_PARTICLE) && t.lemma.as_ref() == "な")
    {
        &[]
    } else {
        std::slice::from_ref(head)
    }
}

fn permission_stem(site: &PermissionSite) -> Stem {
    for (_, stage) in PERMISSION_STAGES.iter() {
        if let Some(stem) = stage(site) {
            return stem;
        }
    }
    let cond = crate::hangul::josa(site.noun, "이면", "면");
    let layer = Layer::phrase_owned(Join::Text, format!("{cond} 되"), PredKind::Action);
    Stem::layered_text(site.noun, PredKind::Action, layer)
}

fn stem_kamau_negated(site: &PermissionSite) -> Option<Stem> {
    if !site.kamau_neg {
        return None;
    }
    if site.after_dake {
        return Some(Stem::layered_text(
            site.noun,
            PredKind::Action,
            Layer::phrase(Join::Text, "만으로 상관없", PredKind::Existence),
        ));
    }
    let particle = crate::hangul::josa(site.noun, "이라도", "라도");
    let layer = Layer::phrase_owned(Join::Text, format!("{particle} 상관없"), PredKind::Existence);
    Some(Stem::layered_text(site.noun, PredKind::Action, layer))
}

fn stem_only_enough(site: &PermissionSite) -> Option<Stem> {
    site.after_dake.then(|| {
        Stem::layered_text(
            site.noun,
            PredKind::Action,
            Layer::phrase(Join::Text, "만으로 괜찮", PredKind::Descriptive),
        )
    })
}

fn stem_thing_becomes(site: &PermissionSite) -> Option<Stem> {
    (site.noun == "것" && !site.conditional).then(|| Stem::new("걸로 되", PredKind::Action))
}

fn stem_later(site: &PermissionSite) -> Option<Stem> {
    let [only] = site.content_tokens else {
        return None;
    };
    if site.noun != "후" || !semantic_class::has_sym(only.surface.sym(), SemClass::AtoSurface) {
        return None;
    }
    let time = if site.adnominally_modified { "후" } else { "나중" };
    Some(Stem::new(format!("{time}에 해도 되"), PredKind::Action).marked(PredOp::Permission))
}

fn stem_really_good(site: &PermissionSite) -> Option<Stem> {
    if let [only] = site.content_tokens
        && semantic_class::has_sym(only.surface.sym(), SemClass::PcStemReallyGood)
        && !site.after_dake
    {
        let adverb = if semantic_class::has_sym(only.surface.sym(), SemClass::MajiAdverb) {
            "진짜"
        } else {
            "정말"
        };
        let asks = site.ctx.next.is_question_punct()
            || site
                .rest
                .iter()
                .any(|t| t.is(pos::PARTICLE) && semantic_class::has_sym(t.surface.sym(), SemClass::NoKaSurface));
        let adjective = if site.head.surface.as_ref() == "いい" && asks { "괜찮" } else { "좋" };
        return Some(Stem::new(format!("{adverb} {adjective}"), PredKind::Descriptive));
    }
    None
}

fn stem_like_good(site: &PermissionSite) -> Option<Stem> {
    if site.after_dake {
        return None;
    }
    let like = if site.conditional { "같아도 괜찮" } else { "같아서 좋" };
    if site.resemblance_lead {
        return Some(Stem::new(format!("{} {like}", site.noun), PredKind::Descriptive));
    }
    if let [only] = site.content_tokens
        && only.is_mitai_stem()
    {
        return Some(Stem::new(like, PredKind::Descriptive));
    }
    None
}

fn stem_looks_good(site: &PermissionSite) -> Option<Stem> {
    if let [only] = site.content_tokens
        && only.is_appearance_sou()
        && !site.after_dake
    {
        let text = if site.conditional { "보여도 괜찮" } else { "보여서 좋" };
        return Some(Stem::new(text, PredKind::Descriptive));
    }
    None
}

fn adjectival_permission_is_stated(site: &PermissionSite) -> bool {
    let comparative = site.ctx.previous_content_last_token.is_some_and(|t| {
        semantic_class::has_sym(t.surface.sym(), SemClass::PcAdjectivalPermissionIsStated)
    });
    let explanatory = matches!(site.rest, [n, da, ..]
        if semantic_class::has_sym(n.surface.sym(), SemClass::NominalizerNoNSurface)
            && da.is(pos::AUX_VERB)
            && semantic_class::has_sym(da.surface.sym(), SemClass::DaDesuSurface));
    let emotive = site.content_tokens.last().is_some_and(|t| {
        semantic_class::has_sym(t.lemma.sym(), SemClass::PcAdjectivalPermissionIsStated2)
    });
    comparative || explanatory || (emotive && !exclaims_as_good(site))
}

fn adjectival_capable_stem(dictionary: &Dictionary, content_tokens: &[Token]) -> Option<Stem> {
    let (head, prefixes) = content_tokens.split_last()?;
    let bare_host = prefixes.iter().all(|t| t.is(pos::PREFIX));
    if !head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) || !bare_host {
        return None;
    }
    shaped_adjective_stem(dictionary, head)
}

fn adjectival_a_text(site: &PermissionSite) -> Option<String> {
    let last = site.content_tokens.last()?;
    if last.is(pos::ADJECTIVAL_NOUN) && gloss_shape::is_predicate(site.noun) {
        let shaped = Stem::from_dictionary_form(site.noun, PredKind::Descriptive)?;
        return Some(match gloss_shape::copula_body(site.noun) {
            Some(body) => format!("{body}이어"),
            None => shaped.a_form(),
        });
    }
    if is_teki_token(last) {
        let link = if site.noun.ends_with('적') { "이어" } else { "해" };
        return Some(format!("{}{link}", site.noun));
    }
    if site.conditional || exclaims_as_good(site) {
        return site.shaped_host.as_ref().map(Stem::a_form);
    }
    None
}

fn exclaims_as_good(site: &PermissionSite) -> bool {
    let exclaims =
        |t: &Token| t.is(pos::FINAL_PARTICLE) && matches!(t.lemma.as_ref(), "ね" | "な");
    site.head.lemma.as_ref() == "良い" && site.rest.iter().any(exclaims)
}

fn host_already_permits(a_text: &str) -> Option<Stem> {
    let permitted = Stem::from_rule_form(PERMISSION_OK_ADJECTIVE, PredKind::Descriptive)?;
    (permitted.a_form() == a_text).then_some(permitted)
}

fn stem_adjectival_noun(site: &PermissionSite) -> Option<Stem> {
    let a_text = adjectival_a_text(site)?;
    if site.conditional {
        if let Some(permitted) = host_already_permits(&a_text) {
            return Some(permitted);
        }
        return Some(Stem::layered_text(
            &a_text,
            PredKind::Action,
            Layer::phrase(Join::Text, "도 괜찮", PredKind::Descriptive),
        ));
    }
    if adjectival_permission_is_stated(site) {
        let layer = Layer::new(LayerOp::Permission, Join::Text, "도 되", PredKind::Action);
        return Some(Stem::layered_text(&a_text, PredKind::Action, layer));
    }
    Some(Stem::layered_text(
        &a_text,
        PredKind::Action,
        Layer::phrase(Join::Text, "서 좋", PredKind::Descriptive),
    ))
}

fn stem_conditional_noun(site: &PermissionSite) -> Option<Stem> {
    site.conditional.then(|| {
        let demonstrative = site.content_tokens.last().is_some_and(|t| t.is(pos::PRONOUN))
            && site.case_stem.ends_with('걸');
        let (host, particle) = if demonstrative {
            (site.case_stem, crate::hangul::josa_ro(site.case_stem))
        } else {
            (site.noun, crate::hangul::josa(site.noun, "이라도", "라도"))
        };
        let layer =
            Layer::phrase_owned(Join::Text, format!("{particle} 괜찮"), PredKind::Descriptive);
        Stem::layered_text(host, PredKind::Action, layer)
    })
}
