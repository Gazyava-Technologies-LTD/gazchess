//! One native settings window per application. General preferences are shared
//! with every board. Draft shortcuts, search and confirmations stay local.
use crate::{
    about::About,
    preferences::{self, ACTIONS, current, edit, operation, store, theme},
    theme::{MONO, Theme, scaled as px},
    ui::title_crown,
};
use gazchess_i18n::{analysis_time, tr, tr_en};
use gazchess_settings::{Preferences, Store};
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};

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

pub(crate) struct AnalysisTime(pub u32);
impl Global for AnalysisTime {}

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

fn settings_bounds(
    requested: Size<Pixels>,
    work: Bounds<Pixels>,
    widget: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let size = size(
        requested.width.min(work.size.width),
        requested.height.min(work.size.height),
    );
    let gap = gpui::px(12.);
    let left = widget.origin.x - gap - size.width;
    let right = widget.right() + gap;
    let last_x = (work.right() - size.width).max(work.origin.x);
    let x = [left, right]
        .into_iter()
        .find(|x| (work.origin.x..=last_x).contains(x))
        .unwrap_or_else(|| {
            (work.origin.x + (work.size.width - size.width) / 2.).clamp(work.origin.x, last_x)
        });
    let last_y = (work.bottom() - size.height).max(work.origin.y);
    let y = (work.origin.y + (work.size.height - size.height) / 2.).clamp(work.origin.y, last_y);
    Bounds::new(point(x, y), size)
}

fn requested_size() -> Size<Pixels> {
    size(px(720.), px(520.))
}

fn sidebar_width(viewport: Pixels) -> Pixels {
    px(166.).min(viewport * (166. / 680.))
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
    let sz = requested_size();
    let bounds = crate::sizing::display_work_area(w, cx)
        .or_else(|| display.map(|d| d.visible_bounds()))
        .map_or_else(
            || Bounds::centered(id, sz, cx),
            |work| settings_bounds(sz, work, w.bounds()),
        );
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
            let mut s = Settings::new(w, cx, bounds.size);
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
#[derive(Debug, PartialEq, Eq)]
enum RecordedKey {
    Cancel,
    Bind(String),
    Invalid,
}

fn recorded_key(key: &Keystroke) -> RecordedKey {
    if key.key == "escape" && !key.modifiers.modified() {
        RecordedKey::Cancel
    } else {
        preferences::binding(key).map_or(RecordedKey::Invalid, RecordedKey::Bind)
    }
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
    pane_focus: FocusHandle,
    scroll: ScrollHandle,
    scroll_page: Option<(&'static str, bool, bool, bool)>,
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
    window_size: Size<Pixels>,
    resizing: bool,
}
impl Settings {
    fn fit_window(&mut self, w: &mut Window, cx: &App) {
        let Some(work) = crate::sizing::display_work_area(w, cx) else {
            return;
        };
        let target = settings_bounds(requested_size(), work, w.bounds()).size;
        if self.window_size != target {
            self.window_size = target;
            self.resizing = self.resizing || w.viewport_size() != target;
            if self.resizing {
                w.resize(target);
            } else {
                crate::platform::keep_visible(w);
            }
        }
    }

    fn new(w: &mut Window, cx: &mut Context<Self>, window_size: Size<Pixels>) -> Self {
        let search = cx.focus_handle().tab_stop(true);
        search.focus(w, cx);
        cx.observe_global_in::<preferences::Active>(w, |s, w, cx| {
            w.set_window_title(&title());
            s.fit_window(w, cx);
            crate::theme::effects(w, &current(cx).appearance);
            s.pending = None;
            s.choose_match(cx);
            cx.notify();
        })
        .detach();
        cx.observe_window_bounds(w, |s, w, cx| {
            s.fit_window(w, cx);
            let viewport = w.viewport_size();
            if s.resizing
                && (s.window_size.width - viewport.width).abs() <= gpui::px(1.)
                && (s.window_size.height - viewport.height).abs() <= gpui::px(1.)
            {
                s.resizing = false;
                crate::platform::keep_visible(w);
            }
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
            pane_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            scroll_page: None,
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
            window_size,
            resizing: false,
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
            Time(ms) => {
                edit(cx, |p| p.analysis_ms = ms);
                cx.set_global(AnalysisTime(ms));
            }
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
        if let Some(action) = self.recording {
            self.record_key(action, e, cx);
        } else {
            self.active_key(e, w, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn active_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.section == "appearance" && self.editor_key(e, w, cx) {
            return;
        }
        let k = &e.keystroke;
        let key = k.key.as_str();
        let m = k.modifiers;
        if key == "escape" && self.cleanup.is_some() {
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
            if self.section == "appearance" {
                self.edit_focused_color(w, cx);
            }
            w.dispatch_action(Box::new(RevealFocused), cx);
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
    }

    fn record_key(&mut self, action: &'static str, e: &KeyDownEvent, cx: &mut Context<Self>) {
        if !e.is_held {
            match recorded_key(&e.keystroke) {
                RecordedKey::Cancel => {
                    self.recording = None;
                    self.invalid = false;
                }
                RecordedKey::Bind(binding) => self.assign(action, binding, cx),
                RecordedKey::Invalid => self.invalid = true,
            }
        }
    }
}
actions!(settings, [RevealFocused]);

fn reveal_offset(viewport: Bounds<Pixels>, control: Bounds<Pixels>) -> Pixels {
    if control.top() < viewport.top() || control.size.height > viewport.size.height {
        viewport.top() - control.top()
    } else {
        (viewport.bottom() - control.bottom()).min(gpui::px(0.))
    }
}

fn reveal_on_tab(control: Stateful<Div>, cx: &Context<Settings>) -> Stateful<Div> {
    let geometry = Rc::new(Cell::new(None));
    let measured = geometry.clone();
    control
        .child(
            canvas(
                move |bounds, _, _| measured.set(Some(bounds)),
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .on_action(cx.listener(move |s, _: &RevealFocused, w, cx| {
            if s.pane_focus.contains_focused(w, cx)
                && let Some(bounds) = geometry.get()
            {
                let delta = reveal_offset(s.scroll.bounds(), bounds);
                if delta != gpui::px(0.) {
                    let mut offset = s.scroll.offset();
                    offset.y += delta;
                    s.scroll.set_offset(offset);
                    cx.notify();
                }
            }
        }))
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

fn button_id(action: Control, reset: bool) -> SharedString {
    if reset {
        format!("reset-{action:?}").into()
    } else {
        format!("{action:?}").into()
    }
}

fn button(action: Control, active: bool, cx: &mut Context<Settings>) -> Stateful<Div> {
    action_button(action, button_id(action, false), active, cx)
}

fn action_button(
    action: Control,
    id: SharedString,
    active: bool,
    cx: &mut Context<Settings>,
) -> Stateful<Div> {
    let t = theme(cx);
    let control = row()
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
        .id(id)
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
        }));
    reveal_on_tab(control, cx)
}
fn reset_button(action: Control, cx: &mut Context<Settings>) -> Stateful<Div> {
    action_button(action, button_id(action, true), false, cx)
        .text_size(px(11.5))
        .text_color(rgb(theme(cx).subtle))
        .child(label("setting_reset"))
}
fn heading(text: &str, action: Control, cx: &mut Context<Settings>) -> Div {
    row()
        .h(px(32.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(label(text)),
        )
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
                    let mut line = row().flex_wrap();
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
                                .max_w(relative(1.))
                                .justify_start()
                                .child(div().size(px(6.)).rounded_full().bg(rgb(if selected {
                                    t.accent
                                } else {
                                    t.rule
                                })))
                                .child(div().flex_1().min_w_0().truncate().child(name))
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
                                .flex_wrap()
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
                                    .flex_wrap()
                                    .child(label("exclude_from_capture"))
                                    .child(space())
                                    .child(
                                        button(Control::Exclude(!enabled), enabled, cx)
                                            .child(toggle(enabled)),
                                    )
                                    .child(reset_button(Control::Exclude(false), cx)),
                            )
                            .child(small(t).child(label("capture_limits")))
                            .when(crate::privacy::capture_failed(cx), |d| {
                                d.child(
                                    small(t)
                                        .text_color(rgb(t.warning))
                                        .child(label("capture_failed")),
                                )
                            });
                    }
                    #[cfg(target_os = "linux")]
                    {
                        d = d.child(small(t).child(label("capture_linux")));
                    }
                }
                d = d.child(self.window_settings(cx)).child(desktop::tray(cx));
            }
            "engine" => {
                let mut times = row().flex_wrap();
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
                    let mut line = row()
                        .min_h(px(32.))
                        .flex_wrap()
                        .child(label(action))
                        .child(space())
                        .child(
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
                    .flex_wrap()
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
                    .min_h_0()
                    .gap(px(6.))
                    .children(
                        changes
                            .iter()
                            .map(|text| div().flex_shrink_0().child(text.clone())),
                    ),
            )
            .child(
                row()
                    .flex_wrap()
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
            self.ticket += 1;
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
                            .min_w_0()
                            .window_control_area(WindowControlArea::Drag)
                            .when(cfg!(target_os = "linux"), |r| {
                                r.on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
                            })
                            .child(title_crown(t.accent))
                            .child(div().font_family(MONO).child("GazChess"))
                            .child(
                                small(t)
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("/  {}", label("title"))),
                            ),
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
                        .min_w_0()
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
                    .flex_wrap()
                    .px(px(12.))
                    .py(px(6.))
                    .bg(rgb(t.panel))
                    .child(
                        col()
                            .flex_1()
                            .min_w(px(160.).min(w.viewport_size().width * 0.5))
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
            .w(sidebar_width(w.viewport_size().width))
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
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label(self.section)),
                    )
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
        let scroll_page = (
            self.section,
            self.confirmation_action.is_some(),
            self.colors.is_some(),
            self.set_preview.is_some(),
        );
        if self.scroll_page != Some(scroll_page) {
            self.scroll_page = Some(scroll_page);
            self.scroll = ScrollHandle::new();
        }
        let pane_focus = self.pane_focus.clone();
        page = page.child(
            col()
                // Include the pane in the focus path without making it a mouse target.
                .on_children_prepainted(move |_, w, cx| w.set_focus_handle(&pane_focus, cx))
                .flex_1()
                .min_w_0()
                .min_h_0()
                .px(px(16.))
                .py(px(12.))
                .id(SharedString::from(format!(
                    "{}-{}-{}-{}",
                    scroll_page.0, scroll_page.1, scroll_page.2, scroll_page.3
                )))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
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

pub(crate) async fn smoke_tab_scroll(
    view: WindowHandle<Settings>,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    view.update(cx, |s, w, cx| {
        s.act(Control::Section("keybinds"), w, cx);
        s.search.focus(w, cx);
    })
    .map_err(|e| e.to_string())?;
    let timer = cx.background_executor().clone();
    timer.timer(std::time::Duration::from_millis(32)).await;
    for backward in [false, true] {
        let mut tab = crate::smoke::key("tab", false);
        tab.keystroke.modifiers.shift = backward;
        let start = view
            .read_with(cx, |s, _| s.scroll.offset().y)
            .map_err(|e| e.to_string())?;
        let mut moved = false;
        for _ in 0..80 {
            view.update(cx, |s, w, cx| s.key(&tab, w, cx))
                .map_err(|e| e.to_string())?;
            timer.timer(std::time::Duration::from_millis(16)).await;
            let offset = view
                .read_with(cx, |s, _| s.scroll.offset().y)
                .map_err(|e| e.to_string())?;
            if (backward && offset > start + px(32.)) || (!backward && offset < start - px(100.)) {
                moved = true;
                break;
            }
        }
        if !moved {
            return Err(format!(
                "Settings keybindings did not scroll with Shift={backward}"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Control, Preferences, RecordedKey, button_id, conflict, differences, includes,
        recorded_key, reset, reveal_offset, settings_bounds, sidebar_width,
    };
    use gpui::{Bounds, Pixels, point, px, size};

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn assert_inside(bounds: Bounds<Pixels>, work: Bounds<Pixels>) {
        assert!(bounds.size.width <= work.size.width && bounds.size.height <= work.size.height);
        assert!(bounds.origin.x >= work.origin.x && bounds.origin.y >= work.origin.y);
        assert!(bounds.right() <= work.right() && bounds.bottom() <= work.bottom());
    }

    #[test]
    fn standard_settings_prefer_the_left_then_try_the_right() {
        let work = rect(0., 0., 1920., 1080.);
        let requested = size(px(720.), px(520.));
        assert_eq!(
            settings_bounds(requested, work, rect(900., 650., 280., 280.)),
            rect(168., 280., 720., 520.)
        );
        assert_eq!(
            settings_bounds(requested, work, rect(30., 0., 280., 280.)),
            rect(322., 280., 720., 520.)
        );
    }

    #[test]
    fn laptop_settings_keep_default_size_and_center_for_off_screen_widgets() {
        let work = rect(-1092., 32., 1092., 576.);
        let requested = size(px(720.), px(520.));
        for widget in [
            rect(-690., 40., 280., 280.),
            rect(-1900., 0., 280., 280.),
            rect(410., 600., 280., 280.),
        ] {
            let bounds = settings_bounds(requested, work, widget);
            assert_eq!(bounds, rect(-906., 60., 720., 520.));
            assert_inside(bounds, work);
        }
    }

    #[test]
    fn high_dpi_settings_clamp_height_and_width_to_the_work_area() {
        let requested = size(px(720.), px(520.));
        for (width, height) in [(853.33, 452.), (853.33, 480.), (682.67, 480.), (640., 440.)] {
            let work = rect(-120., 24., width, height);
            for widget in [
                rect(-120., 24., 280., 280.),
                rect(width - 400., height - 220., 280., 280.),
                rect(width * 2., -280., 280., 280.),
            ] {
                let bounds = settings_bounds(requested, work, widget);
                assert_eq!(bounds.size, size(px(width.min(720.)), px(height)));
                assert_eq!(bounds.origin.y, work.origin.y);
                assert_inside(bounds, work);
            }
        }
    }

    #[test]
    fn scaled_settings_fit_offset_and_degenerate_work_areas() {
        for scale in [1.25, 1.5] {
            let requested = size(px(720. * scale), px(520. * scale));
            let widget = rect(-800., -300., 200., 200.);
            let desktop = rect(0., 0., 1920., 1080.);
            let bounds = settings_bounds(requested, desktop, widget);
            assert_eq!(bounds.size, requested);
            assert_inside(bounds, desktop);

            for work in [
                rect(120., -40., 853.33, 480.),
                rect(120., -40., 0.25, 0.5),
                rect(120., -40., 0., 0.),
            ] {
                let bounds = settings_bounds(requested, work, widget);
                assert_eq!(bounds, work);
                assert_inside(bounds, work);
            }
        }
    }

    #[test]
    fn settings_sidebar_keeps_default_width_and_yields_space_on_smaller_windows() {
        assert_eq!(sidebar_width(px(720.)), px(166.));
        assert_eq!(sidebar_width(px(680.)), px(166.));
        assert!(sidebar_width(px(640.)) < px(166.));
        assert!(sidebar_width(px(440.)) < sidebar_width(px(640.)));
        assert_eq!(sidebar_width(px(0.)), px(0.));
    }

    #[test]
    fn setting_resets_have_distinct_ids_from_value_buttons() {
        for action in [
            Control::Language("auto"),
            Control::Time(900),
            Control::Top(true),
            Control::Remember(true),
        ] {
            assert_ne!(button_id(action, false), button_id(action, true));
        }
    }

    #[test]
    fn recording_cancels_only_on_unmodified_escape() {
        let mut key = crate::smoke::key("escape", false).keystroke;
        assert_eq!(recorded_key(&key), RecordedKey::Cancel);
        key.modifiers.shift = true;
        assert_eq!(recorded_key(&key), RecordedKey::Bind("Shift+Escape".into()));
        key.modifiers.shift = false;
        key.modifiers.control = true;
        assert_eq!(recorded_key(&key), RecordedKey::Bind("Ctrl+Escape".into()));
    }

    #[test]
    fn tab_reveal_scrolls_only_as_far_as_the_control_requires() {
        let bounds = |y, h| Bounds::new(point(px(0.), px(y)), size(px(100.), px(h)));
        let viewport = bounds(20., 100.);
        assert_eq!(reveal_offset(viewport, bounds(10., 20.)), px(10.));
        assert_eq!(reveal_offset(viewport, bounds(110., 20.)), px(-10.));
        assert_eq!(reveal_offset(viewport, bounds(40., 20.)), px(0.));
        assert_eq!(reveal_offset(viewport, bounds(35., 110.)), px(-15.));
    }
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
