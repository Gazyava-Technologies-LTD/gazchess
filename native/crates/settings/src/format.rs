use crate::{DEFAULT_BINDINGS, Preferences};
use std::path::Path;
use toml_edit::{Document, DocumentMut, Item, Value};

const VERSION: i64 = 1;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Settings,
    Keybinds,
    Exchange,
}

pub(crate) struct Source<'a> {
    path: &'a Path,
    doc: Document<&'a str>,
}

fn diagnostic(
    path: &Path,
    text: &str,
    span: Option<std::ops::Range<usize>>,
    reason: &str,
) -> String {
    let offset = span.map_or(0, |span| span.start.min(text.len()));
    let line = text.as_bytes()[..offset]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1;
    format!("{}:{line}: {reason}", path.display())
}

impl<'a> Source<'a> {
    pub fn parse(path: &'a Path, text: &'a str) -> Result<Self, String> {
        let doc =
            Document::parse(text).map_err(|e| diagnostic(path, text, e.span(), e.message()))?;
        let source = Self { path, doc };
        if let Some(item) = source.doc.get("schema_version")
            && !matches!(item.as_integer(), Some(0 | VERSION))
        {
            let actual = item
                .as_integer()
                .map_or_else(|| item.type_name().to_owned(), |n| n.to_string());
            return Err(source.error(
                item,
                &format!("unsupported schema_version {actual} (expected {VERSION})"),
            ));
        }
        Ok(source)
    }

    fn error(&self, item: &Item, reason: &str) -> String {
        diagnostic(self.path, self.doc.raw(), item.span(), reason)
    }

    fn read<T>(
        &self,
        section: &str,
        name: &str,
        target: &mut T,
        decode: fn(&Item) -> Option<T>,
    ) -> Result<(), String> {
        let Some(table) = self.doc.get(section) else {
            return Ok(());
        };
        if !table.is_table_like() {
            return Err(self.error(table, &format!("expected [{section}] table")));
        }
        if let Some(item) = table.get(name) {
            *target = decode(item).ok_or_else(|| {
                self.error(
                    item,
                    &format!("invalid {section}.{name} ({})", item.type_name()),
                )
            })?;
        }
        Ok(())
    }

    /// Decode into a candidate only. Neither half of a profile is published until both pass.
    pub fn load(&self, kind: Kind, prefs: &mut Preferences) -> Result<(), String> {
        fn string(item: &Item) -> Option<String> {
            item.as_str().map(str::to_owned)
        }
        if kind != Kind::Keybinds {
            self.read("general", "language", &mut prefs.language, string)?;
            self.read("appearance", "theme", &mut prefs.theme, string)?;
            self.read("engine", "analysis_ms", &mut prefs.analysis_ms, |i| {
                i.as_integer()?.try_into().ok()
            })?;
            self.read(
                "window",
                "remember_position",
                &mut prefs.remember_position,
                Item::as_bool,
            )?;
            self.read(
                "window",
                "always_on_top",
                &mut prefs.always_on_top,
                Item::as_bool,
            )?;
        }
        if kind != Kind::Settings {
            for (name, value) in &mut prefs.bindings {
                self.read("bindings", name, value, string)?;
            }
        }
        prefs.validate().map_err(|err| {
            let table = self.doc.get(err.section);
            let item = table
                .and_then(|t| t.get(err.field))
                .or(table)
                .unwrap_or(self.doc.as_item());
            self.error(
                item,
                &format!("{}.{}: {}", err.section, err.field, err.reason),
            )
        })
    }

    pub fn legacy(&self) -> bool {
        !self.doc.raw().trim().is_empty()
            && self.doc.get("schema_version").and_then(Item::as_integer) != Some(VERSION)
    }

    pub fn render(self, kind: Kind, prefs: &Preferences) -> String {
        render(self.doc.into_mut(), kind, prefs)
    }
}

/// Keep comments attached to a value, including whitespace before inline comments.
fn set(slot: &mut Item, replacement: impl Into<Value>) {
    let mut value = replacement.into();
    if let Some(old) = slot.as_value() {
        *value.decor_mut() = old.decor().clone();
    }
    *slot = Item::Value(value);
}

pub(crate) fn render(mut doc: DocumentMut, kind: Kind, prefs: &Preferences) -> String {
    set(&mut doc["schema_version"], VERSION);
    if kind != Kind::Keybinds {
        for section in ["general", "appearance", "engine", "window"] {
            doc[section].or_insert(toml_edit::table());
        }
        set(&mut doc["general"]["language"], prefs.language.as_str());
        set(&mut doc["appearance"]["theme"], prefs.theme.as_str());
        set(
            &mut doc["engine"]["analysis_ms"],
            i64::from(prefs.analysis_ms),
        );
        set(
            &mut doc["window"]["remember_position"],
            prefs.remember_position,
        );
        set(&mut doc["window"]["always_on_top"], prefs.always_on_top);
    }
    if kind != Kind::Settings {
        doc["bindings"].or_insert(toml_edit::table());
        for &(name, _) in DEFAULT_BINDINGS {
            set(&mut doc["bindings"][name], prefs.bindings[name].as_str());
        }
    }
    doc.to_string()
}

pub(crate) fn exchange(prefs: &Preferences) -> String {
    render(DocumentMut::new(), Kind::Exchange, prefs)
}

pub(crate) fn import(
    path: &Path,
    text: &str,
    current: &Preferences,
) -> Result<Preferences, String> {
    let source = Source::parse(path, text)?;
    let has_settings = ["general", "appearance", "engine", "window"]
        .iter()
        .any(|k| source.doc.contains_key(k));
    let has_bindings = source.doc.contains_key("bindings");
    let mut candidate = Preferences::default();
    let kind = match (has_settings, has_bindings) {
        (true, true) => Kind::Exchange,
        (true, false) => {
            candidate.bindings.clone_from(&current.bindings);
            Kind::Settings
        }
        (false, true) => {
            candidate = Preferences {
                bindings: candidate.bindings,
                ..current.clone()
            };
            Kind::Keybinds
        }
        (false, false) => {
            return Err(format!(
                "{}:1: no GazChess settings or bindings",
                path.display()
            ));
        }
    };
    source.load(kind, &mut candidate)?;
    Ok(candidate)
}
