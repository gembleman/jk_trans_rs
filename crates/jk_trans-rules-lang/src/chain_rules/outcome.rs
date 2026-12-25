use super::{
    Binding, Fail, MAX_TOKEN_OFFSET, Scope, Span, Spot, bounded_count, is_const_name, stem_ref,
    decoded, word_span,
};
use crate::unified::chain_hir::{ApplyCall, DoneCall, TraceArg};
use crate::unified::chain_stmt_hir::Word;
use crate::unified::names::{camel_case, chain_rule_name_message, is_chain_rule_name};
use jk_trans_rules_ir::chain_ir as ir;
use jk_trans_rules_ir::limits::MAX_ENDING_DEPTH;
use jk_trans_rules_ir::store::Store;

const CURSOR_WORD: &str = "cursor";
const FINALIZE_WORD: &str = "finalize_if_next_final";
const AUX_MOOD_WORD: &str = "aux_mood";
const SHADE_WORD: &str = "shade";
const FUNCTION_LENGTH_WORD: &str = "function.length";
const NO_SPAN: Span = (0, 0);
const TRACE_DERIVATION_MESSAGE: &str = "no `as=` to derive the trace from (trace=(start, end, label) or trace=none)";
const MISSING_ENDING_MESSAGE: &str = "done has no ending line";
const MISSING_RULE_MESSAGE: &str = "done has no rule line";
const READY_WITH_RULE_MESSAGE: &str =
    "if `ending` is `<name>.inflection`, `as=` is not used (the rule of the stored Inflection is used as is)";
const READY_WITH_PLAIN_MESSAGE: &str =
    "if `ending` is `<name>.inflection`, `inflection=plain` is not used (the stored Inflection is used as is)";
const READY_WITH_WITH_MESSAGE: &str =
    "if `ending` is `<name>.inflection`, `with` is not used (the stored Inflection is used as is)";
const REVERSED_TRACE_MESSAGE: &str = "trace span is reversed (the start is after the end)";

#[derive(PartialEq)]
enum Anchor {
    Function,
    Cursor,
}

struct Phrase<'a> {
    texts: Vec<&'a str>,
    spans: Vec<Span>,
}

impl<'a> Phrase<'a> {
    fn of(key: Option<&'a Word>, words: &'a [Word]) -> Self {
        let all: Vec<&Word> = key.into_iter().chain(words).collect();
        Phrase {
            texts: all.iter().map(|word| word.text.as_str()).collect(),
            spans: all.iter().map(|word| word_span(word)).collect(),
        }
    }

    fn whole(&self) -> Span {
        match (self.spans.first(), self.spans.last()) {
            (Some(first), Some(last)) => (first.0, last.0 + last.1 - first.0),
            _ => NO_SPAN,
        }
    }

    fn value(&self) -> String {
        self.texts.join(" ")
    }
}

enum Wrapper {
    FinalizedIfNextFinal,
    AuxMood(ir::AuxMoodName),
    FinalShade(ir::FinalShadeName),
}

impl Wrapper {
    fn wrap<'s>(self, inner: &'s ir::Ending<'s>) -> ir::Ending<'s> {
        match self {
            Wrapper::FinalizedIfNextFinal => ir::Ending::FinalizedIfNextFinal(inner),
            Wrapper::AuxMood(mood) => ir::Ending::AuxMood(mood, inner),
            Wrapper::FinalShade(shade) => ir::Ending::FinalShade(shade, inner),
        }
    }
}

struct Peeled<'w, 't> {
    wrappers: Vec<Wrapper>,
    base: &'w [&'t str],
}

enum PeelFault {
    UnknownName,
    TooDeep { word: usize },
}

fn peel_wrappers<'w, 't>(words: &'w [&'t str]) -> Result<Peeled<'w, 't>, PeelFault> {
    let mut wrappers = Vec::new();
    let mut rest = words;
    loop {
        let (wrapper, inner) = match rest {
            [FINALIZE_WORD, inner @ ..] => (Wrapper::FinalizedIfNextFinal, inner),
            [AUX_MOOD_WORD, mood, inner @ ..] => {
                let mood = ir::AuxMoodName::from_name(mood).ok_or(PeelFault::UnknownName)?;
                (Wrapper::AuxMood(mood), inner)
            }
            [SHADE_WORD, shade, inner @ ..] => {
                let shade = ir::FinalShadeName::from_name(shade).ok_or(PeelFault::UnknownName)?;
                (Wrapper::FinalShade(shade), inner)
            }
            _ => return Ok(Peeled { wrappers, base: rest }),
        };
        if wrappers.len() == MAX_ENDING_DEPTH {
            return Err(PeelFault::TooDeep { word: words.len() - rest.len() });
        }
        wrappers.push(wrapper);
        rest = inner;
    }
}

enum EndingChoice<'s> {
    Fresh(ir::Ending<'s>),
    Ready(usize),
}

fn ready_slot(words: &[&str], scope: &Scope) -> Option<usize> {
    let [field] = words else { return None };
    match scope.get(field.strip_suffix(".inflection")?)? {
        Binding::Infl(slot) => Some(slot),
        _ => None,
    }
}

fn base_ending<'s>(words: &[&str], scope: &Scope) -> Option<ir::Ending<'s>> {
    match words {
        [name] if ir::FrameName::from_name(name).is_some() => {
            Some(ir::Ending::Frame(ir::FrameName::from_name(name)?))
        }
        ["relation", name] => Some(ir::Ending::Relation(ir::Rel::from_name(name)?)),
        ["relation_final", name] => Some(ir::Ending::RelationFinal(ir::Rel::from_name(name)?)),
        ["quotative", name] => Some(ir::Ending::Quotative(ir::QuoteMood::from_name(name)?)),
        ["reason_quote", "adnominal"] => Some(ir::Ending::ReasonQuote(true)),
        ["reason_quote", "plain"] => Some(ir::Ending::ReasonQuote(false)),
        ["quote_adnominal", name] => Some(ir::Ending::QuoteAdnominal(ir::QuoteMood::from_name(name)?)),
        ["call", name] => Some(ir::Ending::Call(ir::EndingFn::from_name(name)?)),
        ["ji_particle", name] => Some(ir::Ending::JiParticle(ir::JiParticle::from_name(name)?)),
        ["relation_focus", rel, focus] => {
            Some(ir::Ending::RelationFocus(ir::Rel::from_name(rel)?, ir::Focus::from_name(focus)?))
        }
        ["noun_clause", focus] => Some(ir::Ending::NounClause(ir::Focus::from_name(focus)?)),
        ["embedded_question_tail", flag] => match scope.get(flag)? {
            Binding::Bool(slot) => Some(ir::Ending::EmbeddedQuestionTail(slot)),
            _ => None,
        },
        ["embedded_question", "true"] => Some(ir::Ending::EmbeddedQuestionProspective { also: false }),
        ["embedded_question", "true", "also"] => Some(ir::Ending::EmbeddedQuestionProspective { also: true }),
        ["embedded_question", flag] => match scope.get(flag)? {
            Binding::Bool(slot) => Some(ir::Ending::EmbeddedQuestion(slot)),
            _ => None,
        },
        _ => None,
    }
}

fn position(word: &str, scope: &Scope) -> Result<ir::Place, String> {
    if word == FUNCTION_LENGTH_WORD {
        return Ok(ir::Place::FunctionLength);
    }
    if word == CURSOR_WORD {
        return Ok(ir::Place::Cursor);
    }
    if let Some(name) = word.strip_prefix("cursor+").and_then(|w| w.strip_suffix(".len"))
        && let Some(Binding::Span(slot)) = scope.get(name)
    {
        return Ok(ir::Place::CursorPlusSpan(slot));
    }
    if let Some(count) = word.strip_prefix("cursor+").and_then(|n| n.parse::<usize>().ok()) {
        return bounded_count(count, word).map(ir::Place::CursorPlus);
    }
    if let Ok(index) = word.parse::<usize>() {
        return bounded_count(index, word).map(ir::Place::At);
    }
    Err(format!("unknown position `{word}` (integer, cursor, cursor+N, function.length)"))
}

fn unknown_ending_message(phrase: &Phrase) -> String {
    format!(
        "unknown closing `{}` ({} | relation|relation_final {} | quotative {} | ji_particle {} | relation_focus <Rel> {} | noun_clause {} | fixed_word <word> | attach <word> | {FINALIZE_WORD} <closing> | {AUX_MOOD_WORD} <{}> <closing> | {SHADE_WORD} <{}> <closing> | embedded_question <bool name> | embedded_question true [also])",
        phrase.value(),
        ir::FrameName::names().join(" "),
        ir::Rel::names().join("·"),
        ir::QuoteMood::names().join("·"),
        ir::JiParticle::names().join("·"),
        ir::Focus::names().join("·"),
        ir::Focus::names().join("·"),
        ir::AuxMoodName::names().join("|"),
        ir::FinalShadeName::names().join("|")
    )
}

fn too_deep_message(phrase: &Phrase) -> String {
    format!(
        "closing `{}`: its wrapping ({FINALIZE_WORD}, {AUX_MOOD_WORD}, {SHADE_WORD}) exceeds {MAX_ENDING_DEPTH} levels",
        phrase.value()
    )
}

fn wrapped_ready_message(phrase: &Phrase) -> String {
    format!(
        "closing `{}`: a stored Inflection (`<name>.inflection`) cannot be wrapped in {FINALIZE_WORD}, {AUX_MOOD_WORD} or {SHADE_WORD}",
        phrase.value()
    )
}

fn text_ending<'s>(words: &[&str], phrase: &Phrase, store: Store<'s>) -> Result<Option<ir::Ending<'s>>, Fail> {
    let (wrap, text): (fn(&'s str) -> ir::Ending<'s>, &str) = match words {
        ["fixed_word", word] => (ir::Ending::FixedWord, word),
        ["attach", word] => (ir::Ending::Attach, word),
        ["purpose_ra", josa] => (ir::Ending::PurposeRa, josa),
        _ => return Ok(None),
    };
    let at = phrase.spans.last().copied().unwrap_or(NO_SPAN);
    Ok(Some(wrap(store.text(&decoded(text, at)?))))
}

fn ending_value<'s>(words: &[Word], scope: &Scope, store: Store<'s>) -> Result<EndingChoice<'s>, Fail> {
    let phrase = Phrase::of(None, words);
    let unknown = || Fail::at(phrase.whole(), unknown_ending_message(&phrase));
    let peeled = match peel_wrappers(&phrase.texts) {
        Ok(peeled) => peeled,
        Err(PeelFault::UnknownName) => return Err(unknown()),
        Err(PeelFault::TooDeep { word }) => {
            return Err(Fail::at(phrase.spans[word], too_deep_message(&phrase)));
        }
    };
    if let Some(slot) = ready_slot(peeled.base, scope) {
        if !peeled.wrappers.is_empty() {
            return Err(Fail::at(phrase.whole(), wrapped_ready_message(&phrase)));
        }
        return Ok(EndingChoice::Ready(slot));
    }
    let base = match text_ending(peeled.base, &phrase, store)? {
        Some(ending) => ending,
        None => base_ending(peeled.base, scope).ok_or_else(unknown)?,
    };
    let innermost_first = peeled.wrappers.into_iter().rev();
    Ok(EndingChoice::Fresh(innermost_first.fold(base, |inner, wrapper| wrapper.wrap(store.one(inner)))))
}

fn chain_rule_name<'s>(rule: &str, at: Span, store: Store<'s>) -> Result<&'s str, Fail> {
    match is_chain_rule_name(rule) {
        true => Ok(store.text(rule)),
        false => Err(Fail::at(at, chain_rule_name_message(rule))),
    }
}

fn rule_id<'s>(rule: &str, at: Span, store: Store<'s>) -> Result<ir::RuleId<'s>, Fail> {
    if !(rule.starts_with("RULE_") && is_const_name(rule)) {
        return Ok(ir::RuleId::Text(chain_rule_name(rule, at, store)?));
    }
    let known = ir::RuleConst::from_name(rule)
        .ok_or_else(|| Fail::at(at, format!("unknown constant `{rule}` ({})", ir::RuleConst::names().join("·"))))?;
    Ok(ir::RuleId::Const(known))
}

fn edit_op<'s>(phrase: &Phrase, scope: &Scope, store: Store<'s>) -> Result<ir::EditOp<'s>, Fail> {
    Ok(match phrase.texts.as_slice() {
        ["stem", name] => ir::EditOp::Stem(stem_ref(name, scope).spot(phrase.spans[1])?),
        ["polarity", v] if ir::Polarity::from_name(v).is_some() => {
            ir::EditOp::Polarity(ir::Polarity::from_name(v).expect("checked"))
        }
        ["completed_aspect", "pending"] => ir::EditOp::CompletedAspect,
        ["tense", v] if ir::Tense::from_name(v).is_some() => ir::EditOp::Tense(ir::Tense::from_name(v).expect("checked")),
        ["polite", v @ ("true" | "false")] => ir::EditOp::Polite(*v == "true"),
        ["allow_hearsay_copula", v @ ("true" | "false")] => ir::EditOp::AllowHearsayCopula(*v == "true"),
        ["allow_bare_copula", v @ ("true" | "false")] => ir::EditOp::AllowBareCopula(*v == "true"),
        ["head_is_potential_like", v @ ("true" | "false")] => ir::EditOp::HeadIsPotentialLike(*v == "true"),
        ["rule", rule, tag] if ir::Tag::from_name(tag).is_some() => {
            let tag = ir::Tag::from_name(tag).expect("checked");
            ir::EditOp::Rule(rule_id(rule, phrase.spans[1], store)?, tag)
        }
        ["other", rule] => ir::EditOp::Other(chain_rule_name(rule, phrase.spans[1], store)?),
        _ => {
            return Err(Fail::at(
                phrase.whole(),
                format!(
                    "unknown edit `{}` (stem <stem> | polarity Affirmative|Negative | polite true|false | rule <rule_id|RULE_constant> <ChainTag> | other <rule_id>)",
                    phrase.value()
                ),
            ));
        }
    })
}

fn bool_slot(name: &str, scope: &Scope, phrase: &Phrase, usage: &str) -> Result<usize, Fail> {
    match scope.get(name) {
        Some(Binding::Bool(slot)) => Ok(slot),
        _ => Err(Fail::at(phrase.whole(), format!("`{name}` is not a bool name (`with {usage} <bool name>`)"))),
    }
}

fn with_call(phrase: &Phrase, scope: &Scope) -> Result<ir::With, Fail> {
    Ok(match phrase.texts.as_slice() {
        ["polite"] => ir::With::Polite,
        ["polite", "false"] => ir::With::NotPolite,
        ["polite_is", name] => ir::With::PoliteLocal(bool_slot(name, scope, phrase, "polite_is")?),
        ["past_is", name] => ir::With::PastLocal(bool_slot(name, scope, phrase, "past_is")?),
        ["tense", "current"] => ir::With::CurrentTense,
        ["tense", "source"] => ir::With::SourceTense,
        ["tense", "stative_adnominal"] => ir::With::StativeAdnominalTense,
        ["polarity", "negative_unless_lexical"] => ir::With::NegativeUnlessLexical,
        ["past_folded"] => ir::With::PastFolded,
        ["polarity", value] if ir::Polarity::from_name(value).is_some() => {
            ir::With::Polarity(ir::Polarity::from_name(value).expect("checked"))
        }
        ["tense", value] if ir::Tense::from_name(value).is_some() => {
            ir::With::Tense(ir::Tense::from_name(value).expect("checked"))
        }
        _ => {
            return Err(Fail::at(
                phrase.whole(),
                "must take the form `with polite` · `with polite false` · `with polite_is <bool name>` · `with past_is <bool name>` · `with polarity Affirmative|Negative` · `with polarity negative_unless_lexical` · `with tense NonPast|Past|current|stative_adnominal` · `with past_folded`",
            ));
        }
    })
}

fn rule_trace_label(rule: &str) -> String {
    camel_case(rule.rsplit('.').next().unwrap_or(rule))
}

pub(super) fn trace_label(call: &DoneCall) -> Option<String> {
    match (&call.trace, &call.rule) {
        (Some(TraceArg::Omitted), _) => None,
        (Some(TraceArg::Full(_, _, label)), _) => Some(label.text.clone()),
        (Some(TraceArg::Name(name)), Some(_)) => Some(name.text.clone()),
        (_, Some(rule)) => Some(rule_trace_label(&rule.text)),
        (_, None) => None,
    }
}

fn fixed_offset(place: ir::Place) -> Option<(Anchor, usize)> {
    match place {
        ir::Place::At(index) => Some((Anchor::Function, index)),
        ir::Place::Cursor => Some((Anchor::Cursor, 0)),
        ir::Place::CursorPlus(count) => Some((Anchor::Cursor, count)),
        _ => None,
    }
}

fn is_reversed(start: ir::Place, end: ir::Place) -> bool {
    matches!(
        (fixed_offset(start), fixed_offset(end)),
        (Some((from_anchor, from)), Some((to_anchor, to))) if from_anchor == to_anchor && from > to
    )
}

fn placed<'s>(start: (&str, Span), end: (&str, Span), label: &str, scope: &Scope, store: Store<'s>) -> Result<ir::NoteSpec<'s>, Fail> {
    let (start_place, end_place) = (position(start.0, scope).spot(start.1)?, position(end.0, scope).spot(end.1)?);
    if is_reversed(start_place, end_place) {
        let whole = (start.1.0, (end.1.0 + end.1.1).saturating_sub(start.1.0));
        return Err(Fail::at(whole, REVERSED_TRACE_MESSAGE));
    }
    Ok(ir::NoteSpec { start: start_place, end: end_place, label: store.text(label) })
}

fn placed_word(word: &Word) -> (&str, Span) {
    (word.text.as_str(), word_span(word))
}

fn trace_note<'s>(call: &DoneCall, scope: &Scope, store: Store<'s>) -> Result<Option<ir::NoteSpec<'s>>, Fail> {
    let derived = match &call.trace {
        Some(TraceArg::Omitted) => return Ok(None),
        Some(TraceArg::Full(start, end, label)) => {
            return placed(placed_word(start), placed_word(end), &label.text, scope, store).map(Some);
        }
        other => other,
    };
    let rule = call.rule.as_ref().ok_or(TRACE_DERIVATION_MESSAGE)?;
    let (start, end) = match derived {
        Some(TraceArg::Span(start, end)) => (placed_word(start), placed_word(end)),
        _ => ((CURSOR_WORD, NO_SPAN), (FUNCTION_LENGTH_WORD, NO_SPAN)),
    };
    let label = match derived {
        Some(TraceArg::Name(name)) => name.text.clone(),
        _ => rule_trace_label(&rule.text),
    };
    placed(start, end, &label, scope, store).map(Some)
}

fn ready_ignored_argument(call: &DoneCall) -> Option<Fail> {
    let given = [
        (call.rule.as_ref(), READY_WITH_RULE_MESSAGE),
        (call.plain.as_ref(), READY_WITH_PLAIN_MESSAGE),
        (call.withs.first().map(|with| &with.key), READY_WITH_WITH_MESSAGE),
    ];
    given.into_iter().find_map(|(word, message)| Some(Fail::at(word_span(word?), message)))
}

fn done_ending<'s>(
    call: &DoneCall,
    choice: EndingChoice<'s>,
    withs: &[ir::With],
    store: Store<'s>,
) -> Result<ir::DoneEnding<'s>, Fail> {
    match choice {
        EndingChoice::Ready(slot) => match ready_ignored_argument(call) {
            Some(fail) => Err(fail),
            None => Ok(ir::DoneEnding::Ready(slot)),
        },
        EndingChoice::Fresh(ending) => {
            let rule = call.rule.as_ref().ok_or(MISSING_RULE_MESSAGE)?;
            Ok(ir::DoneEnding::Fresh {
                ending,
                rule: store.text(&rule.text),
                plain: call.plain.is_some(),
                withs: store.slice(withs),
            })
        }
    }
}

pub(super) fn lower_done<'s>(call: &DoneCall, scope: &Scope, store: Store<'s>) -> Result<ir::Outcome<'s>, Fail> {
    let stem = stem_ref(&call.stem.text, scope).spot(word_span(&call.stem))?;
    let choice = call.ending.as_deref().map(|words| ending_value(words, scope, store)).transpose()?;
    let mut withs: Vec<ir::With> = Vec::new();
    for arg in &call.withs {
        let phrase = Phrase::of(None, &arg.value);
        let with = with_call(&phrase, scope)?;
        if withs.contains(&with) {
            return Err(format!("`with {}` appears twice", phrase.value()).into());
        }
        withs.push(with);
    }
    let notes: Vec<ir::NoteSpec<'s>> = trace_note(call, scope, store)?.into_iter().collect();
    let choice = choice.ok_or(MISSING_ENDING_MESSAGE)?;
    let ending = done_ending(call, choice, &withs, store)?;
    Ok(ir::Outcome::Done(ir::Done { stem, ending, notes: store.slice(&notes) }))
}

fn consumed_of(word: &Word, scope: &Scope) -> Result<ir::Count, Fail> {
    let (value, at) = (word.text.as_str(), word_span(word));
    let span_slot = value.strip_suffix(".len").and_then(|name| match scope.get(name) {
        Some(Binding::Span(slot)) => Some(slot),
        _ => None,
    });
    match (span_slot, value.parse::<usize>()) {
        (Some(slot), _) => Ok(ir::Count::SpanLen(slot)),
        (_, Ok(n)) if n > MAX_TOKEN_OFFSET => {
            Err(Fail::at(at, format!("consumption `{value}` must be at most {MAX_TOKEN_OFFSET}")))
        }
        (_, Ok(n)) if n > 0 => Ok(ir::Count::Fixed(n)),
        (_, Ok(_)) => Err(Fail::at(at, "consumption must be at least 1")),
        (_, Err(_)) => Err(Fail::at(at, format!("consumption `{value}` is neither an integer nor a span length (`<name>.len`)"))),
    }
}

pub(super) fn lower_apply<'s>(call: &ApplyCall, scope: &Scope, store: Store<'s>) -> Result<ir::Outcome<'s>, Fail> {
    let consumed = consumed_of(&call.consumed, scope)?;
    let mut edits: Vec<ir::EditOp<'s>> = Vec::new();
    for edit in &call.edits {
        edits.push(edit_op(&Phrase::of(Some(&edit.key), &edit.value), scope, store)?);
    }
    Ok(ir::Outcome::Apply(ir::Apply {
        consumed,
        edits: store.slice(&edits),
        label: store.text(&call.label.text),
    }))
}
