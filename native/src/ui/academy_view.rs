use super::*;
use crate::{academy::Mode, study::Kind};

#[derive(Default)]
pub(crate) struct BranchNotation(Vec<(Game, SharedString)>);

impl BranchNotation {
    pub(super) fn update(&mut self, lines: &[Game]) {
        self.0.truncate(lines.len());
        for (index, game) in lines.iter().enumerate() {
            if let Some((cached, _)) = self.0.get(index)
                && cached.plies() == game.plies()
                && cached.same_line_through(game, game.plies())
            {
                continue;
            }
            let notation = game.notation();
            let start = notation.len().saturating_sub(7);
            let entry = (game.clone(), notation[start..].join(" ").into());
            if index == self.0.len() {
                self.0.push(entry);
            } else {
                self.0[index] = entry;
            }
        }
    }
}

fn title(mode: Mode) -> &'static str {
    tr(match mode {
        Mode::Quick => "academy.quick",
        Mode::Home => "academy.home",
        Mode::Bot => "academy.bot",
        Mode::Local => "academy.local",
        Mode::Editor => "academy.position",
        Mode::Free => "academy.free",
        Mode::Replay => "academy.replay",
        Mode::Study(Kind::Puzzle) => "academy.puzzle",
        Mode::Study(Kind::Opening) => "academy.opening",
        Mode::Study(Kind::Endgame) => "academy.endgame",
    })
}

fn mode_icon(mode: Mode) -> &'static str {
    match mode {
        Mode::Bot => ROBOT,
        Mode::Local => {
            "M5 8A2.7 2.7 0 1 1 5 2.6A2.7 2.7 0 1 1 5 8ZM1 14Q1 10 5 10T9 14M10 3A2.5 2.5 0 1 1 10 8M11 10Q15 10 15 14"
        }
        Mode::Free => "M1 13H15M3 10V6M8 10V2M13 10V5",
        Mode::Editor => "M2 14L3 10L11 2L14 5L6 13ZM9 4L12 7M2 14H14",
        Mode::Replay => "M2 7A6 6 0 1 1 3 12M2 3V7H6M7 6V10L10 8Z",
        Mode::Study(Kind::Puzzle) => "M2 3H6V5A2 2 0 0 0 10 5V3H14V13H10V11A2 2 0 0 0 6 11V13H2Z",
        Mode::Study(Kind::Endgame) => {
            "M8 1V5M6 3H10M4 13H12M3 15H13M4 11L2 7Q5 4 8 7Q11 4 14 7L12 11Z"
        }
        Mode::Study(Kind::Opening) => "M1 3Q4 2 8 4Q12 2 15 3V13Q12 12 8 14Q4 12 1 13ZM8 4V14",
        _ => BOARD,
    }
}

impl Workbench {
    fn academy_control(
        &self,
        id: impl Into<SharedString>,
        selected: bool,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Copy + 'static,
    ) -> Stateful<Div> {
        let t = self.theme;
        row(28.)
            .justify_center()
            .gap(px(5.))
            .px(px(8.))
            .rounded(px(3.))
            .border_1()
            .border_color(rgb(if selected { t.accent } else { t.rule }))
            .bg(rgb(if selected { t.selected } else { t.chrome }))
            .text_color(rgb(if selected { t.accent } else { t.text }))
            .whitespace_nowrap()
            .id(id.into())
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(move |s| s.bg(rgb(t.color(Role::Hover))))
            .focus_visible(move |s| s.border_color(rgb(t.color(Role::Focus))))
            .on_click(cx.listener(move |s, _, w, cx| {
                run(s, w, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                if !e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    run(s, w, cx);
                    cx.notify();
                }
            }))
    }

    pub(super) fn academy_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        self.academy_control("academy-open", true, cx, Self::enter_academy)
            .child(title(Mode::Home))
    }

    pub(super) fn promotion_choices(&self, edge: f32, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut choices = col()
            .p(px(6.))
            .gap(px(3.))
            .rounded(px(4.))
            .bg(rgb(t.panel))
            .border_1()
            .border_color(rgb(t.rule))
            .child(mono(tr("academy.promotion"), 12.).text_color(rgb(t.subtle)));
        let stops = self.promotion_focus.as_ref().map(|cycle| &cycle.stops);
        for (index, (role, key)) in [
            ('q', "academy.queen"),
            ('r', "academy.rook"),
            ('b', "academy.bishop"),
            ('n', "academy.knight"),
        ]
        .into_iter()
        .enumerate()
        {
            choices = choices.child(
                self.academy_control(key, role == 'q', cx, move |s, w, cx| {
                    s.finish_promotion(Some(role), w, cx)
                })
                .when_some(stops, |b, stops| b.track_focus(&stops[index]))
                .justify_between()
                .gap(px(10.))
                .child(tr(key))
                .child(mono(role.to_ascii_uppercase().to_string(), 12.)),
            );
        }
        choices = choices.child(
            self.academy_control("cancel-promotion", false, cx, |s, w, cx| {
                s.finish_promotion(None, w, cx);
            })
            .when_some(stops, |b, stops| b.track_focus(&stops[4]))
            .child(tr("fen.cancel")),
        );
        col()
            .absolute()
            .top_0()
            .left_0()
            .size(px(edge))
            .occlude()
            .bg(rgba(0x00000066))
            .items_center()
            .justify_center()
            .child(
                col()
                    .max_h(px(edge))
                    .id("promotion-scroll")
                    .overflow_y_scroll()
                    .child(choices.flex_shrink_0()),
            )
    }

    fn mode_link(&self, mode: Mode, cx: &mut Context<Self>) -> Stateful<Div> {
        self.academy_control(format!("open-{mode:?}"), false, cx, move |s, w, cx| {
            if mode == Mode::Quick {
                s.frame.academy(false, w);
            }
            s.academy_mode(mode, cx);
        })
        .child(title(mode))
    }

    fn academy_home(&self, cx: &mut Context<Self>) -> Div {
        use Mode::*;
        let t = self.theme;
        let mut view = col().gap(px(5.));
        for (label, modes) in [
            ("academy.play", &[Bot, Local][..]),
            (
                "academy.train",
                &[
                    Study(Kind::Puzzle),
                    Study(Kind::Opening),
                    Study(Kind::Endgame),
                ][..],
            ),
            ("academy.study", &[Free, Editor, Replay][..]),
        ] {
            view = view.child(row(27.).text_color(rgb(t.subtle)).child(tr(label)));
            for &mode in modes {
                view = view.child(
                    self.academy_control(format!("choose-{mode:?}"), false, cx, move |s, _, cx| {
                        s.academy_mode(mode, cx)
                    })
                    .child(icon(mode_icon(mode), t.accent, 16.))
                    .child(div().ml(px(6.)).flex_1().truncate().child(title(mode)))
                    .justify_between()
                    .h(px(36.))
                    .px(px(12.))
                    .child(icon("M6 3L11 8L6 13", t.subtle, 13.)),
                );
            }
        }
        view
    }

    fn match_setup(&self, engine: bool, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut view = col().gap(px(8.));
        if engine {
            let mut sides = row(30.).gap(px(5.));
            for (choice, key) in [
                (Some(true), "game.white"),
                (Some(false), "game.black"),
                (None, "academy.random"),
            ] {
                let active = if self.academy.random {
                    choice.is_none()
                } else {
                    choice == self.side
                };
                sides = sides.child(
                    self.academy_control(key, active, cx, move |s, _, _| s.select_side(choice))
                        .flex_1()
                        .child(tr(key)),
                );
            }
            view = view
                .child(
                    row(21.).justify_between().child(tr("academy.side")).child(
                        mono(
                            tr(if self.side == Some(true) {
                                "game.white"
                            } else {
                                "game.black"
                            }),
                            12.,
                        )
                        .text_color(rgb(t.accent)),
                    ),
                )
                .child(sides);
        }
        let standard = self.game.fen() == Game::default().fen();
        view.child(
            row(21.)
                .justify_between()
                .child(tr("academy.origin"))
                .child(
                    mono(
                        tr(if standard {
                            "academy.standard"
                        } else {
                            "academy.current"
                        }),
                        11.,
                    )
                    .text_color(rgb(t.subtle)),
                ),
        )
        .child(
            row(30.)
                .gap(px(6.))
                .child(
                    self.academy_control("academy-default", standard, cx, |s, _, cx| {
                        s.use_position(Game::default(), cx)
                    })
                    .flex_1()
                    .child(tr("academy.standard")),
                )
                .child(
                    self.button(Cmd::Fen, tr("fen.open"), cx)
                        .px(px(13.))
                        .bg(rgb(t.chrome))
                        .child("FEN"),
                )
                .child(
                    self.academy_control("academy-edit", false, cx, |s, _, cx| {
                        s.academy_mode(Mode::Editor, cx)
                    })
                    .flex_1()
                    .child(tr("academy.edit")),
                ),
        )
        .child(self.play_setup(engine, cx))
    }

    fn free_panel(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut panel = col()
            .gap(px(7.))
            .child(self.summary(false))
            .child(self.forecast(false));
        if let Some(line) = self.analysis.lines.first() {
            panel = panel.child(
                mono(
                    line.moves
                        .iter()
                        .take(16)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" "),
                    12.,
                )
                .text_color(rgb(t.subtle)),
            );
        }
        panel = panel.child(
            row(25.)
                .child(tr("academy.branch"))
                .child(space())
                .child(self.tool(Cmd::Reset, RESET, tr("widget.reset"), cx)),
        );
        for (idx, (game, notation)) in self.branch_notation.0.iter().enumerate() {
            let active = self.game.plies() == game.plies()
                && game.same_line_through(&self.game, game.plies());
            panel = panel.child(
                self.academy_control(format!("line-{idx}"), active, cx, move |s, _, cx| {
                    if let Some(game) = s.academy.lines.get(idx) {
                        s.game = game.clone();
                        s.academy_changed(cx);
                    }
                })
                .justify_start()
                .child(mono(notation.clone(), 12.).truncate()),
            );
        }
        panel.child(self.mode_link(Mode::Replay, cx))
    }

    fn academy_content(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let a = &self.academy;
        let mode = a.mode;
        let mut content = col().w_full().gap(px(9.)).flex_shrink_0();
        if let Some(error) = a.error {
            content = content.child(div().text_color(rgb(t.warning)).child(tr(error)));
        }
        if a.leaving {
            content = content.child(
                row(30.)
                    .gap(px(5.))
                    .child(tr("academy.end"))
                    .child(space())
                    .child(
                        self.academy_control("leave", false, cx, |s, _, cx| {
                            s.academy_mode(Mode::Home, cx)
                        })
                        .child(tr("academy.leave")),
                    )
                    .child(
                        self.academy_control("resume", true, cx, |s, _, _| {
                            s.academy.leaving = false
                        })
                        .child(tr("academy.continue")),
                    ),
            );
        }
        content = match mode {
            Mode::Quick => content,
            Mode::Home => content.child(self.academy_home(cx)),
            Mode::Editor => content.child(self.position_panel(cx)),
            Mode::Replay => content.child(self.replay_panel(cx)),
            Mode::Bot | Mode::Local if a.setup => {
                content.child(self.match_setup(mode == Mode::Bot, cx))
            }
            Mode::Free => content.child(self.free_panel(cx)),
            Mode::Study(kind) => content.child(self.study_panel(kind, cx)),
            _ => content,
        };
        if a.playing() {
            content = content.child(self.play_panel(cx));
            if !a.notation.is_empty() {
                let mut moves = div().flex().flex_wrap().gap(px(4.));
                for (i, notation) in a
                    .notation
                    .iter()
                    .enumerate()
                    .skip(a.notation.len().saturating_sub(24))
                {
                    moves = moves.child(
                        row(22.)
                            .px(px(5.))
                            .rounded(px(2.))
                            .when(i + 1 == a.notation.len(), |d| {
                                d.bg(rgb(t.selected)).text_color(rgb(t.accent))
                            })
                            .child(mono(notation.clone(), 12.)),
                    );
                }
                content = content.child(
                    col()
                        .gap(px(4.))
                        .border_t_1()
                        .border_color(rgb(t.rule))
                        .pt(px(7.))
                        .child(
                            row(22.)
                                .text_color(rgb(t.subtle))
                                .justify_between()
                                .child(tr("layout_editor.history"))
                                .child(mono(
                                    format!("{} {}", tr("workbench.plies"), a.notation.len()),
                                    11.,
                                )),
                        )
                        .child(moves),
                );
            }
            if a.play.finished() {
                content = content
                    .child(
                        row(30.)
                            .gap(px(5.))
                            .child(
                                self.academy_control("rematch", true, cx, move |s, _, cx| {
                                    s.academy_mode(mode, cx)
                                })
                                .child(tr("academy.again")),
                            )
                            .child(self.mode_link(Mode::Replay, cx).flex_1()),
                    )
                    .child(self.mode_link(Mode::Free, cx));
            }
        }
        if !matches!(mode, Mode::Editor | Mode::Quick) && !a.setup {
            content = content.child(self.save_panel(cx));
        }
        content
    }

    pub(super) fn academy_view(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mode = self.academy.mode;
        let scale = f32::from(px(1.));
        let height = (f32::from(w.viewport_size().height) / scale - 28.).max(230.);
        let width = (f32::from(w.viewport_size().width) / scale - 364.).max(130.);
        let edge = TRAIN_EDGE
            .min(height - 88.)
            .min(width - 30.)
            .floor()
            .max(96.);
        let label = self
            .game
            .outcome()
            .map(|m| outcome(&m).to_owned())
            .unwrap_or_else(|| self.turn_name().into());
        let header = row(42.)
            .px(px(10.))
            .gap(px(6.))
            .child(
                self.academy_control("academy-nav", false, cx, move |s, w, cx| {
                    if mode == Mode::Home {
                        s.frame.academy(false, w);
                        s.academy_mode(Mode::Quick, cx);
                    } else if s.academy.playing() && !s.academy.play.finished() {
                        s.academy.leaving = !s.academy.leaving;
                    } else {
                        s.academy_mode(Mode::Home, cx);
                    }
                })
                .child(icon(UNDO, t.subtle, 13.))
                .child(title(if mode == Mode::Home {
                    Mode::Quick
                } else {
                    Mode::Home
                })),
            )
            .child(space())
            .when(self.academy.can_undo(), |d| {
                d.child(self.tool(Cmd::Undo, UNDO, tr("widget.undo"), cx))
            })
            .child(self.tool(Cmd::Flip, FLIP, tr("widget.flip"), cx));
        let board = self.board_at(edge, w, cx).w(px(edge + 30.));
        let left = col()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .child(header)
            .child(col().flex_1().items_center().justify_center().child(board))
            .child(
                row(24.)
                    .w_full()
                    .px(px(12.))
                    .bg(rgb(t.chrome))
                    .justify_between()
                    .child(div().truncate().child(label))
                    .child(tr(if self.flipped {
                        "academy.black"
                    } else {
                        "academy.white"
                    })),
            );
        let sidebar = col()
            .h_full()
            .w(px(364.))
            .flex_shrink_0()
            .bg(rgb(t.panel))
            .border_l_1()
            .border_color(rgb(t.rule))
            .child(
                row(42.)
                    .px(px(12.))
                    .border_b_1()
                    .border_color(rgb(t.rule))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title(mode))
                    .child(space())
                    .child(
                        mono(self.academy.result().unwrap_or(""), 12.).text_color(rgb(t.accent)),
                    ),
            )
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .p(px(11.))
                    .id(SharedString::from(format!(
                        "academy-panel-{mode:?}-{}-{}",
                        self.academy.setup, self.academy.leaving
                    )))
                    .overflow_y_scroll()
                    .child(self.academy_content(cx)),
            )
            .when(self.academy.setup, |d| {
                d.child(
                    row(52.)
                        .px(px(11.))
                        .border_t_1()
                        .border_color(rgb(t.rule))
                        .child(
                            self.academy_control("start-game", true, cx, |s, _, cx| {
                                s.start_match(cx)
                            })
                            .h(px(32.))
                            .w_full()
                            .child(tr("academy.start")),
                        ),
                )
            });
        row(height).child(left).child(sidebar)
    }
}

#[cfg(test)]
mod tests {
    use super::{BranchNotation, Game};

    #[test]
    fn repeated_branch_renders_reuse_the_last_seven_san_moves() {
        let mut game = Game::default();
        for san in ["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Ba4", "Nf6", "O-O"] {
            game.record_notation(san).unwrap();
        }
        let mut cache = BranchNotation::default();
        cache.update(std::slice::from_ref(&game));
        let first = cache.0[0].1.clone();
        assert_eq!(first.as_ref(), "2.Nf3 Nc6 3.Bb5 a6 4.Ba4 Nf6 5.O-O");
        cache.update(std::slice::from_ref(&game));
        assert_eq!(first.as_ptr(), cache.0[0].1.as_ptr());

        game.undo();
        game.record_notation("d3").unwrap();
        cache.update(&[game]);
        assert!(cache.0[0].1.ends_with("5.d3"));
        assert_ne!(first.as_ptr(), cache.0[0].1.as_ptr());
    }
}
