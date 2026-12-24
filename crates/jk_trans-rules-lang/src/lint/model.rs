use std::collections::HashSet;

use super::*;

#[derive(Clone)]
pub struct Model<'v> {
    pub lo: i32,
    pub hi: i32,
    pub state: Vec<Bits>,
    pub universe: Rc<Universe<'v>>,
}

impl Model<'_> {
    pub fn base_at(&self, pos: i32) -> usize {
        (pos - self.lo) as usize * self.universe.classes.len()
    }

    pub fn members(&self, base: usize, column: Column) -> Vec<usize> {
        bits_members(&self.state[base + column.index()])
    }

    pub fn allows(&self, base: usize, column: Column, class: usize) -> bool {
        bits_has(&self.state[base + column.index()], class)
    }

    pub(super) fn describe(&self) -> String {
        let mut parts = Vec::new();
        for pos in self.lo..=self.hi {
            let base = self.base_at(pos);
            let presence = self.members(base, PRESENCE);
            if presence == [0] {
                parts.push(format!("[{pos}]absent"));
                continue;
            }
            let mut fields = Vec::new();
            for index in 1..self.universe.classes.len() {
                let column = Column::from_index(index);
                let members = self.members(base, column);
                let total = self.universe.classes[index].len();
                if members.len() == total || members.is_empty() {
                    continue;
                }
                let (rep, exact) = &self.universe.classes[index][members[0]];
                let text = match column {
                    Column::Dict(k) => format!("{}{}", if members[0] == 1 { "" } else { "!" }, self.universe.dict_names[k]),
                    Column::Cell(field) if field.is_flag() => format!("{}={}", field.name(), members[0] == 1),
                    Column::Cell(field) if *exact => format!("{}=\"{rep}\"", field.name()),
                    Column::Cell(field) if rep.is_empty() => format!("{}=<outside constants>", field.name()),
                    Column::Cell(field) => format!("{}=\"{rep}\"+ext", field.name()),
                    Column::Named => unreachable!("model columns have no unnamed dictionary column"),
                };
                fields.push(text);
            }
            if !fields.is_empty() || presence == [1] {
                parts.push(format!("[{pos}]{}", fields.join(" ")));
            }
        }
        parts.join(" ")
    }
}

struct RawTexts<'a> {
    extra: Vec<String>,
    classes: &'a [(String, bool)],
    allowed: Vec<usize>,
    tails: Vec<String>,
}

impl RawTexts<'_> {
    fn iter(&self) -> impl Iterator<Item = String> + '_ {
        let expanded = self.allowed.iter().flat_map(|&class| {
            let (rep, exact) = &self.classes[class];
            let tails = if *exact { &self.tails[..1] } else { &self.tails[..] };
            tails.iter().map(move |tail| format!("{rep}{tail}"))
        });
        self.extra.iter().cloned().chain(expanded)
    }
}

fn first_fitting(texts: impl Iterator<Item = String>, cap: usize, fits: impl Fn(&str) -> bool) -> Vec<String> {
    let mut kept: HashSet<String> = HashSet::new();
    texts.filter(|text| !kept.contains(text) && fits(text) && kept.insert(text.clone())).take(cap).collect()
}

pub(super) fn eval_opaque(field: Field, test: OpaqueTest, value: &str) -> bool {
    let view = test.view;
    match test.pred {
        PredicateIR::Contains { needles, .. } => view.slice(needles).iter().any(|&needle| value.contains(view.text(needle))),
        PredicateIR::Compare { values, .. } => view.slice(values).iter().any(|pat| {
            let text = view.text(pat.text);
            if field.compares_by_prefix() || pat.mode == CompareMode::Prefix {
                value.starts_with(text)
            } else if pat.mode == CompareMode::Suffix {
                value.ends_with(text)
            } else {
                value == text
            }
        }),
        PredicateIR::Class { key, mask, set, min, max, span } => {
            if key == TextKey::ConjType {
                return false;
            }
            let (min, max, set) = (min as usize, max.map_or(usize::MAX, |max| max as usize), view.text(set));
            match (span, set.is_empty()) {
                (None, true) => class_hit(value, mask, min, max),
                (None, false) => class_set_hit(value, mask, set, min, max),
                (Some(span), true) => class_span_hit(value, span.from, span.to, mask, min, max),
                (Some(span), false) => class_span_set_hit(value, span.from, span.to, mask, set, min, max),
            }
        }
        _ => false,
    }
}

impl<'v> Model<'v> {
    pub fn opaque_at(&self, base: usize, skip_unverifiable: bool) -> Result<(Groups<'v>, Vec<Cmp>), Unreal> {
        let mut groups: Groups<'v> = BTreeMap::new();
        let mut cmps: Vec<Cmp> = Vec::new();
        for (k, name) in self.universe.dict_names.iter().enumerate() {
            let value = match self.members(base, Column::Dict(k))[..] {
                [0] => false,
                [1] => true,
                _ => continue,
            };
            let unverifiable = match self.universe.dict_tests[k] {
                Some((TestField::Compare, OpaqueTest { pred: PredicateIR::Same(left, right), .. }))
                    if left.filters.len == 0 && right.filters.len == 0 && !left.key.is_reading_key() && !right.key.is_reading_key() =>
                {
                    cmps.push(Cmp { left, right, want: value });
                    continue;
                }
                Some((TestField::Compare, _)) => "cell comparison($s==$l) condition",
                Some((TestField::Lookup, _)) => LOOKUP_UNVERIFIABLE,
                Some((TestField::Cell(field), test)) => {
                    groups.entry(field).or_default().push((k, test, value));
                    continue;
                }
                None if name == ELONGATION_ATOM => ELONGATION_UNVERIFIABLE,
                None if name == VACANT_ATOM => VACANT_UNVERIFIABLE,
                None if name.starts_with("cmp:") => "cell comparison($s==$l) condition",
                None => LOOKUP_UNVERIFIABLE,
            };
            if !skip_unverifiable {
                return Err(Unreal::Unverifiable(unverifiable));
            }
        }
        Ok((groups, cmps))
    }

    pub(super) fn unrealizable(&self) -> Result<(), Unreal> {
        for pos in self.lo..=self.hi {
            let base = self.base_at(pos);
            if self.members(base, PRESENCE) == [0] {
                continue;
            }
            let (mut groups, cmps) = self.opaque_at(base, false)?;
            let constrained = |field: Field| self.members(base, Column::Cell(field)).len() != self.universe.classes[field.index()].len();
            let lemma_base_constrained = constrained(Field::LemmaBase) || groups.contains_key(&Field::LemmaBase);
            if !cmps.is_empty() || lemma_base_constrained || constrained(Field::Ni) || constrained(Field::EndsKanji) {
                let joint = take_joint_tests(&mut groups);
                if !self.realizable_joint(base, &joint, &cmps) {
                    let lits = (0..self.universe.dict_names.len())
                        .filter_map(|k| match self.members(base, Column::Dict(k))[..] {
                            [0] => Some((pos, k, false)),
                            [1] => Some((pos, k, true)),
                            _ => None,
                        })
                        .collect();
                    return Err(Unreal::Combination(lits));
                }
            }
            for (field, tests) in groups {
                let conds: Vec<(OpaqueTest<'v>, bool)> = tests.iter().map(|(_, test, value)| (*test, *value)).collect();
                if !self.realizable(base, field, &conds) {
                    return Err(Unreal::Combination(tests.iter().map(|(k, _, value)| (pos, *k, *value)).collect()));
                }
            }
        }
        Ok(())
    }

    pub fn text_fits(&self, base: usize, field: Field, tests: &[(OpaqueTest, bool)], text: &str) -> bool {
        self.universe.class_of(field, text).is_some_and(|class| self.allows(base, Column::Cell(field), class))
            && tests.iter().all(|(test, want)| eval_opaque(field, *test, text) == *want)
    }

    fn realizable_joint(&self, base: usize, tests: &JointTests, cmps: &[Cmp]) -> bool {
        self.joint_pool(base, tests, cmps, &JointSeeds::NONE).candidates().next().is_some()
    }

    pub fn joint_pool<'c>(&self, base: usize, tests: &JointTests, cmps: &'c [Cmp], seeds: &JointSeeds) -> JointPool<'c> {
        let cap: usize = if cmps.is_empty() { JOINT_CANDIDATE_CAP } else { JOINT_CANDIDATE_CAP_WITH_CMP };
        let tests_of = |field: Field| tests.get(&field).map(Vec::as_slice).unwrap_or(&[]);
        let allowed_is = self.members(base, Column::Cell(Field::Ni));
        let lb_fits = |lemma: &str| self.text_fits(base, Field::LemmaBase, tests_of(Field::LemmaBase), lemma_base_text(lemma));
        let surface_raw = self.raw_texts(base, Field::Surface, tests_of(Field::Surface), &seeded(seeds.surfaces, &["に"]));
        let lemma_raw = self.raw_texts(base, Field::Lemma, tests_of(Field::Lemma), &seeded(seeds.lemmas, &["だ"]));
        let base_raw = self.raw_texts(base, Field::LemmaBase, tests_of(Field::LemmaBase), &[]);
        let lemma_texts = || {
            let plain = seeds.plain.then(|| surface_raw.iter()).into_iter().flatten();
            plain.chain(lemma_raw.iter()).chain(base_raw.iter().flat_map(|lb| [format!("{lb}-あ"), lb]))
        };
        let surface_fits = |text: &str| self.text_fits(base, Field::Surface, tests_of(Field::Surface), text);
        let lemma_fits = |text: &str| self.text_fits(base, Field::Lemma, tests_of(Field::Lemma), text);
        let mut shared: Vec<String> = Vec::new();
        if !cmps.is_empty() {
            let fits_both = |text: &String| surface_fits(text) && lemma_fits(text) && lb_fits(text);
            shared.extend(surface_raw.iter().chain(lemma_texts()).filter(fits_both));
        }
        let lemmas = first_fitting(shared.iter().cloned().chain(lemma_texts()), cap, |text| lemma_fits(text) && lb_fits(text));
        let ends_fit = |text: &str| self.allows(base, Column::Cell(Field::EndsKanji), usize::from(ends_kanji(text)));
        let surfaces = first_fitting(shared.iter().cloned().chain(surface_raw.iter()), cap, |text| surface_fits(text) && ends_fit(text));
        let pos_raw = self.raw_texts_with(base, Field::Pos, tests_of(Field::Pos), &seeded(seeds.poses, &["助詞-格助詞", "助動詞"]), !seeds.plain);
        let poses = first_fitting(pos_raw.iter(), cap, |text| self.text_fits(base, Field::Pos, tests_of(Field::Pos), text));
        JointPool { lemmas, surfaces, poses, allowed_is, cmps }
    }

    pub(super) fn replayed_literals(&self) -> Vec<(i32, usize, bool)> {
        (self.lo..=self.hi)
            .flat_map(|pos| (0..self.universe.dict_names.len()).map(move |k| (pos, k)))
            .filter_map(|(pos, k)| match self.members(self.base_at(pos), Column::Dict(k))[..] {
                [0] => Some((pos, k, false)),
                [1] => Some((pos, k, true)),
                _ => None,
            })
            .collect()
    }

    pub(super) fn presence_literals(&self) -> Vec<(i32, bool)> {
        (self.lo..=self.hi)
            .filter_map(|pos| match self.members(self.base_at(pos), PRESENCE)[..] {
                [0] => Some((pos, false)),
                [1] => Some((pos, true)),
                _ => None,
            })
            .collect()
    }

    pub fn widened(&self, base: usize, fields: &[Field]) -> Model<'v> {
        let mut state = self.state.clone();
        for &field in fields {
            state[base + field.index()] = bits_full(self.universe.classes[field.index()].len());
        }
        Model { lo: self.lo, hi: self.hi, state, universe: self.universe.clone() }
    }

    pub fn fitting_texts(&self, base: usize, field: Field, tests: &[(OpaqueTest, bool)], seeds: &[&str], cap: usize) -> Vec<String> {
        let raw = self.raw_texts_with(base, field, tests, seeds, false);
        first_fitting(raw.iter(), cap, |text| self.text_fits(base, field, tests, text))
    }

    fn realizable(&self, base: usize, field: Field, tests: &[(OpaqueTest, bool)]) -> bool {
        self.raw_texts(base, field, tests, &[]).iter().any(|text| self.text_fits(base, field, tests, &text))
    }

    fn raw_texts(&self, base: usize, field: Field, tests: &[(OpaqueTest, bool)], extra: &[&str]) -> RawTexts<'_> {
        self.raw_texts_with(base, field, tests, extra, true)
    }

    fn raw_texts_with(&self, base: usize, field: Field, tests: &[(OpaqueTest, bool)], extra: &[&str], extended: bool) -> RawTexts<'_> {
        let mut lits: BTreeSet<String> = BTreeSet::new();
        let mut named: BTreeSet<String> = BTreeSet::new();
        for (test, _) in tests {
            let view = test.view;
            match test.pred {
                PredicateIR::Contains { needles, .. } => named.extend(view.slice(needles).iter().map(|&needle| view.text(needle).to_string())),
                PredicateIR::Compare { values, .. } => named.extend(view.slice(values).iter().map(|pat| view.text(pat.text).to_string())),
                PredicateIR::Class { set, .. } => lits.extend(view.text(set).chars().map(String::from)),
                _ => {}
            }
        }
        lits.extend(named.iter().cloned());
        let mut lits: Vec<String> = lits.into_iter().take(LITERAL_LIMIT).collect();
        let more: Vec<String> = named.into_iter().take(NAMED_LIMIT).filter(|text| !lits.contains(text)).collect();
        lits.extend(more);
        let mut tails: Vec<String> = vec![String::new()];
        if extended {
            tails.extend(lits.iter().cloned());
            for probe in PROBES {
                tails.extend((1..=3).map(|count| probe.to_string().repeat(count)));
            }
            for a in &lits {
                tails.extend(lits.iter().map(|b| format!("{a}{b}")));
                tails.extend(PROBES.iter().flat_map(|probe| [format!("{probe}{a}"), format!("{a}{probe}")]));
            }
        }
        RawTexts {
            extra: extra.iter().map(|text| text.to_string()).collect(),
            classes: &self.universe.classes[field.index()],
            allowed: self.members(base, Column::Cell(field)),
            tails,
        }
    }
}
