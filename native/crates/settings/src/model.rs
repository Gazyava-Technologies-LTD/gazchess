use crate::{Appearance, BoardStyle, EngineSettings};
use std::collections::BTreeMap;

pub const DEFAULT_BINDINGS: &[(&str, &str)] = &[
    ("settings", "Ctrl+,"),
    ("command_palette", "Ctrl+Shift+P"),
    ("new_tab", "Ctrl+T"),
    ("close_tab", "Ctrl+W"),
    ("next_tab", "Ctrl+Tab"),
    ("previous_tab", "Ctrl+Shift+Tab"),
    ("library", "Ctrl+L"),
    ("open_pgn", "Ctrl+O"),
    ("save_game", "Ctrl+S"),
    ("copy_fen", "Ctrl+C"),
    ("paste_fen", "Ctrl+V"),
    ("undo", "Ctrl+Z"),
    ("redo", "Ctrl+Y"),
    ("flip_board", "F"),
    ("toggle_capture", "G"),
    ("retry_capture", "R"),
    ("pause_analysis", "Space"),
    ("previous_move", "Left"),
    ("next_move", "Right"),
    ("first_move", "Home"),
    ("last_move", "End"),
    ("cancel", "Escape"),
    ("resize_settings", ""),
    ("layout_menu", ""),
    ("layout_editor", ""),
    ("layout_widget", ""),
    ("layout_compact", ""),
    ("layout_wide", ""),
    ("layout_board_only", ""),
    ("layout_analysis", ""),
    ("layout_studio", ""),
    ("layout_custom", ""),
    ("open_fen", ""),
    ("reset_position", ""),
    ("select_board", ""),
    ("change_turn", ""),
    ("analyze_again", ""),
    ("engine_menu", ""),
    ("time_short", ""),
    ("time_medium", ""),
    ("time_long", ""),
    ("start_training", ""),
    ("switch_theme", ""),
    ("minimize_window", ""),
    ("close_window", ""),
];

/// Integer steps internally, TOML exposes a unit gain in 0.0..=1.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume(pub u8);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Experience {
    pub close_to_tray: bool,
    pub minimize_to_tray: bool,
    pub notifications: String,
    pub do_not_disturb: bool,
    pub sound: bool,
    pub sound_pack: String,
    pub volume: Volume,
    pub channel: String,
    pub check_updates: bool,
    pub download_updates: bool,
    pub notify_updates: bool,
    pub whats_new: bool,
}
impl Default for Experience {
    fn default() -> Self {
        Self {
            close_to_tray: false,
            minimize_to_tray: false,
            notifications: "in_app".into(),
            do_not_disturb: false,
            sound: false,
            sound_pack: "classic".into(),
            volume: Volume(45),
            channel: if option_env!("GAZCHESS_CHANNEL") == Some("Nightly") {
                "nightly"
            } else {
                "stable"
            }
            .into(),
            check_updates: false,
            download_updates: false,
            notify_updates: true,
            whats_new: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub language: String,
    pub theme: String,
    pub appearance: Appearance,
    pub board: BoardStyle,
    pub analysis_ms: u32,
    pub engines: EngineSettings,
    pub capture: crate::CaptureSettings,
    pub autosave: bool,
    pub experience: Experience,
    pub remember_position: bool,
    pub remember_sizes: bool,
    pub snap_edges: bool,
    pub snap_distance: u8,
    pub always_on_top: bool,
    pub exclude_from_capture: bool,
    pub bindings: BTreeMap<String, String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            theme: "graphite".into(),
            appearance: Appearance::default(),
            board: BoardStyle::default(),
            analysis_ms: 900,
            engines: EngineSettings::default(),
            capture: Default::default(),
            autosave: false,
            experience: Default::default(),
            remember_position: true,
            remember_sizes: true,
            snap_edges: true,
            snap_distance: 12,
            always_on_top: true,
            exclude_from_capture: false,
            bindings: DEFAULT_BINDINGS
                .iter()
                .map(|&(k, v)| (k.into(), v.into()))
                .collect(),
        }
    }
}

/// One spelling for both GPUI key input and TOML. An empty string explicitly unbinds a command.
pub fn normalize_binding(input: &str) -> Option<String> {
    if input.is_empty() {
        return Some(String::new());
    }
    let lower = input.trim().to_ascii_lowercase();
    let mut key = lower.as_str();
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    while key != "+" {
        let Some((modifier, tail)) = key.split_once('+') else {
            break;
        };
        let flag = match modifier.trim() {
            "ctrl" | "control" => &mut ctrl,
            "alt" => &mut alt,
            "shift" => &mut shift,
            _ => return None,
        };
        if *flag {
            return None;
        }
        *flag = true;
        key = tail.trim();
    }
    let name = match key {
        "tab" if !ctrl && !alt => return None, // focus traversal
        "esc" => "Escape".into(),
        "return" => "Enter".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        "tab" | "space" | "escape" | "enter" | "left" | "right" | "up" | "down" | "home"
        | "end" | "insert" | "delete" | "backspace" => key[..1].to_ascii_uppercase() + &key[1..],
        single if single.len() == 1 && single.as_bytes()[0].is_ascii_graphic() => {
            single.to_ascii_uppercase()
        }
        _ => {
            let n = key.strip_prefix('f')?.parse::<u8>().ok()?;
            if !(1..=24).contains(&n) {
                return None;
            }
            format!("F{n}")
        }
    };
    let mut result = String::new();
    for (enabled, prefix) in [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")] {
        if enabled {
            result.push_str(prefix);
        }
    }
    result.push_str(&name);
    Some(result)
}

pub(crate) struct Invalid {
    pub section: &'static str,
    pub index: Option<usize>,
    pub field: &'static str,
    pub reason: String,
}

impl Invalid {
    pub(crate) fn new(
        section: &'static str,
        field: &'static str,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            section,
            index: None,
            field,
            reason: reason.into(),
        }
    }

    pub(crate) fn external(index: usize, field: &'static str, reason: &str) -> Self {
        Self {
            index: Some(index),
            ..Self::new("engine.external", field, reason)
        }
    }

    pub(crate) fn message(&self) -> String {
        let index = self.index.map(|i| format!("[{i}]")).unwrap_or_default();
        format!("{}{index}.{}: {}", self.section, self.field, self.reason)
    }
}

impl Preferences {
    pub(crate) fn validate(&mut self) -> Result<(), Invalid> {
        if !matches!(
            self.language.as_str(),
            "auto" | "en" | "ru" | "uk" | "lv" | "be" | "en-femboy"
        ) {
            return Err(Invalid::new(
                "general",
                "language",
                format!("unknown locale {:?}", self.language),
            ));
        }
        let exp = &self.experience;
        if !matches!(exp.channel.as_str(), "stable" | "nightly") {
            return Err(Invalid::new(
                "updates",
                "channel",
                "expected stable or nightly",
            ));
        }
        if !matches!(exp.notifications.as_str(), "in_app" | "desktop") {
            return Err(Invalid::new(
                "general",
                "notifications",
                "expected in_app or desktop",
            ));
        }
        if !matches!(exp.sound_pack.as_str(), "classic" | "minimal") {
            return Err(Invalid::new(
                "audio",
                "sound_pack",
                "expected classic or minimal",
            ));
        }
        if exp.volume.0 > 100 {
            return Err(Invalid::new("audio", "volume", "expected 0.0..1.0"));
        }
        self.appearance.validate(&self.theme)?;
        self.board.validate()?;
        self.engines.validate()?;
        self.capture.validate()?;
        if self.snap_distance > 64 {
            return Err(Invalid::new("window", "snap_distance", "expected 0..64 px"));
        }
        if !matches!(self.analysis_ms, 300 | 900 | 2500) {
            return Err(Invalid::new(
                "engine",
                "analysis_ms",
                format!("expected 300, 900 or 2500 ms, got {}", self.analysis_ms),
            ));
        }
        let mut assigned = BTreeMap::new();
        for &(command, default) in DEFAULT_BINDINGS {
            let slot = self
                .bindings
                .entry(command.to_owned())
                .or_insert_with(|| default.to_owned());
            *slot = normalize_binding(slot).ok_or_else(|| {
                Invalid::new("bindings", command, format!("invalid shortcut {slot:?}"))
            })?;
            if !slot.is_empty()
                && let Some(other) = assigned.insert(slot.clone(), command)
            {
                // A missing entry inherits its default. Point at the explicit override
                // in the source instead of blaming a key which isn't in the document.
                let (command, other) = if slot == default {
                    (other, command)
                } else {
                    (command, other)
                };
                return Err(Invalid::new(
                    "bindings",
                    command,
                    format!("{slot} conflicts with {other}"),
                ));
            }
        }
        Ok(())
    }
}
