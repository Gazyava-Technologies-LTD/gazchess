use super::*;
use std::fs;

mod aesthetics;
mod engines;
mod migration;

fn open(root: &Path) -> Store {
    Store::start(Ok(Paths::unified(root.to_owned(), true)), None)
}

fn wait(store: &mut Store, ready: impl Fn(&Store) -> bool) {
    let start = Instant::now();
    loop {
        store.poll();
        if ready(store) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timeout: {:?}",
            store.error()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn clean_profile_and_isolated_smoke() {
    let store = Store::isolated();
    assert_eq!(store.error(), None);
    assert_eq!(store.prefs(), &Preferences::default());
    assert_eq!(store.prefs().bindings.len(), DEFAULT_BINDINGS.len());
    let dir = store.config_dir().to_owned();
    let text = fs::read_to_string(dir.join("settings.toml")).unwrap();
    assert!(text.contains("schema_version = 1"));
    assert!(text.contains("analysis_ms = 900"));
    assert!(!text.contains("[bindings]"));
    let keys = fs::read_to_string(dir.join("keybinds.toml")).unwrap();
    assert!(keys.contains("settings = \"Ctrl+,\""));
    assert!(keys.contains("toggle_capture = \"G\""));
    assert!(!keys.contains("[general]"));
    drop(store);
    assert!(!dir.exists());
}

#[test]
fn close_drains_edits_and_geometry_separately() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("Мой профиль");
    let mut store = open(&dir);
    let mut prefs = Preferences::default();
    for locale in ["ru", "uk", "lv", "be", "en", "en-femboy"] {
        prefs.language = locale.into();
        store.change(prefs.clone());
    }
    prefs.theme = "carbon".into();
    prefs.analysis_ms = 2500;
    prefs.always_on_top = false;
    assert!(!prefs.exclude_from_capture);
    prefs.exclude_from_capture = true;
    prefs
        .bindings
        .insert("settings".into(), "Ctrl+Alt+F9".into());
    prefs.bindings.insert("undo".into(), String::new());
    store.change(prefs.clone());
    store.set_position(-1900, 10);
    store.set_position(-1300, 200);
    drop(store);
    let mut store = open(&dir);
    assert_eq!(store.error(), None);
    assert_eq!(store.prefs(), &prefs);
    assert_eq!(store.position(), Some((-1300, 200)));
    assert!(
        !fs::read_to_string(dir.join("settings.toml"))
            .unwrap()
            .contains("-1300")
    );
    prefs.remember_position = false;
    store.change(prefs);
    store.set_position(0, 0);
    drop(store);
    assert_eq!(open(&dir).position(), None);
}

#[test]
fn capture_only_edit_reaches_the_primary_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    let mut prefs = store.prefs().clone();
    prefs.capture.interval_ms = 813;
    store.change(prefs.clone());
    drop(store);
    assert_eq!(open(dir.path()).prefs(), &prefs);
}

#[test]
fn all_layout_sizes_survive_coalesced_moves_and_independent_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/window.toml");
    drop(open(dir.path()));
    fs::write(&path, "x = -1400\ny = 200\n").unwrap();
    let mut store = open(dir.path());
    assert_eq!(store.position(), Some((-1400, 200)));
    assert!(store.prefs().snap_edges && store.prefs().remember_sizes);
    assert_eq!(store.prefs().snap_distance, 12);
    assert!(!store.prefs().appearance.allow_resize);
    let layouts = [
        WindowLayout::Widget,
        WindowLayout::Compact,
        WindowLayout::Wide,
        WindowLayout::BoardOnly,
        WindowLayout::Analysis,
        WindowLayout::Studio,
        WindowLayout::Custom,
    ];
    for (i, key) in layouts.into_iter().enumerate() {
        store.set_layout_size(key, (700 + i as u16, 530));
    }
    store.set_position(-1250, 30);
    store.set_layout_size(WindowLayout::Wide, (831, 645));
    store.set_layout_size(WindowLayout::Wide, (0, 0));
    drop(store);
    let mut store = open(dir.path());
    assert_eq!(store.position(), Some((-1250, 30)));
    for (i, key) in layouts.into_iter().enumerate() {
        let expected = if key == WindowLayout::Wide {
            (831, 645)
        } else {
            (700 + i as u16, 530)
        };
        assert_eq!(store.layout_size(key), Some(expected));
    }
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("wide = [831, 645]")
    );
    let mut prefs = store.prefs().clone();
    prefs.remember_sizes = false;
    prefs.snap_edges = false;
    prefs.snap_distance = 64;
    prefs.appearance.allow_resize = true;
    store.change(prefs.clone());
    store.set_layout_size(WindowLayout::Wide, (812, 650));
    store.set_position(60, 70);
    drop(store);
    let store = open(dir.path());
    assert_eq!(store.prefs(), &prefs);
    assert_eq!(store.position(), Some((60, 70)));
    assert_eq!(store.layout_size(WindowLayout::Wide), None);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("wide = [831, 645]")
    );
    let exported = format::exchange(&prefs);
    assert!(!exported.contains("831"));
    assert_eq!(
        format::import(Path::new("x.toml"), &exported, &Preferences::default()).unwrap(),
        prefs
    );
    assert!(
        format::import(
            Path::new("x.toml"),
            "[window]\nsnap_distance = 65\n",
            &prefs
        )
        .is_err()
    );
}

#[test]
fn empty_partial_and_legacy_documents_preserve_notes_and_unknown_fields() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("settings.toml");
    let keys = root.path().join("keybinds.toml");
    fs::write(&config, "").unwrap();
    fs::write(&keys, "").unwrap();
    let store = open(root.path());
    assert_eq!(store.prefs(), &Preferences::default());
    assert_eq!(store.error(), None);
    drop(store);
    let old = "# Пользователь\nschema_version = 0\n[appearance]\ntheme = 'carbon'  # inline\nallow_resize = false\n[custom]\nname = 'M'\n";
    let old_keys = "[bindings]\nsettings = '' # unset\nfuture = 'Q'\n";
    fs::write(&config, old).unwrap();
    fs::write(&keys, old_keys).unwrap();
    fs::write(config.with_extension("toml.bak"), "older").unwrap();
    let mut store = open(root.path());
    assert_eq!(store.prefs().theme, "carbon");
    assert_eq!(store.prefs().bindings["settings"], "");
    assert_eq!(store.prefs().bindings["undo"], "Ctrl+Z");
    assert_eq!(fs::read_to_string(&config).unwrap(), old);
    store.change(Preferences::default());
    drop(store);
    assert_eq!(
        fs::read_to_string(config.with_extension("toml.bak")).unwrap(),
        "older"
    );
    assert_eq!(
        fs::read_to_string(config.with_extension("toml.bak.1")).unwrap(),
        old
    );
    assert_eq!(
        fs::read_to_string(keys.with_extension("toml.bak")).unwrap(),
        old_keys
    );
    let text = fs::read_to_string(config).unwrap();
    for literal in [
        "# Пользователь",
        "schema_version = 1",
        "theme = \"graphite\"  # inline",
        "allow_resize = false",
        "[custom]",
        "name = 'M'",
    ] {
        assert!(text.contains(literal), "{text}");
    }
    let shortcuts = fs::read_to_string(keys).unwrap();
    assert!(shortcuts.contains("settings = \"Ctrl+,\" # unset"));
    assert!(shortcuts.contains("future = 'Q'"));
    assert_eq!(open(root.path()).prefs(), &Preferences::default());
}

#[test]
fn common_validation_checks_types_ranges_keys_and_line_numbers() {
    let prefs = Preferences::default();
    for (input, message) in [
        ("[engine]\nanalysis_ms = 302", "expected 300"),
        (
            "[engine]\nanalysis_ms = '900'",
            "invalid engine.analysis_ms",
        ),
        ("[general]\nlanguage = 'no'", "unknown locale"),
        ("[appearance]\ntheme = 'nebula'", "expected graphite"),
        (
            "[window]\nremember_position = 1",
            "invalid window.remember_position",
        ),
        ("[bindings]\nundo = 'ctrl+c'", "conflicts with copy_fen"),
        ("[bindings]\nsettings = 'ctrl+z'", "conflicts with undo"),
        ("[bindings]\nsettings = 'Ctrl+Ctrl+K'", "invalid shortcut"),
    ] {
        let error = format::import(Path::new("input.toml"), input, &prefs).unwrap_err();
        assert!(error.starts_with("input.toml:2:"), "{error}");
        assert!(error.contains(message), "{error}");
    }
    let mut store = Store::isolated();
    store.change(Preferences {
        analysis_ms: 301,
        ..prefs.clone()
    });
    assert_eq!(store.prefs(), &prefs);
    assert!(store.error().unwrap().contains("expected 300"));
}

#[test]
fn workbench_shortcuts_preserve_old_assignments_and_explicit_conflicts() {
    let path = Path::new("keybinds.toml");
    let defaults = Preferences::default();
    assert_eq!(defaults.bindings["command_palette"], "Ctrl+Shift+P");
    assert_eq!(defaults.bindings["next_tab"], "Ctrl+Tab");
    assert_eq!(defaults.bindings["previous_tab"], "Ctrl+Shift+Tab");
    let old = "[bindings]\nsettings = 'shift+CTRL+tab'\n";
    let legacy = format::import(path, old, &defaults).unwrap();
    assert_eq!(legacy.bindings["settings"], "Ctrl+Shift+Tab");
    assert_eq!(legacy.bindings["previous_tab"], "");
    assert_eq!(
        format::import(path, &format::exchange(&legacy), &defaults).unwrap(),
        legacy
    );
    let conflict = format!("{old}previous_tab = 'Ctrl+Shift+Tab'\n");
    assert!(
        format::import(path, &conflict, &defaults)
            .unwrap_err()
            .contains("conflicts with")
    );
    let current = format::import(
        path,
        "[bindings]\nlayout_studio = 'Ctrl+F9'\ncommand_palette = ''",
        &defaults,
    )
    .unwrap();
    assert_eq!(current.bindings["layout_studio"], "Ctrl+F9");
    assert_eq!(current.bindings["command_palette"], "");
}

#[test]
fn shortcuts_use_canonical_forms() {
    for &(name, shortcut) in DEFAULT_BINDINGS {
        assert_eq!(
            normalize_binding(shortcut).as_deref(),
            Some(shortcut),
            "{name}"
        );
    }
    for (input, output) in [
        ("", ""),
        ("Shift + alt + CTRL + f12", "Ctrl+Alt+Shift+F12"),
        ("Ctrl++", "Ctrl++"),
        ("+", "+"),
        ("ctrl+,", "Ctrl+,"),
        ("Esc", "Escape"),
    ] {
        assert_eq!(normalize_binding(input).as_deref(), Some(output));
    }
    for invalid in [
        "Ctrl+",
        "Ctrl",
        "Alt+Alt+K",
        "Tab",
        "Shift+Tab",
        "F25",
        "Ctrl+Z+U",
    ] {
        assert_eq!(normalize_binding(invalid), None);
    }
}

#[test]
fn damaged_and_newer_documents_are_not_overwritten() {
    for input in [
        "[general",
        "schema_version = 9",
        "[engine]\nanalysis_ms = -1",
    ] {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("settings.toml");
        fs::write(&config, input).unwrap();
        let mut store = open(root.path());
        assert_eq!(store.prefs(), &Preferences::default());
        assert!(store.error().unwrap().contains("settings.toml"));
        store.change(Preferences {
            theme: "carbon".into(),
            ..Preferences::default()
        });
        drop(store);
        assert_eq!(fs::read_to_string(config).unwrap(), input);
    }
}

#[test]
fn external_edit_error_repair_and_last_good_restart() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("settings.toml");
    let keys = root.path().join("keybinds.toml");
    let mut store = open(root.path());
    let external = "[general]\nlanguage = 'uk'  # моё\n";
    fs::write(&path, external).unwrap();
    wait(&mut store, |s| s.prefs().language == "uk");
    assert_eq!(fs::read_to_string(&path).unwrap(), external);
    fs::write(&keys, "[bindings").unwrap();
    wait(&mut store, |s| s.error().is_some());
    assert!(store.error().unwrap().contains("keybinds.toml:1:"));
    assert_eq!(store.prefs().language, "uk");
    drop(store);
    let mut store = open(root.path());
    assert!(store.error().is_some());
    assert_eq!(store.prefs().language, "uk");
    assert_eq!(fs::read_to_string(&keys).unwrap(), "[bindings");
    fs::write(&keys, "[bindings]\nundo='f5'").unwrap();
    wait(&mut store, |s| s.error().is_none());
    assert_eq!(store.prefs().bindings["undo"], "F5");
    let mut prefs = store.prefs().clone();
    prefs.language = "ru".into();
    store.change(prefs);
    drop(store);
    assert!(
        fs::read_to_string(path)
            .unwrap()
            .contains("language = \"ru\"  # моё")
    );
}

#[test]
fn startup_restores_a_displaced_file_after_an_interrupted_swap() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let store = open(root);
    let paths = store.paths().clone();
    drop(store);

    let live = paths.config.join("settings.toml");
    let displaced = paths.config.join("settings.toml.conflict-fixture");
    let pending = paths.config.join(".gazchess-pending-settings.toml");
    fs::write(&live, "[general]\nlanguage = 'lv'\n").unwrap();
    let store = open(root);
    assert_eq!(store.prefs().language, "lv");
    drop(store);
    let checkpoint = paths.state.join("last-good.toml");
    let original = fs::read(&checkpoint).unwrap();
    fs::write(&pending, "settings.toml.conflict-fixture").unwrap();
    fs::rename(&live, &displaced).unwrap();

    let store = open(root);
    assert_eq!(store.error(), None);
    assert_eq!(store.prefs().language, "lv");
    assert_eq!(
        fs::read_to_string(&live).unwrap(),
        "[general]\nlanguage = 'lv'\n"
    );
    assert_eq!(fs::read(&checkpoint).unwrap(), original);
    assert!(!pending.exists());
    drop(store);

    fs::write(&displaced, "[general]\nlanguage = 'ru'\n").unwrap();
    fs::write(&pending, "settings.toml.conflict-fixture").unwrap();
    let store = open(root);
    assert_eq!(store.prefs().language, "lv");
    assert_eq!(fs::read(&checkpoint).unwrap(), original);
    assert!(!pending.exists());
    assert!(displaced.exists());
}

#[test]
fn committed_pair_survives_failed_journal_cleanup() {
    let store = Store::isolated();
    let mut disk = Disk::new(store.paths().clone());
    let mut draft = disk.load(disk.read()).unwrap();
    draft.language = "lv".into();
    draft.bindings.insert("undo".into(), "F5".into());

    crate::disk::FAIL_SWAP_CLEANUP.set(true);
    let saved = disk.save(&draft, false);
    let journal = store.config_dir().join(".gazchess-pending-keybinds.toml");
    let pending = journal.is_file();
    let files = disk.read();
    crate::disk::FAIL_SWAP_CLEANUP.set(false);

    saved.unwrap();
    assert!(pending);
    assert_eq!(disk.load(files).unwrap(), draft);
    assert!(journal.is_file());
    assert_eq!(disk.load(disk.read()).unwrap(), draft);
    assert!(!journal.exists());
}

#[test]
fn conflict_preserves_both_versions_until_reload() {
    let mut store = Store::isolated();
    let path = store.config_dir().join("settings.toml");
    let external = "[general]\nlanguage = 'lv'\n";
    fs::write(&path, external).unwrap();
    store.change(Preferences {
        analysis_ms: 2500,
        ..Preferences::default()
    });
    wait(&mut store, |s| s.error().is_some());
    assert!(store.error().unwrap().contains("external edit"));
    assert_eq!(store.prefs().analysis_ms, 2500);
    assert_eq!(fs::read_to_string(&path).unwrap(), external);
    store.export(path.clone());
    wait(&mut store, |s| {
        s.error().unwrap_or("").contains("active configuration")
    });
    assert_eq!(fs::read_to_string(&path).unwrap(), external);
    let export = store.config_dir().join("local.toml");
    store.export(export.clone());
    wait(&mut store, |s| s.exported().is_some());
    assert!(
        fs::read_to_string(export)
            .unwrap()
            .contains("analysis_ms = 2500")
    );
    store.reload();
    wait(&mut store, |s| s.prefs().language == "lv");
    assert_eq!(store.prefs().analysis_ms, 900);
    assert_eq!(store.error(), None);
}

#[test]
fn rollback_detects_late_external_edit_and_preserves_ui_draft() {
    use crate::disk::BEFORE_WRITE;

    for existing in [true, false] {
        let store = Store::isolated();
        let settings = store.config_dir().join("settings.toml");
        if !existing {
            fs::remove_file(&settings).unwrap();
        }
        let mut disk = Disk::new(store.paths().clone());
        let mut draft = disk.load(disk.read()).unwrap();
        draft.language = "lv".into();
        draft.bindings.insert("undo".into(), "F5".into());
        let external = "[general]\nlanguage = 'uk'\n";
        BEFORE_WRITE.with_borrow_mut(|hook| {
            *hook = Some(Box::new(move |path, rollback| {
                if rollback {
                    assert!(path.ends_with("settings.toml"));
                    fs::write(path, external).unwrap();
                } else if path.ends_with("keybinds.toml") {
                    fs::remove_file(path).unwrap();
                    fs::create_dir(path).unwrap();
                }
            }));
        });
        let error = disk.save(&draft, false).unwrap_err();
        BEFORE_WRITE.with_borrow_mut(|hook| *hook = None);
        assert!(error.contains("settings.toml: external edit"), "{error}");
        assert_eq!(fs::read_to_string(settings).unwrap(), external);
        let path = store.config_dir().join("ui-draft.toml");
        disk.export(path.clone(), &draft).unwrap();
        assert_eq!(Disk::import(&path, &Preferences::default()).unwrap(), draft);
    }
}

#[test]
fn profile_lock_excludes_other_handles_and_releases_on_drop() {
    let store = Store::isolated();
    let disk = Disk::new(store.paths().clone());
    let other = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(store.config_dir().join(".gazchess-settings.lock"))
        .unwrap();
    let lock = disk.lock().unwrap();
    assert!(matches!(
        other.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(lock);
    other.try_lock().unwrap();
}

#[test]
fn delayed_ui_cannot_overwrite_an_external_snapshot_seen_by_the_worker() {
    let mut store = Store::isolated();
    let path = store.config_dir().join("settings.toml");
    let external = "general.language = 'be'";
    fs::write(&path, external).unwrap();
    // Let the worker advance without applying its event to the UI.
    let event = store.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(event, Event::Update(_, _, Ok(_))));
    store.change(Preferences {
        theme: "carbon".into(),
        ..Preferences::default()
    });
    wait(&mut store, |s| s.error().is_some());
    assert_eq!(store.prefs().theme, "carbon");
    assert_eq!(fs::read_to_string(path).unwrap(), external);
    store.reload();
    wait(&mut store, |s| s.prefs().language == "be");
    assert_eq!(store.error(), None);
}

#[test]
fn preview_cancel_apply_and_export_roundtrip() {
    let mut store = Store::isolated();
    let path = store.config_dir().join("новый профиль.toml");
    let mut expected = Preferences {
        language: "be".into(),
        analysis_ms: 300,
        ..Preferences::default()
    };
    expected.bindings.insert("undo".into(), "Ctrl+Alt+U".into());
    fs::write(&path, format::exchange(&expected)).unwrap();
    store.import(path.clone());
    wait(&mut store, |s| s.preview().is_some());
    assert_eq!(store.prefs(), &Preferences::default());
    assert_eq!(store.preview(), Some(&expected));
    store.cancel_import();
    store.apply_import();
    assert_eq!(store.prefs(), &Preferences::default());
    store.import(path.clone());
    wait(&mut store, |s| s.preview().is_some());
    fs::write(&path, "schema_version = 2").unwrap();
    store.apply_import();
    assert_eq!(store.prefs(), &expected);
    store.import(path);
    wait(&mut store, |s| s.error().is_some());
    assert_eq!(store.preview(), None);
    assert_eq!(store.prefs(), &expected);
    let export = store.config_dir().join("export.toml");
    store.export(export.clone());
    wait(&mut store, |s| s.exported().is_some());
    assert_eq!(
        Disk::import(&export, &Preferences::default()).unwrap(),
        expected
    );
}

#[test]
fn readonly_file_rejects_entire_update_and_allows_export() {
    let root = tempfile::tempdir().unwrap();
    let mut store = open(root.path());
    let path = root.path().join("settings.toml");
    let keys = root.path().join("keybinds.toml");
    let original = fs::metadata(&keys).unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&keys, readonly).unwrap();
    let mut prefs = Preferences {
        language: "ru".into(),
        ..Preferences::default()
    };
    prefs.bindings.insert("undo".into(), String::new());
    store.change(prefs.clone());
    wait(&mut store, |s| s.error().is_some());
    assert!(store.error().unwrap().contains("keybinds.toml"));
    assert!(
        fs::read_to_string(path)
            .unwrap()
            .contains("language = \"auto\"")
    );
    assert_eq!(store.prefs(), &prefs);
    let out = root.path().join("rescue.toml");
    store.export(out.clone());
    wait(&mut store, |s| s.exported().is_some());
    assert_eq!(Disk::import(&out, &Preferences::default()).unwrap(), prefs);
    fs::set_permissions(keys, original).unwrap();
}

#[test]
fn unusable_profile_root_reports_path_without_changing_user_file() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("data");
    fs::write(&file, "existing file").unwrap();
    let mut store = open(&file);
    assert!(store.error().unwrap().contains(&file.display().to_string()));
    assert_eq!(store.prefs(), &Preferences::default());
    store.export(root.path().join("rescue.toml"));
    wait(&mut store, |s| s.exported().is_some());
    assert_eq!(fs::read_to_string(file).unwrap(), "existing file");
}

#[test]
fn incomplete_editor_write_does_not_replace_active_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("settings.toml");
    fs::write(&path, "general.language = 'ru'").unwrap();
    let mut store = open(root.path());
    fs::write(&path, "").unwrap();
    // Position writes are acknowledged on the first timer tick, just before the file scan.
    store.set_position(1, 2);
    assert!(matches!(
        store.events.recv_timeout(Duration::from_secs(5)),
        Ok(Event::Position(Ok(())))
    ));
    fs::write(&path, "general.language = 'uk'").unwrap();
    wait(&mut store, |s| {
        assert_ne!(s.prefs().language, "auto");
        s.prefs().language == "uk"
    });
}

#[test]
fn partial_import_only_replaces_the_selected_file() {
    let mut current = Preferences {
        language: "uk".into(),
        ..Preferences::default()
    };
    current.bindings.insert("settings".into(), "F12".into());
    let keys = format::import(Path::new("keys.toml"), "bindings.undo = 'U'", &current).unwrap();
    assert_eq!(keys.language, "uk");
    assert_eq!(keys.bindings["undo"], "U");
    assert_eq!(keys.bindings["settings"], "Ctrl+,");
    let settings = format::import(
        Path::new("prefs.toml"),
        "window = {always_on_top=false}",
        &current,
    )
    .unwrap();
    assert!(!settings.always_on_top);
    assert_eq!(settings.bindings["settings"], "F12");
    assert_eq!(settings.language, "auto");
}

#[test]
fn inline_and_dotted_tables_remain_valid_after_edit() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("settings.toml");
    fs::write(&path, "general.language = 'ru'\nwindow = { always_on_top = false } # flags\n[engine.future]\nthreads = 3\n").unwrap();
    let mut store = open(root.path());
    assert!(!store.prefs().always_on_top);
    store.change(Preferences::default());
    drop(store);
    let reopened = open(root.path());
    assert_eq!(reopened.error(), None);
    assert_eq!(reopened.prefs(), &Preferences::default());
    let saved = fs::read_to_string(path).unwrap();
    assert!(saved.contains("threads = 3"));
    assert!(saved.contains("# flags"));
}

#[cfg(windows)]
#[test]
fn blocked_portable_directory_still_allows_export_elsewhere() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    fs::create_dir(&data).unwrap();
    // The Windows read-only attribute on a directory does not restrict writes.
    // Deny only file and subdirectory creation in this disposable empty directory.
    let acl = std::process::Command::new("icacls.exe")
        .arg(&data)
        .args(["/deny", "*S-1-1-0:(WD,AD)"])
        .output()
        .unwrap();
    assert!(acl.status.success(), "{acl:?}");
    let mut store = open(&data);
    assert!(store.error().unwrap().contains(&data.display().to_string()));
    assert_eq!(store.prefs(), &Preferences::default());
    let rescue = root.path().join("export.toml");
    store.export(rescue.clone());
    wait(&mut store, |s| s.exported().is_some());
    assert!(rescue.is_file());
    assert_eq!(fs::read_dir(data).unwrap().count(), 0);
    drop(store);
    root.close().unwrap();
}

#[test]
fn library_is_opt_in_and_does_not_override_an_existing_shortcut() {
    let prefs = Preferences::default();
    let path = Path::new("settings.toml");
    assert!(!prefs.autosave);
    let enabled = format::import(path, "[library]\nautosave=true", &prefs).unwrap();
    assert!(enabled.autosave);
    assert_eq!(
        format::import(path, &format::exchange(&enabled), &prefs).unwrap(),
        enabled
    );
    let legacy = format::import(path, "[bindings]\nsettings='Ctrl+L'", &prefs).unwrap();
    assert_eq!(legacy.bindings["settings"], "Ctrl+L");
    assert_eq!(legacy.bindings["library"], "");
}

#[test]
fn experience_preferences_are_opt_in_and_portable() {
    let p = Preferences::default();
    let x = &p.experience;
    assert!(
        !x.close_to_tray
            && !x.minimize_to_tray
            && !x.sound
            && !x.check_updates
            && !x.download_updates
    );
    assert_eq!(x.notifications, "in_app");
    let path = std::path::Path::new("prefs.toml");
    let prefs=format::import(path,"[general]\nnotifications='desktop'\ndo_not_disturb=true\n[window]\nclose_to_tray=true\n[audio]\nvolume=0.61\nsound_pack='minimal'\n[updates]\nchannel='nightly'\ncheck_updates=true",&p).unwrap();
    assert_eq!(prefs.experience.volume, Volume(61));
    assert!(
        prefs.experience.do_not_disturb
            && prefs.experience.close_to_tray
            && prefs.experience.check_updates
    );
    assert_eq!(
        format::import(path, &format::exchange(&prefs), &p).unwrap(),
        prefs
    );
    for text in [
        "[audio]\nvolume=-0.1",
        "[audio]\nvolume=1.1",
        "[audio]\nvolume=nan",
        "[audio]\nsound_pack='a'",
        "[updates]\nchannel='dev'",
        "[general]\nnotifications='both'",
    ] {
        assert!(format::import(path, text, &p).is_err(), "{text}");
    }
}
