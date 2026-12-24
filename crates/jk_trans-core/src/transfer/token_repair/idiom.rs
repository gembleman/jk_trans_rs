use crate::token::{CType, joined_surface, pos};
use crate::ja_form::{CForm, JaForm};
use super::*;
use crate::semantic_class::{self, SemClass};
use crate::transfer::context::punct::TERMINAL_MARK_CHARS;

fn ippai_kind(prefix: &Token) -> Option<IppaiKind> {
    match (prefix.surface.as_ref(), prefix.lemma.as_ref()) {
        _ if semantic_class::has_sym(prefix.surface.sym(), SemClass::RepairIppaiBellyPrefix) => {
            Some(IppaiKind::Belly)
        }
        ("精", _) => Some(IppaiKind::Sei),
        ("目", _) | ("め", "目") => Some(IppaiKind::Me),
        ("手", _) => Some(IppaiKind::Te),
        ("力", _) => Some(IppaiKind::Chikara),
        ("元気", _) => Some(IppaiKind::Genki),
        _ if semantic_class::has_sym(prefix.surface.sym(), SemClass::RepairIppaiPeriodPrefix) => {
            Some(IppaiKind::Period)
        }
        _ => None,
    }
}

struct IppaiSite {
    ga: bool,
    start: usize,
    after: usize,
}

fn ippai_site(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    index: usize,
    kind: IppaiKind,
) -> Option<IppaiSite> {
    let ga = kind == IppaiKind::Belly
        && tokens.get(index + 1).is_some_and(|ga| ga.is_surface(pos::CASE_PARTICLE, "が"));
    let start = index + 1 + usize::from(ga);
    if tokens.gap_before(document, index + 1) || (ga && tokens.gap_before(document, start)) {
        return None;
    }
    let first = tokens.get(start)?;
    let single = first.lemma.as_ref() == "一杯"
        && (first.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) || first.is(pos::ADVERB))
        && semantic_class::has_sym(first.surface.sym(), SemClass::RepairIppaiSurface);
    let split = first.surface.as_ref() == "一"
        && tokens.get(start + 1).is_some_and(|cup| cup.surface.as_ref() == "杯")
        && !tokens.gap_before(document, start + 1);
    if !(single || split) || (ga && !single) {
        return None;
    }
    let after = start + if single { 1 } else { 2 };
    if kind == IppaiKind::Period && !single {
        return None;
    }
    Some(IppaiSite { ga, start, after })
}

fn retag_period_ippai(tokens: &mut SlottedTokens, site: &IppaiSite) {
    let (start, after) = (site.start, site.after);
    let next = tokens.get(after);
    let de_copula = next.is_some_and(|de| {
        de.is_de_copula() && de.form.is_plain(JaForm::Continuative)
    });
    let particle = de_copula || next.is_some_and(|next| next.is(pos::PARTICLE) || next.is(pos::AUX_VERB));
    let mut end = tokens[start].clone();
    end.pos = pos!("名詞-普通名詞-一般");
    end.lemma = if particle { "期間末" } else { "期間末止" }.into();
    tokens[start] = end;
    if de_copula {
        let de = &mut tokens[after];
        de.pos = pos!("助詞-格助詞");
        de.lemma = "で".into();
        de.conjugation_type = CType::EMPTY;
        de.form = CForm::EMPTY;
    }
}

struct IppaiContext {
    no: bool,
    de_particle: bool,
    ni: bool,
    predicate: bool,
}

fn ippai_context(tokens: &SlottedTokens, kind: IppaiKind, after: usize) -> IppaiContext {
    let next = tokens.get(after);
    let no = next.is_some_and(|no| no.is_surface(pos::CASE_PARTICLE, "の"));
    let de_particle = next.is_some_and(|de| de.is_surface(pos::CASE_PARTICLE, "で"));
    let adverb_first = matches!(kind, IppaiKind::Sei | IppaiKind::Me);
    let ni = next.is_some_and(|ni| {
        ni.is_surface(pos::CASE_PARTICLE, "に") || (ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI)
    });
    let predicate = if adverb_first && ni {
        tokens.get(after + 1).is_some_and(|naru| naru.lemma.as_ref() == "成る")
    } else {
        ippai_predicate(tokens, after, adverb_first)
            || (de_particle && !matches!(kind, IppaiKind::Chikara))
            || (no && matches!(kind, IppaiKind::Te | IppaiKind::Genki | IppaiKind::Belly))
    };
    IppaiContext { no, de_particle, ni, predicate }
}

fn ippai_reading(
    tokens: &SlottedTokens,
    index: usize,
    site: &IppaiSite,
    kind: IppaiKind,
    context: &IppaiContext,
) -> Option<(&'static str, &'static str, bool)> {
    let (ga, after) = (site.ga, site.after);
    let (no, predicate) = (context.no, context.predicate);
    let next = tokens.get(after);
    let reading = match kind {
        IppaiKind::Belly if ga => ("お腹がいっぱい", "形状詞-一般", false),
        IppaiKind::Belly if predicate => ("お腹いっぱい", "形状詞-一般", false),
        IppaiKind::Belly => ("お腹いっぱい", "副詞", false),
        IppaiKind::Sei if no => ("精一杯の", "連体詞", true),
        IppaiKind::Sei if next.is_some_and(|tte| tte.is_tsuu_aux()) => {
            ("精一杯限界", "名詞-普通名詞-一般", false)
        }
        IppaiKind::Sei if next.is_some_and(|wo| wo.is_surface(pos::CASE_PARTICLE, "を")) => {
            ("精一杯最善", "名詞-普通名詞-一般", false)
        }
        IppaiKind::Sei if predicate && index >= 2 && is_demonstrative_topic(&tokens[index - 2..index]) => {
            ("精一杯限界", "形状詞-一般", false)
        }
        IppaiKind::Sei if predicate => ("精一杯", "形状詞-一般", false),
        IppaiKind::Sei => ("精一杯", "副詞", false),
        IppaiKind::Me if predicate => ("目一杯", "形状詞-一般", false),
        IppaiKind::Me => ("目一杯", "副詞", false),
        IppaiKind::Te if predicate => ("手一杯", "形状詞-一般", false),
        IppaiKind::Te => return None,
        IppaiKind::Chikara => ("力一杯", "副詞", false),
        IppaiKind::Genki if predicate || ippai_adnominal_or_ni(tokens, after) => {
            ("元気いっぱい", "形状詞-一般", false)
        }
        IppaiKind::Genki => ("元気いっぱい", "副詞", false),
        IppaiKind::Period => return None,
    };
    Some(reading)
}

fn merge_ippai_reading(
    tokens: &mut SlottedTokens,
    index: usize,
    after: usize,
    context: &IppaiContext,
    (lemma, tag, take_no): (&str, &str, bool),
) {
    let last = if take_no { after } else { after - 1 };
    let mut merged = tokens[after - 1].clone();
    merged.surface = joined_surface(&tokens[index..=last]).into();
    merged.lemma = lemma.into();
    merged.pos = crate::token::Pos::of(tag);
    merged.conjugation_type = CType::EMPTY;
    merged.form = CForm::EMPTY;
    let retag_no = context.no && !take_no && tag == "形状詞-一般";
    let retag_de = context.de_particle && tag == "形状詞-一般";
    for blank in index..last {
        tokens.vacate_moved_into(blank, last);
    }
    tokens[last] = merged;
    if context.ni && tag == "副詞" {
        tokens.vacate_moved_into(after, last);
    }
    if retag_no {
        let na = &mut tokens[after];
        na.surface = "な".into();
        na.pos = pos!("助動詞");
        na.lemma = "だ".into();
        na.conjugation_type = ctype!("助動詞-ダ");
        na.form = CForm::ADNOMINAL_GENERAL;
    }
    if retag_de {
        let de = &mut tokens[after];
        de.pos = pos!("助動詞");
        de.lemma = "だ".into();
        de.conjugation_type = ctype!("助動詞-ダ");
        de.form = CForm::CONTINUATIVE_GENERAL;
    }
}

pub fn merge_belly_ippai(tokens: &mut SlottedTokens, document: &NormalizedDocument) {
    for index in 0..tokens.len().saturating_sub(1) {
        let prefix = &tokens[index];
        if !(prefix.is(pos::NOUN) && !prefix.is_vacant()) {
            continue;
        }
        let Some(kind) = ippai_kind(prefix) else {
            continue;
        };
        let Some(site) = ippai_site(tokens, document, index, kind) else {
            continue;
        };
        if kind == IppaiKind::Period {
            retag_period_ippai(tokens, &site);
            continue;
        }
        let context = ippai_context(tokens, kind, site.after);
        if site.ga && !context.predicate {
            continue;
        }
        let Some(reading) = ippai_reading(tokens, index, &site, kind, &context) else {
            continue;
        };
        merge_ippai_reading(tokens, index, site.after, &context, reading);
    }
}

fn is_demonstrative_topic(pair: &[Token]) -> bool {
    matches!(pair, [dem, particle]
        if semantic_class::has_sym(dem.surface.sym(), SemClass::RepairDemonstrativeSurface)
            && (particle.is_surface(pos::CASE_PARTICLE, "が") || particle.is_lemma(pos::BINDING_PARTICLE, "は")))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IppaiKind {
    Belly,
    Sei,
    Me,
    Te,
    Chikara,
    Genki,
    Period,
}

fn ippai_predicate(tokens: &[Token], mut at: usize, adverb_first: bool) -> bool {
    let mut after_comma = false;
    while let Some(token) = tokens.get(at) {
        if token.is_slot() {
            at += 1;
        } else if token.is(pos::SUPPLEMENTARY_SYMBOL) {
            let ends = |c: char| TERMINAL_MARK_CHARS.contains(c) || (c == '…' && !adverb_first);
            if token.surface.chars().any(ends) {
                return true;
            }
            after_comma = true;
            at += 1;
        } else {
            break;
        }
    }
    match tokens.get(at) {
        None => true,
        Some(next) if after_comma && adverb_first => {
            next.is(pos::AUX_VERB) || next.is(pos::FINAL_PARTICLE) || next.is(pos::CONJUNCTIVE_PARTICLE)
        }
        Some(next) if after_comma => !(next.is(pos::VERB) || next.is(pos::ADJECTIVE) || next.is(pos::ADVERB)),
        Some(next) => {
            next.is(pos::AUX_VERB)
                || next.is(pos::ADJECTIVAL_NOUN_AUX_STEM)
                || next.is(pos::FINAL_PARTICLE)
                || next.is(pos::CONJUNCTIVE_PARTICLE)
                || next.is(pos::NOMINALIZING_PARTICLE)
        }
    }
}

fn ippai_adnominal_or_ni(tokens: &[Token], after: usize) -> bool {
    tokens.get(after).is_some_and(|next| {
        next.is_surface(pos::CASE_PARTICLE, "の") || next.is_surface(pos::CASE_PARTICLE, "に")
    })
}
