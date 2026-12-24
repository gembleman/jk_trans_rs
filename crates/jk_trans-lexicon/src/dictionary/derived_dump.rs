use super::Dictionary;
use super::phrase_trie::KanaNameVerdict;

const GAP_TABLE_PREFIX: &str = "gap.";
const FIELD_SEPARATOR: char = '\t';
const SURFACE_LIST_SEPARATOR: &str = ",";
const PIN_TABLE: &str = "pin";
const PERSON_TABLE: &str = "person";
const PLACE_TABLE: &str = "place";
const KANA_PIN_TABLE: &str = "kana_pin";
const KANA_CONFLICT_TABLE: &str = "kana_conflict";

#[derive(Clone, Copy, Debug)]
enum DumpScope {
    Main,
    Gap,
}

impl DumpScope {
    fn table_prefix(self) -> &'static str {
        match self {
            Self::Main => "",
            Self::Gap => GAP_TABLE_PREFIX,
        }
    }
}

fn derived_line(scope: DumpScope, table: &str, fields: &[&str]) -> String {
    let mut line = format!("{}{table}", scope.table_prefix());
    for field in fields {
        line.push(FIELD_SEPARATOR);
        line.push_str(field);
    }
    line
}

impl Dictionary {
    pub fn derived_dump(&self) -> String {
        let mut lines = Vec::new();
        self.collect_derived_lines(DumpScope::Main, &mut lines);
        if let Some(gap) = self.gap.as_deref() {
            gap.collect_derived_lines(DumpScope::Gap, &mut lines);
        }
        lines.sort();
        let mut text = String::new();
        for line in &lines {
            text.push_str(line);
            text.push('\n');
        }
        text
    }

    fn collect_derived_lines(&self, scope: DumpScope, lines: &mut Vec<String>) {
        self.pinned_phrases.for_each_surface(|surface, kind| {
            lines.push(derived_line(scope, PIN_TABLE, &[kind.label(), surface]));
        });
        for surface in &self.person_phrases {
            lines.push(derived_line(scope, PERSON_TABLE, &[surface]));
        }
        for surface in &self.place_phrases {
            lines.push(derived_line(scope, PLACE_TABLE, &[surface]));
        }
        self.pinned_phrases.for_each_kana_name_group(
            |surface| self.load_time_phrase_gloss(surface),
            |group| {
                let key: String = group.key.iter().collect();
                let line = match group.verdict {
                    KanaNameVerdict::Pinned => {
                        derived_line(scope, KANA_PIN_TABLE, &[&key, group.pin_surface()])
                    }
                    KanaNameVerdict::Conflict => {
                        let surfaces = group.surfaces.join(SURFACE_LIST_SEPARATOR);
                        derived_line(scope, KANA_CONFLICT_TABLE, &[&key, &surfaces])
                    }
                };
                lines.push(line);
            },
        );
    }
}
