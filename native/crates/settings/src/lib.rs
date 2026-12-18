//! Persistent preferences, independent of the window system and game state.
mod capture;
mod disk;
pub mod editor;
mod engines;
mod format;
mod geometry;
mod model;
mod paths;
mod style;

#[cfg(test)]
mod tests;

pub use capture::CaptureSettings;
pub use engines::{EngineChoice, EngineSettings, ExternalEngine, TASKS, Task};
pub use geometry::WindowLayout;
pub use model::{DEFAULT_BINDINGS, Experience, Preferences, Volume, normalize_binding};
pub use paths::Paths;
pub use style::{Appearance, ArrowStyle, BoardStyle, FontStyle};

use disk::Disk;
use geometry::Geometry;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

enum Request {
    Editor(editor::Request),
    Save(u64, u64, Preferences),
    Reload(u64),
    Position(Geometry),
    Import(u64, PathBuf, Preferences),
    Export(u64, PathBuf, Preferences),
    Stop,
}

enum Event {
    Update(u64, u64, Result<Preferences, String>),
    Saved(u64, Result<(), String>),
    Position(Result<(), String>),
    Preview(u64, Result<Preferences, String>),
    Exported(u64, Result<PathBuf, String>),
}

/// The UI owns this snapshot. Only the worker touches files after startup.
pub struct Store {
    paths: Paths,
    prefs: Preferences,
    geometry: Geometry,
    profile_error: Option<String>,
    position_error: Option<String>,
    operation_error: Option<String>,
    preview: Option<Preferences>,
    exported: Option<PathBuf>,
    revision: u64,
    edit: u64,
    operation: u64,
    requests: Sender<Request>,
    events: Receiver<Event>,
    worker: Option<JoinHandle<()>>,
}

impl Store {
    pub fn open() -> Self {
        let paths = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|exe| Paths::discover(&exe));
        Self::start(paths, None)
    }

    pub fn isolated() -> Self {
        match tempfile::tempdir() {
            Ok(dir) => Self::start(Ok(Paths::unified(dir.path().to_owned(), true)), Some(dir)),
            Err(e) => Self::start(Err(e.to_string()), None),
        }
    }

    fn start(paths: Result<Paths, String>, temporary: Option<tempfile::TempDir>) -> Self {
        let (requests, rx) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let mut store = Self {
            paths: Paths::unified(PathBuf::new(), false),
            prefs: Preferences::default(),
            geometry: Geometry::default(),
            profile_error: None,
            position_error: None,
            operation_error: None,
            preview: None,
            exported: None,
            revision: 0,
            edit: 0,
            operation: 0,
            requests,
            events,
            worker: None,
        };
        let paths = match paths {
            Ok(paths) => paths,
            Err(e) => {
                store.profile_error = Some(e);
                return store;
            }
        };
        store.paths = paths.clone();
        let mut disk = Disk::new(paths);
        let setup = disk.paths.prepare();
        match disk.load(disk.read()) {
            Ok(prefs) => {
                store.profile_error = setup
                    .and_then(|_| disk.save(&prefs, true))
                    .and_then(|_| disk.checkpoint(&prefs))
                    .err();
                store.prefs = prefs;
            }
            Err(e) => {
                store.prefs = disk.recover();
                store.profile_error = Some(e);
            }
        }
        store.geometry = disk.geometry();
        match thread::Builder::new()
            .name("gazchess-settings".into())
            .spawn(move || {
                let _temporary = temporary;
                run(disk, rx, tx);
            }) {
            Ok(worker) => store.worker = Some(worker),
            Err(e) => store.profile_error = Some(e.to_string()),
        }
        store
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }
    pub fn config_dir(&self) -> &Path {
        &self.paths.config
    }
    pub fn portable(&self) -> bool {
        self.paths.portable
    }
    pub fn prefs(&self) -> &Preferences {
        &self.prefs
    }
    pub fn preview(&self) -> Option<&Preferences> {
        self.preview.as_ref()
    }
    pub fn exported(&self) -> Option<&Path> {
        self.exported.as_deref()
    }
    pub fn error(&self) -> Option<&str> {
        self.operation_error
            .as_deref()
            .or(self.profile_error.as_deref())
            .or(self.position_error.as_deref())
    }

    pub fn position(&self) -> Option<(i32, i32)> {
        self.geometry
            .position
            .filter(|_| self.prefs.remember_position)
    }

    fn send(&mut self, request: Request) {
        if self.requests.send(request).is_err() && self.profile_error.is_none() {
            self.profile_error = Some("settings worker unavailable".into());
        }
    }

    pub fn set_position(&mut self, x: i32, y: i32) {
        if self.prefs.remember_position && self.geometry.position != Some((x, y)) {
            self.geometry.position = Some((x, y));
            self.send(Request::Position(self.geometry));
        }
    }

    /// Dimensions in logical pixels at 100% application scale.
    pub fn layout_size(&self, layout: WindowLayout) -> Option<(u16, u16)> {
        self.geometry.sizes[layout as usize].filter(|_| self.prefs.remember_sizes)
    }

    pub fn set_layout_size(&mut self, layout: WindowLayout, size: (u16, u16)) {
        if self.prefs.remember_sizes
            && Geometry::valid(size)
            && self.layout_size(layout) != Some(size)
        {
            self.geometry.sizes[layout as usize] = Some(size);
            self.send(Request::Position(self.geometry));
        }
    }

    pub fn change(&mut self, mut prefs: Preferences) {
        self.cancel_import();
        if let Err(e) = prefs.validate() {
            self.operation_error = Some(e.message());
            return;
        }
        if self.prefs != prefs {
            self.edit += 1;
            self.prefs = prefs;
            self.send(Request::Save(self.edit, self.revision, self.prefs.clone()));
        }
    }

    pub fn reload(&mut self) {
        self.cancel_import();
        self.edit += 1;
        self.send(Request::Reload(self.edit));
    }

    pub fn import(&mut self, path: PathBuf) {
        self.cancel_import();
        self.send(Request::Import(self.operation, path, self.prefs.clone()));
    }

    pub fn cancel_import(&mut self) {
        self.operation += 1;
        self.operation_error = None;
        self.preview = None;
        self.exported = None;
    }

    pub fn apply_import(&mut self) {
        if let Some(prefs) = self.preview.take() {
            self.change(prefs);
        }
    }

    pub fn export(&mut self, path: PathBuf) {
        self.cancel_import();
        self.send(Request::Export(self.operation, path, self.prefs.clone()));
    }

    /// Ignore replies to older edits, e.g. an external update queued before a button click.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Update(edit, revision, result) if edit == self.edit => {
                    self.revision = revision;
                    self.cancel_import();
                    match result {
                        Ok(prefs) => {
                            self.prefs = prefs;
                            self.profile_error = None;
                        }
                        Err(e) => self.profile_error = Some(e),
                    }
                }
                Event::Saved(edit, result) if edit == self.edit => {
                    self.profile_error = result.err()
                }
                Event::Position(result) => self.position_error = result.err(),
                Event::Preview(id, result) if id == self.operation => match result {
                    Ok(prefs) => self.preview = Some(prefs),
                    Err(e) => self.operation_error = Some(e),
                },
                Event::Exported(id, result) if id == self.operation => match result {
                    Ok(path) => self.exported = Some(path),
                    Err(e) => self.operation_error = Some(e),
                },
                _ => continue,
            }
            changed = true;
        }
        changed
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        // FIFO shutdown drains saves before closing the profile.
        let _ = self.requests.send(Request::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(mut disk: Disk, rx: Receiver<Request>, tx: Sender<Event>) {
    let interval = Duration::from_millis(350);
    let mut next = Instant::now() + interval;
    let mut position = None;
    let mut edit = 0;
    // Revision counts external snapshots only. Sequential saves from this UI share a base.
    let mut revision = 0;
    let mut unsaved = None;
    let mut pending = None;
    loop {
        let request = rx.recv_timeout(next.saturating_duration_since(Instant::now()));
        let force = matches!(request, Ok(Request::Reload(_)));
        match request {
            Ok(Request::Editor(command)) => {
                command.run(&mut disk, &tx, edit, &mut revision, &mut unsaved)
            }
            Ok(Request::Save(id, base, prefs)) => {
                edit = id;
                let result = if base != revision {
                    Err(format!("{}: external edit", disk.paths.config.display()))
                } else {
                    disk.save(&prefs, false)
                };
                let checkpoint = result
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(|_| disk.checkpoint(&prefs));
                unsaved = result.is_err().then_some(prefs);
                let _ = tx.send(Event::Saved(id, checkpoint));
            }
            Ok(Request::Reload(id)) => edit = id,
            Ok(Request::Import(id, path, prefs)) => {
                let _ = tx.send(Event::Preview(id, Disk::import(&path, &prefs)));
            }
            Ok(Request::Export(id, path, prefs)) => {
                let _ = tx.send(Event::Exported(id, disk.export(path, &prefs)));
            }
            Ok(Request::Position(snapshot)) => position = Some(snapshot),
            Ok(Request::Stop) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(snapshot) = position {
                    let _ = disk.set_geometry(snapshot);
                }
                return;
            }
            Err(RecvTimeoutError::Timeout) => (),
        }
        if force || Instant::now() >= next {
            next = Instant::now() + interval;
            if let Some(snapshot) = position.take() {
                let _ = tx.send(Event::Position(disk.set_geometry(snapshot)));
            }
            // After a conflict keep the local changes available for export until explicit reload.
            if unsaved.is_none() || force {
                let files = disk.read();
                if force || disk.changed(&files) {
                    // Some editors truncate or unlink a file before replacing its contents.
                    // Require a second matching read without blocking the request queue.
                    if !force && pending.as_ref() != Some(&files) {
                        pending = Some(files);
                        next = Instant::now() + Duration::from_millis(100);
                        continue;
                    }
                    revision += 1;
                    let result = disk.load(files);
                    let checkpoint = if let Ok(prefs) = &result {
                        unsaved = None;
                        disk.checkpoint(prefs)
                    } else {
                        Ok(())
                    };
                    let _ = tx.send(Event::Update(edit, revision, result));
                    if checkpoint.is_err() {
                        let _ = tx.send(Event::Saved(edit, checkpoint));
                    }
                }
                pending = None;
            }
        }
    }
}
