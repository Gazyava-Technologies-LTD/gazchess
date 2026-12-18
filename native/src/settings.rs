//! One native settings window per application. General preferences are shared
//! with every board. Draft shortcuts, search and confirmations stay local.
use crate::{
    about::About,
    preferences::{self, ACTIONS, current, edit, operation, store, theme},
    theme::{MONO, Theme, scaled as px},
    ui::crown,
};
use gazchess_i18n::{analysis_time, tr, tr_en};
use gazchess_settings::{Preferences, Store};
use gpui::{prelude::*, *};

pub(crate) mod catalog;
mod color;
mod compare;
mod desktop;
mod engines;
mod window;
use crate::power;
use gazchess_settings::Task as EngineTask;
pub(crate) mod display;
const SECTIONS: &[&str] = &[
    "general",
    "appearance",
    "board",
    "engine",
    "components",
    "benchmark",
    "capture",
    "recording",
    "vision_benchmark",
    "widget",
    "keybinds",
    "updates",
    "about",
];
const LANGS: &[(&str, &str)] = &[
    ("ru", "Русский"),
    ("en", "English"),
    ("uk", "Українська"),
    ("lv", "Latviešu"),
    ("be", "Беларуская"),
    ("en-femboy", "English (Femboy)"),
];

fn label(k: &str) -> &'static str {
    tr(&format!("settings.{k}"))
}
fn matches(query: &str, key: &str) -> bool {
    let k = format!("settings.{key}");
    std::iter::once(key)
        .chain(gazchess_i18n::translations(&k).iter().copied())
        .any(|name| name.to_lowercase().contains(query))
}
fn includes(query: &str, section: &str) -> bool {
    if matches(query, section)
        || (section == "updates" && crate::updates::searchable(query))
        || desktop::searchable(query, section)
        || display::searchable(query, section)
        || engines::searchable(query, section)
        || window::searchable(query, section)
        || (section == "capture" && crate::vision::searchable(query))
        || (section == "components" && crate::study::searchable(query))
        || (section == "appearance"
            && gazchess_palette::BUILTINS
                .iter()
                .any(|id| id.contains(query)))
    {
        return true;
    }
    let keys: &[&str] = match section {
        "general" => &[
            "language", "auto", "files", "open", "import", "export", "reload",
        ],
        "appearance" => &["theme", "graphite", "carbon"],
        "engine" => &["time"],
        "widget" => &["top", "remember", "exclude_from_capture"],
        "keybinds" => ACTIONS,
        _ => &[],
    };
    keys.iter().any(|key| matches(query, key))
        || (section == "general"
            && LANGS
                .iter()
                .any(|(_, name)| name.to_lowercase().contains(query)))
}

fn title() -> String {
    format!("GazChess · {}", label("title"))
}
struct Opening(bool);
impl Global for Opening {}
pub fn open(w: &Window, cx: &mut App) {
    open_impl(w, cx, None);
}
pub(crate) fn open_at(
    w: &Window,
    cx: &mut App,
    section: &'static str,
    task: EngineTask,
    add: bool,
) {
    open_impl(w, cx, Some((section, task, add)));
}
fn open_impl(w: &Window, cx: &mut App, at: Option<(&'static str, EngineTask, bool)>) {
    if cx.try_global::<Opening>().is_some_and(|s| s.0) {
        return;
    }
    let existing = cx.windows().iter().find_map(|h| h.downcast::<Settings>());
    if let Some(h) = existing
        && h.update(cx, |s, w, cx| {
            w.activate_window();
            if let Some(location) = at {
                s.go_to(location, cx);
            }
        })
        .is_ok()
    {
        return;
    }
    let display = w.display(cx);
    let id = display.as_ref().map(|d| d.id());
    let sz = size(px(720.), px(520.));
    let mut bounds = Bounds::centered(id, sz, cx);
    if let Some(d) = display {
        let screen = d.visible_bounds();
        let other = w.bounds();
        let left = other.origin.x - px(12.) - sz.width;
        let right = other.right() + px(12.);
        if left >= screen.origin.x {
            bounds.origin.x = left;
        } else if right + sz.width <= screen.right() {
            bounds.origin.x = right;
        }
    }
    let opts = WindowOptions {
        display_id: id,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(title().into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        is_resizable: false,
        window_background: crate::theme::backdrop(&current(cx).appearance),
        ..Default::default()
    };
    cx.set_global(Opening(true));
    let opened = crate::privacy::open(cx, opts, move |w, cx| {
        cx.new(|cx| {
            let mut s = Settings::new(w, cx);
            if let Some(location) = at {
                s.go_to(location, cx);
            }
            s
        })
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            eprintln!("{}: {e}", label("failure"));
        }
        cx.update(|cx| cx.set_global(Opening(false)));
    })
    .detach();
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Control {
    Close,
    Clear,
    Section(&'static str),
    Language(&'static str),
    Theme(&'static str),
    Time(u32),
    Top(bool),
    #[cfg(windows)]
    Exclude(bool),
    Remember(bool),
    Reset,
    Apply,
    Cancel,
    Folder,
    Editor,
    Guide(crate::guide::Page),
    Desktop(desktop::OptionKey),
    Import,
    Export,
    Reload,
    Record(&'static str),
    Unbind(&'static str),
    Restore(&'static str),
}
enum Pending {
    Reset(&'static str),
    Replace {
        action: &'static str,
        other: String,
        key: String,
    },
}
fn reset(p: &mut Preferences, section: &str) {
    let d = Preferences::default();
    match section {
        "general" => {
            p.language = d.language;
            desktop::reset_general(p);
        }
        "appearance" => {
            p.theme = d.theme;
            p.appearance = d.appearance;
        }
        "board" => p.board = d.board,
        "capture" => p.capture = d.capture,
        "widget" => {
            p.always_on_top = d.always_on_top;
            p.exclude_from_capture = false;
            p.experience.close_to_tray = false;
            p.experience.minimize_to_tray = false;
            p.remember_position = d.remember_position;
            p.remember_sizes = d.remember_sizes;
            p.snap_distance = d.snap_distance;
            p.snap_edges = d.snap_edges;
        }
        "engine" => {
            p.analysis_ms = d.analysis_ms;
            let refs = std::mem::take(&mut p.engines.external);
            p.engines = d.engines;
            p.engines.external = refs;
        }
        "keybinds" => p.bindings = d.bindings,
        _ => {}
    }
}
fn conflict(p: &Preferences, action: &str, key: &str) -> Option<String> {
    if key.is_empty() {
        return None;
    }
    p.bindings
        .iter()
        .find(|(k, v)| k.as_str() != action && v.as_str() == key)
        .map(|(k, _)| k.clone())
}

pub(crate) struct Settings {
    search: FocusHandle,
    cleanup: Option<bool>,
    section: &'static str,
    query: String,
    recording: Option<&'static str>,
    pending: Option<Pending>,
    invalid: bool,
    file_error: Option<String>,
    task: EngineTask,
    compare: compare::Comparison,
    confirmation_action: Option<power::Action>,
    fonts: display::FontPicker,
    colors: Option<color::ColorEditor>,
    set_preview: Option<(crate::pieces::Set, std::sync::Arc<RenderImage>)>,
    ticket: u64,
    installing: bool,
    art_error: Option<String>,
    saving: Option<String>,
    about: Option<Entity<About>>,
}
impl Settings {
    fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.focus_handle().tab_stop(true);
        search.focus(w, cx);
        cx.observe_global_in::<preferences::Active>(w, |s, w, cx| {
            w.set_window_title(&title());
            let sz = size(px(720.), px(520.));
            if w.viewport_size() != sz {
                w.resize(sz);
                crate::platform::keep_visible(w);
            }
            crate::theme::effects(w, &current(cx).appearance);
            s.pending = None;
            s.choose_match(cx);
            cx.notify();
        })
        .detach();
        cx.on_release(|_, cx| {
            if preferences::installed(cx) {
                crate::vision::close(cx);
                crate::recording::cancel(cx);
                crate::vision_benchmark::cancel(cx);
                operation(cx, Store::cancel_import);
                cx.global_mut::<crate::theme_store::ThemeStore>().cancel();
            }
        })
        .detach();
        Self {
            search,
            section: "general",
            cleanup: None,
            query: String::new(),
            recording: None,
            pending: None,
            invalid: false,
            file_error: None,
            task: EngineTask::Manual,
            compare: Default::default(),
            confirmation_action: None,
            fonts: Default::default(),
            colors: None,
            set_preview: None,
            ticket: 0,
            installing: false,
            art_error: None,
            saving: None,
            about: None,
        }
    }

    fn select(&mut self, section: &'static str, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.colors {
            e.stop_edit();
        }
        self.fonts.dismiss();
        self.section = section;
        self.cleanup = None;
        if section == "capture" {
            crate::vision::refresh_sources(cx);
        }
        self.confirmation_action = None;
        self.invalid = false;
        self.recording = None;
        if section == "engine" {
            self.check_options(cx);
        }
        if section == "about" {
            self.about.get_or_insert_with(|| cx.new(About::new));
        } else {
            self.about = None;
        }
    }
    fn choose_match(&mut self, cx: &mut Context<Self>) {
        let q = self.query.trim().to_lowercase();
        if !includes(&q, self.section) {
            if let Some(section) = SECTIONS.iter().find(|s| includes(&q, s)) {
                self.select(section, cx);
            } else {
                self.select("general", cx);
            }
        }
    }

    fn assign(&mut self, action: &'static str, key: String, cx: &mut Context<Self>) {
        self.recording = None;
        self.invalid = false;
        if let Some(other) = conflict(current(cx), action, &key) {
            self.pending = Some(Pending::Replace { action, other, key });
        } else {
            edit(cx, |p| {
                p.bindings.insert(action.into(), key);
            });
        }
    }

    pub(crate) fn act(&mut self, action: Control, w: &mut Window, cx: &mut Context<Self>) {
        use Control::*;
        self.invalid = false;
        self.recording = None;
        self.file_error = None;
        match action {
            Close => {
                w.remove_window();
                return;
            }
            Clear => {
                self.query.clear();
                self.search.focus(w, cx);
            }
            Desktop(cmd) => desktop::apply(self, cmd, cx),
            Guide(page) => crate::guide::request(page, cx),
            Editor => crate::config_editor::open(w, cx),
            Section(section) => self.select(section, cx),
            Language(lang) => edit(cx, |p| p.language = lang.into()),
            Theme(name) => edit(cx, |p| p.theme = name.into()),
            Time(ms) => edit(cx, |p| p.analysis_ms = ms),
            Top(v) => edit(cx, |p| p.always_on_top = v),
            #[cfg(windows)]
            Exclude(v) => edit(cx, |p| p.exclude_from_capture = v),
            Remember(v) => edit(cx, |p| p.remember_position = v),
            Reset => self.pending = Some(Pending::Reset(self.section)),
            Record(action) => {
                self.recording = Some(action);
                self.search.focus(w, cx);
            }
            Restore(action) => {
                self.assign(action, Preferences::default().bindings[action].clone(), cx)
            }
            Unbind(action) => self.assign(action, String::new(), cx),
            Apply => match self.pending.take() {
                Some(Pending::Reset(section)) => {
                    self.dismiss_preview(cx);
                    edit(cx, |p| reset(p, section))
                }
                Some(Pending::Replace { action, other, key }) => edit(cx, |p| {
                    p.bindings.insert(other, String::new());
                    p.bindings.insert(action.into(), key);
                }),
                None => operation(cx, Store::apply_import),
            },
            Cancel => {
                self.pending = None;
                operation(cx, Store::cancel_import);
            }
            Reload => operation(cx, Store::reload),
            Folder => cx.open_with_system(store(cx).config_dir()),
            Import => {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(label("import").into()),
                });
                cx.spawn(async move |view, cx| {
                    if let Ok(result) = paths.await {
                        let _ = view.update(cx, |s, cx| {
                            match result {
                                Ok(Some(mut list)) => {
                                    if let Some(path) = list.pop() {
                                        operation(cx, |t| t.import(path));
                                    }
                                }
                                Err(e) => s.file_error = Some(e.to_string()),
                                _ => {}
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            Export => {
                let path = cx.prompt_for_new_path(store(cx).config_dir(), Some("gazchess.toml"));
                cx.spawn(async move |view, cx| {
                    if let Ok(result) = path.await {
                        let _ = view.update(cx, |s, cx| {
                            match result {
                                Ok(Some(path)) => operation(cx, |t| t.export(path)),
                                Err(e) => s.file_error = Some(e.to_string()),
                                _ => {}
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }

    pub(crate) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.section == "appearance" && self.editor_key(e, w, cx) {
            cx.stop_propagation();
            return;
        }
        let k = &e.keystroke;
        let key = k.key.as_str();
        let m = k.modifiers;
        if let Some(action) = self.recording {
            if !e.is_held {
                if key == "escape" {
                    self.recording = None;
                    self.invalid = false;
                } else if let Some(binding) = preferences::binding(k) {
                    self.assign(action, binding, cx);
                } else {
                    self.invalid = true;
                }
            }
        } else if key == "escape" && self.cleanup.is_some() {
            self.cleanup = None;
            cx.notify();
        } else if key == "escape" && self.confirmation_action.is_some() {
            self.confirmation_action = None;
            cx.notify();
        } else if key == "tab" {
            if m.shift {
                w.focus_prev(cx);
            } else {
                w.focus_next(cx);
            }
        } else if self.pending.is_some() || store(cx).preview().is_some() {
            if !e.is_held && key == "escape" {
                self.act(Control::Cancel, w, cx);
            }
        } else if key == "escape"
            && !e.is_held
            && (self.fonts.dismiss() || self.dismiss_preview(cx))
        {
            cx.notify();
        } else if key == "escape" && !e.is_held {
            self.act(
                if self.query.is_empty() {
                    Control::Close
                } else {
                    Control::Clear
                },
                w,
                cx,
            );
        } else if m.control && m.shift && !m.alt && key.eq_ignore_ascii_case("d") && !e.is_held {
            crate::developer::open(w, cx);
        } else if m.control && key == "f" {
            self.search.focus(w, cx);
        } else if self.search.is_focused(w) {
            if key == "backspace" {
                self.query.pop();
            } else if m.control && key == "v" {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.query
                        .extend(text.chars().filter(|c| !c.is_control()).take(96));
                }
            } else if !m.control
                && !m.alt
                && !m.platform
                && let Some(chars) = &k.key_char
            {
                self.query.extend(chars.chars().filter(|c| !c.is_control()));
            }
            self.query.truncate(
                self.query
                    .char_indices()
                    .nth(96)
                    .map_or(self.query.len(), |(i, _)| i),
            );
            self.choose_match(cx);
        }
        cx.stop_propagation();
        cx.notify();
    }
}
fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .flex_shrink_0()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn space() -> Div {
    div().flex_1()
}
fn small(t: Theme) -> Div {
    div().text_size(px(11.5)).text_color(rgb(t.subtle))
}
fn rule(t: Theme) -> Div {
    div().h(px(1.)).bg(rgb(t.rule)).flex_shrink_0()
}

fn button(action: Control, active: bool, cx: &mut Context<Settings>) -> Stateful<Div> {
    let t = theme(cx);
    row()
        .h(px(28.))
        .px(px(8.))
        .justify_center()
        .rounded(px(3.))
        .whitespace_nowrap()
        .border(px(current(cx).appearance.border as f32))
        .bg(rgb(if active {
            t.selected
        } else {
            t.color(gazchess_palette::Role::Button)
        }))
        .border_color(rgb(if active { t.accent } else { t.rule }))
        .id(SharedString::from(format!("{action:?}")))
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .hover(move |b| {
            b.bg(rgb(t.color(gazchess_palette::Role::Hover)))
                .border_color(rgb(t.subtle))
        })
        .active(move |b| b.bg(rgb(t.color(gazchess_palette::Role::Pressed))))
        .focus_visible(move |b| {
            b.border_2()
                .border_color(rgb(t.color(gazchess_palette::Role::Focus)))
        })
        .on_click(cx.listener(move |s, _, w, cx| s.act(action, w, cx)))
        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                if !e.is_held {
                    s.act(action, w, cx);
                }
            }
        }))
}
fn reset_button(action: Control, cx: &mut Context<Settings>) -> Stateful<Div> {
    button(action, false, cx)
        .text_size(px(11.5))
        .text_color(rgb(theme(cx).subtle))
        .child(label("setting_reset"))
}
fn heading(text: &str, action: Control, cx: &mut Context<Settings>) -> Div {
    row()
        .h(px(32.))
        .child(div().font_weight(FontWeight::MEDIUM).child(label(text)))
        .child(space())
        .child(reset_button(action, cx))
}

fn show_language(lang: &str) -> &'static str {
    LANGS
        .iter()
        .find(|(id, _)| *id == lang)
        .map_or_else(|| label("auto"), |(_, name)| name)
}
fn toggle(value: bool) -> &'static str {
    label(if value { "enabled" } else { "disabled" })
}
fn differences(a: &Preferences, b: &Preferences) -> Vec<String> {
    let mut changes = vec![];
    let mut field = |key: &str, old: &str, new: &str| {
        if old != new {
            let value = |v: &str| {
                if v.is_empty() {
                    "—".to_string()
                } else {
                    v.to_owned()
                }
            };
            changes.push(format!(
                "{}    {}  →  {}",
                label(key),
                value(old),
                value(new)
            ));
        }
    };
    field(
        "language",
        show_language(&a.language),
        show_language(&b.language),
    );
    field("theme", &a.theme, &b.theme);
    field(
        "time",
        &analysis_time(a.analysis_ms),
        &analysis_time(b.analysis_ms),
    );
    field(
        "exclude_from_capture",
        toggle(a.exclude_from_capture),
        toggle(b.exclude_from_capture),
    );
    field("top", toggle(a.always_on_top), toggle(b.always_on_top));
    field(
        "remember",
        toggle(a.remember_position),
        toggle(b.remember_position),
    );
    for (name, value) in &b.bindings {
        field(name, a.bindings.get(name).map_or("", String::as_str), value);
    }
    changes.extend(crate::vision::differences(&a.capture, &b.capture));
    changes.extend(display::differences(a, b));
    changes.extend(engines::differences(a, b));
    changes.extend(window::differences(a, b));
    changes.extend(desktop::differences(a, b));
    changes
}

impl Settings {
    fn page(&self, q: &str, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let p = current(cx).clone();
        let mut d = col()
            .gap(px(4. + p.appearance.spacing as f32))
            .flex_shrink_0();
        if self.confirmation_action.is_some() {
            return self.confirm_job(cx);
        }
        if !includes(q, self.section) {
            return d.child(small(t).child(label("empty")));
        }
        let full = matches(q, self.section);
        let show = |k: &str| full || matches(q, k);
        match self.section {
            "general" => {
                let mut languages = col().gap(px(4.));
                let options = std::iter::once(("auto", label("auto")))
                    .chain(LANGS.iter().copied())
                    .collect::<Vec<_>>();
                for pair in options.chunks(2) {
                    let mut line = row();
                    for &(code, name) in pair {
                        let selected = code == p.language;
                        let suffix = if code == "auto" {
                            gazchess_i18n::language()
                        } else {
                            code
                        };
                        line = line.child(
                            button(Control::Language(code), selected, cx)
                                .w(px(224.))
                                .justify_start()
                                .child(div().size(px(6.)).rounded_full().bg(rgb(if selected {
                                    t.accent
                                } else {
                                    t.rule
                                })))
                                .child(name)
                                .child(space())
                                .child(small(t).font_family(MONO).child(suffix)),
                        );
                    }
                    languages = languages.child(line);
                }
                let mode = if store(cx).portable() {
                    "Portable"
                } else {
                    "Standard"
                };
                let path = store(cx).config_dir().display().to_string();
                d = d
                    .child(heading("language", Control::Language("auto"), cx))
                    .child(languages)
                    .child(rule(t))
                    .child(
                        row()
                            .child(label("files"))
                            .child(space())
                            .child(small(t).font_family(MONO).child(mode)),
                    )
                    .child(small(t).font_family(MONO).child(path))
                    .child(
                        row()
                            .flex_wrap()
                            .child(button(Control::Folder, false, cx).child(label("open")))
                            .child(button(Control::Import, false, cx).child(label("import")))
                            .child(button(Control::Export, false, cx).child(label("export")))
                            .child(button(Control::Reload, false, cx).child(label("reload"))),
                    );
                d = d.child(
                    row().child(button(Control::Editor, false, cx).child(tr("experience.config"))),
                );
                use crate::guide::Page;
                d = d.child(
                    row().flex_wrap().children(
                        [
                            (Page::Setup, "experience.setup"),
                            (Page::Tour, "experience.tutorial"),
                            (Page::Changes, "experience.changes"),
                        ]
                        .into_iter()
                        .map(|(page, key)| button(Control::Guide(page), false, cx).child(tr(key))),
                    ),
                );
                d = d.child(desktop::general(self.cleanup, cx));
                if let Some(path) = store(cx).exported() {
                    d = d.child(small(t).child(format!(
                        "{} · {}",
                        label("exported"),
                        path.display()
                    )));
                }
            }
            "appearance" => d = d.child(self.styles(cx)),
            "board" => d = d.child(self.board_page(cx)),
            "widget" => {
                for (key, value, change, default) in [
                    (
                        "top",
                        p.always_on_top,
                        Control::Top(!p.always_on_top),
                        Control::Top(true),
                    ),
                    (
                        "remember",
                        p.remember_position,
                        Control::Remember(!p.remember_position),
                        Control::Remember(true),
                    ),
                ] {
                    if show(key) {
                        d = d.child(
                            row()
                                .child(label(key))
                                .child(space())
                                .child(button(change, value, cx).child(toggle(value)))
                                .child(reset_button(default, cx)),
                        );
                    }
                }
                if show("exclude_from_capture") {
                    #[cfg(windows)]
                    {
                        let enabled = p.exclude_from_capture;
                        d = d
                            .child(
                                row()
                                    .child(label("exclude_from_capture"))
                                    .child(space())
                                    .child(
                                        button(Control::Exclude(!enabled), enabled, cx)
                                            .child(toggle(enabled)),
                                    )
                                    .child(reset_button(Control::Exclude(false), cx)),
                            )
                            .child(small(t).child(label("capture_limits")));
                    }
                    #[cfg(target_os = "linux")]
                    {
                        d = d.child(small(t).child(label("capture_linux")));
                    }
                }
                d = d.child(self.window_settings(cx)).child(desktop::tray(cx));
            }
            "engine" => {
                let mut times = row();
                for ms in [300, 900, 2500] {
                    times = times.child(
                        button(Control::Time(ms), p.analysis_ms == ms, cx)
                            .w(px(98.))
                            .font_family(MONO)
                            .child(analysis_time(ms)),
                    );
                }
                d = d
                    .child(heading("time", Control::Time(900), cx))
                    .child(times)
                    .child(self.engines(cx));
            }
            "updates" => d = d.child(crate::updates::panel(cx)),
            "components" => d = d.child(self.components(cx)),
            "capture" => d = d.child(crate::vision::panel(cx)),
            "recording" => d = d.child(crate::recording::panel(cx)),
            "vision_benchmark" => d = d.child(crate::vision_benchmark::panel(cx)),
            "benchmark" => d = d.child(self.jobs(cx)).child(self.comparison(cx)),
            "keybinds" => {
                d = d.gap(px(6.)).child(small(t).child(label("keys_help")));
                if self.invalid {
                    d = d.child(div().text_color(rgb(t.warning)).child(label("invalid")));
                }
                for &action in ACTIONS {
                    if !show(action) {
                        continue;
                    }
                    let recording = self.recording == Some(action);
                    let key = if recording {
                        label("edit")
                    } else {
                        p.bindings[action].as_str()
                    };
                    let text = if key.is_empty() { "—" } else { key };
                    let mut line = row().h(px(32.)).child(label(action)).child(space()).child(
                        button(Control::Record(action), recording, cx)
                            .min_w(px(84.))
                            .font_family(MONO)
                            .child(text.to_owned()),
                    );
                    if !recording {
                        line = line
                            .child(
                                button(Control::Unbind(action), false, cx)
                                    .text_size(px(11.5))
                                    .child(label("unbind")),
                            )
                            .child(reset_button(Control::Restore(action), cx));
                    } else {
                        line = line.child(button(Control::Cancel, false, cx).child(label("no")));
                    }
                    d = d.child(line);
                }
            }
            "about" => {
                if let Some(view) = self.about.as_ref() {
                    d = d.child(view.clone());
                }
            }
            _ => {}
        }
        d
    }
    fn confirmation(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let p = current(cx);
        let mut next = p.clone();
        let heading = match self.pending.as_ref() {
            Some(Pending::Reset(section)) => {
                reset(&mut next, section);
                label("reset")
            }
            Some(Pending::Replace { action, other, key }) => {
                next.bindings.insert(other.clone(), String::new());
                next.bindings.insert((*action).into(), key.clone());
                label("conflict")
            }
            None => {
                if let Some(imp) = store(cx).preview() {
                    next = imp.clone();
                }
                label("import")
            }
        };
        let changes = differences(p, &next);
        col()
            .size_full()
            .gap(px(12.))
            .p(px(16.))
            .child(
                row()
                    .child(heading)
                    .child(space())
                    .child(if changes.is_empty() {
                        label("same")
                    } else {
                        label("confirm")
                    }),
            )
            .child(rule(t))
            .child(
                col()
                    .id("changes")
                    .overflow_y_scroll()
                    .flex_1()
                    .gap(px(6.))
                    .children(
                        changes
                            .iter()
                            .map(|text| div().flex_shrink_0().child(text.clone())),
                    ),
            )
            .child(
                row()
                    .child(space())
                    .child(button(Control::Cancel, false, cx).child(label("no")))
                    .when(!changes.is_empty(), |r| {
                        r.child(button(Control::Apply, true, cx).child(label("yes")))
                    }),
            )
    }
}

impl Render for Settings {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::measure::settings(self.search.is_focused(w), w, cx);
        let catalog = cx.global_mut::<crate::theme_store::ThemeStore>();
        if let Some(theme) = catalog.preview.take() {
            self.colors = Some(color::ColorEditor::new(theme));
            self.saving = None;
        } else if !catalog.saving
            && let Some(previous) = self.saving.take()
            && previous != current(cx).theme
        {
            self.colors = None;
        }
        let t = theme(cx);
        let q = self.query.trim().to_lowercase();
        let a = current(cx).appearance.clone();
        let (font, size, weight) = crate::theme::font(0, 12.5);
        let mut root = col()
            .size_full()
            .bg(crate::theme::surface(&a, t.editor))
            .rounded(px(a.radius as f32))
            .opacity(a.opacity as f32 / 100.)
            .overflow_hidden()
            .when(a.shadows, |d| d.shadow_lg())
            .font_family(font)
            .font_weight(weight)
            .text_size(size.min(px(16.)))
            .line_height(size.clamp(px(17.), px(20.)))
            .text_color(rgb(t.text))
            .on_drop(cx.listener(|s, f: &ExternalPaths, _, cx| s.drop_file(f, cx)))
            .on_key_down(cx.listener(Self::key))
            .child(
                row()
                    .h(px(28.))
                    .bg(crate::theme::chrome(&a, t.chrome, false))
                    .border_b_1()
                    .border_color(rgb(t.rule))
                    .child(
                        row()
                            .pl(px(8.))
                            .h_full()
                            .flex_1()
                            .window_control_area(WindowControlArea::Drag)
                            .when(cfg!(target_os = "linux"), |r| {
                                r.on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
                            })
                            .child(crown(19., w.scale_factor()))
                            .child(div().font_family(MONO).child("GazChess"))
                            .child(small(t).child(format!("/  {}", label("title")))),
                    )
                    .child(
                        button(Control::Close, false, cx)
                            .border_0()
                            .bg(rgb(t.chrome))
                            .child(label("close"))
                            .child("×"),
                    ),
            );
        if self.pending.is_some() || store(cx).preview().is_some() {
            if !self.search.contains_focused(w, cx) {
                self.search.focus(w, cx);
            }
            return root
                .track_focus(&self.search)
                .child(self.confirmation(cx).flex_1().min_h_0());
        }
        let focused = self.search.is_focused(w)
            && self.recording.is_none()
            && !self
                .colors
                .as_ref()
                .is_some_and(color::ColorEditor::editing);
        let mut search = row()
            .h(px(44.))
            .px(px(12.))
            .bg(crate::theme::chrome(&a, t.panel, true))
            .border_b(px(a.border as f32))
            .border_color(rgb(t.rule));
        search = search.child(
            row()
                .h(px(28.))
                .flex_1()
                .min_w_0()
                .px(px(8.))
                .rounded(px(3.))
                .bg(rgb(t.editor))
                .border_1()
                .border_color(rgb(if focused { t.accent } else { t.rule }))
                .id("search")
                .track_focus(&self.search)
                .cursor_text()
                .on_click(cx.listener(|s, _, w, cx| {
                    s.recording = None;
                    if let Some(e) = &mut s.colors {
                        e.stop_edit();
                    }
                    s.search.focus(w, cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(rgb(if q.is_empty() { t.subtle } else { t.text }))
                        .child(if self.query.is_empty() {
                            label("search").to_owned()
                        } else {
                            self.query.clone()
                        }),
                )
                .child(small(t).font_family(MONO).child("Ctrl+F")),
        );
        if !self.query.is_empty() {
            search = search.child(button(Control::Clear, false, cx).child(label("clear")));
        }
        root = root.child(search);
        if let Some(err) = self
            .file_error
            .as_deref()
            .or_else(|| store(cx).error())
            .map(str::to_owned)
        {
            root = root.child(
                row()
                    .px(px(12.))
                    .py(px(6.))
                    .bg(rgb(t.panel))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_color(rgb(t.warning)).child(label("failure")))
                            .child(
                                small(t)
                                    .id("settings-error")
                                    .max_h(px(68.))
                                    .overflow_y_scroll()
                                    .child(err),
                            ),
                    )
                    .child(button(Control::Reload, false, cx).child(label("reload")))
                    .child(button(Control::Export, false, cx).child(label("export"))),
            );
        }
        let mut nav = col()
            .gap(px(4.))
            .p(px(8.))
            .w(px(166.))
            .flex_shrink_0()
            .bg(crate::theme::chrome(&a, t.panel, true))
            .border_r(px(a.border as f32))
            .border_color(rgb(t.rule));
        for &section in SECTIONS.iter().filter(|s| includes(&q, s)) {
            if section == "about" {
                nav = nav.child(space());
            }
            let active = self.section == section;
            nav = nav.child(
                button(Control::Section(section), active, cx)
                    .h(px(29.))
                    .px(px(4.))
                    .gap(px(5.))
                    .justify_start()
                    .border_0()
                    .child(div().h(px(14.)).w(px(2.)).bg(rgb(if active {
                        t.accent
                    } else {
                        t.rule
                    })))
                    .child(div().flex_1().min_w_0().truncate().child(label(section)))
                    .tooltip(move |_, cx| {
                        cx.new(|_| crate::ui::Hint(label(section).into())).into()
                    }),
            );
        }
        let mut page = col().flex_1().min_w_0();
        if self.section != "about" && includes(&q, self.section) {
            page = page.child(
                row()
                    .px(px(16.))
                    .h(px(48.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label(self.section)),
                    )
                    .child(space())
                    .when(
                        self.confirmation_action.is_none()
                            && !matches!(
                                self.section,
                                "benchmark"
                                    | "components"
                                    | "recording"
                                    | "vision_benchmark"
                                    | "updates"
                            ),
                        |d| d.child(button(Control::Reset, false, cx).child(label("reset"))),
                    ),
            );
        }
        page = page.child(
            col()
                .flex_1()
                .min_h_0()
                .px(px(16.))
                .py(px(12.))
                .id(SharedString::from(format!(
                    "{}-{}-{}-{}",
                    self.section,
                    self.confirmation_action.is_some(),
                    self.colors.is_some(),
                    self.set_preview.is_some()
                )))
                .overflow_y_scroll()
                .child(self.page(&q, cx)),
        );
        root.child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .child(nav.id("section-nav").overflow_y_scroll())
                .child(page),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Preferences, conflict, differences, includes, reset};
    #[test]
    fn search_indexes_command_names_and_language_endonyms() {
        assert!(includes("fen", "keybinds"));
        assert!(includes("latviešu", "general"));
        assert!(includes("graphite", "appearance"));
        assert!(!includes("fen", "engine"));
    }
    #[test]
    fn shortcut_conflict_includes_reserved_commands() {
        let mut p = Preferences::default();
        assert_eq!(
            conflict(&p, "settings", "Ctrl+Shift+P").as_deref(),
            Some("command_palette")
        );
        assert_eq!(conflict(&p, "settings", "Ctrl+,"), None);
        p.bindings.insert("settings".into(), String::new());
        assert_eq!(conflict(&p, "copy_fen", ""), None);
    }
    #[test]
    fn preview_shows_only_changed_fields_and_reset_is_local() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let d = Preferences::default();
        let mut p = Preferences {
            theme: "carbon".into(),
            always_on_top: false,
            exclude_from_capture: true,
            ..Default::default()
        };
        p.bindings.insert("settings".into(), "Ctrl+P".into());
        assert_eq!(differences(&d, &p).len(), 4);
        reset(&mut p, "widget");
        assert!(p.always_on_top);
        assert!(!p.exclude_from_capture);
        assert_eq!(p.theme, "carbon");
        assert_eq!(differences(&d, &p).len(), 2);
    }
}
