use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use super::*;

type Landing = Option<(usize, bool)>;

enum TailRead {
    Pass,
    Read(Landing),
}

struct TailProbe<'a> {
    tokens: &'a [Token],
    at: usize,
    index: usize,
    end: usize,
    raw_surface: &'a str,
    copula_surface: Option<String>,
    last_resort: bool,
    late: bool,
    after: After,
}

impl TailProbe<'_> {
    fn surface(&self) -> &str {
        self.copula_surface.as_deref().unwrap_or(self.raw_surface)
    }

    fn landing(&self) -> Landing {
        Some((self.end, self.last_resort))
    }
}

struct HostQuery<'a> {
    tokens: &'a [Token],
    nodes: &'a [PlanNode],
    at: usize,
    last_resort: bool,
    late: bool,
    row: detached_tail::Tail,
    stutter: Option<usize>,
}

struct HostPick {
    host: TailHost,
    stutter: Option<usize>,
    gap_only: bool,
    attached: bool,
}

impl HostPick {
    fn plain(host: TailHost) -> HostPick {
        HostPick { host, stutter: None, gap_only: false, attached: false }
    }
}

struct TailSpot<'p> {
    probe: &'p TailProbe<'p>,
    row: detached_tail::Tail,
    host: TailHost,
    stutter: Option<usize>,
    gap_only: bool,
    attached: bool,
    host_adnominal: Option<usize>,
    adverb_host: Option<usize>,
    noun_like: Option<String>,
    copula_forms: Option<(&'static str, &'static str)>,
    extended: Option<String>,
    text: String,
}

type EntryStage = fn(&mut TransferPlanner<'_>, &TailProbe<'_>) -> TailRead;
type HostPicker = fn(&HostQuery<'_>) -> Option<HostPick>;
type SpotStage = fn(&mut TransferPlanner<'_>, &mut TailSpot<'_>) -> TailRead;

static ENTRY_STAGES: [(&str, EntryStage); 3] = [
    ("nominalizer", try_nominalizer),
    ("aru_after_copula_te", try_aru_after_copula_te),
    ("reading_guard", try_reading_guard),
];

static HOST_PICKERS: [(&str, HostPicker); 5] = [
    ("stutter_line", pick_stutter_line),
    ("nearest", pick_nearest),
    ("closing", pick_closing),
    ("gap_noun", pick_gap_noun),
    ("adjacent", pick_adjacent),
];

static SPOT_STAGES: [(&str, SpotStage); 11] = [
    ("desuka_after_janai", try_desuka_after_janai),
    ("relation_row", try_relation_row),
    ("nominalizer_host", try_nominalizer_host),
    ("nano_before_ni", try_nano_before_ni),
    ("attached_josa", try_attached_josa),
    ("na_neighbours", try_na_neighbours),
    ("na_copula_host", try_na_copula_host),
    ("extended", settle_extended),
    ("copula_forms", try_copula_forms),
    ("text", try_text),
    ("gap_only", try_gap_only),
];

impl TransferPlanner<'_> {
    pub(super) fn polite_tail_for(
        &mut self,
        tokens: &[Token],
        at: usize,
        index: usize,
        (last_resort, copula, late): (bool, bool, bool),
        end: usize,
        surface: &str,
    ) -> Landing {
        let after = self.tail_after(tokens, end);
        let copula_surface = if copula { detached_tail::copula_surface(surface) } else { None };
        let probe = TailProbe {
            tokens,
            at,
            index,
            end,
            raw_surface: surface,
            copula_surface,
            last_resort,
            late,
            after,
        };
        for (_, stage) in ENTRY_STAGES.iter() {
            if let TailRead::Read(landing) = stage(self, &probe) {
                return landing;
            }
        }
        let boundary = probe.after.boundary;
        let row = detached_tail::find(probe.surface(), boundary, probe.after.adnominal, late)?
            .in_style(self.options.polite, probe.after.question_follows);
        if let TailRead::Read(landing) = self.try_adjacent_question(&probe) {
            return landing;
        }
        let pick = self.pick_host(&probe, row)?;
        let mut spot = TailSpot {
            probe: &probe,
            row,
            host: pick.host,
            stutter: pick.stutter,
            gap_only: pick.gap_only,
            attached: pick.attached,
            host_adnominal: None,
            adverb_host: None,
            noun_like: None,
            copula_forms: None,
            extended: None,
            text: String::new(),
        };
        for (_, stage) in SPOT_STAGES.iter() {
            if let TailRead::Read(landing) = stage(self, &mut spot) {
                return landing;
            }
        }
        self.finish_tail(&spot)
    }

    pub(super) fn late_tail_is_hosted(
        &self,
        tokens: &[Token],
        at: usize,
        index: usize,
        end: usize,
        surface: &str,
    ) -> bool {
        let after = self.tail_after(tokens, end);
        let Some(row) = detached_tail::find(surface, after.boundary, after.adnominal, true) else {
            return false;
        };
        let row = row.in_style(self.options.polite, after.question_follows);
        let probe = TailProbe {
            tokens,
            at,
            index,
            end,
            raw_surface: surface,
            copula_surface: None,
            last_resort: false,
            late: true,
            after,
        };
        semantic_class::has(surface, SemClass::DesuKaSurface) || self.pick_host(&probe, row).is_some()
    }

    fn read_nominalizer(&mut self, probe: &TailProbe<'_>, base: &str) -> Landing {
        let after = &probe.after;
        if probe.late || !probe.last_resort || (!after.boundary && base != "だった") {
            return None;
        }
        let tail = detached_tail::find(base, after.boundary, after.adnominal, false)?;
        self.adnominalize_host_before(probe.tokens, probe.at);
        let kind = PlanNodeKind::word(format!("거{}", tail.without));
        self.put(probe.at, probe.index, probe.end, kind);
        Some((probe.end, true))
    }

    fn try_adjacent_question(&mut self, probe: &TailProbe<'_>) -> TailRead {
        let surface = probe.surface();
        let asks_adjacent = !probe.last_resort
            && semantic_class::has(surface, SemClass::DesuKaSurface)
            && adjacent_question_host(probe.tokens, &self.state.nodes, probe.at, probe.index)
                .is_some();
        if !asks_adjacent {
            return TailRead::Pass;
        }
        let question = question_mark_next(probe.tokens, probe.end);
        let (with_coda, without_coda) = match (surface, question) {
            ("ですか", true) => ("이에요", "예요"),
            ("ですか", false) => ("인가요", "인가요"),
            _ => ("일까요", "일까요"),
        };
        let kind = PlanNodeKind::QuotedJosa { with_coda, without_coda };
        self.put(probe.at, probe.index, probe.end, kind);
        TailRead::Read(Some((probe.end, false)))
    }

    fn pick_host(&self, probe: &TailProbe<'_>, row: detached_tail::Tail) -> Option<HostPick> {
        let nodes = &self.state.nodes[..];
        let stutter = stutter_start_before(probe.tokens, nodes, probe.at);
        let query = HostQuery {
            tokens: probe.tokens,
            nodes,
            at: probe.at,
            last_resort: probe.last_resort,
            late: probe.late,
            row,
            stutter,
        };
        HOST_PICKERS.iter().find_map(|(_, pick)| pick(&query))
    }

    fn read_relation(&mut self, spot: &TailSpot<'_>, keyword: &str) -> Landing {
        let probe = spot.probe;
        let on_connective = probe.tokens[probe.index].is(pos::CONJUNCTIVE_PARTICLE);
        if !matches!(spot.host, TailHost::Predicate) || !on_connective {
            return None;
        }
        let host_at = self.adnominalizable_host(probe.tokens, probe.at, true)?;
        let ending = fallback_tail::named_ending(keyword, probe.after.boundary)?;
        if let PlanNodeKind::Predicate(chain) = self.state.nodes[host_at].kind_mut() {
            chain.inflection.replace_ending(ending);
        }
        self.put(probe.at, probe.index, probe.end, PlanNodeKind::Layout(String::new()));
        probe.landing()
    }

    fn finish_tail(&mut self, spot: &TailSpot<'_>) -> Landing {
        let probe = spot.probe;
        if let Some(stutter_at) = spot.stutter {
            self.state.nodes[stutter_at].set_kind(PlanNodeKind::word("그"));
        }
        if let Some(host_at) = spot.adverb_host
            && let Some((_, host_end)) = occupied_span(&self.state.nodes[host_at])
        {
            let replacement = match probe.tokens[host_end - 1].surface.as_ref() {
                "そう" => "그래",
                "こう" => "이래",
                _ => "저래",
            };
            self.state.nodes[host_at].set_kind(PlanNodeKind::word(replacement));
        }
        if let Some(host_at) = spot.host_adnominal.filter(|_| spot.text == spot.row.pred) {
            self.make_host_adnominal(host_at);
        }
        self.put(probe.at, probe.index, probe.end, PlanNodeKind::word(&spot.text));
        probe.landing()
    }
}

fn try_nominalizer(planner: &mut TransferPlanner<'_>, probe: &TailProbe<'_>) -> TailRead {
    match detached_tail::nominalizer_base(probe.raw_surface) {
        Some(base) => TailRead::Read(planner.read_nominalizer(probe, base)),
        None => TailRead::Pass,
    }
}

fn try_aru_after_copula_te(_: &mut TransferPlanner<'_>, probe: &TailProbe<'_>) -> TailRead {
    match followed_by_aru_after_copula_te(probe.tokens, probe.end) {
        true => TailRead::Read(None),
        false => TailRead::Pass,
    }
}

fn try_reading_guard(_: &mut TransferPlanner<'_>, probe: &TailProbe<'_>) -> TailRead {
    let on_nominalizer = probe.tokens[probe.index].is(pos::NOMINALIZING_PARTICLE);
    let nominalizer_blocked = probe.copula_surface.is_some()
        && (!on_nominalizer || probe.after.question_follows);
    let surface = probe.raw_surface;
    let explanation_blocked = probe.copula_surface.is_none()
        && (surface.starts_with("なん") || surface.starts_with("なの"))
        && !probe.tokens[probe.index].is_da_aux();
    match nominalizer_blocked || explanation_blocked {
        true => TailRead::Read(None),
        false => TailRead::Pass,
    }
}

fn pick_stutter_line(query: &HostQuery<'_>) -> Option<HostPick> {
    let line_start = HostPick::plain(TailHost::LineStart);
    query.stutter.map(|_| HostPick { stutter: query.stutter, ..line_start })
}

fn pick_nearest(query: &HostQuery<'_>) -> Option<HostPick> {
    let crosses_dash = query.late && query.row.has_flag(DetachedFlag::Dash);
    let scan = HostScan { dash: query.last_resort || crosses_dash, ..HostScan::default() };
    tail_host(query.tokens, query.nodes, query.at, scan).map(HostPick::plain)
}

fn pick_closing(query: &HostQuery<'_>) -> Option<HostPick> {
    if query.last_resort || !query.row.has_host(DetachedHost::Any) {
        return None;
    }
    let scan = HostScan { closing: true, ..HostScan::default() };
    tail_host(query.tokens, query.nodes, query.at, scan).map(HostPick::plain)
}

fn pick_gap_noun(query: &HostQuery<'_>) -> Option<HostPick> {
    if !query.last_resort {
        return None;
    }
    let korean = gap_noun_host(query.tokens, query.nodes, query.at)?;
    Some(HostPick { gap_only: true, ..HostPick::plain(TailHost::Noun(korean)) })
}

fn pick_adjacent(query: &HostQuery<'_>) -> Option<HostPick> {
    if !query.last_resort {
        return None;
    }
    let scan = HostScan { dash: true, adjacent: true, ..HostScan::default() };
    let host = tail_host(query.tokens, query.nodes, query.at, scan)?;
    let usable = match &host {
        TailHost::Noun(korean) => !korean.ends_with('다'),
        TailHost::Start | TailHost::LineStart => true,
        _ => false,
    };
    let at = query.at;
    let attached = matches!(host, TailHost::Noun(_))
        && at > 0
        && !query.nodes[at - 1].kind().is_blank_or_punct();
    usable.then(|| HostPick { attached, ..HostPick::plain(host) })
}

fn try_desuka_after_janai(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    let probe = spot.probe;
    let blocked = probe.surface() == "ですか"
        && host_ends_with_janai(probe.tokens, &planner.state.nodes, probe.at);
    match blocked {
        true => TailRead::Read(None),
        false => TailRead::Pass,
    }
}

fn try_relation_row(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    match spot.row.relation() {
        Some(relation) => TailRead::Read(planner.read_relation(spot, relation.keyword())),
        None => TailRead::Pass,
    }
}

fn try_nominalizer_host(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    let probe = spot.probe;
    let nominalizer_reading = probe.copula_surface.is_some();
    let wants_host = nominalizer_reading || starts_with_explanation_noun(spot.row.pred);
    spot.host_adnominal = match spot.host {
        TailHost::Predicate if wants_host => {
            planner.adnominalizable_host(probe.tokens, probe.at, !nominalizer_reading)
        }
        _ => None,
    };
    let nodes = &planner.state.nodes[..];
    let host_blocked = |host_at: Option<usize>| {
        host_at.is_none()
            || adverb_host_index(probe.tokens, nodes, probe.at).is_some()
            || host_follows_copula_stem(probe.tokens, nodes, host_at.unwrap_or_default())
    };
    match nominalizer_reading && host_blocked(spot.host_adnominal) {
        true => TailRead::Read(None),
        false => TailRead::Pass,
    }
}

fn try_nano_before_ni(_: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    match spot.probe.surface() == "なの" && spot.probe.after.ni_follows {
        true => TailRead::Read(None),
        false => TailRead::Pass,
    }
}

fn try_attached_josa(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    let probe = spot.probe;
    if !spot.attached || probe.surface().starts_with("ちゃいまし") {
        return TailRead::Pass;
    }
    let row = &spot.row;
    let forms = row.has_flag(DetachedFlag::Attach).then_some((row.with, row.without));
    let Some((with_coda, without_coda)) = forms else {
        return TailRead::Read(None);
    };
    let kind = PlanNodeKind::QuotedJosa { with_coda, without_coda };
    planner.put(probe.at, probe.index, probe.end, kind);
    TailRead::Read(probe.landing())
}

fn glued_after_unknown_word(tokens: &[Token], nodes: &[PlanNode], at: usize) -> bool {
    host_node_index(nodes, at).is_some_and(|host_at| {
        host_at > 0
            && nodes[host_at - 1].is_unknown_word()
            && !surface_of(tokens, &nodes[host_at - 1]).is_some_and(|s| s.starts_with(['っ', 'ッ', 'ー']))
            && occupied_span(&nodes[host_at - 1]).map(|(_, e)| e)
                == occupied_span(&nodes[host_at]).map(|(s, _)| s)
    })
}

fn kana_tail_or_unknown_before(tokens: &[Token], nodes: &[PlanNode], at: usize) -> bool {
    nodes[..at]
        .iter()
        .rev()
        .find(|node| {
            !node.kind().is_blank_or_punct()
                && !surface_of(tokens, node).is_some_and(|s| s.starts_with(['っ', 'ッ', 'ー']))
        })
        .is_some_and(|node| node.tag() == NodeTag::KanaTail || node.is_unknown_word())
}

fn transliterated_noun_host(nodes: &[PlanNode], at: usize) -> bool {
    host_node_index(nodes, at).is_some_and(|host_at| {
        let tag = nodes[host_at].tag();
        matches!(tag, NodeTag::KanaTransliterate | NodeTag::Unknown) || tag.is_stutter()
    })
}

fn try_na_neighbours(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    let probe = spot.probe;
    let nodes = &planner.state.nodes[..];
    let starts_na = probe.surface().starts_with("な");
    spot.adverb_host =
        adverb_host_index(probe.tokens, nodes, probe.at).filter(|_| starts_na);
    let noun_host = matches!(spot.host, TailHost::Noun(_));
    let blocked = starts_na
        && (glued_after_unknown_word(probe.tokens, nodes, probe.at)
            || kana_tail_or_unknown_before(probe.tokens, nodes, probe.at)
            || (noun_host && transliterated_noun_host(nodes, probe.at)));
    match blocked {
        true => TailRead::Read(None),
        false => TailRead::Pass,
    }
}

fn try_na_copula_host(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    let probe = spot.probe;
    let on_predicate = matches!(spot.host, TailHost::Predicate | TailHost::AdjectiveNoun);
    if !probe.surface().starts_with("な") || spot.adverb_host.is_some() || !on_predicate {
        return TailRead::Pass;
    }
    let nodes = &planner.state.nodes[..];
    let Some(host_at) = host_node_index(nodes, probe.at) else {
        return TailRead::Read(None);
    };
    if matches!(nodes[host_at].kind(), PlanNodeKind::Predicate(_)) {
        return TailRead::Pass;
    }
    let tag = nodes[host_at].tag();
    if !matches!(tag, NodeTag::ChainNominal | NodeTag::ChainAdverbial | NodeTag::Word) {
        return TailRead::Read(None);
    }
    let readable = !matches!(spot.host, TailHost::AdjectiveNoun)
        && matches!(nodes[host_at].kind(), PlanNodeKind::Word { .. } | PlanNodeKind::Nominal(_))
        && korean_before_marks(nodes, probe.at).is_some_and(|(found, _)| found == host_at);
    if readable {
        spot.noun_like = korean_before_marks(nodes, probe.at).map(|(_, korean)| korean);
    } else {
        spot.copula_forms = Some((spot.row.with, spot.row.without));
    }
    TailRead::Pass
}

fn extended_text(spot: &TailSpot<'_>, nodes: &[PlanNode]) -> Option<String> {
    let probe = spot.probe;
    let row = &spot.row;
    let surface = probe.surface();
    let on_predicate = matches!(spot.host, TailHost::Predicate | TailHost::AdjectiveNoun);
    if !on_predicate || !row.has_host(DetachedHost::Pred) {
        return None;
    }
    if spot.adverb_host.is_some() && semantic_class::has(surface, SemClass::NanoDesuNeSurface) {
        return Some(if surface == "なのね" { "구나" } else { "군요" }.to_owned());
    }
    if let Some(korean) = &spot.noun_like {
        return Some(row.josa(korean));
    }
    if spot.copula_forms.is_some() {
        return None;
    }
    let plain_after_particle = starts_with_explanation_noun(row.pred)
        && spot.host_adnominal.is_none()
        && !row.plain.is_empty()
        && host_ends_with_particle(probe.tokens, nodes, probe.at);
    Some(if plain_after_particle { row.plain } else { row.pred }.to_owned())
}

fn settle_extended(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    spot.extended = extended_text(spot, &planner.state.nodes);
    TailRead::Pass
}

fn try_copula_forms(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    let Some(forms) = spot.copula_forms else {
        return TailRead::Pass;
    };
    let probe = spot.probe;
    let kind = noun_like_copula(&planner.state.nodes, probe.at, forms);
    planner.put(probe.at, probe.index, probe.end, kind);
    TailRead::Read(probe.landing())
}

fn try_text(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    let probe = spot.probe;
    let nodes = &planner.state.nodes[..];
    let predicate_host = host_node_index(nodes, probe.at)
        .is_some_and(|host_at| matches!(nodes[host_at].kind(), PlanNodeKind::Predicate(_)));
    let stutter_line = spot.stutter.is_some() && matches!(spot.host, TailHost::LineStart);
    let surface = probe.surface();
    let text = tail_text(
        &spot.row,
        surface,
        &spot.host,
        spot.extended.take(),
        probe.last_resort,
        predicate_host,
        stutter_line,
    );
    spot.text = match text {
        Some(text) => text,
        None if surface == "から" && host_ends_with_copula(probe.tokens, nodes, probe.at) => {
            "니까".to_owned()
        }
        None => return TailRead::Read(None),
    };
    TailRead::Pass
}

fn try_gap_only(planner: &mut TransferPlanner<'_>, spot: &mut TailSpot<'_>) -> TailRead {
    if !spot.gap_only {
        return TailRead::Pass;
    }
    let probe = spot.probe;
    let row = &spot.row;
    let gap_fits = row.has_flag(DetachedFlag::Gap)
        && probe.after.boundary
        && !probe.surface().ends_with('か');
    let Some((with_coda, without_coda)) = gap_fits.then_some((row.with, row.without)) else {
        return TailRead::Read(None);
    };
    for node in planner.state.nodes[..probe.at].iter_mut().rev() {
        if node.kind().is_blank() {
            node.set_kind(PlanNodeKind::Layout(String::new()));
        } else {
            break;
        }
    }
    let kind = PlanNodeKind::QuotedJosa { with_coda, without_coda };
    planner.put(probe.at, probe.index, probe.end, kind);
    TailRead::Read(probe.landing())
}
