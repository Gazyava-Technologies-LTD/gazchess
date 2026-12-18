//! One ordered writer for progress and three optional, data-only packages.
//! Inputs never provide file names. Staging and verification happen before
//! replacing an installed version, on a private worker.
use super::data::{Pack, Progress};
use crate::preferences;
use gpui::{App, AppContext, Global};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

pub(super) const VERSION: &str = "1.0.0";
const CORE: &str = include_str!("../../assets/study/core.toml");
const ERROR: &str = "io_error";
const BAD: &str = "invalid";
const CANCEL: &str = "cancelled";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy)]
pub(super) struct Set {
    pub id: &'static str,
    pub content: &'static str,
    pub sha: &'static str,
}

pub(super) const SETS: [Set; 3] = [
    Set {
        id: "tactics",
        content: include_str!("../../assets/study/tactics.toml"),
        sha: "675a0245256319645df862b05e461ccc4b25ad1d6589637e136859fe21f6bc4a",
    },
    Set {
        id: "openings",
        content: include_str!("../../assets/study/openings.toml"),
        sha: "74c10636087247c5a518fec440e12a9b3e4ebd6845d63271bee10b1295216f16",
    },
    Set {
        id: "endings",
        content: include_str!("../../assets/study/endings.toml"),
        sha: "cf4a14526e13dafffca14b2f113b9e6942ee77a048510b611bb9174977f9c1d0",
    },
];

impl Set {
    fn path(self, root: &Path) -> PathBuf {
        root.join("sets").join(format!("{}.toml", self.id))
    }
    fn validate(self, text: &str) -> Result<Pack> {
        if hex::encode(Sha256::digest(text.as_bytes())) != self.sha {
            return Err(BAD);
        }
        Pack::parse(text, self.id, VERSION).ok_or(BAD)
    }
}

fn read(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    if !path.try_exists().map_err(|_| ERROR)? {
        return Ok(None);
    }
    let meta = fs::symlink_metadata(path).map_err(|_| ERROR)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(BAD);
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| ERROR)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ERROR)?;
    if bytes.len() as u64 > limit {
        return Err(BAD);
    }
    Ok(Some(bytes))
}

fn replace(path: &Path, bytes: &[u8], stop: &AtomicBool) -> Result<()> {
    let parent = path.parent().ok_or(ERROR)?;
    fs::create_dir_all(parent).map_err(|_| ERROR)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| ERROR)?;
    tmp.write_all(bytes).map_err(|_| ERROR)?;
    tmp.as_file().sync_all().map_err(|_| ERROR)?;
    if read(tmp.path(), bytes.len() as u64)?.as_deref() != Some(bytes) {
        return Err(ERROR);
    }
    if stop.load(Ordering::Acquire) {
        return Err(CANCEL);
    }
    tmp.persist(path).map_err(|_| ERROR)?;
    Ok(())
}

pub(super) struct Library {
    pub core: Pack,
    pub installed: [Result<Option<Pack>>; 3],
    pub personal: Pack,
}

fn read_set(root: &Path, set: Set) -> Result<Option<Pack>> {
    read(&set.path(root), 64 * 1024)?
        .map(|bytes| set.validate(std::str::from_utf8(&bytes).map_err(|_| BAD)?))
        .transpose()
}

pub(super) fn load(root: &Path) -> Result<Library> {
    Ok(Library {
        core: Pack::parse(CORE, "core", VERSION).ok_or(BAD)?,
        installed: SETS.map(|set| read_set(root, set)),
        personal: Pack::default(),
    })
}

fn progress(root: &Path) -> Result<Progress> {
    let Some(bytes) = read(&root.join("progress.json"), 2 * 1024 * 1024)? else {
        return Ok(Progress::default());
    };
    let mut p: Progress = serde_json::from_slice(&bytes).map_err(|_| BAD)?;
    p.prepare().then_some(p).ok_or(BAD)
}

fn save(root: &Path, p: &Progress) -> Result<()> {
    let bytes = serde_json::to_vec(p).map_err(|_| ERROR)?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err(ERROR);
    }
    replace(&root.join("progress.json"), &bytes, &AtomicBool::new(false))
}

#[derive(Clone, Copy)]
pub(super) enum Operation {
    Install(usize),
    Remove(usize),
    Verify,
}

fn apply(root: &Path, op: Operation, stop: &AtomicBool) -> Result<Library> {
    if stop.load(Ordering::Acquire) {
        return Err(CANCEL);
    }
    match op {
        Operation::Install(index) => {
            let set = SETS[index];
            // Text assets may be checked out with CRLF on Windows.
            let data = set.content.replace("\r\n", "\n");
            set.validate(&data)?;
            replace(&set.path(root), data.as_bytes(), stop)?;
        }
        Operation::Remove(index) => {
            let path = SETS[index].path(root);
            if path.try_exists().map_err(|_| ERROR)? {
                fs::remove_file(path).map_err(|_| ERROR)?;
            }
        }
        Operation::Verify => {}
    }
    load(root)
}

enum Request {
    Save(u64, Progress),
    Change(Operation, Arc<AtomicBool>),
    Close,
}
enum Done {
    Load(Result<Progress>),
    Change(Result<Box<Library>>),
    Save(u64, Result<()>),
}

pub(super) struct Manager {
    pub library: Option<Box<Library>>,
    pub pending_personal: Pack,
    pub progress: Progress,
    pub read_only: bool,
    pub unsaved: bool,
    pub confirm: Option<Operation>,
    pub running: Option<Arc<AtomicBool>>,
    pub note: Option<&'static str>,
    save_sequence: u64,
    repertoire_write: Option<(u64, &'static str)>,
    tx: mpsc::Sender<Request>,
    rx: mpsc::Receiver<Done>,
    handle: Option<thread::JoinHandle<()>>,
}
impl Global for Manager {}
impl Drop for Manager {
    fn drop(&mut self) {
        if let Some(stop) = self.running.take() {
            stop.store(true, Ordering::Release);
        }
        let _ = self.tx.send(Request::Close);
        if let Some(thread) = self.handle.take() {
            let _ = thread.join();
        }
    }
}

impl Manager {
    pub fn edit(&mut self, f: impl FnOnce(&mut Progress)) {
        f(&mut self.progress);
        if !self.read_only {
            let _ = self.queue_save();
        }
    }
    fn queue_save(&mut self) -> Result<()> {
        self.save_sequence += 1;
        self.tx
            .send(Request::Save(self.save_sequence, self.progress.clone()))
            .map_err(|_| {
                self.unsaved = true;
                "unsaved"
            })
    }

    pub fn edit_repertoire(&mut self, f: impl FnOnce(&mut Progress)) -> Result<()> {
        if self.read_only {
            return Err("read_only");
        }
        f(&mut self.progress);
        let result = self.queue_save();
        self.repertoire_write = Some((
            self.save_sequence,
            if result.is_ok() { "loading" } else { "unsaved" },
        ));
        result
    }

    pub fn repertoire_status(&self) -> Option<&'static str> {
        self.repertoire_write.map(|(_, status)| status)
    }
    pub fn change(&mut self, op: Operation) {
        if self.running.is_some() {
            return;
        }
        self.confirm = None;
        self.note = None;
        let stop = Arc::new(AtomicBool::new(false));
        if self.tx.send(Request::Change(op, stop.clone())).is_ok() {
            self.running = Some(stop);
        } else {
            self.note = Some(ERROR);
        }
    }
    fn open(root: PathBuf) -> Self {
        let (tx, requests) = mpsc::channel();
        let (reply, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("gazchess-academy".into())
            .spawn(move || {
                let _ = reply.send(Done::Load(progress(&root)));
                let _ = reply.send(Done::Change(load(&root).map(Box::new)));
                while let Ok(job) = requests.recv() {
                    let response = match job {
                        Request::Save(sequence, p) => Done::Save(sequence, save(&root, &p)),
                        Request::Change(op, stop) => {
                            Done::Change(apply(&root, op, &stop).map(Box::new))
                        }
                        Request::Close => break,
                    };
                    if reply.send(response).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Self {
            library: None,
            pending_personal: Pack::default(),
            progress: Progress::default(),
            read_only: true,
            unsaved: false,
            confirm: None,
            running: handle.as_ref().map(|_| Arc::new(AtomicBool::new(false))),
            note: handle.is_none().then_some(ERROR),
            save_sequence: 0,
            repertoire_write: None,
            tx,
            rx,
            handle,
        }
    }

    fn receive(&mut self, event: Done) -> bool {
        match event {
            Done::Load(Ok(p)) => {
                self.progress = p;
                self.read_only = false;
            }
            Done::Load(Err(_)) => self.read_only = true,
            Done::Save(sequence, result) => {
                if sequence == self.save_sequence {
                    self.unsaved = result.is_err();
                }
                if let Some((latest, status)) = &mut self.repertoire_write
                    && sequence >= *latest
                    && *status != "saved"
                {
                    *status = if result.is_ok() { "saved" } else { "unsaved" };
                }
            }
            Done::Change(result) => {
                self.running = None;
                match result {
                    Ok(mut lib) => {
                        lib.personal = std::mem::take(match self.library.as_deref_mut() {
                            Some(previous) => &mut previous.personal,
                            None => &mut self.pending_personal,
                        });
                        let bad = lib.installed.iter().any(Result::is_err);
                        self.note = if bad {
                            Some(BAD)
                        } else {
                            self.library.is_some().then_some("done")
                        };
                        self.library = Some(lib);
                        return self.note == Some("done");
                    }
                    Err(key) => self.note = Some(key),
                }
            }
        }
        false
    }
}

pub(crate) fn install(cx: &mut App) {
    let root = preferences::store(cx).paths().data.join("academy");
    cx.set_global(Manager::open(root));
    cx.on_app_quit(|cx| {
        let manager = cx.remove_global::<Manager>();
        cx.background_spawn(async move { drop(manager) })
    })
    .detach();
}

pub(crate) fn poll(cx: &mut App) {
    if !cx.has_global::<Manager>() {
        return;
    }
    let manager = cx.global_mut::<Manager>();
    let mut refresh = false;
    let mut installed = false;
    while let Ok(event) = manager.rx.try_recv() {
        installed |= manager.receive(event);
        refresh = true;
    }
    if installed {
        crate::alerts::post("experience.installed", cx);
    }
    if refresh {
        cx.refresh_windows();
    }
}
#[cfg(test)]
mod tests {
    use super::{BAD, CANCEL, Manager, Operation, SETS, apply, progress, read_set, save};
    use crate::study::data::Branch;
    use std::{fs, sync::atomic::AtomicBool};

    fn ready(root: &std::path::Path) -> Manager {
        let mut manager = Manager::open(root.to_path_buf());
        receive(&mut manager);
        receive(&mut manager);
        manager
    }

    fn receive(manager: &mut Manager) {
        let event = manager
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        manager.receive(event);
    }

    fn branch() -> Branch {
        Branch::from_game(
            &{
                let mut game = crate::Game::default();
                game.record_notation("e4").unwrap();
                game
            },
            true,
        )
    }

    #[test]
    fn damaged_progress_refuses_repertoire_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        fs::write(&path, "broken progress").unwrap();
        let mut manager = ready(dir.path());
        assert_eq!(
            manager.edit_repertoire(|p| p.repertoire.push(branch())),
            Err("read_only")
        );
        assert!(manager.progress.repertoire.is_empty());
        assert_eq!(manager.repertoire_status(), None);
        drop(manager);
        assert_eq!(fs::read(path).unwrap(), b"broken progress");
    }

    #[test]
    fn repertoire_reports_pending_failure_and_success_after_retry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut manager = ready(dir.path());
        fs::create_dir(&path).unwrap();
        manager
            .edit_repertoire(|p| p.repertoire.push(branch()))
            .unwrap();
        assert_eq!(manager.repertoire_status(), Some("loading"));
        receive(&mut manager);
        assert_eq!(manager.repertoire_status(), Some("unsaved"));
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        manager.edit_repertoire(|_| {}).unwrap();
        assert_eq!(manager.repertoire_status(), Some("loading"));
        receive(&mut manager);
        assert_eq!(manager.repertoire_status(), Some("saved"));
        assert_eq!(progress(dir.path()).unwrap().repertoire, [branch()]);
    }

    #[test]
    fn install_verify_cancel_repair_remove_preserves_other_sets() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = AtomicBool::new(false);
        for (i, set) in SETS.iter().copied().enumerate() {
            assert!(read_set(root, set).unwrap().is_none());
            let library = apply(root, Operation::Install(i), &run).unwrap();
            assert!(matches!(library.installed[i], Ok(Some(_))));
        }
        let path = SETS[0].path(root);
        fs::write(&path, b"tampered").unwrap();
        assert!(matches!(
            apply(root, Operation::Verify, &run).unwrap().installed[0],
            Err(BAD)
        ));
        let cancel = AtomicBool::new(true);
        assert!(matches!(
            apply(root, Operation::Install(0), &cancel),
            Err(CANCEL)
        ));
        assert_eq!(fs::read(&path).unwrap(), b"tampered");
        apply(root, Operation::Install(0), &run).unwrap();
        assert!(read_set(root, SETS[0]).unwrap().is_some());
        assert!(matches!(
            apply(root, Operation::Remove(0), &cancel),
            Err(CANCEL)
        ));
        assert!(path.exists());
        let lib = apply(root, Operation::Remove(0), &run).unwrap();
        assert!(!path.exists());
        assert!(matches!(lib.installed[1], Ok(Some(_))));
    }

    #[test]
    fn retry_repertoire_and_score_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let lib = super::load(root).unwrap();
        let puzzle = &lib.core.puzzles[1];
        let mut p = progress(root).unwrap();
        p.record(puzzle, false);
        assert!(p.mistakes.contains(&puzzle.id));
        assert!(p.rating < 1000);
        let after_error = p.rating;
        p.repertoire.push(Branch {
            moves: vec!["e2e4".into(), "e7e5".into()],
            white: false,
            notation: "1.e4 e5".into(),
        });
        save(root, &p).unwrap();
        assert_eq!(progress(root).unwrap(), p);
        p.record(puzzle, true);
        assert!(p.mistakes.is_empty());
        assert_eq!(p.streak, 1);
        assert!(p.rating > after_error);
        save(root, &p).unwrap();
        assert_eq!(progress(root).unwrap(), p);
        assert_eq!(p.history.len(), 2);
        p.repertoire[0].moves.push("h8a1".into());
        save(root, &p).unwrap();
        assert_eq!(progress(root), Err(BAD));
    }
}
