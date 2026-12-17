use super::{Category, Profile, Report, Review, Task, report::Decision};
use crate::{
    Game,
    library::{Library, button},
    power, preferences, settings,
    theme::{MONO, Theme, scaled as px},
};
use gazchess_i18n::{language, tr};
use gpui::{prelude::*, *};

pub(super) const PAGE: usize = 6;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Errors,
    Category(bool, Category),
}

impl Filter {
    fn accepts(self, row: &Decision) -> bool {
        match self {
            Self::All => true,
            Self::Errors => row.mistake(),
            Self::Category(white, kind) => {
                row.white == white && row.grade.is_some_and(|g| g.kind == kind)
            }
        }
    }
}

fn text(key: &str) -> &'static str {
    tr(&format!("review.{key}"))
}
fn number(s: String) -> String {
    if language().starts_with("en") {
        s.replace(',', ".")
    } else {
        s
    }
}
fn hundredths(n: u16) -> String {
    number(format!("{},{:02}", n / 100, n % 100))
}
fn side(white: bool) -> &'static str {
    tr(if white { "game.white" } else { "game.black" })
}
fn col() -> Div {
    div().flex().flex_col().gap(px(5.)).flex_shrink_0().w_full()
}
fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .flex_wrap()
        .flex_shrink_0()
}
fn small(s: impl Into<SharedString>, t: Theme) -> Div {
    div()
        .text_color(rgb(t.subtle))
        .text_size(px(11.5))
        .child(s.into())
}
fn mono(s: impl Into<SharedString>) -> Div {
    div().font_family(MONO).child(s.into())
}
fn section(t: Theme) -> Div {
    col().pt(px(7.)).border_t_1().border_color(rgb(t.rule))
}

fn profile(p: &Profile) -> String {
    let limit = p.depth.map_or_else(
        || format!("{} {}", p.ms, power::msg("ms")),
        |d| format!("{} {d}", power::msg("depth")),
    );
    format!("{} · {} · {limit}", p.name, power::msg(&p.profile))
}

fn summary(label: &str, values: [String; 2]) -> Div {
    row()
        .child(div().flex_1().child(label.to_owned()))
        .children(values.map(|s| mono(s).text_center().w(px(71.))))
}

fn san(fen: &str, line: impl IntoIterator<Item = String>) -> String {
    let Ok(mut game) = Game::from_fen(fen) else {
        return String::new();
    };
    line.into_iter()
        .take(8)
        .map_while(|m| game.record_notation(&m))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Review {
    fn filtered(&self) -> Vec<usize> {
        self.report
            .iter()
            .flat_map(|r| r.rows.iter().enumerate())
            .filter_map(|(i, row)| self.filter.accepts(row).then_some(i))
            .collect()
    }
    fn overview(&self, r: &Report, t: Theme, cx: &mut Context<Library>) -> Div {
        let s = r.stats.each_ref();
        let stats = s.map(|a| {
            a.accuracy()
                .map_or_else(|| "—".to_owned(), |n| format!("{}%", hundredths(n)))
        });
        let mut d = section(t)
            .child(summary("", [side(true).into(), side(false).into()]))
            .child(summary(text("accuracy"), stats).text_color(rgb(t.accent)))
            .child(summary(
                text("rated"),
                s.map(|a| format!("{}/{}", a.evaluated, a.total)),
            ));
        if s.iter().any(|a| a.evaluated == 0) {
            d = d.child(small(text("no_rating"), t));
        }
        for kind in Category::ALL {
            let mut line = row().child(div().flex_1().child(tr(kind.key())));
            for (i, stats) in s.iter().enumerate() {
                let n = stats.counts[kind as usize];
                let filter = Filter::Category(i == 0, kind);
                if n > 0 {
                    line = line.child(
                        button(
                            format!("review-{}-{i}", kind.key()),
                            n.to_string(),
                            self.filter == filter,
                            cx,
                            move |v, _, cx| v.review_filter(filter, cx),
                        )
                        .w(px(71.)),
                    );
                } else {
                    line = line.child(mono("0").text_center().text_color(rgb(t.subtle)).w(px(71.)));
                }
            }
            d = d.child(line);
        }
        d
    }
    fn moves(&self, r: &Report, t: Theme, cx: &mut Context<Library>) -> Div {
        let indices = self.filtered();
        let pages = indices.len().div_ceil(PAGE).max(1);
        let page = self.page.min(pages - 1);
        let mut toolbar = row().child(button(
            "review-all",
            text("moves"),
            self.filter == Filter::All,
            cx,
            |v, _, cx| v.review_filter(Filter::All, cx),
        ));
        if r.rows.iter().any(Decision::mistake) {
            toolbar = toolbar.child(button(
                "review-errors",
                text("mistakes"),
                self.filter == Filter::Errors,
                cx,
                |v, _, cx| v.review_filter(Filter::Errors, cx),
            ));
        }
        if pages > 1 {
            let mut paging = row();
            for (sign, dest) in [
                ("←", page.saturating_sub(1)),
                ("→", (page + 1).min(pages - 1)),
            ] {
                if sign == "→" {
                    paging = paging.child(mono(format!("{} / {pages}", page + 1)));
                }
                if page != dest {
                    let i = indices[dest * PAGE];
                    paging = paging.child(
                        button(
                            format!("review-page-{sign}"),
                            sign,
                            false,
                            cx,
                            move |v, _, cx| {
                                v.review.page = dest;
                                v.show_review_move(i, cx);
                            },
                        )
                        .w(px(38.)),
                    );
                }
            }
            toolbar = toolbar.child(paging);
        }
        let mut moves = row();
        for &i in indices.iter().skip(page * PAGE).take(PAGE) {
            let data = &r.rows[i];
            let number = data.fen.split_ascii_whitespace().next_back().unwrap_or("");
            let sep = if data.white { "." } else { "…" };
            let flag = if data.mistake() { " !" } else { "" };
            moves = moves.child(button(
                format!("review-move-{i}"),
                format!("{number}{sep}{}{flag}", data.san),
                i == self.selected,
                cx,
                move |v, _, cx| v.show_review_move(i, cx),
            ));
        }
        section(t).child(toolbar).child(moves)
    }
    fn details(&self, r: &Report, i: usize, t: Theme, cx: &mut Context<Library>) -> Div {
        let Some(data) = r.rows.get(i) else {
            return div();
        };
        let pre = &r.data.samples[i];
        let post = &r.data.samples[i + 1];
        let title = if let Some(g) = data.grade {
            tr(g.kind.key())
        } else {
            "—"
        };
        let mut d = section(t).child(
            row()
                .child(side(data.white))
                .child(mono(data.san.clone()))
                .child(
                    div()
                        .text_color(rgb(if data.mistake() { t.warning } else { t.accent }))
                        .child(title),
                ),
        );
        if let Some(grade) = data.grade {
            let eval = [pre, post].map(|s| number(s.score.unwrap().for_mover(data.white).text()));
            d = d
                .child(row().child(text("change")).child(mono(eval.join(" → "))))
                .child(
                    row()
                        .child(text("loss"))
                        .child(mono(hundredths(grade.loss))),
                )
                .child(small(
                    text(if data.forced {
                        "forced"
                    } else {
                        grade.kind.threshold()
                    }),
                    t,
                ));
        } else {
            d = d.child(small(text("missing"), t));
        }
        let played =
            std::iter::once(r.data.played[i].clone()).chain(post.continuation().iter().cloned());
        d = d
            .child(small(text("played"), t))
            .child(mono(san(&data.fen, played)))
            .child(small(text("alternative"), t))
            .child(mono(san(&data.fen, pre.continuation().iter().cloned())));
        let node = r.data.nodes[i];
        let mut controls = row()
            .child(button(
                "review-before",
                text("before"),
                false,
                cx,
                move |v, _, cx| v.show_review_move(i, cx),
            ))
            .child(button(
                "review-train",
                text("train"),
                false,
                cx,
                move |v, w, cx| v.review_train(node, w, cx),
            ));
        if data.mistake() {
            controls = controls.child(button(
                "review-puzzle",
                text("puzzle"),
                false,
                cx,
                move |v, _, cx| {
                    if let Some((id, fen, solution)) =
                        v.review.report.as_ref().and_then(|r| r.puzzle(i))
                    {
                        v.review_puzzle(id, fen, solution, cx);
                    }
                },
            ));
        }
        d.child(controls)
    }
}

impl Library {
    fn show_review_move(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(&node) = self.review.line_nodes().get(i) {
            self.review.selected = i;
            self.review_jump(node, cx);
        }
    }
    fn review_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.review.filter = filter;
        self.review.page = 0;
        if let Some(&index) = self.review.filtered().first() {
            self.show_review_move(index, cx);
        }
    }
    pub(crate) fn review_panel(&self, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let review = &self.review;
        let same_line = review.report.as_ref().is_none_or(|r| {
            let (game, nodes) = self.review_line();
            r.data.matches(&game, &nodes)
        });
        let mut d = col()
            .text_size(px(12.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(text("title")));
        if review.busy() {
            d = d.child(row().child(button(
                "review-cancel",
                power::msg("cancel"),
                false,
                cx,
                |v, _, _| v.review.cancel(),
            )));
        } else {
            let plan = power::plan(cx, Task::Review);
            let current = Profile::from_plan(&plan, cx);
            let label = if let Some(report) = &review.report {
                if same_line && report.data.profile == current && !report.data.complete() {
                    "resume"
                } else if same_line && report.data.profile == current {
                    "again"
                } else {
                    d = d.child(small(text("changed"), t));
                    "analyze"
                }
            } else {
                "analyze"
            };
            d = d.child(small(profile(&current), t)).child(
                row()
                    .child(button("review-start", text(label), true, cx, |v, _, cx| {
                        v.review_start(cx)
                    }))
                    .child(button(
                        "review-engine",
                        power::msg("settings"),
                        false,
                        cx,
                        |_, w, cx| settings::open_at(w, cx, "engine", Task::Review, false),
                    )),
            );
        }
        if let Some(err) = review.error {
            d = d.child(div().text_color(rgb(t.warning)).child(text(err)));
        }
        let Some(r) = &review.report else {
            return d;
        };
        if !same_line && let Some(&node) = r.data.nodes.last() {
            return d.child(row().child(button(
                "review-return",
                text("show_report"),
                false,
                cx,
                move |v, _, cx| v.review_jump(node, cx),
            )));
        }
        let total = r.data.nodes.len();
        let n = r.data.samples.len();
        let state = if review.busy() {
            "running"
        } else if n < total {
            "partial"
        } else {
            "complete"
        };
        d = d.child(
            section(t)
                .child(
                    row()
                        .justify_between()
                        .child(text(state))
                        .child(mono(format!("{n} / {total}"))),
                )
                .child(
                    div().w_full().h(px(4.)).bg(rgb(t.rule)).child(
                        div()
                            .h_full()
                            .bg(rgb(t.accent))
                            .w(relative(n as f32 / total as f32)),
                    ),
                )
                .child(small(
                    format!(
                        "{} · {} {}",
                        profile(&r.data.profile),
                        text("method"),
                        r.data.method
                    ),
                    t,
                )),
        );
        if r.rows.is_empty() {
            return d;
        }
        d.child(review.overview(r, t, cx))
            .child(review.moves(r, t, cx))
            .child(review.details(r, review.selected, t, cx))
    }
}
