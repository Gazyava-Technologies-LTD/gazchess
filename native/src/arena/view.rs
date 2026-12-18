use super::*;
fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.))
        .flex_wrap()
        .flex_shrink_0()
}
fn col() -> Div {
    div().flex().flex_col().gap(px(8.)).flex_shrink_0()
}
fn card(t: Theme, title: impl Into<SharedString>) -> Div {
    col()
        .bg(rgb(t.panel))
        .border_1()
        .border_color(rgb(t.rule))
        .rounded(px(5.))
        .p(px(12.))
        .child(
            div()
                .text_color(rgb(t.accent))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
}
fn button(
    cx: &Context<Arena>,
    id: impl Into<SharedString>,
    caption: impl Into<SharedString>,
    selected: bool,
    click: impl Fn(&mut Arena, &mut Window, &mut Context<Arena>) + 'static,
) -> Stateful<Div> {
    let t = preferences::theme(cx);
    div()
        .id(id.into())
        .px(px(8.))
        .py(px(4.))
        .rounded(px(3.))
        .border_1()
        .flex_shrink_0()
        .border_color(rgb(if selected { t.accent } else { t.rule }))
        .bg(rgb(if selected { t.selected } else { t.editor }))
        .cursor_pointer()
        .hover(move |d| d.bg(rgb(t.selected)))
        .child(caption.into())
        .on_click(cx.listener(move |v, _, w, cx| {
            click(v, w, cx);
            cx.notify()
        }))
}
fn step(
    cx: &Context<Arena>,
    key: &'static str,
    value: impl ToString,
    change: impl Fn(&mut Arena, bool) + Copy + 'static,
) -> Div {
    row()
        .child(button(
            cx,
            format!("{key}-"),
            "−",
            false,
            move |v, _, _| change(v, false),
        ))
        .child(value.to_string())
        .child(button(cx, format!("{key}+"), "+", false, move |v, _, _| {
            change(v, true)
        }))
}
fn time(c: [u32; 2]) -> String {
    format!("{}:{:02} +{}", c[0] / 60, c[0] % 60, c[1])
}
fn duration(s: u64) -> String {
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
fn alter(current: u32, up: bool, delta: u32, min: u32, max: u32) -> u32 {
    if up {
        current.saturating_add(delta)
    } else {
        current.saturating_sub(delta)
    }
    .clamp(min, max)
}
impl Arena {
    fn setup(&self, cx: &Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let s = state(cx);
        let m = &power::hub(cx).machine;
        let (threads, hash, lanes) = self.resources(cx);
        let mut hardware = card(t, msg("hardware"))
            .child(format!(
                "{} · {}T · {} · {}",
                m.cpu,
                m.cores,
                power::bytes(m.ram),
                s.stats.cpu
            ))
            .child(s.stats.gpu.clone());
        let mut profiles = row();
        for (i, key) in [
            power::msg("eco"),
            power::msg("balanced"),
            power::msg("performance"),
            msg("science"),
            power::msg("custom"),
        ]
        .iter()
        .enumerate()
        {
            profiles = profiles.child(button(
                cx,
                format!("profile{i}"),
                *key,
                self.profile == i,
                move |v, _, _| v.profile = i,
            ))
        }
        hardware = hardware.child(profiles);
        let mut resources = row().child(msg("threads"));
        if self.profile == 4 {
            resources = resources
                .child(step(cx, "cpu", threads, |v, up| {
                    v.threads = alter(v.threads, up, 1, 1, 128)
                }))
                .child("Hash · MiB")
                .child(step(cx, "hash", hash, |v, up| {
                    v.hash = if up {
                        (v.hash * 2).min(16384)
                    } else {
                        (v.hash / 2).max(8)
                    }
                }))
                .child(msg("lanes"))
                .child(step(cx, "lanes", lanes, |v, up| {
                    v.lanes = alter(v.lanes as u32, up, 1, 1, 32) as usize
                }))
                .child("Lc0 GPU · MinibatchSize")
                .child(step(
                    cx,
                    "gpu-batch",
                    [msg("automatic"), "8", "16", "32", "64", "128", "256"][self.batch],
                    |v, up| v.batch = alter(v.batch as u32, up, 1, 0, 6) as usize,
                ));
        } else {
            resources = resources.child(format!(
                "{threads} · Hash {hash} MiB · {} {lanes}",
                msg("lanes")
            ))
        }
        hardware = hardware
            .child(resources)
            .child(div().text_color(rgb(t.subtle)).child(msg("seat_hint")));
        let entries = power::entries(cx);
        if let Some(id) = &s.stats.backend
            && cfg!(windows)
            && !entries.iter().any(|e| &e.id == id && e.ready)
        {
            let id = id.clone();
            hardware = hardware.child(button(
                cx,
                "smart",
                format!(
                    "{} · {id}",
                    if s.installing.is_some() {
                        msg("loading")
                    } else {
                        msg("smart")
                    }
                ),
                false,
                move |_, _, cx| {
                    if state(cx).installing.is_none() {
                        cx.global_mut::<State>().installing = Some(id.clone());
                        power::enqueue(cx, power::Action::Install(id.clone(), None))
                    }
                },
            ))
        }
        if let Some(p) = s.stats.linux_path.clone() {
            hardware = hardware.child(button(
                cx,
                "linux-lc0",
                format!("{} · {}", msg("approve"), p.display()),
                false,
                move |_, _, cx| power::enqueue(cx, power::Action::Add(p.clone())),
            ))
        }
        let mut add = row();
        for e in entries.iter().filter(|e| e.ready) {
            let mut seat = Seat::from(e, threads, hash);
            if self.profile == 4 && seat.gpu && seat.id.starts_with("lc0-") {
                seat.batch = [0, 8, 16, 32, 64, 128, 256][self.batch]
            }
            let name = format!("+ {}", seat.name);
            add = add.child(button(
                cx,
                format!("add-{}", e.id),
                name,
                self.seats.contains(&seat),
                move |v, _, _| {
                    if !v.seats.contains(&seat) {
                        v.seats.push(seat.clone())
                    }
                },
            ))
        }
        let mut selected = col();
        for (i, seat) in self.seats.iter().enumerate() {
            selected = selected.child(
                row()
                    .child(button(
                        cx,
                        format!("remove-{i}"),
                        "×",
                        false,
                        move |v, _, _| {
                            v.seats.remove(i);
                        },
                    ))
                    .child(seat.label())
                    .child(div().text_color(rgb(t.subtle)).child(seat.hardware.clone())),
            )
        }
        let roster = card(t, msg("seats")).child(add).child(selected);
        let mut modes = row();
        for (i, label) in [
            format!("{} · 2", msg("quick")),
            format!("{} · 10", power::msg("balanced")),
            format!("{} · 50", msg("thorough")),
            format!("{} · 200", msg("marathon")),
            power::msg("custom").to_owned(),
        ]
        .iter()
        .enumerate()
        {
            modes = modes.child(button(
                cx,
                format!("format{i}"),
                label.clone(),
                self.mode == i,
                move |v, _, _| v.mode = i,
            ))
        }
        if self.mode == 4 {
            modes = modes.child(step(cx, "games", self.custom, |v, up| {
                v.custom = if up {
                    v.custom.saturating_add(2)
                } else {
                    v.custom.saturating_sub(2).max(2)
                }
            }))
        }
        let mut clocks = row();
        for (i, label) in [
            msg("auto").to_owned(),
            format!("{} · 1+0", tr("coach.bullet")),
            format!("{} · 3+2", tr("coach.blitz")),
            format!("{} · 10+0", tr("coach.rapid")),
            format!("{} · 30+0", tr("coach.classical")),
            power::msg("custom").to_owned(),
        ]
        .iter()
        .enumerate()
        {
            clocks = clocks.child(button(
                cx,
                format!("clock{i}"),
                label.clone(),
                self.clock == i,
                move |v, _, _| v.clock = i,
            ))
        }
        if self.clock == 0 {
            clocks = clocks.child(step(
                cx,
                "target",
                duration([900, 3600, 14400, 43200, 86400][self.target]),
                |v, up| v.target = alter(v.target as u32, up, 1, 0, 4) as usize,
            ));
        } else if self.clock == 5 {
            clocks = clocks
                .child(step(
                    cx,
                    "seconds",
                    time([self.seconds, 0]).split_whitespace().next().unwrap(),
                    |v, up| v.seconds = alter(v.seconds, up, 5, 5, 10800),
                ))
                .child(step(
                    cx,
                    "increment",
                    format!("+{}", self.increment),
                    |v, up| v.increment = alter(v.increment, up, 1, 0, 60),
                ));
        }
        let tour = self.tour(cx);
        let total = tour.total();
        let eta = estimate(tour.clock, total, tour.lanes);
        let mut start = row().child(format!(
            "{total} · {}  |  {}  |  ≈ {}",
            msg("games"),
            time(tour.clock),
            duration(eta)
        ));
        if s.ready && !s.running && s.pending.is_none() && self.seats.len() >= 2 && !self.loading {
            start = start.child(button(cx, "start", msg("start"), true, |v, _, cx| {
                let mut tour = v.tour(cx);
                tour.openings = v.openings.clone();
                fastrand::shuffle(&mut tour.openings);
                v.scientific = tour.scientific;
                v.filter = None;
                v.clock_filter = None;
                submit(Request::Start(tour), cx);
                v.tab = 1;
                v.cache.clear()
            }));
        }
        let opening = row()
            .child(format!("{} · {}", msg("openings"), self.openings.len()))
            .child(button(cx, "default", msg("builtin"), false, |v, _, _| {
                v.openings = book()
            }))
            .child(button(cx, "files", "PGN / FEN", false, |v, _, cx| {
                v.import(cx)
            }))
            .child(button(
                cx,
                "download",
                if self.loading {
                    msg("loading")
                } else {
                    msg("download")
                },
                false,
                |v, _, cx| v.load(None, cx),
            ))
            .when(!s.book.is_empty(), |r| {
                r.child(button(
                    cx,
                    "cached",
                    format!("Lichess · {}", s.book.len()),
                    false,
                    |v, _, cx| v.openings = state(cx).book.clone(),
                ))
            });
        col().child(hardware).child(roster).child(
            card(t, msg("format"))
                .child(modes)
                .child(clocks)
                .child(opening)
                .child(start),
        )
    }

    fn live(&mut self, w: &mut Window, cx: &Context<Self>) -> Div {
        let s = state(cx);
        let t = preferences::theme(cx);
        let Some((_, tour)) = &s.pending else {
            return self.ratings(cx);
        };
        let mut games = row();
        let mut boards = row().items_start();
        let chosen = if self.director {
            s.live
                .values()
                .max_by(|a, b| a.excitement.total_cmp(&b.excitement))
                .map(|l| l.idx)
        } else {
            s.live
                .get(&self.focus)
                .or_else(|| s.live.values().next())
                .map(|l| l.idx)
        };
        let dim = if self.grid { 230. } else { 380. };
        self.cache.retain(|idx, _| s.live.contains_key(idx));
        for (&idx, l) in &s.live {
            let (a, b, o) = tour.pair(idx);
            let names = format!(
                "#{} · {} — {}",
                idx + 1,
                tour.seats[a].label(),
                tour.seats[b].label()
            );
            games = games.child(button(
                cx,
                format!("game{idx}"),
                names.clone(),
                chosen == Some(idx),
                move |v, _, _| {
                    v.focus = idx;
                    v.director = false;
                    v.grid = false
                },
            ));
            if (self.grid || chosen == Some(idx))
                && let Ok(g) = crate::Game::from_fen(&l.fen)
            {
                let mut c = l.clocks;
                let side = usize::from(!l.white);
                c[side] = c[side].saturating_sub(l.last.elapsed().as_millis() as u64);
                let image = self
                    .cache
                    .entry(idx)
                    .or_default()
                    .image(board::Board::new(&g, None, "", t, false, dim as u32), w);
                boards = boards.child(
                    card(
                        t,
                        format!(
                            "#{} · {} — {}",
                            idx + 1,
                            tour.seats[a].name,
                            tour.seats[b].name
                        ),
                    )
                    .w(px(dim + 26.))
                    .child(div().truncate().child(tour.openings[o].name.clone()))
                    .child(img(image).size(px(dim)))
                    .child(format!(
                        "{}  ·  {}  ·  {}   #{}",
                        duration(c[0] / 1000),
                        l.score,
                        duration(c[1] / 1000),
                        l.ply
                    )),
                );
            }
        }
        col()
            .child(
                row()
                    .child(button(cx, "grid", msg("grid"), self.grid, |v, _, _| {
                        v.grid = !v.grid
                    }))
                    .child(button(
                        cx,
                        "director",
                        msg("director"),
                        self.director,
                        |v, _, _| {
                            v.director = !v.director;
                            v.grid = false
                        },
                    )),
            )
            .child(games)
            .child(boards)
            .child(self.ratings(cx))
    }

    fn archive(&self, cx: &Context<Self>) -> Div {
        let s = state(cx);
        let t = preferences::theme(cx);
        let mut out = card(t, msg("archive"));
        let page = self.page.min(s.history.len().saturating_sub(1) / 20);
        let last = s.history.len().saturating_sub(1) / 20;
        out = out.child(step(
            cx,
            "page",
            format!("{} / {}", page + 1, s.history.len().div_ceil(20).max(1)),
            move |v, up| {
                v.page = if up {
                    (v.page + 1).min(last)
                } else {
                    v.page.saturating_sub(1)
                }
            },
        ));
        for g in s.history.iter().rev().skip(page * 20).take(20) {
            let (tour, idx) = (g.tour, g.idx);
            out = out.child(
                row()
                    .child(format!(
                        "#{tour}.{}  {}  {}  {}  · {}",
                        idx + 1,
                        g.white.label(),
                        g.result,
                        g.black.label(),
                        g.opening
                    ))
                    .when_some(g.error.clone(), |d, e| {
                        d.child(div().text_color(rgb(t.warning)).child(e))
                    })
                    .child(button(
                        cx,
                        format!("save-{tour}-{idx}"),
                        msg("library"),
                        false,
                        move |_, w, cx| {
                            let path = state(cx).path.clone();
                            let job =
                                cx.background_spawn(
                                    async move { runner::document(&path, tour, idx) },
                                );
                            cx.spawn_in(w, async move |view, cx| {
                                let doc = job.await;
                                let _ = view.update_in(cx, |_, w, cx| {
                                    if let Some(doc) = doc {
                                        crate::library::save_document(
                                            doc,
                                            gazchess_library::Source::Training,
                                            w,
                                            cx,
                                        )
                                    }
                                });
                            })
                            .detach();
                        },
                    )),
            );
        }
        out
    }
}
impl Render for Arena {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = preferences::theme(cx);
        let mut nav = row().child(
            div()
                .text_color(rgb(t.accent))
                .font_weight(FontWeight::BOLD)
                .child("Engine Arena"),
        );
        for (i, caption) in [
            msg("setup"),
            msg("live"),
            power::msg("strength"),
            msg("archive"),
        ]
        .into_iter()
        .enumerate()
        {
            nav = nav.child(button(
                cx,
                format!("tab{i}"),
                caption,
                self.tab == i,
                move |v, _, _| v.tab = i,
            ))
        }
        let s = state(cx);
        if let Some((id, tour)) = &s.pending {
            let id = *id;
            let scientific = tour.scientific;
            let count = s.history.iter().filter(|g| g.tour == id).count();
            let remaining = tour.total().saturating_sub(count);
            let played = s.history.len().saturating_sub(s.at_start);
            let eta = if played > 0 && s.running {
                s.started.elapsed().as_secs() * remaining as u64 / played as u64
            } else {
                estimate(tour.clock, remaining, tour.lanes)
            };
            nav = nav.child(format!(
                "#{id} · {count}/{} · ≈ {}",
                tour.total(),
                duration(eta)
            ));
            if s.running {
                nav = nav.child(button(cx, "pause", msg("pause"), false, |_, _, cx| {
                    state(cx).stop.store(true, Ordering::Release)
                }))
            } else {
                nav = nav
                    .child(button(
                        cx,
                        "resume",
                        msg("resume"),
                        true,
                        move |v, _, cx| {
                            v.scientific = scientific;
                            v.filter = None;
                            v.clock_filter = None;
                            submit(Request::Resume(id), cx);
                            v.tab = 1
                        },
                    ))
                    .child(button(
                        cx,
                        "finish",
                        msg("finish"),
                        false,
                        move |_, _, cx| submit(Request::Finish(id), cx),
                    ))
            }
        }
        let body = match self.tab {
            1 => self.live(w, cx),
            2 => self.ratings(cx),
            3 => self.archive(cx),
            _ => self.setup(cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(13.))
            .font_family(crate::theme::UI)
            .text_color(rgb(t.text))
            .bg(rgb(t.editor))
            .child(nav.bg(rgb(t.chrome)).p(px(10.)))
            .when(!s.message.is_empty(), |d| {
                d.child(
                    div()
                        .text_color(rgb(t.warning))
                        .px(px(12.))
                        .child(s.message.clone()),
                )
            })
            .child(
                div()
                    .id(("arena-body", self.tab))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(12.))
                    .child(body),
            )
            .child(
                div()
                    .p(px(7.))
                    .bg(rgb(t.chrome))
                    .text_color(rgb(t.subtle))
                    .child(s.usage.clone()),
            )
    }
}
impl Arena {
    fn ratings(&self, cx: &Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let history = &state(cx).history;
        let mut filters = row().child(button(
            cx,
            "overall",
            msg("overall"),
            self.filter.is_none(),
            |v, _, _| v.filter = None,
        ));
        let mut clocks = row().child(button(
            cx,
            "all-times",
            msg("overall"),
            self.clock_filter.is_none(),
            |v, _, _| v.clock_filter = None,
        ));
        for id in history.iter().map(|g| g.tour).collect::<BTreeSet<_>>() {
            filters = filters.child(button(
                cx,
                format!("tour-{id}"),
                format!("#{id}"),
                self.filter == Some(id),
                move |v, _, _| v.filter = Some(id),
            ));
        }
        for clock in history.iter().map(|g| g.clock).collect::<BTreeSet<_>>() {
            let name = CLOCKS
                .iter()
                .position(|c| *c == clock)
                .map_or(power::msg("custom"), |i| {
                    [
                        tr("coach.bullet"),
                        tr("coach.blitz"),
                        tr("coach.rapid"),
                        tr("coach.classical"),
                    ][i]
                });
            clocks = clocks.child(button(
                cx,
                format!("clock-{clock:?}"),
                format!("{name} · {}", time(clock)),
                self.clock_filter == Some(clock),
                move |v, _, _| v.clock_filter = Some(clock),
            ));
        }
        let selected = |g: &&Played| {
            g.scientific == self.scientific
                && self.filter.is_none_or(|id| g.tour == id)
                && self.clock_filter.is_none_or(|clock| g.clock == clock)
        };
        let table = standings(history.iter().filter(selected));
        let mut sorted: Vec<_> = table.iter().collect();
        sorted.sort_by(|a, b| b.1.elo().total_cmp(&a.1.elo()));
        let mut nav = row().child(button(
            cx,
            "scientific",
            msg("science"),
            self.scientific,
            |v, _, _| v.scientific = !v.scientific,
        ));
        for (i, key) in ["table", "bars", "scatter", "heat"].iter().enumerate() {
            nav = nav.child(button(
                cx,
                format!("plot{i}"),
                msg(key),
                self.plot == i,
                move |v, _, _| v.plot = i,
            ));
        }
        let mut panel = card(t, format!("{} · Δ Elo", power::msg("strength")))
            .child(filters)
            .child(clocks)
            .child(nav)
            .child(div().text_color(rgb(t.subtle)).child(msg("interval")));
        if sorted.is_empty() {
            return panel.child(msg("empty"));
        }
        let mut grid = col();
        let max = sorted
            .iter()
            .map(|(_, r)| r.elo().abs())
            .fold(1f64, f64::max);
        if self.plot == 3 {
            grid = grid.child(
                row()
                    .flex_nowrap()
                    .child(div().w(px(390.)).flex_shrink_0().child(msg("heat")))
                    .children((1..=sorted.len()).map(|i| {
                        div()
                            .w(px(49.))
                            .flex_shrink_0()
                            .text_center()
                            .child(format!("#{i}"))
                    })),
            )
        }
        let threads: BTreeMap<_, _> = history
            .iter()
            .filter(selected)
            .flat_map(|g| [&g.white, &g.black])
            .map(|e| (e.label(), e.threads))
            .collect();
        let limit = threads.values().copied().max().unwrap_or(1).max(1);
        let mut chart = div()
            .relative()
            .bg(rgb(t.editor))
            .w(px(540.))
            .h(px(206.))
            .child(
                div()
                    .absolute()
                    .top(px(103.))
                    .w_full()
                    .h(px(1.))
                    .bg(rgb(t.rule)),
            );
        for (i, &(name, r)) in sorted.iter().enumerate() {
            let mut line = row().flex_nowrap().child(
                div()
                    .w(px(390.))
                    .flex_shrink_0()
                    .truncate()
                    .child(format!("#{}  {}", i + 1, name)),
            );
            if self.plot == 3 {
                for (other, _) in &sorted {
                    let pct = r
                        .versus
                        .get(*other)
                        .map(|(score, count)| 100. * score / *count as f64);
                    let color = match pct {
                        Some(v) if v > 50. => t.accent,
                        Some(v) if v < 50. => t.warning,
                        _ => t.subtle,
                    };
                    line = line.child(
                        div()
                            .w(px(49.))
                            .flex_shrink_0()
                            .bg(rgba(
                                (color << 8)
                                    | pct.map_or(0u32, |v| (20. + (v - 50.).abs() * 1.5) as u32),
                            ))
                            .text_color(rgb(color))
                            .text_center()
                            .child(pct.map_or("—".into(), |v| format!("{v:.0}%"))),
                    )
                }
            } else {
                line = line
                    .child(
                        div()
                            .w(px(135.))
                            .text_color(rgb(t.accent))
                            .child(r.display()),
                    )
                    .child(format!(
                        "{} / {} / {}   ·   {}",
                        r.wdl[0],
                        r.wdl[1],
                        r.wdl[2],
                        r.count()
                    ));
                if self.plot == 1 {
                    let width = (r.elo().abs() / max) as f32 * 140.;
                    line = line.child(
                        div()
                            .relative()
                            .w(px(290.))
                            .h(px(14.))
                            .bg(rgb(t.editor))
                            .child(
                                div()
                                    .absolute()
                                    .left(px(if r.elo() < 0. { 145. - width } else { 145. }))
                                    .w(px(width.max(1.)))
                                    .h_full()
                                    .bg(rgb(if r.elo() < 0. { t.warning } else { t.accent })),
                            ),
                    );
                }
                if self.plot == 2 {
                    let x = threads[name];
                    chart = chart.child(
                        div()
                            .absolute()
                            .left(px(10. + x as f32 / limit as f32 * 480.))
                            .top(px(94. - (r.elo() / max) as f32 * 84.))
                            .text_color(rgb(t.accent))
                            .child(format!("●{}", i + 1)),
                    )
                }
            }
            grid = grid.child(line.py(px(4.)).border_b_1().border_color(rgb(t.rule)));
        }
        if self.plot == 2 {
            panel = panel
                .child(format!(
                    "↑ Δ Elo ±{max:.0}  ·  → {} 0–{limit}",
                    msg("threads")
                ))
                .child(chart)
        }
        panel.child(
            div()
                .id("rating-scroll")
                .w_full()
                .overflow_x_scroll()
                .child(grid.min_w(px(if self.plot == 3 {
                    405. + sorted.len() as f32 * 56.
                } else {
                    1050.
                }))),
        )
    }
}
