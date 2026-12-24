use super::*;

pub fn rewrite_walk_error(file: &str, stage: rs::Stage, failure: WalkError<'_>, common: &CommonIR) -> SyntaxError {
    let names = &failure.partial.names;
    match resolve_rewrite_with(file, stage, &failure.partial, common, ProvenanceMode::Skip, Coverage::Partial).map(|(ir, _)| ir) {
        Err(earlier) if earlier.line != WHOLE_FILE_LINE && names.position(&earlier) < names.position(&failure.error) => earlier,
        _ => failure.error,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ProvenanceMode {
    Skip,
    Collect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Coverage {
    Whole,
    Partial,
}

pub fn resolve_rewrite(file: &str, stage: rs::Stage, walk: &Walk, common: &CommonIR) -> Located<OwnedRewriteIR> {
    resolve_rewrite_with(file, stage, walk, common, ProvenanceMode::Skip, Coverage::Whole).map(|(ir, _)| ir)
}

pub fn resolve_rewrite_prov(file: &str, stage: rs::Stage, walk: &Walk, common: &CommonIR) -> Located<(OwnedRewriteIR, Provenance)> {
    resolve_rewrite_with(file, stage, walk, common, ProvenanceMode::Collect, Coverage::Whole)
}

fn file_items<'w>(walk: &'w Walk) -> impl Iterator<Item = &'w FileItem> {
    walk.items.iter().filter_map(|item| match item {
        WalkItem::File(file_item) => Some(*file_item),
        WalkItem::Rule(_) => None,
    })
}

fn collect_plan<'w>(walk: &'w Walk) -> (rs::band_order::StagePlan, Option<&'w cst::Site>) {
    let mut plan = rs::band_order::StagePlan::default();
    let mut stage_head = None;
    for item in file_items(walk) {
        match item {
            FileItem::Stage(head) => stage_head = stage_head.or(Some(&head.site)),
            FileItem::Mod(name, kind) => {
                let band = rs::band_order::Band { name: cst::band_name(&name.text).to_string(), selection: kind.selection() };
                plan.steps.push(match kind {
                    cst::ModKind::Stable => rs::band_order::Step::Stable(band),
                    cst::ModKind::Plain(_) => rs::band_order::Step::Band(band),
                });
            }
            FileItem::Rust(name) => plan.steps.push(rs::band_order::Step::Rust(name.text.clone())),
            FileItem::Guard(name) => plan.guards.push(name.text.clone()),
        }
    }
    (plan, stage_head)
}

fn check_band_names_unique(walk: &Walk) -> Located<()> {
    let mut seen = HashSet::new();
    for item in file_items(walk) {
        if let FileItem::Mod(name, _) = item
            && !seen.insert(cst::band_name(&name.text))
        {
            let message = format!("duplicate band name: {} (the band name of a path mod is its last segment and must be unique within a stage)", cst::band_name(&name.text));
            return Err(site_error(&walk.names, &name.site, message));
        }
    }
    Ok(())
}

pub fn stage_plan(file: &str, stage: rs::Stage, walk: &Walk) -> Located<rs::band_order::StagePlan> {
    check_band_names_unique(walk)?;
    let (plan, stage_head) = collect_plan(walk);
    let placed = |wanted: &str| plan.steps.iter().any(|step| matches!(step, rs::band_order::Step::Rust(name) if name == wanted));
    if let Some(missing) = stage.rust_step_names().iter().find(|name| !placed(name)) {
        let message = format!("the {} stage root file has no `rust {missing}` line: every Rust step is written once at its place in the execution order", stage.name());
        return Err(match stage_head {
            Some(site) => SyntaxError::new(walk.names.file_name(site.file), site.line, (site.column, site.len), message),
            None => SyntaxError::file_wide(file, message),
        });
    }
    Ok(plan)
}

fn marker_error(names: &SourceNames, node: &RewriteRuleInput) -> Option<SyntaxError> {
    node.id.text.strip_prefix('@')?;
    let file = names.file_name(SourceId(node.id.file));
    let span = (node.id.column, node.id.text.len());
    Some(SyntaxError::new(file, node.id.line, span, "order marker that cannot be used in this table").in_phase(Phase::Parse))
}

struct TableWalk<'a> {
    file: &'a str,
    stage: rs::Stage,
    registered: Vec<&'a str>,
    band: Option<usize>,
    pass: u32,
    joins_by_default: bool,
    last_band: Option<usize>,
    seen: HashMap<String, (String, String)>,
    bands_seen: HashSet<usize>,
    provenance: Vec<RuleProv>,
}

impl<'a> TableWalk<'a> {
    fn new(file: &'a str, stage: rs::Stage, registered: Vec<&'a str>) -> Self {
        TableWalk {
            file,
            stage,
            registered,
            band: None,
            pass: 0,
            joins_by_default: false,
            last_band: None,
            seen: HashMap::new(),
            bands_seen: HashSet::new(),
            provenance: Vec::new(),
        }
    }

    fn visit<'t>(&mut self, resolver: &mut Resolver<'_, 't, '_>, names: &SourceNames, item: &WalkItem<'t>) -> Located<()> {
        match item {
            WalkItem::File(FileItem::Stage(head)) => {
                if head.text != self.stage.name() {
                    let message = format!("stage is not {}: {}", self.stage.name(), head.text);
                    let site = &head.site;
                    return Err(SyntaxError::new(names.file_name(site.file), site.line, (site.column, site.len), message));
                }
                self.joins_by_default = matches!(head.text.as_str(), "grammar" | "branch");
            }
            WalkItem::File(FileItem::Mod(name, _)) => {
                self.band = Some(self.registered.iter().position(|band| *band == cst::band_name(&name.text)).expect("band start markers are in the execution order"));
            }
            WalkItem::File(FileItem::Rust(_) | FileItem::Guard(_)) => {}
            WalkItem::Rule(node) => self.place_block(resolver, names, node)?,
        }
        Ok(())
    }

    fn register(&mut self, names: &SourceNames, node: &RewriteRuleInput, row_id: &str, expanded: bool) -> Result<(), SyntaxError> {
        let (head_name, head_line) = (names.file_name(SourceId(node.id.file)), node.line);
        let head_place = if head_name == self.file { format!("line {head_line}") } else { format!("{head_name} line {head_line}") };
        let origin = if expanded { format!(" (pattern alternative expansion of rule `{}`)", node.id.text) } else { String::new() };
        match self.seen.insert(row_id.to_string(), (head_place, origin.clone())) {
            Some((first_place, first_origin)) => {
                let message = format!("duplicate rule id: {row_id}{origin} — the earlier declaration is {first_place}{first_origin}");
                Err(cell_error(names, CellSpan::from(&node.id), message))
            }
            None => Ok(()),
        }
    }

    fn place_block<'t>(&mut self, resolver: &mut Resolver<'_, 't, '_>, names: &SourceNames, node: &'t RewriteRuleInput) -> Located<()> {
        if node.id.file == 0 {
            return Err(cell_error(names, CellSpan::from(&node.id), "the root file cannot have a rewrite block (put blocks in the band mod's file)"));
        }
        let rows = match resolver.block_rows(node) {
            Ok(rows) => rows,
            Err(error) => {
                if let Some(row_id) = &resolver.fail_id {
                    self.register(names, node, row_id, false)?;
                }
                return Err(if error.phase >= Phase::Parse { marker_error(names, node).unwrap_or(error) } else { error });
            }
        };
        let expanded = rows.len() > 1 || resolver.builder.ir.view().text(rows[0].id) != node.id.text;
        let mut block_prov = std::mem::take(&mut resolver.block_prov).into_iter();
        for (index, rule) in rows.into_iter().enumerate() {
            self.place_row(resolver, names, node, (index, expanded), rule)?;
            if let Some(prov) = block_prov.next() {
                self.provenance.push(prov);
            }
        }
        Ok(())
    }

    fn place_row<'t>(&mut self, resolver: &mut Resolver<'_, 't, '_>, names: &SourceNames, node: &'t RewriteRuleInput, (index, expanded): (usize, bool), mut rule: ir::RuleIR) -> Located<()> {
        let row_id = resolver.builder.ir.view().text(rule.id).to_string();
        self.register(names, node, &row_id, expanded)?;
        if let Some(error) = marker_error(names, node) {
            return Err(error);
        }
        rule.join = node.join.is_some() || (self.joins_by_default && index > 0);
        let current = self.band.expect("blocks of a non-root file come only after the band start marker");
        rule.band = u32::try_from(current).unwrap_or(u32::MAX);
        if self.stage != rs::Stage::Lexical && rule.join && (self.stage == rs::Stage::Analysis || self.last_band != Some(current)) {
            return Err(resolver.whole_piece(CellSpan::from(node.join.as_ref().unwrap_or(&node.id)), "join", "join is used only in grammar tables when there is an earlier block of the same band"));
        }
        self.last_band = Some(rule.band as usize);
        self.bands_seen.insert(rule.band as usize);
        if !rule.join {
            self.pass += 1;
        }
        rule.pass = self.pass;
        rule.source_order = u32::try_from(resolver.builder.ir.rules.len()).unwrap_or(u32::MAX);
        resolver.builder.ir.push(rule);
        Ok(())
    }

    fn check_bands_filled(&self, walk: &Walk, coverage: Coverage) -> Located<()> {
        let first_empty = self.registered.iter().enumerate().find(|(index, _)| !self.bands_seen.contains(index)).map(|(_, name)| name);
        if let (Coverage::Whole, Some(empty)) = (coverage, first_empty) {
            let band_start = file_items(walk).find_map(|item| match item {
                FileItem::Mod(name, _) if cst::band_name(&name.text) == *empty => Some(&name.site),
                _ => None,
            });
            let message = format!("band `{empty}` of stage {} has no table row (its mod file has no block)", self.stage.name());
            return Err(match band_start {
                Some(site) => site_error(&walk.names, site, message),
                None => SyntaxError::file_wide(self.file, message),
            }
            );
        }
        Ok(())
    }
}

fn resolve_rewrite_with(
    file: &str,
    stage: rs::Stage,
    walk: &Walk,
    common: &CommonIR,
    want_prov: ProvenanceMode,
    coverage: Coverage,
) -> Located<(OwnedRewriteIR, Provenance)> {
    let plan = match coverage {
        Coverage::Whole => stage_plan(file, stage, walk)?,
        Coverage::Partial => collect_plan(walk).0,
    };
    crate::anchor::check_frequency_table()?;
    let lists = to_lists(common).with_guards(&plan.guards);
    let bump = Bump::new();
    let store = Store::new(&bump);
    let builder = Builder::new();
    let mut resolver = Resolver { file, names: &walk.names, store, lists, stage, builder, pending: None, block_prov: Vec::new(), want_prov, fail_id: None };
    let mut table = TableWalk::new(file, stage, plan.bands().iter().map(|band| band.name.as_str()).collect());
    for item in &walk.items {
        table.visit(&mut resolver, &walk.names, item)?;
    }
    let rows = resolver.builder.ir.rules.len();
    if u16::try_from(rows).is_err() {
        return Err(SyntaxError::file_wide(file, format!("number of rows exceeds u16: {rows}")));
    }
    table.check_bands_filled(walk, coverage)?;
    Ok((resolver.builder.ir, Provenance { rules: table.provenance }))
}
