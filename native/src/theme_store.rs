//! Background theme IO. Only the initial catalog is read before GPUI starts.
use gazchess_i18n::{language, tr, tr_format};
use gazchess_palette::{ThemeError, ThemeFile, valid_id};
use gpui::App;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};
use tempfile::NamedTempFile;

const LIMIT: usize = 4 * 1024 * 1024;
const INTERVAL: Duration = Duration::from_millis(if cfg!(test) { 40 } else { 750 });
type Themes = BTreeMap<String, ThemeFile>;
type Result<T> = std::result::Result<T, Problem>;

pub(crate) fn observe_selection(cx: &mut App) {
    let mut previous = crate::preferences::current(cx).theme.clone();
    cx.observe_global::<crate::preferences::Active>(move |cx| {
        let current = &crate::preferences::current(cx).theme;
        if &previous != current {
            previous.clone_from(current);
            if cx.has_global::<ThemeStore>() {
                cx.global_mut::<ThemeStore>().selection_changed();
            }
        }
    })
    .detach();
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Problem {
    File(PathBuf, ThemeError),
    Access(PathBuf, String),
    Worker,
}

impl Problem {
    fn at(path: &Path, reason: &'static str, line: usize) -> Self {
        Self::File(
            path.into(),
            ThemeError {
                reason,
                key: "TOML".into(),
                line,
            },
        )
    }

    fn access(path: &Path, e: io::Error) -> Self {
        Self::Access(path.into(), e.to_string())
    }

    fn message(&self) -> String {
        match self {
            Self::Worker => tr("theme_store.worker").into(),
            Self::Access(path, detail) => tr_format(
                "theme_store.io",
                &[("path", &path.to_string_lossy()), ("detail", detail)],
            ),
            Self::File(path, e) => tr_format(
                "theme_store.at",
                &[
                    ("path", &path.to_string_lossy()),
                    ("line", &e.line.to_string()),
                    ("key", &e.key),
                    ("reason", tr(&format!("theme_store.{}", e.reason))),
                ],
            ),
        }
    }
}

fn file_id(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|s| s.to_str())
        .and_then(|name| name.strip_suffix(".toml"))
        .filter(|id| valid_id(id))
        .ok_or_else(|| Problem::at(path, "filename", 1))
}

fn read_theme(path: &Path) -> Result<ThemeFile> {
    let access = |e| Problem::access(path, e);
    let mut bytes = Vec::new();
    crate::art::open_regular(path)
        .map_err(access)?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(access)?;
    if bytes.len() > LIMIT {
        return Err(Problem::at(path, "limit", 1));
    }
    let text = std::str::from_utf8(&bytes).map_err(|e| {
        let line = bytes[..e.valid_up_to()]
            .iter()
            .filter(|&&b| b == b'\n')
            .count()
            + 1;
        Problem::at(path, "encoding", line)
    })?;
    ThemeFile::parse(text).map_err(|e| Problem::File(path.into(), e))
}

#[derive(Default, PartialEq, Eq, Clone)]
struct Catalog {
    themes: Themes,
    problem: Option<Problem>,
}

fn scan(root: &Path, previous: &Catalog) -> Catalog {
    let directory = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Catalog::default(),
        Err(e) => {
            return Catalog {
                themes: previous.themes.clone(),
                problem: Some(Problem::access(root, e)),
            };
        }
    };
    let mut paths = Vec::new();
    for entry in directory {
        let Ok(entry) = entry else {
            // An incomplete directory listing is not evidence that a theme was deleted.
            return Catalog {
                themes: previous.themes.clone(),
                problem: Some(Problem::access(root, entry.unwrap_err())),
            };
        };
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "toml") {
            paths.push(path);
        }
    }
    paths.sort();
    let mut next = Catalog::default();
    for path in paths {
        let id = match file_id(&path) {
            Ok(id) => format!("user-{id}"),
            Err(e) => {
                next.problem.get_or_insert(e);
                continue;
            }
        };
        match read_theme(&path) {
            Ok(theme) => {
                next.themes.insert(id, theme);
            }
            Err(e) => {
                next.problem.get_or_insert(e);
                if let Some(theme) = previous.themes.get(&id) {
                    next.themes.insert(id, theme.clone());
                }
            }
        }
    }
    next
}

fn stage(path: &Path, theme: &ThemeFile) -> Result<NamedTempFile> {
    let text = theme.to_toml().map_err(|e| Problem::File(path.into(), e))?;
    if text.len() > LIMIT {
        return Err(Problem::at(path, "limit", 1));
    }
    let parent = path.parent().unwrap_or(Path::new("."));
    let write = || -> io::Result<NamedTempFile> {
        let mut file = NamedTempFile::new_in(parent)?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        Ok(file)
    };
    write().map_err(|e| Problem::access(path, e))
}

// Only generated filenames are normalized. The user-facing title stays Unicode.
fn stem(name: &str) -> String {
    let mut id = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    id.truncate(64);
    if id.is_empty() { "theme".into() } else { id }
}

fn save(root: &Path, theme: &ThemeFile, preferred: Option<String>) -> Result<String> {
    fs::create_dir_all(root).map_err(|e| Problem::access(root, e))?;
    let base = preferred.unwrap_or_else(|| stem(&theme.name));
    let mut file = stage(&root.join(format!("{base}.toml")), theme)?;
    // The exclusive commit, not a prior existence check, decides who owns a name.
    for index in 1u64.. {
        let suffix = if index == 1 {
            String::new()
        } else {
            format!("-{index}")
        };
        let id = format!("{}{suffix}", &base[..base.len().min(64 - suffix.len())]);
        if !valid_id(&id) {
            continue;
        }
        let path = root.join(format!("{id}.toml"));
        match file.persist_noclobber(&path) {
            Ok(_) => return Ok(format!("user-{id}")),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => file = e.file,
            Err(e) => return Err(Problem::access(&path, e.error)),
        }
    }
    unreachable!()
}

fn export(mut path: PathBuf, theme: &ThemeFile) -> Result<PathBuf> {
    if path.extension().is_none() {
        path.set_extension("toml");
    }
    file_id(&path)?;
    // Preserve existing files, including a broken active theme selected by mistake.
    stage(&path, theme)?
        .persist_noclobber(&path)
        .map_err(|e| Problem::access(&path, e.error))?;
    Ok(path)
}

enum Request {
    Refresh,
    Import(u64, PathBuf),
    Save(u64, ThemeFile, Option<String>),
    Export(PathBuf, ThemeFile),
    Stop,
}

enum Event {
    Catalog(Catalog),
    Preview(u64, Result<(String, ThemeFile)>),
    Saved(u64, Result<(String, ThemeFile)>),
    Exported(Result<PathBuf>),
}

fn run(root: PathBuf, mut catalog: Catalog, inbox: Receiver<Request>, tx: Sender<Event>) {
    loop {
        let event = match inbox.recv_timeout(INTERVAL) {
            Err(RecvTimeoutError::Disconnected) | Ok(Request::Stop) => return,
            Err(RecvTimeoutError::Timeout) | Ok(Request::Refresh) => {
                let next = scan(&root, &catalog);
                if next == catalog {
                    continue;
                }
                catalog = next;
                Event::Catalog(catalog.clone())
            }
            Ok(Request::Import(token, path)) => Event::Preview(
                token,
                file_id(&path).and_then(|id| Ok((id.to_owned(), read_theme(&path)?))),
            ),
            Ok(Request::Save(token, theme, stem)) => Event::Saved(
                token,
                save(&root, &theme, stem).map(|id| {
                    catalog.themes.insert(id.clone(), theme.clone());
                    (id, theme)
                }),
            ),
            Ok(Request::Export(path, theme)) => Event::Exported(export(path, &theme)),
        };
        if tx.send(event).is_err() {
            return;
        }
    }
}

pub struct ThemeStore {
    pub themes: Themes,
    pub error: Option<String>,
    pub preview: Option<ThemeFile>,
    pub saving: bool,
    pub saved: Option<String>,
    pub exported: Option<PathBuf>,
    scan_error: Option<Problem>,
    operation_error: Option<Problem>,
    locale: &'static str,
    preview_id: Option<String>,
    token: u64,
    inbox: Receiver<Event>,
    requests: Sender<Request>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for ThemeStore {
    // The app drops its stores on the background executor at shutdown.
    fn drop(&mut self) {
        let _ = self.requests.send(Request::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl ThemeStore {
    pub fn new(root: PathBuf) -> Self {
        let initial = scan(&root, &Catalog::default());
        let catalog = initial.clone();
        let (requests, rx) = mpsc::channel();
        let (tx, inbox) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("gazchess-themes".into())
            .spawn(move || run(root, catalog, rx, tx));
        let mut store = Self {
            themes: initial.themes,
            scan_error: initial.problem,
            operation_error: worker.is_err().then_some(Problem::Worker),
            worker: worker.ok(),
            locale: language(),
            error: None,
            preview: None,
            preview_id: None,
            saving: false,
            saved: None,
            exported: None,
            token: 0,
            requests,
            inbox,
        };
        store.refresh_error();
        store
    }

    fn refresh_error(&mut self) {
        self.locale = language();
        self.error = self
            .operation_error
            .as_ref()
            .or(self.scan_error.as_ref())
            .map(Problem::message);
    }

    fn request(&mut self, command: Request) {
        self.operation_error = self.requests.send(command).err().map(|_| Problem::Worker);
        self.refresh_error();
    }

    pub fn refresh(&mut self) {
        self.request(Request::Refresh);
    }
    pub fn import(&mut self, path: PathBuf) {
        self.cancel();
        self.request(Request::Import(self.token, path));
    }

    pub fn export(&mut self, path: PathBuf, theme: ThemeFile) {
        self.exported = None;
        self.request(Request::Export(path, theme));
    }

    pub fn save_copy(&mut self, theme: ThemeFile) {
        // A double-click on Save must not create two copies. Cancelling an
        // import preview doesn't cancel an already requested write.
        if self.saving {
            return;
        }
        self.saved = None;
        let id = self.preview_id.clone();
        self.request(Request::Save(self.token, theme, id));
        self.saving = self.operation_error.is_none();
    }

    pub fn cancel(&mut self) {
        self.selection_changed();
        self.preview = None;
        self.preview_id = None;
        self.operation_error = None;
        self.refresh_error();
    }

    fn selection_changed(&mut self) {
        self.token += 1;
        self.saved = None;
    }

    /// Nonblocking. Re-translate a persistent error when the active language changes.
    pub fn poll(&mut self) -> bool {
        let mut changed = self.locale != language() && self.error.is_some();
        loop {
            let event = match self.inbox.try_recv() {
                Ok(event) => event,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.operation_error != Some(Problem::Worker) {
                        self.operation_error = Some(Problem::Worker);
                        changed = true;
                    }
                    self.saving = false;
                    break;
                }
            };
            match event {
                Event::Catalog(next) => {
                    self.themes = next.themes;
                    self.scan_error = next.problem;
                }
                Event::Preview(token, _) if token != self.token => continue,
                Event::Preview(_, Ok((id, theme))) => {
                    self.preview_id = Some(id);
                    self.preview = Some(theme);
                    self.operation_error = None;
                }
                Event::Saved(token, Ok((id, theme))) => {
                    self.saving = false;
                    self.themes.insert(id.clone(), theme);
                    if token == self.token {
                        self.cancel();
                        self.saved = Some(id);
                    }
                }
                Event::Exported(Ok(path)) => {
                    self.exported = Some(path);
                    self.operation_error = None;
                }
                Event::Saved(_, Err(e)) => {
                    self.saving = false;
                    self.operation_error = Some(e);
                }
                Event::Preview(_, Err(e)) | Event::Exported(Err(e)) => {
                    self.operation_error = Some(e);
                }
            }
            changed = true;
        }
        if changed {
            self.refresh_error();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gazchess_palette::{Color, Role};
    use std::time::Instant;

    const SOURCE: &str =
        "[theme]\nname='Гавань'\nbase='carbon'\nversion='1.0'\n[ui]\naccent='#12345680'\n";

    fn wait(store: &mut ThemeStore, ready: impl Fn(&ThemeStore) -> bool) {
        let start = Instant::now();
        loop {
            if store.poll() && ready(store) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "timeout: {:?}",
                store.error
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn preview_cancel_import_again_export_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Мои темы");
        let file = dir.path().join("harbor.toml");
        fs::write(&file, SOURCE).unwrap();
        let mut store = ThemeStore::new(root.clone());
        assert!(store.themes.is_empty() && store.error.is_none());
        let theme = ThemeFile::parse(SOURCE).unwrap();
        store.import(file.clone());
        store.cancel();
        store.export(dir.path().join("portable"), theme.clone());
        wait(&mut store, |s| s.exported.is_some());
        assert!(store.preview.is_none() && !root.exists());
        let exported = store.exported.take().unwrap();
        assert_eq!(exported, dir.path().join("portable.toml"));
        assert_eq!(read_theme(&exported).unwrap(), theme);

        for id in ["user-harbor", "user-harbor-2"] {
            store.import(file.clone());
            wait(&mut store, |s| s.preview.is_some());
            assert_eq!(store.preview.as_ref(), Some(&theme));
            assert!(!store.themes.contains_key(id));
            store.save_copy(store.preview.clone().unwrap());
            wait(&mut store, |s| s.saved.is_some());
            assert_eq!(store.saved.take().as_deref(), Some(id));
            assert!(store.preview.is_none());
        }
        let reopened = ThemeStore::new(root.clone());
        assert_eq!(store.themes, reopened.themes);
        assert_eq!(reopened.themes.len(), 2);
        assert_eq!(read_theme(&root.join("harbor.toml")).unwrap(), theme);
        assert_eq!(fs::read_to_string(&file).unwrap(), SOURCE);
    }

    #[test]
    fn broken_external_edits_keep_last_good_and_refresh_diagnostics() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let original = language();
        gazchess_i18n::set_language("en");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("harbor.toml");
        fs::write(&file, SOURCE).unwrap();
        let mut store = ThemeStore::new(dir.path().to_owned());
        let bad = SOURCE.replace("#12345680", "#123456GG");
        fs::write(&file, &bad).unwrap();
        wait(&mut store, |s| s.error.is_some());
        let first = store.error.clone().unwrap();
        assert!(first.contains("harbor.toml:6") && first.contains("ui.accent"));
        assert_eq!(
            store.themes["user-harbor"].palette[Role::Accent],
            Color(0x12345680)
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), bad);
        gazchess_i18n::set_language("lv");
        assert!(store.poll());
        assert_ne!(store.error.as_ref(), Some(&first));
        gazchess_i18n::set_language(original);
        fs::write(&file, SOURCE.replace("#12345680", "#87654321")).unwrap();
        wait(&mut store, |s| s.error.is_none());
        assert_eq!(
            store.themes["user-harbor"].palette[Role::Accent],
            Color(0x87654321)
        );
        fs::remove_file(file).unwrap();
        wait(&mut store, |s| s.themes.is_empty());
    }

    #[test]
    fn invalid_import_export_collision_and_unwritable_directory_are_safe() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("custom.toml");
        fs::write(&existing, b"preserve").unwrap();
        let mut store = ThemeStore::new(existing.clone());
        assert!(store.error.is_some());
        let theme = ThemeFile::parse(SOURCE).unwrap();
        store.save_copy(theme.clone());
        assert!(store.saving);
        wait(&mut store, |s| s.operation_error.is_some());
        assert!(!store.saving && store.saved.is_none());
        store.export(existing.clone(), theme);
        wait(&mut store, |s| s.operation_error.is_some());
        assert!(store.exported.is_none());
        assert_eq!(fs::read(&existing).unwrap(), b"preserve");
        let invalid = dir.path().join("graphite.toml");
        fs::write(&invalid, SOURCE).unwrap();
        store.import(invalid);
        wait(&mut store, |s| s.operation_error.is_some());
        assert!(store.preview.is_none());
        assert!(store.error.as_ref().unwrap().contains("graphite.toml"));
    }

    #[test]
    fn save_tracks_one_pending_copy_and_releases_after_result() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ThemeStore::new(dir.path().into());
        let theme = ThemeFile::parse(SOURCE).unwrap();
        assert!(!store.saving);
        store.save_copy(theme.clone());
        store.save_copy(theme.clone());
        store.cancel();
        assert!(store.saving && store.saved.is_none());
        wait(&mut store, |s| !s.saving);
        assert!(store.saved.is_none());
        assert_eq!(store.themes.get("user-theme"), Some(&theme));
        store.save_copy(theme);
        assert!(store.saving && store.saved.is_none());
        wait(&mut store, |s| !s.saving);
        assert_eq!(store.saved.as_deref(), Some("user-theme-2"));
        drop(store);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn saving_after_selection_changes_keeps_the_file_without_activating_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ThemeStore::new(dir.path().into());
        let theme = ThemeFile::parse(SOURCE).unwrap();
        store.save_copy(theme.clone());
        store.selection_changed();
        wait(&mut store, |s| !s.saving);
        assert!(store.saved.is_none());
        assert_eq!(store.themes.values().next(), Some(&theme));
        let file = fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap();
        assert_eq!(read_theme(&file.path()).unwrap(), theme);
    }

    #[cfg(unix)]
    #[test]
    fn bad_theme_files_do_not_block_the_worker() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("broken.toml");
        let fifo = dir.path().join("fifo.toml");
        let valid = dir.path().join("valid.toml");
        let mut store = ThemeStore::new(dir.path().into());
        std::os::unix::fs::symlink(dir.path().join("missing"), &link).unwrap();
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        fs::write(&valid, SOURCE).unwrap();
        store.import(link);
        wait(&mut store, |s| s.operation_error.is_some());
        store.import(fifo);
        wait(&mut store, |s| s.operation_error.is_some());
        store.import(valid);
        wait(&mut store, |s| s.preview.is_some());
        assert_eq!(store.preview, Some(ThemeFile::parse(SOURCE).unwrap()));
    }

    #[test]
    fn disconnected_worker_cannot_leave_save_pending() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut store = ThemeStore::new(dir.path().into());
        store.requests.send(Request::Stop).unwrap();
        store.worker.take().unwrap().join().unwrap();
        store.save_copy(ThemeFile::parse(SOURCE).unwrap());
        assert!(!store.saving && store.error.is_some());
        store.cancel();
        assert!(store.poll());
        assert_eq!(store.operation_error, Some(Problem::Worker));
        assert!(!store.poll());
    }

    #[test]
    fn generated_filename_is_safe_and_does_not_replace_a_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("theme.toml");
        fs::write(&file, b"bad").unwrap();
        let mut theme = ThemeFile::parse(SOURCE).unwrap();
        assert_eq!(save(dir.path(), &theme, None).unwrap(), "user-theme-2");
        assert_eq!(fs::read(file).unwrap(), b"bad");
        theme.name = "../CON".into();
        assert_eq!(save(dir.path(), &theme, None).unwrap(), "user-con-2");
        theme.name = "Graphite".into();
        assert_eq!(save(dir.path(), &theme, None).unwrap(), "user-graphite-2");
    }
}
