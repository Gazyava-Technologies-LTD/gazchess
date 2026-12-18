//! Profile overlay for the bundled Vision component. No operation here writes
//! to the program directory. A missing selector means the bundled copy.
use crate::{
    Error, Kind, Package, Phase, Progress, Source, Worker,
    catalog::{FileSpec, MIB},
    stage, store, transfer,
};
use gazchess_vision::{Runtime, VISION_MODEL};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const MODEL: FileSpec = FileSpec {
    name: "chess-tiles-v2.onnx",
    bytes: 1_289_483,
    sha256: "883f6a8e639e6d6b6399b3fda0508ad772e3c6f9cefa2e678a13f27b9fa6248d",
};
const LICENSE: FileSpec = FileSpec {
    name: "LICENSE-fenshot.txt",
    bytes: 1_090,
    sha256: "22bdd2569d3963454a4f743256a0f95f9b8747d8c57e5dff559b76b333480f91",
};
const WINDOWS: Package = Package {
    id: "vision",
    name: "GazChess Vision",
    version: "1.0.0",
    kind: Kind::Vision,
    platform: "Windows x86_64",
    hardware: "CPU",
    license: "MIT",
    source: "https://github.com/microsoft/onnxruntime/releases/tag/v1.32.0",
    url: "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/onnxruntime-win-x64-1.32.0.zip",
    sha256: "aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127",
    filename: "onnxruntime-win-x64-1.32.0.zip",
    entry: "onnxruntime.dll",
    bytes: 96_945_131,
    required: 120 * MIB,
    weights: None,
    requires: None,
    files: &[
        FileSpec {
            name: "onnxruntime.dll",
            bytes: 20_602_168,
            sha256: "348c3d29d6995eee37e3451825eaddb7ea7400be3afda6ca2286b12bc775f042",
        },
        FileSpec {
            name: "LICENSE",
            bytes: 1094,
            sha256: "c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674",
        },
        FileSpec {
            name: "ThirdPartyNotices.txt",
            bytes: 341_120,
            sha256: "bf8073fd6a112ac2a656bb60799652127e881689e51d37ad20df446cd5188b2d",
        },
        MODEL,
        LICENSE,
    ],
};

#[cfg(any(test, target_os = "linux"))]
const LINUX: Package = Package {
    platform: "Linux x86_64",
    url: "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/onnxruntime-linux-x64-1.32.0.tgz",
    sha256: "bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503",
    filename: "onnxruntime-linux-x64-1.32.0.tgz",
    entry: "libonnxruntime.so",
    bytes: 13_425_244,
    required: 52 * MIB,
    files: &[
        FileSpec {
            name: "libonnxruntime.so",
            bytes: 34_824_680,
            sha256: "4213d6d8c42ac4754865849cb139d31fc39127db6a326babf90bbc81a6eb52fc",
        },
        FileSpec {
            name: "libonnxruntime_providers_shared.so",
            bytes: 14_632,
            sha256: "8ef51f6bf2c621fc129f625b22241fa6f9a5870bc08eaf2fdd279169ec40d09a",
        },
        FileSpec {
            name: "LICENSE",
            bytes: 1073,
            sha256: "2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c",
        },
        FileSpec {
            name: "ThirdPartyNotices.txt",
            bytes: 334_795,
            sha256: "d8696258afcf9df7827a5e01d6b6d55ee9b461b4e82020f5f48242deb9cc2270",
        },
        MODEL,
        LICENSE,
    ],
    ..WINDOWS
};

#[cfg(windows)]
pub static PACKAGE: Package = WINDOWS;
#[cfg(target_os = "linux")]
pub static PACKAGE: Package = LINUX;

fn write_file(
    src: impl Read,
    dest: &Path,
    spec: FileSpec,
    worker: &mut Worker<'_>,
) -> Result<(), Error> {
    let mut out = File::create_new(dest.join(spec.name))?;
    transfer::transfer(src, &mut out, spec.bytes, Phase::Extract, worker)?;
    out.sync_all()?;
    Ok(())
}

// Called only after verification of the full official archive. The Linux
// package contains symlinks. Ignore them and copy just the pinned versioned file.
pub(super) fn extract(
    file: File,
    pkg: &Package,
    dest: &Path,
    worker: &mut Worker<'_>,
) -> Result<(), Error> {
    let entries = &pkg.files[..pkg.files.len() - 2];
    if pkg.filename.ends_with(".zip") {
        let mut archive = zip::ZipArchive::new(file).map_err(|_| Error::Archive)?;
        for &spec in entries {
            let prefix = if spec.name == pkg.entry { "lib/" } else { "" };
            let name = format!("onnxruntime-win-x64-1.32.0/{prefix}{}", spec.name);
            let item = archive.by_name(&name).map_err(|_| Error::Archive)?;
            if !item.is_file() || item.is_symlink() || item.encrypted() || item.size() != spec.bytes
            {
                return Err(Error::Archive);
            }
            write_file(item, dest, spec, worker)?;
        }
    } else {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file).take(100 * MIB));
        for item in archive.entries().map_err(|_| Error::Archive)? {
            worker.check()?;
            let item = item.map_err(|_| Error::Archive)?;
            let bytes = item.path_bytes();
            let Some(name) = bytes.strip_prefix(b"onnxruntime-linux-x64-1.32.0/") else {
                continue;
            };
            let local = match name {
                b"lib/libonnxruntime.so.1.32.0" => "libonnxruntime.so",
                b"lib/libonnxruntime_providers_shared.so" => "libonnxruntime_providers_shared.so",
                b"LICENSE" => "LICENSE",
                b"ThirdPartyNotices.txt" => "ThirdPartyNotices.txt",
                _ => continue,
            };
            let spec = *entries
                .iter()
                .find(|f| f.name == local)
                .ok_or(Error::Archive)?;
            if !item.header().entry_type().is_file() || item.size() != spec.bytes {
                return Err(Error::Archive);
            }
            write_file(item, dest, spec, worker)?;
        }
    }
    write_file(VISION_MODEL, dest, MODEL, worker)?;
    write_file(
        &include_bytes!("../../vision/assets/LICENSE-fenshot.txt")[..],
        dest,
        LICENSE,
        worker,
    )
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub runtime: Option<Runtime>,
    pub restart: bool,
    pub cleanup: Option<Error>,
    pub bytes: u64,
    pub bundled_ok: bool,
}

impl Status {
    pub fn available(&self) -> bool {
        !self.restart && matches!(self.runtime, Some(Runtime::Bundled | Runtime::Profile(_)))
    }
}

const DISABLED: &[u8] = b"disabled";

fn selected(dir: &Path, pkg: &Package) -> Result<Runtime, Error> {
    let pointer = dir.join("active");
    if store::exists(&pointer)? {
        let meta = store::plain(&pointer)?;
        if !meta.is_file() || meta.len() > 128 {
            return Err(Error::Integrity);
        }
        if meta.len() == DISABLED.len() as u64 && fs::read(&pointer)? == DISABLED {
            return Ok(Runtime::Disabled);
        }
    }
    match store::active(dir)? {
        None => Ok(Runtime::Bundled),
        Some((version, path)) if version == pkg.version => {
            Ok(Runtime::Profile(store::verify(pkg, &path)?.path))
        }
        _ => Err(Error::Integrity),
    }
}

/// Read the profile selector, clean up previously mapped files if possible
/// and validate the model and library without initializing the inference API.
pub fn inspect(root: &Path) -> Result<Status, Error> {
    inspect_package(root, &PACKAGE)
}

fn inspect_package(root: &Path, pkg: &Package) -> Result<Status, Error> {
    let bundled_ok = gazchess_vision::verify_runtime(&Runtime::Bundled);
    let mut bytes = VISION_MODEL.len() as u64;
    if let Ok(dll) = gazchess_vision::bundled_runtime() {
        bytes += fs::symlink_metadata(&dll).map_or(0, |m| m.len());
        #[cfg(target_os = "linux")]
        {
            bytes += fs::symlink_metadata(dll.with_file_name("libonnxruntime_providers_shared.so"))
                .map_or(0, |m| m.len());
        }
    }
    let mut runtime = Some(Runtime::Bundled);
    let mut cleanup = None;
    if store::exists(root)? {
        store::directory(root)?;
        let dir = root.join(pkg.id);
        if store::exists(&dir)? {
            let store = store::Store::lock(root, pkg)?;
            runtime = selected(&dir, pkg).ok();
            if let Some(selection) = &runtime {
                let keep = match selection {
                    Runtime::Profile(path) => path.parent(),
                    _ => None,
                };
                // Windows may keep the active DLL mapped until process exit.
                // Retry deleting the retired profile release at next startup.
                cleanup = store.prune(pkg, keep).err();
            }
            match store::usage(&dir) {
                Ok(used) => bytes += used,
                Err(error) => {
                    cleanup = cleanup.or(Some(error));
                    if matches!(runtime, Some(Runtime::Profile(_))) {
                        bytes += pkg.installed_bytes();
                    }
                }
            }
        }
    }
    if runtime == Some(Runtime::Bundled) && !bundled_ok {
        runtime = None;
    }
    let chosen = runtime.clone().unwrap_or(Runtime::Disabled);
    let changed = !gazchess_vision::select_runtime(chosen.clone());
    Ok(Status {
        runtime,
        restart: changed && chosen != Runtime::Disabled,
        cleanup,
        bytes,
        bundled_ok,
    })
}

/// Entrypoint of the isolated self-test. Caller-supplied paths cannot override
/// the compiled hashes or add adjacent DLLs to the profile installation.
pub fn check(path: Option<&Path>) -> Result<(), Error> {
    let runtime = if let Some(path) = path {
        let dir = path.parent().ok_or(Error::Integrity)?;
        if !path.is_absolute() || store::verify(&PACKAGE, dir)?.path != path {
            return Err(Error::Integrity);
        }
        Runtime::Profile(path.to_owned())
    } else {
        Runtime::Bundled
    };
    if !gazchess_vision::select_runtime(runtime) {
        return Err(Error::Probe);
    }
    gazchess_vision::self_test().map_err(|_| Error::Probe)
}

fn isolated(path: Option<&Path>, cancel: &AtomicBool) -> Result<(), Error> {
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(&exe);
    cmd.arg("--check-vision")
        .current_dir(exe.parent().ok_or(Error::Io)?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(path) = path {
        cmd.arg(std::path::absolute(path)?);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    let mut child = cmd.spawn()?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let cancelled = cancel.load(Ordering::Acquire);
        if cancelled || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancelled {
                Error::Cancelled
            } else {
                Error::Probe
            });
        }
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(Error::Probe)
            };
        }
        thread::sleep(Duration::from_millis(25));
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    Install(Option<PathBuf>),
    Disable,
    Restore,
    Check,
}

/// Profile operations are serialized by the same lock as engine updates.
pub fn perform(
    root: &Path,
    action: &Action,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<(), Error> {
    let mut worker = Worker {
        cancel,
        progress: &mut progress,
    };
    worker.check()?;
    if let Action::Install(file) = action {
        let source = file.as_deref().map_or(Source::Download, Source::Archive);
        stage(root, &PACKAGE, source, &mut worker, |path| {
            isolated(Some(path), cancel)
        })?;
        return Ok(());
    }
    let store = store::Store::lock(root, &PACKAGE)?;
    let pointer = store.dir.join("active");
    match action {
        Action::Install(_) => unreachable!(),
        Action::Disable => {
            let mut marker = tempfile::NamedTempFile::new_in(&store.dir)?;
            marker.write_all(DISABLED)?;
            marker.as_file().sync_all()?;
            worker.emit(Phase::Commit, 0, 1)?;
            marker.persist(pointer).map_err(|e| Error::from(e.error))?;
        }
        Action::Restore => {
            worker.emit(Phase::Probe, 0, 1)?;
            isolated(None, cancel)?;
            worker.emit(Phase::Commit, 0, 1)?;
            if store::exists(&pointer)? {
                fs::remove_file(pointer)?;
            }
        }
        Action::Check => {
            worker.emit(Phase::Probe, 0, 1)?;
            match selected(&store.dir, &PACKAGE)? {
                Runtime::Bundled => isolated(None, cancel)?,
                Runtime::Profile(path) => isolated(Some(&path), cancel)?,
                Runtime::Disabled => return Err(Error::Incompatible),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_directory_does_not_hide_a_verified_runtime_or_block_repair() {
        const FILE: FileSpec = FileSpec {
            name: "test-runtime",
            bytes: 5,
            sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
        };
        let pkg = Package {
            entry: FILE.name,
            files: &[FILE],
            ..PACKAGE.clone()
        };
        let root = tempfile::tempdir().unwrap();
        let publish = || {
            let store = store::Store::lock(root.path(), &pkg).unwrap();
            let staged = tempfile::Builder::new()
                .prefix("r-")
                .rand_bytes(16)
                .tempdir_in(&store.dir)
                .unwrap();
            let file = staged.path().join(FILE.name);
            fs::write(&file, b"hello").unwrap();
            store::verify(&pkg, staged.path()).unwrap();
            store.publish(&pkg, staged).unwrap();
            file
        };
        let first = publish();
        let stale = root.path().join(pkg.id).join("r-0000000000000000");
        fs::create_dir(&stale).unwrap();
        fs::write(stale.join("stray"), b"keep").unwrap();
        let assert_available = |path: PathBuf| {
            let status = inspect_package(root.path(), &pkg).unwrap();
            assert!(status.available());
            assert!(!status.restart);
            assert_eq!(status.cleanup, Some(Error::Io));
            assert_eq!(status.runtime, Some(Runtime::Profile(path)));
        };
        assert_available(first.clone());
        assert_available(first.clone());
        let repaired = publish();
        assert_available(repaired.clone());
        assert_available(repaired);
        assert!(!first.exists());
        assert_eq!(fs::read(stale.join("stray")).unwrap(), b"keep");
    }

    #[test]
    fn damage_and_cancellation_leave_profile_selection_unchanged() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("components");
        let cancel = AtomicBool::new(false);
        let archive = tmp.path().join("bad.zip");
        fs::write(&archive, b"not a runtime").unwrap();
        perform(&root, &Action::Disable, &cancel, |_| {}).unwrap();
        let dir = root.join(PACKAGE.id);
        assert_eq!(selected(&dir, &PACKAGE).unwrap(), Runtime::Disabled);
        assert_eq!(
            perform(
                &root,
                &Action::Install(Some(archive.clone())),
                &cancel,
                |_| {}
            ),
            Err(Error::Integrity)
        );
        assert_eq!(selected(&dir, &PACKAGE).unwrap(), Runtime::Disabled);
        cancel.store(true, Ordering::Release);
        assert_eq!(
            perform(&root, &Action::Install(None), &cancel, |_| {}),
            Err(Error::Cancelled)
        );
        assert_eq!(selected(&dir, &PACKAGE).unwrap(), Runtime::Disabled);
        fs::write(dir.join("active"), "1.0.0\n../../outside").unwrap();
        assert_eq!(selected(&dir, &PACKAGE), Err(Error::Integrity));
        assert_eq!(check(Some(&archive)), Err(Error::Integrity));
        assert_eq!(fs::read(&archive).unwrap(), b"not a runtime");
    }

    #[test]
    fn platform_manifests_pin_model_and_runtime() {
        for pkg in [&WINDOWS, &LINUX] {
            assert!(pkg.required > pkg.bytes + pkg.installed_bytes());
            assert_eq!(pkg.files[0].name, pkg.entry);
            assert_eq!(VISION_MODEL.len() as u64, MODEL.bytes);
            assert_eq!(pkg.files.iter().filter(|f| f.name == MODEL.name).count(), 1);
            // Optional local fixtures. Never download or load native code in
            // this test. Exercise both archive formats on either host OS.
            let key = if pkg.filename.ends_with("zip") {
                "GAZCHESS_TEST_ORT_ZIP"
            } else {
                "GAZCHESS_TEST_ORT_TGZ"
            };
            let Some(file) = std::env::var_os(key) else {
                continue;
            };
            let tmp = tempfile::tempdir().unwrap();
            let dest = tmp.path().join("payload");
            fs::create_dir(&dest).unwrap();
            let mut worker = Worker {
                cancel: &AtomicBool::new(false),
                progress: &mut |_| {},
            };
            transfer::prepare(
                pkg,
                Source::Archive(Path::new(&file)),
                tmp.path(),
                &dest,
                &mut worker,
            )
            .unwrap();
            let item = store::verify(pkg, &dest).unwrap();
            assert_eq!(item.sha256, pkg.files[0].sha256);
            let runtime = Runtime::Profile(item.path);
            if pkg.compatible() {
                assert!(gazchess_vision::verify_runtime(&runtime));
            }
            fs::write(dest.join(MODEL.name), b"bad model").unwrap();
            assert!(!gazchess_vision::verify_runtime(&runtime));
            assert_eq!(store::verify(pkg, &dest).unwrap_err(), Error::Integrity);
        }
    }
}
