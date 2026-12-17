//! Application releases are independent of engine/component updates.
//! Only a user-confirmed, prepared plan can reach after_exit().
mod apply;
mod archive;
mod feed;
mod transfer;
mod view;

use crate::preferences::{current, store};
use apply::{Prepared, Site};
use feed::Release;
use gazchess_i18n::tr;
use gpui::{App, AppContext, Global};
use serde::{Deserialize, Serialize};
use std::sync::{
    Mutex,
    mpsc::{self, Receiver, TryRecvError},
};
use transfer::Worker;

pub(crate) use view::{panel, searchable};
type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
enum Error {
    Network,
    Unavailable,
    Metadata,
    Integrity,
    Io,
    Path,
    Archive,
    Probe,
    Restore,
    Launcher,
    Cancel,
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}
impl Error {
    fn key(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Unavailable => "unavailable",
            Self::Metadata => "metadata",
            Self::Integrity => "integrity",
            Self::Io => "io",
            Self::Path => "path",
            Self::Archive => "bad_archive",
            Self::Probe => "probe",
            Self::Restore => "restore",
            Self::Launcher => "launcher",
            Self::Cancel => "cancelled",
        }
    }
}

fn msg(key: &str) -> &'static str {
    tr(&format!("updates.{key}"))
}

enum Event {
    Found(Option<Release>),
    Downloaded,
    Prepared(Box<Prepared>),
}
struct Job {
    events: Receiver<Result<Event>>,
    worker: Worker,
    progress: u64,
    phase: &'static str,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.worker.cancel();
    }
}

type History = Receiver<(Option<Release>, Option<Error>)>;
struct State {
    site: Site,
    smoke: bool,
    nightly: bool,
    history: Option<History>,
    job: Option<Job>,
    offer: Option<Release>,
    rollback: Option<Release>,
    ready: bool,
    confirmation: Option<bool>,
    status: Option<&'static str>,
    problem: Option<&'static str>,
}

impl Global for State {}

static EXIT: Mutex<Option<Box<Prepared>>> = Mutex::new(None);

pub(crate) fn install(cx: &mut App, smoke: bool) {
    let site = Site {
        root: store(cx).paths().data.join("updates"),
        portable: store(cx).portable(),
    };
    let history = if smoke {
        None
    } else {
        let site = site.clone();
        let (tx, rx) = mpsc::channel();
        cx.background_spawn(async move {
            let _ = tx.send(site.history());
        })
        .detach();
        Some(rx)
    };
    let settings = &current(cx).experience;
    let nightly = settings.channel == "nightly";
    let automatic = settings.check_updates;
    cx.set_global(State {
        site,
        history,
        smoke,
        nightly,
        job: None,
        offer: None,
        rollback: None,
        ready: false,
        confirmation: None,
        status: None,
        problem: None,
    });
    if automatic && !smoke {
        check(cx);
    }
}

fn dispatch(
    cx: &mut App,
    phase: &'static str,
    run: impl FnOnce(Site, &Worker) -> Result<Event> + Send + 'static,
) {
    let state = cx.global_mut::<State>();
    if state.job.is_some() {
        return;
    }
    let site = state.site.clone();
    let worker = Worker::new(state.smoke);
    let (tx, events) = mpsc::channel();
    state.job = Some(Job {
        events,
        worker: worker.clone(),
        progress: 0,
        phase,
    });
    state.confirmation = None;
    state.status = None;
    state.problem = None;
    cx.background_spawn(async move {
        let _ = tx.send(run(site, &worker));
    })
    .detach();
    cx.refresh_windows();
}

pub(crate) fn check(cx: &mut App) {
    let nightly = current(cx).experience.channel == "nightly";
    let state = cx.global_mut::<State>();
    if state.job.is_some() {
        return;
    }
    state.offer = None;
    state.ready = false;
    state.nightly = nightly;
    dispatch(cx, "checking", move |site, worker| {
        transfer::latest(nightly, site.portable, worker).map(Event::Found)
    });
}

fn download(cx: &mut App) {
    if cx.global::<State>().smoke {
        return;
    }
    let Some(release) = cx.global::<State>().offer.clone() else {
        return;
    };
    dispatch(cx, "downloading", move |site, worker| {
        site.fetch(&release, worker)?;
        Ok(Event::Downloaded)
    });
}

fn confirm(cx: &mut App) {
    let state = cx.global::<State>();
    if state.smoke {
        return;
    }
    let Some(undo) = state.confirmation else {
        return;
    };
    if state.nightly != (current(cx).experience.channel == "nightly") {
        return;
    }
    let Some(release) = (if undo {
        &state.rollback
    } else if state.ready {
        &state.offer
    } else {
        return;
    })
    .clone() else {
        return;
    };
    dispatch(cx, "preparing", move |site, worker| {
        site.prepare(release, undo, worker)
            .map(Box::new)
            .map(Event::Prepared)
    });
}

fn cancel(cx: &mut App) {
    let state = cx.global_mut::<State>();
    state.confirmation = None;
    if let Some(job) = state.job.as_ref() {
        job.worker.cancel();
    }
}

fn dispose(cx: &App, event: impl Send + 'static) {
    // TempDir destructors can remove an entire staged distribution.
    cx.background_spawn(async move {
        drop(event);
    })
    .detach();
}

pub(crate) fn poll(cx: &mut App) -> Option<String> {
    let settings = &current(cx).experience;
    let nightly = settings.channel == "nightly";
    let auto = settings.download_updates;
    let notify = settings.notify_updates;
    let state = cx.global_mut::<State>();
    let mut dirty = false;
    if state.nightly != nightly {
        state.nightly = nightly;
        state.offer = None;
        state.confirmation = None;
        state.ready = false;
        state.problem = None;
        state.status = None;
        if let Some(job) = &state.job {
            job.worker.cancel();
        }
        dirty = true;
    }
    if let Some(rx) = &state.history
        && let Ok((old, error)) = rx.try_recv()
    {
        state.history = None;
        state.rollback = old;
        if let Some(err) = error {
            state.problem = Some(err.key());
        }
        dirty = true;
    }
    let event = state.job.as_mut().and_then(|job| {
        let p = job.worker.percent();
        dirty |= p != job.progress;
        job.progress = p;
        match job.events.try_recv() {
            Ok(reply) => Some(reply),
            Err(TryRecvError::Disconnected) => Some(Err(Error::Io)),
            Err(TryRecvError::Empty) => None,
        }
    });
    let Some(event) = event else {
        if dirty {
            cx.refresh_windows();
        }
        return None;
    };
    if state
        .job
        .take()
        .is_some_and(|job| job.worker.check().is_err())
    {
        state.status = Some("cancelled");
        dispose(cx, event);
        cx.refresh_windows();
        return None;
    }
    let mut note = None;
    match event {
        Err(err) => state.problem = Some(err.key()),
        Ok(Event::Found(None)) => state.status = Some("current"),
        Ok(Event::Found(Some(release))) => {
            if notify {
                note = Some(format!("{} · {}", msg("available"), release.build.title()));
            }
            state.offer = Some(release);
            state.status = Some("available");
            if auto {
                download(cx);
            }
        }
        Ok(Event::Downloaded) => {
            state.ready = true;
            state.status = Some("ready");
        }
        Ok(Event::Prepared(plan)) => {
            // poll() runs inside Workbench::tick. Inspect unsaved changes
            // only after that Workbench is readable through its WindowHandle.
            cx.defer(move |cx| {
                if !crate::preferences::installed(cx)
                    || nightly != (current(cx).experience.channel == "nightly")
                {
                    dispose(cx, plan);
                    return;
                }
                if crate::request_update_exit(cx) {
                    *EXIT.lock().unwrap() = Some(plan);
                } else {
                    dispose(cx, plan);
                    cx.global_mut::<State>().problem = Some("busy");
                    cx.refresh_windows();
                }
            });
        }
    }
    cx.refresh_windows();
    note
}

pub(crate) fn after_exit() -> Option<impl FnOnce()> {
    let prepared = EXIT.lock().ok()?.take()?;
    prepared.apply()
}

/// Exercise the real check worker, GPUI event pump and Settings state in
/// the isolated smoke session. Transport fails before constructing HTTP.
pub(crate) async fn smoke(cx: &mut gpui::AsyncApp) -> std::result::Result<(), String> {
    use crate::preferences::edit;
    use std::time::{Duration, Instant};
    let previous = cx
        .update(|cx| {
            cx.global::<State>()
                .smoke
                .then(|| current(cx).experience.clone())
        })
        .ok_or("updates smoke requires an isolated profile")?;
    let mut valid = true;
    for channel in ["nightly", "stable"] {
        cx.update(|cx| {
            edit(cx, |p| {
                p.experience.channel = channel.into();
                p.experience.check_updates = channel == "nightly";
                p.experience.download_updates = channel == "stable";
                p.experience.notify_updates = channel == "nightly";
            });
            check(cx);
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(20))
                .await;
            if cx.update(|cx| cx.global::<State>().job.is_none()) || Instant::now() >= deadline {
                break;
            }
        }
        valid &= cx.update(|cx| {
            let s = cx.global::<State>();
            let prefs = &current(cx).experience;
            s.nightly == (channel == "nightly")
                && s.job.is_none()
                && s.problem == Some("network")
                && s.offer.is_none()
                && !s.ready
                && s.confirmation.is_none()
                && prefs.check_updates == (channel == "nightly")
                && prefs.download_updates == (channel == "stable")
                && prefs.notify_updates == (channel == "nightly")
        });
        cx.background_executor()
            .timer(Duration::from_millis(70))
            .await;
    }
    cx.update(|cx| {
        edit(cx, |p| p.experience = previous);
        cx.global_mut::<State>().problem = None;
    });
    if !valid {
        return Err("offline update check affected application state".into());
    }
    Ok(())
}
