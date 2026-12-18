//! The chooser stays inside the widget even at the edge of a monitor.
//! An engine is previewed by identity, not by its index in a changing catalog.
use super::px;
use super::*;
use crate::power::{self, Entry, PROFILES, msg};

#[derive(Clone, Debug, Eq, PartialEq)]
enum Item {
    Engine(String),
    Profile,
    Add,
    Arena,
    Benchmark,
    Compare,
    Settings,
}

fn items(entries: &[Entry]) -> Vec<Item> {
    entries
        .iter()
        .map(|e| Item::Engine(e.id.clone()))
        .chain([
            Item::Profile,
            Item::Add,
            Item::Arena,
            Item::Benchmark,
            Item::Compare,
            Item::Settings,
        ])
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Pane {
    List,
    Groups(usize),
    Details(usize),
    Profiles(usize),
}

const GROUPS: [&str; 3] = ["strength", "efficiency", "hardware"];

pub(crate) struct EngineMenu {
    item: Item,
    candidate: String,
    pane: Pane,
    scroll: ScrollHandle,
}

fn step(index: usize, count: usize, key: &str, shift: bool) -> usize {
    match key {
        "home" => 0,
        "end" => count - 1,
        "up" => (index + count - 1) % count,
        "tab" if shift => (index + count - 1) % count,
        _ => (index + 1) % count,
    }
}

impl EngineMenu {
    fn new(id: &str, entries: &[Entry]) -> Self {
        let scroll = ScrollHandle::new();
        if let Some(i) = entries.iter().position(|e| e.id == id) {
            scroll.scroll_to_item(i);
        }
        Self {
            item: Item::Engine(id.into()),
            candidate: id.into(),
            pane: Pane::List,
            scroll,
        }
    }

    fn highlight(&mut self, item: Item) {
        if let Item::Engine(id) = &item {
            self.candidate.clone_from(id);
        }
        self.item = item;
        self.pane = Pane::List;
    }

    fn navigate(&mut self, entries: &[Entry], key: &str, shift: bool) {
        match self.pane {
            Pane::List => {
                let items = items(entries);
                let current = items
                    .iter()
                    .position(|i| i == &self.item)
                    .unwrap_or_default();
                let next = step(current, items.len(), key, shift);
                self.highlight(items[next].clone());
                self.scroll.scroll_to_item(next);
            }
            Pane::Groups(i) => self.pane = Pane::Groups(step(i, GROUPS.len(), key, shift)),
            Pane::Profiles(i) => self.pane = Pane::Profiles(step(i, PROFILES.len(), key, shift)),
            Pane::Details(_) => {}
        }
    }

    /// Return false once all nested panels have been dismissed.
    fn back(&mut self) -> bool {
        self.pane = match self.pane {
            Pane::Details(i) => Pane::Groups(i),
            Pane::Groups(_) | Pane::Profiles(_) => Pane::List,
            Pane::List => return false,
        };
        true
    }
}

struct Geometry {
    bottom: f32,
    height: f32,
    list: f32,
    preview: f32,
}

impl Geometry {
    fn for_layout(layout: Layout) -> Self {
        match layout {
            // Wide has a row of actions below the status strip.
            Layout::Wide => Self {
                bottom: 100.,
                height: 390.,
                list: 238.,
                preview: 264.,
            },
            Layout::Compact => Self {
                bottom: 26.,
                height: 220.,
                list: 170.,
                preview: 154.,
            },
            Layout::Studio => Self {
                bottom: 26.,
                height: 425.,
                list: 238.,
                preview: 264.,
            },
            Layout::BoardOnly | Layout::Analysis | Layout::Custom => Self {
                bottom: 26.,
                height: 320.,
                list: 170.,
                preview: 154.,
            },
            Layout::Widget | Layout::Trainer => Self {
                bottom: 26.,
                height: 425.,
                list: 170.,
                preview: 154.,
            },
        }
    }
}

impl Workbench {
    pub(crate) fn toggle_engine_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.engine_menu.take().is_none() {
            let id = &preferences::current(cx)
                .engines
                .choice(self.purpose())
                .engine;
            self.engine_menu = Some(EngineMenu::new(id, &power::entries(cx)));
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn menu_select(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let task = self.purpose();
        let mut section = None;
        match &item {
            Item::Engine(id) => {
                if power::entries(cx).iter().any(|e| &e.id == id && e.ready) {
                    preferences::edit(cx, |p| p.engines.choice_mut(task).engine.clone_from(id));
                } else {
                    section = Some(if id.starts_with("user-") {
                        "engine"
                    } else {
                        "components"
                    });
                }
            }
            Item::Profile => {
                let active = &preferences::current(cx).engines.choice(task).profile;
                if let Some(menu) = &mut self.engine_menu {
                    menu.highlight(item);
                    menu.pane =
                        Pane::Profiles(PROFILES.iter().position(|p| *p == active).unwrap_or(1));
                }
                cx.notify();
                return;
            }
            Item::Add | Item::Settings => section = Some("engine"),
            Item::Arena => crate::arena::open(cx),
            Item::Benchmark | Item::Compare => section = Some("benchmark"),
        }
        self.engine_menu = None;
        if let Some(section) = section {
            settings::open_at(window, cx, section, task, item == Item::Add);
        }
        cx.notify();
    }

    fn choose_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        let task = self.purpose();
        preferences::edit(cx, |p| {
            p.engines.choice_mut(task).profile = PROFILES[index].into()
        });
        self.engine_menu = None;
        cx.notify();
    }

    pub(crate) fn menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = &mut self.engine_menu else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        match key {
            "up" | "down" | "tab" | "home" | "end" => {
                menu.navigate(&power::entries(cx), key, event.keystroke.modifiers.shift);
            }
            _ if event.is_held => return true,
            "escape" | "right" => {
                if !menu.back() && key == "escape" {
                    self.engine_menu = None;
                }
            }
            "enter" | "space" | "left" => match menu.pane {
                Pane::List if key == "left" && matches!(menu.item, Item::Engine(_)) => {
                    menu.pane = Pane::Groups(0);
                }
                Pane::List if key != "left" || menu.item == Item::Profile => {
                    let item = menu.item.clone();
                    self.menu_select(item, window, cx);
                }
                Pane::Profiles(i) if key != "left" => self.choose_profile(i, cx),
                Pane::Groups(i) if i > 0 => menu.pane = Pane::Details(i),
                Pane::Details(_) if key != "left" => {
                    menu.back();
                }
                _ => {}
            },
            _ => {
                // Global actions such as Stop remain reachable.
                self.engine_menu = None;
                cx.notify();
                return false;
            }
        }
        cx.notify();
        true
    }

    pub(super) fn status_engine(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = &self.plans[usize::from(self.phase != Phase::Manual)];
        let t = self.theme;
        let open = self.engine_menu.is_some();
        let tip = SharedString::from(format!("{} · {}", msg("engines"), current.name));
        row(20.)
            .max_w(px(if self.layout == Layout::Wide {
                204.
            } else {
                145.
            }))
            .px(px(4.))
            .gap(px(5.))
            .rounded(px(3.))
            .when(open, |d| d.bg(rgb(t.selected)))
            .text_color(rgb(if current.ready { t.text } else { t.warning }))
            .id("engine-chooser")
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
            .focus_visible(move |d| d.border_1().border_color(rgb(t.color(Role::Focus))))
            .tooltip(move |_, cx| cx.new(|_| Hint(tip.clone())).into())
            .child(icon(
                SIGNAL,
                if current.ready { t.accent } else { t.warning },
                13.,
            ))
            .child(div().truncate().child(current.name.clone()))
            .child(
                div()
                    .text_color(rgb(t.subtle))
                    .child(if open { "▾" } else { "▴" }),
            )
            .on_click(cx.listener(|s, _, w, cx| s.command(crate::Command::EngineMenu, w, cx)))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                if e.keystroke.modifiers == Modifiers::default()
                    && matches!(e.keystroke.key.as_str(), "enter" | "space" | "up")
                {
                    cx.stop_propagation();
                    if !e.is_held {
                        s.toggle_engine_menu(w, cx);
                    }
                }
            }))
    }

    pub(super) fn menu_overlay(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(menu) = &self.engine_menu else {
            return div();
        };
        let entries = power::entries(cx);
        let mut geometry = Geometry::for_layout(self.layout);
        let height = f32::from(window.viewport_size().height) / f32::from(px(1.));
        geometry.height = geometry
            .height
            .min((height - geometry.bottom - 6.).max(216.));
        let t = self.theme;
        let choice = preferences::current(cx).engines.choice(self.purpose());
        let profile = choice.profile.clone();
        let active = choice.engine.clone();
        let mut list = col()
            .id("engine-list")
            .track_scroll(&menu.scroll)
            .overflow_y_scroll()
            .max_h(px(geometry.height - 36.));
        for (index, item) in items(&entries).into_iter().enumerate() {
            let mut selected = false;
            let mut shortcut = "";
            let mut tool = None;
            let title = match &item {
                Item::Engine(id) => {
                    let entry = &entries[index];
                    selected = *id == active;
                    if !entry.ready {
                        if id.starts_with("user-") {
                            shortcut = "!";
                            tool = Some(msg("untrusted"));
                        } else {
                            shortcut = "↓";
                            tool = Some(msg("download"));
                        }
                    }
                    entry.name.clone()
                }
                Item::Profile => {
                    shortcut = "‹";
                    format!("{} · {}", msg("profile"), msg(&profile))
                }
                Item::Add => msg("add").into(),
                Item::Arena => "Engine Arena".into(),
                Item::Benchmark => msg("benchmark").into(),
                Item::Compare => msg("compare").into(),
                Item::Settings => msg("settings").into(),
            };
            let hover_item = item.clone();
            let current = item == menu.item;
            let tip = SharedString::from(
                tool.map_or_else(|| title.clone(), |hint| format!("{title} · {hint}")),
            );
            let option = menu_row(
                format!("engine-choice-{index}"),
                current,
                selected,
                title,
                t,
            )
            .when(item == Item::Profile, |d| {
                d.mt(px(3.)).border_t_1().border_color(rgb(t.rule))
            })
            .when(!shortcut.is_empty(), |d| {
                d.child(div().text_color(rgb(t.accent)).child(shortcut))
            })
            .tooltip(move |_, cx| cx.new(|_| Hint(tip.clone())).into())
            .on_hover(cx.listener(move |s, over: &bool, w, cx| {
                if *over && let Some(m) = &mut s.engine_menu {
                    if hover_item == Item::Profile {
                        s.menu_select(Item::Profile, w, cx);
                    } else {
                        m.highlight(hover_item.clone());
                        cx.notify();
                    }
                }
            }))
            .on_click(cx.listener(move |s, _, w, cx| s.menu_select(item.clone(), w, cx)));
            list = list.child(option);
        }
        let menu_title = format!("{} · {}", msg("engines"), msg(self.purpose().key()));
        let primary = panel(self, geometry.list)
            .child(heading(menu_title, t))
            .child(list);
        let preview = match menu.pane {
            Pane::Profiles(index) => self.profile_panel(index, &profile, &geometry, cx),
            _ => {
                let candidate = entries
                    .iter()
                    .find(|e| e.id == menu.candidate)
                    .or_else(|| entries.first());
                candidate.map_or_else(div, |e| self.metrics_panel(menu.pane, e, &geometry, cx))
            }
        };
        // Occluding siblings handle outside clicks without touching the board.
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .id("engine-dismiss")
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.engine_menu = None;
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|s, _, _, cx| {
                            s.engine_menu = None;
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .right(px(6.))
                    .bottom(px(geometry.bottom))
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .child(preview)
                    .child(primary),
            )
    }

    fn profile_panel(
        &self,
        index: usize,
        active: &str,
        geo: &Geometry,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut profiles = panel(self, geo.preview).child(heading(msg("profiles"), self.theme));
        for (i, key) in PROFILES.into_iter().enumerate() {
            profiles = profiles.child(
                menu_row(
                    format!("engine-profile-{key}"),
                    i == index,
                    key == active,
                    msg(key).into(),
                    self.theme,
                )
                .on_hover(cx.listener(move |s, over: &bool, _, cx| {
                    if *over && let Some(m) = &mut s.engine_menu {
                        m.pane = Pane::Profiles(i);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |s, _, _, cx| s.choose_profile(i, cx))),
            );
        }
        profiles
    }

    fn metrics_panel(
        &self,
        pane: Pane,
        entry: &Entry,
        geo: &Geometry,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.theme;
        let machine = &power::hub(cx).machine;
        let record = power::hub(cx).history.iter().find(|r| {
            r.id == entry.id
                && r.version == entry.version
                && r.suite == gazchess_engine::SUITE
                && r.hardware == entry.hardware
                && r.cpu == machine.cpu
                && r.cores == machine.cores
                && r.ram == machine.ram
        });
        let report = record.map(|r| &r.report);
        let hardware =
            (!entry.hardware.is_empty() && entry.hardware != "UCI").then(|| entry.hardware.clone());
        let efficiency = record
            .and_then(power::Record::efficiency)
            .map(|v| format!("{v:.1} {}", msg("eff_unit")));
        let mut result = panel(self, geo.preview);
        if let Pane::Details(group) = pane {
            result = result.child(
                heading(format!("{}  ›", msg(GROUPS[group])), t)
                    .id("engine-metrics-back")
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(t.selected)))
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(m) = &mut s.engine_menu {
                            m.back();
                            cx.notify();
                        }
                    })),
            );
            let fields = if group == 1 {
                vec![
                    ("efficiency", efficiency),
                    (
                        "speed",
                        report.and_then(|r| r.nps).map(|v| format!("{v} NPS")),
                    ),
                ]
            } else {
                vec![
                    (
                        "memory",
                        report.and_then(|r| r.peak_bytes).map(power::bytes),
                    ),
                    (
                        "latency",
                        report.map(|r| format!("{:.1} {}", r.latency_ms, msg("ms"))),
                    ),
                    ("depth", report.and_then(|r| r.depth).map(|d| d.to_string())),
                    ("size", (entry.size > 0).then(|| power::bytes(entry.size))),
                    ("hardware", hardware),
                ]
            };
            for (key, value) in fields {
                result = result.child(metric(key, value, false, t));
            }
        } else {
            result = result.child(heading(entry.name.clone(), t));
            let cfg = power::candidate(cx, self.purpose(), entry.clone());
            let strength =
                crate::arena::strength(&entry.id, &entry.version, cfg.threads, cfg.hash_mb, cx);
            for (i, value) in [strength, efficiency, hardware].into_iter().enumerate() {
                let nested = i != 0;
                let group = metric(GROUPS[i], value, nested, t)
                    .when(pane == Pane::Groups(i), |r| r.bg(rgb(t.selected)));
                result = if nested {
                    result.child(
                        group
                            .id(("engine-group", i))
                            .cursor_pointer()
                            .hover(move |r| r.bg(rgb(t.selected)))
                            .on_hover(cx.listener(move |s, over: &bool, _, cx| {
                                if *over && let Some(m) = &mut s.engine_menu {
                                    m.pane = Pane::Details(i);
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                if let Some(m) = &mut s.engine_menu {
                                    m.pane = Pane::Details(i);
                                    cx.notify();
                                }
                            })),
                    )
                } else {
                    result.child(group)
                };
            }
        }
        result
    }
}

fn panel(view: &Workbench, width: f32) -> Div {
    let a = &view.prefs.appearance;
    let t = view.theme;
    let (_, size, _) = theme::font(0, 12.);
    col()
        .occlude()
        .w(px(width))
        .flex_shrink_0()
        .p(px(3.))
        .text_size(size.min(px(13.)))
        .line_height(px(15.))
        .bg(theme::chrome(a, t.panel, true))
        .border(px(1.))
        .border_color(rgb(t.rule))
        .rounded(px(a.radius.min(10) as f32))
        .when(a.shadows, |d| d.shadow_lg())
}

fn heading(title: impl Into<SharedString>, t: Theme) -> Div {
    row(27.)
        .px(px(6.))
        .text_color(rgb(t.accent))
        .font_weight(FontWeight::MEDIUM)
        .child(div().truncate().child(title.into()))
}

fn menu_row(id: String, current: bool, selected: bool, title: String, t: Theme) -> Stateful<Div> {
    row(26.)
        .px(px(6.))
        .gap(px(4.))
        .rounded(px(2.))
        .when(current, |r| r.bg(rgb(t.selected)))
        .when(selected, |r| r.text_color(rgb(t.accent)))
        .child(
            div()
                .w(px(10.))
                .flex_shrink_0()
                .child(if selected { "✓" } else { "" }),
        )
        .child(div().flex_1().truncate().child(title))
        .id(SharedString::from(id))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(t.color(Role::Hover))))
        .active(move |s| s.bg(rgb(t.color(Role::Pressed))))
}

fn metric(key: &str, value: Option<String>, nested: bool, t: Theme) -> Div {
    let tone = if value.is_some() { t.accent } else { t.subtle };
    let value = value.unwrap_or_else(|| {
        msg(if key == "strength" {
            "no_rating"
        } else {
            "none"
        })
        .into()
    });
    col()
        .h(px(36.))
        .flex_shrink_0()
        .justify_center()
        .px(px(6.))
        .child(
            row(15.)
                .text_color(rgb(t.subtle))
                .child(div().truncate().child(msg(key)))
                .child(space())
                .when(nested, |r| r.child("‹")),
        )
        .child(
            row(16.)
                .gap(px(5.))
                .text_size(px(11.5))
                .child(
                    div()
                        .size(px(5.))
                        .rounded_full()
                        .bg(rgb(tone))
                        .flex_shrink_0(),
                )
                .child(div().truncate().child(value)),
        )
}

#[cfg(test)]
mod tests {
    use super::{EngineMenu, Entry, Geometry, Item, Layout, PROFILES, Pane, px};

    fn entry(name: &str, ready: bool) -> Entry {
        Entry {
            id: name.into(),
            name: name.into(),
            ready,
            path: None,
            sha: None,
            weights: None,
            size: 0,
            hardware: "CPU".into(),
            version: "test".into(),
        }
    }

    #[test]
    fn keyboard_previews_candidates_and_returns_one_level_at_a_time() {
        let entries = [entry("stockfish", true), entry("lc0", false)];
        let mut menu = EngineMenu::new("stockfish", &entries);
        menu.navigate(&entries, "down", false);
        assert_eq!(menu.candidate, "lc0");
        assert_eq!(menu.item, Item::Engine("lc0".into()));
        menu.pane = Pane::Groups(0);
        menu.navigate(&entries, "tab", false);
        assert_eq!(menu.pane, Pane::Groups(1));
        menu.pane = Pane::Details(1);
        assert!(menu.back());
        assert_eq!(menu.pane, Pane::Groups(1));
        assert!(menu.back());
        assert!(!menu.back());
        assert_eq!(menu.candidate, "lc0");
    }

    #[test]
    fn compact_list_reaches_shortcuts_and_all_profiles() {
        let entries: Vec<_> = (0..35).map(|i| entry(&i.to_string(), true)).collect();
        let mut menu = EngineMenu::new("16", &entries);
        menu.navigate(&entries, "end", false);
        assert_eq!(menu.item, Item::Settings);
        for expected in [
            Item::Compare,
            Item::Benchmark,
            Item::Arena,
            Item::Add,
            Item::Profile,
        ] {
            menu.navigate(&entries, "tab", true);
            assert_eq!(menu.item, expected);
        }
        menu.pane = Pane::Profiles(0);
        menu.navigate(&entries, "up", false);
        assert_eq!(menu.pane, Pane::Profiles(PROFILES.len() - 1));
        menu.navigate(&entries, "down", false);
        assert_eq!(menu.pane, Pane::Profiles(0));
        assert!(menu.back());
        assert_eq!(menu.pane, Pane::List);
        assert_eq!(menu.item, Item::Profile);
        assert_eq!(menu.candidate, "16");
    }

    #[test]
    fn chooser_and_longest_panel_fit_each_widget_layout() {
        for layout in Layout::ALL {
            let g = Geometry::for_layout(layout);
            let view = layout.size();
            assert!(px(g.bottom + g.height + 6.) <= view.height);
            assert!(px(g.list + g.preview + 18.) <= view.width);
            // Hardware has five rows, a heading, padding and a border.
            assert!(5. * 36. + 27. + 8. <= g.height);
            assert!(g.bottom >= if layout == Layout::Wide { 98. } else { 24. });
        }
    }
}
