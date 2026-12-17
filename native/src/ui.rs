use super::*;
use Command as Cmd;
use std::sync::Arc;
use theme::{EDGE, MONO, TEXT, TRAIN_EDGE, UI, WARN};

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
    div()
        .font_family(MONO)
        .text_size(px(n))
        .line_height(px(n + 4.))
        .child(text.into())
}
fn label(text: impl Into<SharedString>) -> Div {
    div().whitespace_nowrap().child(text.into())
}
fn space() -> Div {
    div().flex_1()
}
fn knight(n: f32) -> impl IntoElement {
    img(Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        include_bytes!("../assets/pieces/wn.svg").to_vec(),
    )))
    .size(px(n))
}

struct Hint(&'static str);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .bg(rgb(0x16191e))
            .font_family(UI)
            .text_size(px(12.))
            .border_1()
            .border_color(rgb(0x414854))
            .rounded(px(3.))
            .text_color(rgb(TEXT))
            .child(self.0)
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
        let t = self.theme;
        row(28.)
            .justify_center()
            .text_color(rgb(t.subtle))
            .rounded(px(3.))
            .id(SharedString::from(format!("{cmd:?}")))
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(move |s| s.bg(rgb(t.selected)).text_color(rgb(TEXT)))
            .active(move |s| s.bg(rgb(t.editor)))
            .focus_visible(|s| s.border_2().border_color(rgb(0x96c1fa)))
            .tooltip(move |_, cx| cx.new(|_| Hint(tip)).into())
            .on_click(cx.listener(move |s, _, w, cx| s.command(cmd, w, cx)))
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                if !e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") {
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

    fn titlebar(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mode = if self.layout == Layout::Trainer {
            "training"
        } else if self.phase == Phase::Manual {
            "manual"
        } else {
            "session"
        };
        row(28.)
            .bg(rgb(t.chrome))
            .border_b_1()
            .border_color(rgb(t.rule))
            .child(
                row(27.)
                    .flex_1()
                    .pl(px(8.))
                    .gap(px(7.))
                    .window_control_area(WindowControlArea::Drag)
                    .when(cfg!(target_os = "linux"), |d| {
                        d.on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
                    })
                    .child(knight(19.))
                    .child(mono("gazchess", 12.))
                    .child(mono(format!(" /  {mode}"), 11.5).text_color(rgb(t.subtle))),
            )
            .child(self.tool(
                Cmd::Theme,
                THEME,
                if t.carbon {
                    "Тема · Графит"
                } else {
                    "Тема · Уголь"
                },
                cx,
            ))
            .when(self.layout != Layout::Trainer, |d| {
                d.child(self.tool(Cmd::Wide, WIDE, "Широкое окно или виджет", cx))
                    .child(self.tool(
                        Cmd::Compact,
                        if self.layout == Layout::Compact {
                            EXPAND
                        } else {
                            COMPACT
                        },
                        "Свернуть или вернуть доску",
                        cx,
                    ))
            })
            .child(self.tool(Cmd::Minimize, "M3 8H13", "Свернуть окно", cx))
            .child(
                self.tool(Cmd::Close, "M3 3L13 13M13 3L3 13", "Закрыть", cx)
                    .hover(|s| s.bg(rgb(0x813437))),
            )
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let manual = self.phase == Phase::Manual;
        row(30.)
            .bg(rgb(t.panel))
            .px(px(4.))
            .border_b_1()
            .border_color(rgb(t.rule))
            .when(manual, |d| {
                d.child(self.tool(Cmd::Undo, UNDO, "Отменить ход · Ctrl+Z", cx))
                    .child(self.tool(Cmd::Reset, RESET, "Начальная позиция", cx))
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
            .child(
                row(30.)
                    .w(px(94.))
                    .justify_center()
                    .gap(px(8.))
                    .bg(rgb(t.editor))
                    .border_t_1()
                    .border_color(rgb(t.accent))
                    .child(icon(BOARD, t.accent, 13.))
                    .child("Доска"),
            )
            .when(manual, |d| {
                d.child(
                    self.button(Cmd::Fen, "Ввести позицию · Ctrl+V", cx)
                        .w(px(48.))
                        .child(mono("FEN", 12.)),
                )
            })
            .child(space())
            .child(self.tool(Cmd::Copy, COPY, "Скопировать FEN · Ctrl+C", cx))
            .when(manual && self.layout != Layout::Wide, |d| {
                d.child(self.tool(Cmd::Flip, FLIP, "Развернуть доску", cx))
            })
            .child(self.tool(Cmd::Pick, SCREEN, "Выделить доску рамкой", cx))
            .child(self.tool(Cmd::Train, ROBOT, "Открыть тренировку", cx))
    }

    fn board_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let training = self.layout == Layout::Trainer;
        let edge = if training { TRAIN_EDGE } else { EDGE };
        let tile = edge / 8.;
        let flipped = self.flipped;
        let n = (edge * window.scale_factor()).round() as u32;
        let state = board::Board::new(
            &self.game,
            self.selected,
            &self.analysis.best,
            t,
            flipped,
            n,
        );
        let picture = self.cache.image(state, window);
        let mut board = div()
            .relative()
            .size(px(edge))
            .child(img(picture).size_full());
        if self.can_move() {
            for cell in 0..64 {
                let i = board::index(cell, flipped);
                board = board.child(
                    div()
                        .absolute()
                        .left(px((cell % 8) as f32 * tile))
                        .top(px((cell / 8) as f32 * tile))
                        .size(px(tile))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(0xffffff15)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, _, cx| {
                                s.press(i);
                                cx.notify();
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |s, _, _, cx| {
                                s.release(i);
                                cx.notify();
                            }),
                        ),
                );
            }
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
        for n in 0..8u8 {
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
            .h(px(edge + 22.))
            .flex_shrink_0()
            .text_color(rgb(t.subtle))
            .child(row(edge).child(ranks).child(board))
            .child(files)
    }

    fn turn_name(&self) -> &'static str {
        if self.game.white_turn() {
            "Ход белых"
        } else {
            "Ход чёрных"
        }
    }
    fn turn(&self) -> Div {
        let t = self.theme;
        row(18.)
            .gap(px(7.))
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
                d.child(label("?").text_color(rgb(WARN)))
            })
            .when(self.game.is_check(), |d| {
                d.child(label("Шах").text_color(rgb(WARN)))
            })
    }

    fn move_text(&self, wide: bool) -> Div {
        let t = self.theme;
        let uci = &self.analysis.best;
        if let Some(result) = self.game.outcome() {
            return label(result).text_size(px(if wide { 13. } else { 18. }));
        }
        if self.analysis.error.is_some() {
            return label("Ошибка движка").text_color(rgb(WARN));
        }
        if board::arrow(uci).is_none() {
            return label("Анализ…")
                .text_size(px(17.))
                .text_color(rgb(t.subtle));
        }
        let n = if wide { 24. } else { 28. };
        let suffix = if uci.len() == 5 {
            format!("={}", uci[4..].to_uppercase())
        } else {
            String::new()
        };
        row(34.)
            .gap(px(9.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(mono(uci[..2].to_owned(), n))
            .child(icon("M1 8H15M9 2L15 8L9 14", t.arrow, 19.))
            .child(mono(format!("{}{suffix}", &uci[2..4]), n))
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
                            mono(format!("Глубина {}", self.analysis.depth), 11.5)
                                .text_color(rgb(t.subtle)),
                        )
                    }),
            )
    }

    fn forecast(&self, wide: bool) -> Div {
        let t = self.theme;
        let ready = self.analysis.wdl.iter().sum::<u16>() == 1000;
        let p = percentages(self.analysis.wdl);
        let width = if wide { 151. } else { 314. };
        let mut bar = row(5.).bg(rgb(t.rule)).w(px(width));
        let mut labels = div()
            .flex()
            .justify_between()
            .when(wide, |d| d.flex_col().gap(px(1.)));
        for (i, (name, color)) in [
            ("Белые", 0xe6ebf0),
            ("Ничья", 0x63707e),
            ("Чёрные", 0x0e1014),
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
            .when(wide, |d| d.child("Прогноз"))
            .child(bar)
            .child(labels)
    }

    fn settings(&self, wide: bool, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let live = self.phase == Phase::Live;
        let mut body = div()
            .flex()
            .items_center()
            .border_t_1()
            .border_color(rgb(t.rule))
            .bg(rgb(t.panel))
            .h(px(if wide { 114. } else { 56. }))
            .px(px(12.))
            .gap(px(8.))
            .justify_between()
            .when(wide, |d| {
                d.flex_col().items_start().justify_center().child(if live {
                    "Позиция"
                } else {
                    "Время анализа"
                })
            });
        if live {
            for (cmd, title, tip) in [
                (Cmd::Turn, self.turn_name(), "Изменить очередь хода"),
                (
                    Cmd::Flip,
                    if self.flipped {
                        "Чёрные внизу"
                    } else {
                        "Белые внизу"
                    },
                    "Исправить ориентацию захвата",
                ),
            ] {
                body = body.child(
                    self.button(cmd, tip, cx)
                        .justify_between()
                        .px(px(8.))
                        .bg(rgb(t.editor))
                        .border_1()
                        .border_color(rgb(t.rule))
                        .w(px(if wide { 151. } else { 134. }))
                        .child(title)
                        .child(icon("M4 6L8 10L12 6", t.subtle, 12.)),
                );
            }
        } else {
            let mut segment = row(28.).bg(rgb(t.editor)).rounded(px(3.));
            for (ms, name) in [(300, "0,3 с"), (900, "0,9 с"), (2500, "2,5 с")] {
                segment = segment.child(
                    self.button(Cmd::Time(ms), "Время анализа Stockfish", cx)
                        .w(px(50.))
                        .when(ms == self.ms, |d| {
                            d.bg(rgb(t.selected))
                                .border_1()
                                .border_color(rgb(t.accent))
                                .text_color(rgb(t.accent))
                        })
                        .child(mono(name, 11.5)),
                );
            }
            body = body
                .when(!wide, |d| d.child("Время анализа"))
                .child(segment);
        }
        if wide && !live {
            body = body.child(
                self.button(Cmd::Flip, "Развернуть доску", cx)
                    .gap(px(8.))
                    .child(icon(FLIP, t.subtle, 14.))
                    .child(if self.flipped {
                        "Чёрные внизу"
                    } else {
                        "Белые внизу"
                    }),
            );
        } else if !wide {
            body = body.child(self.tool(
                Cmd::Analyze,
                RESET,
                if self.phase == Phase::Live {
                    "Повторить поиск · R"
                } else {
                    "Повторить анализ"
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
                    .child("Анализ")
                    .child(self.tool(
                        Cmd::Analyze,
                        RESET,
                        if self.phase == Phase::Live {
                            "Повторить поиск · R"
                        } else {
                            "Повторить анализ"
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
                        row(19.).justify_between().child("Оценка").child(
                            mono(self.analysis.score.clone(), 12.).text_color(rgb(t.accent)),
                        ),
                    )
                    .child(
                        row(19.)
                            .justify_between()
                            .child("Глубина")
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
        key: &'static str,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let stop = cmd == Cmd::Stop;
        let (bg, line, fg, keybg, keyline, hover, press) = if stop {
            (
                0x312324, 0x5a3d3a, 0xf0d3cd, 0x442b2a, 0x70473e, 0x402c2c, 0x291d1f,
            )
        } else {
            (
                0x1e2838, 0x344761, 0xc7d5e9, 0x23344d, 0x3d567a, 0x26354b, 0x192231,
            )
        };
        self.button(
            cmd,
            if stop {
                "Остановить захват"
            } else {
                "Найти доску на экране"
            },
            cx,
        )
        .h(px(32.))
        .w(px(width))
        .px(px(9.))
        .justify_between()
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(line))
        .text_color(rgb(fg))
        .hover(move |s| s.bg(rgb(hover)))
        .active(move |s| s.bg(rgb(press)))
        .child(
            label(title)
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM),
        )
        .child(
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

    fn screen_number(&self) -> String {
        self.capture
            .as_ref()
            .map(|c| c.monitor.number.to_string())
            .unwrap_or_default()
    }

    fn actions(&self, cx: &mut Context<Self>) -> Div {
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
                .child(self.primary(Cmd::Start, "Повторить поиск", "R", 172., cx))
                .child(
                    self.tool(Cmd::Pick, SCREEN, "Выделить доску рамкой", cx)
                        .w(px(32.))
                        .h(px(32.))
                        .bg(rgb(t.panel)),
                )
                .child(self.primary(Cmd::Stop, "Стоп", "G", 96., cx));
        }
        if self.phase == Phase::Manual {
            if wide {
                d = d.child(
                    row(48.)
                        .gap(px(10.))
                        .child(
                            row(42.)
                                .w(px(42.))
                                .justify_center()
                                .border_1()
                                .border_color(rgb(t.rule))
                                .rounded(px(6.))
                                .bg(rgb(t.panel))
                                .child(knight(29.)),
                        )
                        .child(
                            col()
                                .gap(px(4.))
                                .child(mono(
                                    if t.carbon {
                                        "GazChess    ─  Уголь"
                                    } else {
                                        "GazChess    ─  Графит"
                                    },
                                    14.,
                                ))
                                .child(label("Ручной разбор").text_color(rgb(t.subtle))),
                        ),
                );
            } else if self.layout == Layout::Widget {
                d = d.child(
                    row(32.)
                        .gap(px(8.))
                        .child(icon(BOARD, t.subtle, 15.))
                        .child(label("Ручной разбор").text_color(rgb(t.subtle))),
                );
            } else {
                d = d
                    .child(self.tool(Cmd::Pick, SCREEN, "Выделить доску рамкой", cx))
                    .child(self.tool(Cmd::Train, ROBOT, "Тренировка", cx))
                    .child(div().w(px(1.)).h(px(22.)).bg(rgb(t.rule)))
                    .child(
                        self.button(Cmd::Fen, "Ввести позицию · Ctrl+V", cx)
                            .w(px(38.))
                            .child(mono("FEN", 12.)),
                    )
                    .child(space());
            }
            d.child(self.primary(Cmd::Start, "Generate Session", "G", 176., cx))
        } else {
            let info = if let Some(a) = self.area {
                format!("{} × {} px", a.side, a.side)
            } else {
                "Поиск доски…".into()
            };
            d.child(
                row(40.)
                    .gap(px(9.))
                    .child(icon(MONITOR, t.subtle, 16.))
                    .child(
                        col()
                            .gap(px(2.))
                            .child(format!("Экран {}", self.screen_number()))
                            .child(mono(info, 11.5).text_color(rgb(t.subtle))),
                    ),
            )
            .child(self.primary(Cmd::Stop, "Остановить", "G", 153., cx))
        }
    }

    fn status(&self) -> Div {
        let t = self.theme;
        let active = self.capture.is_some();
        let mut text = if active {
            "Захват включён"
        } else {
            "Захват выключен"
        };
        let mut color = if active { 0x93c29e } else { 0xacb7c8 };
        if self.phase == Phase::Lost {
            color = WARN;
        } else if let Some(error) = self.analysis.error.as_deref() {
            text = error;
            color = WARN;
        } else if !self.message.is_empty() {
            text = &self.message;
        } else if self.tentative {
            text = "Проверь очередь хода";
            color = WARN;
        }
        let long = text.chars().count() > 32;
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
                    .when(active || color == WARN, |d| d.bg(rgb(color))),
            )
            .child(
                label(text.to_owned())
                    .flex_1()
                    .overflow_hidden()
                    .text_ellipsis(),
            )
            .when(!long, |d| {
                d.child(icon(SIGNAL, t.subtle, 13.))
                    .child(mono(" Stockfish 19", 11.5))
            })
    }

    fn waiting(&self, height: f32) -> Div {
        let lost = self.phase == Phase::Lost;
        let t = self.theme;
        let msg = if lost {
            self.message.clone()
        } else {
            "Оставь окно с доской открытым.".into()
        };
        col()
            .h(px(height))
            .px(px(14.))
            .justify_center()
            .gap(px(9.))
            .child(
                row(18.)
                    .gap(px(9.))
                    .text_color(rgb(if lost { WARN } else { t.accent }))
                    .child(icon(
                        if lost {
                            "M8 1.5L15 14H1ZM8 6V9M8 11V11.5"
                        } else {
                            SCREEN
                        },
                        if lost { WARN } else { t.accent },
                        15.,
                    ))
                    .child(if lost {
                        "Позиция не подтверждена"
                    } else {
                        "Захват экрана"
                    }),
            )
            .child(
                label(if lost {
                    "Не вижу доску"
                } else {
                    "Ищу доску…"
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
                    .child(msg),
            )
    }

    fn training(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut controls = row(42.).px(px(10.)).gap(px(6.));
        for (side, title) in [
            (Some(true), "За белых"),
            (Some(false), "За чёрных"),
            (None, "За двоих"),
        ] {
            controls = controls.child(
                self.button(Cmd::PlayAs(side), "Начать новую партию", cx)
                    .px(px(12.))
                    .when(side == self.side, |d| {
                        d.bg(rgb(t.selected)).text_color(rgb(t.accent))
                    })
                    .child(title),
            );
        }
        let status = self.game.outcome().unwrap_or_else(|| {
            if self.waiting_for_start {
                "Нажми «Старт», когда будешь готов".into()
            } else if self.bot_turn() {
                "Бот думает…".into()
            } else {
                self.turn_name().into()
            }
        });
        col()
            .child(
                controls
                    .child(space())
                    .when(self.waiting_for_start, |d| {
                        d.child(
                            self.button(Cmd::StartBot, "Первый ход компьютера", cx)
                                .px(px(15.))
                                .bg(rgb(t.selected))
                                .text_color(rgb(t.accent))
                                .child("Старт"),
                        )
                    })
                    .child(self.tool(Cmd::Flip, FLIP, "Развернуть доску", cx))
                    .child(self.tool(Cmd::Undo, UNDO, "Отменить ход", cx))
                    .child(self.tool(Cmd::Reset, RESET, "Начать заново", cx)),
            )
            .child(self.board_view(w, cx).ml(px(3.)))
            .child(
                row(24.)
                    .px(px(12.))
                    .bg(rgb(t.chrome))
                    .justify_between()
                    .child(status)
                    .child(if self.side.is_some() {
                        "Тренировка с ботом"
                    } else {
                        "За двоих"
                    }),
            )
    }
}

impl Render for Workbench {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let mut d = col()
            .size_full()
            .relative()
            .bg(rgb(t.editor))
            .font_family(UI)
            .text_size(px(12.))
            .line_height(px(17.))
            .text_color(rgb(TEXT))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.dragging = None),
            );
        if let Some(editor) = &self.editor {
            return d
                .justify_center()
                .items_center()
                .gap(px(6.))
                .child(editor.view(t.carbon))
                .child(
                    row(28.)
                        .w(px(314.))
                        .justify_between()
                        .child(
                            self.button(Cmd::Cancel, "Отмена · Esc", cx)
                                .w(px(92.))
                                .bg(rgb(t.panel))
                                .child("Отмена"),
                        )
                        .child(
                            self.button(Cmd::Copy, "Скопировать текущий FEN", cx)
                                .w(px(100.))
                                .child("Копировать"),
                        )
                        .child(
                            self.button(Cmd::Apply, "Применить · Enter", cx)
                                .w(px(104.))
                                .bg(rgb(t.selected))
                                .text_color(rgb(t.accent))
                                .child("Применить"),
                        ),
                );
        }
        d = d.child(self.titlebar(cx));
        let waiting = matches!(self.phase, Phase::Searching | Phase::Lost);
        match self.layout {
            Layout::Trainer => return d.child(self.training(w, cx)),
            Layout::Compact => {
                d = if waiting {
                    d.child(self.waiting(136.))
                } else {
                    d.child(self.summary(true)).child(self.forecast(false))
                };
            }
            Layout::Widget => {
                d = d.child(self.toolbar(cx));
                d = if waiting {
                    d.child(self.waiting(520.))
                } else {
                    d.child(self.summary(false))
                        .child(self.board_view(w, cx))
                        .child(self.forecast(false))
                        .child(self.settings(false, cx))
                };
            }
            Layout::Wide => {
                d = if waiting {
                    d.child(self.waiting(380.))
                } else {
                    d.child(
                        row(380.)
                            .child(
                                col()
                                    .w(px(344.))
                                    .child(self.toolbar(cx))
                                    .child(self.board_view(w, cx).mt(px(12.)).ml(px(6.))),
                            )
                            .child(self.side_panel(cx)),
                    )
                };
                return d.child(self.status()).child(self.actions(cx));
            }
        }
        d.child(self.actions(cx)).child(self.status())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wdl_sums_to_100() {
        for values in [[0, 1000, 0], [105, 350, 545], [333, 333, 334], [6, 988, 6]] {
            assert_eq!(super::percentages(values).iter().sum::<u16>(), 100);
        }
    }
}
