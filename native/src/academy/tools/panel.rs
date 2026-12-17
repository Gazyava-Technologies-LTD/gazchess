use super::{Command, Notice, SPEEDS, Workbench, label, pgn, position};
use crate::theme::{MONO, scaled as px};
use gazchess_palette::Role;
use gpui::{prelude::*, *};

fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .flex_shrink_0()
}
fn column() -> Div {
    div().flex().flex_col().gap(px(7.)).flex_shrink_0()
}

impl Workbench {
    fn tool_button(
        &self,
        action: Command,
        text: impl Into<SharedString>,
        selected: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.theme;
        let enabled = enabled && self.academy.tools.pending.is_none();
        let text = text.into();
        let id = format!("training-{action:?}-{text}");
        row()
            .id(SharedString::from(id))
            .h(px(28.))
            .min_w(px(28.))
            .px(px(5.))
            .rounded(px(3.))
            .justify_center()
            .text_size(px(12.))
            .whitespace_nowrap()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(if selected { t.accent } else { t.rule }))
            .bg(rgb(if selected {
                t.selected
            } else if enabled {
                t.chrome
            } else {
                t.editor
            }))
            .text_color(rgb(if !enabled {
                t.color(Role::Disabled)
            } else if selected {
                t.accent
            } else {
                t.text
            }))
            .child(text)
            .when(enabled, |b| {
                b.focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
                    .active(move |d| d.bg(rgb(t.color(Role::Pressed))))
                    .focus_visible(move |d| d.border_2().border_color(rgb(t.color(Role::Focus))))
                    .on_click(cx.listener(move |s, _, _, cx| s.tools_action(action, cx)))
                    .on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            cx.stop_propagation();
                            if !e.is_held {
                                s.tools_action(action, cx);
                            }
                        }
                    }))
            })
    }

    fn tools_note(&self) -> Div {
        let t = self.theme;
        div()
            .text_size(px(11.5))
            .when_some(self.academy.tools.note.as_ref(), |d, n| {
                let warn = matches!(n, Notice::Error(_) | Notice::Message("bad_fen"));
                d.text_color(rgb(if warn { t.warning } else { t.subtle }))
                    .child(n.text())
            })
    }

    pub(crate) fn position_panel(&self, cx: &mut Context<Self>) -> Div {
        use self::Command::*;
        let draft = &self.academy.tools.editor;
        let t = self.theme;
        let mut panel = column().child(
            div()
                .text_size(px(11.5))
                .text_color(rgb(t.subtle))
                .child(label("edit_hint")),
        );
        for (i, color) in ["white", "black"].into_iter().enumerate() {
            let mut pieces = row().child(div().flex_1().truncate().child(label(color)));
            for (p, glyph) in position::PIECES
                .chars()
                .zip("♔♕♖♗♘♙♚♛♜♝♞♟".chars())
                .skip(i * 6)
                .take(6)
            {
                pieces = pieces.child(
                    self.tool_button(Brush(p), glyph.to_string(), draft.brush == p, true, cx)
                        .w(px(37.))
                        .text_size(px(21.))
                        .line_height(px(25.)),
                );
            }
            panel = panel.child(pieces);
        }
        panel = panel
            .child(
                row()
                    .child(
                        self.tool_button(Brush('.'), label("erase"), draft.brush == '.', true, cx)
                            .flex_1(),
                    )
                    .child(
                        self.tool_button(Clear, label("clear"), false, true, cx)
                            .flex_1(),
                    )
                    .child(
                        self.tool_button(Initial, label("initial"), false, true, cx)
                            .flex_1(),
                    ),
            )
            .child(
                row()
                    .child(div().flex_1().child(label("turn")))
                    .child(
                        self.tool_button(Turn(true), label("white"), draft.white, true, cx)
                            .w(px(86.)),
                    )
                    .child(
                        self.tool_button(Turn(false), label("black"), !draft.white, true, cx)
                            .w(px(86.)),
                    ),
            );
        let mut rights = row().child(div().flex_1().truncate().child(label("castle")));
        for (i, key) in position::RIGHTS.iter().enumerate() {
            rights = rights.child(
                self.tool_button(Castle(i), key.to_string(), draft.rights[i], true, cx)
                    .w(px(40.))
                    .font_family(MONO),
            );
        }
        let mut targets = row().gap(px(3.)).child(
            self.tool_button(Target(None), "–", draft.ep.is_none(), true, cx)
                .flex_1(),
        );
        for i in 0..8 {
            let square = format!(
                "{}{}",
                char::from(b'a' + i as u8),
                if draft.white { 6 } else { 3 }
            );
            targets = targets.child(
                self.tool_button(Target(Some(i)), square, draft.ep == Some(i), true, cx)
                    .font_family(MONO)
                    .flex_1(),
            );
        }
        panel = panel
            .child(rights)
            .child(div().text_color(rgb(t.subtle)).child(label("ep")))
            .child(targets);
        for (key, n, full) in [("half", draft.half, false), ("full", draft.full, true)] {
            let can_sub = n > u32::from(full);
            panel = panel.child(
                row()
                    .gap(px(3.))
                    .child(div().flex_1().truncate().child(label(key)))
                    .child(self.tool_button(Count(full, -10), "−10", false, can_sub, cx))
                    .child(self.tool_button(Count(full, -1), "−", false, can_sub, cx))
                    .child(
                        div()
                            .w(px(56.))
                            .font_family(MONO)
                            .text_size(px(11.))
                            .text_center()
                            .child(n.to_string()),
                    )
                    .child(self.tool_button(Count(full, 1), "+", false, n < u32::MAX, cx))
                    .child(self.tool_button(Count(full, 10), "+10", false, n < u32::MAX, cx)),
            );
        }
        panel
            .child(
                row()
                    .child(
                        self.tool_button(PasteFen, label("paste_fen"), false, true, cx)
                            .flex_1(),
                    )
                    .child(
                        self.tool_button(CopyFen, label("copy_fen"), false, true, cx)
                            .flex_1(),
                    ),
            )
            .child(self.tool_button(Confirm, label("use"), true, true, cx))
            .child(self.tools_note())
    }

    pub(crate) fn replay_panel(&self, cx: &mut Context<Self>) -> Div {
        use self::Command::*;
        let player = &self.academy.tools.replay;
        let t = self.theme;
        let mut panel = column().child(
            row()
                .child(
                    self.tool_button(Load, label("load"), false, true, cx)
                        .flex_1(),
                )
                .child(
                    self.tool_button(Paste, label("paste"), false, true, cx)
                        .flex_1(),
                ),
        );
        let (Some(record), Some(line)) = (&player.record, player.line()) else {
            return panel;
        };
        let n = line.game.plies();
        let ply = self.game.plies();
        let branch = player.branch;
        let running = player.auto.is_some();
        panel = panel
            .child(
                row()
                    .child(div().flex_1().child(label("replay")))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_color(rgb(t.accent))
                            .child(format!("{ply} / {n}")),
                    )
                    .child(div().font_family(MONO).pl(px(12.)).child(if branch == 0 {
                        record.result.clone()
                    } else {
                        pgn::outcome(&line.game).to_owned()
                    })),
            )
            .child(
                row()
                    .child(self.tool_button(Jump(branch, 0), "|‹", false, ply > 0, cx))
                    .child(self.tool_button(
                        Jump(branch, ply.saturating_sub(1)),
                        "‹",
                        false,
                        ply > 0,
                        cx,
                    ))
                    .child(
                        self.tool_button(
                            Play,
                            label(if running { "pause" } else { "play" }),
                            running,
                            n > 0,
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(self.tool_button(Jump(branch, ply + 1), "›", false, ply < n, cx))
                    .child(self.tool_button(Jump(branch, n), "›|", false, ply < n, cx))
                    .child(
                        self.tool_button(Speed, SPEEDS[player.speed].1, false, true, cx)
                            .w(px(53.)),
                    ),
            );
        let mut moves = div().flex().flex_wrap().gap(px(4.)).flex_shrink_0();
        let first = ply.saturating_sub(6).min(n.saturating_sub(11));
        for i in first..=(first + 11).min(n) {
            let text = if i == 0 {
                label("begin")
            } else {
                &line.moves[i - 1]
            };
            moves = moves.child(
                self.tool_button(Jump(branch, i), text.to_owned(), i == ply, true, cx)
                    .font_family(MONO),
            );
        }
        panel = panel.child(moves);
        if record.lines.len() > 1 {
            let mut branches = column()
                .id("replay-branches")
                .max_h(px(144.))
                .overflow_y_scroll();
            for (i, line) in record.lines.iter().enumerate() {
                let name = if i == 0 {
                    label("main").to_owned()
                } else {
                    format!("{} {i} · {}", label("variation"), line.moves[line.start])
                };
                let begin = if i == 0 { 0 } else { line.start + 1 };
                branches = branches.child(
                    self.tool_button(Jump(i, begin), name, i == branch, true, cx)
                        .justify_start(),
                );
            }
            panel = panel.child(branches);
        }
        panel.child(self.tool_button(Train, label("train"), true, true, cx))
    }

    pub(crate) fn save_panel(&self, cx: &mut Context<Self>) -> Div {
        column()
            .child(
                row()
                    .child(
                        self.tool_button(Command::Save, label("save"), false, true, cx)
                            .flex_1(),
                    )
                    .child(
                        self.tool_button(Command::Copy, label("copy"), false, true, cx)
                            .flex_1(),
                    ),
            )
            .child(self.tools_note())
    }
}
