//! Profile-scoped Vision controls. File access, inference checks and network
//! requests all run on the background executor.
use crate::{
    power::{bytes, msg},
    preferences::{store, theme},
    settings::{Settings, catalog::choice},
    theme::scaled as px,
};
use gazchess_components::{
    Error, Phase, Progress,
    vision::{self, Action, PACKAGE, Status},
};
use gazchess_i18n::{tr, tr_format};
use gazchess_vision::Runtime;
use gpui::{prelude::*, *};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// Called only in the dedicated command-line verification process.
pub(crate) fn check() -> Result<(), String> {
    let mut args = std::env::args_os().skip(2);
    let file = args.next();
    if args.next().is_some() {
        return Err("GazChess --check-vision [runtime]".into());
    }
    vision::check(file.as_deref().map(Path::new)).map_err(|e| e.key().to_owned())
}

enum Event {
    Progress(Progress),
    Done(Status, Option<Error>),
}

struct Job {
    cancel: Arc<AtomicBool>,
    events: mpsc::Receiver<Event>,
    progress: Option<Progress>,
    action: Option<Action>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

#[derive(Default)]
struct Manager {
    root: PathBuf,
    status: Status,
    job: Option<Job>,
    confirmation: Option<Action>,
    retry: Option<Action>,
    note: Option<&'static str>,
}

impl Global for Manager {}

impl Manager {
    fn mutating(&self) -> bool {
        self.job.as_ref().is_some_and(|job| {
            matches!(
                job.action,
                Some(Action::Install(_) | Action::Restore | Action::Disable)
            )
        })
    }
}

pub(crate) fn busy(cx: &App) -> bool {
    cx.try_global::<Manager>().is_some_and(Manager::mutating)
}

pub(crate) fn install(cx: &mut App) {
    let root = store(cx).paths().data.join("components");
    cx.set_global(Manager {
        root,
        ..Default::default()
    });
    refresh(cx);
}

pub(crate) fn refresh(cx: &mut App) {
    start(None, cx);
}

pub(crate) fn available(cx: &App) -> bool {
    let m = cx.global::<Manager>();
    m.job.is_none() && m.status.available()
}

pub(crate) fn disk_usage(cx: &App) -> u64 {
    cx.global::<Manager>().status.bytes
}

fn start(action: Option<Action>, cx: &mut App) {
    if cx.global::<Manager>().job.is_some() {
        return;
    }
    if action.is_some() && crate::vision::busy(cx) {
        cx.global_mut::<Manager>().note = Some("vision_package.busy");
        return;
    }
    let manager = cx.global_mut::<Manager>();
    manager.confirmation = None;
    manager.retry = None;
    manager.note = None;
    let root = manager.root.clone();
    let (tx, events) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    manager.job = Some(Job {
        cancel: cancel.clone(),
        events,
        progress: None,
        action: action.clone(),
    });
    cx.background_spawn(async move {
        let err = action.as_ref().and_then(|a| {
            vision::perform(&root, a, &cancel, |p| {
                let _ = tx.send(Event::Progress(p));
            })
            .err()
        });
        let (mut status, err) = match vision::inspect(&root) {
            Ok(status) => (status, err),
            Err(error) => (Status::default(), Some(error)),
        };
        if matches!(action, Some(Action::Check)) && err == Some(Error::Probe) {
            status.runtime = None;
        }
        let _ = tx.send(Event::Done(status, err));
    })
    .detach();
    cx.refresh_windows();
}

pub(crate) fn poll(cx: &mut App) {
    let m = cx.global_mut::<Manager>();
    let Some(job) = m.job.as_mut() else { return };
    let mut dirty = false;
    for _ in 0..256 {
        match job.events.try_recv() {
            Ok(Event::Progress(p)) => {
                job.progress = Some(p);
                dirty = true;
            }
            Ok(Event::Done(status, err)) => {
                m.status = status;
                m.note = match err {
                    Some(Error::Probe) => Some("vision_package.failed"),
                    Some(e) => Some(e.key()),
                    None => job.action.as_ref().map(|_| "power.complete"),
                };
                if err.is_some() {
                    m.retry = job.action.clone();
                }
                m.job = None;
                dirty = true;
                break;
            }
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => {
                m.note = Some("components.io");
                m.job = None;
                dirty = true;
                break;
            }
        }
    }
    if dirty {
        if m.job.is_none() && m.note == Some("power.complete") {
            crate::alerts::post("experience.installed", cx);
        }
        cx.refresh_windows();
    }
}

fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .flex_shrink_0()
}

fn button(key: &'static str, action: Action, cx: &mut Context<Settings>) -> Stateful<Div> {
    choice(
        format!("vision-package-{key}"),
        false,
        cx,
        move |_, _, cx| match action {
            Action::Check | Action::Restore => start(Some(action.clone()), cx),
            _ => cx.global_mut::<Manager>().confirmation = Some(action.clone()),
        },
    )
    .child(tr(key))
}

fn pick(cx: &mut Context<Settings>) {
    let selected = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(msg("archive").into()),
    });
    cx.spawn(async move |view, cx| {
        if let Ok(result) = selected.await {
            let _ = view.update(cx, |_, cx| {
                let m = cx.global_mut::<Manager>();
                match result {
                    Ok(Some(paths)) if paths.len() == 1 => {
                        m.confirmation = Some(Action::Install(paths.into_iter().next()));
                    }
                    Err(_) => m.note = Some("components.io"),
                    _ => {}
                }
                cx.notify();
            });
        }
    })
    .detach();
}

fn progress_text(progress: Option<Progress>) -> String {
    let Some(p) = progress else {
        return msg("verify").into();
    };
    let label = match p.phase {
        Phase::Download => msg("download"),
        Phase::Verify => msg("verify"),
        Phase::Extract => msg("extract"),
        Phase::Probe => tr("vision_package.check"),
        Phase::Commit => msg("commit"),
    };
    if p.total > 1 {
        format!("{label} · {}% · {}", p.done * 100 / p.total, bytes(p.total))
    } else {
        label.into()
    }
}

fn vision_info() -> String {
    tr_format(
        "vision_package.info",
        &[
            ("model", "Fenshot 0.1.6"),
            ("runtime", "ONNX Runtime 1.32.0"),
            ("device", "CPU"),
        ],
    )
}

pub(crate) fn panel(cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let small = || div().text_size(px(11.5)).text_color(rgb(t.subtle));
    let m = cx.global::<Manager>();
    let status = m.status.clone();
    let retry = m.retry.clone();
    let pending = m.confirmation.clone();
    let bundled = matches!(status.runtime, Some(Runtime::Bundled));
    let mut panel = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(6.))
        .border_t_1()
        .border_color(rgb(t.rule))
        .pt(px(9.))
        .child(
            row()
                .child(div().font_weight(FontWeight::MEDIUM).child(PACKAGE.name))
                .child(small().child(PACKAGE.version))
                .child(div().flex_1())
                .child(small().child(PACKAGE.platform))
                .child(small().child(PACKAGE.license)),
        )
        .child(
            row()
                .child(small().child(vision_info()))
                .child(div().flex_1())
                .child(small().child(format!(
                    "{} {} · {} {}",
                    msg("download"),
                    bytes(PACKAGE.bytes),
                    msg("size"),
                    bytes(PACKAGE.installed_bytes())
                ))),
        );
    if let Some(job) = &m.job {
        let mut line = row().child(progress_text(job.progress));
        if busy(cx) || matches!(job.action, Some(Action::Check)) {
            let cancel = job.cancel.clone();
            line = line.child(
                choice("vision-package-stop", false, cx, move |_, _, _| {
                    cancel.store(true, Ordering::Release);
                })
                .child(msg("cancel")),
            );
        }
        return panel.child(line);
    }
    if let Some(key) = m.note {
        panel = panel.child(
            small()
                .text_color(rgb(if key == "power.complete" {
                    t.accent
                } else {
                    t.warning
                }))
                .child(tr(key)),
        );
    }
    if let Some(error) = status.cleanup
        && m.note != Some(error.key())
    {
        panel = panel.child(small().text_color(rgb(t.warning)).child(tr(error.key())));
    }
    let label = match status.runtime {
        Some(Runtime::Bundled) => format!("{} · {}", tr("vision_package.ready"), msg("bundled")),
        Some(Runtime::Profile(_)) => format!(
            "{} · {}",
            tr("vision_package.ready"),
            tr("vision_package.profile")
        ),
        Some(Runtime::Disabled) => tr("vision_package.disabled").into(),
        None => tr("vision_package.missing").into(),
    };
    if status.restart {
        return panel.child(
            div()
                .text_color(rgb(t.warning))
                .child(tr("vision_package.restart")),
        );
    }
    panel = panel.child(
        small()
            .text_color(rgb(if status.available() {
                t.accent
            } else {
                t.warning
            }))
            .child(label),
    );
    if crate::vision::busy(cx) {
        return panel.child(small().child(tr("vision_package.busy")));
    }
    if let Some(action) = pending {
        let remove = matches!(action, Action::Disable);
        if let Action::Install(ref file) = action {
            let origin = file
                .as_ref()
                .map_or_else(|| PACKAGE.filename.to_owned(), |p| p.display().to_string());
            panel = panel
                .child(small().child(origin.replace('\\', "\\\u{200B}").replace('/', "/\u{200B}")))
                .child(small().child(format!(
                    "SHA-256 · {}\u{200B}{}",
                    &PACKAGE.sha256[..32],
                    &PACKAGE.sha256[32..]
                )));
        }
        return panel
            .child(tr(if remove {
                "vision_package.remove"
            } else {
                "vision_package.confirm"
            }))
            .child(
                row()
                    .child(
                        choice("vision-package-no", false, cx, |_, _, cx| {
                            cx.global_mut::<Manager>().confirmation = None
                        })
                        .child(msg("cancel")),
                    )
                    .child(
                        choice("vision-package-yes", true, cx, move |_, _, cx| {
                            start(Some(action.clone()), cx)
                        })
                        .child(msg(if remove {
                            "remove"
                        } else {
                            "install"
                        })),
                    ),
            );
    }
    let mut actions = row();
    if let Some(action) = retry {
        actions = actions.child(button("power.retry", action, cx));
    }
    if status.available() {
        actions = actions.child(button("vision_package.check", Action::Check, cx));
    }
    if !bundled && status.bundled_ok {
        actions = actions.child(button("vision_package.restore", Action::Restore, cx));
    }
    actions = actions
        .child(button("power.download", Action::Install(None), cx))
        .child(
            choice("vision-package-archive", false, cx, |_, _, cx| pick(cx)).child(msg("archive")),
        );
    if !matches!(status.runtime, Some(Runtime::Disabled)) {
        actions = actions.child(button("power.remove", Action::Disable, cx));
    }
    panel.child(
        actions.child(
            choice("vision-package-source", false, cx, |_, _, cx| {
                cx.open_url(PACKAGE.source)
            })
            .child(msg("source")),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::{Action, Job, Manager, vision_info};
    use std::sync::{Arc, atomic::AtomicBool, mpsc};

    #[test]
    fn busy_tracks_profile_mutations_until_the_job_finishes() {
        let mut manager = Manager::default();
        assert!(!manager.mutating());
        manager.confirmation = Some(Action::Install(None));
        assert!(!manager.mutating());
        for (action, busy) in [
            (None, false),
            (Some(Action::Check), false),
            (Some(Action::Install(None)), true),
            (Some(Action::Restore), true),
            (Some(Action::Disable), true),
        ] {
            let (_tx, events) = mpsc::channel();
            manager.job = Some(Job {
                cancel: Arc::new(AtomicBool::new(false)),
                events,
                progress: None,
                action,
            });
            assert_eq!(manager.mutating(), busy);
            manager.job = None;
            assert!(!manager.mutating());
        }
    }

    #[test]
    fn vision_info_preserves_runtime_names_and_versions_in_every_locale() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let original = gazchess_i18n::language();
        for locale in gazchess_i18n::LANGUAGES {
            gazchess_i18n::set_language(locale);
            let info = vision_info();
            for value in ["Fenshot 0.1.6", "ONNX Runtime 1.32.0", "CPU"] {
                assert!(info.contains(value), "{locale}: {info}");
            }
        }
        gazchess_i18n::set_language(original);
    }
}
