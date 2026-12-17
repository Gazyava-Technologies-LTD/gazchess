use gazchess_palette::{Color, Palette, Role, builtin};
use gazchess_settings::{Appearance, FontStyle};
use gpui::{FontWeight, Pixels, SharedString, Window, WindowBackgroundAppearance, px};
use std::cell::{Cell, RefCell};
#[cfg(windows)]
pub const MONO: &str = "Consolas";
#[cfg(windows)]
pub const UI: &str = "Segoe UI";
#[cfg(target_os = "linux")]
pub const MONO: &str = "DejaVu Sans Mono";
#[cfg(target_os = "linux")]
pub const UI: &str = "DejaVu Sans";
pub const EDGE: f32 = 312.;
pub const TRAIN_EDGE: f32 = 544.;

thread_local! {
    static ZOOM: Cell<f32> = const { Cell::new(1.) };
    static FONTS: RefCell<[FontStyle;3]> = RefCell::new(Default::default());
}
pub fn scaled(n: f32) -> Pixels {
    px(n * ZOOM.get())
}
pub fn configure(a: &Appearance, cx: &gpui::App) {
    ZOOM.set(a.scale as f32 / 100.);
    let mut fonts = [a.ui.clone(), a.notation.clone(), a.numbers.clone()];
    for f in &mut fonts {
        if !crate::settings::display::supports(f, cx) {
            f.family.clear();
        }
    }
    FONTS.replace(fonts);
}
pub fn font(index: usize, base: f32) -> (SharedString, Pixels, FontWeight) {
    FONTS.with_borrow(|fonts| {
        let f = &fonts[index];
        let fallback = if index == 0 { UI } else { MONO };
        let family = if f.family.is_empty() {
            fallback.into()
        } else {
            f.family.clone().into()
        };
        (
            family,
            scaled(base * f.size as f32 / 12.),
            FontWeight(f.weight as f32),
        )
    })
}

pub fn supports_glass(a: &Appearance) -> bool {
    #[cfg(windows)]
    {
        let version = windows_version::OsVersion::current().build;
        version >= if a.blur == "mica" { 22621 } else { 17763 }
    }
    #[cfg(not(windows))]
    {
        let _ = a;
        false
    }
}

/// The compositor supplies the blur. Apply the tint only once per layer.
/// Independent opaque sections cover the glass underneath.
pub fn surface(a: &Appearance, rgb: u32) -> gpui::Rgba {
    let tint = if !supports_glass(a) {
        100
    } else {
        match a.blur.as_str() {
            "blur" => 78,
            "acrylic" => 60,
            "mica" => 48,
            _ if a.glass_menus || a.glass_titlebar => 70,
            _ => 100,
        }
    };
    background(rgb, a.background_opacity.min(tint))
}
pub fn chrome(a: &Appearance, rgb: u32, menu: bool) -> gpui::Rgba {
    let glass = if menu {
        a.glass_menus
    } else {
        a.glass_titlebar
    };
    background(rgb, if glass && supports_glass(a) { 54 } else { 100 })
}

pub fn backdrop(a: &Appearance) -> WindowBackgroundAppearance {
    use WindowBackgroundAppearance::*;
    if supports_glass(a) {
        match a.blur.as_str() {
            "mica" => return MicaBackdrop,
            "blur" | "acrylic" => return Blurred,
            _ if a.glass_menus || a.glass_titlebar => return Blurred,
            _ => {}
        }
    }
    if a.opacity < 100 || a.background_opacity < 100 {
        Transparent
    } else {
        Opaque
    }
}

pub fn effects(w: &Window, a: &Appearance) {
    w.set_background_appearance(backdrop(a));
}

pub fn background(rgb: u32, opacity: u8) -> gpui::Rgba {
    gpui::rgba(rgb << 8 | (opacity as u32 * 255 / 100))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub palette: Palette,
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
    pub text: u32,
    pub warning: u32,
}

impl Theme {
    pub fn new(carbon: bool) -> Self {
        Self::from_palette(
            builtin(if carbon { "carbon" } else { "graphite" }).unwrap(),
            carbon,
        )
    }
    pub fn from_palette(palette: Palette, carbon: bool) -> Self {
        use Role::*;
        let palette = palette.opaque(Color::rgb(0x282c33));
        let color = |k| palette[k].rgb24();
        Self {
            carbon,
            palette,
            editor: color(Background),
            panel: color(Panel),
            chrome: color(Chrome),
            rule: color(Divider),
            selected: color(Selected),
            subtle: color(Secondary),
            accent: color(Accent),
            light: color(Light),
            dark: color(Dark),
            arrow: color(Arrow),
            outline: color(Outline),
            highlight: color(Highlight),
            text: color(Text),
            warning: color(Warning),
        }
    }
    pub fn color(self, role: Role) -> u32 {
        self.palette[role].rgb24()
    }
}
