use super::catalog::choice;
use super::px;
use super::*;
use crate::power::{self, Action, bytes, hub, msg};
use gazchess_components::{self as components, Phase};
use gazchess_settings::{EngineChoice, TASKS};

pub(super) fn searchable(query: &str, section: &str) -> bool {
    let keys: &[&str] = match section {
        "engine" => &[
            "add",
            "engines",
            "profiles",
            "custom",
            "deep",
            "eco",
            "performance",
            "balanced",
            "manual",
            "opponent",
            "session",
            "review",
            "budget",
            "depth_limit",
            "threads",
            "hash",
            "multipv",
            "uci",
        ],
        "components" => &[
            "install", "remove", "update", "check", "weights", "download", "archive", "verify",
            "lc0", "leela", "berserk", "reckless", "vision",
        ],
        "benchmark" => &[
            "strength",
            "speed",
            "efficiency",
            "latency",
            "hardware",
            "size",
            "memory",
            "depth",
            "compare",
        ],
        _ => return false,
    };
    keys.iter().any(|key| {
        key.contains(query)
            || (!matches!(
                *key,
                "threads"
                    | "hash"
                    | "multipv"
                    | "uci"
                    | "lc0"
                    | "leela"
                    | "berserk"
                    | "reckless"
                    | "vision"
            ) && [msg(key), tr_en(&format!("power.{key}"))]
                .iter()
                .any(|text| text.to_lowercase().contains(query)))
    })
}

pub(super) fn differences(a: &Preferences, b: &Preferences) -> Vec<String> {
    let mut result = Vec::new();
    let describe = |c: &EngineChoice| {
        format!(
            "{} · {} · Threads {} · Hash {} · MultiPV {} · {} {} · {} {}",
            c.engine,
            msg(&c.profile),
            c.threads,
            c.hash_mb,
            c.multipv,
            msg("depth"),
            c.depth,
            c.ms,
            msg("ms")
        )
    };
    for task in TASKS {
        let (old, new) = (a.engines.choice(task), b.engines.choice(task));
        if old != new {
            result.push(format!(
                "{}    {} → {}",
                msg(task.key()),
                describe(old),
                describe(new)
            ));
        }
    }
    for (before, after, sign) in [
        (&a.engines.external, &b.engines.external, "−"),
        (&b.engines.external, &a.engines.external, "+"),
    ] {
        for e in before.iter().filter(|e| !after.contains(e)) {
            result.push(format!("{sign} {} · {} · {}", e.name, e.path, e.sha256));
        }
    }
    result
}

fn control(
    id: impl Into<String>,
    key: &str,
    cx: &mut Context<Settings>,
    f: impl Fn(&mut Settings, &mut Context<Settings>) + 'static,
) -> Stateful<Div> {
    choice(id.into(), false, cx, move |s, _, cx| f(s, cx)).child(msg(key))
}
fn job_button(key: &'static str, action: Action, cx: &mut Context<Settings>) -> Stateful<Div> {
    control(format!("{key}-{}", action.id()), key, cx, move |s, cx| {
        s.confirm(action.clone(), cx)
    })
}

#[derive(Clone, Copy, Debug)]
enum OptionKey {
    Threads,
    Hash,
    Lines,
    Depth,
    Time,
}
impl OptionKey {
    fn get(self, c: &mut EngineChoice) -> &mut u32 {
        match self {
            Self::Threads => &mut c.threads,
            Self::Hash => &mut c.hash_mb,
            Self::Lines => &mut c.multipv,
            Self::Depth => &mut c.depth,
            Self::Time => &mut c.ms,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Threads => "Threads",
            Self::Hash => "Hash",
            Self::Lines => "MultiPV",
            Self::Depth => msg("depth_limit"),
            Self::Time => msg("budget"),
        }
    }
    fn limits(self) -> (u32, u32) {
        match self {
            Self::Threads => (1, 128),
            Self::Hash => (1, 16384),
            Self::Lines => (1, 32),
            Self::Depth => (0, 128),
            Self::Time => (50, 600000),
        }
    }
    fn step(self, value: u32, up: bool) -> u32 {
        match self {
            Self::Hash => {
                if up {
                    value.saturating_mul(2)
                } else {
                    value / 2
                }
            }
            Self::Time => {
                let step = if value >= 10000 {
                    1000
                } else if value >= 1000 {
                    250
                } else {
                    50
                };
                if up {
                    value.saturating_add(step)
                } else {
                    value.saturating_sub(step)
                }
            }
            _ => {
                if up {
                    value.saturating_add(1)
                } else {
                    value.saturating_sub(1)
                }
            }
        }
    }
}
fn number(task: EngineTask, kind: OptionKey, cx: &mut Context<Settings>) -> Option<Div> {
    let h = hub(cx);
    let mut c = current(cx).engines.choice(task).clone();
    let title = kind.label();
    let (mut min, mut max) = kind.limits();
    if matches!(
        kind,
        OptionKey::Threads | OptionKey::Hash | OptionKey::Lines
    ) {
        let range = h.caps.get(&c.engine)?.range(title)?;
        min = min.max(range.0);
        max = max.min(range.1);
        if matches!(kind, OptionKey::Threads) {
            max = max.min(h.machine.cores.max(1));
        }
        if matches!(kind, OptionKey::Hash) {
            max = max.min((h.machine.ram >> 22).max(16) as u32);
        }
    }
    if min > max {
        return None;
    }
    let v = (*kind.get(&mut c)).clamp(min, max);
    let stepper = |up: bool, cx: &mut Context<Settings>| {
        choice(
            format!("value-{kind:?}-{up}"),
            false,
            cx,
            move |_, _, cx| {
                edit(cx, |p| {
                    let x = kind.get(p.engines.choice_mut(task));
                    *x = kind.step((*x).clamp(min, max), up).clamp(min, max);
                })
            },
        )
        .w(px(32.))
        .child(if up { "+" } else { "−" })
    };
    Some(
        row()
            .flex_wrap()
            .child(title)
            .child(small(theme(cx)).child(format!("{min}–{max}")))
            .child(space())
            .child(stepper(false, cx))
            .child(
                div()
                    .w(px(74.))
                    .text_center()
                    .font_family(MONO)
                    .child(if v == 0 {
                        msg("off").into()
                    } else if matches!(kind, OptionKey::Hash) {
                        format!("{v} MiB")
                    } else {
                        v.to_string()
                    }),
            )
            .child(stepper(true, cx)),
    )
}

impl Settings {
    pub(crate) fn go_to(
        &mut self,
        (section, task, add): (&'static str, EngineTask, bool),
        cx: &mut Context<Self>,
    ) {
        self.task = task;
        self.query.clear();
        self.select(section, cx);
        if add {
            self.choose_engine_file(None, cx);
        }
        cx.notify();
    }
    pub(super) fn check_options(&self, cx: &mut Context<Self>) {
        let id = &current(cx).engines.choice(self.task).engine;
        if !hub(cx).caps.contains_key(id)
            && let Some(e) = power::entries(cx)
                .into_iter()
                .find(|e| &e.id == id && e.ready)
        {
            power::enqueue(cx, Action::Probe(e));
        }
    }
    fn confirm(&mut self, action: Action, cx: &mut Context<Self>) {
        if matches!(
            action,
            Action::Install(..) | Action::Remove(_) | Action::Forget(_)
        ) && power::in_use(action.id(), cx)
        {
            cx.global_mut::<power::Hub>().feedback = Some("power.assigned".into());
            return;
        }
        self.confirmation_action = Some(action);
    }
    pub(super) fn confirm_job(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let a = self.confirmation_action.as_ref().unwrap();
        let mut d = col().gap(px(12.)).flex_shrink_0().child(
            div().text_color(rgb(t.accent)).child(
                a.caption()
                    .replace('\\', "\\\u{200B}")
                    .replace('/', "/\u{200B}"),
            ),
        );
        let action = match a {
            Action::Add(_) => {
                d = d.child(msg("trust"));
                "start"
            }
            Action::Forget(e) => {
                d = d.child(e.path.clone()).child(msg("keep"));
                "forget"
            }
            Action::Remove(id) => {
                d = d
                    .child(hub(cx).root.join(id).display().to_string())
                    .child(msg("undo_install"));
                "remove"
            }
            Action::Install(id, path) => {
                if let Some(pkg) = components::package(id) {
                    d = d
                        .child(format!(
                            "{} {} · {} · {}",
                            pkg.name, pkg.version, pkg.hardware, pkg.license
                        ))
                        .child(
                            path.as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| pkg.url.to_owned())
                                .replace('/', "/\u{200B}"),
                        )
                        .child(small(t).child(format!("SHA-256 · {}", pkg.sha256)))
                        .child(
                            hub(cx)
                                .root
                                .join(id)
                                .join("…")
                                .join(pkg.entry)
                                .display()
                                .to_string(),
                        )
                        .child(msg("install_prompt"));
                }
                "install"
            }
            _ => "start",
        };
        d.child(
            row()
                .flex_wrap()
                .child(control("abort", "cancel", cx, |s, _| {
                    s.confirmation_action = None
                }))
                .child(
                    control("allow", action, cx, |s, cx| {
                        if let Some(action) = s.confirmation_action.take() {
                            power::enqueue(cx, action);
                        }
                    })
                    .border_color(rgb(t.accent)),
                ),
        )
    }
    fn choose_engine_file(&mut self, package: Option<&'static str>, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(msg(if package.is_none() { "add" } else { "archive" }).into()),
        });
        cx.spawn(async move |view, cx| {
            if let Ok(result) = paths.await {
                let _ = view.update(cx, |s, cx| {
                    match result {
                        Ok(Some(mut list)) => {
                            if let Some(path) = list.pop() {
                                let action = if let Some(id) = package {
                                    Action::Install(id.to_owned(), Some(path))
                                } else {
                                    Action::Add(path)
                                };
                                s.confirm(action, cx);
                            }
                        }
                        Err(e) => s.file_error = Some(e.to_string()),
                        _ => {}
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn jobs(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let mut d = col().gap(px(5.)).flex_shrink_0();
        if let Some(text) = &hub(cx).feedback {
            let text = if text.starts_with("power.") || text.starts_with("components.") {
                tr(text).to_string()
            } else if text.starts_with("UCI ") {
                gazchess_i18n::messages::notice(text, false).hint
            } else {
                text.clone()
            };
            d = d.child(
                row().child(div().flex_1().min_w_0().child(text)).child(
                    choice("dismiss-feedback", false, cx, |_, _, cx| {
                        cx.global_mut::<power::Hub>().feedback = None;
                    })
                    .child("×"),
                ),
            );
        }
        if let Some(action) = hub(cx).failed.clone() {
            d = d.child(job_button("retry", action, cx));
        }
        if let Some(job) = &hub(cx).running {
            let mut line = row().child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(job.action.caption()),
            );
            if let Some(p) = job.progress {
                let phase = match p.phase {
                    Phase::Download => "download",
                    Phase::Verify => "verify",
                    Phase::Extract => "extract",
                    Phase::Probe => "probe",
                    Phase::Commit => "commit",
                };
                let pct = p
                    .done
                    .saturating_mul(100)
                    .checked_div(p.total)
                    .unwrap_or_default()
                    .min(100);
                line = line.child(small(t).child(format!("{} · {pct}%", msg(phase))));
            }
            let can_cancel = matches!(job.action, Action::Install(..))
                && job
                    .progress
                    .is_none_or(|p| !matches!(p.phase, Phase::Commit));
            if can_cancel {
                line = line.child(control("cancel-job", "cancel", cx, |_, cx| {
                    power::cancel(cx, None)
                }));
            }
            d = d.child(line);
        }
        for (i, title) in hub(cx)
            .queue
            .iter()
            .map(Action::caption)
            .collect::<Vec<_>>()
            .into_iter()
            .enumerate()
        {
            d = d.child(
                row()
                    .child(small(t).flex_1().min_w_0().truncate().child(title))
                    .child(control(format!("stop-{i}"), "cancel", cx, move |_, cx| {
                        power::cancel(cx, Some(i))
                    })),
            );
        }
        d
    }
    pub(super) fn engines(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let mut d = col()
            .gap(px(8.))
            .flex_shrink_0()
            .child(self.jobs(cx))
            .child(rule(t));
        let selected = self.task;
        let mut tasks = row().flex_wrap();
        for task in TASKS {
            tasks = tasks.child(
                choice(task.key(), task == selected, cx, move |s, _, cx| {
                    s.task = task;
                    s.check_options(cx);
                })
                .child(msg(task.key())),
            );
        }
        let p = current(cx).engines.choice(selected).clone();
        d = d.child(tasks);
        let mut engines = row().flex_wrap();
        for e in power::entries(cx).into_iter().filter(|e| e.ready) {
            let id = e.id;
            engines = engines.child(
                choice(format!("use-{id}"), p.engine == id, cx, move |s, _, cx| {
                    edit(cx, |p| p.engines.choice_mut(s.task).engine = id.clone());
                    s.check_options(cx);
                })
                .max_w(px(216.))
                .child(div().truncate().child(e.name)),
            );
        }
        let plan = power::plan(cx, selected);
        if !plan.ready {
            d = d.child(div().text_color(rgb(t.warning)).child(msg("untrusted")));
        }
        d = d
            .child(engines)
            .child(
                row()
                    .flex_wrap()
                    .child(control("add", "add", cx, |s, cx| {
                        s.choose_engine_file(None, cx)
                    }))
                    .child(
                        choice("components-link", false, cx, |s, _, cx| {
                            s.go_to(("components", s.task, false), cx)
                        })
                        .child(label("components")),
                    )
                    .child(control("compare", "compare", cx, |s, cx| {
                        s.go_to(("benchmark", s.task, false), cx)
                    })),
            )
            .child(rule(t));
        let h = hub(cx);
        let latest = h.history.iter().find(|r| r.id == p.engine);
        let suggested = h.machine.suggestion(latest);
        d = d.child(
            row()
                .flex_wrap()
                .child(msg("profile"))
                .child(space())
                .child(small(t).child(format!("{} · {}", msg("recommended"), msg(suggested)))),
        );
        let mut profiles = row().flex_wrap();
        for profile in power::PROFILES {
            profiles = profiles.child(
                choice(profile, p.profile == profile, cx, move |s, _, cx| {
                    edit(cx, |p| {
                        p.engines.choice_mut(s.task).profile = profile.into()
                    });
                    s.check_options(cx);
                })
                .child(msg(profile)),
            );
        }
        d = d.child(profiles);
        let cap = hub(cx).caps.get(&p.engine);
        let mut summary = vec![if let Some(limit) = plan.depth {
            format!("{} {limit}", msg("depth"))
        } else {
            format!("{} {}", plan.ms, msg("ms"))
        }];
        if let Some(cap) = cap {
            for (name, value) in [
                ("Threads", plan.threads),
                ("Hash", plan.hash_mb),
                ("MultiPV", plan.multipv),
            ] {
                if cap.supports(name) {
                    summary.push(format!("{name} {value}"));
                }
            }
        }
        d = d.child(small(t).font_family(MONO).child(summary.join("  ·  ")));
        if p.profile == "custom" {
            for kind in [
                OptionKey::Threads,
                OptionKey::Hash,
                OptionKey::Lines,
                OptionKey::Depth,
                OptionKey::Time,
            ] {
                if matches!(kind, OptionKey::Time) && p.depth != 0 {
                    continue;
                }
                if let Some(line) = number(selected, kind, cx) {
                    d = d.child(line);
                }
            }
        }
        if plan.ready {
            d = d.child(
                row()
                    .flex_wrap()
                    .child(control("probe", "info", cx, |s, cx| {
                        let id = current(cx).engines.choice(s.task).engine.clone();
                        cx.global_mut::<power::Hub>().caps.remove(&id);
                        s.check_options(cx);
                    }))
                    .child(
                        small(t).flex_1().truncate().child(
                            hub(cx)
                                .caps
                                .get(&p.engine)
                                .map(|c| c.name.clone())
                                .unwrap_or_default(),
                        ),
                    ),
            );
            if let Some(c) = hub(cx).caps.get(&p.engine) {
                for opt in &c.options {
                    let span = if let Some((lo, hi)) = c.range(&opt.name) {
                        format!("{lo}–{hi}")
                    } else {
                        opt.kind.clone()
                    };
                    d = d.child(
                        row()
                            .child(
                                small(t)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(opt.name.clone()),
                            )
                            .child(small(t).font_family(MONO).child(span)),
                    );
                }
            }
        }
        for e in current(cx).engines.external.clone() {
            let trusted = hub(cx).approvals.iter().any(|a| a.external == e);
            d = d
                .child(rule(t))
                .child(div().child(e.name.clone()))
                .child(small(t).child(e.path.clone()))
                .child(
                    row()
                        .flex_wrap()
                        .child(job_button("forget", Action::Forget(e.clone()), cx))
                        .when(!trusted, |d| {
                            d.child(job_button("probe", Action::Add(e.path.into()), cx))
                        }),
                );
        }
        d
    }

    pub(super) fn components(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let h = hub(cx);
        let stock = h.machine.engine_size;
        let vision = crate::vision_package::disk_usage(cx);
        let available = h.inventory.free;
        let used = stock + vision + h.inventory.used;
        let mut d = col()
            .gap(px(9.))
            .flex_shrink_0()
            .child(
                row()
                    .flex_wrap()
                    .child(format!("{} · {}", msg("used"), bytes(used)))
                    .child(space())
                    .child(format!("{} · {}", msg("free"), bytes(available))),
            )
            .child(
                row()
                    .flex_wrap()
                    .child(
                        choice("openings-download", false, cx, |_, _, cx| {
                            crate::arena::download_openings(cx)
                        })
                        .child(tr("arena.download")),
                    )
                    .child(
                        choice("arena-open", false, cx, |_, _, cx| crate::arena::open(cx))
                            .child("Engine Arena"),
                    )
                    .child(control("updates", "check", cx, |_, cx| {
                        power::enqueue(cx, Action::Check)
                    }))
                    .child(control("directory", "folder", cx, |_, cx| {
                        cx.open_with_system(&hub(cx).root)
                    })),
            )
            .child(self.jobs(cx))
            .child(rule(t));
        d = d
            .child(
                row()
                    .child("Stockfish 19")
                    .child(space())
                    .child(small(t).child(msg("bundled")))
                    .child(small(t).font_family(MONO).child(bytes(stock))),
            )
            .child(crate::vision_package::panel(cx))
            .child(crate::study::components(cx));
        for pkg in components::catalog() {
            let id = pkg.id;
            let info = hub(cx)
                .inventory
                .installed
                .iter()
                .find(|i| i.id == id)
                .cloned();
            let update = hub(cx).updates.iter().any(|i| i == id);
            d = d
                .child(rule(t))
                .child(
                    row()
                        .flex_wrap()
                        .child(div().font_weight(FontWeight::MEDIUM).child(pkg.name))
                        .child(small(t).child(pkg.version))
                        .child(space())
                        .child(small(t).child(pkg.platform))
                        .child(small(t).child(pkg.license)),
                )
                .child(
                    row()
                        .flex_wrap()
                        .child(small(t).child(pkg.hardware))
                        .child(space())
                        .child(small(t).child(format!(
                            "{} {} · {} {}",
                            msg("download"),
                            bytes(pkg.bytes),
                            msg("size"),
                            bytes(pkg.installed_bytes())
                        ))),
                );
            if let Some(w) = pkg.weights {
                d = d.child(small(t).child(format!(
                    "{} · {} · {}",
                    msg("weights"),
                    w.name,
                    bytes(w.bytes)
                )));
            }
            if let Some(item) = &info {
                d = d.child(small(t).text_color(rgb(t.accent)).child(format!(
                    "✓ {} · {} · {}",
                    item.version,
                    bytes(item.bytes),
                    item.path.display()
                )));
            }
            let mut actions = row().flex_wrap();
            if !pkg.compatible() {
                actions = actions.child(
                    small(t)
                        .text_color(rgb(t.warning))
                        .child(tr("components.incompatible")),
                );
            } else if !hub(cx).busy(id) {
                if info.is_none() || update {
                    actions = actions.child(job_button(
                        if update { "update" } else { "install" },
                        Action::Install(id.into(), None),
                        cx,
                    ));
                }
                actions = actions.child(control(
                    format!("archive-{id}"),
                    "archive",
                    cx,
                    move |s, cx| s.choose_engine_file(Some(id), cx),
                ));
                if info.is_some() {
                    actions = actions.child(job_button("remove", Action::Remove(id.into()), cx));
                }
            }
            d = d.child(actions.child(space()).child(control(
                format!("source-{id}"),
                "source",
                cx,
                move |_, cx| cx.open_url(pkg.source),
            )));
        }
        d
    }
}
