//! Pixel Sommelier edits an isolated theme draft. The preview has no access to
//! a Workbench, capture session, engine, or the user's game.
use super::px;
use super::*;
use crate::board::Board;
use gazchess_game::Game;
use gazchess_palette::{
    ALL_ROLES, Color, Palette,
    Role::{self, *},
    ThemeFile, builtin,
};
use std::{
    cell::{OnceCell, RefCell},
    collections::BTreeSet,
    sync::Arc,
};

const WIDTH: f32 = 262.;
const SQUARE: f32 = 28.;
const EXAMPLE: &str = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
const CHECK: &str = "rnbqkbnr/ppp1pppp/8/1B1p4/4P3/8/PPPP1PPP/RNBQK1NR b KQkq - 1 2";
const MATE: &str = "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3";
const SCENES: [&str; 6] = ["move", "mate", "check", "piece", "capture", "lost"];

fn message(name: &str) -> &'static str {
    tr(&format!("color.{name}"))
}

fn role_name(role: Role) -> &'static str {
    message(role.key())
}

fn group(role: Role) -> &'static str {
    role.key().split_once('.').unwrap().0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    Name,
    Value,
    Alpha,
}

impl Field {
    const ALL: [Self; 3] = [Self::Name, Self::Value, Self::Alpha];

    fn focused<T: PartialEq>(fields: &[T; 3], focused: &T) -> Option<Self> {
        fields
            .iter()
            .position(|field| field == focused)
            .map(|i| Self::ALL[i])
    }
}

struct Input {
    field: Field,
    role: Role,
    original: Color,
    title: String,
    text: String,
    cursor: usize,
    selected: bool,
    invalid: bool,
}

impl Input {
    fn insert(&mut self, value: &str) {
        if self.selected {
            self.text.clear();
            self.cursor = 0;
            self.selected = false;
        }
        let limit: usize = if self.field == Field::Name { 128 } else { 64 };
        let room = limit.saturating_sub(self.text.chars().count());
        let value: String = value
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(c, '\u{202e}' | '\u{202d}' | '\u{2028}' | '\u{2029}')
            })
            .take(room)
            .collect();
        self.text.insert_str(self.cursor, &value);
        self.cursor += value.len();
    }

    fn key(&mut self, key: &str) {
        let prev = self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |p| p.0);
        let next = self.cursor
            + self.text[self.cursor..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
        match key {
            "home" => self.cursor = 0,
            "end" => self.cursor = self.text.len(),
            "left" => self.cursor = if self.selected { 0 } else { prev },
            "right" => self.cursor = if self.selected { self.text.len() } else { next },
            "backspace" | "delete" if self.selected => self.insert(""),
            "backspace" => {
                self.text.replace_range(prev..self.cursor, "");
                self.cursor = prev;
            }
            "delete" => self.text.replace_range(self.cursor..next, ""),
            _ => return,
        }
        self.selected = false;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Format {
    Hex,
    Rgb,
    Hsv,
}

impl Format {
    fn display(self, color: Color) -> String {
        match self {
            Self::Hex => color.hex(),
            Self::Rgb => {
                let [r, g, b, _] = color.rgba();
                format!("{r}, {g}, {b}")
            }
            Self::Hsv => {
                let (h, s, v) = color.hsv();
                format!("{h:.2}, {s:.2}, {v:.2}")
            }
        }
    }

    fn parse(self, input: &str, alpha: u8) -> Option<Color> {
        let text = input.trim();
        let value = match self {
            Self::Hex if !text.starts_with('#') => format!("#{text}"),
            Self::Rgb if !text.contains('(') => format!("rgb({text})"),
            Self::Hsv if !text.contains('(') => format!("hsv({text})"),
            _ => text.to_owned(),
        };
        let color = Color::parse(&value)?;
        let explicit =
            (value.starts_with('#') && value.len() == 9) || value.matches(',').count() == 3;
        Some(if explicit {
            color
        } else {
            color.with_alpha(alpha)
        })
    }
}

pub(super) struct ColorEditor {
    pub(super) theme: ThemeFile,
    pins: BTreeSet<Role>,
    revision: u64,
    role: Role,
    format: Format,
    input: Option<Input>,
    input_focus: OnceCell<[FocusHandle; 3]>,
    sampling: bool,
    scene: &'static str,
    unresolved: bool,
    board: RefCell<BoardPreview>,
}

impl ColorEditor {
    fn selected_role(&self, full: bool) -> Role {
        if full { self.role } else { Accent }
    }

    pub(super) fn new(theme: ThemeFile) -> Self {
        Self {
            theme,
            pins: BTreeSet::new(),
            revision: 0,
            role: Accent,
            format: Format::Hex,
            input: None,
            input_focus: OnceCell::new(),
            sampling: false,
            scene: "move",
            unresolved: false,
            board: RefCell::default(),
        }
    }

    pub(super) fn editing(&self) -> bool {
        self.input.is_some() || self.sampling
    }

    pub(super) fn stop_edit(&mut self) {
        if let Some(input) = self.input.take()
            && input.invalid
        {
            self.restore_input(input);
        }
        self.sampling = false;
    }

    fn focus(&self, field: Field, cx: &App) -> &FocusHandle {
        &self
            .input_focus
            .get_or_init(|| Field::ALL.map(|_| cx.focus_handle().tab_stop(true)))[field as usize]
    }

    fn focused_field(&self, w: &Window, cx: &App) -> Option<Field> {
        Field::focused(self.input_focus.get()?, &w.focused(cx)?)
    }

    fn begin_field(&mut self, field: Field, role: Role) {
        let color = self.theme.palette[role];
        let text = match field {
            Field::Name => self.theme.name.clone(),
            Field::Value => self.format.display(color),
            Field::Alpha => color.alpha().to_string(),
        };
        self.begin(field, role, text);
    }

    fn set_palette(&mut self, palette: Palette) {
        if self.theme.palette != palette {
            self.theme.palette = palette;
            self.revision += 1;
        }
    }

    fn set_color(&mut self, role: Role, color: Color) {
        let mut palette = self.theme.palette;
        palette[role] = color;
        self.set_palette(palette);
    }

    fn restore_input(&mut self, input: Input) {
        if input.field == Field::Name {
            self.theme.name = input.title;
        } else {
            self.set_color(input.role, input.original);
        }
    }

    fn toggle_pin(&mut self, role: Role) {
        if !self.pins.remove(&role) {
            self.pins.insert(role);
        }
        self.revision += 1;
    }

    pub(super) fn palette_request(&self) -> (Palette, BTreeSet<Role>, u64) {
        (self.theme.palette, self.pins.clone(), self.revision)
    }

    pub(super) fn randomize(&mut self) {
        self.set_palette(self.theme.palette.random(&self.pins));
    }

    pub(super) fn generate(&mut self) {
        self.set_palette(
            self.theme
                .palette
                .generate(self.theme.palette[Accent], &self.pins),
        );
    }

    pub(super) fn apply_palette(&mut self, revision: u64, palette: Option<Palette>) -> bool {
        if revision != self.revision {
            return false;
        }
        if let Some(palette) = palette {
            if self
                .input
                .as_ref()
                .is_some_and(|input| input.field != Field::Name)
            {
                self.stop_edit();
            }
            self.set_palette(palette);
            self.unresolved = false;
        }
        true
    }

    fn begin(&mut self, field: Field, role: Role, text: String) {
        self.input = Some(Input {
            original: self.theme.palette[role],
            title: self.theme.name.clone(),
            role,
            field,
            cursor: text.len(),
            text,
            selected: true,
            invalid: false,
        });
    }

    fn refresh(&mut self) {
        let Some(input) = &mut self.input else { return };
        let value = input.text.trim();
        if input.field == Field::Name {
            input.invalid = value.is_empty();
            if !input.invalid {
                self.theme.name = value.to_owned();
            }
        } else {
            let color = match input.field {
                Field::Alpha => value.parse().ok().map(|a| input.original.with_alpha(a)),
                _ => self.format.parse(value, input.original.alpha()),
            };
            input.invalid = color.is_none();
            self.theme.palette[input.role] = color.unwrap_or(input.original);
            self.revision += 1;
        }
        self.unresolved = false;
    }

    fn select(&mut self, role: Role, sample: Color, full: bool) {
        if self.sampling {
            let target = if full { self.role } else { Accent };
            self.set_color(target, sample);
        } else if full {
            self.role = role;
        }
        self.stop_edit();
        self.unresolved = false;
    }

    fn repair(&mut self) {
        let p = self.theme.palette.repaired(&self.pins);
        self.unresolved = !p.conflicts().is_empty();
        self.set_palette(p);
    }
}

impl Settings {
    pub(super) fn edit_focused_color(&mut self, w: &Window, cx: &App) {
        if let Some(editor) = &mut self.colors
            && let Some(field) = editor.focused_field(w, cx)
        {
            editor.begin_field(
                field,
                editor.selected_role(current(cx).appearance.sommelier),
            );
        }
    }

    pub(super) fn editor_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = &mut self.colors else {
            return false;
        };
        if !editor.editing() {
            return false;
        }
        let k = &e.keystroke;
        let key = k.key.to_lowercase();
        let ctrl = k.modifiers.control;
        if key == "tab" || (ctrl && matches!(key.as_str(), "f" | "а")) {
            editor.stop_edit();
            return false;
        }
        if let Some(input) = &editor.input
            && editor.focused_field(w, cx) != Some(input.field)
        {
            editor.stop_edit();
            return false;
        }
        if key == "escape" {
            if let Some(input) = editor.input.take() {
                editor.restore_input(input);
            }
            editor.stop_edit();
        } else if let Some(input) = &mut editor.input {
            match key.as_str() {
                "enter" => {
                    if !input.invalid {
                        editor.stop_edit();
                    }
                }
                "a" | "ф" if ctrl => input.selected = true,
                "v" | "м" if ctrl => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        input.insert(text.trim());
                        editor.refresh();
                    }
                }
                "c" | "с" | "x" | "ч" if ctrl => {
                    cx.write_to_clipboard(ClipboardItem::new_string(input.text.clone()));
                    if matches!(key.as_str(), "x" | "ч") {
                        input.selected = true;
                        input.insert("");
                        editor.refresh();
                    }
                }
                "backspace" | "delete" | "left" | "right" | "home" | "end" => {
                    input.key(&key);
                    if matches!(key.as_str(), "backspace" | "delete") {
                        editor.refresh();
                    }
                }
                _ if !ctrl && !k.modifiers.alt && !k.modifiers.platform => {
                    if key == "space" {
                        input.insert(" ");
                        editor.refresh();
                    } else if let Some(chars) = &k.key_char {
                        input.insert(chars);
                        editor.refresh();
                    }
                }
                _ => {}
            }
        } else {
            return false;
        }
        true
    }

    pub(crate) fn smoke_color_tab(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let editor = self.colors.as_mut().ok_or("no color draft")?;
        editor.focus(Field::Value, cx).focus(w, cx);
        self.edit_focused_color(w, cx);
        let mut tab = crate::smoke::key("tab", false);
        for field in [Field::Alpha, Field::Value] {
            self.key(&tab, w, cx);
            let editor = self.colors.as_ref().unwrap();
            if editor.focused_field(w, cx) != Some(field)
                || editor.input.as_ref().map(|input| input.field) != Some(field)
                || self.search.is_focused(w)
            {
                return Err(format!("color Tab did not focus and edit {field:?}"));
            }
            tab.keystroke.modifiers.shift = true;
        }
        Ok(())
    }
}

fn control(
    id: impl Into<SharedString>,
    active: bool,
    cx: &mut Context<Settings>,
    action: impl Fn(&mut ColorEditor) + Copy + 'static,
) -> Stateful<Div> {
    let invoke = move |s: &mut Settings, _: &mut Window, cx: &mut Context<Settings>| {
        if let Some(editor) = &mut s.colors {
            editor.stop_edit();
            editor.unresolved = false;
            action(editor);
            cx.notify();
        }
    };
    field_button(id, active, cx)
        .focusable()
        .tab_stop(true)
        .on_click(cx.listener(move |s, _, w, cx| invoke(s, w, cx)))
        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                if !e.is_held {
                    invoke(s, w, cx);
                }
            }
        }))
}

fn field_button(
    id: impl Into<SharedString>,
    active: bool,
    cx: &Context<Settings>,
) -> Stateful<Div> {
    let t = theme(cx);
    let button = row()
        .h(px(26.))
        .px(px(5.))
        .rounded(px(3.))
        .justify_center()
        .whitespace_nowrap()
        .text_size(px(11.5))
        .border_1()
        .bg(rgb(if active { t.selected } else { t.color(Button) }))
        .border_color(rgb(if active { t.accent } else { t.rule }))
        .id(id.into())
        .cursor_pointer()
        .hover(move |d| d.bg(rgb(t.color(Hover))).border_color(rgb(t.subtle)))
        .active(move |d| d.bg(rgb(t.color(Pressed))))
        .focus_visible(move |d| d.border_color(rgb(t.color(Focus))).border_2());
    reveal_on_tab(button, cx)
}

fn input_field(
    editor: &ColorEditor,
    field: Field,
    role: Role,
    value: String,
    cx: &mut Context<Settings>,
) -> Stateful<Div> {
    let t = theme(cx);
    let editing = editor
        .input
        .as_ref()
        .filter(|i| i.field == field && i.role == role);
    let display = if let Some(i) = editing {
        let mut text = i.text.clone();
        if !i.selected {
            text.insert(i.cursor, '│');
        }
        text
    } else {
        value
    };
    let selected = editing.is_some_and(|i| i.selected);
    let invalid = editing.is_some_and(|i| i.invalid);
    let focus = editor.focus(field, cx).clone();
    let begin = move |s: &mut Settings, w: &mut Window, cx: &mut Context<Settings>| {
        if let Some(editor) = &mut s.colors {
            editor.stop_edit();
            editor.begin_field(field, role);
            editor.focus(field, cx).focus(w, cx);
            cx.notify();
        }
    };
    field_button(format!("input-{field:?}"), editing.is_some(), cx)
        .track_focus(&focus)
        .tab_stop(true)
        .on_click(cx.listener(move |s, _, w, cx| begin(s, w, cx)))
        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
            if !e.is_held
                && matches!(e.keystroke.key.as_str(), "enter" | "space")
                && s.colors
                    .as_ref()
                    .is_some_and(|editor| editor.input.is_none())
            {
                begin(s, w, cx);
                cx.stop_propagation();
            }
        }))
        .cursor_text()
        .justify_start()
        .when(invalid, |d| d.border_color(rgb(t.warning)))
        .child(
            div()
                .truncate()
                .min_w_0()
                .when(field != Field::Name, |d| d.font_family(MONO))
                .when(selected, |d| d.bg(rgb(t.accent)).text_color(rgb(t.editor)))
                .child(display),
        )
}

/// A preview target chooses a role, or copies its displayed color when the
/// eyedropper is active. None of these clicks dispatch chess commands.
fn target(
    id: impl Into<SharedString>,
    role: Role,
    sample: Color,
    cx: &mut Context<Settings>,
) -> Stateful<Div> {
    let full = current(cx).appearance.sommelier;
    div()
        .id(id.into())
        .cursor_pointer()
        .on_click(cx.listener(move |s, _, _, cx| {
            if let Some(editor) = &mut s.colors {
                editor.select(role, sample, full);
                cx.notify();
            }
        }))
}

fn position(scene: &str) -> Game {
    Game::from_fen(match scene {
        "check" => CHECK,
        "mate" => MATE,
        _ => EXAMPLE,
    })
    .expect("valid preview FEN")
}

fn square_role(scene: &str, i: usize, p: Palette) -> (Role, Color) {
    let tile = if (i / 8 + i % 8).is_multiple_of(2) {
        Light
    } else {
        Dark
    };
    match (scene, i) {
        ("mate", 60) | ("check", 4) => (Check, p[Check]),
        ("piece", 62) => (BoardSelected, p[BoardSelected]),
        ("piece", 45 | 47 | 52) => (Legal, p[Legal]),
        ("move" | "capture", 35 | 43 | 51) => (Arrow, p[Arrow]),
        ("move" | "capture" | "piece", 12 | 28) => {
            (Highlight, p[Highlight].with_alpha(173).over(p[tile]))
        }
        _ => (tile, p[tile]),
    }
}

#[derive(Default)]
struct BoardPreview {
    requested: Option<(&'static str, Palette)>,
    rendered: Option<Arc<RenderImage>>,
}

fn sample_board(scene: &str, palette: Palette) -> Board {
    let selected = (scene == "piece").then_some(62);
    let uci = if matches!(scene, "move" | "capture") {
        "d2d4"
    } else {
        ""
    };
    let mut board = Board::new(
        &position(scene),
        selected,
        uci,
        Theme::from_palette(palette, false),
        false,
        448,
    );
    if matches!(scene, "move" | "capture" | "piece") {
        board.last = Some((12, 28));
    }
    board
}

impl ColorEditor {
    fn board_image(
        &self,
        palette: Palette,
        cx: &mut Context<Settings>,
    ) -> Option<Arc<RenderImage>> {
        // Repaint only when a board color or the sample position changes.
        // Board::render uses the same SVG renderer as the live widget.
        let key = (self.scene, Palette::default().with_board(palette));
        let mut cache = self.board.borrow_mut();
        if cache.requested != Some(key) {
            cache.requested = Some(key);
            let task = cx.background_spawn(async move { sample_board(key.0, key.1).render() });
            cx.spawn(async move |view, cx| {
                let image = task.await;
                let _ = view.update(cx, |s, cx| {
                    let Some(editor) = &mut s.colors else { return };
                    let cache = editor.board.get_mut();
                    if cache.requested == Some(key) {
                        if let Some(old) = cache.rendered.replace(image) {
                            cx.drop_image(old, None);
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cache.rendered.clone()
    }
}

fn board_preview(editor: &ColorEditor, p: Palette, cx: &mut Context<Settings>) -> Div {
    let scene = editor.scene;
    let size = SQUARE * 8.;
    let area = div().relative().size(px(size)).flex_shrink_0();
    if scene == "lost" {
        return area
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(px(8.))
            .bg(rgb(p[Panel].rgb24()))
            .child(
                target("preview-lost", Error, p[Error], cx)
                    .text_color(rgb(p[Error].rgb24()))
                    .child(tr("capture.missing")),
            )
            .child(
                target("preview-warn", Warning, p[Warning], cx)
                    .text_color(rgb(p[Warning].rgb24()))
                    .child(tr("capture.lost")),
            );
    }
    let image = editor.board_image(p, cx);
    let loading = image.is_none();
    area.when_some(image, |d, image| d.child(img(image).size(px(size))))
        .children((0..64).map(|i| {
            let (role, color) = square_role(scene, i, p);
            let (x, y) = (i % 8, i / 8);
            target(format!("preview-cell-{i}"), role, color, cx)
                .absolute()
                .left(px(x as f32 * SQUARE))
                .top(px(y as f32 * SQUARE))
                .size(px(SQUARE))
                .when(loading, |d| {
                    let tile = if (x + y).is_multiple_of(2) {
                        Light
                    } else {
                        Dark
                    };
                    d.bg(rgb(p[tile].rgb24()))
                })
        }))
}

fn preview(editor: &ColorEditor, cx: &mut Context<Settings>) -> Div {
    let p = editor.theme.palette.opaque(Color::rgb(0x282c33));
    let scene = editor.scene;
    let (main, value, status, caption) = match scene {
        "lost" => ("—", "—", Warning, tr("capture.lost")),
        "capture" => ("d2 → d4", "+0.24", Capture, tr("capture.enabled")),
        "piece" => ("g1", "+0.24", Idle, tr("game.white_turn")),
        "mate" => (tr("game.black_wins"), "−M0", Error, tr("color.mate")),
        "check" => ("f1 → b5", "+0.19", Warning, tr("game.check")),
        _ => ("d2 → d4", "+0.24", Idle, tr("capture.disabled")),
    };
    let mut bar = row()
        .gap_0()
        .h(px(9.))
        .w_full()
        .rounded(px(2.))
        .overflow_hidden();
    for (role, w) in [(White, 91.), (Draw, 74.), (Black, 59.)] {
        bar = bar.child(
            target(format!("preview-{}", role.key()), role, p[role], cx)
                .w(px(w))
                .h_full()
                .bg(rgb(p[role].rgb24())),
        );
    }
    col()
        .w(px(244.))
        .max_w(relative(1.))
        .flex_shrink_0()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(rgb(p[Background].rgb24()))
        .border_1()
        .border_color(rgb(p[Divider].rgb24()))
        .child(
            row()
                .h(px(28.))
                .px(px(9.))
                .bg(rgb(p[Chrome].rgb24()))
                .child(
                    target("preview-chrome", Chrome, p[Chrome], cx)
                        .font_family(MONO)
                        .text_color(rgb(p[Text].rgb24()))
                        .child("GazChess"),
                )
                .child(space())
                .child(
                    target("preview-title", Secondary, p[Secondary], cx)
                        .text_color(rgb(p[Secondary].rgb24()))
                        .child(message("preview")),
                ),
        )
        .child(
            col()
                .p(px(9.))
                .gap(px(7.))
                .child(
                    row()
                        .h(px(23.))
                        .child(
                            target("preview-primary", Accent, p[Accent], cx)
                                .text_color(rgb(p[Accent].rgb24()))
                                .font_weight(FontWeight::MEDIUM)
                                .child(main),
                        )
                        .child(
                            target("preview-fill", Background, p[Background], cx)
                                .flex_1()
                                .h_full(),
                        )
                        .child(
                            target("preview-eval", Evaluation, p[Evaluation], cx)
                                .font_family(MONO)
                                .text_color(rgb(p[Evaluation].rgb24()))
                                .child(value),
                        ),
                )
                .child(board_preview(editor, p, cx))
                .child(
                    target("preview-forecast", Forecast, p[Forecast], cx)
                        .text_color(rgb(p[Forecast].rgb24()))
                        .child(tr("engine.forecast")),
                )
                .child(bar)
                .child(
                    row()
                        .h(px(28.))
                        .bg(rgb(p[Panel].rgb24()))
                        .child(
                            target("preview-panel", Panel, p[Panel], cx)
                                .w(px(16.))
                                .h_full(),
                        )
                        .child(
                            target("preview-board", Text, p[Text], cx)
                                .text_color(rgb(p[Text].rgb24()))
                                .child(tr("widget.board")),
                        )
                        .child(space())
                        .child(
                            target("preview-action", Button, p[Button], cx)
                                .rounded(px(3.))
                                .px(px(8.))
                                .py(px(4.))
                                .bg(rgb(p[Button].rgb24()))
                                .text_color(rgb(p[Text].rgb24()))
                                .hover(move |d| d.bg(rgb(p[Hover].rgb24())))
                                .active(move |d| d.bg(rgb(p[Pressed].rgb24())))
                                .child(match scene {
                                    "lost" => tr("capture.retry"),
                                    "capture" => tr("capture.stop"),
                                    _ => tr("capture.start"),
                                }),
                        ),
                ),
        )
        .child(
            row()
                .px(px(9.))
                .h(px(25.))
                .bg(rgb(p[Chrome].rgb24()))
                .child(
                    target("preview-status", status, p[status], cx)
                        .text_color(rgb(p[status].rgb24()))
                        .child(caption),
                ),
        )
}

fn fields(editor: &ColorEditor, role: Role, cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let color = editor.theme.palette[role];
    let mut formats = row().flex_wrap().child(
        div()
            .size(px(23.))
            .rounded(px(3.))
            .border_1()
            .border_color(rgb(t.rule))
            .bg(rgba(color.0)),
    );
    for (format, title) in [
        (Format::Hex, "HEX"),
        (Format::Rgb, "RGB"),
        (Format::Hsv, "HSV"),
    ] {
        formats = formats.child(
            control(
                format!("format-{title}"),
                editor.format == format,
                cx,
                move |ed| ed.format = format,
            )
            .w(px(47.))
            .child(title),
        );
    }
    let sampling = editor.sampling;
    formats = formats.child(
        control("eyedropper", sampling, cx, move |ed| {
            ed.sampling = !sampling
        })
        .flex_1()
        .child(div().min_w_0().truncate().child(message("sample"))),
    );
    let mut strip = row().gap_0().rounded(px(3.)).overflow_hidden();
    for i in 0..16 {
        let chip = match i {
            0 => Color::rgb(0x000000),
            1 => Color::rgb(0xffffff),
            _ => Color::from_hsv((i - 2) as f32 * 360. / 14., 58., 92., 255).unwrap(),
        };
        strip = strip.child(
            control(format!("hue-{i}"), false, cx, move |ed| {
                ed.set_color(role, chip.with_alpha(color.alpha()))
            })
            .rounded_none()
            .border_0()
            .p_0()
            .flex_1()
            .h(px(16.))
            .bg(rgb(chip.rgb24())),
        );
    }
    let pinned = editor.pins.contains(&role);
    col()
        .gap(px(6.))
        .flex_shrink_0()
        .child(formats)
        .child(strip)
        .child(
            row()
                .child(
                    input_field(editor, Field::Value, role, editor.format.display(color), cx)
                        .flex_1()
                        .min_w_0(),
                )
                .child(small(t).child("α"))
                .child(
                    input_field(editor, Field::Alpha, role, color.alpha().to_string(), cx)
                        .w(px(48.)),
                ),
        )
        .child(
            row()
                .child(
                    control("pin-color", pinned, cx, move |ed| {
                        ed.toggle_pin(role);
                    })
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .child(message(if pinned { "pinned" } else { "pin" })),
                    ),
                )
                .child(
                    control("reset-color", false, cx, move |ed| {
                        let base = builtin(&ed.theme.base).unwrap_or_default();
                        ed.set_color(role, base[role]);
                    })
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(message("reset"))),
                ),
        )
}

fn roles(editor: &ColorEditor, cx: &mut Context<Settings>) -> Div {
    let group_id = group(editor.role);
    let mut picker = col().gap(px(4.));
    for pair in [Background, Light, White, Idle].chunks(2) {
        let mut line = row().flex_wrap();
        for &role in pair {
            let category = group(role);
            line = line.child(
                control(
                    format!("group-{category}"),
                    category == group_id,
                    cx,
                    move |ed| ed.role = role,
                )
                .w(px(128.))
                .max_w(relative(1.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(message(&format!("group.{category}"))),
                ),
            );
        }
        picker = picker.child(line);
    }
    let entries: Vec<_> = ALL_ROLES
        .iter()
        .copied()
        .filter(|&r| group(r) == group_id)
        .collect();
    for pair in entries.chunks(2) {
        let mut line = row().flex_wrap();
        for &role in pair {
            let color = editor.theme.palette[role];
            line = line.child(
                control(
                    format!("role-{}", role.key()),
                    role == editor.role,
                    cx,
                    move |ed| ed.role = role,
                )
                .w(px(128.))
                .max_w(relative(1.))
                .h(px(23.))
                .justify_start()
                .gap(px(4.))
                .child(
                    div()
                        .size(px(11.))
                        .flex_shrink_0()
                        .rounded(px(2.))
                        .bg(rgba(color.0)),
                )
                .child(div().min_w_0().truncate().child(role_name(role)))
                .when(editor.pins.contains(&role), |d| d.child("•")),
            );
        }
        picker = picker.child(line);
    }
    picker
}

fn conflicts(editor: &ColorEditor, cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let issues = editor.theme.palette.conflicts();
    let mut list = col().gap(px(4.)).flex_shrink_0().child(
        row()
            .h(px(28.))
            .child(message("contrast"))
            .child(space())
            .when(issues.is_empty(), |d| {
                d.child(small(t).child(message("clear")))
            })
            .when(!issues.is_empty(), |d| {
                d.child(
                    control("repair-palette", false, cx, ColorEditor::repair).child(message("fix")),
                )
            }),
    );
    let mut shown = BTreeSet::new();
    for issue in issues {
        let role = issue.role;
        if !shown.insert((role, issue.other)) {
            continue;
        }
        let other = match issue.reason {
            "white_piece" | "black_piece" => message(issue.reason),
            _ => role_name(issue.other),
        };
        list = list.child(
            control(
                format!("color-issue-{}-{}", role.key(), issue.other.key()),
                false,
                cx,
                move |ed| ed.role = role,
            )
            .justify_start()
            .child(div().size(px(9.)).rounded_full().bg(rgb(t.warning)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(format!("{} ↔ {other}", role_name(role))),
            )
            .child(space())
            .child(
                small(t)
                    .font_family(MONO)
                    .child(format!("{:.2} / {:.2}", issue.ratio, issue.minimum)),
            )
            .child("→")
            .child(
                div()
                    .size(px(12.))
                    .rounded(px(2.))
                    .bg(rgba(issue.suggestion.0)),
            )
            .child(small(t).font_family(MONO).child(issue.suggestion.hex())),
        );
    }
    list.when(editor.unresolved, |d| {
        d.child(small(t).text_color(rgb(t.warning)).child(message("locked")))
    })
}

impl Settings {
    pub(super) fn editor_view(&self, cx: &mut Context<Self>) -> Div {
        let Some(editor) = &self.colors else {
            return div();
        };
        let t = theme(cx);
        let full = current(cx).appearance.sommelier;
        let role = editor.selected_role(full);
        let mut scenes = row().gap(px(4.));
        for scene in SCENES {
            scenes = scenes.child(
                control(
                    format!("scene-{scene}"),
                    editor.scene == scene,
                    cx,
                    move |ed| ed.scene = scene,
                )
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(message(scene))),
            );
        }
        let panel = col()
            .w(px(WIDTH))
            .max_w(relative(1.))
            .gap(px(7.))
            .flex_shrink_0()
            .child(
                row()
                    .child(div().font_weight(FontWeight::MEDIUM).child(role_name(role)))
                    .child(space())
                    .child(small(t).font_family(MONO).child(role.key())),
            )
            .child(fields(editor, role, cx))
            .when(full, |d| d.child(rule(t)).child(roles(editor, cx)));
        col()
            .w(px(518.))
            .max_w(relative(1.))
            .gap(px(8.))
            .flex_shrink_0()
            .child(
                row().child(message("name")).child(
                    input_field(editor, Field::Name, role, editor.theme.name.clone(), cx)
                        .flex_1()
                        .min_w_0(),
                ),
            )
            .when_some(editor.input.as_ref(), |d, i| {
                d.child(
                    small(t)
                        .when(i.invalid, |s| s.text_color(rgb(t.warning)))
                        .child(message(if i.invalid { "invalid" } else { "hint" })),
                )
            })
            .when(
                full && editor.theme.palette[role].rgb24() == 0x141619,
                |d| {
                    d.child(
                        small(t)
                            .text_color(rgb(t.accent))
                            .child(tr("guide.sommelier")),
                    )
                },
            )
            .child(scenes)
            .when(editor.sampling, |d| {
                d.child(small(t).child(message("sampling")))
            })
            .child(
                row()
                    .gap(px(12.))
                    .flex_wrap()
                    .items_start()
                    .child(panel)
                    .child(preview(editor, cx)),
            )
            .when(full, |d| d.child(rule(t)).child(conflicts(editor, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Color, ColorEditor, Field, Format, Role, ThemeFile, position, sample_board, square_role,
    };

    fn editor() -> ColorEditor {
        ColorEditor::new(ThemeFile {
            name: "Graphite".into(),
            author: "GazChess".into(),
            base: "graphite".into(),
            palette: Default::default(),
        })
    }

    #[test]
    fn formats_round_trip_with_independent_alpha() {
        let color = Color(0x91c3ff80);
        for format in [Format::Hex, Format::Rgb, Format::Hsv] {
            assert_eq!(
                format.parse(&format.display(color), color.alpha()),
                Some(color)
            );
        }
        assert_eq!(Format::Hex.parse("abcdef", 111), Some(Color(0xabcdef6f)));
        assert_eq!(Format::Rgb.parse("12, 32, 256", 111), None);
        assert_eq!(Format::Hsv.parse("210, 35%, 75%", 78).unwrap().alpha(), 78);
    }

    #[test]
    fn color_text_input_routes_hex_and_alpha_to_their_own_focus() {
        let [name, hex, alpha] = ["name", "hex", "alpha"];
        let fields = [name, hex, alpha];
        assert_eq!(Field::focused(&fields, &hex), Some(Field::Value));
        assert_eq!(Field::focused(&fields, &alpha), Some(Field::Alpha));
        assert_eq!(Field::focused(&fields, &"search"), None);
    }

    #[test]
    fn image_palette_is_discarded_after_manual_color_edits_or_pin_changes() {
        let mut draft = editor();
        let (mut generated, _, initial) = draft.palette_request();
        generated[Role::Accent] = Color::rgb(0x123456);
        draft.begin_field(Field::Value, Role::Accent);
        draft.input.as_mut().unwrap().insert("abcdef");
        draft.refresh();
        assert!(!draft.apply_palette(initial, Some(generated)));
        assert_eq!(draft.theme.palette[Role::Accent].rgb24(), 0xabcdef);
        draft.stop_edit();

        let (_, _, before_pin) = draft.palette_request();
        draft.toggle_pin(Role::Accent);
        assert!(!draft.apply_palette(before_pin, Some(generated)));
        let (_, pins, current) = draft.palette_request();
        assert!(pins.contains(&Role::Accent));
        assert!(draft.apply_palette(current, Some(generated)));
        assert_eq!(draft.theme.palette, generated);
    }

    #[test]
    fn editing_preview_never_changes_the_original_theme() {
        let mut draft = editor();
        let original = draft.theme.palette;
        draft.begin(Field::Name, Role::Accent, draft.theme.name.clone());
        let input = draft.input.as_mut().unwrap();
        input.insert("Белая ладья");
        input.key("left");
        input.key("backspace");
        input.insert("ь");
        draft.refresh();
        draft.stop_edit();
        assert_eq!(draft.theme.name, "Белая ладья");
        draft.begin(Field::Alpha, Role::Accent, "255".into());
        draft.input.as_mut().unwrap().insert("300");
        draft.refresh();
        assert!(draft.input.as_ref().unwrap().invalid);
        draft.stop_edit();
        assert_eq!(draft.theme.palette, original);
        draft.select(Role::Arrow, original[Role::Arrow], true);
        assert_eq!(draft.role, Role::Arrow);
        draft.sampling = true;
        draft.select(Role::Dark, original[Role::Dark], true);
        assert_eq!(draft.theme.palette[Role::Arrow], original[Role::Dark]);
        assert_eq!(original, editor().theme.palette);
        draft.pins.insert(Role::Arrow);
        draft.repair();
        assert_eq!(draft.theme.palette[Role::Arrow], original[Role::Dark]);
        draft.sampling = true;
        draft.select(Role::Panel, original[Role::Panel], false);
        assert_eq!(draft.theme.palette[Role::Accent], original[Role::Panel]);
        assert_eq!(draft.role, Role::Arrow);
    }

    #[test]
    fn preview_positions_are_real_and_targets_match_the_knight() {
        let p = editor().theme.palette;
        assert!(position("mate").outcome().is_some());
        assert!(position("check").is_check());
        assert!(position("check").outcome().is_none());
        assert!(position("move").targets(51).contains(&35));
        let targets = position("piece").targets(62);
        for i in 0..64 {
            assert_eq!(
                square_role("piece", i, p).0 == Role::Legal,
                targets.contains(&i)
            );
        }
    }

    #[test]
    fn preview_pixels_include_pieces_squares_and_colored_overlays() {
        let mut p = editor().theme.palette;
        p[Role::Arrow] = Color::rgb(0x187acf);
        for scene in ["move", "capture", "piece", "check", "mate"] {
            let board = sample_board(scene, p);
            let image = board.render();
            let pixels = image.as_bytes(0).unwrap().as_chunks::<4>().0;
            let width = board.size as usize;
            let step = width / 8;
            let pixel = |x: usize, y: usize| {
                let [b, g, r, a] = pixels[y * width + x];
                Color(u32::from_be_bytes([r, g, b, a]))
            };
            assert_eq!(pixels.len(), width * width);
            assert_eq!(pixel(5, 5), p[Role::Light]);
            assert_eq!(pixel(step + 5, 5), p[Role::Dark]);
            assert_ne!(pixel(step / 2, step / 2), p[Role::Light]);
            let (square, offset, role) = match scene {
                "move" | "capture" => (43, step / 2, Role::Arrow),
                "piece" => (62, 5, Role::BoardSelected),
                "check" => (4, 5, Role::Check),
                _ => (60, 5, Role::Check),
            };
            assert_eq!(
                pixel(square % 8 * step + offset, square / 8 * step + offset),
                p[role],
                "{scene}"
            );
        }
    }
}
