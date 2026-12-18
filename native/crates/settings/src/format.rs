use crate::{
    DEFAULT_BINDINGS, Preferences,
    style::{ARROW_SECTIONS, FONT_SECTIONS},
};
use std::path::Path;
use toml_edit::{Document, DocumentMut, Item, Value};

mod engines;

const VERSION: i64 = 1;

// A single field list keeps parsing, in-place editing, checkpoints and exports in sync.
// The original Foundation keys remain at their original paths.
macro_rules! settings_fields {
    ($visit:ident, $prefs:ident) => {
        $visit!("general", $prefs, language);
        $visit!(
            "general",
            $prefs.experience,
            notifications,
            do_not_disturb,
            whats_new
        );
        $visit!(
            "updates",
            $prefs.experience,
            channel,
            check_updates,
            download_updates,
            notify_updates
        );
        $visit!("audio", $prefs.experience, sound, sound_pack, volume);
        $visit!("window", $prefs.experience, close_to_tray, minimize_to_tray);
        $visit!("library", $prefs, autosave);
        $visit!(
            "capture",
            $prefs.capture,
            source,
            display,
            trust,
            interval_ms,
            threshold,
            remember_region,
            region,
            calibration
        );
        $visit!("appearance", $prefs, theme);
        $visit!(
            "appearance",
            $prefs.appearance,
            sommelier,
            allow_resize,
            scale,
            blur,
            opacity,
            background_opacity,
            glass_titlebar,
            glass_menus,
            background_image,
            image_opacity,
            radius,
            shadows,
            animations,
            spacing,
            border
        );
        $visit!(FONT_SECTIONS[0], $prefs.appearance.ui, family, size, weight);
        $visit!(
            FONT_SECTIONS[1],
            $prefs.appearance.notation,
            family,
            size,
            weight
        );
        $visit!(
            FONT_SECTIONS[2],
            $prefs.appearance.numbers,
            family,
            size,
            weight
        );
        $visit!(
            "board",
            $prefs.board,
            linked,
            theme,
            pieces,
            coordinates,
            orientation,
            piece_size,
            padding,
            radius,
            border,
            surface,
            image,
            last_move,
            legal,
            check,
            animation_ms,
            annotation
        );
        for (index, section) in ARROW_SECTIONS.into_iter().enumerate() {
            $visit!(
                section,
                $prefs.board.arrows[index],
                kind,
                thickness,
                opacity,
                head,
                outline,
                color
            );
        }
        $visit!("engine", $prefs, analysis_ms);
        $visit!("engine", $prefs.engines, name, profile);
        $visit!(
            "window",
            $prefs,
            remember_position,
            always_on_top,
            exclude_from_capture,
            remember_sizes,
            snap_edges,
            snap_distance
        );
    };
}

trait Scalar: Sized {
    fn decode(item: &Item) -> Option<Self>;
    fn encode(&self) -> Value;
}

impl Scalar for crate::Volume {
    fn decode(item: &Item) -> Option<Self> {
        let v = item
            .as_float()
            .or_else(|| item.as_integer().map(|n| n as f64))?;
        (0.0..=1.0)
            .contains(&v)
            .then(|| Self((v * 100.).round() as u8))
    }
    fn encode(&self) -> Value {
        (f64::from(self.0) / 100.).into()
    }
}

impl Scalar for String {
    fn decode(item: &Item) -> Option<Self> {
        item.as_str().map(str::to_owned)
    }
    fn encode(&self) -> Value {
        self.into()
    }
}

impl Scalar for bool {
    fn decode(item: &Item) -> Option<Self> {
        item.as_bool()
    }
    fn encode(&self) -> Value {
        (*self).into()
    }
}

macro_rules! unsigned {
    ($ty:ty) => {
        impl Scalar for $ty {
            fn decode(item: &Item) -> Option<Self> {
                item.as_integer()?.try_into().ok()
            }
            fn encode(&self) -> Value {
                i64::from(*self).into()
            }
        }
    };
}
unsigned!(u8);
unsigned!(u16);
unsigned!(u32);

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

    fn section(&self, section: &str) -> Option<&Item> {
        section
            .split('.')
            .try_fold(self.doc.as_item(), |item, key| item.get(key))
    }

    fn read<T: Scalar>(&self, section: &str, name: &str, target: &mut T) -> Result<(), String> {
        let Some(table) = self.section(section) else {
            return Ok(());
        };
        if !table.is_table_like() {
            return Err(self.error(table, &format!("expected [{section}] table")));
        }
        if let Some(item) = table.get(name) {
            *target = T::decode(item).ok_or_else(|| {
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
        if kind != Kind::Keybinds {
            macro_rules! read {
                ($section:expr, $owner:expr, $($field:ident),+) => {
                    $( self.read($section, stringify!($field), &mut $owner.$field)?; )+
                };
            }
            settings_fields!(read, prefs);
            self.load_engines(&mut prefs.engines)?;
        }
        if kind != Kind::Settings {
            for (name, value) in &mut prefs.bindings {
                self.read("bindings", name, value)?;
            }
            // New defaults must not claim a key already assigned in an older profile.
            for (id, default) in [("previous_tab", "Ctrl+Shift+Tab"), ("library", "Ctrl+L")] {
                if self.section(&format!("bindings.{id}")).is_none()
                    && prefs.bindings.iter().any(|(name, key)| {
                        name != id && crate::normalize_binding(key).as_deref() == Some(default)
                    })
                {
                    prefs.bindings.insert(id.into(), String::new());
                }
            }
        }
        prefs.validate().map_err(|err| {
            let table = self.section(err.section).and_then(|t| match err.index {
                Some(i) => t.get(i),
                None => Some(t),
            });
            let item = table
                .and_then(|t| t.get(err.field))
                .or(table)
                .unwrap_or(self.doc.as_item());
            self.error(item, &err.message())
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
        macro_rules! write {
            ($section:expr, $owner:expr, $($field:ident),+) => {
                doc[$section].or_insert(toml_edit::table());
                $( set(&mut doc[$section][stringify!($field)], $owner.$field.encode()); )+
            };
        }
        settings_fields!(write, prefs);
        engines::write(&mut doc["engine"], &prefs.engines);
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
    let has_settings = [
        "general",
        "library",
        "audio",
        "updates",
        "appearance",
        "board",
        "engine",
        "window",
        "capture",
    ]
    .into_iter()
    .chain(FONT_SECTIONS)
    .chain(ARROW_SECTIONS)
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
