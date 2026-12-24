use super::{
    NO_TEXT, constructor, expect_args, parse_named, parse_quoted, parse_quoted_allowing_empty,
};
use crate::syntax::SyntaxError;
use crate::table_parse::{Piece, error_at};
use jk_trans_rules_ir::generate_schema::SchemaEnum;
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::table_ir::{
    CompoundParticleIR, CompoundSuffixIR, CparticleFlag, CparticleForm, CparticleKind, CparticleLead, CparticleShape,
};

const COMPOUND: &str = "Compound";
const PASSIVE: &str = "passive";
const FOCUS: &str = "focus";
const SHAPE_SEPARATOR: char = '|';
const SUFFIX_SEPARATOR: char = '=';
const FIXED_ARGS: usize = 3;
const COMPOUND_SHAPE: &str =
    "a CompoundParticle result is `Compound(kind or -, form mark or -, row mark or -, form|form = batchim(\"text\"[, passive(\"text\")][, focus]), …)`";

fn parse_kind(arg: Piece) -> Result<Option<CparticleKind>, SyntaxError> {
    if arg.text == NO_TEXT {
        return Ok(None);
    }
    parse_named(arg, CparticleKind::ALL, SchemaEnum::name, "複合辞 variant").map(Some)
}

fn parse_marks<'s, T: SchemaEnum>(store: Store<'s>, arg: Piece, label: &str) -> Result<&'s [T], SyntaxError> {
    if arg.text == NO_TEXT {
        return Ok(&[]);
    }
    let mut marks: Vec<T> = Vec::new();
    let mut rest = arg;
    while !rest.text.is_empty() {
        let (word, after) = rest.split_word();
        let mark = parse_named(word, T::ALL, SchemaEnum::name, label)?;
        if marks.contains(&mark) {
            return Err(error_at(word, format!("{label} {} appears twice", SchemaEnum::name(mark))));
        }
        marks.push(mark);
        rest = after;
    }
    Ok(store.slice_from_iter(marks))
}

fn parse_suffix_text<'s>(
    store: Store<'s>,
    lead: CparticleLead,
    arg: Piece,
) -> Result<&'s str, SyntaxError> {
    match lead {
        CparticleLead::JosaRo => parse_quoted_allowing_empty(store, arg),
        CparticleLead::Bare | CparticleLead::JosaEul => parse_quoted(store, arg),
    }
}

fn parse_suffix<'s>(
    store: Store<'s>,
    arg: Piece,
    seen: &mut Vec<CparticleShape>,
) -> Result<CompoundSuffixIR<'s>, SyntaxError> {
    let Some(at) = arg.text.find(SUFFIX_SEPARATOR).filter(|at| !arg.text[..*at].contains('"')) else {
        return Err(error_at(arg, COMPOUND_SHAPE));
    };
    let mut shapes: Vec<CparticleShape> = Vec::new();
    for name in arg.slice(0, at).trim().split_top(SHAPE_SEPARATOR)? {
        let shape = parse_named(name, CparticleShape::ALL, SchemaEnum::name, "複合辞 form (Shape)")?;
        if seen.contains(&shape) {
            return Err(error_at(name, format!("form {} appears twice in one row", SchemaEnum::name(shape))));
        }
        seen.push(shape);
        shapes.push(shape);
    }
    let built = constructor(arg.slice(at + SUFFIX_SEPARATOR.len_utf8(), arg.text.len()).trim())?;
    let lead = parse_named(built.name, CparticleLead::ALL, SchemaEnum::name, "batchim slot")?;
    let Some((first, options)) = built.args.split_first() else {
        return Err(error_at(built.name, COMPOUND_SHAPE));
    };
    let text = parse_suffix_text(store, lead, *first)?;
    let (mut passive_text, mut focus) = (None, false);
    for option in options {
        if option.text == FOCUS && !focus {
            focus = true;
            continue;
        }
        let inner = constructor(*option)?;
        if inner.name.text != PASSIVE || passive_text.is_some() {
            return Err(error_at(*option, "the optional arguments after a form are one each of passive(\"text\")·focus"));
        }
        expect_args(&inner, 1)?;
        passive_text = Some(parse_quoted(store, inner.args[0])?);
    }
    if focus && shapes != [CparticleShape::TeFocus] {
        return Err(error_at(arg, "the focus mark is used only on an entry that has just the one TeFocus form"));
    }
    if !focus && shapes.contains(&CparticleShape::TeFocus) {
        return Err(error_at(arg, "a TeFocus entry needs the focus mark (without it the Korean focus particle is lost)"));
    }
    Ok(CompoundSuffixIR { shapes: store.slice_from_iter(shapes), lead, text, passive_text, focus })
}

pub(super) fn parse_compound_particle<'s>(
    store: Store<'s>,
    piece: Piece,
) -> Result<CompoundParticleIR<'s>, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text != COMPOUND {
        return Err(error_at(built.name, "unknown CompoundParticle (allowed: Compound)"));
    }
    if built.args.len() <= FIXED_ARGS {
        return Err(error_at(built.name, "the Compound result has no Korean for any form"));
    }
    let kind = parse_kind(built.args[0])?;
    let forms = parse_marks::<CparticleForm>(store, built.args[1], "複合辞 form mark")?;
    let flags = parse_marks::<CparticleFlag>(store, built.args[2], "複合辞 row mark")?;
    let mut seen = Vec::new();
    let mut suffixes = Vec::new();
    for arg in &built.args[FIXED_ARGS..] {
        suffixes.push(parse_suffix(store, *arg, &mut seen)?);
    }
    Ok(CompoundParticleIR { kind, forms, flags, suffixes: store.slice_from_iter(suffixes) })
}
