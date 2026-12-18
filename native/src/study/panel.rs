use super::{
    Kind,
    data::{self, Branch, Totals},
    ready,
    store::{Manager, Operation, SETS, VERSION},
};
use crate::{
    Game, Workbench,
    power::bytes,
    preferences::theme,
    settings::{Settings, catalog::choice},
    theme::scaled as px,
};
use gazchess_i18n::tr;
use gazchess_palette::Role;
use gpui::{prelude::*, *};
use std::sync::atomic::Ordering;

fn msg(key: &str) -> &'static str {
    tr(&format!("study.{key}"))
}
fn col() -> Div {
    div().flex().flex_col().w_full().gap(px(6.)).flex_shrink_0()
}
fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(5.))
}
fn small(s: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(11.))
        .text_color(rgb(theme(cx).subtle))
        .child(s.into())
}
fn side(white: bool) -> &'static str {
    msg(if white { "white" } else { "black" })
}

fn warning(cx: &App) -> Option<Div> {
    let manager = cx.global::<Manager>();
    let key = if manager.unsaved {
        "unsaved"
    } else if manager.read_only && ready(cx) {
        "read_only"
    } else {
        return None;
    };
    Some(div().text_color(rgb(theme(cx).warning)).child(msg(key)))
}

pub(crate) fn components(cx: &mut Context<Settings>) -> Div {
    let manager = cx.global::<Manager>();
    let busy = manager.running.is_some();
    let pending = manager.confirm;
    let note = manager.note;
    let states = manager.library.as_ref().map(|lib| {
        std::array::from_fn::<_, 3, _>(|i| {
            lib.installed[i]
                .as_ref()
                .map(Option::is_some)
                .map_err(|_| ())
        })
    });
    let t = theme(cx);
    let mut block = col()
        .border_t_1()
        .border_color(rgb(t.rule))
        .pt(px(6.))
        .child(msg("sets"))
        .child(small(
            format!("{} · GazChess · AGPL-3.0-only", msg("source")),
            cx,
        ))
        .children(warning(cx));
    if busy {
        let mut activity = row().child(msg("loading"));
        if ready(cx) {
            activity = activity.child(
                choice("study-stop", false, cx, |_, _, cx| {
                    if let Some(stop) = &cx.global::<Manager>().running {
                        stop.store(true, Ordering::Release);
                    }
                })
                .child(tr("fen.cancel")),
            );
        }
        return block.child(activity);
    }
    if let Some(key) = note {
        block = block.child(
            div()
                .text_color(rgb(if key == "done" { t.accent } else { t.warning }))
                .child(msg(key)),
        );
    }
    if let Some(op) = pending {
        let (key, index) = match op {
            Operation::Install(i) => ("install", i),
            Operation::Remove(i) => ("remove", i),
            Operation::Verify => unreachable!(),
        };
        return block.child(
            row()
                .child(format!(
                    "{} {} v{}?",
                    tr(&format!("power.{key}")),
                    msg(SETS[index].id),
                    VERSION
                ))
                .child(
                    choice("study-confirm", true, cx, move |_, _, cx| {
                        cx.global_mut::<Manager>().change(op)
                    })
                    .child(msg("confirm")),
                )
                .child(
                    choice("study-dismiss", false, cx, |_, _, cx| {
                        cx.global_mut::<Manager>().confirm = None
                    })
                    .child(tr("fen.cancel")),
                ),
        );
    }
    if let Some(states) = states {
        for (i, set) in SETS.iter().enumerate() {
            let state = states[i];
            let mut line = row()
                .child(format!("{} · v{}", msg(set.id), VERSION))
                .child(small(
                    bytes(set.content.replace("\r\n", "\n").len() as u64),
                    cx,
                ));
            if state != Ok(true) {
                line = line.child(
                    choice(format!("study-add-{i}"), false, cx, move |_, _, cx| {
                        cx.global_mut::<Manager>().confirm = Some(Operation::Install(i));
                    })
                    .child(if state.is_err() {
                        msg("repair")
                    } else {
                        tr("power.install")
                    }),
                );
            }
            if state != Ok(false) {
                line = line.child(
                    choice(format!("study-remove-{i}"), false, cx, move |_, _, cx| {
                        cx.global_mut::<Manager>().confirm = Some(Operation::Remove(i));
                    })
                    .child(tr("power.remove")),
                );
            }
            block = block.child(line).child(small(
                format!("SHA-256 · {} {}", &set.sha[..32], &set.sha[32..]),
                cx,
            ));
        }
    }
    block.child(
        row().child(
            choice("study-check", false, cx, |_, _, cx| {
                cx.global_mut::<Manager>().change(Operation::Verify)
            })
            .child(msg("verify")),
        ),
    )
}

fn action(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &mut Context<Workbench>,
    run: impl Fn(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> Stateful<Div> {
    let t = theme(cx);
    let run = std::rc::Rc::new(run);
    let click = run.clone();
    div()
        .flex()
        .items_center()
        .justify_center()
        .min_h(px(27.))
        .px(px(7.))
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if selected { t.accent } else { t.rule }))
        .bg(rgb(if selected { t.selected } else { t.chrome }))
        .child(label.into())
        .id(id.into())
        .cursor_pointer()
        .focusable()
        .tab_stop(true)
        .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
        .focus_visible(move |d| d.border_color(rgb(t.color(Role::Focus))))
        .on_click(cx.listener(move |s, _, _, cx| {
            click(s, cx);
            cx.notify();
        }))
        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                if !e.is_held {
                    run(s, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
        }))
}

fn start(s: &mut Workbench, kind: Kind, index: usize, cx: &mut Context<Workbench>) {
    let study = &mut s.academy.study;
    study.cursor[kind as usize] = index;
    if let Some(start) = study.begin(kind, cx) {
        s.start_study(start, cx);
    }
}

impl Workbench {
    pub(crate) fn study_panel(&self, kind: Kind, cx: &mut Context<Self>) -> Div {
        let manager = cx.global::<Manager>();
        let Some(lib) = manager.library.as_deref() else {
            return col().child(msg(manager.note.unwrap_or("loading")));
        };
        let a = &self.academy.study;
        if a.active != Some(kind) {
            return col().child(action(
                "study-start",
                tr("academy.study"),
                true,
                cx,
                move |s, cx| start(s, kind, 0, cx),
            ));
        }
        let i = kind as usize;
        let has_extra = matches!(lib.installed[i], Ok(Some(_)));
        let personal = kind == Kind::Puzzle && !lib.personal.puzzles.is_empty();
        let extra = a.extra[i] && has_extra;
        let set = a.pack(kind, lib);
        let count = match kind {
            Kind::Puzzle => set.puzzles.len(),
            Kind::Endgame => set.endings.len(),
            Kind::Opening => 0,
        };
        let mut d = col().children(warning(cx));
        if kind == Kind::Puzzle {
            let skipped = crate::library::skipped_puzzles(cx);
            if skipped > 0 {
                d = d.child(div().text_color(rgb(self.theme.warning)).child(format!(
                    "{} · {} ({skipped})",
                    msg("personal"),
                    tr("library.invalid")
                )));
            }
        }
        if has_extra || personal {
            let mut line = row();
            for more in [false, true] {
                if more && !has_extra {
                    continue;
                }
                let id = if more { SETS[i].id } else { "core" };
                line = line.child(action(
                    format!("study-set-{id}"),
                    msg(id),
                    more == extra && !(personal && a.personal),
                    cx,
                    move |s, cx| {
                        let a = &mut s.academy.study;
                        a.extra[i] = more;
                        if kind == Kind::Puzzle {
                            a.personal = false;
                        }
                        if kind != Kind::Opening {
                            start(s, kind, 0, cx);
                        }
                    },
                ));
            }
            if personal {
                line = line.child(action(
                    "study-personal",
                    msg("personal"),
                    a.personal,
                    cx,
                    |s, cx| {
                        s.academy.study.personal = true;
                        start(s, Kind::Puzzle, 0, cx);
                    },
                ));
            }
            d = d.child(line);
        } else {
            d = d.child(small(msg("get_sets"), cx));
        }
        if let Some(status) = a.status {
            let color = if matches!(
                status,
                "incorrect" | "deviation" | "failed" | "limit" | "read_only" | "unsaved"
            ) {
                self.theme.warning
            } else {
                self.theme.accent
            };
            let text = if status == "read_only" {
                tr("commands.unavailable")
            } else {
                msg(status)
            };
            d = d.child(div().text_color(rgb(color)).child(text));
        }
        if kind == Kind::Opening {
            return d.child(self.openings(cx));
        }
        if count == 0 {
            return d.child(tr("academy.empty"));
        }
        let index = a.cursor[i] % count;
        if let Some(p) = &a.puzzle
            && p.task == "personal"
        {
            let id = p.id.strip_prefix("review-").unwrap_or(&p.id);
            d = d.child(format!("{} · #{id} · {}", msg("personal"), side(a.white)));
        } else if let Some(p) = &a.puzzle {
            d = d.child(format!(
                "{} · {} · {}",
                msg(&p.task),
                p.rating,
                side(a.white)
            ));
        } else if let Some(e) = &a.ending {
            d = d
                .child(format!("{} · {}", msg(&e.name), side(a.white)))
                .child(msg(if e.win { "win" } else { "draw" }));
        }
        d = d.child(
            row()
                .child(format!("{}/{}", index + 1, count))
                .child(action(
                    "study-prev",
                    msg("prev"),
                    false,
                    cx,
                    move |s, cx| start(s, kind, (index + count - 1) % count, cx),
                ))
                .child(action(
                    "study-again",
                    msg("again"),
                    false,
                    cx,
                    move |s, cx| start(s, kind, index, cx),
                ))
                .child(action(
                    "study-next",
                    msg("next"),
                    a.finished,
                    cx,
                    move |s, cx| start(s, kind, (index + 1) % count, cx),
                )),
        );
        if kind == Kind::Puzzle {
            d = d.child(self.puzzle(cx));
        }
        d
    }
}
impl Workbench {
    fn puzzle(&self, cx: &mut Context<Self>) -> Div {
        let a = &self.academy.study;
        let progress = &cx.global::<Manager>().progress;
        let lib = cx.global::<Manager>().library.as_deref().unwrap();
        let mistakes = a
            .pack(Kind::Puzzle, lib)
            .puzzles
            .iter()
            .enumerate()
            .filter_map(|(i, p)| progress.mistakes.contains(&p.id).then_some(i))
            .collect::<Vec<_>>();
        let mut d = col().child(format!(
            "{} {} · {} {}",
            msg("rating"),
            progress.rating,
            msg("streak"),
            progress.streak
        ));
        let history = progress.history.len();
        let mut buttons = row();
        if let Some(&next) = mistakes
            .iter()
            .find(|&&i| i > a.cursor[0])
            .or_else(|| mistakes.first())
        {
            buttons = buttons.child(action(
                "study-errors",
                format!("{} · {}", msg("errors"), mistakes.len()),
                false,
                cx,
                move |s, cx| start(s, Kind::Puzzle, next, cx),
            ));
        }
        if history > 0 {
            buttons = buttons.child(action(
                "study-history",
                format!("{} · {history}", msg("history")),
                a.history.is_some(),
                cx,
                |s, _| {
                    let h = &mut s.academy.study.history;
                    *h = h.is_none().then_some(0);
                },
            ));
        }
        if a.attempted {
            buttons = buttons.child(action(
                "study-reveal",
                msg("solution"),
                a.reveal,
                cx,
                |s, cx| {
                    let a = &mut s.academy.study;
                    if !a.finished && !a.reveal {
                        a.grade(false, cx);
                    }
                    a.reveal = !a.reveal;
                },
            ));
        }
        d = d.child(buttons);
        if a.reveal
            && let Some(puzzle) = &a.puzzle
        {
            for path in &puzzle.lines {
                let mut g = Game::from_fen(&puzzle.fen).unwrap();
                for m in path.split_ascii_whitespace() {
                    g.record_notation(m);
                }
                d = d.child(g.notation().join(" "));
            }
        }
        if let Some(offset) = a.history {
            let manager = cx.global::<Manager>();
            let lib = manager.library.as_deref().unwrap();
            for h in manager.progress.history.iter().rev().skip(offset).take(6) {
                let label = [&lib.core, &lib.personal]
                    .into_iter()
                    .chain(lib.installed[0].as_ref().ok().and_then(Option::as_ref))
                    .flat_map(|pack| &pack.puzzles)
                    .find(|p| p.id == h.id)
                    .map(|p| msg(&p.task))
                    .unwrap_or(&h.id);
                let date = time::OffsetDateTime::from_unix_timestamp(h.at)
                    .map(|t| t.date().to_string())
                    .unwrap_or_default();
                d = d.child(small(
                    format!(
                        "{} {date} · {label} · {}",
                        if h.solved { "✓" } else { "×" },
                        h.rating
                    ),
                    cx,
                ));
            }
            let mut paging = row();
            for (id, new) in [
                ("prev", offset.checked_sub(6)),
                ("next", (offset + 6 < history).then_some(offset + 6)),
            ] {
                if let Some(i) = new {
                    paging = paging.child(action(
                        format!("study-log-{id}"),
                        msg(id),
                        false,
                        cx,
                        move |s, _| s.academy.study.history = Some(i),
                    ));
                }
            }
            d = d.child(paging);
        }
        d
    }

    fn explore(&mut self, game: Game, white: bool, cx: &mut Context<Self>) {
        let start = self.academy.study.explore(game, white);
        self.start_study(start, cx);
    }

    fn openings(&self, cx: &mut Context<Self>) -> Div {
        let a = &self.academy.study;
        if let Some(b) = &a.branch {
            let mut d = col().child(format!(
                "{} · {} · {}/{}",
                tr("academy.train"),
                side(b.white),
                self.game.plies(),
                b.moves.len()
            ));
            let mut line = row().child(action(
                "study-explore",
                tr("academy.study"),
                false,
                cx,
                |s, cx| {
                    s.explore(s.game.clone(), s.academy.study.white, cx);
                },
            ));
            for (label, offset) in [("again", Some(0)), ("resume", a.deviation)] {
                if let Some(offset) = offset {
                    line = line.child(action(
                        format!("study-{label}"),
                        msg(label),
                        false,
                        cx,
                        move |s, cx| {
                            let a = &mut s.academy.study;
                            if let Some(b) = a.branch.clone()
                                && let Some(start) = a.practice(b, offset)
                            {
                                s.start_study(start, cx);
                            }
                        },
                    ));
                }
            }
            if a.status == Some("deviation")
                && let Some(pos) = a.deviation
            {
                let mut game = self.game.clone();
                if let Some(san) = game.record_notation(&b.moves[pos]) {
                    d = d.child(format!("{} {san}", msg("expected")));
                }
            }
            return d.child(line);
        }
        let mut sides = row().child(tr("academy.side"));
        for white in [true, false] {
            sides = sides.child(action(
                format!("study-color-{white}"),
                side(white),
                a.white == white,
                cx,
                move |s, cx| s.explore(s.game.clone(), white, cx),
            ));
        }
        let mut d = col().child(sides);
        if self.game.plies() > 0 {
            d = d.child(
                row()
                    .child(action("study-back", msg("back"), false, cx, |s, cx| {
                        let mut g = s.game.clone();
                        if g.undo() {
                            s.explore(g, s.academy.study.white, cx);
                        }
                    }))
                    .child(action("study-root", msg("reset"), false, cx, |s, cx| {
                        s.explore(Game::default(), s.academy.study.white, cx)
                    }))
                    .child(action("study-save", msg("save"), true, cx, |s, cx| {
                        let a = &mut s.academy.study;
                        let branch = Branch::from_game(&s.game, a.white);
                        let list = &cx.global::<Manager>().progress.repertoire;
                        a.remove = false;
                        if let Some(i) = list.iter().position(|b| *b == branch) {
                            a.selected = i;
                            a.status = Some("duplicate");
                        } else if branch.moves.len() > 256 || list.len() >= 128 {
                            a.status = Some("limit");
                        } else if !branch.white && branch.moves.len() == 1 {
                            a.status = Some("need_black");
                        } else {
                            a.selected = list.len();
                            a.status = cx
                                .global_mut::<Manager>()
                                .edit_repertoire(|p| p.repertoire.push(branch))
                                .err();
                        }
                    })),
            );
        }
        d.child(self.explorer(cx)).child(self.repertoire(cx))
    }

    fn explorer(&self, cx: &mut Context<Self>) -> Div {
        let a = &self.academy.study;
        let lib = cx.global::<Manager>().library.as_deref().unwrap();
        let book = &a.pack(Kind::Opening, lib).book;
        let prefix = self.game.uci_line().join(" ");
        let mut d = col().child(small(msg("sample"), cx));
        if let Some((eco, name)) = data::opening(&prefix) {
            d = d.child(format!("{eco} · {}", msg(name)));
        }
        let Some(node) = book.get(&prefix) else {
            return d.child(msg("empty"));
        };
        let totals = node.totals;
        let children = node.children.clone();
        let mut lines = children.into_iter().collect::<Vec<_>>();
        lines.sort_by_key(|(_, (_, counts))| std::cmp::Reverse(counts.count()));
        d = d
            .child(format!(
                "{} {} · {} {}",
                msg("games"),
                totals.count(),
                msg("incomplete"),
                totals.incomplete
            ))
            .child(small(msg("shares"), cx))
            .child(shares(totals));
        for (uci, (san, counts)) in lines {
            let button = action(format!("study-move-{uci}"), san, false, cx, move |s, cx| {
                let mut game = s.game.clone();
                if game.record_notation(&uci).is_some() {
                    s.explore(game, s.academy.study.white, cx);
                }
            });
            d = d.child(row().child(button).child(small(
                format!(
                    "{} · {}* · {}",
                    counts.count(),
                    counts.incomplete,
                    shares(counts)
                ),
                cx,
            )));
        }
        d
    }

    fn repertoire(&self, cx: &mut Context<Self>) -> Div {
        let a = &self.academy.study;
        let manager = cx.global::<Manager>();
        let write_status = manager.repertoire_status();
        let n = manager.progress.repertoire.len();
        let mut d = col()
            .border_t_1()
            .border_color(rgb(self.theme.rule))
            .pt(px(6.))
            .child(msg("repertoire"));
        match write_status {
            Some("unsaved") => {
                d = d.child(action(
                    "study-retry-save",
                    msg("save"),
                    true,
                    cx,
                    |s, cx| {
                        s.academy.study.status =
                            cx.global_mut::<Manager>().edit_repertoire(|_| {}).err();
                    },
                ));
            }
            Some("loading") => d = d.child(small(tr("layout_editor.saving"), cx)),
            Some("saved") => d = d.child(small(tr("library.saved"), cx)),
            _ => {}
        }
        if n == 0 {
            return d.child(small(msg("new_branch"), cx));
        }
        let index = a.selected % n;
        let b = &cx.global::<Manager>().progress.repertoire[index];
        let white = b.white;
        let notation = b.notation.clone();
        let mut line = row().child(format!("{}/{} · {}", index + 1, n, side(white)));
        if n > 1 {
            for (label, next) in [("prev", (index + n - 1) % n), ("next", (index + 1) % n)] {
                line = line.child(action(
                    format!("study-branch-{label}"),
                    msg(label),
                    false,
                    cx,
                    move |s, _| {
                        s.academy.study.selected = next;
                        s.academy.study.remove = false;
                    },
                ));
            }
        }
        d = d.child(line).child(notation);
        if a.remove {
            return d.child(
                row()
                    .child(msg("delete"))
                    .child(action(
                        "study-delete",
                        msg("confirm"),
                        true,
                        cx,
                        move |s, cx| {
                            let result = cx.global_mut::<Manager>().edit_repertoire(|p| {
                                p.repertoire.remove(index);
                            });
                            s.academy.study.remove = false;
                            s.academy.study.selected = index.min(n.saturating_sub(2));
                            s.academy.study.status = result.err();
                        },
                    ))
                    .child(action(
                        "study-cancel",
                        tr("fen.cancel"),
                        false,
                        cx,
                        |s, _| s.academy.study.remove = false,
                    )),
            );
        }
        let mut line = row();
        for train in [false, true] {
            let label = if train {
                "academy.train"
            } else {
                "academy.study"
            };
            line = line.child(action(
                format!("study-branch-{train}"),
                tr(label),
                train,
                cx,
                move |s, cx| {
                    let Some(b) = cx
                        .global::<Manager>()
                        .progress
                        .repertoire
                        .get(index)
                        .cloned()
                    else {
                        return;
                    };
                    if train {
                        if let Some(start) = s.academy.study.practice(b, 0) {
                            s.start_study(start, cx);
                        }
                    } else if let Some(game) = data::game_from(&b.moves) {
                        s.explore(game, b.white, cx);
                    }
                },
            ));
        }
        d.child(line.child(action(
            "study-remove",
            tr("power.remove"),
            false,
            cx,
            |s, _| s.academy.study.remove = true,
        )))
    }
}

fn shares(t: Totals) -> String {
    match t.percentages() {
        Some([w, d, b]) => format!("{w:.1}% / {d:.1}% / {b:.1}%"),
        None => msg("empty").to_owned(),
    }
}
