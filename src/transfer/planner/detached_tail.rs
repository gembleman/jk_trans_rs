use crate::hangul;
use crate::symbols::symbol_of;
use crate::transfer::PoliteStyle;
use crate::transfer::table_eval::columns::{EnumIn, RunIn};
use crate::transfer::table_eval::handle::{Chosen, Row, ShapeLookup};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{DETACHED_TAIL_REF, DetachedTailRow, DetachedTailRowIn};
use jk_trans_rules_ir::generate_schema::{
    DetachedAfter, DetachedFlag, DetachedHost, DetachedReading, SchemaEnum,
};
use jk_trans_rules_ir::table_ir::fixed::{DetachedTail, RelationName, TailForms};

const NO_FORMS: TailForms = TailForms { with_coda: "", without_coda: "", predicate: "", plain: "" };

const MAIN_READINGS: &[DetachedReading] = &[DetachedReading::Main, DetachedReading::LastResort];
const LAST_RESORT_READINGS: &[DetachedReading] = &[DetachedReading::LastResort];
const LATE_READINGS: &[DetachedReading] = &[DetachedReading::Late];
const NOMINALIZER_READINGS: &[DetachedReading] = &[DetachedReading::Nominalizer];
const TAIL_READINGS: &[DetachedReading] =
    &[DetachedReading::Main, DetachedReading::LastResort, DetachedReading::Late];

struct Query<'a> {
    surface: &'a str,
    readings: &'a [DetachedReading],
    after: &'a dyn Fn(DetachedAfter) -> bool,
    flag: &'a dyn Fn(DetachedFlag) -> bool,
}

fn any_after(_: DetachedAfter) -> bool {
    true
}

fn any_flag(_: DetachedFlag) -> bool {
    true
}

fn select(query: &Query) -> Option<Row<DetachedTailRow>> {
    let symbols = [symbol_of(query.surface)];
    let reading = |found: DetachedReading| query.readings.contains(&found);
    let after = |found: DetachedAfter| (query.after)(found);
    let flag = |found: DetachedFlag| (query.flag)(found);
    let every_host = |_: DetachedHost| true;
    let input = DetachedTailRowIn {
        tail: RunIn { tokens: &[], symbols: &symbols },
        reading: EnumIn::Fits(&reading),
        after: EnumIn::Fits(&after),
        hosts: EnumIn::Fits(&every_host),
        flags: EnumIn::Fits(&flag),
    };
    match table_eval::select(DETACHED_TAIL_REF, &input) {
        ShapeLookup::Selected(Chosen { row, .. }) => Some(row),
        ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
    }
}

fn spoken_forms(found: DetachedTail) -> TailForms {
    match found {
        DetachedTail::Forms(spoken) | DetachedTail::Formal { spoken, .. } | DetachedTail::Asked { spoken, .. } => spoken,
        DetachedTail::Relation(_) => NO_FORMS,
    }
}

fn pick(styled: &'static str, spoken: &'static str) -> &'static str {
    if styled.is_empty() { spoken } else { styled }
}

#[derive(Clone, Copy)]
pub(super) struct Tail {
    row: Row<DetachedTailRow>,
    pub(super) with: &'static str,
    pub(super) without: &'static str,
    pub(super) pred: &'static str,
    pub(super) plain: &'static str,
}

impl Tail {
    fn of(row: Row<DetachedTailRow>) -> Tail {
        let spoken = spoken_forms(*row.out());
        Tail {
            row,
            with: spoken.with_coda,
            without: spoken.without_coda,
            pred: spoken.predicate,
            plain: spoken.plain,
        }
    }

    pub(super) fn in_style(&self, style: PoliteStyle, asks: bool) -> Tail {
        if matches!(style, PoliteStyle::Haeyo) {
            return *self;
        }
        let styled = match *self.row.out() {
            DetachedTail::Forms(_) | DetachedTail::Relation(_) => return *self,
            DetachedTail::Formal { formal, .. } => formal,
            DetachedTail::Asked { formal, asked, .. } => if asks && asked != NO_FORMS { asked } else { formal },
        };
        Tail {
            with: pick(styled.with_coda, self.with),
            without: pick(styled.without_coda, self.without),
            pred: pick(styled.predicate, self.pred),
            plain: pick(styled.plain, self.plain),
            ..*self
        }
    }

    pub(super) fn has_host(&self, host: DetachedHost) -> bool {
        self.row.enums(DetachedTailRow::HOSTS).lists(host)
    }

    pub(super) fn has_flag(&self, flag: DetachedFlag) -> bool {
        self.row.enums(DetachedTailRow::FLAGS).lists(flag)
    }

    pub(super) fn relation(&self) -> Option<RelationName> {
        match *self.row.out() {
            DetachedTail::Relation(relation) => Some(relation),
            _ => None,
        }
    }

    pub(super) fn josa(&self, korean: &str) -> String {
        hangul::josa(korean, self.with, self.without).to_owned()
    }
}

pub(super) fn is_tail(surface: &str, last_resort: bool, copula: bool, late: bool) -> bool {
    if copula {
        return copula_surface(surface).is_some();
    }
    let readings = match (late, last_resort) {
        (true, _) => TAIL_READINGS,
        (false, true) => LAST_RESORT_READINGS,
        (false, false) => MAIN_READINGS,
    };
    let listed = select(&Query { surface, readings, after: &any_after, flag: &any_flag }).is_some();
    listed || (!late && nominalizer_base(surface).is_some())
}

pub(super) fn copula_surface(surface: &str) -> Option<String> {
    if !surface.starts_with(['の', 'ん']) {
        return None;
    }
    let candidate = format!("な{surface}");
    let bare = |flag: DetachedFlag| flag == DetachedFlag::Bare;
    let listed = select(&Query { surface: &candidate, readings: DetachedReading::ALL, after: &any_after, flag: &bare });
    listed.is_some().then_some(candidate)
}

pub(super) fn find(surface: &str, boundary: bool, adnominal: bool, late: bool) -> Option<Tail> {
    let follows = |after: DetachedAfter| match after {
        DetachedAfter::Adn => adnominal,
        DetachedAfter::Any => true,
        DetachedAfter::Boundary => boundary,
    };
    let own = |readings: &[DetachedReading]| {
        select(&Query { surface, readings, after: &follows, flag: &any_flag }).map(Tail::of)
    };
    if late { own(LATE_READINGS).or_else(|| own(MAIN_READINGS)) } else { own(MAIN_READINGS) }
}

pub(super) fn nominalizer_base(surface: &str) -> Option<&str> {
    let rest = surface.strip_prefix('ん').or_else(|| surface.strip_prefix('の'))?;
    let nominal = |flag: DetachedFlag| flag == DetachedFlag::Nom;
    let listed = select(&Query { surface: rest, readings: TAIL_READINGS, after: &any_after, flag: &nominal });
    listed.is_some().then_some(rest)
}

pub(super) fn late_nominalizer(surface: &str, boundary: bool) -> Option<(Tail, bool)> {
    let (explained, copula) = surface.strip_prefix('な').map_or((surface, false), |rest| (rest, true));
    let rest = explained.strip_prefix('ん').or_else(|| explained.strip_prefix('の'))?;
    let fits = |after: DetachedAfter| boundary || after == DetachedAfter::Any;
    let row = select(&Query { surface: rest, readings: NOMINALIZER_READINGS, after: &fits, flag: &any_flag })?;
    Some((Tail::of(row), copula))
}
