use super::{Source, set};
use crate::{EngineChoice, EngineSettings, ExternalEngine, TASKS};
use std::collections::BTreeMap;
use toml_edit::{
    Array, ArrayOfTables, InlineTable, Item, Table,
    visit_mut::{self, VisitMut},
};

impl Source<'_> {
    pub(super) fn load_engines(&self, settings: &mut EngineSettings) -> Result<(), String> {
        for task in TASKS {
            let mut choice = EngineChoice {
                engine: settings.name.clone(),
                profile: settings.profile.clone(),
                ..EngineChoice::default()
            };
            let section = task.section();
            self.read(section, "engine", &mut choice.engine)?;
            self.read(section, "profile", &mut choice.profile)?;
            self.read(section, "threads", &mut choice.threads)?;
            self.read(section, "hash_mb", &mut choice.hash_mb)?;
            self.read(section, "multipv", &mut choice.multipv)?;
            self.read(section, "depth", &mut choice.depth)?;
            self.read(section, "ms", &mut choice.ms)?;
            *settings.choice_mut(task) = choice;
        }

        settings.external.clear();
        let Some(list) = self.section("engine.external") else {
            return Ok(());
        };
        if !list.is_array_of_tables() && !list.is_array() {
            return Err(self.error(list, "expected [[engine.external]] array of tables"));
        }
        while let Some(entry) = list.get(settings.external.len()) {
            let index = settings.external.len();
            if !entry.is_table_like() {
                return Err(self.error(entry, &format!("expected engine.external[{index}] table")));
            }
            let required = |field: &str| {
                let item = entry.get(field);
                item.and_then(Item::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        self.error(
                            item.unwrap_or(entry),
                            &format!("engine.external[{index}].{field}: expected a string"),
                        )
                    })
            };
            settings.external.push(ExternalEngine {
                id: required("id")?,
                name: required("name")?,
                path: required("path")?,
                sha256: required("sha256")?,
            });
        }
        Ok(())
    }
}

fn new_table(inline: bool) -> Item {
    if inline {
        toml_edit::value(InlineTable::new())
    } else {
        toml_edit::table()
    }
}

pub(super) fn write(root: &mut Item, settings: &EngineSettings) {
    let inline = root.is_inline_table();
    for task in TASKS {
        let choice = settings.choice(task);
        let table = root[task.key()].or_insert(new_table(inline));
        // Avoid freezing inherited values just because an unrelated preference
        // was saved. An explicit override equal to a default remains explicit.
        for (field, value, default) in [
            ("engine", &choice.engine, &settings.name),
            ("profile", &choice.profile, &settings.profile),
        ] {
            if value != default || table.get(field).is_some() {
                set(&mut table[field], value.as_str());
            }
        }
        for (field, value) in [
            ("threads", choice.threads),
            ("hash_mb", choice.hash_mb),
            ("multipv", choice.multipv),
            ("depth", choice.depth),
            ("ms", choice.ms),
        ] {
            set(&mut table[field], i64::from(value));
        }
    }
    if !settings.external.is_empty() || root.get("external").is_some() {
        write_external(&mut root["external"], inline, &settings.external);
    }
}

// Parsed TOML headers carry a global document position. When reordering or
// removing engines, keep any extension tables with the correct engine.
struct GroupHeaders;
impl VisitMut for GroupHeaders {
    fn visit_table_mut(&mut self, table: &mut Table) {
        table.set_position(None);
        visit_mut::visit_table_mut(self, table);
    }
}

fn write_external(list: &mut Item, inline: bool, external: &[ExternalEngine]) {
    // Match by stable id, never by ordinal. Comments and unknown fields follow
    // their engine even when an earlier binding disappears.
    let mut existing = (0usize..)
        .map_while(|i| list.get(i))
        .filter_map(|item| Some((item.get("id")?.as_str()?.to_owned(), item.clone())))
        .collect::<BTreeMap<_, _>>();
    if let Some(array) = list.as_array_mut() {
        array.clear();
    } else if inline {
        *list = toml_edit::value(Array::new());
    } else {
        *list = Item::ArrayOfTables(ArrayOfTables::new());
    }

    for engine in external {
        let mut row = existing
            .remove(&engine.id)
            .unwrap_or_else(|| new_table(list.is_array()));
        for (field, value) in [
            ("id", &engine.id),
            ("name", &engine.name),
            ("path", &engine.path),
            ("sha256", &engine.sha256),
        ] {
            set(&mut row[field], value.as_str());
        }
        match (&mut *list, row) {
            (Item::ArrayOfTables(array), Item::Table(mut table)) => {
                GroupHeaders.visit_table_mut(&mut table);
                array.push(table);
            }
            (Item::Value(toml_edit::Value::Array(array)), Item::Value(value)) => {
                array.push_formatted(value);
            }
            _ => unreachable!("validated engine.external rows use a single table format"),
        }
    }
}
