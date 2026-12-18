use super::*;
use std::{fs, io::Write};
use zip::{ZipWriter, write::SimpleFileOptions};

const TEXT: &[u8] = b"hello";
#[test]
fn installed_gpu_performs_verified_search() {
    let Some(file) = std::env::var_os("GAZCHESS_TEST_CUDNN") else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let pkg = package("lc0-cudnn").unwrap();
    install(
        root.path(),
        pkg.id,
        Source::Archive(Path::new(&file)),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
}
const DIGEST: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

// Most tests use inert bytes. The UCI integration test uses a program built
// locally from a minimal fixture, never a downloaded executable.
fn sample() -> Package {
    let mut pkg = package("reckless").unwrap().clone();
    pkg.bytes = TEXT.len() as u64;
    pkg.required = 1024;
    pkg.sha256 = DIGEST;
    pkg
}

fn attempt(
    root: &Path,
    pkg: &Package,
    file: &Path,
    probe: impl FnOnce(&Path) -> Result<(), Error>,
) -> Result<Installed, Error> {
    stage(
        root,
        pkg,
        Source::Archive(file),
        &mut Worker {
            cancel: &AtomicBool::new(false),
            progress: &mut |_| {},
        },
        probe,
    )
}

fn archive(path: &Path, entries: &[(&str, &[u8])]) {
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    for (name, data) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn zip64_wrapper_is_rejected_without_switching_active() {
    let temp = tempfile::tempdir().unwrap();
    let pkg = sample();
    let file = temp.path().join("input");
    let root = temp.path().join("components");
    fs::write(&file, TEXT).unwrap();
    let installed = attempt(&root, &pkg, &file, |_| Ok(())).unwrap();
    let pointer = root.join(pkg.id).join("active");
    let active = fs::read(&pointer).unwrap();
    let mut zip = ZipWriter::new(fs::File::create(&file).unwrap());
    zip.start_file(pkg.entry, SimpleFileOptions::default().large_file(true))
        .unwrap();
    zip.write_all(TEXT).unwrap();
    drop(zip.finish().unwrap());
    assert_eq!(
        attempt(&root, &pkg, &file, |_| Ok(())).unwrap_err(),
        Error::Archive
    );
    assert_eq!(fs::read(pointer).unwrap(), active);
    assert!(installed.path.is_file());
}

#[test]
fn manifest_has_consistent_sizes_names_and_pins() {
    assert!(package("../reckless").is_none());
    assert!(package("reckless").unwrap().compatible());
    let mut ids = std::collections::BTreeSet::new();
    let valid_digest = |s: &str| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit());
    for pkg in catalog() {
        assert!(ids.insert(pkg.id));
        assert!(pkg.url.starts_with("https://github.com/"));
        assert!(pkg.url.ends_with(pkg.filename));
        assert!(pkg.source.starts_with("https://github.com/"));
        assert!(pkg.source.ends_with(pkg.version));
        assert!(pkg.url.contains(pkg.version));
        assert!(!pkg.hardware.is_empty() && !pkg.license.is_empty());
        assert!(pkg.required >= pkg.bytes + pkg.installed_bytes());
        assert!(valid_digest(pkg.sha256));
        let mut files = std::collections::BTreeSet::new();
        for file in pkg.payload() {
            assert!(files.insert(file.name));
            assert!(!file.name.contains(['/', '\\', ':']));
            assert!(valid_digest(file.sha256) && file.bytes != 0);
        }
        assert!(files.contains(pkg.entry));
        if let Some(weights) = pkg.weights {
            assert!(weights.bytes < pkg.installed_bytes() && valid_digest(weights.sha256));
        }
    }
    // Optional manual validation of the real upstream archive, without
    // invoking any executable or downloading a fixture in CI.
    if let Some(archive) = std::env::var_os("GAZCHESS_TEST_LC0_ZIP") {
        let pkg = package("lc0").unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let mut worker = Worker {
            cancel: &AtomicBool::new(false),
            progress: &mut |_| {},
        };
        transfer::prepare(
            pkg,
            Source::Archive(Path::new(&archive)),
            tmp.path(),
            tmp.path(),
            &mut worker,
        )
        .unwrap();
        let item = store::verify(pkg, tmp.path()).unwrap();
        let weights = pkg.weights.unwrap();
        let network = item.path.with_file_name(weights.name);
        assert_eq!(
            transfer::hash(&network, weights.bytes).unwrap(),
            weights.sha256
        );
        fs::write(network, b"wrong").unwrap();
        assert_eq!(
            store::verify(pkg, tmp.path()).unwrap_err(),
            Error::Integrity
        );
    }
}

#[test]
fn bad_hash_size_path_and_cpu_are_rejected_before_probe() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("engines");
    let file = tmp.path().join("file");
    let pkg = sample();
    let fail = |_: &Path| panic!("unexpected probe");
    assert!(inventory(&root).unwrap().installed.is_empty());
    assert!(check_updates(&root).unwrap().is_empty());
    assert!(!root.exists());
    for bad in [b"HELLO".as_slice(), b"broken", b""] {
        fs::write(&file, bad).unwrap();
        assert_eq!(
            attempt(&root, &pkg, &file, fail).unwrap_err(),
            Error::Integrity
        );
    }
    assert_eq!(remove(&root, "../other"), Err(Error::Unknown));
    fs::write(&file, TEXT).unwrap();
    let mut unsupported = pkg.clone();
    unsupported.platform = "Other";
    assert_eq!(
        attempt(&root, &unsupported, &file, fail).unwrap_err(),
        Error::Incompatible
    );
    let mut giant = pkg;
    giant.required = u64::MAX;
    assert_eq!(
        attempt(&root, &giant, &file, fail).unwrap_err(),
        Error::Space
    );
    assert_eq!(fs::read(file).unwrap(), TEXT);
}

#[test]
fn archive_whitelist_rejects_traversal_symlinks_and_extra_payloads() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("engines");
    let file = tmp.path().join("file.zip");
    let pkg = sample();
    for name in [
        "../outside",
        "sub/file",
        "/outside",
        "C:\\outside",
        "x:alt",
        ".",
    ] {
        archive(&file, &[(name, TEXT)]);
        assert_eq!(
            attempt(&root, &pkg, &file, |_| panic!()).unwrap_err(),
            Error::Archive
        );
    }
    archive(&file, &[(pkg.entry, TEXT), ("sidecar.dll", TEXT)]);
    assert_eq!(
        attempt(&root, &pkg, &file, |_| panic!()).unwrap_err(),
        Error::Archive
    );
    archive(&file, &[(pkg.entry, b"wrong")]);
    assert_eq!(
        attempt(&root, &pkg, &file, |_| panic!()).unwrap_err(),
        Error::Integrity
    );
    let mut zip = ZipWriter::new(fs::File::create(&file).unwrap());
    zip.add_symlink(pkg.entry, "hello", SimpleFileOptions::default())
        .unwrap();
    zip.finish().unwrap();
    assert_eq!(
        attempt(&root, &pkg, &file, |_| panic!()).unwrap_err(),
        Error::Archive
    );
    assert!(!tmp.path().join("outside").exists());
    archive(&file, &[(pkg.entry, TEXT)]);
    let item = attempt(&root, &pkg, &file, |path| {
        assert_eq!(fs::read(path)?, TEXT);
        Ok(())
    })
    .unwrap();
    assert_eq!(item.sha256, DIGEST);
    assert!(item.path.starts_with(&root));
    remove(&root, pkg.id).unwrap();
    assert!(!item.path.exists());
    assert!(file.is_file());
    assert_eq!(inventory(&root).unwrap().used, 0);
}

#[test]
fn gpu_zip_extras_are_named_and_never_extracted() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("engines");
    let file = tmp.path().join("file.zip");
    for (id, extra) in [
        ("lc0-cuda12", "lc0-training-client.exe"),
        ("lc0-dml", "install.cmd"),
    ] {
        let pkg = Package { id, ..sample() };
        archive(&file, &[(pkg.entry, TEXT), ("other", TEXT)]);
        assert_eq!(
            attempt(&root, &pkg, &file, |_| panic!()).unwrap_err(),
            Error::Archive
        );
        archive(&file, &[(pkg.entry, TEXT), (extra, TEXT)]);
        attempt(&root, &pkg, &file, |path| {
            assert!(!path.with_file_name(extra).exists());
            Ok(())
        })
        .unwrap();
    }
}

#[test]
fn rollback_at_every_phase_replacement_and_tamper_detection() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("engines");
    let file = tmp.path().join("file");
    let pkg = sample();
    fs::write(&file, TEXT).unwrap();
    let mut old = pkg.clone();
    old.version = "0.1.0";
    let installed = attempt(&root, &old, &file, |_| Ok(())).unwrap();
    let pointer = root.join(pkg.id).join("active");
    let original = fs::read(&pointer).unwrap();
    let pins = [pkg.clone()];
    let (inv, available) = store::scan(&root, &pins, std::slice::from_ref(&old)).unwrap();
    assert_eq!(inv.installed[0].version, old.version);
    assert_eq!(inv.installed[0].path, installed.path);
    assert_eq!(available[0].version, pkg.version);
    assert_eq!(check_updates(&root).unwrap()[0].id, pkg.id);
    let unchanged = || {
        assert_eq!(fs::read(&pointer).unwrap(), original);
        assert_eq!(fs::read(&installed.path).unwrap(), TEXT);
        assert_eq!(fs::read_dir(root.join(pkg.id)).unwrap().count(), 3);
    };
    for phase in [Phase::Verify, Phase::Extract, Phase::Probe, Phase::Commit] {
        let cancel = AtomicBool::new(false);
        let mut worker = Worker {
            cancel: &cancel,
            progress: &mut |p| {
                assert!(p.total >= p.done);
                if phase == p.phase {
                    cancel.store(true, Ordering::Release);
                }
            },
        };
        assert_eq!(
            stage(&root, &pkg, Source::Archive(&file), &mut worker, |_| Ok(())).unwrap_err(),
            Error::Cancelled
        );
        unchanged();
    }
    assert_eq!(
        attempt(&root, &pkg, &file, |_| Err(Error::Probe)).unwrap_err(),
        Error::Probe
    );
    unchanged();
    assert_eq!(
        attempt(&root, &pkg, &file, |p| {
            fs::write(p, b"wrong")?;
            Ok(())
        })
        .unwrap_err(),
        Error::Integrity
    );
    unchanged();
    let new = attempt(&root, &pkg, &file, |_| {
        assert_eq!(remove(&root, pkg.id), Err(Error::Busy));
        Ok(())
    })
    .unwrap();
    assert_ne!(new.path, installed.path);
    let (inv, available) = store::scan(&root, &pins, &[old]).unwrap();
    assert_eq!(inv.installed[0].version, pkg.version);
    assert!(available.is_empty());
    assert!(!installed.path.exists());
    assert_eq!(fs::read(&new.path).unwrap(), TEXT);
    // Even a forged matching version cannot approve a substituted executable.
    assert!(inventory(&root).unwrap().installed.is_empty());
    assert_eq!(check_updates(&root).unwrap()[0].id, pkg.id);
    fs::write(&pointer, "0.9.0\n../../outside").unwrap();
    assert!(inventory(&root).unwrap().installed.is_empty());
    remove(&root, pkg.id).unwrap();
    assert_eq!(fs::read(file).unwrap(), TEXT);
}

#[test]
fn cancelled_download_makes_no_request() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("engines");
    let stopped = AtomicBool::new(true);
    assert_eq!(
        install(&root, "reckless", Source::Download, &stopped, |_| panic!()).unwrap_err(),
        Error::Cancelled
    );
    assert!(!root.exists());
}

#[test]
fn local_uci_must_complete_the_handshake_before_publication() {
    let target = std::env::current_exe().unwrap();
    let tmp = tempfile::tempdir_in(target.parent().unwrap()).unwrap();
    let root = tmp.path().join("engines");
    let file = tmp
        .path()
        .join(format!("fake{}", std::env::consts::EXE_SUFFIX));
    let status =
        std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args([
                "--edition=2024",
                "-C",
                "debuginfo=0",
                "src/tests/fake.rs",
                "-o",
            ])
            .arg(&file)
            .status()
            .unwrap();
    assert!(status.success());
    let mut pkg = sample();
    pkg.bytes = file.metadata().unwrap().len();
    pkg.sha256 = transfer::hash(&file, pkg.bytes).unwrap().leak();
    let cancel = AtomicBool::new(false);
    let source = Source::Archive(&file);
    let good = install_package(&root, &pkg, source, &cancel, &mut |_| {}).unwrap();
    let pointer = root.join(pkg.id).join("active");
    let active = fs::read(&pointer).unwrap();
    pkg.entry = if cfg!(windows) { "fail.exe" } else { "fail" };
    assert_eq!(
        install_package(&root, &pkg, source, &cancel, &mut |_| {}).unwrap_err(),
        Error::Probe
    );
    assert_eq!(fs::read(pointer).unwrap(), active);
    assert!(good.path.is_file());
}

#[test]
fn cancelling_install_during_ready_handshake_keeps_active_and_unlocks_store() {
    use std::{
        process::Command,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    let target = std::env::current_exe().unwrap();
    let tmp = tempfile::tempdir_in(target.parent().unwrap()).unwrap();
    let root = tmp.path().join("engines");
    let file = tmp.path().join("input");
    let mut pkg = sample();
    fs::write(&file, TEXT).unwrap();
    let good = attempt(&root, &pkg, &file, |_| Ok(())).unwrap();
    let dir = root.join(pkg.id);
    let active = dir.join("active");
    let original = fs::read(&active).unwrap();

    let source = tmp.path().join("stall.rs");
    fs::write(
        &source,
        r#"
use std::{io::{self, BufRead}, time::Duration};
fn main() {
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        match line.as_str() {
            "uci" => println!("uciok"),
            "isready" => {
                std::fs::write("../probe-ready", []).unwrap();
                std::thread::sleep(Duration::from_secs(30));
            }
            _ => break,
        }
    }
}
"#,
    )
    .unwrap();
    let exe = file.with_extension(if cfg!(windows) { "exe" } else { "" });
    assert!(
        Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args(["--edition=2024", "-C", "debuginfo=0"])
            .arg(&source)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap()
            .success()
    );
    pkg.bytes = exe.metadata().unwrap().len();
    pkg.sha256 = transfer::hash(&exe, pkg.bytes).unwrap().leak();
    let cancel = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            tx.send(install_package(
                &root,
                &pkg,
                Source::Archive(&exe),
                &cancel,
                &mut |_| {},
            ))
            .unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(15);
        while !dir.join("probe-ready").is_file() {
            assert!(Instant::now() < deadline, "probe never reached isready");
            if let Ok(result) = rx.try_recv() {
                panic!("install ended before isready: {result:?}");
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(remove(&root, pkg.id), Err(Error::Busy));
        cancel.store(true, Ordering::Release);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap_err(),
            Error::Cancelled
        );
    });
    assert_eq!(fs::read(active).unwrap(), original);
    assert_eq!(fs::read(good.path).unwrap(), TEXT);
    fs::remove_file(dir.join("probe-ready")).unwrap();
    assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
    assert!(store::Store::lock(&root, &pkg).is_ok());
}

#[cfg(unix)]
#[test]
fn linked_component_directory_and_files_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("engines");
    let file = tmp.path().join("file");
    let pkg = sample();
    fs::create_dir(&root).unwrap();
    fs::write(&file, TEXT).unwrap();
    std::os::unix::fs::symlink(tmp.path(), root.join(pkg.id)).unwrap();
    assert_eq!(
        attempt(&root, &pkg, &file, |_| panic!()).unwrap_err(),
        Error::Integrity
    );
    assert_eq!(remove(&root, pkg.id), Err(Error::Integrity));
    assert_eq!(fs::read(file).unwrap(), TEXT);
}
