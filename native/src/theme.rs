use serde_json::Value;
use std::sync::LazyLock;

pub const TEXT: u32 = 0xe1e6ef;
pub const WARN: u32 = 0xe7b578;
#[cfg(windows)]
pub const MONO: &str = "Consolas";
#[cfg(windows)]
pub const UI: &str = "Segoe UI";
#[cfg(target_os = "linux")]
pub const MONO: &str = "DejaVu Sans Mono";
#[cfg(target_os = "linux")]
pub const UI: &str = "DejaVu Sans";
#[cfg(target_os = "macos")]
pub const MONO: &str = "Menlo";
#[cfg(target_os = "macos")]
pub const UI: &str = "Helvetica Neue";
pub const EDGE: f32 = 312.;
pub const TRAIN_EDGE: f32 = 544.;

#[derive(Clone, Copy)]
pub struct Theme {
    pub carbon: bool,
    pub editor: u32,
    pub panel: u32,
    pub chrome: u32,
    pub rule: u32,
    pub selected: u32,
    pub subtle: u32,
    pub accent: u32,
    pub light: u32,
    pub dark: u32,
    pub arrow: u32,
    pub outline: u32,
    pub highlight: u32,
}

impl Theme {
    pub fn new(carbon: bool) -> Self {
        static TOKENS: LazyLock<Value> = LazyLock::new(|| {
            serde_json::from_str(include_str!("../../docs/rust-gpui/tokens.json")).unwrap()
        });
        let t = &TOKENS["themes"][if carbon { "carbon" } else { "graphite" }];
        let value = |v: &Value| u32::from_str_radix(&v.as_str().unwrap()[1..], 16).unwrap();
        let b = &t["board"];
        Self {
            carbon,
            editor: value(&t["editor"]),
            panel: value(&t["panel"]),
            chrome: value(&t["chrome"]),
            rule: value(&t["divider"]),
            selected: value(&t["selected"]),
            subtle: value(&t["secondary"]),
            accent: value(&t["accent"]),
            light: value(&b["light"]),
            dark: value(&b["dark"]),
            arrow: value(&b["arrow"]),
            outline: value(&b["outline"]),
            highlight: value(&b["highlight"]),
        }
    }
}
