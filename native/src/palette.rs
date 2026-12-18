//! The command palette and shortcut dispatcher share the same actions. Text
//! editing is local to the overlay, and command history never stores a query.
use crate::{
    Command as Cmd, Layout, Phase, Workbench, preferences,
    theme::{MONO, Theme, scaled as px},
    theme_store::ThemeStore,
};
use gazchess_i18n::{tr, translations};
use gazchess_palette::{Color, Role, ThemeFile};
use gpui::{prelude::*, *};
use std::ops::Range;

// Expose exactly the implemented actions in Settings. Reserved bindings for
// later releases (e.g. opening a PGN) still participate in conflict checks.
macro_rules! registry {
    ($($id:literal => $cmd:expr),+ $(,)?) => {
        pub(crate) const ACTIONS: &[&str] = &[$($id),+];
        const COMMANDS: &[(&str, Cmd)] = &[$(($id, $cmd)),+];
    }
}
registry! {
    "command_palette" => Cmd::Palette,
    "settings" => Cmd::Settings,
    "library" => Cmd::Library,
    "open_pgn" => Cmd::OpenPgn,
    "save_game" => Cmd::SaveGame,
    "resize_settings" => Cmd::ResizeSettings,
    "layout_menu" => Cmd::LayoutMenu,
    "layout_editor" => Cmd::LayoutEditor,
    "layout_widget" => Cmd::Layout(Layout::Widget),
    "layout_compact" => Cmd::Layout(Layout::Compact),
    "layout_wide" => Cmd::Layout(Layout::Wide),
    "layout_board_only" => Cmd::Layout(Layout::BoardOnly),
    "layout_analysis" => Cmd::Layout(Layout::Analysis),
    "layout_studio" => Cmd::Layout(Layout::Studio),
    "layout_custom" => Cmd::Layout(Layout::Custom),
    "new_tab" => Cmd::NewTab,
    "close_tab" => Cmd::CloseTab,
    "next_tab" => Cmd::NextTab,
    "previous_tab" => Cmd::PreviousTab,
    "copy_fen" => Cmd::Copy,
    "paste_fen" => Cmd::Paste,
    "open_fen" => Cmd::Fen,
    "undo" => Cmd::Undo,
    "redo" => Cmd::Redo,
    "previous_move" => Cmd::PreviousMove,
    "next_move" => Cmd::NextMove,
    "first_move" => Cmd::FirstMove,
    "last_move" => Cmd::LastMove,
    "flip_board" => Cmd::Flip,
    "reset_position" => Cmd::Reset,
    "toggle_capture" => Cmd::Stop,
    "retry_capture" => Cmd::Start,
    "select_board" => Cmd::Pick,
    "change_turn" => Cmd::Turn,
    "pause_analysis" => Cmd::Pause,
    "analyze_again" => Cmd::Analyze,
    "engine_menu" => Cmd::EngineMenu,
    "time_short" => Cmd::Time(300),
    "time_medium" => Cmd::Time(900),
    "time_long" => Cmd::Time(2500),
    "start_training" => Cmd::Train,
    "switch_theme" => Cmd::Theme,
    "cancel" => Cmd::Cancel,
    "minimize_window" => Cmd::Minimize,
    "close_window" => Cmd::Close,
}

fn resolve(id: &str, phase: Phase) -> Option<Cmd> {
    match id {
        "toggle_capture" if phase == Phase::Manual => Some(Cmd::Start),
        "retry_capture" if !matches!(phase, Phase::Live | Phase::Lost) => None,
        _ => COMMANDS.iter().find(|(name, _)| *name == id).map(|p| p.1),
    }
}

struct Availability {
    layout: Layout,
    phase: Phase,
    tabs: usize,
    editor: bool,
    previous: bool,
    next: bool,
    engine: bool,
    profile_time: bool,
    waiting: bool,
}

impl Availability {
    /// Return the reason key rather than only a flag so a disabled button and
    /// the palette can explain the same restriction.
    fn blocked(&self, cmd: Cmd) -> Option<&'static str> {
        use Cmd::*;
        let training = self.layout == crate::Layout::Trainer;
        let manual = self.phase == Phase::Manual;
        if self.editor {
            return (!matches!(cmd, Copy | Cancel | Apply)).then_some("commands.unavailable");
        }
        let enabled = match cmd {
            NewTab | CloseTab | NextTab | PreviousTab | Tab(_) => {
                if !manual {
                    return Some("commands.stop_first");
                }
                if !matches!(self.layout, crate::Layout::Wide | crate::Layout::Studio) {
                    return Some("commands.tab_layout");
                }
                match cmd {
                    NewTab => true,
                    Tab(i) => i < self.tabs,
                    _ => self.tabs > 1,
                }
            }
            Library | OpenPgn => true,
            SaveGame => manual,
            Zoom(_) | GraphExport(_) => !training,
            Discard => true,
            Undo => manual && self.previous,
            PreviousMove | FirstMove => !training && manual && self.previous,
            NextMove | LastMove | Redo => !training && manual && self.next,
            Reset | Paste | Fen => manual,
            Start => !training && self.phase != Phase::Searching,
            Stop => !training && !manual,
            Turn => !training && self.phase == Phase::Live,
            Pause => !training && self.engine && matches!(self.phase, Phase::Manual | Phase::Live),
            Analyze => !training && matches!(self.phase, Phase::Manual | Phase::Live),
            Time(_) if self.profile_time => return Some("commands.time_limit"),
            Time(ms) => {
                !training
                    && matches!(self.phase, Phase::Manual | Phase::Live)
                    && matches!(ms, 300 | 900 | 2500)
            }
            Layout(crate::Layout::Trainer) | Apply => false,
            Layout(_) | Compact | Wide | LayoutEditor | LayoutMenu | ResizeSettings | Palette
            | Train | EngineMenu | Pick => !training,
            StartBot => training && self.waiting,
            PlayAs(_) => training,
            Flip | Theme | Copy | Settings | Close | Minimize | Cancel => true,
        };
        if enabled {
            None
        } else if !manual
            && matches!(
                cmd,
                Undo | Redo | Reset | Fen | Paste | PreviousMove | FirstMove | NextMove | LastMove
            )
        {
            Some("commands.stop_first")
        } else {
            Some("commands.unavailable")
        }
    }
}

impl Workbench {
    pub(crate) fn unavailable(&self, cmd: Cmd) -> Option<&'static str> {
        if self.academy.promotion.is_some() && !matches!(cmd, Cmd::Close | Cmd::Minimize) {
            return Some("commands.unavailable");
        }
        if self.academy.expanded()
            && match cmd {
                Cmd::Undo => !self.academy.can_undo(),
                Cmd::PlayAs(_) | Cmd::StartBot => true,
                Cmd::Reset => matches!(
                    self.academy.mode,
                    crate::academy::Mode::Home | crate::academy::Mode::Replay
                ),
                Cmd::Fen | Cmd::Paste => self.academy.playing() && !self.academy.play.finished(),
                _ => false,
            }
        {
            return Some("commands.unavailable");
        }
        Availability {
            layout: self.layout,
            phase: self.phase,
            tabs: self.tab_count(),
            previous: self.has_previous(),
            next: self.has_next(),
            editor: self.editor.is_some(),
            engine: self.engine.is_some(),
            profile_time: matches!(
                self.prefs.engines.choice(self.purpose()).profile.as_str(),
                "eco" | "custom" | "deep"
            ),
            waiting: self.waiting_for_start,
        }
        .blocked(cmd)
        .map(tr)
    }

    pub(crate) fn available(&self, cmd: Cmd) -> bool {
        self.unavailable(cmd).is_none()
    }

    pub(crate) fn shortcut_command(&self, id: &str) -> Option<Cmd> {
        resolve(id, self.phase).filter(|&cmd| self.available(cmd))
    }

    pub(crate) fn command_hint(&self, cmd: Cmd) -> String {
        match cmd {
            Cmd::Apply => "Enter".into(),
            Cmd::Cancel if self.editor.is_some() => "Esc".into(),
            Cmd::Copy if self.editor.is_some() => String::new(),
            Cmd::Start if self.phase == Phase::Manual => self.shortcut("toggle_capture"),
            Cmd::Analyze if self.paused => self.shortcut("pause_analysis"),
            Cmd::Analyze if self.phase == Phase::Live => self.shortcut("retry_capture"),
            Cmd::Compact => self.shortcut("layout_compact"),
            Cmd::Wide if self.layout == Layout::Wide => self.shortcut("layout_widget"),
            Cmd::Wide => self.shortcut("layout_wide"),
            _ => COMMANDS
                .iter()
                .find(|(_, value)| *value == cmd)
                .map(|(id, _)| self.shortcut(id))
                .unwrap_or_default(),
        }
    }
}

// Keep a short query and selection as UTF-8 byte offsets. No part of a
// clipboard operation is routed to the game while this field is active.
#[derive(Clone, Default)]
struct Text {
    value: String,
    anchor: usize,
    cursor: usize,
}

// 20 px for the count, 24 px for clearing, two 8 px gaps.
const SEARCH_TOOLS: f32 = 20. + 24. + 16.;

impl Text {
    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }
    fn left(&self) -> usize {
        self.value[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |p| p.0)
    }
    fn right(&self) -> usize {
        self.cursor
            + self.value[self.cursor..]
                .chars()
                .next()
                .map_or(0, char::len_utf8)
    }
    // Whitespace separates words. Keep shortcuts and notation like Ctrl+F4
    // and O-O together, and always return UTF-8 byte boundaries.
    fn word_left(&self) -> usize {
        let before = self.value[..self.cursor].trim_end();
        before.trim_end_matches(|c: char| !c.is_whitespace()).len()
    }

    fn word_right(&self) -> usize {
        let after = &self.value[self.cursor..];
        self.value.len()
            - after
                .trim_start_matches(|c: char| !c.is_whitespace())
                .trim_start()
                .len()
    }

    fn move_to(&mut self, next: usize, extend: bool) {
        self.cursor = next;
        if !extend {
            self.anchor = next;
        }
    }

    fn view(&self, theme: Theme, width: Pixels, w: &Window, cx: &mut Context<Workbench>) -> Div {
        if self.value.is_empty() {
            return div()
                .text_color(rgb(theme.subtle))
                .truncate()
                .child(tr("commands.search"));
        }
        let value = format!("{} ", self.value);
        let mut selected = self.selection();
        if selected.is_empty() {
            selected.end = self.right().max(self.cursor + 1);
        }
        let highlight = HighlightStyle {
            background_color: Some(rgb(theme.accent).into()),
            color: Some(rgb(theme.editor).into()),
            ..Default::default()
        };
        let face = font(MONO);
        let size = px(13.);
        let line = w.text_system().layout_line(
            value.clone(),
            size,
            &[TextRun {
                font: face,
                len: value.len(),
                ..Default::default()
            }],
            None,
        );
        // Reserve the counter, clear target and gaps only for a nonempty field.
        let offset = (line.x_for_index(self.cursor) + px(11.) - (width - px(98. + SEARCH_TOOLS)))
            .max(px(0.));
        // Panel inset (7), field inset (11), prompt and gap (18).
        let start = (w.viewport_size().width - width) * 0.5 + px(36.) - offset;
        div()
            .whitespace_nowrap()
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    let t = &mut s.palette.query.text;
                    let to = line
                        .closest_index_for_x(e.position.x - start)
                        .min(t.value.len());
                    if e.click_count > 1 {
                        t.anchor = 0;
                        t.cursor = t.value.len();
                    } else if t.value.is_char_boundary(to) {
                        t.move_to(to, e.modifiers.shift);
                    }
                    cx.notify();
                }),
            )
            .font_weight(FontWeight::NORMAL)
            .font_family(MONO)
            .text_size(size)
            .ml(-offset)
            .child(StyledText::new(value).with_highlights([(selected, highlight)]))
    }
}

#[derive(Default)]
pub(crate) struct Query {
    text: Text,
    limit: Option<usize>,
    back: Vec<Text>,
    forward: Vec<Text>,
}

impl Query {
    pub(crate) fn with_text(value: &str) -> Self {
        let mut q = Self {
            limit: Some(2048),
            ..Default::default()
        };
        q.replace(0..0, value);
        q.text.anchor = 0;
        q.back.clear();
        q
    }
    pub(crate) fn value(&self) -> &str {
        &self.text.value
    }
    pub(crate) fn display(&self) -> String {
        let mut value = self.text.value.clone();
        let selection = self.text.selection();
        if selection.is_empty() {
            value.insert(self.text.cursor, '│');
        } else {
            value.insert(selection.end, '⟧');
            value.insert(selection.start, '⟦');
        }
        value
    }
    fn replace(&mut self, range: Range<usize>, value: &str) {
        let limit = self.limit.unwrap_or(96);
        let t = &mut self.text;
        let remaining = t.value.chars().count() - t.value[range.clone()].chars().count();
        let value: String = value
            .chars()
            .take(limit)
            .filter(|c| !c.is_control())
            .take(limit.saturating_sub(remaining))
            .collect();
        if t.value[range.clone()] == value {
            t.move_to(range.end, false);
            return;
        }
        if self.back.len() == 96 {
            self.back.remove(0);
        }
        self.back.push(t.clone());
        self.forward.clear();
        let caret = range.start + value.len();
        t.value.replace_range(range, &value);
        t.move_to(caret, false);
    }

    fn undo(&mut self, redo: bool) {
        let (source, target) = if redo {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        if let Some(text) = source.pop() {
            target.push(std::mem::replace(&mut self.text, text));
        }
    }

    fn word_key(&mut self, key: &str, extend: bool) -> bool {
        let t = &mut self.text;
        match key {
            "left" => t.move_to(t.word_left(), extend),
            "right" => t.move_to(t.word_right(), extend),
            "backspace" | "delete" if !extend => {
                let mut range = t.selection();
                if range.is_empty() {
                    if key == "backspace" {
                        range.start = t.word_left();
                    } else {
                        range.end = t.word_right();
                    }
                }
                self.replace(range, "");
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn key(&mut self, k: &Keystroke, cx: &mut App) {
        let mods = k.modifiers;
        if mods.control && !mods.alt && !mods.platform && self.word_key(&k.key, mods.shift) {
            return;
        }
        let t = &mut self.text;
        let mut range = t.selection();
        if mods.control && !mods.alt {
            match preferences::binding(k).as_deref() {
                Some("Ctrl+A") => {
                    t.anchor = 0;
                    t.cursor = t.value.len();
                }
                Some(key @ ("Ctrl+C" | "Ctrl+X")) if !range.is_empty() => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        t.value[range.clone()].to_owned(),
                    ));
                    if key == "Ctrl+X" {
                        self.replace(range, "");
                    }
                }
                Some("Ctrl+V") => {
                    if let Some(value) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        self.replace(range, &value);
                    }
                }
                Some("Ctrl+Z") => self.undo(false),
                Some("Ctrl+Y" | "Ctrl+Shift+Z") => self.undo(true),
                _ => {}
            }
        } else if mods.control && mods.alt && !mods.platform {
            // AltGr can produce Latvian letters on Windows.
            if let Some(value) = &k.key_char {
                self.replace(range, value);
            }
        } else if !mods.alt && !mods.platform {
            match k.key.as_str() {
                "left" if !mods.shift && !range.is_empty() => t.move_to(range.start, false),
                "right" if !mods.shift && !range.is_empty() => t.move_to(range.end, false),
                "left" => t.move_to(t.left(), mods.shift),
                "right" => t.move_to(t.right(), mods.shift),
                "home" => t.move_to(0, mods.shift),
                "end" => t.move_to(t.value.len(), mods.shift),
                "backspace" | "delete" => {
                    if range.is_empty() {
                        if k.key == "backspace" {
                            range.start = t.left();
                        } else {
                            range.end = t.right();
                        }
                    }
                    self.replace(range, "");
                }
                "space" => self.replace(range, " "),
                _ => {
                    if let Some(chars) = &k.key_char {
                        self.replace(range, chars);
                    }
                }
            }
        }
    }
}

fn fold(value: &str) -> Vec<char> {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ā' => 'a',
            'č' => 'c',
            'ē' => 'e',
            'ģ' => 'g',
            'ī' => 'i',
            'ķ' => 'k',
            'ļ' => 'l',
            'ņ' => 'n',
            'š' => 's',
            'ū' => 'u',
            'ž' => 'z',
            'ё' => 'е',
            '_' => ' ',
            other => other,
        })
        .collect()
}

// Prefer exact names, prefixes and whole words over scattered characters.
// Trying every starting position avoids committing to an early partial match.
fn rank(query: &[char], value: &str) -> Option<usize> {
    let candidate = fold(value);
    if candidate == query {
        return Some(0);
    }
    if candidate.starts_with(query) {
        return Some(1);
    }
    let first = *query.first()?;
    candidate
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == first)
        .filter_map(|(start, _)| {
            let mut end = start + 1;
            for c in &query[1..] {
                end += candidate[end..].iter().position(|v| v == c)? + 1;
            }
            let word = start == 0 || !candidate[start - 1].is_alphanumeric();
            Some(2 + (end - start - query.len()) * 16 + usize::from(!word) * 8 + start)
        })
        .min()
}

fn best(
    query: &[char],
    id: &str,
    label: &str,
    alias: Option<&str>,
    binding: &str,
) -> Option<usize> {
    if query.is_empty() {
        return Some(0);
    }
    // The static binding label says both "start" and "stop". While the
    // palette is open, index only the currently applicable operation.
    let label = match (id, alias) {
        ("toggle_capture", Some("capture.start")) => "capture.start_tip",
        ("toggle_capture", Some("capture.stop")) => "capture.stop_tip",
        _ => label,
    };
    [id, binding]
        .into_iter()
        .chain(translations(label).iter().copied())
        .chain(
            alias
                .into_iter()
                .flat_map(|key| translations(key).iter().copied()),
        )
        .filter_map(|value| rank(query, value))
        .min()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Action {
    id: &'static str,
    cmd: Cmd,
}

struct Item {
    action: Action,
    label: &'static str,
    binding: String,
    recent: Option<usize>,
    rank: usize,
    disabled: Option<&'static str>,
}

#[derive(Default)]
pub(crate) struct Palette {
    open: bool,
    query: Query,
    selected: Option<Action>,
    recent: Vec<&'static str>,
    scroll: ScrollHandle,
}

impl Palette {
    fn signed(&self) -> bool {
        self.open && self.query.value() == crate::about::SIGNATURE
    }

    fn remember(&mut self, id: &'static str) {
        self.recent.retain(|&name| name != id);
        self.recent.insert(0, id);
        self.recent.truncate(6);
    }

    fn close(&mut self) {
        self.open = false;
        self.query = Query::default();
        self.selected = None;
    }

    fn select(&mut self, rows: &[Item], direction: isize) {
        let current = self
            .selected
            .and_then(|selected| rows.iter().position(|item| item.action == selected));
        self.selected = None;
        // Enter on an exact disabled result must not run a weaker match.
        if direction == 0
            && rows
                .first()
                .is_some_and(|item| item.rank == 0 && item.disabled.is_some())
        {
            self.scroll.scroll_to_item(0);
            return;
        }
        for i in 0..rows.len() {
            let index = if direction == 0 {
                i
            } else if direction < 0 {
                (current.unwrap_or(0) + rows.len() - 1 - i) % rows.len()
            } else {
                (current.map_or(0, |i| i + 1) + i) % rows.len()
            };
            if rows[index].disabled.is_none() {
                self.selected = Some(rows[index].action);
                self.scroll.scroll_to_item(index);
                return;
            }
        }
        self.scroll.scroll_to_item(0);
    }
}

// A collectible is a normal portable theme once unlocked. It stays out
// of the preset list, keybindings and recent command history.
fn ember() -> ThemeFile {
    use Role::*;
    let mut palette = gazchess_palette::builtin("carbon").unwrap();
    for (role, rgb) in [
        (Background, 0x1e1317),
        (Panel, 0x2a191c),
        (Chrome, 0x342024),
        (Divider, 0x58363a),
        (Text, 0xffeee0),
        (Secondary, 0xdec0b1),
        (Accent, 0xffaf68),
        (Selected, 0x4a2b29),
        (Focus, 0xffcc88),
        (Button, 0x382022),
        (Hover, 0x4c302b),
        (Pressed, 0x241315),
        (Disabled, 0xb39085),
        (Light, 0xc0a086),
        (Dark, 0x896052),
        (BoardSelected, 0xffaf68),
        (Highlight, 0xffda8c),
        (Legal, 0x331923),
        (Check, 0xff6655),
        (Arrow, 0xffc267),
        (Outline, 0x4d1622),
        (White, 0xffefdd),
        (Black, 0x170c14),
        (Draw, 0x926f61),
        (Evaluation, 0xffb56e),
        (Forecast, 0xe6beaa),
    ] {
        palette[role] = Color::rgb(rgb);
    }
    ThemeFile {
        name: "Ember".into(),
        author: "Gazyava Technologies LTD".into(),
        base: "carbon".into(),
        palette,
    }
}

fn unlock(store: &mut ThemeStore, theme: &ThemeFile) -> Option<String> {
    if let Some((id, _)) = store.themes.iter().find(|(_, value)| *value == theme) {
        return Some(id.clone());
    }
    store.save_copy(theme.clone());
    None
}

impl Workbench {
    fn collect_ember(&mut self, cx: &mut Context<Self>) {
        if !self.palette.signed() || cx.global::<ThemeStore>().saving {
            return;
        }
        self.palette.close();
        cx.notify();
        let theme = ember();
        if let Some(id) = unlock(cx.global_mut::<ThemeStore>(), &theme) {
            preferences::edit(cx, |p| p.theme = id);
            crate::alerts::post("experience.unlock", cx);
            return;
        }
        // The normal theme worker picks a free file name and activates
        // the copy on success. Never announce success before that reply.
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let pending = view.update(cx, |_, cx| {
                    let Some(store) = cx.try_global::<ThemeStore>() else {
                        return false;
                    };
                    if store.saving {
                        return true;
                    }
                    if store.themes.values().any(|value| value == &theme) {
                        crate::alerts::post("experience.unlock", cx);
                    } else if let Some(error) = store.error.clone() {
                        crate::alerts::send(error, cx);
                    }
                    false
                });
                if !pending.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn remember_command(&mut self, cmd: Cmd) {
        if self.layout == Layout::Trainer || matches!(cmd, Cmd::Palette | Cmd::Cancel | Cmd::Apply)
        {
            return;
        }
        let target = match cmd {
            Cmd::Compact if self.layout == Layout::Compact => Cmd::Layout(self.before_compact),
            Cmd::Compact => Cmd::Layout(Layout::Compact),
            Cmd::Wide if self.layout == Layout::Wide => Cmd::Layout(Layout::Widget),
            Cmd::Wide => Cmd::Layout(Layout::Wide),
            _ => cmd,
        };
        if let Some(id) = ACTIONS
            .iter()
            .find(|&&id| resolve(id, self.phase) == Some(target))
        {
            self.palette.remember(id);
        }
    }

    pub(crate) fn palette_open(&self) -> bool {
        self.palette.open
    }

    pub(crate) fn open_palette(&mut self) {
        self.engine_menu = None;
        self.layout_menu = false;
        self.palette.open = true;
        self.palette.select(&self.palette_items(), 0);
    }

    fn palette_items(&self) -> Vec<Item> {
        let p = &self.palette;
        if p.signed() {
            return vec![];
        }
        let query = fold(p.query.text.value.trim());
        let mut rows = Vec::new();
        for &(id, _) in COMMANDS {
            if id == "command_palette" {
                continue;
            }
            let Some(cmd) = resolve(id, self.phase) else {
                continue;
            };
            let name = format!("settings.{id}");
            let alias = match (id, cmd) {
                ("toggle_capture", Cmd::Start) => Some("capture.start"),
                ("toggle_capture", Cmd::Stop) => Some("capture.stop"),
                (_, Cmd::Pause) if self.paused => Some("settings.resume"),
                (_, Cmd::Cancel) if self.phase != Phase::Searching => Some("commands.clear"),
                (_, Cmd::Layout(Layout::Compact)) if self.layout == Layout::Compact => {
                    Some("commands.restore")
                }
                (_, Cmd::Theme) if self.theme.carbon => Some("widget.graphite"),
                (_, Cmd::Theme) => Some("widget.carbon"),
                _ => None,
            };
            let binding = self.shortcut(id);
            if let Some(rank) = best(&query, id, &name, alias, &binding) {
                rows.push(Item {
                    action: Action { id, cmd },
                    label: tr(alias.unwrap_or(&name)),
                    binding,
                    recent: p.recent.iter().position(|&n| n == id),
                    rank,
                    disabled: self.unavailable(cmd),
                });
            }
        }
        rows.sort_by_key(|row| {
            (
                row.rank,
                row.disabled.is_some(),
                row.recent.unwrap_or(usize::MAX),
            )
        });
        rows
    }

    fn invoke_result(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        // A live session may have changed since the list was last displayed.
        // Never reinterpret a displayed Stop as a new request to capture.
        if self.palette.open && self.shortcut_command(action.id) == Some(action.cmd) {
            self.palette.close();
            cx.notify();
            self.command(action.cmd, w, cx);
        }
    }

    pub(crate) fn palette_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.palette.open {
            return false;
        }
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        match key {
            "escape" if !e.is_held => self.palette.close(),
            "up" | "down" | "tab" if !m.control && !m.alt && !m.platform => {
                let back = key == "up" || key == "tab" && m.shift;
                self.palette
                    .select(&self.palette_items(), if back { -1 } else { 1 });
            }
            "enter" if !e.is_held && m == Modifiers::default() => {
                if self.palette.signed() {
                    self.collect_ember(cx);
                } else if let Some(action) = self.palette.selected {
                    self.invoke_result(action, w, cx);
                }
                return true;
            }
            "escape" | "enter" | "tab" => {}
            _ => {
                let old = self.palette.query.text.value.clone();
                self.palette.query.key(&e.keystroke, cx);
                if old != self.palette.query.text.value {
                    self.palette.select(&self.palette_items(), 0);
                }
            }
        }
        cx.notify();
        true
    }
}

struct Tooltip(String);
impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = preferences::theme(cx);
        div()
            .bg(rgb(t.panel))
            .text_color(rgb(t.text))
            .max_w(px(310.))
            .px(px(8.))
            .py(px(4.))
            .text_size(px(12.))
            .rounded(px(3.))
            .border_1()
            .border_color(rgb(t.rule))
            .child(self.0.clone())
    }
}

fn keycap(text: String, t: Theme) -> Div {
    div()
        .h(px(19.))
        .line_height(px(17.))
        .flex_shrink_0()
        .px(px(5.))
        .rounded(px(2.))
        .bg(rgb(t.editor))
        .border_1()
        .border_color(rgb(t.rule))
        .font_family(MONO)
        .text_size(px(11.))
        .whitespace_nowrap()
        .child(text)
}

impl Workbench {
    pub(crate) fn palette_view(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let p = &self.palette;
        let viewport = window.viewport_size();
        let width = (viewport.width - px(16.)).min(px(480.));
        let height = (viewport.height - px(24.)).min(px(404.));
        let rows = self.palette_items();
        let search = div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(36.))
            .flex_shrink_0()
            .bg(rgb(t.editor))
            .gap(px(8.))
            .px(px(9.))
            .rounded(px(3.))
            .border_2()
            .border_color(rgb(t.color(Role::Focus)))
            .child(
                div()
                    .w(px(10.))
                    .text_color(rgb(t.accent))
                    .font_family(MONO)
                    .child(">"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(p.query.text.view(t, width, window, cx)),
            )
            .when(!p.query.value().is_empty(), |d| {
                let count = if p.signed() { 1 } else { rows.len() };
                d.child(
                    div()
                        .flex_shrink_0()
                        .w(px(20.))
                        .text_right()
                        .text_size(px(11.))
                        .font_family(MONO)
                        .text_color(rgb(t.subtle))
                        .child(count.to_string()),
                )
                .child(
                    div()
                        .id("command-clear")
                        .flex_shrink_0()
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.))
                        .cursor_pointer()
                        .text_color(rgb(t.subtle))
                        .hover(move |d| d.bg(rgb(t.selected)).text_color(rgb(t.accent)))
                        .tooltip(|_, cx| {
                            cx.new(|_| Tooltip(tr("commands.clear_search").into()))
                                .into()
                        })
                        .child("×")
                        .on_click(cx.listener(|s, _, _, cx| {
                            let q = &mut s.palette.query;
                            q.replace(0..q.value().len(), "");
                            s.palette.select(&s.palette_items(), 0);
                            cx.notify();
                        })),
                )
            })
            .child(
                div()
                    .id("command-dismiss")
                    .cursor_pointer()
                    .text_color(rgb(t.subtle))
                    .hover(move |d| d.text_color(rgb(t.accent)))
                    .child(keycap("Esc".to_string(), t))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.palette.close();
                        cx.notify();
                    })),
            );
        let mut list = div()
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(height - px(54.))
            .id("command-list")
            .overflow_y_scroll()
            .track_scroll(&p.scroll);
        if p.signed() {
            let busy = cx.global::<ThemeStore>().saving;
            list = list.child(
                div()
                    .id("crown-collection")
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .gap(px(7.))
                    .px(px(8.))
                    .rounded(px(3.))
                    .bg(rgb(t.selected))
                    .text_color(rgb(t.accent))
                    .child(crate::ui::crown(20., window.scale_factor()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(tr("experience.secret")),
                    )
                    .child(keycap(if busy { "…" } else { "Enter" }.into(), t))
                    .when(!busy, |d| {
                        d.cursor_pointer()
                            .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
                            .on_click(cx.listener(|s, _, _, cx| s.collect_ember(cx)))
                    }),
            );
        } else if rows.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(12.))
                    .text_color(rgb(t.subtle))
                    .child(tr("commands.empty")),
            );
        }
        for item in rows {
            let action = item.action;
            let selected = p.selected == Some(action) && item.disabled.is_none();
            let recent = item.recent.is_some() && p.query.text.value.is_empty();
            let tip = if let Some(reason) = item.disabled {
                format!("{} · {reason}", item.label)
            } else if recent {
                format!("{} · {}", tr("commands.recent"), item.label)
            } else {
                item.label.into()
            };
            let button = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .flex_shrink_0()
                .px(px(7.))
                .rounded(px(3.))
                .text_size(px(12.))
                .when(selected, |d| {
                    d.bg(rgb(t.selected))
                        .text_color(rgb(t.accent))
                        .border_2()
                        .border_color(rgb(t.color(Role::Focus)))
                })
                .child(
                    div()
                        .w(px(13.))
                        .font_family(MONO)
                        .text_color(rgb(t.subtle))
                        .child(if recent {
                            "↶"
                        } else if selected {
                            "›"
                        } else {
                            ""
                        }),
                )
                .child(div().flex_1().min_w_0().truncate().child(item.label))
                .when(!item.binding.is_empty(), |d| {
                    d.child(keycap(item.binding, t))
                })
                .id(action.id)
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into());
            list = list.child(if item.disabled.is_some() {
                button.text_color(rgb(t.color(Role::Disabled)))
            } else {
                button
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
                    .active(move |d| d.bg(rgb(t.color(Role::Pressed))))
                    .on_click(cx.listener(move |s, _, w, cx| s.invoke_result(action, w, cx)))
            });
        }
        let overlay = div()
            .flex()
            .flex_col()
            .w(width)
            .max_h(height)
            .bg(rgb(t.panel))
            .occlude()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(t.rule))
            .when(self.prefs.appearance.shadows, |d| d.shadow_lg())
            .child(search)
            .child(list);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(((viewport.height - height) * 0.25).min(px(42.)))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x00000066))
                    .occlude()
                    .id("command-backdrop")
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.palette.close();
                        cx.notify();
                    })),
            )
            .child(overlay)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ACTIONS, Action, Availability, Cmd, Item, Layout, Palette, Phase, Query, best, fold, rank,
        resolve, translations,
    };
    use gazchess_settings::Preferences;

    #[test]
    fn collectible_requires_the_exact_signature_and_never_appears_in_recents() {
        let mut p = Palette {
            open: true,
            ..Default::default()
        };
        for value in [
            "gazyava forever",
            "Gazyava forever.",
            " gazyava forever.",
            "gazyava forever. ",
        ] {
            p.query = Query::with_text(value);
            assert!(!p.signed());
        }
        p.query = Query::with_text("gazyava forever.");
        assert!(p.signed());
        p.close();
        assert!(!p.signed() && p.recent.is_empty());
    }

    #[test]
    fn collectible_is_distinct_portable_and_repeatable_with_an_existing_name() {
        use std::{
            fs,
            time::{Duration, Instant},
        };
        let theme = super::ember();
        let source = theme.to_toml().unwrap();
        assert_eq!(super::ThemeFile::parse(&source).unwrap(), theme);
        assert!(theme.palette.conflicts().is_empty());
        assert!(
            gazchess_palette::BUILTINS
                .iter()
                .all(|id| gazchess_palette::builtin(id) != Some(theme.palette))
        );
        let root = tempfile::tempdir().unwrap();
        let occupied = root.path().join("ember.toml");
        fs::write(&occupied, source.replace("Ember", "Other")).unwrap();
        let mut store = super::ThemeStore::new(root.path().to_path_buf());
        assert_eq!(super::unlock(&mut store, &theme), None);
        assert_eq!(super::unlock(&mut store, &theme), None);
        let timeout = Instant::now() + Duration::from_secs(8);
        while store.saving && Instant::now() < timeout {
            std::thread::sleep(Duration::from_millis(10));
            store.poll();
        }
        assert!(!store.saving);
        assert_eq!(
            super::unlock(&mut store, &theme).as_deref(),
            Some("user-ember-2")
        );
        assert!(!store.saving);
        assert_eq!(
            fs::read_to_string(occupied).unwrap(),
            source.replace("Ember", "Other")
        );
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
    }

    #[test]
    fn all_registered_commands_are_searchable_in_every_locale_without_switching_language() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let before = gazchess_i18n::language();
        let prefs = Preferences::default();
        let mut ids = std::collections::BTreeSet::new();
        for &id in ACTIONS {
            assert!(ids.insert(id), "duplicate {id}");
            let key = format!("settings.{id}");
            assert_eq!(translations(&key).len(), 6, "{key}");
            for name in translations(&key) {
                assert_eq!(
                    best(&fold(name), id, &key, None, &prefs.bindings[id]),
                    Some(0),
                    "{id} {name}"
                );
            }
        }
        for id in prefs.bindings.keys() {
            assert!(ids.contains(id.as_str()));
        }
        assert_eq!(gazchess_i18n::language(), before);
    }

    #[test]
    fn fuzzy_search_matches_shortcuts_ids_subsequences_and_latin_diacritics() {
        let matches = |query: &str| {
            best(
                &fold(query),
                "flip_board",
                "settings.flip_board",
                None,
                "Ctrl+F4",
            )
        };
        for term in [
            "CTRL+F4",
            "flip_board",
            "FLPB",
            "пврнть",
            "apgriezt galdinu",
            "ПЕРАВЯРНУЦЬ",
        ] {
            assert!(matches(term).is_some(), "{term}");
        }
        assert!(matches("board does not exist").is_none());
        assert!(rank(&fold("tab"), "Tab") < rank(&fold("tab"), "New tab"));
        assert!(rank(&fold("tab"), "New tab") < rank(&fold("tab"), "Toggle a board"));
        assert_eq!(
            best(
                &fold("Generate Session"),
                "toggle_capture",
                "settings.toggle_capture",
                Some("capture.start"),
                "G"
            ),
            Some(0)
        );
    }

    fn state(layout: Layout, phase: Phase) -> Availability {
        Availability {
            layout,
            phase,
            tabs: 2,
            editor: false,
            previous: true,
            next: true,
            engine: true,
            profile_time: false,
            waiting: false,
        }
    }

    #[test]
    fn same_guard_blocks_unavailable_tabs_and_moves_for_every_dispatch_path() {
        for layout in [Layout::Wide, Layout::Studio] {
            let mut active = state(layout, Phase::Manual);
            for cmd in [
                Cmd::NewTab,
                Cmd::CloseTab,
                Cmd::Tab(1),
                Cmd::NextTab,
                Cmd::PreviousTab,
                Cmd::Undo,
                Cmd::Redo,
                Cmd::FirstMove,
                Cmd::NextMove,
                Cmd::Paste,
            ] {
                assert!(active.blocked(cmd).is_none());
                for phase in [Phase::Searching, Phase::Live, Phase::Lost] {
                    assert_eq!(
                        state(layout, phase).blocked(cmd),
                        Some("commands.stop_first")
                    );
                }
            }
            active.tabs = 1;
            assert!(active.blocked(Cmd::CloseTab).is_some());
            assert!(active.blocked(Cmd::NewTab).is_none());
            assert!(active.blocked(Cmd::Tab(1)).is_some());
            active.previous = false;
            active.next = false;
            for cmd in [Cmd::PreviousMove, Cmd::Undo, Cmd::Redo, Cmd::LastMove] {
                assert!(active.blocked(cmd).is_some());
            }
        }
        let mut widget = state(Layout::Widget, Phase::Manual);
        assert_eq!(widget.blocked(Cmd::NewTab), Some("commands.tab_layout"));
        assert!(widget.blocked(Cmd::ResizeSettings).is_none());
        widget.editor = true;
        for cmd in [
            Cmd::Palette,
            Cmd::Start,
            Cmd::Undo,
            Cmd::Paste,
            Cmd::NextTab,
            Cmd::Settings,
        ] {
            assert!(widget.blocked(cmd).is_some());
        }
        for cmd in [Cmd::Apply, Cmd::Copy, Cmd::Cancel] {
            assert!(widget.blocked(cmd).is_none());
        }
    }

    #[test]
    fn quick_times_are_available_during_live_and_manual_analysis_unless_the_profile_sets_them() {
        for ms in [300, 900, 2500] {
            for phase in [Phase::Manual, Phase::Live] {
                let mut widget = state(Layout::Widget, phase);
                assert!(widget.blocked(Cmd::Time(ms)).is_none());
                widget.profile_time = true;
                assert_eq!(widget.blocked(Cmd::Time(ms)), Some("commands.time_limit"));
            }
            for phase in [Phase::Searching, Phase::Lost] {
                assert!(
                    state(Layout::Widget, phase)
                        .blocked(Cmd::Time(ms))
                        .is_some()
                );
            }
        }
    }

    #[test]
    fn capture_shortcuts_follow_session_state_and_do_not_reach_training() {
        assert_eq!(
            best(
                &fold("stop"),
                "toggle_capture",
                "settings.toggle_capture",
                Some("capture.start"),
                "G"
            ),
            None
        );
        assert_eq!(
            best(
                &fold("start"),
                "toggle_capture",
                "settings.toggle_capture",
                Some("capture.stop"),
                "G"
            ),
            None
        );
        assert_eq!(resolve("toggle_capture", Phase::Manual), Some(Cmd::Start));
        assert_eq!(resolve("retry_capture", Phase::Manual), None);
        assert_eq!(resolve("retry_capture", Phase::Searching), None);
        for phase in [Phase::Searching, Phase::Live, Phase::Lost] {
            assert_eq!(resolve("toggle_capture", phase), Some(Cmd::Stop));
            assert!(state(Layout::Widget, phase).blocked(Cmd::Stop).is_none());
        }
        for phase in [Phase::Live, Phase::Lost] {
            assert_eq!(resolve("retry_capture", phase), Some(Cmd::Start));
        }
        let trainer = state(Layout::Trainer, Phase::Manual);
        for cmd in [
            Cmd::Palette,
            Cmd::Start,
            Cmd::Pick,
            Cmd::NewTab,
            Cmd::LayoutMenu,
        ] {
            assert!(trainer.blocked(cmd).is_some());
        }
        assert!(trainer.blocked(Cmd::Undo).is_none());
    }

    #[test]
    fn word_navigation_handles_unicode_spaces_and_shortcuts() {
        let mut q = Query::with_text("  Шах   Ctrl+F4 Šahs");
        assert!(q.word_key("left", false));
        assert_eq!(&q.value()[q.text.cursor..], "Šahs");
        q.word_key("left", true);
        assert_eq!(&q.value()[q.text.selection()], "Ctrl+F4 ");
        q.word_key("delete", false);
        assert_eq!(q.value(), "  Шах   Šahs");
        q.word_key("backspace", false);
        assert_eq!(q.value(), "  Šahs");
        q.word_key("left", false);
        q.word_key("left", false);
        assert_eq!(q.text.cursor, 0);
        q.word_key("right", false);
        assert_eq!(q.text.cursor, 2);
        q.word_key("delete", false);
        assert_eq!(q.value(), "  ");
        q.undo(false);
        assert_eq!(q.value(), "  Šahs");
        q.word_key("right", false);
        q.word_key("right", false);
        assert_eq!(q.text.cursor, q.value().len());
    }

    #[test]
    fn unicode_edits_and_undo_stay_in_the_search_field() {
        let mut query = Query::default();
        query.replace(0..0, "Палітра\nŠ");
        assert_eq!(query.text.value, "ПалітраŠ");
        query.text.move_to(query.text.left(), true);
        assert_eq!(&query.text.value[query.text.selection()], "Š");
        query.replace(query.text.selection(), " каманд");
        assert_eq!(query.text.value, "Палітра каманд");
        query.undo(false);
        assert_eq!(query.text.value, "ПалітраŠ");
        query.undo(true);
        assert_eq!(query.text.value, "Палітра каманд");
        query.replace(0..query.text.value.len(), &"ž".repeat(500));
        assert_eq!(query.text.value.chars().count(), 96);
        query.text.move_to(0, false);
        assert_eq!(query.text.right(), "ž".len());
    }

    #[test]
    fn keyboard_navigation_skips_disabled_items_and_history_keeps_only_command_ids() {
        let mut p = Palette::default();
        for &id in ACTIONS {
            p.remember(id);
        }
        p.remember("undo");
        p.remember("undo");
        assert_eq!(p.recent.len(), 6);
        assert_eq!(p.recent[0], "undo");
        assert!(!p.recent[1..].contains(&"undo"));
        let mut rows = [
            ("undo", Cmd::Undo),
            ("copy_fen", Cmd::Copy),
            ("open_fen", Cmd::Fen),
        ]
        .map(|(id, cmd)| Item {
            action: Action { id, cmd },
            label: "",
            binding: String::new(),
            recent: None,
            rank: 1,
            disabled: (cmd == Cmd::Undo).then_some("disabled"),
        });
        for (dir, i) in [(0, 1), (1, 2), (1, 1), (-1, 2)] {
            p.select(&rows, dir);
            assert_eq!(p.selected, Some(rows[i].action));
        }
        p.select(&rows[..1], 0);
        assert!(p.selected.is_none());
        rows[0].rank = 0;
        p.select(&rows, 0);
        assert!(p.selected.is_none());
        p.select(&rows, 1);
        assert_eq!(p.selected, Some(rows[1].action));
        p.select(&[], -1);
        assert!(p.selected.is_none());
        p.query.replace(0..0, "private");
        p.close();
        assert!(p.query.text.value.is_empty() && p.query.back.is_empty());
        assert_eq!(p.recent[0], "undo");
    }
}
