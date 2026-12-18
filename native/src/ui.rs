mod academy_view;
mod engine_menu;
mod theme_menu;
pub(super) use theme_menu::ThemeMenu;
mod work_area;
use super::*;
use Command as Cmd;
pub(super) use academy_view::BranchNotation;
pub(super) use engine_menu::EngineMenu;
use gazchess_i18n::{
    analysis_time,
    messages::{Notice, notice, outcome},
    tr, tr_format,
};
use gazchess_palette::Role;
use std::sync::Arc;
use theme::{EDGE, TRAIN_EDGE, UI, scaled as px};

#[derive(Clone, Copy, Debug)]
enum AnalyzePlacement {
    Time,
    Details,
    Wide,
}

impl AnalyzePlacement {
    fn id(self) -> SharedString {
        format!("Analyze-{self:?}").into()
    }
}

fn row(h: f32) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .h(px(h))
        .flex_shrink_0()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn mono(text: impl Into<SharedString>, n: f32) -> Div {
    let text = text.into();
    let numeric =
        text.chars().any(|c| c.is_ascii_digit()) && !text.chars().any(|c| c.is_ascii_alphabetic());
    let (font, size, weight) = theme::font(if numeric { 2 } else { 1 }, n);
    div()
        .font_family(font)
        .font_weight(weight)
        .text_size(size)
        .line_height(px(n + 4.))
        .child(text)
}
fn label(text: impl Into<SharedString>) -> Div {
    div().whitespace_nowrap().child(text.into())
}
fn space() -> Div {
    div().flex_1()
}
/// The application ICO contains a PNG at each scale. Select its closest frame.
pub(crate) fn crown_png(pixels: f32) -> &'static [u8] {
    let ico = include_bytes!("../assets/gazchess.ico");
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let entry = ico[6..]
        .as_chunks::<16>()
        .0
        .iter()
        .take(count)
        .min_by_key(|entry| {
            let edge = if entry[0] == 0 {
                256
            } else {
                u32::from(entry[0])
            };
            edge.abs_diff(pixels.round() as u32)
        })
        .expect("GazChess icon has at least one frame");
    let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
    let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
    &ico[offset..offset + len]
}

pub(crate) fn crown(n: f32, scale: f32) -> impl IntoElement {
    img(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        crown_png(n * scale).to_vec(),
    )))
    .size(px(n))
}

/// A single-tone version of the tilted GazChess crown for small title bars.
/// Use vector geometry so the tips stay crisp at fractional UI scales.
pub(crate) fn title_crown(accent: u32) -> impl IntoElement {
    let source = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="56" height="56" viewBox="0 0 24 24">
        <g fill="#{accent:06x}" transform="rotate(10 12 12)">
        <path d="M2.5 8 8 11 12 5 16 11 21.5 8 19 17Q12 16 5 17ZM5.3 18.5Q12 17.5 18.7 18.5L19 21Q12 20 5 21Z"/>
        <circle cx="2.5" cy="6.6" r="1.7"/><circle cx="12" cy="3.6" r="1.9"/><circle cx="21.5" cy="6.6" r="1.7"/>
        </g></svg>"##
    );
    img(Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        source.into_bytes(),
    )))
    .size(px(14.))
    .flex_shrink_0()
}

pub(crate) struct Hint(pub(crate) SharedString);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = preferences::theme(cx);
        div()
            .max_w(px(310.))
            .px(px(8.))
            .py(px(4.))
            .bg(rgb(t.panel))
            .font_family(UI)
            .text_size(px(12.))
            .border_1()
            .border_color(rgb(t.rule))
            .rounded(px(3.))
            .text_color(rgb(t.text))
            .child(self.0.clone())
    }
}

fn icon(path: &str, color: u32, n: f32) -> impl IntoElement {
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40" viewBox="0 0 16 16"><path d="{path}" fill="none" stroke="#{color:06x}" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
    );
    img(Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        svg.into_bytes(),
    )))
    .size(px(n))
}
const MONITOR: &str = "M1 2.5H15V12H1ZM8 12V14M5 14H11";
const SCREEN: &str = "M2 6V2H6M10 2H14V6M14 10V14H10M6 14H2V10M6 8H10M8 6V10";
const ROBOT: &str =
    "M3 5H13Q14 5 14 6V13Q14 14 13 14H3Q2 14 2 13V6Q2 5 3 5ZM8 2V5M5 8V9M11 8V9M6 11H10";
const UNDO: &str = "M6 3L2 7L6 11M2 7H9Q14 7 14 13";
const RESET: &str = "M2 3V7H6M2 7A6 6 0 1 1 3 12";
const FLIP: &str = "M2 5H14L11 2M14 11H2L5 14";
const COPY: &str = "M6 5H14V14H6ZM10 3V2H2V11H4";
const BOARD: &str = "M2 2H14V14H2ZM2 7H14M7 2V14";
const SETTINGS: &str = "M6.5 1H9.5L10 3L11.5 3.8L13.5 3.3L15 5.8L13.5 7.3V8.7L15 10.2L13.5 12.7L11.5 12.2L10 13L9.5 15H6.5L6 13L4.5 12.2L2.5 12.7L1 10.2L2.5 8.7V7.3L1 5.8L2.5 3.3L4.5 3.8L6 3ZM10.4 8A2.4 2.4 0 1 1 5.6 8A2.4 2.4 0 1 1 10.4 8";
const THEME: &str = "M8 1.5A6.5 6.5 0 1 0 8 14.5A6.5 6.5 0 1 0 8 1.5ZM8 2V14M10 3V13M12 5V11";
const COMPACT: &str = "M2 2L6 6M2 6H6V2M14 14L10 10M10 14V10H14";
const EXPAND: &str = "M6 6L2 2M2 6V2H6M10 10L14 14M10 14H14V10";
const WIDE: &str = "M1 2.5H15V13.5H1ZM10 2.5V13.5";
const SIGNAL: &str = "M2 10V14M6 7V14M10 4V14M14 2V14";

fn percentages(wdl: [u16; 3]) -> [u16; 3] {
    let mut p = wdl.map(|v| v / 10);
    let mut left = 100u16.saturating_sub(p.iter().sum());
    let mut order = [0, 1, 2];
    order.sort_by_key(|&i| std::cmp::Reverse(wdl[i] % 10));
    for i in order {
        if left == 0 {
            break;
        }
        p[i] += 1;
        left -= 1;
    }
    p
}

impl Workbench {
    fn button(&self, cmd: Cmd, tip: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        self.styled_button(cmd, format!("{cmd:?}").into(), tip, None, cx)
    }

    fn styled_button(
        &self,
        cmd: Cmd,
        id: SharedString,
        tip: &'static str,
        colors: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.theme;
        if let Some(reason) = self.unavailable(cmd) {
            return row(28.)
                .justify_center()
                .opacity(0.55)
                .id(SharedString::from(format!("disabled-{id}")))
                .tooltip(move |_, cx| cx.new(|_| Hint(reason.into())).into());
        }
        let key = self.command_hint(cmd);
        let tip = if key.is_empty() {
            SharedString::from(tip)
        } else {
            tr_format("widget.shortcut", &[("action", tip), ("key", &key)]).into()
        };
        row(28.)
            .justify_center()
            .text_color(rgb(t.subtle))
            .rounded(px(3.))
            .id(id)
            .cursor_pointer()
            .focusable()
            .when(cmd == Cmd::Fen, |b| b.track_focus(&self.fen_opener))
            .tab_stop(true)
            .hover(move |s| match colors {
                Some((hover, _)) => s.bg(rgb(hover)),
                None if cmd == Cmd::Close => s.bg(rgb(0x813437)),
                None => s.bg(rgb(t.color(Role::Hover))).text_color(rgb(t.text)),
            })
            .active(move |s| {
                s.bg(rgb(
                    colors.map_or(t.color(Role::Pressed), |(_, pressed)| pressed)
                ))
            })
            .focus_visible(move |s| s.border_2().border_color(rgb(t.color(Role::Focus))))
            .tooltip(move |_, cx| cx.new(|_| Hint(tip.clone())).into())
            .on_click(cx.listener(move |s, _, w, cx| s.command(cmd, w, cx)))
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                if !e.is_held
                    && e.keystroke.modifiers == Modifiers::default()
                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                {
                    cx.stop_propagation();
                    s.command(cmd, w, cx);
                }
            }))
    }

    fn tool(
        &self,
        cmd: Cmd,
        path: &'static str,
        tip: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.button(cmd, tip, cx)
            .w(px(28.))
            .child(icon(path, self.theme.subtle, 14.))
    }

    fn analyze_tool(
        &self,
        placement: AnalyzePlacement,
        tip: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.styled_button(Cmd::Analyze, placement.id(), tip, None, cx)
            .w(px(28.))
            .child(icon(RESET, self.theme.subtle, 14.))
    }

    fn titlebar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let narrow = window.viewport_size().width < px(400.);
        let mode = if self.layout == Layout::Trainer {
            tr("widget.training")
        } else if self.phase == Phase::Manual {
            tr("widget.manual")
        } else {
            tr("widget.session")
        };
        row(28.)
            .bg(theme::chrome(&self.prefs.appearance, t.chrome, false))
            .border_b_1()
            .border_color(rgb(t.rule))
            .child(
                row(27.)
                    .flex_1()
                    .pl(px(8.))
                    .gap(px(if narrow { 4. } else { 7. }))
                    .window_control_area(WindowControlArea::Drag)
                    .when(cfg!(target_os = "linux"), |d| {
                        d.on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
                    })
                    .child(title_crown(t.accent))
                    .child(mono("GazChess", 12.).when(narrow, |d| {
                        d.text_size(theme::font(1, 12.).1.min(px(12.)))
                            .flex_shrink_0()
                    }))
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        mono(
                            if narrow {
                                mode.to_owned()
                            } else {
                                format!("/ {mode}")
                            },
                            11.5,
                        )
                        .when(narrow, |d| {
                            d.text_size(theme::font(1, 11.5).1.min(px(11.5)))
                        })
                        .min_w_0()
                        .text_color(rgb(t.subtle))
                        .truncate()
                        .id("widget-mode")
                        .tooltip(move |_, cx| cx.new(|_| Hint(mode.into())).into()),
                    ),
            )
            .child(self.tool(
                Cmd::Library,
                "M2 2H5V14H2ZM7 2H9V14H7ZM11 3L13 2L15 13L13 14Z",
                tr("settings.library"),
                cx,
            ))
            .when(
                matches!(self.layout, Layout::Trainer | Layout::Studio | Layout::Wide),
                |d| {
                    d.child(self.tool(
                        Cmd::SaveGame,
                        "M2 2H11L14 5V14H2ZM5 2V6H10V2M5 14V9H11V14",
                        tr("library.save"),
                        cx,
                    ))
                },
            )
            .child(if preferences::store(cx).error().is_some() {
                self.button(Cmd::Settings, tr("settings.failure"), cx)
                    .w(px(28.))
                    .child(icon(SETTINGS, t.warning, 14.))
            } else {
                self.tool(Cmd::Settings, SETTINGS, tr("widget.settings"), cx)
            })
            .child(self.tool(Cmd::Theme, THEME, tr("settings.theme"), cx))
            .when(self.layout != Layout::Trainer, |d| {
                d.child(self.tool(Cmd::LayoutMenu, WIDE, tr("settings.layout_menu"), cx))
                    .child(self.tool(
                        Cmd::Compact,
                        if self.layout == Layout::Compact {
                            EXPAND
                        } else {
                            COMPACT
                        },
                        tr("widget.compact"),
                        cx,
                    ))
            })
            .child(self.tool(Cmd::Minimize, "M3 8H13", tr("widget.minimize"), cx))
            .child(self.tool(Cmd::Close, "M3 3L13 13M13 3L3 13", tr("widget.close"), cx))
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let manual = self.phase == Phase::Manual;
        row(30.)
            .bg(theme::chrome(&self.prefs.appearance, t.panel, true))
            .px(px(4.))
            .border_b_1()
            .border_color(rgb(t.rule))
            .when(manual, |d| {
                d.child(self.tool(Cmd::Undo, UNDO, tr("widget.undo"), cx))
                    .child(self.tool(Cmd::Reset, RESET, tr("widget.reset"), cx))
            })
            .when(!manual, |d| {
                d.child(
                    row(28.)
                        .justify_center()
                        .w(px(56.))
                        .gap(px(6.))
                        .child(icon(MONITOR, t.subtle, 14.))
                        .child(mono(self.screen_number(), 11.)),
                )
            })
            .when(matches!(self.layout, Layout::Wide | Layout::Studio), |d| {
                d.child(self.tab_strip(cx))
            })
            .when(!matches!(self.layout, Layout::Wide | Layout::Studio), |d| {
                d.child(
                    row(30.)
                        .w(px(94.))
                        .justify_center()
                        .gap(px(8.))
                        .bg(rgb(t.editor))
                        .border_t_1()
                        .border_color(rgb(t.accent))
                        .child(icon(BOARD, t.accent, 13.))
                        .child(tr("widget.board")),
                )
            })
            .when(manual, |d| {
                d.child(
                    self.button(Cmd::Fen, tr("fen.open"), cx)
                        .w(px(48.))
                        .child(mono("FEN", 12.)),
                )
            })
            .when(!matches!(self.layout, Layout::Wide | Layout::Studio), |d| {
                d.child(space())
            })
            .child(self.tool(Cmd::Copy, COPY, tr("settings.copy_fen"), cx))
            .when(manual && self.layout != Layout::Wide, |d| {
                d.child(self.tool(Cmd::Flip, FLIP, tr("widget.flip"), cx))
            })
            .child(self.tool(Cmd::Pick, SCREEN, tr("capture.pick"), cx))
            .child(self.tool(Cmd::Train, ROBOT, tr("widget.train"), cx))
    }

    fn board_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.board_at(
            if self.layout == Layout::Trainer {
                TRAIN_EDGE
            } else {
                EDGE
            },
            window,
            cx,
        )
    }
    fn board_at(&mut self, frame: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let style = &self.prefs.board;
        let pad = style.padding as f32;
        let edge = frame - 2. * pad;
        let tile = edge / 8.;
        let flipped = self.view_flipped();
        let n = (f32::from(px(edge)) * window.scale_factor()).round() as u32;
        let device = window.scale_factor();
        let step = |i: usize| gpui::px((n as f32 * i as f32 / 8.).round() / device);
        let mut state = board::Board::new(
            &self.game,
            self.selected,
            &self.analysis.best,
            t,
            flipped,
            n,
        );
        if self.selected.is_none() {
            for line in &self.analysis.lines {
                if (2..=3).contains(&line.number) {
                    state.arrows[line.number as usize - 1] =
                        line.moves.first().and_then(|m| board::arrow(m));
                }
            }
        }
        if self.academy.mode == academy::Mode::Editor {
            state.pieces = self.academy.tools.pieces();
            state.check = None;
            state.last = None;
        } else if self.academy.playing()
            && self.selected.is_none()
            && let Some((from, to)) = self.academy.play.hint()
        {
            state.coach_hint(from, to);
        }
        state.style = style.clone();
        if !self.prefs.appearance.animations {
            state.style.animation_ms = 0;
        }
        let art = cx.global::<art::Art>();
        if let Some(set) =
            pieces::Set::builtin(&style.pieces).or_else(|| art.sets.get(&style.pieces).cloned())
        {
            state.set = set;
        }
        state.texture = art.texture.clone();
        state.marks = self.marks.clone();
        let picture = self.cache.image(state, window);
        let mut board = div()
            .relative()
            .size(px(edge))
            .child(img(picture).size_full());
        let outside = style.coordinates == "outside";
        let inside = style.coordinates == "inside";
        for cell in 0..64 {
            let i = board::index(cell, flipped);
            board = board.child(
                div()
                    .absolute()
                    .left(step(cell % 8))
                    .top(step(cell / 8))
                    .w(step(cell % 8 + 1) - step(cell % 8))
                    .h(step(cell / 8 + 1) - step(cell / 8))
                    .when(inside && (cell % 8 == 0 || cell >= 56), |b| {
                        let mut tag = String::new();
                        if cell % 8 == 0 {
                            tag.push(char::from(b'8' - (i / 8) as u8));
                        }
                        if cell >= 56 {
                            tag.push(char::from(b'a' + (i % 8) as u8));
                        }
                        b.child(
                            mono(tag, 9.)
                                .absolute()
                                .bottom(px(1.))
                                .left(px(2.))
                                .text_color(rgb(if (cell / 8 + cell % 8) % 2 == 0 {
                                    t.dark
                                } else {
                                    t.light
                                })),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            let color = if e.modifiers.shift {
                                0xf17668
                            } else if e.modifiers.control {
                                0x70baff
                            } else if e.modifiers.alt {
                                0xe8c252
                            } else {
                                0x47ac73
                            };
                            s.marking = Some((i, color));
                            cx.notify();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Right,
                        cx.listener(move |s, _, _, cx| {
                            if let Some((from, color)) = s.marking.take() {
                                let mark = board::Mark {
                                    from,
                                    to: i,
                                    color,
                                    square: s.prefs.board.annotation == "square",
                                };
                                if let Some(at) = s.marks.iter().position(|m| *m == mark) {
                                    s.marks.remove(at);
                                } else {
                                    if s.marks.len() >= 128 {
                                        s.marks.remove(0);
                                    }
                                    s.marks.push(mark);
                                }
                                cx.notify();
                            }
                        }),
                    )
                    .when(self.can_move(), |b| {
                        b.cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff15)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, _, w, cx| {
                                    s.press(i, cx);
                                    s.focus_promotion(w, cx);
                                    cx.notify();
                                }),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |s, _, w, cx| {
                                    s.release(i, cx);
                                    s.focus_promotion(w, cx);
                                    cx.notify();
                                }),
                            )
                    }),
            );
        }
        if self.academy.promotion.is_some() {
            board = board.child(self.promotion_choices(edge, cx));
        }
        if self.covered {
            board = board.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(edge))
                    .h(px(edge * 0.52))
                    .bg(rgb(t.panel)),
            );
        }
        let mut ranks = col().w(px(15.)).items_center();
        let mut files = row(22.).pl(px(15.));
        ranks = ranks.pt(px(pad));
        files = files.pl(px(15. + pad));
        for n in 0..if outside { 8u8 } else { 0 } {
            let rank = if flipped { n + 1 } else { 8 - n };
            let file = if flipped { b'h' - n } else { b'a' + n };
            ranks = ranks.child(row(tile).child(mono(rank.to_string(), 10.5)));
            files = files.child(
                row(22.)
                    .w(px(tile))
                    .justify_center()
                    .child(mono((file as char).to_string(), 10.5)),
            );
        }
        col()
            .h(px(frame + 22.))
            .flex_shrink_0()
            .text_color(rgb(t.subtle))
            .child(
                row(frame).child(ranks.h_full()).child(
                    div()
                        .size(px(frame))
                        .p(px(pad))
                        .child(crate::developer::outline(board, cx)),
                ),
            )
            .child(files)
    }

    fn turn_name(&self) -> &'static str {
        if self.game.white_turn() {
            tr("game.white_turn")
        } else {
            tr("game.black_turn")
        }
    }
    fn turn(&self) -> Div {
        let t = self.theme;
        row(18.)
            .gap(px(7.))
            .when(self.layout == Layout::Wide, |d| {
                d.gap(px(3.)).text_size(theme::font(0, 12.).1.min(px(12.)))
            })
            .text_color(rgb(t.subtle))
            .child(
                div()
                    .size(px(9.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(t.subtle))
                    .bg(rgb(if self.game.white_turn() {
                        0xf4f3ed
                    } else {
                        0x131519
                    })),
            )
            .child(self.turn_name())
            .when(self.tentative, |d| {
                d.child(label("?").text_color(rgb(t.warning)))
            })
            .when(self.game.is_check(), |d| {
                d.child(label(tr("game.check")).text_color(rgb(t.warning)))
            })
    }

    fn move_text(&self, wide: bool) -> Div {
        let t = self.theme;
        let uci = &self.analysis.best;
        if let Some(result) = self.game.outcome() {
            let result = outcome(&result);
            return div()
                .max_w(px(if wide { 151. } else { 314. }))
                .text_size(px(if wide {
                    12.
                } else if result.chars().count() > 25 {
                    15.
                } else {
                    18.
                }))
                .line_height(px(if wide { 16. } else { 17. }))
                .child(result.to_owned());
        }
        if self.benchmarking {
            return label(power::msg("benchmark")).text_color(rgb(t.subtle));
        }
        if self.paused {
            return label(tr("settings.paused")).text_color(rgb(t.subtle));
        }
        if self.analysis.error.is_some() {
            return label(tr("engine.error")).text_color(rgb(t.warning));
        }
        if board::arrow(uci).is_none() {
            return label(tr("engine.thinking"))
                .text_size(px(17.))
                .text_color(rgb(t.subtle));
        }
        let n = if wide { 24. } else { 28. };
        let suffix = if uci.len() == 5 {
            format!("={}", uci[4..].to_uppercase())
        } else {
            String::new()
        };
        let lines = self
            .analysis
            .lines
            .iter()
            .map(|line| {
                format!(
                    "{}. {}  ·  {}",
                    line.number,
                    line.score,
                    line.moves
                        .iter()
                        .take(7)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        row(34.).child(
            row(34.)
                .gap(px(9.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(mono(uci[..2].to_owned(), n))
                .child(icon("M1 8H15M9 2L15 8L9 14", t.arrow, 19.))
                .child(mono(format!("{}{suffix}", &uci[2..4]), n))
                .id("engine-lines")
                .tooltip(move |_, cx| cx.new(|_| Hint(lines.clone().into())).into()),
        )
    }

    fn summary(&self, compact: bool) -> Div {
        let h = if compact { 84. } else { 78. };
        let t = self.theme;
        col()
            .h(px(h))
            .flex_shrink_0()
            .px(px(14.))
            .justify_center()
            .child(
                row(24.)
                    .justify_between()
                    .child(self.turn())
                    .child(mono(self.analysis.score.clone(), 18.)),
            )
            .child(
                row(34.)
                    .justify_between()
                    .child(self.move_text(false))
                    .when(self.analysis.depth > 0, |d| {
                        d.child(
                            mono(
                                tr_format(
                                    "engine.depth",
                                    &[("depth", &self.analysis.depth.to_string())],
                                ),
                                11.5,
                            )
                            .text_color(rgb(t.subtle)),
                        )
                    }),
            )
    }

    fn forecast(&self, wide: bool) -> Div {
        let t = self.theme;
        let ready = self.analysis.has_wdl && self.analysis.wdl.iter().sum::<u16>() == 1000;
        let p = percentages(self.analysis.wdl);
        let width = if wide { 151. } else { 314. };
        let mut bar = row(5.).bg(rgb(t.rule)).w(px(width));
        let mut labels = div()
            .flex()
            .justify_between()
            .when(wide, |d| d.flex_col().gap(px(1.)));
        for (i, (name, color)) in [
            (tr("game.white"), t.color(Role::White)),
            (tr("game.draw"), t.color(Role::Draw)),
            (tr("game.black"), t.color(Role::Black)),
        ]
        .into_iter()
        .enumerate()
        {
            if ready {
                bar = bar.child(
                    div()
                        .h_full()
                        .w(px(width * self.analysis.wdl[i] as f32 / 1000.))
                        .bg(rgb(color)),
                );
            }
            labels = labels.child(
                row(19.)
                    .gap(px(8.))
                    .justify_between()
                    .child(label(name).text_color(rgb(t.subtle)))
                    .child(mono(
                        if ready {
                            format!("{}%", p[i])
                        } else {
                            "—".to_owned()
                        },
                        12.,
                    )),
            );
        }
        col()
            .h(px(if wide { 116. } else { 52. }))
            .flex_shrink_0()
            .justify_center()
            .gap(px(6.))
            .px(px(if wide { 12. } else { 14. }))
            .when(wide, |d| d.child(tr("engine.forecast")))
            .child(bar)
            .child(labels)
    }

    fn settings(&self, wide: bool, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let live = self.phase == Phase::Live;
        // Studio can have only 279 px inside its side panel. Reserve the
        // retry button first, then share the rest between the two selectors.
        let narrow = !wide && self.layout == Layout::Studio;
        let spacing = self.prefs.appearance.spacing;
        let mut body = div()
            .flex()
            .items_center()
            .border_t_1()
            .border_color(rgb(t.rule))
            .bg(theme::chrome(&self.prefs.appearance, t.panel, true))
            .h(px(if wide { 114. } else { 56. }))
            .px(px(if narrow { 6. } else { 12. }))
            .gap(px(if narrow { spacing.min(5) } else { spacing } as f32))
            .when(narrow, |d| d.text_size(theme::font(0, 12.).1.min(px(12.))))
            .justify_between()
            .when(wide, |d| {
                d.flex_col().items_start().justify_center().child(if live {
                    tr("game.position")
                } else {
                    tr("engine.time")
                })
            });
        if live {
            for (cmd, title, tip) in [
                (Cmd::Turn, self.turn_name(), tr("game.turn")),
                (
                    Cmd::Flip,
                    if self.view_flipped() {
                        tr("game.black_bottom")
                    } else {
                        tr("game.white_bottom")
                    },
                    tr("capture.orientation"),
                ),
            ] {
                body = body.child(
                    self.button(cmd, tip, cx)
                        .justify_between()
                        .px(px(if narrow { 4. } else { 6. }))
                        .bg(rgb(t.editor))
                        .border_1()
                        .border_color(rgb(t.rule))
                        .when(wide, |d| d.w(px(151.)))
                        .when(!wide, |d| d.flex_1().min_w_0().max_w(px(151.)))
                        .child(div().min_w_0().truncate().child(title))
                        .child(icon("M4 6L8 10L12 6", t.subtle, 12.)),
                );
            }
        } else if let Some(p) = &self.selected_plan
            && matches!(
                self.prefs.engines.choice(self.purpose()).profile.as_str(),
                "eco" | "custom" | "deep"
            )
        {
            let name = power::msg(&self.prefs.engines.choice(self.purpose()).profile);
            let budget = if let Some(d) = p.depth {
                format!("{} {d}", power::msg("depth"))
            } else {
                format!("{} {}", p.ms, power::msg("ms"))
            };
            body = body.child(
                row(28.)
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .justify_center()
                    .text_color(rgb(t.accent))
                    .bg(rgb(t.selected))
                    .child(div().min_w_0().truncate().child(name))
                    .child(mono(budget, 11.5).flex_shrink_0())
                    .id("budget")
                    .cursor_pointer()
                    .on_click(cx.listener(|s, _, w, cx| {
                        settings::open_at(w, cx, "engine", s.purpose(), false)
                    })),
            );
        } else {
            let mut segment = row(28.).bg(rgb(t.editor)).rounded(px(3.));
            for ms in [300, 900, 2500] {
                segment = segment.child(
                    self.button(Cmd::Time(ms), tr("engine.time"), cx)
                        .w(px(50.))
                        .when(ms == self.ms, |d| {
                            d.bg(rgb(t.selected))
                                .border_1()
                                .border_color(rgb(t.accent))
                                .text_color(rgb(t.accent))
                        })
                        .child(mono(analysis_time(ms), 11.5)),
                );
            }
            body = body
                .when(!wide, |d| d.child(div().min_w_0().child(tr("engine.time"))))
                .child(segment);
        }
        if wide && !live {
            body = body.child(
                self.button(Cmd::Flip, tr("widget.flip"), cx)
                    .gap(px(8.))
                    .child(icon(FLIP, t.subtle, 14.))
                    .child(if self.view_flipped() {
                        tr("game.black_bottom")
                    } else {
                        tr("game.white_bottom")
                    }),
            );
        } else if !wide {
            body = body.child(self.analyze_tool(
                AnalyzePlacement::Time,
                if self.paused {
                    tr("settings.resume")
                } else if self.phase == Phase::Live {
                    tr("capture.retry")
                } else {
                    tr("engine.retry")
                },
                cx,
            ));
        }
        body
    }

    fn side_panel(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        col()
            .bg(rgb(t.panel))
            .w(px(176.))
            .border_l_1()
            .border_color(rgb(t.rule))
            .child(
                row(30.)
                    .px(px(12.))
                    .border_b_1()
                    .border_color(rgb(t.rule))
                    .justify_between()
                    .child(tr("engine.analysis"))
                    .child(self.analyze_tool(
                        AnalyzePlacement::Wide,
                        if self.paused {
                            tr("settings.resume")
                        } else if self.phase == Phase::Live {
                            tr("capture.retry")
                        } else {
                            tr("engine.retry")
                        },
                        cx,
                    )),
            )
            .child(
                col()
                    .h(px(120.))
                    .justify_center()
                    .gap(px(3.))
                    .px(px(12.))
                    .border_b_1()
                    .border_color(rgb(t.rule))
                    .child(self.turn())
                    .child(self.move_text(true))
                    .child(
                        row(19.).justify_between().child(tr("engine.score")).child(
                            mono(self.analysis.score.clone(), 12.).text_color(rgb(t.accent)),
                        ),
                    )
                    .child(
                        row(19.)
                            .justify_between()
                            .child(tr("engine.depth_label"))
                            .child(mono(self.analysis.depth.to_string(), 12.)),
                    ),
            )
            .child(self.forecast(true))
            .child(self.settings(true, cx))
    }
    fn primary(
        &self,
        cmd: Cmd,
        title: &'static str,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let stop = cmd == Cmd::Stop;
        let key = self.command_hint(cmd);
        let stacked = key.chars().count() > 2;
        let (bg, line, fg, keybg, keyline, hover, press) = if stop {
            (
                0x312324, 0x5a3d3a, 0xf0d3cd, 0x442b2a, 0x70473e, 0x402c2c, 0x291d1f,
            )
        } else {
            (
                0x1e2838, 0x344761, 0xc7d5e9, 0x23344d, 0x3d567a, 0x26354b, 0x192231,
            )
        };
        self.styled_button(
            cmd,
            format!("{cmd:?}").into(),
            if stop {
                tr("capture.stop_tip")
            } else {
                tr("capture.start_tip")
            },
            Some((hover, press)),
            cx,
        )
        .h(px(32.))
        .w(px(width))
        .px(px(9.))
        .justify_between()
        .when(stacked, |d| d.flex_col().justify_center())
        .when(key.is_empty(), |d| d.justify_center())
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(line))
        .text_color(rgb(fg))
        .child(
            label(title)
                .text_size(px(if stacked { 12. } else { 14. }))
                .line_height(px(if stacked { 15. } else { 18. }))
                .font_weight(FontWeight::MEDIUM),
        )
        .when(!key.is_empty(), |d| {
            if stacked {
                d.child(
                    mono(key, 10.5)
                        .max_w(px(width - 20.))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis(),
                )
            } else {
                d.child(
                    row(19.)
                        .w(px(19.))
                        .justify_center()
                        .rounded(px(2.))
                        .bg(rgb(keybg))
                        .border_1()
                        .border_color(rgb(keyline))
                        .child(mono(key, 11.5)),
                )
            }
        })
    }

    fn screen_number(&self) -> String {
        self.capture
            .as_ref()
            .map(|c| {
                if c.monitor.is_window() {
                    "▣".into()
                } else {
                    c.monitor.number.to_string()
                }
            })
            .unwrap_or_default()
    }

    fn actions(&self, scale: f32, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let wide = self.layout == Layout::Wide;
        let mut d = row(if wide { 74. } else { 66. })
            .px(px(14.))
            .gap(px(6.))
            .justify_between()
            .border_t_1()
            .border_color(rgb(t.rule));
        if self.phase == Phase::Lost {
            return d
                .child(self.primary(Cmd::Start, tr("capture.retry"), 172., cx))
                .child(
                    self.tool(Cmd::Pick, SCREEN, tr("capture.pick"), cx)
                        .w(px(32.))
                        .h(px(32.))
                        .bg(rgb(t.panel)),
                )
                .child(self.primary(Cmd::Stop, tr("capture.stop_short"), 96., cx));
        }
        if self.phase == Phase::Manual {
            if wide {
                let brand: SharedString = tr_format(
                    "widget.brand",
                    &[("theme", &preferences::theme_name(&self.prefs.theme, cx))],
                )
                .into();
                d = d.child(
                    row(48.)
                        .min_w_0()
                        .flex_1()
                        .gap(px(10.))
                        .child(
                            row(42.)
                                .w(px(42.))
                                .justify_center()
                                .border_1()
                                .border_color(rgb(t.rule))
                                .rounded(px(6.))
                                .bg(rgb(t.panel))
                                .child(crown(29., scale)),
                        )
                        .child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .gap(px(4.))
                                .child(
                                    mono(brand.clone(), 14.)
                                        .truncate()
                                        .id("theme-brand")
                                        .tooltip(move |_, cx| {
                                            cx.new(|_| Hint(brand.clone())).into()
                                        }),
                                )
                                .child(label(tr("widget.review")).text_color(rgb(t.subtle))),
                        ),
                );
            } else if self.layout != Layout::Compact {
                d = d.child(
                    row(32.)
                        .min_w_0()
                        .flex_1()
                        .gap(px(8.))
                        .child(icon(BOARD, t.subtle, 15.))
                        .child(
                            div()
                                .min_w_0()
                                .line_height(px(16.))
                                .child(tr("widget.review"))
                                .text_color(rgb(t.subtle)),
                        ),
                );
            } else {
                d = d
                    .child(self.tool(Cmd::Pick, SCREEN, tr("capture.pick"), cx))
                    .child(self.tool(Cmd::Train, ROBOT, tr("widget.train"), cx))
                    .child(div().w(px(1.)).h(px(22.)).bg(rgb(t.rule)))
                    .child(
                        self.button(Cmd::Fen, tr("fen.open"), cx)
                            .w(px(38.))
                            .child(mono("FEN", 12.)),
                    )
                    .child(space());
            }
            d.child(self.primary(Cmd::Start, tr("capture.start"), 176., cx))
        } else {
            let info = if let Some(a) = self.area {
                tr_format("capture.size", &[("side", &a.side.to_string())])
            } else {
                tr("capture.searching").into()
            };
            d.child(
                row(40.)
                    .gap(px(9.))
                    .child(icon(MONITOR, t.subtle, 16.))
                    .child(
                        col()
                            .gap(px(2.))
                            .child(
                                if self.capture.as_ref().is_some_and(|c| c.monitor.is_window()) {
                                    tr("vision.window").to_string()
                                } else {
                                    tr_format(
                                        "capture.screen",
                                        &[("number", &self.screen_number())],
                                    )
                                },
                            )
                            .child(mono(info, 11.5).text_color(rgb(t.subtle))),
                    ),
            )
            .child(self.primary(Cmd::Stop, tr("capture.stop"), 153., cx))
        }
    }

    fn status(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let active = self.capture.is_some();
        let mut status = Notice::plain(if active {
            tr("capture.enabled")
        } else {
            tr("capture.disabled")
        });
        let mut color = if active {
            t.color(Role::Capture)
        } else {
            t.color(Role::Idle)
        };
        if self.benchmarking {
            status = Notice::plain(power::msg("benchmark"));
        } else if self.phase == Phase::Lost {
            color = t.warning;
        } else if let Some(error) = self.analysis.error.as_deref() {
            status = notice(error, false);
            color = t.warning;
        } else if !self.message.is_empty() {
            status = notice(&self.message, false);
        } else if self.tentative {
            status = Notice::plain(tr("capture.check_turn"));
            color = t.warning;
        }
        let hint = SharedString::from(status.hint);
        row(24.)
            .bg(rgb(t.chrome))
            .border_t_1()
            .border_color(rgb(t.rule))
            .px(px(10.))
            .gap(px(7.))
            .text_size(px(11.5))
            .child(
                div()
                    .size(px(7.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(color))
                    .when(active || color == t.warning, |d| d.bg(rgb(color))),
            )
            .child(
                label(status.text)
                    .flex_1()
                    .overflow_hidden()
                    .text_ellipsis()
                    .id("status")
                    .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone())).into()),
            )
            .child(self.status_engine(cx))
    }

    fn waiting(&self, height: f32, cx: &Context<Self>) -> Div {
        let review = self.phase == Phase::Lost && self.message == "vision.review";
        let lost = self.phase == Phase::Lost;
        let t = self.theme;
        let message = if lost {
            notice(&self.message, true)
        } else {
            Notice::plain(tr("capture.waiting"))
        };
        let hint = SharedString::from(message.hint);
        col()
            .h(px(height))
            .px(px(14.))
            .justify_center()
            .gap(px(9.))
            .child(
                row(18.)
                    .gap(px(9.))
                    .text_color(rgb(if lost { t.warning } else { t.accent }))
                    .child(icon(
                        if lost {
                            "M8 1.5L15 14H1ZM8 6V9M8 11V11.5"
                        } else {
                            SCREEN
                        },
                        if lost { t.warning } else { t.accent },
                        15.,
                    ))
                    .child(if lost {
                        tr("capture.lost")
                    } else {
                        tr("capture.title")
                    }),
            )
            .child(
                label(if review {
                    tr("vision.review")
                } else if lost {
                    tr("capture.missing")
                } else {
                    tr("capture.searching")
                })
                .text_size(px(18.))
                .line_height(px(23.))
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(rgb(t.subtle))
                    .max_h(px(57.))
                    .overflow_hidden()
                    .child(if review {
                        tr("vision.check").to_string()
                    } else {
                        message.text.to_string()
                    })
                    .id("capture-message")
                    .when(review, |d| {
                        d.cursor_pointer()
                            .text_color(rgb(t.accent))
                            .underline()
                            .on_click(cx.listener(|s, _, w, cx| {
                                if s.phase == Phase::Lost && s.message == "vision.review" {
                                    settings::open_at(w, cx, "capture", s.purpose(), false)
                                }
                            }))
                    })
                    .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone())).into()),
            )
    }

    fn training(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        if self.academy.expanded() {
            return self.academy_view(w, cx);
        }
        let mut controls = row(42.).px(px(10.)).gap(px(6.));
        for (side, title) in [
            (Some(true), tr("trainer.white")),
            (Some(false), tr("trainer.black")),
            (None, tr("trainer.both")),
        ] {
            controls = controls.child(
                self.button(Cmd::PlayAs(side), tr("trainer.new"), cx)
                    .px(px(12.))
                    .when(side == self.side, |d| {
                        d.bg(rgb(t.selected)).text_color(rgb(t.accent))
                    })
                    .child(title),
            );
        }
        let status = self
            .game
            .outcome()
            .map(|message| outcome(&message).to_owned())
            .unwrap_or_else(|| {
                if self.waiting_for_start {
                    tr("trainer.ready").into()
                } else if self.bot_turn() {
                    tr("trainer.thinking").into()
                } else {
                    self.turn_name().into()
                }
            });
        col()
            .child(
                controls
                    .child(space())
                    .child(self.academy_button(cx))
                    .when(self.waiting_for_start, |d| {
                        d.child(
                            self.button(Cmd::StartBot, tr("trainer.first"), cx)
                                .px(px(15.))
                                .bg(rgb(t.selected))
                                .text_color(rgb(t.accent))
                                .child(tr("trainer.start")),
                        )
                    })
                    .child(self.tool(Cmd::Flip, FLIP, tr("widget.flip"), cx))
                    .child(self.tool(Cmd::Undo, UNDO, tr("widget.undo"), cx))
                    .child(self.tool(Cmd::Reset, RESET, tr("trainer.restart"), cx)),
            )
            .child(self.board_view(w, cx).ml(px(3.)))
            .child(
                row(24.)
                    .px(px(12.))
                    .bg(rgb(t.chrome))
                    .justify_between()
                    .child(status)
                    .child(if self.side.is_some() {
                        tr("trainer.bot")
                    } else {
                        tr("trainer.both")
                    }),
            )
    }
}

impl Render for Workbench {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.academy.promotion.is_none() {
            if let Some(cycle) = self.promotion_focus.take() {
                cycle.restore(&self.focus, w, cx);
            }
        } else {
            self.focus_promotion(w, cx);
        }
        if self.academy.mode == academy::Mode::Free {
            self.branch_notation.update(&self.academy.lines);
        }
        if self.layout != Layout::Trainer {
            crate::developer::frame(w, cx);
            crate::measure::widget(self.theme.carbon, w, cx);
        }
        let t = self.theme;
        let a = &self.prefs.appearance;
        let (font, size, weight) = theme::font(0, 12.);
        let mut d = col()
            .size_full()
            .relative()
            .overflow_hidden()
            .rounded(px(a.radius as f32))
            .opacity(a.opacity as f32 / 100.)
            .when(a.shadows, |d| d.shadow_lg())
            .bg(theme::surface(a, t.editor))
            .font_family(font)
            .font_weight(weight)
            .text_size(size.min(px(15.)))
            .line_height(size.clamp(px(17.), px(19.)))
            .text_color(rgb(t.text))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.dragging = None),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|s, _, _, _| s.marking = None),
            );
        if let Some(bg) = cx.global::<art::Art>().background.clone() {
            d = d.child(
                img(bg)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .opacity(a.image_opacity as f32 / 100.),
            );
        }
        if self.guard.is_some() {
            let mut panel = col().gap(px(7.)).w(px(250.)).child(tr("library.dirty"));
            if self.guard == Some(Cmd::Close) {
                let dirty = (0..self.tab_count())
                    .filter(|&i| self.tab_dirty(i))
                    .map(|i| (i + 1).to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                panel =
                    panel.child(mono(format!("{} · {dirty}", tr("workbench.tab")), 12.).truncate());
            }
            for (cmd, key) in [
                (Cmd::SaveGame, "library.save"),
                (Cmd::Cancel, "fen.cancel"),
                (Cmd::Discard, "library.discard"),
            ] {
                panel = panel.child(
                    self.button(cmd, tr(key), cx)
                        .w_full()
                        .h(px(30.))
                        .bg(rgb(if cmd == Cmd::SaveGame {
                            t.selected
                        } else {
                            t.panel
                        }))
                        .child(tr(key)),
                );
            }
            return d.items_center().justify_center().child(panel);
        }
        if let Some(editor) = &self.editor {
            let stops = self.fen_focus.as_ref().map(|cycle| &cycle.stops);
            return d
                .justify_center()
                .items_center()
                .gap(px(6.))
                .child(editor.view(t, stops.map(|stops| stops[0].clone())))
                .child(
                    row(28.)
                        .w(px(314.))
                        .text_size(size.min(px(12.)))
                        .justify_between()
                        .child(
                            self.button(Cmd::Cancel, tr("fen.cancel"), cx)
                                .when_some(stops, |b, stops| b.track_focus(&stops[1]))
                                .w(px(92.))
                                .bg(rgb(t.panel))
                                .child(tr("fen.cancel")),
                        )
                        .child(
                            self.button(Cmd::Copy, tr("fen.copy_current"), cx)
                                .when_some(stops, |b, stops| b.track_focus(&stops[2]))
                                .w(px(100.))
                                .child(tr("fen.copy")),
                        )
                        .child(
                            self.button(Cmd::Apply, tr("fen.apply"), cx)
                                .when_some(stops, |b, stops| b.track_focus(&stops[3]))
                                .w(px(104.))
                                .bg(rgb(t.selected))
                                .text_color(rgb(t.accent))
                                .child(tr("fen.apply")),
                        ),
                );
        }
        d = d.child(crate::developer::outline(self.titlebar(w, cx), cx));
        if self.layout == Layout::Trainer {
            return d
                .child(self.training(w, cx))
                .when(self.theme_menu.is_some(), |d| {
                    d.child(self.theme_overlay(cx))
                });
        }
        d.child(self.work_area(w, cx))
            .when(self.engine_menu.is_some(), |d| {
                d.child(self.menu_overlay(w, cx))
            })
            .when(self.layout_menu, |d| d.child(self.layout_overlay(cx)))
            .when(self.palette_open(), |d| d.child(self.palette_view(w, cx)))
            .when(self.theme_menu.is_some(), |d| {
                d.child(self.theme_overlay(cx))
            })
            .children(crate::alerts::overlay(cx))
            .child(sizing::edges(self.layout, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::AnalyzePlacement;

    #[test]
    fn analyze_buttons_have_distinct_ids_in_combined_layouts() {
        let ids = [
            AnalyzePlacement::Time,
            AnalyzePlacement::Details,
            AnalyzePlacement::Wide,
        ]
        .map(AnalyzePlacement::id);
        assert_ne!(ids[0], ids[1]);
        assert_ne!(ids[0], ids[2]);
        assert_ne!(ids[1], ids[2]);
    }

    #[test]
    fn crown_uses_original_png_at_each_scale() {
        for size in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
            let frame = super::crown_png(size as f32);
            assert_eq!(image::guess_format(frame).unwrap(), image::ImageFormat::Png);
            let image = image::load_from_memory(frame).unwrap();
            assert_eq!((image.width(), image.height()), (size, size));
        }
        assert_eq!(super::crown_png(19. * 1.25), super::crown_png(24.));
        assert_eq!(super::crown_png(19. * 2.), super::crown_png(40.));
    }

    #[test]
    fn wdl_sums_to_100() {
        for values in [[0, 1000, 0], [105, 350, 545], [333, 333, 334], [6, 988, 6]] {
            assert_eq!(super::percentages(values).iter().sum::<u16>(), 100);
        }
    }
}
