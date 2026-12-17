use crate::{
    Paths, Preferences,
    format::{self, Kind, Source},
};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const FILES: [(&str, Kind); 2] = [
    ("settings.toml", Kind::Settings),
    ("keybinds.toml", Kind::Keybinds),
];
const MAX_BYTES: usize = 4 * 1024 * 1024;
const TOO_LARGE: &str = "TOML exceeds 4 MiB";

fn read(path: &Path) -> Result<Option<String>, String> {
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

fn stage(path: &Path, text: &str) -> Result<NamedTempFile, String> {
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

fn backup(path: &Path, text: &str) -> Result<(), String> {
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
            return Ok(());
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

    pub fn read(&self) -> Snapshot {
        let [a, b] = FILES.map(|(name, _)| read(&self.paths.config.join(name)));
        Ok([a?, b?])
    }

    pub fn changed(&self, files: &Snapshot) -> bool {
        self.files != *files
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
        let now = self.read()?;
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
        let previous = self.decode()?;
        self.verify()?;
        let files = self.files.as_ref().map_err(Clone::clone)?;
        let mut writes = Vec::new();
        for (i, (name, kind)) in FILES.into_iter().enumerate() {
            let path = self.paths.config.join(name);
            let old = files[i].as_deref();
            let source = Source::parse(&path, old.unwrap_or_default())?;
            let unchanged = match kind {
                Kind::Settings => {
                    previous.language == prefs.language
                        && previous.theme == prefs.theme
                        && previous.appearance == prefs.appearance
                        && previous.board == prefs.board
                        && previous.analysis_ms == prefs.analysis_ms
                        && previous.engines == prefs.engines
                        && previous.always_on_top == prefs.always_on_top
                        && previous.remember_position == prefs.remember_position
                }
                _ => previous.bindings == prefs.bindings,
            };
            if old.is_some() && (initialize || (!source.legacy() && unchanged)) {
                continue;
            }
            if source.legacy() {
                backup(&path, old.unwrap_or_default())?;
            }
            let text = source.render(kind, prefs);
            let tmp = stage(&path, &text)?;
            writes.push((i, path, tmp, text, old.is_some()));
        }
        // Stage both files before replacing either. Re-read after the potentially slow sync.
        let mut committed: Option<(usize, PathBuf, Option<String>)> = None;
        for (i, path, tmp, text, existing) in writes {
            let result = self.verify().and_then(|_| {
                let result = if existing {
                    tmp.persist(&path)
                } else {
                    tmp.persist_noclobber(&path)
                };
                result.map_err(|e| format!("{}: {e}", path.display()))
            });
            let files = self.files.as_mut().map_err(|e| e.clone())?;
            if let Err(e) = result {
                if let Some((index, prior_path, previous)) = committed {
                    // Roll back our first replacement only while its content is still ours.
                    if read(&prior_path)? == files[index] {
                        if let Some(ref old) = previous {
                            replace(&prior_path, old)?;
                        } else {
                            fs::remove_file(&prior_path)
                                .map_err(|e| format!("{}: {e}", prior_path.display()))?;
                        }
                        files[index] = previous;
                    }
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

    pub fn position(&self) -> Option<(i32, i32)> {
        let text = read(&self.paths.state.join("window.toml")).ok()??;
        let doc = toml_edit::Document::parse(&text).ok()?;
        let coordinate = |name| i32::try_from(doc.get(name)?.as_integer()?).ok();
        Some((coordinate("x")?, coordinate("y")?))
    }

    pub fn set_position(&self, (x, y): (i32, i32)) -> Result<(), String> {
        replace(
            &self.paths.state.join("window.toml"),
            &format!("x = {x}\ny = {y}\n"),
        )
    }
}
