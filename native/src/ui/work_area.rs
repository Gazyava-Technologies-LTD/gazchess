use super::*;
use crate::layout_editor::Block;

impl Layout {
    pub(crate) const ALL: [Self; 7] = [
        Self::Widget,
        Self::Compact,
        Self::Wide,
        Self::BoardOnly,
        Self::Analysis,
        Self::Studio,
        Self::Custom,
    ];
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&l| l == self).unwrap_or(0)
    }
    fn label(self) -> &'static str {
        tr(match self {
            Self::Widget => "settings.layout_widget",
            Self::Compact => "settings.layout_compact",
            Self::Wide => "settings.layout_wide",
            Self::BoardOnly => "settings.layout_board_only",
            Self::Analysis => "settings.layout_analysis",
            Self::Studio => "settings.layout_studio",
            Self::Custom => "settings.layout_custom",
            Self::Trainer => "trainer.window",
        })
    }
}
/// Scores are displayed from White's perspective. Keep the unclamped string
/// for tooltips and map only the screen height onto a bounded scale.
fn balance(value: &str) -> Option<f32> {
    let s = value.trim().replace('−', "-").replace(',', ".");
    if s.trim_start_matches(['-', '+']).starts_with('M') {
        return Some(if s.starts_with('-') { 0. } else { 1. });
    }
    let cp = s.parse::<f32>().ok()?;
    cp.is_finite().then(|| 0.5 + 0.5 * (cp / 4.).tanh())
}

fn centered(width: f32, height: f32, child: Div) -> Div {
    row(height).w(px(width)).justify_center().child(child)
}
fn logical(w: &Window) -> (f32, f32) {
    let size = w.viewport_size();
    let unit = f32::from(px(1.));
    (f32::from(size.width) / unit, f32::from(size.height) / unit)
}
fn board_edge(width: f32, height: f32) -> f32 {
    (width - 30.).min(height - 22.).floor().clamp(128., 1600.)
}
fn menu_action(i: usize) -> Cmd {
    match i {
        7 => Cmd::LayoutEditor,
        8 => Cmd::Palette,
        _ => Cmd::Layout(Layout::ALL[i]),
    }
}

impl Workbench {
    pub(crate) fn layout_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = e.keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.platform;
        let key = e.keystroke.key.as_str();
        match key {
            "escape" => self.layout_menu = false,
            "up" | "down" | "tab" if plain => {
                let back = key == "up" || key == "tab" && m.shift;
                self.layout_item = (self.layout_item + if back { 8 } else { 1 }) % 9;
            }
            "enter" | "space" if !e.is_held && plain => {
                self.command(menu_action(self.layout_item), w, cx)
            }
            _ => {
                if preferences::assigned(&self.prefs, &e.keystroke).is_some() {
                    self.layout_menu = false;
                    cx.notify();
                    return false;
                }
                return true;
            }
        }
        cx.notify();
        true
    }
    pub(super) fn layout_overlay(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut menu = col()
            .absolute()
            .top(px(27.))
            .right(px(44.))
            .w(px(250.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(t.rule))
            .p(px(3.))
            .bg(rgb(t.panel))
            .shadow_lg()
            .occlude();
        for i in 0..9 {
            let cmd = menu_action(i);
            let name = match cmd {
                Cmd::Layout(l) => l.label(),
                Cmd::LayoutEditor => tr("settings.layout_editor"),
                _ => tr("settings.command_palette"),
            };
            let active = cmd == Cmd::Layout(self.layout);
            let key = self.command_hint(cmd);
            menu = menu.child(
                row(24.)
                    .gap(px(7.))
                    .px(px(7.))
                    .rounded(px(2.))
                    .when(i == self.layout_item, |r| r.bg(rgb(t.selected)))
                    .when(i == 7, |r| r.border_t_1().border_color(rgb(t.rule)))
                    .id(("layout-entry", i))
                    .cursor_pointer()
                    .hover(move |r| r.bg(rgb(t.color(Role::Hover))))
                    .on_hover(cx.listener(move |s, over: &bool, _, cx| {
                        if *over {
                            s.layout_item = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |s, _, w, cx| s.command(cmd, w, cx)))
                    .child(div().w(px(12.)).text_color(rgb(t.accent)).child(if active {
                        "✓"
                    } else {
                        ""
                    }))
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .child(mono(key, 10.5).text_color(rgb(t.subtle))),
            );
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .size_full()
                    .occlude()
                    .id("layout-dismiss")
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.layout_menu = false;
                        cx.notify();
                    })),
            )
            .child(menu)
    }
    pub(super) fn tab_strip(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let active = self.tabs.active;
        let wide = self.layout == Layout::Wide;
        let count = self.tab_count();
        let limit = if wide { 2 } else { 4 };
        let start = active
            .saturating_sub(limit / 2)
            .min(count.saturating_sub(limit));
        let mut tabs = row(30.).min_w_0().flex_1();
        if start > 0 && !wide {
            tabs = tabs.child(self.tool(
                Cmd::PreviousTab,
                "M10 3L5 8L10 13",
                tr("settings.previous_tab"),
                cx,
            ));
        }
        for i in start..(start + limit).min(count) {
            let text = if wide || count > 3 {
                (i + 1).to_string()
            } else {
                format!("{} {}", tr("workbench.tab"), i + 1)
            };
            tabs = tabs.child(
                self.button(Cmd::Tab(i), tr("workbench.tab"), cx)
                    .px(px(if wide { 4. } else { 9. }))
                    .min_w(px(if wide { 23. } else { 32. }))
                    .h(px(30.))
                    .rounded_none()
                    .when(i == active, |d| {
                        d.border_t_1()
                            .border_color(rgb(t.accent))
                            .bg(rgb(t.editor))
                            .text_color(rgb(t.text))
                    })
                    .child(mono(text, 11.5)),
            );
        }
        if start + limit < count && !wide {
            tabs =
                tabs.child(self.tool(Cmd::NextTab, "M6 3L11 8L6 13", tr("settings.next_tab"), cx));
        }
        if wide && count > 2 {
            tabs = tabs.child(
                self.tool(Cmd::NextTab, "M6 3L11 8L6 13", tr("settings.next_tab"), cx)
                    .w(px(22.)),
            );
        }
        tabs = tabs.child(
            self.tool(Cmd::NewTab, "M3 8H13M8 3V13", tr("settings.new_tab"), cx)
                .w(px(24.)),
        );
        if count > 1 {
            tabs = tabs.child(
                self.tool(
                    Cmd::CloseTab,
                    "M4 4L12 12M12 4L4 12",
                    tr("settings.close_tab"),
                    cx,
                )
                .w(px(24.)),
            );
        }
        tabs
    }

    fn evaluation(&self) -> Div {
        let t = self.theme;
        let score = self.analysis.score.clone();
        let ratio = balance(&score);
        let mut scale = row(5.)
            .rounded(px(1.))
            .bg(rgb(t.rule))
            .flex_1()
            .overflow_hidden();
        if let Some(value) = ratio {
            scale = scale.bg(rgb(t.color(Role::Black))).child(
                div()
                    .h_full()
                    .w(relative(value))
                    .bg(rgb(t.color(Role::White))),
            );
        }
        row(28.).gap(px(10.)).px(px(14.)).child(scale).child(
            mono(
                if ratio.is_some() {
                    score
                } else {
                    "—".to_string()
                },
                12.,
            )
            .text_color(rgb(t.accent)),
        )
    }
    fn score_text(&self, i: usize) -> &str {
        self.timeline
            .scores
            .get(i)
            .and_then(Option::as_deref)
            .unwrap_or_else(|| tr("workbench.missing"))
    }
    fn notation(&self, i: usize) -> &str {
        if i == 0 {
            tr("workbench.start")
        } else {
            &self.timeline.moves[i - 1]
        }
    }
    fn history(&self, h: f32, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut section = col()
            .h(px(h))
            .flex_shrink_0()
            .px(px(12.))
            .border_t_1()
            .border_color(rgb(t.rule));
        let mut header = row(34.).gap(px(2.)).child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(tr("layout_editor.history")),
        );
        for (command, key, path) in [
            (
                Cmd::FirstMove,
                "settings.first_move",
                "M4 3V13M12 3L7 8L12 13",
            ),
            (
                Cmd::PreviousMove,
                "settings.previous_move",
                "M10 3L5 8L10 13",
            ),
            (Cmd::NextMove, "settings.next_move", "M6 3L11 8L6 13"),
            (Cmd::LastMove, "settings.last_move", "M12 3V13M4 3L9 8L4 13"),
        ] {
            header = header.child(self.tool(command, path, tr(key), cx));
        }
        section = section.child(header);
        let mut moves = div()
            .flex()
            .flex_wrap()
            .gap(px(3.))
            .content_start()
            .flex_1()
            .min_h_0()
            .id(("move-history", self.timeline.cursor))
            .overflow_y_scroll();
        let n = self.timeline.moves.len();
        let start = self
            .timeline
            .cursor
            .saturating_sub(8)
            .min(n.saturating_sub(12));
        // A rolling view around the cursor also handles very long PGNs.
        for i in start..=(start + 47).min(n) {
            let current = i == self.timeline.cursor;
            let name = self.notation(i).to_owned();
            let tip = SharedString::from(format!("{}    {}", name, self.score_text(i)));
            moves = moves.child(
                row(23.)
                    .px(px(6.))
                    .rounded(px(2.))
                    .id(("move-jump", i))
                    .when(current, |d| d.bg(rgb(t.selected)).text_color(rgb(t.accent)))
                    .when(self.phase == Phase::Manual, |d| {
                        d.cursor_pointer()
                            .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.seek(i);
                                cx.notify();
                            }))
                    })
                    .tooltip(move |_, cx| cx.new(|_| Hint(tip.clone())).into())
                    .child(mono(name, 12.)),
            );
        }
        section.child(moves)
    }

    fn graph(&self, height: f32, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let n = self.timeline.moves.len();
        let current = self.timeline.cursor;
        let mut section = col()
            .h(px(height))
            .flex_shrink_0()
            .px(px(12.))
            .border_t_1()
            .border_color(rgb(t.rule))
            .child(
                row(31.)
                    .justify_between()
                    .child(tr("layout_editor.graph"))
                    .child(mono(format!("{current} / {n}"), 11.5).text_color(rgb(t.subtle))),
            );
        if n == 0 {
            return section.child(
                row(height - 38.)
                    .justify_center()
                    .bg(rgb(t.editor))
                    .text_color(rgb(t.subtle))
                    .child(tr("workbench.empty")),
            );
        }
        let span = n.min(159);
        let start = current.saturating_sub(span / 2).min(n - span);
        let mut graph = row(height - 39.)
            .relative()
            .overflow_hidden()
            .bg(rgb(t.editor))
            .child(
                div()
                    .absolute()
                    .w_full()
                    .top(relative(0.5))
                    .h(px(1.))
                    .bg(rgb(t.rule)),
            );
        for i in start..=start + span {
            let score = self.score_text(i);
            let val = balance(score);
            let tip = SharedString::from(format!("{}    {score}", self.notation(i)));
            let active = current == i;
            let mut slot = div()
                .h_full()
                .flex_1()
                .relative()
                .id(("score-sample", i))
                .when(active, |c| {
                    c.bg(rgb(t.selected))
                        .border_b_2()
                        .border_color(rgb(t.accent))
                })
                .when(self.phase == Phase::Manual, |c| {
                    c.cursor_pointer()
                        .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.seek(i);
                            cx.notify();
                        }))
                })
                .tooltip(move |_, cx| cx.new(|_| Hint(tip.clone())).into());
            if let Some(v) = val {
                let height = (v - 0.5).abs().max(0.018);
                let top = if v > 0.5 { (0.5 - height).max(0.) } else { 0.5 };
                let color = if active {
                    t.accent
                } else if v >= 0.5 {
                    t.text
                } else {
                    t.dark
                };
                slot = slot.child(
                    div()
                        .absolute()
                        .top(relative(top))
                        .h(relative(height))
                        .left(relative(0.08))
                        .w(relative(0.84))
                        .bg(rgb(color)),
                );
            }
            graph = graph.child(slot);
        }
        section = section.child(graph);
        section
    }

    fn details(&self, height: f32, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut content = col()
            .h(px(height))
            .flex_shrink_0()
            .px(px(12.))
            .border_t_1()
            .border_color(rgb(t.rule));
        let header = row(33.)
            .gap(px(6.))
            .child(div().flex_1().truncate().child(tr("workbench.variation")))
            .child(self.tool(
                Cmd::Pause,
                if self.paused {
                    "M4 2L13 8L4 14Z"
                } else {
                    "M5 3V13M11 3V13"
                },
                if self.paused {
                    tr("settings.resume")
                } else {
                    tr("settings.pause_analysis")
                },
                cx,
            ))
            .child(self.tool(Cmd::Analyze, RESET, tr("engine.retry"), cx));
        content = content.child(header);
        let mut list = col()
            .gap(px(4.))
            .flex_1()
            .min_h_0()
            .id("variations")
            .overflow_y_scroll();
        if self.analysis.lines.is_empty() {
            list = list.child(
                mono(
                    if self.paused {
                        tr("settings.paused")
                    } else {
                        "—"
                    },
                    12.,
                )
                .text_color(rgb(t.subtle)),
            );
        }
        for line in &self.analysis.lines {
            let text = line
                .moves
                .iter()
                .take(18)
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .flex_shrink_0()
                    .child(
                        mono(line.score.clone(), 12.)
                            .w(px(49.))
                            .text_color(rgb(t.accent)),
                    )
                    .child(mono(text, 12.).flex_1().min_w_0()),
            );
        }
        content = content.child(list);
        if height >= 148. {
            let a = &self.analysis;
            let number = |n: Option<u64>| n.map_or_else(|| "—".into(), |n| n.to_string());
            let elapsed = if a.elapsed_ms > 0 {
                format!("{} {}", a.elapsed_ms, tr("power.ms"))
            } else {
                "—".into()
            };
            let mut stats = row(48.).border_t_1().border_color(rgb(t.rule));
            for (key, value) in [
                (tr("workbench.nodes"), number(a.nodes)),
                ("NPS", number(a.nps)),
                (tr("workbench.time"), elapsed),
            ] {
                stats = stats.child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(mono(key, 11.).text_color(rgb(t.subtle)))
                        .child(mono(value, 12.).truncate()),
                );
            }
            if height >= 180.
                && let Some(plan) = self.selected_plan.as_ref()
            {
                content = content.child(
                    row(30.)
                        .gap(px(8.))
                        .child(mono(plan.name.clone(), 12.).truncate().flex_1())
                        .child(
                            mono(
                                format!(
                                    "{} {} · MultiPV {}",
                                    tr("workbench.threads"),
                                    plan.threads,
                                    plan.multipv
                                ),
                                11.,
                            )
                            .text_color(rgb(t.subtle)),
                        ),
                );
            }
            content = content.child(stats);
        }
        content
    }

    fn fitted_board(&mut self, width: f32, h: f32, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let side = board_edge(width, h);
        let b = self.board_at(side, w, cx).w(px(side + 30.));
        centered(width, h, b)
    }
    fn custom_layout(
        &mut self,
        width: f32,
        height: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let blocks = layout_editor::blocks(cx);
        let mut content = col().flex_shrink_0().w_full();
        for (block, amount) in blocks {
            let h = amount as f32;
            let unit = match block {
                Block::Tools => self.toolbar(cx),
                Block::Summary => self.summary(false),
                Block::Board => self.fitted_board(width, h, w, cx),
                Block::Evaluation => self.evaluation(),
                Block::Forecast => self.forecast(false),
                Block::History => self.history(h, cx),
                Block::Graph => self.graph(h, cx),
                Block::Engine => self.details(h, cx),
                Block::Time => self.settings(false, cx),
                Block::Actions if self.phase == Phase::Manual => self.actions(w.scale_factor(), cx),
                Block::Actions => continue,
            };
            content = content.child(
                col()
                    .w_full()
                    .h(px(h))
                    .flex_shrink_0()
                    .justify_center()
                    .child(unit),
            );
        }
        col().h(px(height)).child(
            col()
                .flex_1()
                .min_h_0()
                .id("custom-layout")
                .overflow_y_scroll()
                .child(content),
        )
    }
    pub(super) fn work_area(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let (width, height) = logical(w);
        let wide = self.layout == Layout::Wide;
        let active = self.phase != Phase::Manual;
        let waiting = matches!(self.phase, Phase::Searching | Phase::Lost);
        let actions = active || !matches!(self.layout, Layout::BoardOnly | Layout::Custom);
        let action_h = if wide {
            74.
        } else if actions {
            66.
        } else {
            0.
        };
        let h = (height - 52. - action_h).max(1.);
        let t = self.theme;
        let mut work = col().h(px(h)).flex_shrink_0();
        if waiting {
            work = work.child(self.waiting(h));
        } else {
            work = match self.layout {
                Layout::Compact => work
                    .justify_center()
                    .child(self.summary(true))
                    .child(self.forecast(false)),
                Layout::Widget => {
                    let room = (h - 30. - 78. - 52. - 56.).max(146.);
                    let body = col()
                        .w_full()
                        .child(self.toolbar(cx))
                        .child(self.summary(false))
                        .child(self.fitted_board(width, room, w, cx))
                        .child(self.forecast(false))
                        .child(self.settings(false, cx));
                    work.child(
                        col()
                            .flex_1()
                            .min_h_0()
                            .id("widget-layout")
                            .overflow_y_scroll()
                            .child(body),
                    )
                }
                Layout::Wide => {
                    let side = (width - 176.).max(344.);
                    work.child(
                        row(h)
                            .items_start()
                            .child(
                                col()
                                    .w(px(side))
                                    .h_full()
                                    .child(self.toolbar(cx))
                                    .child(self.fitted_board(side, (h - 30.).max(150.), w, cx)),
                            )
                            .child(
                                col()
                                    .h_full()
                                    .w(px(176.))
                                    .bg(rgb(t.panel))
                                    .id("wide-panel")
                                    .overflow_y_scroll()
                                    .child(self.side_panel(cx).flex_shrink_0()),
                            ),
                    )
                }
                Layout::BoardOnly => work.child(self.fitted_board(width, h, w, cx)),
                Layout::Analysis => {
                    let detail = (h - 78. - 28. - 52. - 56. - 30.).max(92.);
                    let body = col()
                        .w_full()
                        .flex_shrink_0()
                        .child(self.toolbar(cx))
                        .child(self.summary(false))
                        .child(self.evaluation())
                        .child(self.forecast(false))
                        .child(self.details(detail, cx))
                        .child(self.settings(false, cx));
                    work.child(
                        col()
                            .flex_1()
                            .min_h_0()
                            .id("analysis-content")
                            .overflow_y_scroll()
                            .child(body),
                    )
                }
                Layout::Studio => {
                    let side = (width * 0.37).clamp(280., 450.);
                    let board = width - side;
                    let content = h - 30.;
                    let graph = (content * 0.28).max(96.);
                    let history = (content - 78. - 28. - graph - 56.).max(112.);
                    let right = col()
                        .flex_shrink_0()
                        .w_full()
                        .child(self.summary(false))
                        .child(self.evaluation())
                        .child(self.graph(graph, cx))
                        .child(self.history(history, cx))
                        .child(self.settings(false, cx));
                    work.child(self.toolbar(cx)).child(
                        row(content)
                            .child(self.fitted_board(board, content, w, cx))
                            .child(
                                col()
                                    .w(px(side))
                                    .h_full()
                                    .border_l_1()
                                    .border_color(rgb(t.rule))
                                    .bg(rgb(t.panel))
                                    .id("studio-analysis")
                                    .overflow_y_scroll()
                                    .child(right),
                            ),
                    )
                }
                Layout::Custom => work.child(self.custom_layout(width, h, w, cx)),
                Layout::Trainer => unreachable!(),
            };
        }
        let mut result = col().flex_1().min_h_0().child(work);
        if wide {
            result = result.child(self.status(cx));
        }
        if actions {
            result = result.child(self.actions(w.scale_factor(), cx));
        }
        if !wide {
            result = result.child(self.status(cx));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::{Layout, balance, board_edge};
    #[test]
    fn score_axis_is_white_relative_and_treats_unknowns_as_missing() {
        assert_eq!(balance("−M12"), Some(0.));
        assert_eq!(balance("+M3"), Some(1.));
        assert_eq!(balance("0,00"), Some(0.5));
        assert!(balance("−0,23").unwrap() < 0.5);
        assert!(balance("+0.2").unwrap() > 0.5);
        assert_eq!(balance(""), None);
        assert_eq!(balance("NaN"), None);
    }
    #[test]
    fn square_board_fits_logical_space_at_fractional_zoom() {
        for dpi in [1., 1.25, 1.5] {
            for (width, h) in [(342., 334.), (344., 350.), (421., 452.), (530., 430.)] {
                let edge = board_edge(width * dpi, h * dpi);
                assert!(edge + 30. <= width * dpi && edge + 22. <= h * dpi);
            }
        }
        assert_eq!(board_edge(342., 334.), 312.);
        assert_eq!(Layout::ALL.len(), 7);
    }
}
