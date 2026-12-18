//! Only the worker prepares a confirmed install. The in-memory plan cannot
//! be supplied by a command-line argument or resumed by reading a file.
use super::{
    Error, Result,
    archive::{EXE, Journal, Stage, move_file, recover_interrupted, temporary_tree, update_io},
    feed::{Build, Release},
    transfer::{self, Worker, plain},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime},
};
use tempfile::NamedTempFile;

const RECEIPT_LIMIT: u64 = 512 * 1024;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transaction: Option<String>,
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
        let pair = self
            .receipt_at(&self.receipt_path(&current))
            .ok()
            .flatten()?;
        (pair.new.build == current).then_some(pair)
    }

    fn receipt_at(&self, path: &Path) -> Result<Option<Receipt>> {
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            other => {
                other?;
            }
        }
        plain(path, false)?;
        let mut bytes = Vec::new();
        File::open(path)?
            .take(RECEIPT_LIMIT + 1)
            .read_to_end(&mut bytes)?;
        let pair = (bytes.len() as u64 <= RECEIPT_LIMIT)
            .then(|| serde_json::from_slice::<Receipt>(&bytes).ok())
            .flatten()
            .filter(|pair| {
                pair.old.build != pair.new.build
                    && pair.new.valid(self.portable)
                    && pair.old.valid(self.portable)
                    && path == self.receipt_path(&pair.new.build)
            });
        Ok(pair)
    }

    pub(super) fn committed(&self, receipt: &str, transaction: &str) -> Result<bool> {
        let parent = self.root.parent().ok_or(Error::Path)?;
        match fs::symlink_metadata(parent) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            other => {
                other?;
            }
        }
        plain(parent, true)?;
        match fs::symlink_metadata(&self.root) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            other => {
                other?;
            }
        }
        plain(&self.root, true)?;
        Ok(self
            .receipt_at(&self.root.join(receipt))?
            .is_some_and(|pair| pair.transaction.as_deref() == Some(transaction)))
    }

    pub fn history(&self) -> (Option<Release>, Option<Error>) {
        self.history_at(self.current_root().ok().as_deref())
    }

    fn history_at(&self, root: Option<&Path>) -> (Option<Release>, Option<Error>) {
        if let Some(root) = root
            && recover_interrupted(root, self).is_err()
        {
            return (None, Some(Error::Restore));
        }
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
        transfer::download(&self.root, release, self.portable, worker)?;
        let _ = self.prune([release.package.name.as_str()], SystemTime::now());
        Ok(())
    }

    fn prune<'a>(&self, keep: impl IntoIterator<Item = &'a str>, now: SystemTime) -> Result<()> {
        const KEEP_DOWNLOADS: usize = 2;
        const STALE_STAGE: Duration = Duration::from_secs(24 * 60 * 60);
        let _guard = update_io();
        let journal = Journal::read(&self.root, self.portable)?;
        let root = self.root.canonicalize()?;
        let mut protected: BTreeSet<_> = keep.into_iter().map(str::to_owned).collect();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            if entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".json"))
                .is_some_and(|name| transfer::is_cached_package(name, self.portable))
                && let Some(pair) = self.receipt_at(&entry.path())?
            {
                // Older receipts can belong to a side-by-side install or a pending handoff.
                protected.extend([pair.old.package.name, pair.new.package.name]);
            }
        }
        let mut downloads = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !protected.contains(name)
                && transfer::is_cached_package(name, self.portable)
                && plain(&path, false).is_ok()
            {
                downloads.push((entry.metadata()?.modified()?, path));
            } else if let Some(stage) = temporary_tree(name)
                && !journal.as_ref().is_some_and(|pending| {
                    name.eq_ignore_ascii_case(&pending.backup)
                        || pending
                            .stage
                            .as_ref()
                            .is_some_and(|stage| name.eq_ignore_ascii_case(stage))
                })
                && plain(&path, true).is_ok()
                && now
                    .duration_since(entry.metadata()?.modified()?)
                    .is_ok_and(|age| age >= STALE_STAGE)
                && path
                    .canonicalize()
                    .is_ok_and(|resolved| resolved.parent() == Some(root.as_path()))
            {
                if stage {
                    let _ = fs::remove_dir_all(path);
                } else {
                    // A nonempty backup may contain the only copy of the running build.
                    let _ = fs::remove_dir(path);
                }
            }
        }
        downloads.sort_unstable();
        for (_, path) in downloads.into_iter().rev().skip(KEEP_DOWNLOADS) {
            let _ = fs::remove_file(path);
        }
        Ok(())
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
            let _ = atomic(&self.root.join("last-error.json"), &bytes, true);
        }
    }

    fn save(&self, pair: &Receipt) -> Result<()> {
        let bytes = serde_json::to_vec(pair).map_err(|_| Error::Metadata)?;
        if bytes.len() as u64 > RECEIPT_LIMIT {
            return Err(Error::Metadata);
        }
        atomic(&self.receipt_path(&pair.new.build), &bytes, true)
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
        let source = self.current_root()?;
        recover_interrupted(&source, &self)?;
        self.dir()?;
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
            transfer::download(&self.root, &old, self.portable, worker)?;
            old
        };
        let pair = Receipt {
            old,
            new: release,
            transaction: None,
        };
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
        let _ = plan.site.prune(
            [
                plan.pair.old.package.name.as_str(),
                plan.pair.new.package.name.as_str(),
            ],
            SystemTime::now(),
        );
        Ok(plan)
    }
}

pub(super) fn atomic(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let dir = path.parent().ok_or(Error::Path)?;
    plain(dir, true)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    #[cfg(target_os = "linux")]
    if !replace {
        tmp.persist_noclobber(path).map_err(|_| Error::Io)?;
        return Ok(());
    }
    let tmp = tmp.into_temp_path();
    move_file(&tmp, path, replace)?;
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
    launch(command).map(|_| ())
}

fn launch(command: &mut Command) -> Result<std::process::Child> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::Launcher)
}

fn spawn_system(command: &mut Command) -> Result<()> {
    let mut child = launch(command)?;
    let deadline = Instant::now() + Duration::from_millis(400);
    loop {
        match child.try_wait().map_err(|_| Error::Launcher)? {
            Some(status) if status.success() => return Ok(()),
            Some(_) => return Err(Error::Launcher),
            None if Instant::now() >= deadline => return Ok(()),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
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
        recover_interrupted(&self.source, &self.site)?;
        let worker = Worker::default();
        let package = self.validate(&worker)?;
        let Self {
            site,
            source,
            mut pair,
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
                spawn_system(cmd.arg(package))?;
                Ok(None)
            }
            Action::Files { stage, side: true } => {
                stage.validate(&site.root, false, &worker)?;
                site.save(&pair)?;
                Ok(Some(stage.side_by_side(&pair.new.build)?))
            }
            Action::Files { stage, side: false } => {
                stage.validate(&source, true, &worker)?;
                let receipt = format!("{}.json", pair.new.build.name(site.portable));
                stage.replace(&source, &site, receipt, |transaction| {
                    pair.transaction = Some(transaction.to_owned());
                    site.save(&pair)
                })?;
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
    use super::super::archive::{PENDING, PendingFile};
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

    fn pending(root: &Path, site: &Site) -> Journal {
        let journal = Journal {
            backup: ".gazchess-backup-123abc".into(),
            stage: Some(".gazchess-stage-123abc".into()),
            receipt: format!("{}.json", Build::running().name(site.portable)),
            transaction: "a".repeat(32),
            files: vec![PendingFile {
                path: EXE.into(),
                old: Some(hex::encode(Sha256::digest(b"old"))),
            }],
            new_dirs: BTreeSet::new(),
        };
        fs::create_dir(root.join(&journal.backup)).unwrap();
        fs::create_dir(root.join(journal.stage.as_ref().unwrap())).unwrap();
        fs::write(root.join(PENDING), serde_json::to_vec(&journal).unwrap()).unwrap();
        journal
    }

    #[test]
    fn startup_recovers_committed_archive_and_keeps_rollback_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let site = Site {
            root: root.join("updates"),
            portable: true,
        };
        site.dir().unwrap();
        let journal = pending(root, &site);
        fs::write(root.join(EXE), b"new").unwrap();
        fs::write(root.join(&journal.backup).join(EXE), b"old").unwrap();
        let pair = Receipt {
            old: release(old(), true),
            new: release(Build::running(), true),
            transaction: Some(journal.transaction),
        };
        site.save(&pair).unwrap();

        assert_eq!(site.history_at(Some(root)), (Some(pair.old), None));
        assert_eq!(fs::read(root.join(EXE)).unwrap(), b"new");
        for name in [PENDING, &journal.backup, journal.stage.as_deref().unwrap()] {
            assert!(!root.join(name).exists(), "{name}");
        }
        assert!(site.receipt_path(&pair.new.build).exists());
    }

    #[test]
    fn startup_does_not_confuse_an_earlier_receipt_with_the_pending_swap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let site = Site {
            root: root.join("updates"),
            portable: true,
        };
        site.dir().unwrap();
        let journal = pending(root, &site);
        fs::write(root.join(EXE), b"new").unwrap();
        fs::write(root.join(&journal.backup).join(EXE), b"old").unwrap();
        site.save(&Receipt {
            old: release(old(), true),
            new: release(Build::running(), true),
            transaction: Some("b".repeat(32)),
        })
        .unwrap();

        assert_eq!(recover_interrupted(root, &site), Ok(true));
        assert_eq!(fs::read(root.join(EXE)).unwrap(), b"old");
        assert!(!root.join(PENDING).exists());
    }

    #[test]
    fn prune_preserves_stale_stage_and_empty_backup_named_in_pending_journal() {
        let dir = tempfile::tempdir().unwrap();
        let site = Site {
            root: dir.path().join("updates"),
            portable: false,
        };
        site.dir().unwrap();
        let journal = pending(&site.root, &site);
        let unrelated = site.root.join(".gazchess-stage-456def");
        fs::create_dir(&unrelated).unwrap();
        let future = SystemTime::now() + Duration::from_secs(2 * 24 * 60 * 60);

        site.prune([], future).unwrap();
        assert!(site.root.join(&journal.backup).is_dir());
        assert!(site.root.join(journal.stage.unwrap()).is_dir());
        assert!(site.root.join(PENDING).is_file());
        assert!(!unrelated.exists());
    }

    #[test]
    fn startup_reports_failed_restore_and_preserves_pending_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let site = Site {
            root: root.join("updates"),
            portable: true,
        };
        site.dir().unwrap();
        let journal = pending(root, &site);
        fs::write(root.join(EXE), b"new").unwrap();

        assert_eq!(site.history_at(Some(root)), (None, Some(Error::Restore)));
        assert!(root.join(PENDING).is_file());
        let backup = root.join(&journal.backup);
        assert!(backup.is_dir());
        assert!(root.join(journal.stage.unwrap()).is_dir());
        assert_eq!(fs::read(root.join(EXE)).unwrap(), b"new");
        fs::write(backup.join(EXE), b"old").unwrap();
        assert_eq!(site.history_at(Some(root)), (None, None));
        assert_eq!(fs::read(root.join(EXE)).unwrap(), b"old");
        assert!(!backup.exists() && !root.join(PENDING).exists());
    }

    #[test]
    fn prune_preserves_installs_pending_receipts_and_rollback_pairs() {
        let dir = tempfile::tempdir().unwrap();
        let site = Site {
            root: dir.path().join("updates"),
            portable: false,
        };
        site.dir().unwrap();
        let nightly = Build {
            tag: "nightly-20260601-12345678".into(),
            version: "0.10.0".into(),
        };
        let side = site.root.join(format!("GazChess-{}-123abc", nightly.tag));
        fs::create_dir(&side).unwrap();
        fs::write(side.join(EXE), b"installed").unwrap();
        let active = Receipt {
            new: release(Build::running(), false),
            old: release(old(), false),
            transaction: None,
        };
        let pending = Receipt {
            new: release(nightly, false),
            old: active.new.clone(),
            transaction: None,
        };
        for pair in [&active, &pending] {
            site.save(pair).unwrap();
            for package in [&pair.old, &pair.new] {
                fs::write(site.root.join(&package.package.name), b"test").unwrap();
            }
        }
        let mut obsolete = Vec::new();
        for patch in 1..=5 {
            let version = format!("0.1.{patch}");
            let build = Build {
                tag: format!("v{version}"),
                version,
            };
            let path = site.root.join(build.name(false));
            let file = File::create(&path).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(patch))
                .unwrap();
            obsolete.push(path);
        }
        let staging = site.root.join(".gazchess-stage-123abc");
        let empty_backup = site.root.join(".gazchess-backup-123abc");
        let recovery = site.root.join(".gazchess-backup-456def");
        for path in [&staging, &empty_backup, &recovery] {
            fs::create_dir(path).unwrap();
        }
        fs::write(staging.join(EXE), b"staged").unwrap();
        fs::write(recovery.join(EXE), b"recover").unwrap();
        let future = SystemTime::now() + Duration::from_secs(2 * 24 * 60 * 60);
        site.prune([], future).unwrap();
        assert!(obsolete[..3].iter().all(|path| !path.exists()));
        assert!(obsolete[3..].iter().all(|path| path.is_file()));
        assert!(!staging.exists() && !empty_backup.exists());
        assert_eq!(fs::read(side.join(EXE)).unwrap(), b"installed");
        assert_eq!(fs::read(recovery.join(EXE)).unwrap(), b"recover");
        for pair in [&active, &pending] {
            assert!(site.receipt_path(&pair.new.build).is_file());
            for package in [&pair.old, &pair.new] {
                site.verify(package, &Worker::default()).unwrap();
            }
        }
    }

    #[test]
    fn system_handoff_detects_fast_failure_and_accepts_a_running_installer() {
        const MODE: &str = "GAZCHESS_TEST_UPDATE_LAUNCHER";
        const TEST: &str = "updates::apply::tests::system_handoff_detects_fast_failure_and_accepts_a_running_installer";
        match std::env::var(MODE).as_deref() {
            Ok("fail") => std::process::exit(42),
            Ok("running") => {
                std::thread::sleep(Duration::from_secs(1));
                std::process::exit(42);
            }
            _ => {}
        }
        let dir = tempfile::tempdir().unwrap();
        let site = Site {
            root: dir.path().join("updates"),
            portable: false,
        };
        site.dir().unwrap();
        let release = release(old(), false);
        let package = site.root.join(&release.package.name);
        fs::write(&package, b"test").unwrap();
        for (mode, expected) in [("fail", Err(Error::Launcher)), ("running", Ok(()))] {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command.args(["--exact", TEST]).env(MODE, mode);
            assert_eq!(spawn_system(&mut command), expected);
            assert_eq!(
                site.verify(&release, &Worker::default()),
                Ok(package.clone())
            );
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
            transaction: None,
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
            transaction: None,
        })
        .unwrap();
        assert!(site.history().0.is_none());
    }
}
