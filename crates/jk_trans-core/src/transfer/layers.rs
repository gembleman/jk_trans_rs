use jk_trans_lexicon::hada_contraction::contracted_negation;
use crate::conjugate::{AuxLayer, Irregular, LayerData, LexAux, PassiveForm, PredKind, Stem};
use crate::layer::{Join, Layer, LayerOp, NecessityForm, TeAuxKind};
use crate::transfer::necessity::necessity_layer_by_pair;
use crate::transfer::inflection::{Tense, negate_stem,quotative_declarative_plain, realize_adnominal, realize_prospective};

pub fn apply_layer(layer: &Layer, prev: &Stem) -> Stem {
    match layer.op {
        LayerOp::Negate(_) => plain(negate_stem(prev)),
        LayerOp::Past => {
            let mut next = prev.past();
            next.kind = layer.out;
            next
        }
        LayerOp::BenefactiveHonorific => {
            if let Some(AuxLayer::Benefactive { base_end }) = prev.aux() {
                let text = format!("{} 주시", &prev.text[..base_end]);
                Stem::new(text.trim_start().to_owned(), PredKind::Action).inherit_source(prev)
            } else {
                Stem::new(join_a(prev, " 주시"), PredKind::Action).inherit_source(prev)
            }
        }
        LayerOp::Prefix => plain(prev.with_prefix(&layer.tail)),
        LayerOp::Benefactive => {
            if let Some(AuxLayer::Benefactive { base_end }) = prev.aux() {
                let text = format!("{} 주", &prev.text[..base_end]);
                Stem::regular(text.trim_start(), PredKind::Action).inherit_source(prev)
            } else {
                prev.clone()
            }
        }
        _ => Stem::new(prev.text.clone(), layer.out),
    }
}

fn join_copula(noun: &str, tail: &str) -> String {
    if crate::hangul::has_coda(noun) {
        return crate::hangul::concat(noun, tail);
    }
    crate::hangul::concat(noun, &copula_after_vowel(tail))
}

fn copula_after_vowel(tail: &str) -> String {
    if let Some(rest) = tail.strip_prefix("이어") {
        return format!("여{rest}");
    }
    match tail.strip_prefix('이') {
        Some(rest) if starts_with_ra_syllable(rest) => rest.to_owned(),
        _ => tail.to_owned(),
    }
}

fn starts_with_ra_syllable(text: &str) -> bool {
    text.chars().next().and_then(crate::hangul::Syllable::from_char).is_some_and(|syllable| {
        syllable.cho == crate::hangul::cho::R && syllable.jung == crate::hangul::jung::A
    })
}

fn merged_giver(prev: &Stem, tail: &str) -> Option<String> {
    if prev.kind != PredKind::Action {
        return None;
    }
    let base = prev.text.strip_suffix('주')?;
    let next = tail.strip_prefix(' ')?;
    match next.chars().next()? {
        '주' | '줘' | '줬' | '줄' => Some(format!("{base}{next}")),
        '달' if base.is_empty() => Some(next.to_owned()),
        '달' => Some(format!("{}{tail}", base.trim_end())),
        _ => None,
    }
}

pub fn join_a(prev: &Stem, tail: &str) -> String {
    merged_giver(prev, tail).unwrap_or_else(|| crate::hangul::concat(&prev.a_form(), tail))
}

fn join_text(layer: &Layer, prev: &Stem) -> String {
    let tail = layer.tail.as_ref();
    match layer.join {
        Join::A => join_a(prev, tail),
        Join::Go => prev.attach(tail),
        Join::Eu => prev.attach_eu(tail),
        Join::Text => crate::hangul::concat(&prev.text, tail),
        Join::Copula => join_copula(&prev.text, tail),
        Join::Adnominal { past } => {
            let tense = if past { Tense::Past } else { Tense::NonPast };
            crate::hangul::concat(&realize_adnominal(prev, tense), tail)
        }
        Join::Gi { past } => {
            let base = if past { prev.past() } else { prev.clone() };
            crate::hangul::concat(&base.attach("기"), tail)
        }
        Join::EmbeddedQuestion { past } => {
            let tense = if past { Tense::Past } else { Tense::NonPast };
            let question = crate::transfer::generate::embedded_question_text(prev, tense, false);
            crate::hangul::concat(&question, tail)
        }
        Join::Quote { past } => {
            let tense = if past { Tense::Past } else { Tense::NonPast };
            crate::hangul::concat(&quotative_declarative_plain(prev, tense), tail)
        }
        Join::Prospective { past } => {
            let tense = if past { Tense::Past } else { Tense::NonPast };
            crate::hangul::concat(&realize_prospective(prev, tense), tail)
        }
        Join::Special | Join::Marker => prev.text.clone(),
    }
}

fn layer_stem(layer: &Layer, prev: &Stem) -> Stem {
    if layer.join == Join::Special {
        return apply_layer(layer, prev);
    }
    Stem::new(join_text(layer, prev), layer.out)
}

enum Adjust {
    Keep,
    Drop,
    Insert(Layer),
    Replace(Layer),
    Under(LayerOp, Layer),
    Fused(Stem),
}

pub const AWAY_MOTION: char = '가';
const HITHER_MOTION: char = '오';
const EXIST_TAIL: &str = " 있";

fn is_bare_coming(base: &Stem) -> bool {
    base.text.split(' ').all(|word| word == "오" || word == "와")
}

fn fused_motion(base: &Stem, kind: TeAuxKind) -> Option<Stem> {
    let last = base.text.chars().last()?;
    if base.kind != PredKind::Action || ![AWAY_MOTION, HITHER_MOTION].contains(&last) {
        return None;
    }
    if kind == TeAuxKind::Come && is_bare_coming(base) {
        return None;
    }
    if kind == TeAuxKind::Go || last == HITHER_MOTION {
        return Some(base.clone());
    }
    turned_motion(base, HITHER_MOTION)
}

pub fn turned_motion(base: &Stem, wanted: char) -> Option<Stem> {
    let last = base.text.chars().last()?;
    if last == wanted || ![AWAY_MOTION, HITHER_MOTION].contains(&last) {
        return None;
    }
    let without = base.text.strip_suffix(last)?;
    let linked = without.trim_end();
    if linked.is_empty() || linked.ends_with(HITHER_MOTION) || crate::hangul::has_coda(linked) {
        return None;
    }
    let mut moved = base.clone();
    moved.text = format!("{without}{wanted}");
    Some(moved)
}

fn become_ge() -> Layer {
    Layer::passive(PassiveForm::GeDoe, Join::Go, "게 되")
}

fn adjust(base: &Stem, new: &Layer) -> Adjust {
    let outer = base.outer_layer().map(|layer| layer.op);
    let base_is_honorific_exist = base.text.ends_with("계시");
    let completive_stem = TeAuxKind::Completive.korean_stem();
    let base_is_completive = (base.text.ends_with(completive_stem)
        && base.text.chars().count() > completive_stem.chars().count())
        || outer == Some(LayerOp::TeAux(TeAuxKind::Completive));
    if new.op == LayerOp::Progressive && base_is_honorific_exist {
        return Adjust::Drop;
    }
    if matches!(new.op, LayerOp::Honorific { .. }) && base.is_honorific_si() {
        return Adjust::Drop;
    }
    let potential = matches!(
        outer,
        Some(LayerOp::Potential { .. } | LayerOp::Lexical(LexAux::Potential))
    );
    if let LayerOp::TeAux(kind @ (TeAuxKind::Come | TeAuxKind::Go)) = new.op
        && !potential
        && !matches!(outer, Some(LayerOp::Progressive | LayerOp::Want))
        && let Some(moved) = fused_motion(base, kind)
    {
        return Adjust::Fused(moved);
    }
    match (outer, new.op) {
        (_, LayerOp::TeAux(TeAuxKind::Completive)) if base_is_completive => Adjust::Drop,
        (_, LayerOp::Progressive) if potential => Adjust::Drop,
        (_, LayerOp::TeAux(TeAuxKind::Completive)) if potential => Adjust::Drop,
        (_, LayerOp::TeAux(TeAuxKind::Come | TeAuxKind::Go)) if potential => {
            Adjust::Replace(become_ge())
        }
        (_, LayerOp::TeAux(TeAuxKind::Try)) if potential => Adjust::Insert(become_ge()),
        (_, LayerOp::Benefactive) if potential && new.join == Join::A => {
            Adjust::Insert(become_ge())
        }
        (Some(LayerOp::Resultative), LayerOp::Progressive) => Adjust::Drop,
        (Some(LayerOp::Progressive), LayerOp::TeAux(kind @ (TeAuxKind::Come | TeAuxKind::Go))) => {
            let tail = if kind == TeAuxKind::Come { "고 오" } else { "고 가" };
            let layer = Layer::new(new.op, Join::Go, tail, PredKind::Action);
            Adjust::Under(LayerOp::Progressive, layer)
        }
        (
            Some(LayerOp::Resultative | LayerOp::Progressive),
            LayerOp::Become | LayerOp::Passive(PassiveForm::Eojida),
        ) => Adjust::Replace(become_ge()),
        (None, LayerOp::Become | LayerOp::Passive(PassiveForm::Eojida)) if base.text.ends_with(EXIST_TAIL) => {
            Adjust::Replace(become_ge())
        }
        (Some(LayerOp::Want), LayerOp::TeAux(kind @ (TeAuxKind::Come | TeAuxKind::Go))) => {
            let tail = if kind == TeAuxKind::Come { "서 오" } else { "서 가" };
            Adjust::Replace(Layer::phrase(Join::A, tail, PredKind::Action))
        }
        _ => Adjust::Keep,
    }
}

const APART_LEXICAL_HONORIFICS: [&str; 2] = ["하시", "보시"];
const WHOLE_LEXICAL_HONORIFICS: [&str; 3] = ["드시", "주무시", "잡수시"];
const PASS_AWAY_LEMMA: &str = "亡くなる";

pub fn respect_apart(stem: &Stem) -> Option<Stem> {
    let ends_in = |lexemes: &[&str]| lexemes.iter().any(|lexeme| stem.text.ends_with(lexeme));
    let passes_away = stem.source.as_ref().is_some_and(|source| source.lemma.as_ref() == PASS_AWAY_LEMMA);
    if ends_in(&WHOLE_LEXICAL_HONORIFICS) || (passes_away && stem.is_honorific_si()) {
        return Some(stem.clone());
    }
    let layered = [false, true]
        .into_iter()
        .find_map(|come| stem.without_outer_layer_replayed(LayerOp::Honorific { come }))
        .filter(|plain| plain.text != stem.text);
    if layered.is_some() {
        return layered;
    }
    let is_lexical = ends_in(&APART_LEXICAL_HONORIFICS) && (stem.has_no_ops() || stem.is_honorific_si());
    let plain = stem.text.strip_suffix('시').filter(|_| is_lexical)?;
    Some(Stem::regular(plain, stem.kind).inherit_source(stem).derived_from(stem))
}

fn honored_existence(base: &Stem, layer: &Layer) -> Option<Stem> {
    if !matches!(layer.op, LayerOp::Progressive | LayerOp::Resultative) || base.text.ends_with("계시") {
        return None;
    }
    let plain = respect_apart(base)?;
    let honoring = layer.clone().honoring_existence_over(&base.text)?;
    Some(layer_stem(&honoring, &plain).with_layer(base, honoring))
}

pub fn shows_respect(stem: &Stem) -> bool {
    stem.layer_slice().iter().any(|layer| {
        layer.honored_below.is_some()
            || matches!(
                layer.op,
                LayerOp::Honorific { .. }
                    | LayerOp::HonorificCome
                    | LayerOp::ProgressiveHonorific
                    | LayerOp::BenefactiveHonorific
                    | LayerOp::Lexical(LexAux::HonorificCome | LexAux::BenefactiveHonorific)
            )
    })
}

pub trait StemLayers {
    fn layered(base: &Stem, layer: Layer) -> Stem;
    fn without_potential_layer(&self) -> Option<Stem>;
    fn ability_base(&self) -> Option<Stem>;
    fn without_outer_layer_replayed(&self, op: LayerOp) -> Option<Stem>;
    fn without_outer_prefix(&self) -> Option<Stem>;
    fn with_outer_necessity_form(&self, form: NecessityForm) -> Option<Stem>;
    fn layered_regular(base: &Stem, layer: Layer) -> Stem;
    #[track_caller]
    fn layered_text(root: &str, kind: PredKind, layer: Layer) -> Stem;
    #[track_caller]
    fn layered_text_regular(root: &str, kind: PredKind, layer: Layer) -> Stem;
    #[track_caller]
    fn layered_text_over(origin: &Stem, root: &str, kind: PredKind, layer: Layer) -> Stem;
    #[track_caller]
    fn layered_text_regular_over(origin: &Stem, root: &str, kind: PredKind, layer: Layer) -> Stem;
}

impl StemLayers for Stem {
    fn layered(base: &Stem, layer: Layer) -> Stem {
        if let Some(honored) = honored_existence(base, &layer) {
            return honored;
        }
        match adjust(base, &layer) {
            Adjust::Keep => layer_stem(&layer, base).with_layer(base, layer),
            Adjust::Drop => base.clone(),
            Adjust::Fused(moved) => moved,
            Adjust::Insert(mid) => {
                let mid = Stem::layered(base, mid);
                Stem::layered(&mid, layer)
            }
            Adjust::Replace(other) => Stem::layered(base, other),
            Adjust::Under(outer, other) => match base.without_outer_layer(outer) {
                Some(inner) => Stem::layered(&inner, other),
                None => layer_stem(&layer, base).with_layer(base, layer),
            },
        }
    }

    fn without_potential_layer(&self) -> Option<Stem> {
        let data = self.layer_data()?;
        let (last, rest) = data.layers.split_last()?;
        if !matches!(last.op, LayerOp::Potential { .. }) {
            return None;
        }
        let inner = replay_over_root(data, rest);
        let again = Stem::layered_regular(&inner, last.clone());
        (again.text == self.text).then_some(inner)
    }

    fn ability_base(&self) -> Option<Stem> {
        let inner = self.without_potential_layer().unwrap_or_else(|| self.clone());
        if !inner.text.ends_with("수 있") {
            return Some(inner);
        }
        let root = if let Some(head) = inner.text.strip_suffix("할 수 있") {
            format!("{head}하")
        } else {
            let head = inner.text.strip_suffix("될 수 있")?;
            format!("{head}되")
        };
        Some(
            Stem::regular(root, PredKind::Action)
                .with_text_origin_of(&inner)
                .derived_from(&inner),
        )
    }

    fn without_outer_layer_replayed(&self, op: LayerOp) -> Option<Stem> {
        let data = self.layer_data()?;
        let (last, rest) = data.layers.split_last()?;
        (last.op == op).then(|| replay_over_root(data, rest))
    }

    fn without_outer_prefix(&self) -> Option<Stem> {
        let data = self.layer_data()?;
        let (last, rest) = data.layers.split_last()?;
        if last.op != LayerOp::Prefix {
            return None;
        }
        let mut inner = (*data.root).clone();
        for layer in rest {
            inner = Stem::layered(&inner, layer.clone());
        }
        Some(inner)
    }

    fn with_outer_necessity_form(&self, form: NecessityForm) -> Option<Stem> {
        let data = self.layer_data()?;
        let (last, rest) = data.layers.split_last()?;
        let LayerOp::Obligation(necessity, _) = last.op else {
            return None;
        };
        let mut inner = (*data.root).clone();
        for layer in rest {
            inner = Stem::layered(&inner, layer.clone());
        }
        let plain_negation = contracted_negation(&inner.text, "지 않")
            .unwrap_or_else(|| format!("{}지 않", inner.text));
        let regular_negation = negate_stem(&inner).text == plain_negation;
        if !regular_negation {
            return None;
        }
        Some(Stem::layered(&inner, necessity_layer_by_pair(necessity, form)?))
    }

    fn layered_regular(base: &Stem, layer: Layer) -> Stem {
        let mut stem = Stem::layered(base, layer);
        stem.irregular = Irregular::None;
        stem
    }

    #[track_caller]
    fn layered_text(root: &str, kind: PredKind, layer: Layer) -> Stem {
        text_layered(Stem::regular(root, kind), layer)
    }

    #[track_caller]
    fn layered_text_regular(root: &str, kind: PredKind, layer: Layer) -> Stem {
        let mut stem = Stem::layered_text(root, kind, layer);
        stem.irregular = Irregular::None;
        stem
    }

    #[track_caller]
    fn layered_text_over(origin: &Stem, root: &str, kind: PredKind, layer: Layer) -> Stem {
        text_layered(Stem::regular(root, kind).derived_from(origin), layer)
    }

    #[track_caller]
    fn layered_text_regular_over(origin: &Stem, root: &str, kind: PredKind, layer: Layer) -> Stem {
        let mut stem = Stem::layered_text_over(origin, root, kind, layer);
        stem.irregular = Irregular::None;
        stem
    }
}

fn replay_over_root(data: &LayerData, layers: &[Layer]) -> Stem {
    layers.iter().fold((*data.root).clone(), |inner, layer| Stem::layered(&inner, layer.clone()))
}

fn text_layered(start: Stem, layer: Layer) -> Stem {
    layer_stem(&layer, &start).with_text_layer(start, layer)
}

fn plain(mut stem: Stem) -> Stem {
    stem.reset_layers();
    stem
}
