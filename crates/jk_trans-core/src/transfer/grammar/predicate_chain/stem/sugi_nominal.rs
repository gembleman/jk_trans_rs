use crate::token::{is_sugi_shape_noun, joined_surface, pos};
use super::*;

#[derive(Clone, Copy)]
struct SugiBase {
    shape_head: bool,
    negative_stem: bool,
}

impl SugiBase {
    fn of(base: &Token) -> Self {
        Self {
            shape_head: base.is(pos::ADJECTIVAL_NOUN) || is_sugi_shape_noun(base),
            negative_stem: (base.is_nai())
                && base.form.is_plain(JaForm::Stem),
        }
    }
}

fn is_unusable_sugi_entry(entry: &EntryRef<'_>) -> bool {
    entry.shape.has(GlossShape::EMPTY) || entry.shape.has(GlossShape::PUNCT)
}

pub fn sugi_nominal_stem(
    dictionary: &Dictionary,
    base_tokens: &[Token],
    allow_sugi_nominal_extension: bool,
) -> Option<Stem> {
    if let [base] = base_tokens
        && let Some(stem) = legacy_sugi_nominal_stem(dictionary, base)
    {
        return Some(stem);
    }

    let base = base_tokens.last()?;
    if base.is(pos::VERB) {
        if base_tokens.len() == 1 {
            return sugi_action_stem(dictionary, base_tokens, &mut Vec::new());
        }
        return None;
    }
    if base_tokens.len() == 1 && base.is(pos::ADJECTIVE) && base.form.is_plain(JaForm::Stem) {
        return sugi_adjective_stem(dictionary, base);
    }
    let shape = SugiBase::of(base);
    if sugi_base_rejected(base_tokens, base, shape, allow_sugi_nominal_extension) {
        return None;
    }
    let entry = sugi_head_entry(dictionary, base, shape, allow_sugi_nominal_extension)?;
    if is_unusable_sugi_entry(&entry) {
        return None;
    }
    if shape.negative_stem {
        let stem =
            Stem::from_entry(entry, PredKind::Descriptive)?;
        return Some(mark_lexical_negation(stem).with_prefix("너무 "));
    }
    let (selected_entry, prefix_korean) = sugi_whole_or_prefix(dictionary, base_tokens, base, entry)?;
    let base_stem = sugi_nominal_base_stem(
        selected_entry,
        base_tokens,
        base,
        allow_sugi_nominal_extension,
    )?;
    let base_stem = match prefix_korean {
        Some(prefix) if !selected_entry.korean.contains(prefix.as_str()) => {
            base_stem.with_prefix(&format!("{prefix} "))
        }
        _ => base_stem,
    };
    Some(base_stem.with_prefix("너무 "))
}

fn sugi_adjective_stem(dictionary: &Dictionary, base: &Token) -> Option<Stem> {
    let row = content_word_row(dictionary, base)?;
    if is_unusable_sugi_entry(&row.entry) {
        return None;
    }
    let entry = row.realize();
    let stem = if let Some(root) = gloss_shape::copula_root(entry.korean) {
        Stem::regular(format!("{root}이"), PredKind::Copula)
    } else if entry.shape.has(GlossShape::PREDICATE) {
        Stem::from_entry(entry, PredKind::Descriptive)?
    } else {
        return None;
    };
    Some(stem.with_prefix("너무 "))
}

fn sugi_base_rejected(
    base_tokens: &[Token],
    base: &Token,
    shape: SugiBase,
    allow_sugi_nominal_extension: bool,
) -> bool {
    let new_shape_head = base.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE);
    if ((shape.negative_stem || new_shape_head || base_tokens.len() > 1)
        && !allow_sugi_nominal_extension)
        || (!shape.shape_head && !shape.negative_stem)
    {
        return true;
    }
    base_tokens.len() > 1
        && (!shape.shape_head
            || base_tokens.len() > 4
            || !base_tokens[..base_tokens.len() - 1]
                .iter()
                .all(|token| token.is(pos::NOUN_COMMON)))
}

fn shape_noun_adjectival_entry<'d>(dictionary: &'d Dictionary, base: &Token) -> Option<EntryRef<'d>> {
    let head = &base.surface;
    dictionary
        .has_exact_pos_entry(head, "形状詞")
        .then(|| dictionary.lookup(head, "形状詞"))
        .flatten()
        .and_then(|entry| accept_content_entry(entry, head))
        .filter(|entry| entry.shape.has(GlossShape::PREDICATE))
        .or_else(|| {
            let lemma = base.lemma_base();
            dictionary
                .has_exact_pos_entry(lemma, "形状詞")
                .then(|| dictionary.lookup(lemma, "形状詞"))
                .flatten()
                .and_then(|entry| accept_content_entry(entry, lemma))
                .filter(|entry| entry.shape.has(GlossShape::PREDICATE))
        })
}

fn sugi_head_entry<'d>(
    dictionary: &'d Dictionary,
    base: &Token,
    shape: SugiBase,
    allow_sugi_nominal_extension: bool,
) -> Option<EntryRef<'d>> {
    if shape.negative_stem {
        dictionary
            .lookup(base.lemma_base(), "形容詞")
            .and_then(|entry| accept_content_entry(entry, base.lemma_base()))
    } else if allow_sugi_nominal_extension && shape.shape_head {
        let entry = shape_noun_adjectival_entry(dictionary, base)?;
        if gloss_shape::copula_root(entry.korean).is_some() {
            return None;
        }
        Some(entry)
    } else if allow_sugi_nominal_extension {
        dictionary
            .lookup(&base.surface, "形状詞")
            .and_then(|entry| accept_content_entry(entry, &base.surface))
            .or_else(|| realize_content_word(dictionary, base))
    } else {
        realize_content_word(dictionary, base)
    }
}

fn sugi_whole_or_prefix<'d>(
    dictionary: &'d Dictionary,
    base_tokens: &[Token],
    base: &Token,
    entry: EntryRef<'d>,
) -> Option<(EntryRef<'d>, Option<String>)> {
    if base_tokens.len() <= 1 {
        return Some((entry, None));
    }
    let surface = joined_surface(base_tokens);
    if let Some(whole) = dictionary
        .lookup(&surface, &base.pos)
        .or_else(|| dictionary.phrase(&surface))
        .and_then(|whole| accept_content_entry(whole, &surface))
        .filter(|whole| whole.shape.has(GlossShape::PREDICATE))
    {
        return Some((whole, None));
    }
    let prefix = nominal_prefix_korean(dictionary, &base_tokens[..base_tokens.len() - 1])?;
    Some((entry, Some(prefix)))
}

fn sugi_nominal_base_stem(
    entry: EntryRef<'_>,
    base_tokens: &[Token],
    base: &Token,
    allow_sugi_nominal_extension: bool,
) -> Option<Stem> {
    if let Some(root) = gloss_shape::copula_root(entry.korean) {
        Some(Stem::regular(format!("{root}이"), PredKind::Copula))
    } else if entry.shape.has(GlossShape::PREDICATE) {
        Stem::from_entry(entry, PredKind::Descriptive)
    } else if !allow_sugi_nominal_extension
        && base_tokens.len() == 1
        && base.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
    {
        nominal_adjective_stem(entry.korean)
    } else {
        None
    }
}
