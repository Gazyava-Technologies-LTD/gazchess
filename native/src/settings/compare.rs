//! Benchmark controls and a view of immutable local reports. History entries
//! never supply executable paths or permissions for the next run.
use super::{catalog::choice, px, *};
use crate::power::{self, Record, bytes, hub, msg};
use gazchess_engine::{POSITIONS, REPEATS, SUITE};
use gazchess_i18n::{language, tr_format};
use gazchess_palette::Color;
use gazchess_settings::TASKS;
use std::{collections::BTreeSet, f32::consts::TAU};

fn label(mut index: usize) -> String {
    let mut result = String::new();
    loop {
        result.insert(0, (b'A' + (index % 26) as u8) as char);
        if index < 26 {
            return result;
        }
        index = index / 26 - 1;
    }
}
const PAGE: usize = 6;

fn text(key: &str) -> &'static str {
    tr(&format!("compare.{key}"))
}

fn decimal(value: f64) -> String {
    let s = format!("{value:.2}");
    if language().starts_with("en") {
        s
    } else {
        s.replace('.', ",")
    }
}

fn profile(key: &str) -> &'static str {
    if power::PROFILES.contains(&key) {
        msg(key)
    } else {
        "—"
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Key(i64, String);

impl Key {
    fn of(record: &Record) -> Self {
        Self(record.unix_ms, record.id.clone())
    }

    fn matches(&self, record: &Record) -> bool {
        self.0 == record.unix_ms && self.1 == record.id
    }
}

#[derive(Default)]
pub(super) struct Comparison {
    highlight: Option<usize>,
    checked: Option<BTreeSet<String>>,
    budget: Option<u32>,
    pinned: Option<Vec<Key>>,
    detail: Option<Key>,
    page: usize,
}

impl Comparison {
    fn toggle(&mut self, current: &[Key], key: &Key) {
        let picked = self.pinned.get_or_insert_with(|| current.to_vec());
        if let Some(i) = picked.iter().position(|k| k == key) {
            picked.remove(i);
        } else {
            picked.push(key.clone());
        }
    }

    fn records<'a>(
        &self,
        history: &'a [Record],
        checked: &BTreeSet<String>,
        ms: u32,
        profile: &str,
    ) -> Vec<&'a Record> {
        if let Some(keys) = &self.pinned {
            return keys
                .iter()
                .filter_map(|k| history.iter().find(|r| k.matches(r)))
                .collect();
        }
        let mut seen = BTreeSet::new();
        history
            .iter()
            .filter(|r| {
                r.suite == SUITE
                    && r.report.ms == ms
                    && r.profile == profile
                    && checked.contains(&r.id)
                    && seen.insert((
                        &r.id,
                        &r.hardware,
                        &r.version,
                        &r.weights,
                        r.report.config.threads,
                        r.report.config.hash_mb,
                        r.report.config.multipv,
                        r.report.config.depth,
                    ))
            })
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Metric {
    Efficiency,
    Latency,
    Memory,
    Size,
    Depth,
    Speed,
}
use Metric::*;
const METRICS: [Metric; 6] = [Efficiency, Latency, Memory, Size, Depth, Speed];

impl Metric {
    fn label(self) -> &'static str {
        msg(match self {
            Efficiency => "efficiency",
            Latency => "latency",
            Memory => "memory",
            Size => "size",
            Depth => "depth",
            Speed => "speed",
        })
    }

    fn value(self, r: &Record) -> Option<f64> {
        let v = match self {
            Efficiency => r.efficiency()?,
            Latency => r.report.latency_ms,
            Memory => r.report.peak_bytes? as f64,
            Size => r.size as f64,
            Depth => r.report.depth? as f64,
            Speed => r.report.nps? as f64,
        };
        (v.is_finite() && v > 0.).then_some(v)
    }

    fn display(self, record: &Record) -> String {
        let Some(v) = self.value(record) else {
            return "—".into();
        };
        match self {
            Efficiency => format!("{} {}", decimal(v), text("cpu_second")),
            Latency => format!("{} {}", decimal(v), text("ms")),
            Memory | Size => bytes(v as u64),
            Speed => format!("{} NPS", v as u64),
            Depth => format!("{v}"),
        }
    }

    fn scores(self, rows: &[&Record]) -> Vec<Option<f32>> {
        let lower = matches!(self, Latency | Memory | Size);
        let values = rows.iter().map(|r| self.value(r)).collect::<Vec<_>>();
        let best = values
            .iter()
            .flatten()
            .copied()
            .reduce(if lower { f64::min } else { f64::max });
        values
            .into_iter()
            .map(|v| {
                let (v, best) = (v?, best?);
                Some(if lower { best / v } else { v / best } as f32)
            })
            .collect()
    }
}

fn comparable(rows: &[&Record]) -> bool {
    let Some(first) = rows.first() else {
        return false;
    };
    rows.iter().all(|r| {
        r.suite == first.suite
            && r.report.ms == first.report.ms
            && r.cpu == first.cpu
            && r.ram == first.ram
            && r.cores == first.cores
    })
}

fn same_family(rows: &[&Record]) -> bool {
    let Some(first) = rows.first() else {
        return false;
    };
    rows.iter()
        .all(|r| r.id == first.id && (!r.id.starts_with("user-") || r.version == first.version))
}

fn axes(rows: &[&Record]) -> Vec<Metric> {
    if !comparable(rows) {
        return vec![];
    }
    let family = same_family(rows);
    METRICS
        .into_iter()
        .filter(|m| family || !matches!(m, Speed | Depth))
        .collect()
}

fn ink(t: Theme, i: usize) -> u32 {
    let hue = (i as f32 * 137.508 + 212.) % 360.;
    let light = Color::from_hsv(hue, 88., 38., 255).unwrap().rgb24();
    let dark = Color::from_hsv(hue, 32., 100., 255).unwrap().rgb24();
    let bg = Color::rgb(t.panel);
    if Color::rgb(light).contrast(bg) > Color::rgb(dark).contrast(bg) {
        light
    } else {
        dark
    }
}

// Draw with GPUI paths so labels use the selected UI font at every zoom.
fn chart(rows: &[&Record], t: Theme, highlight: Option<usize>) -> Div {
    let metrics = axes(rows);
    let count = metrics.len();
    let scores = metrics.iter().map(|m| m.scores(rows)).collect::<Vec<_>>();
    let series = rows.len();
    let angle = move |i| TAU * i as f32 / count as f32;
    let mut panel = div().relative().w(px(328.)).h(px(218.)).flex_shrink_0();
    for (i, metric) in metrics.iter().enumerate() {
        let (sin, cos) = angle(i).sin_cos();
        panel = panel.child(
            small(t)
                .absolute()
                .text_size(px(11.))
                .text_center()
                .w(px(108.))
                .left(px(110. + sin * 109.))
                .top(px(100. - cos * 96.))
                .child(metric.label()),
        );
    }
    for (value, offset) in [("0", 0.), ("50", 37.), ("100", 74.)] {
        panel = panel.child(
            small(t)
                .absolute()
                .text_size(px(9.))
                .left(px(167.))
                .top(px(100. - offset))
                .child(value),
        );
    }
    panel.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let center = bounds.center();
                let vertex = |i, radius| {
                    let (sin, cos) = angle(i).sin_cos();
                    center + point(px(74. * sin * radius), px(-74. * cos * radius))
                };
                let mut grid = PathBuilder::stroke(px(1.));
                for ring in [0.25, 0.5, 0.75, 1.] {
                    grid.add_polygon(
                        &(0..count).map(|i| vertex(i, ring)).collect::<Vec<_>>(),
                        true,
                    );
                }
                for i in 0..count {
                    grid.move_to(center);
                    grid.line_to(vertex(i, 1.));
                }
                if let Ok(path) = grid.build() {
                    w.paint_path(path, rgb(t.rule));
                }
                for k in (0..series)
                    .filter(|k| Some(*k) != highlight)
                    .chain(highlight.filter(|&k| k < series))
                {
                    let color = ink(t, k);
                    let mut line =
                        PathBuilder::stroke(px(if highlight == Some(k) { 4. } else { 2. }));
                    if k != 0 {
                        line = line.dash_array(&[px(if k == 1 { 6. } else { 2. }), px(4.)]);
                    }
                    let mut markers = PathBuilder::fill();
                    // A missing measurement leaves an actual gap, never a zero score.
                    for i in 0..count {
                        let Some(v) = scores[i][k] else { continue };
                        let a = vertex(i, v);
                        let next = (i + 1) % count;
                        if let Some(other) = scores[next][k] {
                            line.move_to(a);
                            line.line_to(vertex(next, other));
                        }
                        let d = px(3.5 - (k % 3) as f32 * 0.65);
                        markers.add_polygon(
                            &[
                                a + point(-d, -d),
                                a + point(d, -d),
                                a + point(d, d),
                                a + point(-d, d),
                            ],
                            true,
                        );
                    }
                    if let Ok(path) = line.build() {
                        w.paint_path(path, rgb(color));
                    }
                    if let Ok(path) = markers.build() {
                        w.paint_path(path, rgb(color));
                    }
                }
            },
        )
        .size_full(),
    )
}

fn measurements(rows: &[&Record], t: Theme, cx: &App) -> Div {
    let mut table = col().gap(px(2.)).flex_shrink_0();
    let line = |title: &'static str, values: Vec<String>| {
        row()
            .h(px(21.))
            .px(px(5.))
            .child(small(t).w(px(115.)).truncate().child(title))
            .children(
                values
                    .into_iter()
                    .map(|v| div().flex_1().min_w_0().text_right().truncate().child(v)),
            )
    };
    for metric in METRICS {
        table = table.child(line(
            metric.label(),
            rows.iter().map(|r| metric.display(r)).collect(),
        ));
    }
    table
        .child(line(
            msg("hardware"),
            rows.iter()
                .map(|r| {
                    if r.hardware.is_empty() || r.hardware == "UCI" {
                        msg("none").into()
                    } else {
                        r.hardware.clone()
                    }
                })
                .collect(),
        ))
        .child(line(
            msg("strength"),
            rows.iter()
                .map(|r| {
                    crate::arena::strength(
                        &r.id,
                        &r.version,
                        r.report.config.threads,
                        r.report.config.hash_mb,
                        cx,
                    )
                    .unwrap_or_else(|| msg("no_rating").to_owned())
                })
                .collect(),
        ))
}

fn results(rows: &[&Record], t: Theme, highlight: Option<usize>, cx: &Context<Settings>) -> Div {
    let mut legend = col().gap(px(9.)).flex_1().min_w_0();
    let mut header = row()
        .h(px(23.))
        .px(px(5.))
        .bg(rgb(t.panel))
        .child(small(t).w(px(115.)).child(msg("compare")));
    for (i, r) in rows.iter().enumerate() {
        let identity = format!("{} · {}", label(i), r.report.name);
        header = header.child(
            div()
                .flex_1()
                .min_w_0()
                .text_right()
                .truncate()
                .text_color(rgb(ink(t, i)))
                .child(identity.clone()),
        );
        legend = legend.child(
            col()
                .id(("series", i))
                .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                    if *over || v.compare.highlight == Some(i) {
                        v.compare.highlight = over.then_some(i);
                        cx.notify()
                    }
                }))
                .child(
                    row().child(series_key(t, i)).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(ink(t, i)))
                            .child(identity),
                    ),
                )
                .child(small(t).truncate().child(format!(
                    "{} · {}",
                    r.version,
                    profile(&r.profile)
                )))
                .child(small(t).truncate().child(r.date.clone())),
        );
    }
    col()
        .gap(px(6.))
        .flex_shrink_0()
        .when(comparable(rows), |d| {
            d.child(
                row()
                    .flex_wrap()
                    .rounded(px(4.))
                    .bg(rgb(t.panel))
                    .pr(px(6.))
                    .child(
                        div()
                            .id("series-chart")
                            .w(px(328.))
                            .max_w(relative(1.))
                            .overflow_x_scroll()
                            .child(chart(rows, t, highlight)),
                    )
                    .child(
                        div()
                            .id("series-legend")
                            .flex_1()
                            .flex_basis(px(130.))
                            .min_w_0()
                            .max_h(px(240.))
                            .overflow_y_scroll()
                            .child(legend),
                    ),
            )
            .child(small(t).child(text("scale")))
            .child(
                small(t)
                    .font_family(MONO)
                    .child("↑  100 × x / max      ↓  100 × min / x"),
            )
            .when(!same_family(rows), |d| {
                d.child(small(t).text_color(rgb(t.warning)).child(text("family")))
            })
        })
        .when(!comparable(rows), |d| {
            d.child(small(t).text_color(rgb(t.warning)).child(text("mismatch")))
        })
        .child(
            div().id("series-table").w_full().overflow_x_scroll().child(
                col()
                    .min_w(px(115. + rows.len() as f32 * 130.))
                    .child(header)
                    .child(measurements(rows, t, cx)),
            ),
        )
        .child(small(t).child(text("calculation")))
}

fn details(record: &Record, t: Theme) -> Div {
    let r = &record.report;
    let c = &r.config;
    let cpu_ms = r
        .cpu_ms
        .map_or_else(|| "—".into(), |ms| format!("{ms} {}", text("ms")));
    col()
        .gap(px(4.))
        .p(px(8.))
        .bg(rgb(t.panel))
        .flex_shrink_0()
        .child(format!(
            "{} · {} · {}",
            r.name, record.version, record.hardware
        ))
        .child(small(t).child(format!(
            "{} · {} · {} · {} {}",
            record.suite,
            profile(&record.profile),
            analysis_time(r.ms),
            text("searches"),
            r.runs.len()
        )))
        .child(small(t).font_family(MONO).child(format!(
            "Threads {} · Hash {} MiB · MultiPV {}",
            c.threads, c.hash_mb, c.multipv
        )))
        .child(small(t).child(format!(
            "{} × {} · {} RAM · CPU {cpu_ms}",
            record.cpu,
            record.cores,
            bytes(record.ram)
        )))
        .when_some(record.weights.clone(), |d, w| {
            d.child(small(t).child(format!("{} · {w}", text("weights"))))
        })
}

impl Settings {
    fn archive(&self, selected: &[Key], cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let history = &hub(cx).history;
        let count = history.len();
        let pages = count.div_ceil(PAGE).max(1);
        let page = self.compare.page.min(pages - 1);
        let first = page * PAGE;
        // Clone only the visible page's presentation data before installing listeners.
        let cards = history
            .iter()
            .skip(first)
            .take(PAGE)
            .map(|r| {
                let key = Key::of(r);
                let detail = (self.compare.detail.as_ref() == Some(&key)).then(|| details(r, t));
                (
                    key,
                    r.date.clone(),
                    r.report.name.clone(),
                    analysis_time(r.report.ms),
                    detail,
                )
            })
            .collect::<Vec<_>>();
        let mut panel = col()
            .gap(px(5.))
            .flex_shrink_0()
            .child(
                row()
                    .flex_wrap()
                    .child(format!("{} · {count}", text("archive")))
                    .child(space())
                    .child(
                        choice(
                            "compare-latest",
                            self.compare.pinned.is_none(),
                            cx,
                            |s, _, _| s.compare.pinned = None,
                        )
                        .child(text("latest")),
                    )
                    .child(
                        choice("compare-folder", false, cx, |_, _, cx| {
                            cx.open_with_system(&hub(cx).benchmarks)
                        })
                        .child(msg("folder")),
                    ),
            )
            .child(small(t).child(text("archive_hint")));
        for (n, (key, date, name, ms, detail)) in cards.into_iter().enumerate() {
            let visible = selected.iter().position(|k| *k == key);
            let letter = visible.map_or_else(|| "+".to_owned(), label);
            let snapshot = selected.to_vec();
            let pick = key.clone();
            panel = panel
                .child(
                    row()
                        .child(
                            choice(
                                format!("compare-pick-{n}"),
                                visible.is_some(),
                                cx,
                                move |s, _, _| s.compare.toggle(&snapshot, &pick),
                            )
                            .flex_1()
                            .min_w_0()
                            .justify_start()
                            .child(
                                div()
                                    .w(px(15.))
                                    .text_color(rgb(visible.map_or(t.subtle, |i| ink(t, i))))
                                    .child(letter),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .child(small(t).child(ms))
                            .child(small(t).font_family(MONO).child(date)),
                        )
                        .child(
                            choice(
                                format!("compare-info-{n}"),
                                detail.is_some(),
                                cx,
                                move |s, _, _| {
                                    s.compare.detail = (s.compare.detail.as_ref() != Some(&key))
                                        .then(|| key.clone())
                                },
                            )
                            .child(text("details")),
                        ),
                )
                .when_some(detail, |d, entry| d.child(entry));
        }
        panel.when(pages > 1, |d| {
            d.child(
                row()
                    .flex_wrap()
                    .justify_center()
                    .when(page > 0, |r| {
                        r.child(
                            choice("compare-prev", false, cx, move |s, _, _| {
                                s.compare.page = page - 1
                            })
                            .child("←"),
                        )
                    })
                    .child(format!("{} / {pages}", page + 1))
                    .when(page + 1 < pages, |r| {
                        r.child(
                            choice("compare-next", false, cx, move |s, _, _| {
                                s.compare.page = page + 1
                            })
                            .child("→"),
                        )
                    }),
            )
        })
    }

    pub(super) fn comparison(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let ms = self.compare.budget.unwrap_or(current(cx).analysis_ms);
        let task = self.task;
        let active = current(cx).engines.choice(task);
        let preset = profile(&active.profile);
        let ready = power::entries(cx)
            .into_iter()
            .filter(|entry| entry.ready)
            .collect::<Vec<_>>();
        let mut checked = self.compare.checked.clone().unwrap_or_else(|| {
            let default = ready
                .iter()
                .find(|e| e.id == active.engine)
                .or(ready.first());
            default.into_iter().map(|e| e.id.clone()).collect()
        });
        checked.retain(|id| ready.iter().any(|e| e.id == *id));
        let mut controls = col().gap(px(8.)).flex_shrink_0();
        if let Some(series) = &hub(cx).series {
            let (n, total) = series.progress;
            let name = series.name.clone();
            let fraction = (n as f32 / total.max(1) as f32).clamp(0., 1.);
            controls = controls
                .child(
                    row()
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .child(small(t).font_family(MONO).child(format!("{n} / {total}")))
                        .child(
                            choice("compare-stop", true, cx, |_, _, cx| {
                                power::stop_benchmark(cx)
                            })
                            .child(msg("stop")),
                        ),
                )
                .child(
                    div().h(px(4.)).rounded_full().bg(rgb(t.rule)).child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative(fraction))
                            .bg(rgb(t.accent)),
                    ),
                );
        } else {
            let mut tasks = row().flex_wrap();
            for item in TASKS {
                tasks = tasks.child(
                    choice(
                        format!("compare-task-{}", item.key()),
                        item == task,
                        cx,
                        move |s, _, _| {
                            s.task = item;
                            s.compare.checked = None;
                            s.compare.pinned = None;
                        },
                    )
                    .child(msg(item.key())),
                );
            }
            let mut engines = row().flex_wrap();
            for e in ready {
                let mut next = checked.clone();
                let on = next.remove(&e.id);
                if !on {
                    next.insert(e.id.clone());
                }
                engines = engines.child(
                    choice(format!("compare-{}", e.id), on, cx, move |s, _, _| {
                        s.compare.checked = Some(next.clone());
                        s.compare.pinned = None;
                    })
                    .max_w(px(248.))
                    .child(div().min_w_0().truncate().child(e.name)),
                );
            }
            let mut budget = row().flex_wrap().child(text("budget"));
            for value in [300, 900, 2500] {
                budget = budget.child(
                    choice(
                        format!("compare-ms-{value}"),
                        ms == value,
                        cx,
                        move |s, _, _| {
                            s.compare.budget = Some(value);
                            s.compare.pinned = None;
                        },
                    )
                    .child(analysis_time(value)),
                );
            }
            if !checked.is_empty() && hub(cx).loaded {
                let ids = checked.iter().cloned().collect::<Vec<_>>();
                let run = if hub(cx).history.is_empty() {
                    "run"
                } else {
                    "again"
                };
                budget = budget.child(space()).child(
                    choice("compare-run", true, cx, move |s, _, cx| {
                        s.compare.pinned = None;
                        s.compare.page = 0;
                        power::run_benchmark(cx, task, ids.clone(), ms);
                    })
                    .child(text(run)),
                );
            }
            controls = controls
                .child(tasks)
                .child(
                    row()
                        .flex_wrap()
                        .child(text("choose"))
                        .child(space())
                        .child(small(t).child(format!("{} · {preset}", msg("profile")))),
                )
                .child(engines)
                .child(budget);
        }
        let note = tr_format(
            "compare.suite",
            &[
                ("positions", &POSITIONS.len().to_string()),
                ("repeats", &REPEATS.to_string()),
            ],
        );
        let mut panel = controls
            .child(small(t).child(format!("{SUITE} · {note}")))
            .child(rule(t));
        let history = &hub(cx).history;
        if history.is_empty() {
            return panel.when(hub(cx).series.is_none(), |d| {
                d.child(small(t).child(text("empty")))
            });
        }
        let rows = self.compare.records(
            history,
            &checked,
            ms,
            &current(cx).engines.choice(task).profile,
        );
        let selected = rows.iter().map(|r| Key::of(r)).collect::<Vec<_>>();
        let comparison = (!rows.is_empty()).then(|| results(&rows, t, self.compare.highlight, cx));
        panel = if let Some(result) = comparison {
            panel.child(result).child(rule(t))
        } else {
            panel.child(small(t).child(text("unmatched")))
        };
        panel.child(self.archive(&selected, cx))
    }
}

fn series_key(t: Theme, i: usize) -> Div {
    let n = 1 << (i % 3);
    row()
        .w(px(25.))
        .gap(px(3.))
        .children((0..n).map(|_| div().flex_1().h(px(2.)).bg(rgb(ink(t, i)))))
}

#[cfg(test)]
mod tests {
    use super::{Comparison, Key, Metric::*, Record, SUITE, axes, comparable, ink, same_family};
    use crate::theme::Theme;
    use gazchess_engine::{Measurement, Report};
    use gazchess_palette::{BUILTINS, Color, builtin};
    use std::collections::BTreeSet;

    fn record(id: &str, at: i64) -> Record {
        Record {
            id: id.into(),
            version: "19".into(),
            size: 32000,
            hardware: "CPU".into(),
            weights: None,
            date: String::new(),
            unix_ms: at,
            suite: SUITE.into(),
            profile: "balanced".into(),
            cpu: "CPU test".into(),
            cores: 8,
            ram: 8 << 30,
            report: Report {
                name: id.into(),
                config: Default::default(),
                ms: 300,
                nps: Some(1500),
                latency_ms: 20.,
                depth: Some(12),
                peak_bytes: Some(128 << 20),
                cpu_ms: Some(250),
                runs: vec![Measurement::default(); 2],
            },
        }
    }

    #[test]
    fn latest_matches_budget_profile_and_suite_before_selecting_one_per_engine() {
        let run = |at| record("stockfish", at);
        let mut history = [
            run(7),
            run(6),
            run(5),
            run(4),
            run(3),
            record("lc0", 2),
            record("reckless", 1),
        ];
        history[0].suite = "legacy".into();
        history[1].report.ms = 900;
        history[2].profile = "deep".into();
        let view = Comparison::default();
        let checked = BTreeSet::from(["stockfish".into(), "lc0".into()]);
        let latest = view.records(&history, &checked, 300, "balanced");
        assert_eq!(latest.iter().map(|r| r.unix_ms).collect::<Vec<_>>(), [4, 2]);
        assert!(
            view.records(&history, &checked, 2500, "balanced")
                .is_empty()
        );
    }

    #[test]
    fn archive_selection_survives_insertion_and_allows_repeated_measurements() {
        let run = |at| record("stockfish", at);
        let mut history = vec![run(4), run(3), run(2), run(1)];
        let mut view = Comparison::default();
        for r in &history {
            view.toggle(&[], &Key::of(r));
        }
        history.insert(0, run(5));
        view.toggle(&[], &Key::of(&history[3]));
        let rows = view.records(&history, &BTreeSet::new(), 300, "eco");
        assert_eq!(
            rows.iter().map(|r| r.unix_ms).collect::<Vec<_>>(),
            [4, 3, 1]
        );
        assert_eq!(history.len(), 5);
    }

    #[test]
    fn scores_use_best_value_and_preserve_missing_measurements() {
        let a = record("stockfish", 1);
        let mut b = record("stockfish", 2);
        b.report.nps = Some(3000);
        b.report.latency_ms = 80.;
        b.report.cpu_ms = None;
        b.report.depth = None;
        b.report.peak_bytes = Some(0);
        let rows = [&a, &b];
        assert_eq!(Speed.scores(&rows), [Some(0.5), Some(1.)]);
        assert_eq!(Latency.scores(&rows), [Some(1.), Some(0.25)]);
        for metric in [Efficiency, Depth, Memory] {
            assert_eq!(metric.scores(&rows), [Some(1.), None]);
            assert_eq!(metric.display(&b), "—");
        }
        assert_eq!(Efficiency.value(&a), Some(8.));
    }

    #[test]
    fn incompatible_techniques_and_conditions_are_not_scored() {
        let a = record("stockfish", 1);
        let mut b = record("lc0", 2);
        assert!(axes(&[]).is_empty());
        assert_eq!(axes(&[&a, &b]), [Efficiency, Latency, Memory, Size]);
        b.id = a.id.clone();
        assert_eq!(axes(&[&a, &b]).len(), 6);
        b.report.ms = 2500;
        assert!(axes(&[&a, &b]).is_empty());
        b.report.ms = 300;
        b.cpu = "another device".into();
        assert!(!comparable(&[&a, &b]));
        let previous = record("user-uci", 1);
        let mut replaced = record("user-uci", 2);
        replaced.version = "different-hash".into();
        assert!(!same_family(&[&previous, &replaced]));
    }

    #[test]
    fn chart_colors_remain_distinguishable_on_all_builtin_surfaces() {
        for id in BUILTINS {
            let t = Theme::from_palette(builtin(id).unwrap(), false);
            for i in 0..64 {
                assert!(
                    Color::rgb(ink(t, i)).contrast(Color::rgb(t.panel)) >= 3.,
                    "{id}"
                );
            }
        }
    }
}
