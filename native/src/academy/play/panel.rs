use super::{Control, Help, Level, Range, Setup, Workbench, clock};
use crate::{
    power, preferences, settings,
    theme::{MONO, Theme, scaled as px},
};
use gazchess_i18n::{messages::outcome, tr};
use gazchess_palette::Role;
use gazchess_settings::Task;
use gpui::{prelude::*, *};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

fn text(key: &str) -> &'static str {
    tr(&format!("coach.{key}"))
}
fn col() -> Div {
    div().flex().flex_col().gap(px(6.)).flex_shrink_0().w_full()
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
fn label(caption: impl Into<SharedString>, t: Theme) -> Div {
    div()
        .text_size(px(11.5))
        .text_color(rgb(t.subtle))
        .child(caption.into())
}
fn number(s: impl Into<SharedString>) -> Div {
    div().font_family(MONO).child(s.into())
}

fn button(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    active: bool,
    cx: &mut Context<Workbench>,
    invoke: impl Fn(&mut Workbench, &mut Window, &mut Context<Workbench>) + 'static,
) -> Stateful<Div> {
    let t = preferences::theme(cx);
    let invoke = Rc::new(invoke);
    let click = invoke.clone();
    div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px(px(7.))
        .flex_shrink_0()
        .text_size(px(12.))
        .whitespace_nowrap()
        .rounded(px(3.))
        .bg(rgb(if active {
            t.selected
        } else {
            t.color(Role::Button)
        }))
        .border_1()
        .border_color(rgb(if active { t.accent } else { t.rule }))
        .text_color(rgb(if active { t.accent } else { t.text }))
        .child(title.into())
        .id(id.into())
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
        .active(move |d| d.bg(rgb(t.color(Role::Pressed))))
        .focus_visible(move |d| d.border_2().border_color(rgb(t.color(Role::Focus))))
        .on_click(cx.listener(move |v, _, w, cx| {
            click(v, w, cx);
            cx.notify();
        }))
        .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space")
                && e.keystroke.modifiers == Modifiers::default()
            {
                cx.stop_propagation();
                if !e.is_held {
                    invoke(v, w, cx);
                    cx.notify();
                }
            }
        }))
}

fn edit(
    id: &'static str,
    key: &'static str,
    selected: bool,
    cx: &mut Context<Workbench>,
    f: impl Fn(&mut Setup) + 'static,
) -> Stateful<Div> {
    button(
        format!("coach-{id}"),
        text(key),
        selected,
        cx,
        move |v, _, _| {
            let p = &mut v.academy.play;
            p.error = None;
            f(&mut p.setup);
            if !p.setup.engine && v.academy.error == Some("coach.unavailable") {
                v.academy.error = None;
            }
        },
    )
}

fn stepper(
    id: &'static str,
    value: u32,
    range: (u32, u32),
    step: u32,
    time: bool,
    cx: &mut Context<Workbench>,
    set: fn(&mut Setup, u32),
) -> Div {
    let value_label = if time {
        clock::display(Duration::from_secs(value.into()))
    } else {
        value.to_string()
    };
    let mut line = row();
    for (plus, n) in [(false, step), (false, 1), (true, 1), (true, step)] {
        if plus && n == 1 {
            line = line.child(number(value_label.clone()).min_w(px(60.)).text_center());
        }
        let target = if plus {
            value.saturating_add(n)
        } else {
            value.saturating_sub(n)
        }
        .clamp(range.0, range.1);
        let title = format!("{}{n}", if plus { "+" } else { "−" });
        line = line.child(button(
            format!("coach-{id}-{title}"),
            title,
            false,
            cx,
            move |v, _, _| set(&mut v.academy.play.setup, target),
        ));
    }
    line
}

fn engines(task: Task, cx: &mut Context<Workbench>) -> Stateful<Div> {
    button(
        format!("coach-engines-{}", task.key()),
        power::msg("settings"),
        false,
        cx,
        move |_, w, cx| settings::open_at(w, cx, "engine", task, false),
    )
}

fn probe(cx: &mut App) {
    let id = &preferences::current(cx).engines.opponent.engine;
    if let Some(entry) = power::entries(cx)
        .into_iter()
        .find(|e| &e.id == id && e.ready)
    {
        power::enqueue(cx, power::Action::Probe(entry));
    }
}

impl Workbench {
    fn opponent_setup(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let s = &self.academy.play.setup;
        let mut d = col().child(label(text("opponent"), t)).child(
            row()
                .child(edit("simple", "bot", !s.engine, cx, |s| s.engine = false))
                .child(button("coach-uci", "UCI", s.engine, cx, |v, _, cx| {
                    let p = &mut v.academy.play;
                    p.error = None;
                    p.setup.engine = true;
                    p.setup.custom_strength = None;
                    probe(cx);
                })),
        );
        if !s.engine {
            return d;
        }
        let plan = power::plan(cx, Task::Opponent);
        let profile = power::msg(&preferences::current(cx).engines.opponent.profile);
        let caps = power::hub(cx).caps.get(&plan.id);
        let range = Range::for_engine(caps);
        let checked = caps.is_some();
        let (lo, hi) = range.bounds();
        let value = range.value(s.level, s.custom_strength);
        d = d
            .child(div().child(format!("{} · {profile}", plan.name)))
            .child(
                row()
                    .child(engines(Task::Opponent, cx))
                    .when(!checked, |r| {
                        r.child(button(
                            "coach-probe",
                            text("probe"),
                            false,
                            cx,
                            |_, _, cx| probe(cx),
                        ))
                    }),
            )
            .child(label(text("strength"), t))
            .child(row().children(Level::ALL.map(|level| {
                edit(level.key(), level.key(), level == s.level, cx, move |s| {
                    s.level = level
                })
            })));
        let unit = match range {
            Range::Elo(_, _) => "Elo",
            Range::Skill(_, _) => text("skill"),
            Range::Depth => text("unrated"),
        };
        if value.is_some() || !matches!(range, Range::Depth) {
            let suffix = value.map_or_else(|| text("maximum").to_string(), |n| n.to_string());
            d = d.child(label(format!("{unit} · {lo}–{hi} · {suffix}"), t));
        }
        if s.level == Level::Custom
            && let Some(n) = value
        {
            d = d.child(stepper(
                "level",
                n,
                (lo, hi),
                if matches!(range, Range::Elo(_, _)) {
                    100
                } else {
                    5
                },
                false,
                cx,
                |s, v| s.custom_strength = Some(v),
            ));
        }
        d
    }

    pub(crate) fn play_setup(&self, engine: bool, cx: &mut Context<Self>) -> Div {
        let p = &self.academy.play;
        let s = &p.setup;
        let t = self.theme;
        let mut d = col();
        if engine {
            d = d.child(self.opponent_setup(cx));
        }
        d = d.child(label(text("clock"), t));
        for (group, values) in [
            ("bullet", &[(1, 0), (2, 1)][..]),
            ("blitz", &[(3, 0), (3, 2), (5, 0)][..]),
            ("rapid", &[(10, 0), (15, 10)][..]),
            ("classical", &[(30, 0), (60, 0)][..]),
        ] {
            let mut r = row().child(div().w(px(90.)).child(text(group)));
            for &(mins, inc) in values {
                let control = Control::Preset(mins, inc);
                r = r.child(button(
                    format!("coach-time-{mins}-{inc}"),
                    format!("{mins}+{inc}"),
                    control == s.control,
                    cx,
                    move |v, _, _| v.academy.play.setup.control = control,
                ));
            }
            d = d.child(r);
        }
        d = d.child(
            row()
                .child(edit(
                    "off-clock",
                    "unlimited",
                    s.control == Control::Unlimited,
                    cx,
                    |s| s.control = Control::Unlimited,
                ))
                .child(edit(
                    "custom-clock",
                    "custom",
                    s.control == Control::Custom,
                    cx,
                    |s| s.control = Control::Custom,
                )),
        );
        if s.control == Control::Custom {
            d = d
                .child(label(text("start_time"), t))
                .child(stepper(
                    "initial",
                    s.custom_clock.0,
                    (1, 86400),
                    60,
                    true,
                    cx,
                    |s, n| s.custom_clock.0 = n,
                ))
                .child(label(text("increment"), t))
                .child(stepper(
                    "increment",
                    s.custom_clock.1,
                    (0, 600),
                    10,
                    false,
                    cx,
                    |s, n| s.custom_clock.1 = n,
                ));
        }
        d = d
            .child(
                row()
                    .child(edit("undo", "allow_undo", s.allow_undo, cx, |s| {
                        s.allow_undo = !s.allow_undo
                    }))
                    .when(!engine, |r| {
                        r.child(edit("auto", "auto_flip", s.auto_flip, cx, |s| {
                            s.auto_flip = !s.auto_flip
                        }))
                    }),
            )
            .child(label(text("coach"), t))
            .child(row().children(Help::ALL.map(|level| {
                edit(level.key(), level.key(), level == s.help, cx, move |s| {
                    s.help = level
                })
            })));
        if s.help != Help::Off {
            let review = power::plan(cx, Task::Review);
            d = d.child(row().child(review.name).child(engines(Task::Review, cx)));
        }
        d
    }

    fn coach_panel(&self, cx: &mut Context<Self>) -> Div {
        let p = &self.academy.play;
        let help = p.setup.help;
        let coach = &p.coach;
        let t = self.theme;
        let mut d = col().child(label(
            format!("{} · {}", text("coach"), text(help.key())),
            t,
        ));
        if help == Help::Review {
            if self.game.plies() == 0 {
                return div();
            }
            let i = coach.ply;
            let name = self.game.notation().get(i).cloned().unwrap_or_default();
            let mut steps = row().child(format!("{} {name}", text("position")));
            for (prev, next) in [(true, i.saturating_sub(1)), (false, i + 1)] {
                if next == i || next >= self.game.plies() {
                    continue;
                }
                steps = steps.child(
                    button(
                        format!("coach-review-{next}"),
                        if prev { "←" } else { "→" },
                        false,
                        cx,
                        move |v, _, _| {
                            let c = &mut v.academy.play.coach;
                            c.clear();
                            c.ply = next;
                        },
                    )
                    .w(px(32.)),
                );
            }
            d = d.child(steps);
        }
        if coach.pending() {
            return d.child(tr("engine.thinking"));
        }
        if let Some(err) = coach.error {
            d = d
                .child(div().text_color(rgb(t.warning)).child(text(err)))
                .child(row().child(engines(Task::Review, cx)));
        }
        if let Some(a) = &coach.advice {
            if help == Help::Hint {
                return d.child(text("piece"));
            }
            d = d.child(
                row()
                    .child(text("suggested"))
                    .child(number(a.san.clone()).text_color(rgb(t.accent))),
            );
            if matches!(help, Help::Explain | Help::Review) {
                if !a.score.is_empty() {
                    let title = if a.score.starts_with('+') {
                        "white_edge"
                    } else if a.score.starts_with('−') {
                        "black_edge"
                    } else if a.score == "0,00" {
                        "even"
                    } else {
                        "score"
                    };
                    let score = if gazchess_i18n::language().starts_with("en") {
                        a.score.replace(',', ".")
                    } else {
                        a.score.clone()
                    };
                    d = d.child(row().child(text(title)).child(number(score)));
                }
                if let Some(reason) = a.reason {
                    d = d.child(text(reason));
                }
                d = d
                    .child(label(text("line"), t))
                    .child(number(a.line.join(" ")));
            }
            return d;
        }
        d.child(row().child(button(
            "coach-request",
            text("ask"),
            false,
            cx,
            |v, _, cx| {
                let p = &mut v.academy.play;
                if p.setup.help.enabled(p.finished(), p.turn(&v.game)) {
                    p.coach.request(&v.game, p.setup.help, cx);
                }
            },
        )))
    }

    pub(crate) fn play_panel(&self, cx: &mut Context<Self>) -> Div {
        let p = &self.academy.play;
        let t = self.theme;
        let now = Instant::now();
        let mut d = col();
        if let Some(bot) = &p.opponent {
            d = d.child(label(bot.name.clone(), t));
        }
        if p.clock.limited() {
            let mut clocks = row();
            for white in [true, false] {
                let active = p.active && self.game.white_turn() == white;
                let left = p.clock.left(white, now);
                let low = active && left <= Duration::from_secs(10);
                clocks = clocks.child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(148.))
                        .p(px(7.))
                        .rounded(px(3.))
                        .bg(rgb(if active { t.selected } else { t.panel }))
                        .text_color(rgb(if low { t.warning } else { t.text }))
                        .child(tr(if white { "game.white" } else { "game.black" }))
                        .child(
                            number(clock::display(left))
                                .text_size(px(18.))
                                .line_height(px(24.)),
                        )
                        .when(low, |d| d.child(text("low"))),
                );
            }
            d = d.child(clocks);
        }
        if let Some(result) = p.result() {
            let title = if let Some(reason) = p.reason {
                text(reason).to_owned()
            } else {
                self.game
                    .outcome()
                    .map_or_else(String::new, |s| outcome(&s).to_string())
            };
            d = d.child(
                row()
                    .child(number(result).text_color(rgb(t.accent)))
                    .child(title),
            );
        } else if let Some(error) = p.error {
            d = d
                .when(p.active, |d| {
                    d.child(div().text_color(rgb(t.warning)).child(text(error)))
                })
                .child(row().child(button(
                    "coach-switch",
                    text("fallback"),
                    false,
                    cx,
                    |v, _, cx| {
                        let p = &mut v.academy.play;
                        if p.active {
                            p.fallback(&v.game, Instant::now());
                        } else {
                            p.setup.engine = false;
                            v.start_match(cx);
                        }
                    },
                )));
        } else if p.active && !p.turn(&self.game) {
            d = d.child(tr("trainer.thinking"));
        }
        if p.setup.help.enabled(p.finished(), p.turn(&self.game)) {
            d = d.child(self.coach_panel(cx));
        }
        if p.active {
            if p.confirm {
                d = d.child(text("confirm")).child(
                    row()
                        .child(button(
                            "coach-resign-confirm",
                            text("resign"),
                            false,
                            cx,
                            |v, _, _| v.academy.play.resign(&v.game, Instant::now()),
                        ))
                        .child(button(
                            "coach-resign-cancel",
                            tr("fen.cancel"),
                            false,
                            cx,
                            |v, _, _| v.academy.play.confirm = false,
                        )),
                );
            } else {
                d = d.child(row().child(button(
                    "coach-resign",
                    text("resign"),
                    false,
                    cx,
                    |v, _, _| v.academy.play.confirm = true,
                )));
            }
        }
        d
    }
}
