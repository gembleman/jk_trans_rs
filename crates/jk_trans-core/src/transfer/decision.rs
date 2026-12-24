use std::sync::OnceLock;

use super::rule_log;
use crate::effects::{self, NoStore};

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum DecisionPoint {
    Ikura,
    Hiraku,
    KiTsuku,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecisionCandidate {
    pub id: &'static str,
    pub korean: &'static str,
}

pub const FORCED_RULE: &str = "forced";

pub const IKURA_AAMURI_GEURAEDO: &str = "aamuri_geuraedo";
pub const IKURA_AMURI: &str = "amuri";
pub const IKURA_EOLMA: &str = "eolma";
pub const HIRAKU_TTEUDA: &str = "tteuda";
pub const HIRAKU_YEOLDA: &str = "yeolda";
pub const HIRAKU_YEOLLIDA: &str = "yeollida";
pub const KI_KKAEDATDA: &str = "kkaedatda";
pub const KI_NUNCHICHAEDA: &str = "nunchichaeda";
pub const KI_ALACHAERIDA: &str = "alachaerida";
pub const KI_CHARIDA: &str = "charida";

const fn candidate(id: &'static str, korean: &'static str) -> DecisionCandidate {
    DecisionCandidate { id, korean }
}

const IKURA_CANDIDATES: [DecisionCandidate; 3] = [
    candidate(IKURA_AAMURI_GEURAEDO, "아무리 그래도"),
    candidate(IKURA_AMURI, "아무리"),
    candidate(IKURA_EOLMA, "얼마"),
];
const HIRAKU_CANDIDATES: [DecisionCandidate; 3] = [
    candidate(HIRAKU_TTEUDA, "뜨다"),
    candidate(HIRAKU_YEOLDA, "열다"),
    candidate(HIRAKU_YEOLLIDA, "열리다"),
];
const KI_TSUKU_CANDIDATES: [DecisionCandidate; 4] = [
    candidate(KI_KKAEDATDA, "깨닫다"),
    candidate(KI_NUNCHICHAEDA, "눈치채다"),
    candidate(KI_ALACHAERIDA, "알아차리다"),
    candidate(KI_CHARIDA, "차리다"),
];

impl DecisionPoint {
    pub fn candidates(self) -> &'static [DecisionCandidate] {
        match self {
            Self::Ikura => &IKURA_CANDIDATES,
            Self::Hiraku => &HIRAKU_CANDIDATES,
            Self::KiTsuku => &KI_TSUKU_CANDIDATES,
        }
    }

    pub fn candidate(self, id: &str) -> Option<&'static DecisionCandidate> {
        self.candidates().iter().find(|candidate| candidate.id == id)
    }
}

static FORCED: OnceLock<Vec<(DecisionPoint, &'static str)>> = OnceLock::new();

pub fn parse_forced_decision(spec: &str) -> Result<(DecisionPoint, &'static str), String> {
    let (point_id, candidate_id) = spec
        .split_once('=')
        .ok_or_else(|| format!("--force-decision {spec}: the format is <point>=<candidate>"))?;
    let point = point_id
        .parse::<DecisionPoint>()
        .map_err(|_| format!("--force-decision {spec}: unknown point {point_id}"))?;
    let candidate = point.candidate(candidate_id).ok_or_else(|| {
        let ids: Vec<&str> = point.candidates().iter().map(|candidate| candidate.id).collect();
        format!("--force-decision {spec}: candidates of {point_id} are {}", ids.join(" "))
    })?;
    Ok((point, candidate.id))
}

pub fn set_forced_decisions(forced: Vec<(DecisionPoint, &'static str)>) -> Result<(), String> {
    FORCED
        .set(forced)
        .map_err(|_| "forced decisions can be set only once per process".to_owned())
}

pub fn forced(point: DecisionPoint) -> Option<&'static str> {
    let forced = FORCED.get()?;
    effects::unmodelled(NoStore::FORCED_DECISION);
    forced
        .iter()
        .rev()
        .find(|(forced_point, _)| *forced_point == point)
        .map(|(_, id)| *id)
}

pub fn settle(
    point: DecisionPoint,
    start: usize,
    end: usize,
    rule_choice: &'static str,
    rule: &'static str,
) -> &'static str {
    let (chosen, rule) = match forced(point) {
        Some(id) => (id, FORCED_RULE),
        None => (rule_choice, rule),
    };
    if rule_log::enabled() {
        rule_log::push(rule_log::RuleEvent::Decision {
            point,
            start: start as u32,
            end: end as u32,
            chosen,
            rule,
        });
    }
    chosen
}
