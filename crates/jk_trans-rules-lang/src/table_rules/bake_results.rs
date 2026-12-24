use super::{constructor, expect_args, parse_integer, parse_optional_text, parse_quoted};
use crate::repeated_values::repeated_message;
use crate::syntax::SyntaxError;
use crate::table_parse::{Piece, error_at};
use jk_trans_rules_ir::lexicon_rules::{ClassShift, ClassSurfaces};
use jk_trans_rules_ir::store::Store;

const INHERIT_GOSHU: &str = "Inherit";
const CLEAR_GOSHU: &str = "Clear";
const CLEARED_GOSHU_TEXT: &str = "-";
const CODE_POINT_PREFIX: &str = "U+";
const CODE_POINT_RADIX: u32 = 16;
const ALTERNATIVE_SEPARATOR: char = '|';

pub(super) fn parse_goshu<'s>(store: Store<'s>, arg: Piece) -> Result<&'s str, SyntaxError> {
    match arg.text {
        INHERIT_GOSHU => Ok(""),
        CLEAR_GOSHU => Ok(CLEARED_GOSHU_TEXT),
        _ => parse_quoted(store, arg),
    }
}

fn parse_code_point(arg: Piece) -> Result<char, SyntaxError> {
    super::quoted_text(arg)?
        .and_then(|text| {
            let digits = text.strip_prefix(CODE_POINT_PREFIX)?;
            char::from_u32(u32::from_str_radix(digits, CODE_POINT_RADIX).ok()?)
        })
        .ok_or_else(|| error_at(arg, "a code point has the form \"U+<hex>\""))
}

fn parse_listed_surfaces<'s>(store: Store<'s>, arg: Piece) -> Result<&'s [&'s str], SyntaxError> {
    let mut surfaces: Vec<&'s str> = Vec::new();
    for alternative in arg.split_top(ALTERNATIVE_SEPARATOR)? {
        let surface = parse_quoted(store, alternative)?;
        if surfaces.contains(&surface) {
            return Err(error_at(alternative, repeated_message(surface)));
        }
        surfaces.push(surface);
    }
    Ok(store.slice_from_iter(surfaces))
}

fn parse_char_range<'s>(store: Store<'s>, built: &super::Constructor<'_>) -> Result<ClassShift<'s>, SyntaxError> {
    expect_args(built, 4)?;
    let first = parse_code_point(built.args[0])?;
    let last = parse_code_point(built.args[1])?;
    if first > last {
        return Err(error_at(built.args[1], "the end code point is before the start"));
    }
    let spared = parse_optional_text(store, built.args[2])?;
    let delta = parse_integer(built.args[3])?;
    Ok(ClassShift { surfaces: ClassSurfaces::Chars { first, last, spared }, delta })
}

pub(super) fn parse_class_shift<'s>(store: Store<'s>, piece: Piece) -> Result<ClassShift<'s>, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "Range" => parse_char_range(store, &built),
        "Listed" => {
            expect_args(&built, 2)?;
            let surfaces = parse_listed_surfaces(store, built.args[0])?;
            let delta = parse_integer(built.args[1])?;
            Ok(ClassShift { surfaces: ClassSurfaces::Listed(surfaces), delta })
        }
        _ => Err(error_at(built.name, "unknown ClassShift (allowed: Range·Listed)")),
    }
}
