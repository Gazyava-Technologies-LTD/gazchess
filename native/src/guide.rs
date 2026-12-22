//! First run and release history. The acknowledgement lives in profile state,
//! not in shared preferences. A tour never starts capture or downloads.
use crate::{
    power, preferences, settings,
    theme::{self, scaled as px},
};
use gazchess_i18n::{tr, tr_format};
use gpui::{prelude::*, *};
use std::path::PathBuf;
const VERSION: &str = env!("CARGO_PKG_VERSION");
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Setup,
    Tour,
    Changes,
}
#[derive(Default)]
struct State {
    next: Option<Page>,
    opening: bool,
    write: Option<Task<()>>,
}
impl Global for State {}
pub(crate) fn request(page: Page, cx: &mut App) {
    cx.global_mut::<State>().next = Some(page);
}

fn initial(previous: Option<&str>, changes: bool) -> Option<Page> {
    match previous {
        None => Some(Page::Setup),
        Some(previous) if previous.trim() != VERSION && changes => Some(Page::Changes),
        _ => None,
    }
}
fn file(cx: &App) -> PathBuf {
    preferences::store(cx)
        .paths()
        .state
        .join("last-seen-version")
}
fn acknowledge(cx: &mut App) {
    let file = file(cx);
    let write = cx.background_spawn(async move {
        if let Some(parent) = file.parent()
            && std::fs::create_dir_all(parent).is_ok()
            && let Ok(mut temp) = tempfile::NamedTempFile::new_in(parent)
        {
            use std::io::Write;
            if temp.write_all(VERSION.as_bytes()).is_ok() {
                let _ = temp.persist(file);
            }
        }
    });
    cx.global_mut::<State>().write = Some(write);
}

pub(crate) fn install(cx: &mut App, smoke: bool) {
    cx.set_global(State::default());
    if smoke {
        return;
    }
    cx.on_app_quit(|cx| {
        let write = cx.global_mut::<State>().write.take();
        async move {
            if let Some(write) = write {
                write.await;
            }
        }
    })
    .detach();
    let path = file(cx);
    let load = cx.background_spawn(async move { std::fs::read_to_string(path).ok() });
    cx.spawn(async move |cx| {
        let old = load.await;
        cx.update(|cx| {
            if !preferences::installed(cx) {
                return;
            }
            if let Some(page) = initial(
                old.as_deref(),
                preferences::current(cx).experience.whats_new,
            ) {
                request(page, cx);
            } else if old.as_deref() != Some(VERSION) {
                acknowledge(cx);
            }
        });
    })
    .detach();
}

pub(crate) fn poll(w: &Window, cx: &mut App) {
    let state = cx.global_mut::<State>();
    if state.opening {
        return;
    }
    let Some(page) = state.next.take() else {
        return;
    };
    if let Some(h) = cx.windows().iter().find_map(|h| h.downcast::<Guide>())
        && h.update(cx, |v, w, cx| {
            v.page = page;
            v.step = 0;
            w.activate_window();
            cx.notify();
        })
        .is_ok()
    {
        return;
    }
    let display = w.display(cx).map(|d| d.id());
    let opts = WindowOptions {
        display_id: display,
        titlebar: Some(TitlebarOptions {
            title: Some("GazChess".into()),
            appears_transparent: false,
            traffic_light_position: None,
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            display,
            size(px(584.), px(414.)),
            cx,
        ))),
        window_background: theme::backdrop(&preferences::current(cx).appearance),
        ..Default::default()
    };
    cx.global_mut::<State>().opening = true;
    let task = crate::privacy::open(cx, opts, move |w, cx| {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            focus.focus(w, cx);
            w.on_window_should_close(cx, |_, cx| {
                acknowledge(cx);
                true
            });
            let mut scale = preferences::current(cx).appearance.scale;
            cx.observe_global_in::<preferences::Active>(w, move |_, w, cx| {
                let appearance = &preferences::current(cx).appearance;
                theme::effects(w, appearance);
                if let Some(size) = resized_guide(&mut scale, appearance.scale)
                    && w.viewport_size() != size
                {
                    w.resize(size);
                    crate::platform::keep_visible(w);
                }
                cx.notify();
            })
            .detach();
            Guide {
                page,
                step: 0,
                focus,
            }
        })
    });
    cx.spawn(async move |cx| {
        let _ = task.await;
        cx.update(|cx| cx.global_mut::<State>().opening = false);
    })
    .detach();
}

fn resized_guide(previous: &mut u16, scale: u16) -> Option<Size<Pixels>> {
    if std::mem::replace(previous, scale) == scale {
        return None;
    }
    let factor = f32::from(scale) / 100.;
    Some(size(gpui::px(584. * factor), gpui::px(414. * factor)))
}

struct Guide {
    page: Page,
    step: usize,
    focus: FocusHandle,
}
fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.))
        .flex_shrink_0()
}
fn col() -> Div {
    div().flex().flex_col().gap(px(9.)).flex_shrink_0()
}
fn button(
    id: impl Into<SharedString>,
    caption: impl Into<SharedString>,
    active: bool,
    cx: &mut Context<Guide>,
    action: impl Fn(&mut Guide, &mut Window, &mut Context<Guide>) + Copy + 'static,
) -> Stateful<Div> {
    let t = preferences::theme(cx);
    row()
        .justify_center()
        .text_color(rgb(if active { t.accent } else { t.text }))
        .h(px(28.))
        .px(px(9.))
        .bg(rgb(if active { t.selected } else { t.panel }))
        .border_1()
        .border_color(rgb(if active { t.accent } else { t.rule }))
        .rounded(px(3.))
        .child(caption.into())
        .id(id.into())
        .cursor_pointer()
        .focusable()
        .tab_stop(true)
        .hover(move |d| d.bg(rgb(t.selected)))
        .focus_visible(move |d| d.border_2().border_color(rgb(t.accent)))
        .on_click(cx.listener(move |v, _, w, cx| {
            action(v, w, cx);
            cx.notify();
        }))
        .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                if !e.is_held {
                    action(v, w, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
        }))
}
fn msg(key: &str) -> &'static str {
    tr(&format!("guide.{key}"))
}
fn exp(key: &str) -> &'static str {
    tr(&format!("experience.{key}"))
}
fn description(key: &str) -> String {
    if key == "capture" {
        tr_format(
            "guide.capture",
            &[("start", tr("capture.start")), ("stop", tr("capture.stop"))],
        )
    } else {
        msg(key).into()
    }
}
fn link(section: &'static str, cx: &mut Context<Guide>) -> Stateful<Div> {
    button(
        section,
        tr(&format!("settings.{section}")),
        false,
        cx,
        move |_, w, cx| settings::open_at(w, cx, section, gazchess_settings::Task::Manual, false),
    )
}
fn banner(w: &Window, cx: &App) -> Div {
    let t = preferences::theme(cx);
    let mut banner = row()
        .w_full()
        .h(px(74.))
        .bg(rgb(t.panel))
        .relative()
        .overflow_hidden()
        .border_b_1()
        .border_color(rgb(t.rule));
    for i in 0..66 {
        if (i / 22 + i % 22) % 2 == 0 {
            banner = banner.child(
                div()
                    .absolute()
                    .right(px((i % 22) as f32 * 25.))
                    .top(px((i / 22) as f32 * 25.))
                    .size(px(25.))
                    .bg(rgb(t.accent))
                    .opacity(0.13 - (i % 22) as f32 * 0.006),
            );
        }
    }
    banner.child(
        row()
            .pl(px(22.))
            .gap(px(15.))
            .child(crate::ui::crown(43., w.scale_factor()))
            .child(
                img(crate::about::WORDMARK.clone())
                    .w(px(150.))
                    .h(px(56.))
                    .object_fit(ObjectFit::Contain),
            ),
    )
}
impl Guide {
    fn close(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        acknowledge(cx);
        w.remove_window();
    }
    fn next(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.step == 4 || self.page == Page::Changes {
            self.close(w, cx);
        } else {
            self.step += 1;
            self.focus.focus(w, cx);
        }
        cx.notify();
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.is_held {
            return;
        }
        match e.keystroke.key.as_str() {
            "escape" => self.close(w, cx),
            "right" | "enter" => self.next(w, cx),
            "left" => self.step = self.step.saturating_sub(1),
            "tab" => {
                if e.keystroke.modifiers.shift {
                    w.focus_prev(cx);
                } else {
                    w.focus_next(cx);
                }
            }
            _ => return,
        }
        cx.notify();
        cx.stop_propagation();
    }
    fn content(&self, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let x = preferences::current(cx).clone();
        let tour = self.page == Page::Tour;
        let (key, title) = if tour {
            [
                ("widget", "settings.widget"),
                ("train", "widget.training"),
                ("capture", "settings.capture"),
                ("engine", "settings.engine"),
                ("look", "settings.appearance"),
            ]
        } else {
            [
                ("intro", "settings.language"),
                ("look", "settings.appearance"),
                ("local", "settings.components"),
                ("hardware", "experience.hardware"),
                ("keys", "settings.keybinds"),
            ]
        }[self.step];
        let mut d = col()
            .w_full()
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr(title)),
                    )
                    .child(
                        div()
                            .font_family(theme::MONO)
                            .text_color(rgb(t.accent))
                            .child(format!("{} / 5", self.step + 1)),
                    ),
            )
            .child(div().text_color(rgb(t.subtle)).child(description(key)));
        let mut actions = row().flex_wrap();
        match key {
            "intro" => {
                for (id, name) in [
                    ("ru", "Русский"),
                    ("en", "English"),
                    ("uk", "Українська"),
                    ("lv", "Latviešu"),
                    ("be", "Беларуская"),
                    ("en-femboy", "English (Femboy)"),
                ] {
                    actions = actions.child(
                        button(
                            id,
                            name,
                            gazchess_i18n::language() == id,
                            cx,
                            move |_, _, cx| preferences::edit(cx, |p| p.language = id.into()),
                        )
                        .w(px(162.)),
                    );
                }
            }
            "look" => {
                for id in gazchess_palette::BUILTINS {
                    let p = gazchess_palette::builtin(id).unwrap();
                    actions = actions.child(
                        button(
                            id,
                            preferences::theme_name(id, cx),
                            x.theme == id,
                            cx,
                            move |_, _, cx| preferences::edit(cx, |p| p.theme = id.into()),
                        )
                        .w(px(162.))
                        .justify_between()
                        .child(
                            div()
                                .size(px(12.))
                                .rounded(px(2.))
                                .bg(rgb(p[gazchess_palette::Role::Accent].rgb24())),
                        ),
                    );
                }
            }
            "local" => {
                actions = actions.child(link("components", cx));
            }
            "hardware" => {
                let m = &power::hub(cx).machine;
                let spec = format!(
                    "{} · {} CPU · {:.1} GiB",
                    m.cpu,
                    m.cores,
                    m.ram as f64 / 1073741824.
                );
                d = d.child(div().font_family(theme::MONO).child(spec));
                actions = actions.child(link("benchmark", cx));
            }
            "keys" | "widget" | "train" | "capture" => {
                let keys: &[&str] = match key {
                    "widget" => &["open_fen", "paste_fen"],
                    "train" => &["start_training"],
                    "capture" => &["toggle_capture"],
                    _ => &["settings", "command_palette", "library"],
                };
                for id in keys {
                    let shortcut = x
                        .bindings
                        .get(*id)
                        .filter(|s| !s.is_empty())
                        .map_or("—", String::as_str);
                    d = d.child(
                        row()
                            .justify_between()
                            .child(tr(&format!("settings.{id}")))
                            .child(
                                div()
                                    .font_family(theme::MONO)
                                    .text_color(rgb(t.accent))
                                    .child(shortcut.to_owned()),
                            ),
                    );
                }
                actions = actions.child(link(
                    if key == "capture" {
                        "capture"
                    } else {
                        "keybinds"
                    },
                    cx,
                ));
            }
            _ => {
                actions = actions.child(link("engine", cx));
            }
        }
        d.child(actions)
    }
    fn changelog(&self, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let mut d = col();
        let [academy, workbench, vision] = feature_changes();
        for (version, key, description) in [
            ("1.2.2", "new", msg("amd_gpu_update").into()),
            ("1.2.1", "fixed", msg("stability_update").into()),
            ("1.2.0", "new", msg("arena_update").into()),
            ("1.1.0", "changed", msg("palette_update").into()),
            ("1.0.0", "changed", msg("narrow").into()),
            ("1.0.0", "fixed", msg("profiles").into()),
            (
                "0.10.0",
                "new",
                format!(
                    "{} · {} · {}",
                    exp("notifications"),
                    exp("config"),
                    tr("settings.updates")
                ),
            ),
            (
                "0.9.0",
                "new",
                format!(
                    "{} · PGN · {}",
                    tr("settings.library"),
                    tr("library.review")
                ),
            ),
            ("0.9.0", "fixed", msg("stored").into()),
            ("0.8.0", "new", academy),
            ("0.7.0", "new", workbench),
            ("0.6.0", "changed", vision),
            (
                "0.5.0",
                "new",
                format!(
                    "UCI · {} · {}",
                    tr("settings.components"),
                    tr("settings.benchmark")
                ),
            ),
            (
                "0.4.0",
                "new",
                format!("Pixel Sommelier · {}", tr("settings.appearance")),
            ),
            (
                "0.3.0",
                "new",
                format!(
                    "{} · TOML · {}",
                    tr("settings.title"),
                    tr("settings.language")
                ),
            ),
            ("0.2.1", "new", msg("legacy").into()),
        ] {
            d = d.child(
                row()
                    .items_start()
                    .child(
                        div()
                            .font_family(theme::MONO)
                            .w(px(68.))
                            .flex_shrink_0()
                            .child(format!("v{version}")),
                    )
                    .child(
                        div()
                            .w(px(103.))
                            .flex_shrink_0()
                            .text_color(rgb(t.accent))
                            .child(msg(key)),
                    )
                    .child(div().flex_1().child(description)),
            );
        }
        d.child(row().flex_wrap().child(button("published",msg("archive"),false,cx,|_,_,cx|cx.open_url("https://github.com/Gazyava-Technologies-LTD/gazchess/releases")))
            .child(button("mvp",format!("{} v0.2.1",msg("release")),false,cx,|_,_,cx|cx.open_url("https://github.com/Gazyava-Technologies-LTD/gazchess/releases/tag/v0.2.1"))))
    }
}
fn feature_changes() -> [String; 3] {
    [
        format!(
            "{} · {} · {}",
            tr("widget.training"),
            tr("coach.coach"),
            tr("academy.replay")
        ),
        format!(
            "{} · {}",
            tr("settings.layout_studio"),
            tr("settings.command_palette")
        ),
        format!(
            "{} · {}",
            tr("settings.capture"),
            tr("vision_benchmark.title")
        ),
    ]
}

impl Render for Guide {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = preferences::theme(cx);
        let title = match self.page {
            Page::Setup => exp("welcome"),
            Page::Tour => exp("tutorial"),
            Page::Changes => exp("changes"),
        };
        let content = if self.page == Page::Changes {
            self.changelog(cx)
        } else {
            self.content(cx)
        };
        let mut bar = row()
            .h(px(52.))
            .px(px(16.))
            .border_t_1()
            .border_color(rgb(t.rule))
            .bg(rgb(t.panel));
        if self.page != Page::Changes {
            bar = bar.child(button("skip-all", exp("skip_all"), false, cx, Self::close));
        }
        bar = bar.child(div().flex_1());
        if self.step > 0 {
            bar = bar.child(button("back", exp("back"), false, cx, |v, _, _| {
                v.step -= 1
            }));
        }
        if self.page == Page::Setup && self.step < 4 {
            bar = bar.child(button("skip", exp("skip"), false, cx, Self::next));
        }
        bar = bar.child(button(
            "next",
            exp(if self.page == Page::Changes || self.step == 4 {
                "done"
            } else {
                "next"
            }),
            true,
            cx,
            Self::next,
        ));
        div()
            .flex()
            .flex_col()
            .size_full()
            .text_size(px(13.))
            .font_family(theme::UI)
            .line_height(px(19.))
            .text_color(rgb(t.text))
            .bg(rgb(t.editor))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(banner(w, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .flex_1()
                    .min_h_0()
                    .p(px(20.))
                    .id(SharedString::from(format!("guide-{}", self.step)))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .text_color(rgb(t.accent))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(content),
            )
            .child(bar)
    }
}
pub(crate) async fn smoke(page: Page, cx: &mut AsyncApp) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    loop {
        if let Some(view) = cx.update(|cx| cx.windows().iter().find_map(|h| h.downcast::<Guide>()))
            && view.read_with(cx, |v, _| v.page == page).unwrap_or(false)
        {
            for (step, key) in match page {
                Page::Setup => &[
                    (0, "right"),
                    (1, "right"),
                    (2, "right"),
                    (3, "right"),
                    (4, "left"),
                    (3, "escape"),
                ][..],
                Page::Tour => &[
                    (0, "enter"),
                    (1, "enter"),
                    (2, "enter"),
                    (3, "enter"),
                    (4, "enter"),
                ][..],
                Page::Changes => &[(0, "escape")][..],
            } {
                cx.background_executor()
                    .timer(Duration::from_millis(85))
                    .await;
                if !view
                    .update(cx, |v, w, cx| {
                        if v.step != *step {
                            return false;
                        }
                        v.key(&crate::smoke::key(key, false), w, cx);
                        true
                    })
                    .unwrap_or(false)
                {
                    return Err(format!("guide {page:?} step {step}"));
                }
            }
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(3) {
            return Err(format!("guide {page:?} timeout"));
        }
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::{Page, VERSION, initial, resized_guide};

    #[test]
    fn only_a_scale_change_resizes_the_guide() {
        let mut scale = 100;
        assert_eq!(resized_guide(&mut scale, 100), None);
        assert_eq!(
            resized_guide(&mut scale, 150),
            Some(gpui::size(gpui::px(876.), gpui::px(621.)))
        );
        assert_eq!(resized_guide(&mut scale, 150), None);
    }
    #[test]
    fn whats_new_uses_localized_feature_names() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let original = gazchess_i18n::language();
        for language in ["ru", "lv"] {
            gazchess_i18n::set_language(language);
            let entries = super::feature_changes();
            for (index, key) in [
                (0, "coach.coach"),
                (0, "academy.replay"),
                (1, "settings.layout_studio"),
                (2, "vision_benchmark.title"),
            ] {
                let localized = super::tr(key);
                assert_ne!(localized, gazchess_i18n::tr_en(key));
                assert!(
                    entries[index].split(" · ").any(|part| part == localized),
                    "{language} {key}"
                );
            }
        }
        gazchess_i18n::set_language(original);
    }
    #[test]
    fn tour_uses_the_same_session_controls_as_the_widget() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let original = gazchess_i18n::language();
        for language in gazchess_i18n::LANGUAGES {
            gazchess_i18n::set_language(language);
            let body = super::description("capture");
            for key in ["capture.start", "capture.stop"] {
                assert!(body.contains(super::tr(key)), "{language} {key}");
            }
            assert!(!body.contains('{'));
        }
        gazchess_i18n::set_language(original);
    }
    #[test]
    fn first_run_is_distinct_from_upgrades() {
        assert_eq!(initial(None, false), Some(Page::Setup));
        assert_eq!(initial(Some(VERSION), true), None);
        assert_eq!(initial(Some("0.2.1"), false), None);
        assert_eq!(initial(Some("0.2.1"), true), Some(Page::Changes));
    }
}
