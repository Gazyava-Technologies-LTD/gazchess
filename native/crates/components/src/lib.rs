//! Offline component catalog and synchronous installer for the application worker.
//! Network and executable access are restricted to an explicitly requested install.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

mod catalog;
mod store;
#[cfg(test)]
mod tests;
mod transfer;
pub mod vision;
pub use catalog::{catalog, package};
pub use store::{check_updates, inventory, remove};
pub use transfer::{open_bounded_zip, visit_release_tar};

/// Default neural network supplied inside the engine package.
#[derive(Clone, Copy, Debug)]
pub struct Weights {
    pub name: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Engine,
    Weights,
    Vision,
}

#[derive(Clone, Debug)]
pub struct Package {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub version: &'static str,
    pub platform: &'static str,
    pub hardware: &'static str,
    pub license: &'static str,
    pub source: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub filename: &'static str,
    pub entry: &'static str,
    pub bytes: u64,
    pub required: u64,
    pub requires: Option<&'static str>,
    pub weights: Option<Weights>,
    files: &'static [catalog::FileSpec],
}

#[derive(Clone, Copy, Debug)]
pub enum Source<'a> {
    Download,
    Archive(&'a Path),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Download,
    Verify,
    Extract,
    Probe,
    Commit,
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub phase: Phase,
    pub done: u64,
    pub total: u64,
}

#[derive(Clone, Debug)]
pub struct Installed {
    pub id: String,
    pub version: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub installed: Vec<Installed>,
    pub used: u64,
    pub free: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Unknown,
    Incompatible,
    Busy,
    Space,
    Io,
    Network,
    Archive,
    Integrity,
    Probe,
    Cancelled,
}

impl Error {
    pub fn key(self) -> &'static str {
        match self {
            Self::Unknown => "components.unknown",
            Self::Incompatible => "components.incompatible",
            Self::Busy => "components.busy",
            Self::Space => "components.space",
            Self::Io => "components.io",
            Self::Network => "components.network",
            Self::Archive => "components.archive",
            Self::Integrity => "components.integrity",
            Self::Probe => "components.probe",
            Self::Cancelled => "components.cancelled",
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::StorageFull => Self::Space,
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::ResourceBusy => Self::Busy,
            _ => Self::Io,
        }
    }
}

struct Worker<'a> {
    cancel: &'a AtomicBool,
    progress: &'a mut dyn FnMut(Progress),
}

impl Worker<'_> {
    fn check(&self) -> Result<(), Error> {
        if self.cancel.load(Ordering::Acquire) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    fn emit(&mut self, phase: Phase, done: u64, total: u64) -> Result<(), Error> {
        (self.progress)(Progress { phase, done, total });
        self.check()
    }
}

/// Run on a worker only after the user confirmed this package, its source,
/// destination and execution, and after stopping tasks using this engine.
/// The application manifest, never the file picker, determines what may run.
pub fn install(
    root: &Path,
    id: &str,
    source: Source<'_>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<Installed, Error> {
    let pkg = package(id).ok_or(Error::Unknown)?;
    install_package(root, pkg, source, cancel, &mut progress)
}

fn install_package(
    root: &Path,
    pkg: &Package,
    source: Source<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<Installed, Error> {
    let mut worker = Worker { cancel, progress };
    stage(root, pkg, source, &mut worker, |path| {
        probe(pkg, path, cancel)
    })
}

fn probe(pkg: &Package, path: &Path, cancel: &AtomicBool) -> Result<(), Error> {
    let exe = pkg
        .payload()
        .find(|f| f.name == pkg.entry)
        .ok_or(Error::Integrity)?;
    let cancelled = || cancel.load(Ordering::Acquire);
    let result = if pkg.id.starts_with("lc0-") {
        let config = gazchess_engine::Config {
            path: Some(path.into()),
            expected_sha256: Some(exe.sha256.into()),
            weights: Some(path.with_file_name(pkg.weights.ok_or(Error::Integrity)?.name)),
            ..Default::default()
        };
        gazchess_engine::Player::start(&config, &cancelled)
            .and_then(|player| {
                player.best(
                    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
                    500,
                    &cancelled,
                )
            })
            .map(|result| !result.best.is_empty())
    } else {
        gazchess_engine::probe_cancellable(path, Some(exe.sha256), &cancelled).map(|_| true)
    };
    if cancelled() {
        return Err(Error::Cancelled);
    }
    match result {
        Ok(true) => Ok(()),
        _ => Err(Error::Probe),
    }
}

fn stage(
    root: &Path,
    pkg: &Package,
    source: Source<'_>,
    worker: &mut Worker<'_>,
    probe: impl FnOnce(&Path) -> Result<(), Error>,
) -> Result<Installed, Error> {
    worker.check()?;
    if !pkg.compatible() {
        return Err(Error::Incompatible);
    }
    let store = store::Store::lock(root, pkg)?;
    if fs2::available_space(&store.dir)? < pkg.required {
        return Err(Error::Space);
    }
    let staged = tempfile::Builder::new()
        .prefix("r-")
        .rand_bytes(16)
        .tempdir_in(&store.dir)?;
    transfer::prepare(pkg, source, &store.dir, staged.path(), worker)?;
    if pkg.kind != Kind::Weights {
        worker.emit(Phase::Probe, 0, 1)?;
    }
    let installed = store::verify(pkg, staged.path())?;
    worker.check()?;
    if pkg.kind != Kind::Weights {
        #[cfg(unix)]
        if pkg.kind == Kind::Engine {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&installed.path, std::fs::Permissions::from_mode(0o700))?;
        }
        probe(&installed.path)?;
        worker.emit(Phase::Probe, 1, 1)?;
    }
    worker.emit(Phase::Commit, 0, 1)?;
    // A probe that changed the payload must not bless the modified files.
    store::verify(pkg, staged.path())?;
    worker.check()?;
    store.publish(pkg, staged)?;
    (worker.progress)(Progress {
        phase: Phase::Commit,
        done: 1,
        total: 1,
    });
    Ok(installed)
}
