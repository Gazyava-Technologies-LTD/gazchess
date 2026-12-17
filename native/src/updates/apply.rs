//! Only the worker prepares a confirmed install. The in-memory plan cannot
//! be supplied by a command-line argument or resumed by reading a file.
use super::{
    Error, Result,
    archive::{EXE, Stage},
    feed::{Build, Release},
    transfer::{self, Worker, plain},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::NamedTempFile;

#[derive(Clone)]
pub(super) struct Site {
    pub root: PathBuf,
    pub portable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Mode {
    Archive,
    Side,
    System,
}

fn mode(current: &Build, target: &Build, portable: bool) -> Mode {
    if target.standard(portable) {
        Mode::System
    } else if current.standard(portable) {
        Mode::Side
    } else {
        Mode::Archive
    }
}

// Store identities, never local paths or commands. A cancelled system
// installation won't make a receipt visible to the old build.
#[derive(Serialize, Deserialize)]
struct Receipt {
    old: Release,
    new: Release,
}

impl Site {
    pub fn mode(&self, target: &Build) -> Mode {
        mode(&Build::running(), target, self.portable)
    }

    fn dir(&self) -> Result<()> {
        if !self.root.is_absolute() {
            return Err(Error::Path);
        }
        plain(self.root.parent().ok_or(Error::Path)?, true)?;
        transfer::ensure_dir(&self.root)
    }

    fn receipt_path(&self, target: &Build) -> PathBuf {
        self.root
            .join(format!("{}.json", target.name(self.portable)))
    }

    fn read_receipt(&self) -> Option<Receipt> {
        let current = Build::running();
        if !current.valid() {
            return None;
        }
        plain(&self.root, true).ok()?;
        let path = self.receipt_path(&current);
        plain(&path, false).ok()?;
        let mut bytes = Vec::new();
        File::open(path)
            .ok()?
            .take(512 * 1024)
            .read_to_end(&mut bytes)
            .ok()?;
        let pair: Receipt = serde_json::from_slice(&bytes).ok()?;
        (pair.new.build == current
            && pair.old.build != current
            && pair.new.valid(self.portable)
            && pair.old.valid(self.portable))
        .then_some(pair)
    }

    pub fn history(&self) -> (Option<Release>, Option<Error>) {
        let rollback = self.read_receipt().map(|r| r.old);
        let path = self.root.join("last-error.json");
        let problem = (|| {
            plain(&self.root, true).ok()?;
            plain(&path, false).ok()?;
            let err = serde_json::from_reader(File::open(&path).ok()?.take(128)).ok()?;
            let _ = fs::remove_file(path);
            Some(err)
        })();
        (rollback, problem)
    }

    pub fn fetch(&self, release: &Release, worker: &Worker) -> Result<()> {
        self.dir()?;
        transfer::download(&self.root, release, self.portable, worker)
    }

    fn verify(&self, release: &Release, worker: &Worker) -> Result<PathBuf> {
        if !release.valid(self.portable) {
            return Err(Error::Metadata);
        }
        plain(&self.root, true)?;
        let path = self.root.join(&release.package.name);
        transfer::verify(&path, &release.package, worker)?;
        Ok(path)
    }

    fn report(&self, error: Error) {
        if let Ok(bytes) = serde_json::to_vec(&error) {
            let _ = atomic(&self.root.join("last-error.json"), &bytes);
        }
    }

    fn save(&self, pair: &Receipt) -> Result<()> {
        let path = self.receipt_path(&pair.new.build);
        atomic(
            &path,
            &serde_json::to_vec(pair).map_err(|_| Error::Metadata)?,
        )
    }

    fn current_root(&self) -> Result<PathBuf> {
        let exe = std::env::current_exe()?;
        let root = exe.parent().ok_or(Error::Path)?;
        if exe != root.join(EXE) || !root.is_absolute() || root.parent().is_none() {
            return Err(Error::Path);
        }
        plain(root, true)?;
        plain(&exe, false)?;
        let data = root.join("data");
        if self.portable {
            plain(&data, true)?;
            if self.root != data.join("updates") {
                return Err(Error::Path);
            }
        } else if fs::symlink_metadata(&data).is_ok() || data.try_exists()? {
            return Err(Error::Path);
        }
        Ok(root.to_owned())
    }

    pub fn prepare(self, release: Release, undo: bool, worker: &Worker) -> Result<Prepared> {
        self.dir()?;
        let source = self.current_root()?;
        let running = transfer::fingerprint(&source.join(EXE), worker)?;
        let current = Build::running();
        let package = self.verify(&release, worker)?;
        let history = self.read_receipt();
        if undo {
            if history.as_ref().map(|r| &r.old) != Some(&release) {
                return Err(Error::Metadata);
            }
        } else if !release.build.newer_than(&current) {
            return Err(Error::Metadata);
        }
        // An update is refused if the previous package cannot be secured.
        // On rollback the pair is already local, including the redo package.
        let old = if let Some(pair) = history
            && self.verify(&pair.new, worker).is_ok()
        {
            pair.new
        } else {
            let old = transfer::previous(self.portable, worker)?;
            self.fetch(&old, worker)?;
            old
        };
        let pair = Receipt { old, new: release };
        let action = match self.mode(&pair.new.build) {
            Mode::System => Action::System(launcher()?),
            kind => {
                let side = kind == Mode::Side;
                let parent = if side { &self.root } else { &source };
                let stage = Stage::prepare(
                    parent,
                    transfer::verified_file(&package, &pair.new.package, worker)?,
                    &pair.new.build,
                    self.portable,
                    worker,
                )?;
                stage.validate(parent, !side, worker)?;
                Action::Files { stage, side }
            }
        };
        let plan = Prepared {
            site: self,
            source,
            running,
            pair,
            action,
        };
        plan.validate(worker)?;
        Ok(plan)
    }
}

fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or(Error::Path)?;
    plain(dir, true)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|_| Error::Io)?;
    Ok(())
}

enum Action {
    System(PathBuf),
    Files { stage: Stage, side: bool },
}

pub(super) struct Prepared {
    site: Site,
    source: PathBuf,
    running: String,
    pair: Receipt,
    action: Action,
}

fn launcher() -> Result<PathBuf> {
    #[cfg(windows)]
    let path = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(Error::Launcher)?
        .join("System32")
        .join("msiexec.exe");
    #[cfg(target_os = "linux")]
    let path = PathBuf::from("/usr/bin/xdg-open");
    if !path.is_file() {
        return Err(Error::Launcher);
    }
    Ok(path)
}

fn spawn(command: &mut Command) -> Result<()> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|_| Error::Launcher)
}

impl Prepared {
    fn validate(&self, worker: &Worker) -> Result<PathBuf> {
        if self.source != self.site.current_root()?
            || self.running != transfer::fingerprint(&self.source.join(EXE), worker)?
            || self.pair.old.build != Build::running()
            || self.pair.new.build == self.pair.old.build
        {
            return Err(Error::Path);
        }
        self.site.verify(&self.pair.old, worker)?;
        self.site.verify(&self.pair.new, worker)
    }

    fn commit(self) -> Result<Option<PathBuf>> {
        let worker = Worker::default();
        let package = self.validate(&worker)?;
        let Self {
            site,
            source,
            pair,
            action,
            ..
        } = self;
        match action {
            Action::System(program) => {
                if launcher()? != program {
                    return Err(Error::Launcher);
                }
                let _verified = transfer::verified_file(&package, &pair.new.package, &worker)?;
                site.save(&pair)?;
                let mut cmd = Command::new(program);
                #[cfg(windows)]
                cmd.arg("/i");
                spawn(cmd.arg(package))?;
                Ok(None)
            }
            Action::Files { stage, side: true } => {
                stage.validate(&site.root, false, &worker)?;
                site.save(&pair)?;
                Ok(Some(stage.side_by_side()))
            }
            Action::Files { stage, side: false } => {
                stage.validate(&source, true, &worker)?;
                stage.replace(&source, || site.save(&pair))?;
                Ok(Some(source.join(EXE)))
            }
        }
    }

    // GPUI and the settings writer have stopped, but Instance is still
    // held. Restart only after the caller has released that process lock.
    pub fn apply(self) -> Option<impl FnOnce()> {
        let site = self.site.clone();
        let running = self.running.clone();
        let previous = self.source.join(EXE);
        let target = match self.commit() {
            Ok(path) => path?,
            Err(err) => {
                site.report(err);
                if matches!(err, Error::Restore | Error::Path)
                    || transfer::fingerprint(&previous, &Worker::default()) != Ok(running)
                {
                    return None;
                }
                previous
            }
        };
        Some(move || {
            if let Err(e) = spawn(&mut Command::new(target)) {
                site.report(e);
            }
        })
    }
}
#[cfg(test)]
mod tests {
    use super::super::feed::{Asset, SUMS};
    use super::*;
    use sha2::{Digest, Sha256};
    fn old() -> Build {
        Build {
            version: "0.3.0".into(),
            tag: "v0.3.0".into(),
        }
    }
    fn release(build: Build, portable: bool) -> Release {
        let asset = |name: String| Asset {
            name,
            size: 4,
            sha: hex::encode(Sha256::digest(b"test")),
        };
        Release {
            package: asset(build.name(portable)),
            sums: asset(SUMS.into()),
            build,
            changes: "Release notes".into(),
        }
    }
    #[test]
    fn changing_channel_keeps_portable_and_system_installations_separate() {
        let stable = old();
        let nightly = Build {
            tag: "nightly-20260601-12345678".into(),
            version: "0.10.0".into(),
        };
        for current in [&stable, &nightly] {
            for target in [&stable, &nightly] {
                assert_eq!(mode(current, target, true), Mode::Archive);
            }
            assert_eq!(mode(current, &stable, false), Mode::System);
        }
        assert_eq!(mode(&stable, &nightly, false), Mode::Side);
        assert_eq!(mode(&nightly, &nightly, false), Mode::Archive);
    }

    #[test]
    fn receipt_and_cached_rollback_survive_restart_with_no_network() {
        let dir = tempfile::tempdir().unwrap();
        let site = Site {
            root: dir.path().join("updates"),
            portable: true,
        };
        site.dir().unwrap();
        let pair = Receipt {
            new: release(Build::running(), true),
            old: release(old(), true),
        };
        for pkg in [&pair.old, &pair.new] {
            fs::write(site.root.join(&pkg.package.name), b"test").unwrap();
        }
        site.save(&pair).unwrap();
        site.report(Error::Probe);
        let (rollback, error) = site.history();
        assert_eq!(error, Some(Error::Probe));
        assert_eq!(site.history().1, None);
        let rollback = rollback.unwrap();
        assert_eq!(rollback, pair.old);
        let path = site.verify(&rollback, &Worker::default()).unwrap();
        fs::write(&path, b"evil").unwrap();
        assert_eq!(
            site.verify(&rollback, &Worker::default()),
            Err(Error::Integrity)
        );
        assert_eq!(
            site.verify(&release(old(), false), &Worker::default()),
            Err(Error::Metadata)
        );
        let mut bogus = rollback;
        bogus.package.name = "../GazChess.exe".into();
        assert_eq!(
            site.verify(&bogus, &Worker::default()),
            Err(Error::Metadata)
        );
        site.save(&Receipt {
            old: bogus,
            new: pair.new,
        })
        .unwrap();
        assert!(site.history().0.is_none());
    }
}
