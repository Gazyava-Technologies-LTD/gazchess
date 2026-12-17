//! A private test executable that implements the same --check-vision entry
//! point as GazChess. No display, user profile, network or engine is involved.
use gazchess_components::{
    Error, Phase,
    vision::{self, Action},
};
use gazchess_vision::Runtime;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

fn main() {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|v| v.to_str()) {
        Some("--check-vision") => {
            if vision::check(args.next().as_deref().map(Path::new)).is_err() {
                std::process::exit(1);
            }
            return;
        }
        Some("--use-and-remove") => {
            let root = PathBuf::from(args.next().unwrap());
            if !gazchess_vision::verify_runtime(&Runtime::Bundled) {
                assert!(gazchess_vision::self_test().is_err());
            }
            assert!(vision::inspect(&root).unwrap().available());
            gazchess_vision::self_test().unwrap();
            vision::perform(&root, &Action::Disable, &AtomicBool::new(false), |_| {}).unwrap();
            let status = vision::inspect(&root).unwrap();
            assert!(!status.available());
            assert_eq!(status.runtime, Some(Runtime::Disabled));
            return;
        }
        Some("--restore-bundle") => {
            let root = PathBuf::from(args.next().unwrap());
            let stop = AtomicBool::new(false);
            assert_eq!(
                vision::inspect(&root).unwrap().runtime,
                Some(Runtime::Disabled)
            );
            vision::perform(&root, &Action::Restore, &stop, |_| {}).unwrap();
            let status = vision::inspect(&root).unwrap();
            assert_eq!(status.runtime, Some(Runtime::Bundled));
            assert!(status.available());
            gazchess_vision::self_test().unwrap();
            vision::perform(&root, &Action::Disable, &stop, |_| {}).unwrap();
            assert_eq!(
                vision::inspect(&root).unwrap().runtime,
                Some(Runtime::Disabled)
            );
            assert!(gazchess_vision::verify_runtime(&Runtime::Bundled));
            return;
        }
        _ => {}
    }

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("components");
    let stop = AtomicBool::new(false);
    vision::perform(&root, &Action::Disable, &stop, |_| {}).unwrap();
    assert_eq!(
        vision::inspect(&root).unwrap().runtime,
        Some(Runtime::Disabled)
    );
    let key = if cfg!(windows) {
        "GAZCHESS_TEST_ORT_ZIP"
    } else {
        "GAZCHESS_TEST_ORT_TGZ"
    };
    let file = std::env::var_os(key).map(PathBuf::from).unwrap_or_else(|| {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        if cfg!(windows) {
            here.join("../vision/runtime/runtime.zip")
        } else {
            here.join("../../../.smoke/unix-artifacts")
                .join(vision::PACKAGE.filename)
        }
    });
    if !file.is_file() {
        println!("Vision profile disabled. Set {key} for the local archive round trip.");
        return;
    }
    let action = Action::Install(Some(file.clone()));
    vision::perform(&root, &action, &stop, |_| {}).unwrap();
    let installed = vision::inspect(&root).unwrap();
    assert!(installed.available());
    let Some(Runtime::Profile(path)) = installed.runtime else {
        panic!()
    };
    vision::perform(&root, &Action::Check, &stop, |_| {}).unwrap();

    // Prepare a separate disposable application folder with the same
    // verified runtime, as in a fresh Standard or Portable installation.
    let bundled = tmp.path().join("bundled");
    fs::create_dir(&bundled).unwrap();
    let exe = std::env::current_exe().unwrap();
    let test_app = bundled.join(exe.file_name().unwrap());
    fs::copy(&exe, &test_app).unwrap();
    fs::copy(&path, bundled.join(vision::PACKAGE.entry)).unwrap();
    #[cfg(target_os = "linux")]
    {
        let provider = "libonnxruntime_providers_shared.so";
        fs::copy(path.with_file_name(provider), bundled.join(provider)).unwrap();
    }

    // Cancel *after* the isolated inference test, before switching over.
    let result = vision::perform(&root, &action, &stop, |p| {
        if p.phase == Phase::Commit {
            stop.store(true, Ordering::Release);
        }
    });
    assert_eq!(result, Err(Error::Cancelled));
    stop.store(false, Ordering::Release);
    assert!(path.exists());
    assert!(vision::inspect(&root).unwrap().available());
    fs::write(path.with_file_name("chess-tiles-v2.onnx"), b"broken").unwrap();
    assert!(!vision::inspect(&root).unwrap().available());
    assert!(vision::perform(&root, &Action::Check, &stop, |_| {}).is_err());
    vision::perform(&root, &action, &stop, |_| {}).unwrap();
    assert!(vision::inspect(&root).unwrap().available());
    assert!(!path.exists());

    // A mapped DLL may be locked on Windows. The next startup must finish
    // cleanup without ever touching the archive or the bundled files.
    let status = Command::new(std::env::current_exe().unwrap())
        .arg("--use-and-remove")
        .arg(&root)
        .status()
        .unwrap();
    assert!(status.success());
    let after = vision::inspect(&root).unwrap();
    assert_eq!(after.runtime, Some(Runtime::Disabled));
    assert!(!after.restart && file.is_file());
    assert!(
        fs::read_dir(root.join("vision"))
            .unwrap()
            .all(|e| !e.unwrap().path().is_dir())
    );
    let status = Command::new(test_app)
        .arg("--restore-bundle")
        .arg(&root)
        .status()
        .unwrap();
    assert!(status.success());
    println!(
        "Vision local archive, inference, rollback, repair, removal and offline restore passed."
    );
}
