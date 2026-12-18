//! Settings bridge. Only publish validated snapshots to the windows.
//! IO completions and geometry changes don't invalidate the chess position.
use crate::{Layout, theme::Theme};
use gazchess_i18n::set_language;
use gazchess_settings::{Preferences, Store, normalize_binding};
use gpui::*;

use crate::theme_store::ThemeStore;
use gazchess_palette::{Palette, ThemeFile, builtin};
impl Global for ThemeStore {}
struct Storage(Store);
impl Global for Storage {}

pub struct Active(pub Preferences);
impl Global for Active {}

pub fn installed(cx: &App) -> bool {
    cx.has_global::<Storage>()
}

pub fn store(cx: &App) -> &Store {
    &cx.global::<Storage>().0
}

pub fn current(cx: &App) -> &Preferences {
    &cx.global::<Active>().0
}

pub fn palette(id: &str, cx: &App) -> Option<Palette> {
    builtin(id).or_else(|| cx.global::<ThemeStore>().themes.get(id).map(|t| t.palette))
}
pub fn active_file(cx: &App) -> ThemeFile {
    let id = &current(cx).theme;
    cx.global::<ThemeStore>()
        .themes
        .get(id)
        .cloned()
        .unwrap_or_else(|| {
            let base = if builtin(id).is_some() {
                id.as_str()
            } else {
                "graphite"
            };
            ThemeFile {
                name: theme_name(base, cx),
                author: String::new(),
                base: base.into(),
                palette: builtin(base).unwrap(),
            }
        })
}
pub fn theme_name(id: &str, cx: &App) -> String {
    match id {
        "graphite" | "carbon" => gazchess_i18n::tr(&format!("settings.{id}")).into(),
        "oled" => "OLED".into(),
        _ => cx
            .global::<ThemeStore>()
            .themes
            .get(id)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| {
                let mut s = id.to_owned();
                if let Some(first) = s.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                s
            }),
    }
}
pub fn theme(cx: &App) -> Theme {
    if let Some(frame) = cx.try_global::<ThemeFrame>()
        && let Some(t) = frame.0
    {
        return t;
    }
    themed(&current(cx).theme, cx)
}
#[derive(Default)]
struct ThemeFrame(Option<Theme>, u64);
impl Global for ThemeFrame {}

pub fn fade(id: Option<&str>, cx: &mut App) {
    let start = theme(cx);
    let end = themed(id.unwrap_or(&current(cx).theme), cx);
    let preview = id.is_some();
    let gen_id = cx.try_global::<ThemeFrame>().map_or(1, |f| f.1 + 1);
    let animate = start != end && current(cx).appearance.animations && !cx.reduce_motion();
    cx.set_global(ThemeFrame(
        if animate {
            Some(start)
        } else {
            preview.then_some(end)
        },
        gen_id,
    ));
    cx.set_global(Active(current(cx).clone()));
    cx.refresh_windows();
    if !animate {
        return;
    }
    let since = std::time::Instant::now();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(12))
                .await;
            let x = (since.elapsed().as_secs_f32() / 0.15).min(1.);
            if cx.update(|cx| {
                let frame = cx.global_mut::<ThemeFrame>();
                if frame.1 != gen_id {
                    return true;
                }
                frame.0 = if x >= 1. {
                    preview.then_some(end)
                } else {
                    let mut p = start.palette;
                    for &role in gazchess_palette::ALL_ROLES {
                        let a = p[role].rgba();
                        let b = end.palette[role].rgba();
                        p[role] =
                            gazchess_palette::Color(u32::from_be_bytes(std::array::from_fn(|i| {
                                (a[i] as f32 * (1. - x) + b[i] as f32 * x).round() as u8
                            })));
                    }
                    Some(Theme::from_palette(p, end.carbon))
                };
                cx.set_global(Active(current(cx).clone()));
                cx.refresh_windows();
                x >= 1.
            }) {
                break;
            }
        }
    })
    .detach();
}
pub fn themed(id: &str, cx: &App) -> Theme {
    let p = current(cx);
    let mut colors = palette(id, cx).unwrap_or_default();
    if !p.board.linked {
        colors = colors.with_board(palette(&p.board.theme, cx).unwrap_or_default());
    }
    Theme::from_palette(colors, id == "carbon")
}

pub fn install(storage: Store, themes: ThemeStore, cx: &mut App) {
    cx.set_global(themes);
    set_language(&storage.prefs().language);
    crate::theme::configure(&storage.prefs().appearance, cx);
    cx.set_global(Active(storage.prefs().clone()));
    cx.set_global(Storage(storage));
    crate::art::install(cx);
    cx.on_app_quit(|cx| {
        let storage = cx.remove_global::<Storage>();
        let themes = cx.remove_global::<ThemeStore>();
        cx.background_spawn(async move { drop((storage, themes)) })
    })
    .detach();
}

pub(crate) fn publish(cx: &mut App) {
    let mut next = store(cx).prefs().clone();
    crate::config_editor::apply_preview(&mut next, cx);
    if &next != current(cx) {
        if next.language != current(cx).language {
            set_language(&next.language);
        }
        let reload = crate::art::changed(current(cx), &next);
        if next.appearance != current(cx).appearance {
            crate::theme::configure(&next.appearance, cx);
        }
        cx.set_global(Active(next));
        if reload {
            crate::art::load(cx);
        }
    }
    cx.refresh_windows();
}

pub fn operation(cx: &mut App, f: impl FnOnce(&mut Store)) {
    f(&mut cx.global_mut::<Storage>().0);
    publish(cx);
}

pub fn edit(cx: &mut App, change: impl FnOnce(&mut Preferences)) {
    // Saving a separate UI change must never persist an editor preview.
    let mut next = store(cx).prefs().clone();
    change(&mut next);
    if &next != store(cx).prefs() {
        operation(cx, |s| s.change(next));
    }
}

pub fn poll(cx: &mut App) {
    if cx.global_mut::<ThemeStore>().poll() {
        if let Some(id) = cx.global_mut::<ThemeStore>().saved.take() {
            edit(cx, |p| p.theme = id);
        }
        cx.set_global(Active(current(cx).clone()));
        cx.refresh_windows();
    }
    if cx.global_mut::<Storage>().0.poll() {
        publish(cx);
    }
}

pub fn save_position(w: &Window, cx: &mut App) {
    if !current(cx).remember_position {
        return;
    }
    // A native edge snap can happen inside the GPUI update that delivered a
    // move. Read the resulting client point instead of the previous event.
    #[cfg(windows)]
    let origin = crate::platform::client_origin(w);
    #[cfg(target_os = "linux")]
    let origin = w.bounds().origin;
    let xy = (
        f32::from(origin.x).round() as i32,
        f32::from(origin.y).round() as i32,
    );
    if store(cx).position() != Some(xy)
        && cx.displays().iter().any(|d| d.bounds().contains(&origin))
    {
        cx.global_mut::<Storage>().0.set_position(xy.0, xy.1);
    }
}

fn clamp_to_screen(p: Point<Pixels>, size: Size<Pixels>, screen: Bounds<Pixels>) -> Point<Pixels> {
    point(
        p.x.min(screen.right() - size.width).max(screen.origin.x),
        p.y.min(screen.bottom() - size.height).max(screen.origin.y),
    )
}

pub fn restore(options: &mut WindowOptions, layout: Layout, cx: &App) {
    if layout == Layout::Trainer || !current(cx).remember_position {
        return;
    }
    let Some((x, y)) = store(cx).position() else {
        return;
    };
    let p = point(px(x as f32), px(y as f32));
    let displays = cx.displays();
    let Some(display) = displays.iter().find(|d| d.bounds().contains(&p)) else {
        return;
    };
    let Some(WindowBounds::Windowed(bounds)) = options.window_bounds else {
        return;
    };
    let sz = bounds.size;
    let origin = clamp_to_screen(p, sz, display.visible_bounds());
    options.display_id = Some(display.id());
    options.window_bounds = Some(WindowBounds::Windowed(Bounds { origin, size: sz }));
}

/// GPUI supplies physical Latin key equivalents on most layouts. Account for
/// layouts that deliver the printed Cyrillic glyph instead.
pub fn binding(k: &Keystroke) -> Option<String> {
    let m = k.modifiers;
    if m.platform || k.key.is_empty() {
        return None;
    }
    let mut chord = String::new();
    if m.control {
        chord.push_str("Ctrl+");
    }
    if m.alt {
        chord.push_str("Alt+");
    }
    if m.shift {
        chord.push_str("Shift+");
    }
    let key = k.key.to_lowercase();
    let mapped = key.chars().next().and_then(|c| {
        "ёйцукенгшщзхъфывапролджэячсмитьбю."
            .chars()
            .zip("`qwertyuiop[]asdfghjkl;'zxcvbnm,./".chars())
            .find_map(|(a, b)| (c == a && !c.is_ascii()).then_some(b))
    });
    if let Some(c) = mapped {
        chord.push(c);
    } else {
        chord.push_str(match key.as_str() {
            "і" => "s",
            "ї" => "]",
            "є" => "'",
            "ў" => "o",
            "ґ" => "\\",
            "comma" => ",",
            "period" => ".",
            _ => &key,
        });
    }
    normalize_binding(&chord)
}

pub(crate) use crate::palette::ACTIONS;

pub fn assigned(p: &Preferences, k: &Keystroke) -> Option<&'static str> {
    let chord = binding(k)?;
    ACTIONS
        .iter()
        .copied()
        .find(|&action| p.bindings.get(action) == Some(&chord))
}

#[cfg(test)]
mod tests {
    use super::{Layout, Preferences, assigned, binding, clamp_to_screen};
    use gpui::{Bounds, Keystroke, Modifiers, point, px, size};
    #[test]
    fn corner_stays_on_screen_after_dpi_or_layout_changes() {
        let display = Bounds {
            origin: point(px(-1280.), px(10.)),
            size: size(px(1280.), px(720.)),
        };
        assert_eq!(
            clamp_to_screen(point(px(-40.), px(400.)), Layout::Widget.size(), display),
            point(px(-342.), px(62.))
        );
        assert_eq!(
            clamp_to_screen(point(px(0.), px(0.)), size(px(1500.), px(800.)), display),
            display.origin
        );
    }

    #[test]
    fn workbench_bindings_leave_plain_tab_for_focus_and_follow_user_edits() {
        let mut prefs = Preferences::default();
        let mut stroke = Keystroke {
            key: "tab".into(),
            ..Default::default()
        };
        assert_eq!(assigned(&prefs, &stroke), None);
        stroke.modifiers.shift = true;
        assert_eq!(assigned(&prefs, &stroke), None);
        stroke.modifiers.control = true;
        assert_eq!(assigned(&prefs, &stroke), Some("previous_tab"));
        stroke.modifiers.shift = false;
        assert_eq!(assigned(&prefs, &stroke), Some("next_tab"));
        stroke.key = "comma".into();
        assert_eq!(assigned(&prefs, &stroke), Some("settings"));
        stroke.key = "з".into();
        stroke.modifiers.shift = true;
        assert_eq!(assigned(&prefs, &stroke), Some("command_palette"));
        prefs.bindings.insert("command_palette".into(), "".into());
        assert_eq!(assigned(&prefs, &stroke), None);
        prefs
            .bindings
            .insert("layout_studio".into(), "Ctrl+Shift+P".into());
        assert_eq!(assigned(&prefs, &stroke), Some("layout_studio"));
    }

    #[test]
    fn shortcut_uses_modifiers_and_layout() {
        let mut p = Preferences::default();
        let mut k = Keystroke {
            key: "б".into(),
            modifiers: Modifiers {
                control: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(assigned(&p, &k), Some("settings"));
        k.key = "з".into();
        assert_eq!(assigned(&p, &k), None);
        p.bindings.insert("settings".into(), "Ctrl+P".into());
        assert_eq!(assigned(&p, &k), Some("settings"));
        k.modifiers.alt = true;
        assert_eq!(assigned(&p, &k), None);
        k.modifiers = Modifiers::default();
        k.key = "П".into();
        assert_eq!(assigned(&p, &k), Some("toggle_capture"));
        k.key = "у".into();
        assert_eq!(binding(&k).as_deref(), Some("E"));
    }
}
