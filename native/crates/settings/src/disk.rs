use crate::{
    Paths, Preferences,
    format::{self, Kind, Source},
    geometry::Geometry,
};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempPath};

const FILES: [(&str, Kind); 2] = [
    ("settings.toml", Kind::Settings),
    ("keybinds.toml", Kind::Keybinds),
];
const MAX_BYTES: usize = 4 * 1024 * 1024;
const TOO_LARGE: &str = "TOML exceeds 4 MiB";

#[cfg(test)]
pub(super) type WriteHook = Box<dyn FnMut(&Path, bool)>;
#[cfg(test)]
std::thread_local! {
    pub(super) static BEFORE_WRITE: std::cell::RefCell<Option<WriteHook>> = Default::default();
    pub(super) static FAIL_SWAP_CLEANUP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn before_write(path: &Path, rollback: bool) {
    BEFORE_WRITE.with_borrow_mut(|hook| {
        if let Some(hook) = hook {
            hook(path, rollback);
        }
    });
}

pub(super) fn read(path: &Path) -> Result<Option<String>, String> {
    let read = || -> io::Result<Option<String>> {
        let metadata = match fs::metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        if !metadata.is_file() {
            return Err(io::Error::other("expected a regular file"));
        }
        let mut text = String::new();
        fs::File::open(path)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_string(&mut text)?;
        if text.len() > MAX_BYTES {
            return Err(io::Error::other(TOO_LARGE));
        }
        Ok(Some(text))
    };
    read().map_err(|e| format!("{}: {e}", path.display()))
}

pub(super) fn stage(path: &Path, text: &str) -> Result<NamedTempFile, String> {
    let write = || -> io::Result<NamedTempFile> {
        if text.len() > MAX_BYTES {
            return Err(io::Error::other(TOO_LARGE));
        }
        if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "read-only file",
            ));
        }
        let mut tmp = NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        tmp.write_all(text.as_bytes())?;
        tmp.as_file().sync_all()?;
        Ok(tmp)
    };
    write().map_err(|e| format!("{}: {e}", path.display()))
}

fn replace(path: &Path, text: &str) -> Result<(), String> {
    stage(path, text)?
        .persist(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

pub(super) enum WriteError {
    Conflict(Option<PathBuf>),
    Io(String),
}

impl WriteError {
    fn io(path: &Path, error: impl std::fmt::Display) -> Self {
        Self::Io(format!("{}: {error}", path.display()))
    }

    fn message(self, path: &Path) -> String {
        match self {
            Self::Conflict(Some(recovery)) => {
                format!("{}: external edit ({})", path.display(), recovery.display())
            }
            Self::Conflict(None) => format!("{}: external edit", path.display()),
            Self::Io(reason) => reason,
        }
    }
}

fn preserve(mut displaced: TempPath) -> WriteError {
    displaced.disable_cleanup(true);
    WriteError::Conflict(Some(displaced.to_path_buf()))
}

fn pending_swap(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".gazchess-pending-{name}"))
}

fn clear_pending_swap(path: &Path) -> io::Result<()> {
    #[cfg(test)]
    if path.ends_with(".gazchess-pending-keybinds.toml") && FAIL_SWAP_CLEANUP.get() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    fs::remove_file(path)
}

fn recover_swap(path: &Path) -> Result<(), String> {
    let pending = pending_swap(path);
    if path.symlink_metadata().is_ok() {
        let _ = clear_pending_swap(&pending);
        return Ok(());
    }
    let Some(name) = read(&pending)? else {
        return Ok(());
    };
    let prefix = format!(
        "{}.conflict-",
        path.file_name().unwrap_or_default().to_string_lossy()
    );
    if !name.strip_prefix(&prefix).is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
    }) {
        return Err(format!("{}: invalid pending swap", pending.display()));
    }
    let recover = || -> io::Result<()> {
        match path.symlink_metadata() {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let mut displaced = TempPath::try_from_path(path.with_file_name(name))?;
                displaced.disable_cleanup(true);
                if let Err(e) = displaced.persist_noclobber(path)
                    && !matches!(
                        e.error.kind(),
                        io::ErrorKind::AlreadyExists | io::ErrorKind::NotFound
                    )
                {
                    return Err(e.error);
                }
            }
            Err(err) => return Err(err),
        }
        match clear_pending_swap(&pending) {
            Err(_) if path.symlink_metadata().is_ok() => Ok(()),
            result => result,
        }
    };
    recover().map_err(|e| format!("{}: {e}", pending.display()))
}

pub(super) fn write_checked(
    path: &Path,
    expected: Option<&str>,
    staged: Option<NamedTempFile>,
) -> Result<(), WriteError> {
    let removing = staged.is_none();
    let install = || match staged {
        Some(tmp) => tmp.persist_noclobber(path).map(|_| ()).map_err(|e| {
            if e.error.kind() == io::ErrorKind::AlreadyExists || path.symlink_metadata().is_ok() {
                WriteError::Conflict(None)
            } else {
                WriteError::io(path, e)
            }
        }),
        None => Ok(()),
    };
    let Some(expected) = expected else {
        return install();
    };

    // Move the actual target aside so even a last-moment external replacement
    // can be checked and restored without overwriting a subsequent edit.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut displaced = tempfile::Builder::new()
        .prefix(&format!("{name}.conflict-"))
        .tempfile_in(path.parent().unwrap_or(Path::new(".")))
        .map_err(|e| WriteError::io(path, e))?
        .into_temp_path();
    // The journal must never point to an empty reservation left before rename.
    fs::remove_file(&displaced).map_err(|e| WriteError::io(path, e))?;
    let pending = pending_swap(path);
    let name = displaced.file_name().unwrap_or_default().to_string_lossy();
    replace(&pending, &name).map_err(WriteError::Io)?;
    if let Err(e) = fs::rename(path, &displaced) {
        fs::remove_file(&pending).map_err(|e| WriteError::io(&pending, e))?;
        return Err(match e.kind() {
            io::ErrorKind::NotFound => WriteError::Conflict(None),
            _ => WriteError::io(path, e),
        });
    }
    let unchanged = || read(&displaced).is_ok_and(|text| text.as_deref() == Some(expected));
    let result = if unchanged() {
        install()
    } else {
        Err(WriteError::Conflict(None))
    };
    if let Err(error) = result {
        let rolled_back = match displaced.persist_noclobber(path) {
            Ok(()) => Err(error),
            Err(e) => {
                let conflict = preserve(e.path);
                // Leave the journal if rollback still needs to restore the missing target.
                if path.symlink_metadata().is_err() {
                    return Err(conflict);
                }
                Err(conflict)
            }
        };
        fs::remove_file(&pending).map_err(|e| WriteError::io(&pending, e))?;
        return rolled_back;
    }
    let conflict = !unchanged() || (removing && path.symlink_metadata().is_ok());
    // A committed write wins over the journal. A removal still needs the
    // journal cleared so recovery cannot restore the displaced file.
    if let Err(e) = clear_pending_swap(&pending)
        && removing
    {
        displaced.disable_cleanup(true);
        return Err(WriteError::io(&pending, e));
    }
    if conflict {
        Err(preserve(displaced))
    } else {
        Ok(())
    }
}

pub(super) fn backup(path: &Path, text: &str) -> Result<PathBuf, String> {
    let tmp = stage(path, text)?;
    for suffix in 0.. {
        let ext = if suffix == 0 {
            "toml.bak".into()
        } else {
            format!("toml.bak.{suffix}")
        };
        let backup = path.with_extension(ext);
        if !backup
            .try_exists()
            .map_err(|e| format!("{}: {e}", backup.display()))?
        {
            tmp.persist_noclobber(&backup)
                .map_err(|e| format!("{}: {e}", backup.display()))?;
            return Ok(backup);
        }
    }
    unreachable!()
}

/// Keep the exact source of both documents. Metadata alone misses equal-sized edits
/// and cannot distinguish an editor's changes from the worker's own replacements.
type Snapshot = Result<[Option<String>; 2], String>;

pub(crate) struct Disk {
    pub paths: Paths,
    files: Snapshot,
}

impl Disk {
    pub fn new(paths: Paths) -> Self {
        Self {
            paths,
            files: Ok([None, None]),
        }
    }

    fn read_files(&self) -> Snapshot {
        let [a, b] = FILES.map(|(name, _)| read(&self.paths.config.join(name)));
        Ok([a?, b?])
    }

    pub fn read(&self) -> Snapshot {
        let _lock = self.read_lock()?;
        self.read_files()
    }

    pub fn read_document(&self, path: &Path) -> Result<Option<String>, String> {
        let _lock = self.read_lock()?;
        read(path)
    }

    pub fn changed(&self, files: &Snapshot) -> bool {
        self.files != *files
    }

    fn lock_path(&self) -> PathBuf {
        self.paths.config.join(".gazchess-settings.lock")
    }

    fn read_lock(&self) -> Result<Option<fs::File>, String> {
        let path = self.lock_path();
        let lock = || -> io::Result<Option<fs::File>> {
            let file = match fs::File::open(&path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                result => result?,
            };
            file.lock_shared()?;
            Ok(Some(file))
        };
        let file = lock().map_err(|e| format!("{}: {e}", path.display()))?;
        for (name, _) in FILES {
            let pending = pending_swap(&self.paths.config.join(name));
            if pending
                .try_exists()
                .map_err(|e| format!("{}: {e}", pending.display()))?
            {
                drop(file);
                return self.lock().map(Some);
            }
        }
        Ok(file)
    }

    pub fn lock(&self) -> Result<fs::File, String> {
        let path = self.lock_path();
        let lock = || -> io::Result<fs::File> {
            let file = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)?;
            file.lock()?;
            Ok(file)
        };
        let file = lock().map_err(|e| format!("{}: {e}", path.display()))?;
        for (name, _) in FILES {
            recover_swap(&self.paths.config.join(name))?;
        }
        Ok(file)
    }

    fn decode(&self) -> Result<Preferences, String> {
        let mut prefs = Preferences::default();
        let files = self.files.as_ref().map_err(Clone::clone)?;
        for ((name, kind), text) in FILES.into_iter().zip(files) {
            Source::parse(
                &self.paths.config.join(name),
                text.as_deref().unwrap_or_default(),
            )?
            .load(kind, &mut prefs)?;
        }
        Ok(prefs)
    }

    pub fn load(&mut self, files: Snapshot) -> Result<Preferences, String> {
        self.files = files;
        self.decode()
    }

    pub fn recover(&self) -> Preferences {
        let path = self.paths.state.join("last-good.toml");
        let mut prefs = Preferences::default();
        let Ok(Some(text)) = read(&path) else {
            return prefs;
        };
        let result = Source::parse(&path, &text).and_then(|s| s.load(Kind::Exchange, &mut prefs));
        if result.is_ok() {
            prefs
        } else {
            Preferences::default()
        }
    }

    pub fn checkpoint(&self, prefs: &Preferences) -> Result<(), String> {
        let path = self.paths.state.join("last-good.toml");
        let text = format::exchange(prefs);
        if read(&path)?.as_ref() != Some(&text) {
            replace(&path, &text)?;
        }
        Ok(())
    }

    fn verify(&self) -> Result<(), String> {
        let now = self.read_files()?;
        let before = self.files.as_ref().map_err(Clone::clone)?;
        for (i, (name, _)) in FILES.iter().enumerate() {
            if now[i] != before[i] {
                return Err(format!(
                    "{}: external edit",
                    self.paths.config.join(name).display()
                ));
            }
        }
        Ok(())
    }

    pub fn save(&mut self, prefs: &Preferences, initialize: bool) -> Result<(), String> {
        // Never start from a corrupt or unsupported source, including on first launch.
        let mut previous = self.decode()?;
        let _lock = self.lock()?;
        // Key bindings are the only separate document. Comparing the complete
        // settings snapshot also accounts for newly introduced sections.
        let keys_unchanged = previous.bindings == prefs.bindings;
        if !keys_unchanged {
            previous.bindings.clone_from(&prefs.bindings);
        }
        let settings_unchanged = previous == *prefs;
        self.verify()?;
        let files = self.files.as_ref().map_err(Clone::clone)?;
        let mut writes = Vec::new();
        for (i, (name, kind)) in FILES.into_iter().enumerate() {
            let path = self.paths.config.join(name);
            let old = files[i].as_deref();
            let source = Source::parse(&path, old.unwrap_or_default())?;
            let unchanged = match kind {
                Kind::Settings => settings_unchanged,
                _ => keys_unchanged,
            };
            if old.is_some() && (initialize || (!source.legacy() && unchanged)) {
                continue;
            }
            if source.legacy() {
                backup(&path, old.unwrap_or_default())?;
            }
            let text = source.render(kind, prefs);
            let tmp = stage(&path, &text)?;
            writes.push((i, path, tmp, text));
        }
        // Stage both files before replacing either. Re-read after the potentially slow sync.
        let mut committed: Option<(usize, PathBuf, Option<String>)> = None;
        for (i, path, tmp, text) in writes {
            let result = self.verify().and_then(|_| {
                #[cfg(test)]
                before_write(&path, false);
                let expected = self.files.as_ref().map_err(Clone::clone)?[i].as_deref();
                write_checked(&path, expected, Some(tmp)).map_err(|e| e.message(&path))
            });
            let files = self.files.as_mut().map_err(|e| e.clone())?;
            if let Err(e) = result {
                if let Some((index, prior_path, previous)) = committed {
                    if read(&prior_path)? != files[index] {
                        return Err(WriteError::Conflict(None).message(&prior_path));
                    }
                    let staged = previous
                        .as_deref()
                        .map(|old| stage(&prior_path, old))
                        .transpose()?;
                    #[cfg(test)]
                    before_write(&prior_path, true);
                    write_checked(&prior_path, files[index].as_deref(), staged)
                        .map_err(|e| e.message(&prior_path))?;
                    files[index] = previous;
                }
                return Err(e);
            }
            committed = Some((i, path, files[i].replace(text)));
        }
        Ok(())
    }

    pub fn import(path: &Path, prefs: &Preferences) -> Result<Preferences, String> {
        let text = read(path)?.ok_or_else(|| format!("{}: file not found", path.display()))?;
        format::import(path, &text, prefs)
    }

    pub fn export(&self, path: PathBuf, prefs: &Preferences) -> Result<PathBuf, String> {
        for (name, _) in FILES {
            let live = self.paths.config.join(name);
            if live == path
                || (path
                    .canonicalize()
                    .is_ok_and(|p| live.canonicalize().is_ok_and(|q| p == q)))
            {
                return Err(format!("{}: active configuration file", path.display()));
            }
        }
        replace(&path, &format::exchange(prefs))?;
        Ok(path)
    }

    pub fn geometry(&self) -> Geometry {
        read(&self.paths.state.join("window.toml"))
            .ok()
            .flatten()
            .and_then(|text| Geometry::parse(&text))
            .unwrap_or_default()
    }

    pub fn set_geometry(&self, geometry: Geometry) -> Result<(), String> {
        replace(&self.paths.state.join("window.toml"), &geometry.render())
    }
}
