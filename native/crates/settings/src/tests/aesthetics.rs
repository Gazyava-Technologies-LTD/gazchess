use super::*;

fn load(text: &str) -> Result<Preferences, String> {
    format::import(Path::new("example.toml"), text, &Preferences::default())
}

#[test]
fn foundation_profile_remains_readable_and_preserves_comments() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("settings.toml");
    let old = "schema_version = 1\n[appearance]\ntheme = 'carbon' # active\nallow_resize = false\n[engine]\nanalysis_ms = 300\n";
    fs::write(&path, old).unwrap();
    let mut store = open(root.path());
    assert_eq!(store.error(), None);
    assert_eq!(store.prefs().theme, "carbon");
    assert_eq!(store.prefs().appearance, Appearance::default());
    assert_eq!(store.prefs().board, BoardStyle::default());
    assert_eq!(fs::read_to_string(&path).unwrap(), old);
    let mut changed = store.prefs().clone();
    changed.appearance.scale = 125;
    store.change(changed.clone());
    drop(store);
    assert_eq!(open(root.path()).prefs(), &changed);
    let saved = fs::read_to_string(path).unwrap();
    for key in [
        "# active",
        "allow_resize = false",
        "scale = 125",
        "[font_ui]",
        "[board]",
        "[arrow_3]",
    ] {
        assert!(saved.contains(key), "{key} missing");
    }
}

#[test]
fn all_style_fields_roundtrip_through_files_and_export() {
    let font = |family: &str, size, weight| FontStyle {
        family: family.into(),
        size,
        weight,
    };
    let arrow = |kind: &str, color: &str| ArrowStyle {
        kind: kind.into(),
        color: color.into(),
        thickness: 18,
        opacity: 66,
        head: 28,
        outline: false,
    };
    let prefs = Preferences {
        theme: "user-harbor".into(),
        appearance: Appearance {
            sommelier: true,
            allow_resize: true,
            scale: 150,
            ui: font("Имена", 24, 900),
            notation: font("Rīga", 9, 100),
            numbers: font("Digits", 11, 585),
            blur: "acrylic".into(),
            opacity: 40,
            background_opacity: 0,
            glass_titlebar: true,
            glass_menus: true,
            background_image: "фон/изображение.png".into(),
            image_opacity: 45,
            radius: 24,
            shadows: false,
            animations: false,
            spacing: 16,
            border: 4,
        },
        board: BoardStyle {
            linked: false,
            theme: "matcha".into(),
            pieces: "user-2_pieces".into(),
            coordinates: "inside".into(),
            orientation: "black".into(),
            piece_size: 50,
            padding: 24,
            radius: 16,
            border: true,
            surface: "custom".into(),
            image: r"Images\Доска.jpg".into(),
            last_move: false,
            legal: false,
            check: false,
            animation_ms: 500,
            annotation: "square".into(),
            arrows: [
                arrow("rounded", "#ABCDEF"),
                arrow("neon", "#00ffCC66"),
                arrow("off", ""),
            ],
        },
        ..Preferences::default()
    };
    assert_eq!(load(&format::exchange(&prefs)).unwrap(), prefs);
    let root = tempfile::tempdir().unwrap();
    let mut store = open(root.path());
    store.change(prefs.clone());
    drop(store);
    let mut store = open(root.path());
    assert_eq!(store.prefs(), &prefs);
    let mut board_only = prefs.clone();
    board_only.board.arrows[0].color.clear();
    store.change(board_only.clone());
    drop(store);
    assert_eq!(open(root.path()).prefs(), &board_only);
}

#[test]
fn identifiers_and_theme_names_are_checked_before_application() {
    for id in [
        "graphite",
        "carbon",
        "midnight",
        "sakura",
        "matcha",
        "paper",
        "snow",
        "oled",
        "gruvbox",
        "user-0",
        "user-one_two-3",
        &format!("user-{}", "z".repeat(64)),
    ] {
        let prefs = load(&format!(
            "[appearance]\ntheme = '{id}'\n[board]\ntheme = '{id}'"
        ))
        .unwrap();
        assert_eq!(prefs.theme, id);
        assert_eq!(prefs.board.theme, id);
    }
    for id in [
        "user-",
        "user-<id>",
        "user-con",
        "user-com9",
        "user-lpt1",
        "user-aux",
        "user-Alpha",
        "user-../other",
        "user-_a",
        "user-бумага",
        "user-a.toml",
        &format!("user-{}", "z".repeat(65)),
    ] {
        for field in ["appearance.theme", "board.theme", "board.pieces"] {
            assert!(
                load(&format!("{field} = '{id}'")).is_err(),
                "{field} = {id}"
            );
        }
    }
    assert!(load("appearance.theme = 'user-graphite'").is_err());
}

#[test]
fn invalid_style_reports_the_section_field_and_line() {
    for field in [
        "appearance.scale = 74",
        "appearance.scale = 151",
        "appearance.blur = 'yes'",
        "appearance.opacity = 39",
        "appearance.background_opacity = 101",
        "appearance.image_opacity = 101",
        "appearance.radius = 25",
        "appearance.spacing = 17",
        "appearance.border = 5",
        "font_ui.size = 8",
        "font_notation.weight = 99",
        "font_numbers.weight = 901",
        "board.piece_size = 49",
        "board.padding = 25",
        "board.radius = 17",
        "board.animation_ms = 501",
        "board.coordinates = 'near'",
        "board.orientation = 'top'",
        "board.annotation = 'triangle'",
        "board.surface = 'cloth'",
        "arrow_1.thickness = 0",
        "arrow_2.opacity = 101",
        "arrow_3.head = 3",
        "arrow_3.kind = 'other'",
        "arrow_2.color = 'ABCDEF'",
        "arrow_1.color = '#12345Z00'",
        "arrow_2.color = '#123'",
        "arrow_1.outline = 1",
        "board.legal = 'true'",
    ] {
        let error = load(&format!("# first line\n{field}")).unwrap_err();
        assert!(error.starts_with("example.toml:2:"), "{error}");
        assert!(error.contains(field.split_once(' ').unwrap().0), "{error}");
    }
}

#[test]
fn external_arrow_error_preserves_the_complete_snapshot_until_repaired() {
    let mut store = Store::isolated();
    let path = store.config_dir().join("settings.toml");
    let text = "[appearance]\ntheme = 'oled'\n[arrow_2]\ncolor = '#12345' # line two\n";
    fs::write(&path, text).unwrap();
    wait(&mut store, |s| s.error().is_some());
    assert_eq!(store.prefs(), &Preferences::default());
    assert!(store.error().unwrap().contains("settings.toml:4:"));
    fs::write(&path, text.replace("#12345", "#123456")).unwrap();
    wait(&mut store, |s| s.error().is_none());
    assert_eq!(store.prefs().theme, "oled");
    assert_eq!(store.prefs().board.arrows[1].color, "#123456");
    assert!(store.prefs().board.arrows[0].color.is_empty());
}
