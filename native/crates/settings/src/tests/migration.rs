//! Fixed historical TOML rather than the current serializer's output.
//! Both storage layouts run on every host without changing process globals.
use super::*;

const FOUNDATION: &str = r#"schema_version = 1
[general]
language = "uk"
[appearance]
theme = "carbon" # пользовательский комментарий
[engine]
analysis_ms = 2500
[window]
always_on_top = false
remember_position = true
[additional]
local = "сохранить"
"#;

// These two keys were available for customization before Previous Tab
// and Library were added to the default command map.
const OLD_KEYS: &str = r#"schema_version = 1
[bindings]
settings = "Ctrl+Shift+Tab"
toggle_capture = "Ctrl+L" # моя клавиша
redo = ""
future_action = "Alt+F7"
"#;

const GAME: &str = "[Result \"*\"]\n\n1. e4 e5 *\n";

#[test]
fn foundation_profile_survives_upgrade_and_restart_in_both_standard_layouts() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("Домашний каталог");
    for paths in [
        Paths::unified(home.join("Local/GazChess"), false),
        Paths {
            config: home.join(".config/gazchess"),
            data: home.join(".local/share/gazchess"),
            cache: home.join(".cache/gazchess"),
            logs: home.join(".local/state/gazchess"),
            state: home.join(".local/state/gazchess"),
            portable: false,
        },
    ] {
        paths.prepare().unwrap();
        let config = paths.config.join("settings.toml");
        let keys = paths.config.join("keybinds.toml");
        let game = paths.data.join("games/Партия.pgn");
        fs::create_dir_all(game.parent().unwrap()).unwrap();
        fs::write(&game, GAME).unwrap();
        fs::write(&config, FOUNDATION).unwrap();
        fs::write(&keys, OLD_KEYS).unwrap();
        fs::write(paths.state.join("window.toml"), "x = -210\ny = 34\n").unwrap();

        let start = || Store::start(Ok(paths.clone()), None);
        let mut store = start();
        assert_eq!(store.error(), None);
        assert!(!store.portable());
        assert_eq!(store.position(), Some((-210, 34)));
        let mut p = store.prefs().clone();
        assert_eq!(p.language, "uk");
        assert_eq!(p.theme, "carbon");
        assert_eq!(p.analysis_ms, 2500);
        assert!(!p.always_on_top && p.remember_position);
        assert_eq!(p.bindings["settings"], "Ctrl+Shift+Tab");
        assert_eq!(p.bindings["toggle_capture"], "Ctrl+L");
        for name in ["previous_tab", "library", "redo"] {
            assert_eq!(p.bindings[name], "");
        }
        assert!(!p.experience.check_updates && !p.experience.download_updates);
        assert_eq!(fs::read_to_string(&config).unwrap(), FOUNDATION);
        assert_eq!(fs::read_to_string(&keys).unwrap(), OLD_KEYS);

        p.language = "lv".into();
        p.bindings.insert("new_tab".into(), "Ctrl+N".into());
        store.change(p.clone());
        store.set_layout_size(WindowLayout::Studio, (840, 680));
        drop(store);
        let restored = start();
        assert_eq!(restored.error(), None);
        assert_eq!(restored.prefs(), &p);
        assert_eq!(restored.position(), Some((-210, 34)));
        assert_eq!(restored.layout_size(WindowLayout::Studio), Some((840, 680)));
        let settings = fs::read_to_string(config).unwrap();
        assert!(settings.contains("# пользовательский комментарий"));
        assert!(settings.contains("local = \"сохранить\""));
        let bindings = fs::read_to_string(keys).unwrap();
        assert!(bindings.contains("# моя клавиша"));
        assert!(bindings.contains("future_action = \"Alt+F7\""));
        assert_eq!(fs::read_to_string(game).unwrap(), GAME);
    }
}

fn portable(package: &Path) -> Store {
    let paths = Paths::discover(&package.join("GazChess.exe")).unwrap();
    assert!(paths.portable);
    assert_eq!(paths.config, package.join("data"));
    Store::start(Ok(paths), None)
}

#[test]
fn workbench_and_studio_relocate_with_relative_assets_and_local_state() {
    const WORKBENCH: &str = r#"schema_version = 1
[appearance]
background_image = "images/фон.png"
scale = 125
[engine.review]
profile = "custom"
threads = 3
[capture]
source = "area"
interval_ms = 250
[window]
snap_distance = 23
"#;
    let dir = tempfile::tempdir().unwrap();
    for (edition, extra) in [
        ("Workbench", ""),
        ("Studio", "[library]\nautosave = true\n"),
    ] {
        let source = dir.path().join(edition);
        let target = dir.path().join(format!("Перенос — {edition}"));
        let data = source.join("data");
        for subdir in ["images", "state", "games"] {
            fs::create_dir_all(data.join(subdir)).unwrap();
        }
        fs::write(data.join("settings.toml"), format!("{WORKBENCH}{extra}")).unwrap();
        fs::write(data.join("images/фон.png"), b"image fixture").unwrap();
        fs::write(data.join("games/local.pgn"), GAME).unwrap();
        fs::write(
            data.join("state/window.toml"),
            "[sizes]\nwide = [620, 480]\n",
        )
        .unwrap();

        let mut store = portable(&source);
        assert_eq!(store.error(), None);
        let mut p = store.prefs().clone();
        assert_eq!(p.appearance.scale, 125);
        assert_eq!(p.appearance.background_image, "images/фон.png");
        assert_eq!(p.engines.review.threads, 3);
        assert_eq!(p.capture.interval_ms, 250);
        assert_eq!(p.snap_distance, 23);
        assert_eq!(p.autosave, edition == "Studio");
        p.experience.channel = "nightly".into();
        p.experience.notify_updates = false;
        store.change(p.clone());
        drop(store);

        fs::rename(&source, &target).unwrap();
        let moved = portable(&target);
        assert_eq!(moved.error(), None);
        assert_eq!(moved.prefs(), &p);
        assert_eq!(moved.layout_size(WindowLayout::Wide), Some((620, 480)));
        let image = moved
            .config_dir()
            .join(&moved.prefs().appearance.background_image);
        assert_eq!(fs::read(image).unwrap(), b"image fixture");
        assert_eq!(
            fs::read_to_string(moved.paths().data.join("games/local.pgn")).unwrap(),
            GAME
        );
        assert!(moved.paths().state.join("last-good.toml").is_file());
        assert!(!source.exists());
    }
}
