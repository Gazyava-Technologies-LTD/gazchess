//! Serial component operations. The path chosen in the confirmation dialog
//! is carried through the queue and is never read back from editable TOML.
use super::*;
use components::{Progress, Source};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

#[derive(Clone, Debug)]
pub enum Action {
    Check,
    Install(String, Option<PathBuf>),
    Remove(String),
    Add(PathBuf),
    Forget(ExternalEngine),
    Probe(Entry),
}
impl Action {
    pub fn id(&self) -> &str {
        match self {
            Self::Check | Self::Add(_) => "",
            Self::Install(id, _) | Self::Remove(id) => id,
            Self::Forget(e) => &e.id,
            Self::Probe(e) => &e.id,
        }
    }
    pub fn caption(&self) -> String {
        match self {
            Self::Check => msg("check").into(),
            Self::Install(id, _) => format!("{} · {id}", msg("install")),
            Self::Remove(id) => format!("{} · {id}", msg("remove")),
            Self::Add(p) => format!("UCI · {}", p.display()),
            Self::Forget(e) => format!("{} · {}", msg("forget"), e.name),
            Self::Probe(e) => format!("UCI · {}", e.name),
        }
    }
    fn mutation(&self) -> bool {
        matches!(self, Self::Install(..) | Self::Remove(_) | Self::Forget(_))
    }
}

enum Change {
    Inventory(Inventory, Vec<String>),
    Approve(Approval),
    Forget(ExternalEngine),
    Caps(String, Capabilities),
}
enum Event {
    Progress(Progress),
    Finish(Result<Change, String>),
}
pub struct Running {
    pub action: Action,
    pub progress: Option<Progress>,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Event>,
}
impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
impl Hub {
    pub fn busy(&self, id: &str) -> bool {
        self.running
            .as_ref()
            .map(|j| &j.action)
            .into_iter()
            .chain(self.queue.iter())
            .any(|j| j.mutation() && j.id() == id)
    }
}
pub fn enqueue(cx: &mut App, action: Action) {
    if action.mutation() && in_use(action.id(), cx) {
        cx.global_mut::<Hub>().feedback = Some("power.assigned".into());
        cx.refresh_windows();
        return;
    }
    let h = cx.global_mut::<Hub>();
    if h.running
        .as_ref()
        .map(|r| &r.action)
        .into_iter()
        .chain(h.queue.iter())
        .any(|a| {
            a.id() == action.id() && std::mem::discriminant(a) == std::mem::discriminant(&action)
        })
    {
        return;
    }
    h.failed = None;
    h.feedback = None;
    h.queue.push_back(action);
    cx.refresh_windows();
}

pub fn cancel(cx: &mut App, index: Option<usize>) {
    let h = cx.global_mut::<Hub>();
    if let Some(i) = index {
        h.queue.remove(i);
    } else if let Some(job) = &h.running {
        job.stop.store(true, Ordering::Release);
    }
    cx.refresh_windows();
}

fn perform(
    action: Action,
    root: &Path,
    trust: &Path,
    stop: &AtomicBool,
    tx: &mpsc::Sender<Event>,
) -> Result<Change, String> {
    let error = |e: components::Error| e.key().to_owned();
    if stop.load(Ordering::Acquire) {
        return Err("components.cancelled".into());
    }
    match action {
        Action::Install(id, file) => {
            let src = file.as_deref().map_or(Source::Download, Source::Archive);
            components::install(root, &id, src, stop, |p| {
                let _ = tx.send(Event::Progress(p));
            })
            .map_err(error)?;
        }
        Action::Check => {}
        Action::Remove(id) => components::remove(root, &id).map_err(error)?,
        Action::Add(path) => return verify(&path, None, trust).map(Change::Approve),
        Action::Forget(e) => {
            let permission = trusted_file(trust, &e);
            if let Err(e) = std::fs::remove_file(permission)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(e.to_string());
            }
            return Ok(Change::Forget(e));
        }
        Action::Probe(e) => {
            let p = e.path.unwrap_or_else(uci::bundled_path);
            if !e.ready {
                return Err("power.untrusted".into());
            }
            return match e.sha {
                Some(sha) => uci::probe_verified(&p, &sha),
                None => uci::probe(&p),
            }
            .map(|cap| Change::Caps(e.id, cap));
        }
    }
    let inventory = components::inventory(root).map_err(error)?;
    let updates = components::check_updates(root)
        .map_err(error)?
        .into_iter()
        .map(|p| p.id.to_owned())
        .collect();
    Ok(Change::Inventory(inventory, updates))
}

fn start(cx: &mut App) {
    let h = cx.global_mut::<Hub>();
    if h.running.is_some() || !h.loaded {
        return;
    }
    let Some(action) = h.queue.pop_front() else {
        return;
    };
    if action.mutation() && in_use(action.id(), cx) {
        cx.global_mut::<Hub>().feedback = Some("power.assigned".into());
        cx.refresh_windows();
        return;
    }
    let h = cx.global_mut::<Hub>();
    let root = h.root.clone();
    let trust = h.trust.clone();
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    h.running = Some(Running {
        action: action.clone(),
        progress: None,
        stop: stop.clone(),
        rx,
    });
    cx.background_spawn(async move {
        let result = perform(action, &root, &trust, &stop, &tx);
        let _ = tx.send(Event::Finish(result));
    })
    .detach();
    cx.refresh_windows();
}

fn finish(result: Result<Change, String>, cx: &mut App) {
    let h = cx.global_mut::<Hub>();
    let Some(job) = h.running.take() else { return };
    let notify = result.is_ok() && matches!(job.action, Action::Install(..) | Action::Add(_));
    h.feedback = Some("power.complete".into());
    h.revision += 1;
    match result {
        Ok(Change::Inventory(inv, updates)) => {
            if matches!(job.action, Action::Check) && updates.is_empty() {
                h.feedback = Some("power.current".into());
            }
            h.caps.remove(job.action.id());
            h.inventory = inv;
            h.updates = updates;
        }
        Ok(Change::Approve(mut a)) => {
            if let Some(record) = current(cx)
                .engines
                .external
                .iter()
                .find(|e| e.path == a.external.path)
            {
                a.external.id = record.id.clone();
            }
            let h = cx.global_mut::<Hub>();
            let entry = a.external.clone();
            h.caps.insert(entry.id.clone(), a.capabilities.clone());
            h.approvals.retain(|a| a.external.id != entry.id);
            h.approvals.push(a);
            crate::preferences::edit(cx, |p| {
                p.engines.external.retain(|e| e.id != entry.id);
                p.engines.external.push(entry);
            });
        }
        Ok(Change::Forget(e)) => {
            h.approvals.retain(|a| a.external.id != e.id);
            h.caps.remove(&e.id);
            crate::preferences::edit(cx, |p| {
                if p.engines.name == e.id {
                    p.engines.name = super::BUNDLED.into();
                }
                p.engines.external.retain(|x| *x != e);
            });
        }
        Ok(Change::Caps(id, caps)) => {
            h.caps.insert(id, caps);
            h.feedback = None;
        }
        Err(error) => {
            h.feedback = Some(error);
            if !matches!(job.action, Action::Probe(_)) {
                h.failed = Some(job.action.clone());
            }
        }
    }
    if notify {
        crate::alerts::post("experience.installed", cx);
    }
    cx.refresh_windows();
}
pub(super) fn poll(cx: &mut App) {
    if hub(cx).running.is_none() {
        if !hub(cx).queue.is_empty() {
            start(cx);
        }
        return;
    }
    let h = cx.global_mut::<Hub>();
    let job = h.running.as_mut().unwrap();
    let mut dirty = false;
    for _ in 0..256 {
        match job.rx.try_recv() {
            Ok(Event::Progress(p)) => {
                job.progress = Some(p);
                dirty = true;
            }
            Ok(Event::Finish(done)) => {
                finish(done, cx);
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                finish(Err("components.io".into()), cx);
                return;
            }
            Err(mpsc::TryRecvError::Empty) => break,
        }
    }
    if dirty {
        cx.refresh_windows();
    }
}
