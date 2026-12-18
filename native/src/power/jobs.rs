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
    Approve(Approval, PathBuf),
    Forget(ExternalEngine, PathBuf),
    Caps(Capabilities),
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
    pub(crate) fn adding_external(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|job| matches!(job.action, Action::Add(_)))
    }

    pub fn busy(&self, id: &str) -> bool {
        self.running
            .as_ref()
            .map(|j| &j.action)
            .into_iter()
            .chain(self.queue.iter())
            .any(|j| j.mutation() && j.id() == id)
    }
}
fn mutation_blocked(action: &Action, cx: &App) -> bool {
    match action {
        Action::Add(path) => {
            current(cx)
                .engines
                .external
                .iter()
                .any(|e| Path::new(&e.path) == path && in_use(&e.id, cx))
                || hub(cx)
                    .approvals
                    .iter()
                    .any(|a| a.canonical == *path && in_use(&a.external.id, cx))
        }
        _ => action.mutation() && in_use(action.id(), cx),
    }
}

pub fn enqueue(cx: &mut App, action: Action) {
    if mutation_blocked(&action, cx) {
        cx.global_mut::<Hub>().feedback = Some("power.assigned".into());
        cx.refresh_windows();
        return;
    }
    let h = cx.global_mut::<Hub>();
    if h.running
        .as_ref()
        .filter(|r| !r.stop.load(Ordering::Acquire))
        .map(|r| &r.action)
        .into_iter()
        .chain(h.queue.iter())
        .any(|a| match (a, &action) {
            (Action::Probe(queued), Action::Probe(request)) => matches_probe(request, queued),
            _ => {
                a.id() == action.id()
                    && std::mem::discriminant(a) == std::mem::discriminant(&action)
            }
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
    approved_path: Option<&Path>,
    reserved_paths: &[PathBuf],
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
        Action::Add(path) => {
            let canonical = canonical_engine(&path)?;
            if reserved_paths.contains(&canonical) {
                return Err("power.assigned".into());
            }
            return verify(&canonical, None, trust).map(|approval| Change::Approve(approval, path));
        }
        Action::Forget(e) => {
            let path = Path::new(&e.path);
            local_engine_path(path)?;
            let canonical = if let Some(approved) = approved_path {
                approved.to_owned()
            } else if trust_file(trust, path)
                .try_exists()
                .map_err(|e| e.to_string())?
            {
                path.to_owned()
            } else {
                match path.canonicalize() {
                    Ok(canonical) => canonical,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        let parent = path.parent().ok_or("power.bad_path")?;
                        match parent.canonicalize() {
                            Ok(parent) => parent.join(path.file_name().ok_or("power.bad_path")?),
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                                path.to_owned()
                            }
                            Err(err) => return Err(err.to_string()),
                        }
                    }
                    Err(err) => return Err(err.to_string()),
                }
            };
            local_engine_path(&canonical)?;
            revoke(trust, &canonical)?;
            // The revocation record blocks legacy fallback even if cleanup fails.
            let _ = std::fs::remove_file(legacy_file(trust, &e));
            return Ok(Change::Forget(e, canonical));
        }
        Action::Probe(e) => {
            if !e.ready {
                return Err("power.untrusted".into());
            }
            let path = e.path.unwrap_or_else(uci::bundled_path);
            let canonical = canonical_engine(&path)?;
            let cancelled = || stop.load(Ordering::Acquire);
            let caps = uci::probe_cancellable(&canonical, e.sha.as_deref(), &cancelled);
            if cancelled() {
                return Err("components.cancelled".into());
            }
            let caps = caps?;
            if canonical_engine(&path)? != canonical
                || e.sha
                    .as_deref()
                    .is_some_and(|sha| !digest(&canonical).is_ok_and(|(actual, _)| actual == sha))
            {
                return Err("power.untrusted".into());
            }
            return Ok(Change::Caps(caps));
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

fn matches_probe(request: &Entry, active: &Entry) -> bool {
    active.ready
        && request.id == active.id
        && request.path == active.path
        && request.sha == active.sha
}

fn active_probe(request: &Entry, cx: &App) -> bool {
    TASKS
        .iter()
        .any(|&task| current(cx).engines.choice(task).engine == request.id)
        && entries(cx)
            .iter()
            .any(|entry| matches_probe(request, entry))
}

pub(super) fn invalidate_probes(cx: &mut App) {
    let h = hub(cx);
    if let Some(job) = &h.running
        && let Action::Probe(entry) = &job.action
        && !active_probe(entry, cx)
    {
        job.stop.store(true, Ordering::Release);
    }
    let queue = std::mem::take(&mut cx.global_mut::<Hub>().queue);
    cx.global_mut::<Hub>().queue = queue
        .into_iter()
        .filter(|action| !matches!(action, Action::Probe(entry) if !active_probe(entry, cx)))
        .collect();
}

fn start(cx: &mut App) {
    let h = cx.global_mut::<Hub>();
    if h.running.is_some() || !h.loaded {
        return;
    }
    let Some(action) = h.queue.pop_front() else {
        return;
    };
    if matches!(&action, Action::Probe(entry) if !active_probe(entry, cx)) {
        return;
    }
    if mutation_blocked(&action, cx) {
        cx.global_mut::<Hub>().feedback = Some("power.assigned".into());
        cx.refresh_windows();
        return;
    }
    let reserved_paths = if matches!(action, Action::Add(_)) {
        hub(cx)
            .approvals
            .iter()
            .filter(|a| in_use(&a.external.id, cx))
            .map(|a| a.canonical.clone())
            .collect()
    } else {
        Vec::new()
    };
    let h = cx.global_mut::<Hub>();
    let root = h.root.clone();
    let trust = h.trust.clone();
    let approved_path = match &action {
        Action::Forget(e) => h
            .approvals
            .iter()
            .find(|a| a.external == *e)
            .map(|a| a.canonical.clone()),
        _ => None,
    };
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    h.running = Some(Running {
        action: action.clone(),
        progress: None,
        stop: stop.clone(),
        rx,
    });
    cx.background_spawn(async move {
        let result = perform(
            action,
            &root,
            &trust,
            approved_path.as_deref(),
            &reserved_paths,
            &stop,
            &tx,
        );
        let _ = tx.send(Event::Finish(result));
    })
    .detach();
    cx.refresh_windows();
}

fn finish(result: Result<Change, String>, cx: &mut App) {
    let Some(job) = cx.global_mut::<Hub>().running.take() else {
        return;
    };
    if let Action::Probe(entry) = &job.action
        && (job.stop.load(Ordering::Acquire) || !active_probe(entry, cx))
    {
        cx.refresh_windows();
        return;
    }
    let h = cx.global_mut::<Hub>();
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
        Ok(Change::Approve(mut a, selected)) => {
            let prior = h
                .approvals
                .iter()
                .find(|old| old.canonical == a.canonical)
                .map(|old| old.external.id.clone());
            if let Some(record) = current(cx)
                .engines
                .external
                .iter()
                .find(|e| e.path == a.external.path || Path::new(&e.path) == selected)
            {
                a.external.id = record.id.clone();
            } else if let Some(id) = prior {
                a.external.id = id;
            }
            let h = cx.global_mut::<Hub>();
            let entry = a.external.clone();
            let superseded: Vec<_> = h
                .approvals
                .iter()
                .filter(|old| old.canonical == a.canonical || old.external.id == entry.id)
                .map(|old| old.external.id.clone())
                .collect();
            for id in &superseded {
                h.caps.remove(id);
            }
            h.caps.insert(entry.id.clone(), a.capabilities.clone());
            h.approvals
                .retain(|old| !superseded.contains(&old.external.id));
            h.approvals.push(a);
            crate::preferences::edit(cx, |p| {
                p.engines
                    .external
                    .retain(|e| e.id != entry.id && !superseded.contains(&e.id));
                p.engines.external.push(entry);
            });
        }
        Ok(Change::Forget(e, canonical)) => {
            let mut ids = vec![e.id.clone()];
            h.approvals.retain(|a| {
                if a.canonical == canonical {
                    ids.push(a.external.id.clone());
                    false
                } else {
                    a.external.id != e.id
                }
            });
            for id in &ids {
                h.caps.remove(id);
            }
            crate::preferences::edit(cx, |p| {
                if ids.contains(&p.engines.name) {
                    p.engines.name = super::BUNDLED.into();
                }
                p.engines.external.retain(|x| !ids.contains(&x.id));
            });
        }
        Ok(Change::Caps(caps)) => {
            h.caps.insert(job.action.id().to_owned(), caps);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        Entry {
            id: "user-uci".into(),
            name: "Fixture".into(),
            path: Some("first-engine".into()),
            sha: Some("1".repeat(64)),
            size: 0,
            ready: true,
            hardware: String::new(),
            version: String::new(),
            weights: None,
        }
    }

    #[test]
    fn stale_probe_cannot_match_replaced_path_or_hash() {
        let request = entry();
        let mut active = request.clone();
        assert!(matches_probe(&request, &active));
        active.sha = Some("2".repeat(64));
        assert!(!matches_probe(&request, &active));
        active.sha.clone_from(&request.sha);
        active.path = Some("second-engine".into());
        assert!(!matches_probe(&request, &active));
    }

    #[test]
    fn cancelled_probe_does_not_deduplicate_reselection() {
        crate::tests::run_headless_test(|cx| {
            cx.set_global(Hub::default());
            let request = entry();
            let (_tx, rx) = mpsc::channel();
            cx.global_mut::<Hub>().running = Some(Running {
                action: Action::Probe(request.clone()),
                progress: None,
                stop: Arc::new(AtomicBool::new(false)),
                rx,
            });
            enqueue(cx, Action::Probe(request.clone()));
            assert!(hub(cx).queue.is_empty());
            cancel(cx, None);
            let mut other = entry();
            other.id = "other-uci".into();
            enqueue(cx, Action::Probe(other));
            enqueue(cx, Action::Probe(request.clone()));
            assert_eq!(
                hub(cx).queue.iter().map(Action::id).collect::<Vec<_>>(),
                ["other-uci", &request.id]
            );
        });
    }

    #[test]
    fn forget_revokes_approval_even_after_the_engine_folder_disappears() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("engine");
        let file = root.join("uci");
        let trust = dir.path().join("trusted-uci");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(&file, "fixture").unwrap();
        let path = canonical_engine(&file).unwrap();
        let external = ExternalEngine {
            id: "user-uci".into(),
            name: "Fixture".into(),
            path: path.to_str().unwrap().into(),
            sha256: digest(&path).unwrap().0,
        };
        write_trust(&trust, &path, &external.sha256).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&root).unwrap();
        let (tx, _) = mpsc::channel();
        perform(
            Action::Forget(external.clone()),
            dir.path(),
            &trust,
            None,
            &[],
            &AtomicBool::new(false),
            &tx,
        )
        .unwrap();
        std::fs::create_dir(&root).unwrap();
        std::fs::write(&file, "fixture").unwrap();
        assert_eq!(
            verify(&path, Some(&external), &trust).unwrap_err(),
            "power.untrusted"
        );
    }

    #[test]
    fn forget_revokes_legacy_approval_and_removes_deleted_engine_from_settings() {
        forget_legacy_approval(false);
    }

    #[test]
    fn forget_clears_cached_trust_when_legacy_cleanup_fails() {
        forget_legacy_approval(true);
    }

    fn forget_legacy_approval(block_cleanup: bool) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("engine");
        let file = root.join("uci");
        let trust = dir.path().join("trusted-uci");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(&file, "fixture").unwrap();
        std::fs::create_dir(&trust).unwrap();
        let external = ExternalEngine {
            id: "user-uci".into(),
            name: "Fixture".into(),
            path: file.to_str().unwrap().into(),
            sha256: digest(&file).unwrap().0,
        };
        let legacy = legacy_file(&trust, &external);
        std::fs::write(&legacy, &external.sha256).unwrap();
        assert!(approved_hash(&legacy_file(&trust, &external), &external.sha256).unwrap());
        if block_cleanup {
            std::fs::remove_file(&legacy).unwrap();
            std::fs::create_dir(&legacy).unwrap();
        }
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&root).unwrap();

        crate::tests::run_headless_test(move |cx| {
            let _locale = crate::LOCALE_TEST.lock().unwrap();
            let store = gazchess_settings::Store::isolated();
            let themes = crate::theme_store::ThemeStore::new(store.config_dir().join("themes"));
            crate::preferences::install(store, themes, cx);
            crate::preferences::edit(cx, |p| p.engines.external.push(external.clone()));
            let action = Action::Forget(external.clone());
            let (tx, rx) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let result = perform(action.clone(), dir.path(), &trust, None, &[], &stop, &tx);
            let caps = Capabilities::default();
            cx.set_global(Hub {
                approvals: vec![Approval {
                    external: external.clone(),
                    canonical: file.clone(),
                    size: 7,
                    capabilities: caps.clone(),
                }],
                caps: [(external.id.clone(), caps)].into(),
                running: Some(Running {
                    action,
                    progress: None,
                    stop,
                    rx,
                }),
                ..Hub::default()
            });
            finish(result, cx);
            assert!(hub(cx).approvals.is_empty());
            assert!(hub(cx).caps.is_empty());
            assert!(
                current(cx).engines.external.is_empty(),
                "{:?}",
                hub(cx).feedback
            );
            assert!(!approved_hash(&trust_file(&trust, &file), &external.sha256).unwrap());
            assert_eq!(legacy.exists(), block_cleanup);
            if block_cleanup {
                std::fs::remove_dir(&legacy).unwrap();
                std::fs::write(&legacy, &external.sha256).unwrap();
                assert!(verify(&file, Some(&external), &trust).is_err());
            }
            let store = crate::preferences::store(cx);
            let gazchess_settings::editor::Response::Opened(doc) = store
                .open_document(gazchess_settings::editor::File::Settings)
                .recv_timeout(std::time::Duration::from_secs(8))
                .unwrap()
                .unwrap()
            else {
                panic!("expected persisted settings");
            };
            assert!(
                doc.file()
                    .validate(doc.source())
                    .unwrap()
                    .engines
                    .external
                    .is_empty()
            );
        });
    }

    #[test]
    fn switching_engines_cancels_stalled_handshakes_without_caching() {
        use crate::preferences::Active;
        use std::{
            fs,
            process::Command,
            thread,
            time::{Duration, Instant},
        };

        let target = std::env::current_exe().unwrap();
        let dir = tempfile::tempdir_in(target.parent().unwrap()).unwrap();
        let source = dir.path().join("engine.rs");
        let path = source.with_extension(std::env::consts::EXE_EXTENSION);
        fs::write(
            &source,
            r#"
use std::{io::{self, BufRead}, time::Duration};
fn main() {
    let stall = std::fs::read_to_string("stall-at").unwrap();
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        if line == stall {
            std::fs::write("pid", std::process::id().to_string()).unwrap();
            std::fs::write("stalled", []).unwrap();
            std::thread::sleep(Duration::from_secs(30));
        }
        if line == "uci" { println!("uciok"); }
    }
}
"#,
        )
        .unwrap();
        assert!(
            Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
                .args(["--edition=2024", "-C", "debuginfo=0"])
                .arg(&source)
                .arg("-o")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let path = canonical_engine(&path).unwrap();
        let (sha256, size) = digest(&path).unwrap();
        let external = ExternalEngine {
            id: entry().id,
            name: "Fixture".into(),
            path: path.to_str().unwrap().into(),
            sha256,
        };
        crate::tests::run_headless_test(move |cx| {
            cx.set_global(Active(gazchess_settings::Preferences::default()));
            cx.set_global(Hub {
                loaded: true,
                approvals: vec![Approval {
                    external: external.clone(),
                    canonical: path,
                    size,
                    capabilities: Capabilities::default(),
                }],
                ..Hub::default()
            });
            for command in ["uci", "isready"] {
                fs::write(dir.path().join("stall-at"), command).unwrap();
                let stalled = dir.path().join("stalled");
                let stop = {
                    let engines = &mut cx.global_mut::<Active>().0.engines;
                    engines.external = vec![external.clone()];
                    engines.choice_mut(TASKS[0]).engine.clone_from(&external.id);
                    let request = entries(cx)
                        .into_iter()
                        .find(|entry| entry.id == external.id)
                        .unwrap();
                    assert!(active_probe(&request, cx));
                    enqueue(cx, Action::Probe(request));
                    poll(cx);
                    hub(cx).running.as_ref().unwrap().stop.clone()
                };
                let deadline = Instant::now() + Duration::from_secs(15);
                while !stalled.is_file() {
                    poll(cx);
                    assert!(
                        hub(cx).running.is_some(),
                        "probe ended before {command}: {:?}",
                        hub(cx).feedback
                    );
                    assert!(Instant::now() < deadline, "probe never reached {command}");
                    thread::sleep(Duration::from_millis(10));
                }
                let pid = fs::read_to_string(dir.path().join("pid"))
                    .unwrap()
                    .parse()
                    .unwrap();
                assert!(probe_process_alive(pid));
                let deadline = Instant::now() + Duration::from_secs(3);
                cx.global_mut::<Active>()
                    .0
                    .engines
                    .choice_mut(TASKS[0])
                    .engine = super::super::BUNDLED.into();
                invalidate_probes(cx);
                assert!(stop.load(Ordering::Acquire));
                while {
                    poll(cx);
                    hub(cx).running.is_some()
                } {
                    assert!(Instant::now() < deadline, "switch did not cancel {command}");
                    thread::sleep(Duration::from_millis(10));
                }
                assert!(!probe_process_alive(pid), "unreaped UCI process {pid}");
                assert!(hub(cx).caps.is_empty());
                assert_eq!(hub(cx).revision, 0);
                assert!(hub(cx).feedback.is_none());
                fs::remove_file(stalled).unwrap();
            }
        });
    }

    fn probe_process_alive(pid: u32) -> bool {
        #[cfg(target_os = "linux")]
        {
            Path::new(&format!("/proc/{pid}")).exists()
        }
        #[cfg(windows)]
        {
            use windows::Win32::{
                Foundation::{CloseHandle, STILL_ACTIVE},
                System::Threading::{
                    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                },
            };
            // SAFETY: query only the fixture process and close the obtained handle.
            unsafe {
                let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                    return false;
                };
                let mut code = 0;
                let result = GetExitCodeProcess(handle, &mut code);
                CloseHandle(handle).unwrap();
                result.unwrap();
                code == STILL_ACTIVE.0 as u32
            }
        }
    }
}
#[test]
fn add_checks_the_resolved_path_before_probing_or_replacing_approval() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("engine");
    std::fs::write(&path, "fixture only").unwrap();
    let canonical = canonical_engine(&path).unwrap();
    let digest = digest(&canonical).unwrap().0;
    write_trust(dir.path(), &canonical, &digest).unwrap();
    #[cfg(unix)]
    let path = {
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        alias
    };
    let (tx, _) = mpsc::channel();
    let result = perform(
        Action::Add(path),
        dir.path(),
        dir.path(),
        None,
        std::slice::from_ref(&canonical),
        &AtomicBool::new(false),
        &tx,
    );
    assert!(matches!(result, Err(error) if error == "power.assigned"));
    assert!(approved_hash(&trust_file(dir.path(), &canonical), &digest).unwrap());
}
