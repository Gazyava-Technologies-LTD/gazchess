use super::{Role::*, *};
use std::collections::BTreeSet;

fn rgb(value: u32) -> Color {
    Color::rgb(value)
}

#[test]
fn classic_themes_match_the_reference_tokens() {
    let source: serde_json::Value =
        serde_json::from_str(include_str!("../../../../docs/rust-gpui/tokens.json")).unwrap();
    let common = &source["common"];
    for id in ["graphite", "carbon"] {
        let p = builtin(id).unwrap();
        let theme = &source["themes"][id];
        for (role, data) in [
            (Background, &theme["editor"]),
            (Panel, &theme["panel"]),
            (Chrome, &theme["chrome"]),
            (Divider, &theme["divider"]),
            (Selected, &theme["selected"]),
            (Accent, &theme["accent"]),
            (Secondary, &theme["secondary"]),
            (Text, &common["text"]),
            (Light, &theme["board"]["light"]),
            (Dark, &theme["board"]["dark"]),
            (Arrow, &theme["board"]["arrow"]),
            (Outline, &theme["board"]["outline"]),
            (Highlight, &theme["board"]["highlight"]),
            (White, &common["forecast"]["white"]),
            (Draw, &common["forecast"]["draw"]),
            (Black, &common["forecast"]["black"]),
            (Focus, &common["keyboardFocus"]),
            (Idle, &common["status"]["idle"]),
            (Capture, &common["status"]["capture"]),
            (Warning, &common["status"]["attention"]),
            (Disabled, &common["disabled"]),
            (Button, &common["action"]["start"]["surface"]),
            (Hover, &common["action"]["start"]["hover"]),
            (Pressed, &common["action"]["start"]["pressed"]),
        ] {
            assert_eq!(
                p[role],
                Color::parse(data.as_str().unwrap()).unwrap(),
                "{id} {role:?}"
            );
        }
    }
}

#[test]
fn every_builtin_has_the_documented_pair_and_no_conflicts() {
    for (id, (background, accent)) in BUILTINS.into_iter().zip([
        (0x282c33, 0x91c3ff),
        (0x131519, 0xeeb3a4),
        (0x101522, 0x829fff),
        (0x211b24, 0xf2a7c6),
        (0x1b211d, 0xa6d5a1),
        (0xf4f6f9, 0x366eb3),
        (0xffffff, 0xe67850),
        (0, 0xffffff),
        (0x282828, 0xfe8019),
    ]) {
        let p = builtin(id).unwrap();
        assert_eq!((p[Background], p[Accent]), (rgb(background), rgb(accent)));
        assert!(p.conflicts().is_empty(), "{id}: {:?}", p.conflicts());
        for &role in ALL_ROLES {
            assert_eq!(Role::from_key(role.key()), Some(role));
            assert_ne!(p[role].alpha(), 0, "{id} {role:?}");
        }
    }
    assert_eq!(Palette::default(), builtin("graphite").unwrap());
    assert_eq!(builtin("user"), None);
}

#[test]
fn hex_rgb_hsv_alpha_and_invalid_ranges() {
    for component in (0..=255).step_by(7) {
        for other in (0..=255).step_by(9) {
            for third in (0..=255).step_by(13) {
                let color = Color(u32::from_be_bytes([component, other, third, 71]));
                let (h, s, v) = color.hsv();
                assert_eq!(Color::from_hsv(h, s, v, color.alpha()), Some(color));
                assert_eq!(Color::parse(&color.hex()), Some(color));
            }
        }
    }
    assert_eq!(Color::parse("#AaBbcCff").unwrap().hex(), "#AABBCC");
    assert_eq!(Color::parse("RGB(255, 0, 0)"), Some(rgb(0xff0000)));
    assert_eq!(Color::parse("hsv(360,100%,100%)"), Some(rgb(0xff0000)));
    assert_eq!(
        Color::parse("rgba(57, 57, 57, 111)"),
        Some(Color(0x3939396f))
    );
    assert_eq!(
        Color::parse("hsva(240,100,100,128)"),
        Some(Color(0x0000ff80))
    );
    for bad in [
        "#abc",
        "#ff00gg",
        "#+abcde",
        "#1234567",
        "rgba(255,0,0)",
        "rgb(0,0,256)",
        "hsv(NaN,100,100)",
        "hsv(0,0,101)",
        "hsva(0,-1,0,255)",
        "hsv(361,0,0)",
    ] {
        assert_eq!(Color::parse(bad), None, "{bad}");
    }
}

#[test]
fn alpha_uses_both_layers_and_actual_backdrop() {
    let red = Color(0xff000080);
    assert_eq!(red.over(rgb(0x0000ff)), rgb(0x80007f));
    assert_eq!(red.over(Color(0x0000ff80)), Color(0xaa0055c0));
    assert_eq!(red.with_alpha(0).over(red), red);
    let mut p = Palette::default();
    p[Background] = Color(0);
    p[Panel] = red;
    assert_eq!(p.opaque(rgb(0x0000ff))[Panel], rgb(0x80007f));
    let white = p.conflicts_on(rgb(0xffffff));
    let black = p.conflicts_on(rgb(0x000000));
    let hidden_text = |c: &Conflict| c.role == Text && c.other == Background;
    assert!(white.iter().any(hidden_text));
    assert!(!black.iter().any(hidden_text));
}

#[test]
fn translucent_panel_text_matches_the_rendered_contrast() {
    let theme = ThemeFile::parse(
        r##"[theme]
name = "Translucent text"
version = "1.0"
base = "graphite"
[ui]
background = "#FFFFFF"
panel = "#999999"
text = "#000000B8"
"##,
    )
    .unwrap();
    let issue = theme
        .palette
        .conflicts()
        .into_iter()
        .find(|c| c.role == Text && c.other == Panel)
        .expect("rendered text on the panel fails 4.5:1");
    let rendered = theme.palette.opaque(rgb(0x282c33));
    assert_eq!(issue.ratio, rendered[Text].contrast(rendered[Panel]));
    assert!((issue.ratio - 3.26).abs() < 0.02, "{}", issue.ratio);
}

#[test]
fn detached_board_carries_only_board_roles() {
    let ui = builtin("carbon").unwrap();
    let mut board = builtin("graphite").unwrap();
    board[Arrow] = Color(0x01234567);
    let detached = ui.with_board(board);
    for &role in ALL_ROLES {
        assert_eq!(
            detached[role],
            if role.is_board() {
                board[role]
            } else {
                ui[role]
            }
        );
    }
    assert_eq!(detached.with_board(ui), ui);
    assert_eq!(
        builtin("snow").unwrap().with_board(board)[Arrow],
        board[Arrow]
    );
}

const HARBOR: &str = r##"[theme]
name = "Гавань"
author = "GazChess"
version = "1.0"
base = "carbon"

[ui]
background = "#101522"
panel = "#171D2C"
accent = "#829FFF"

[board]
light = "#A2AFBF"
dark = "#68788C"
arrow = "#75B8FF80"

[analysis]
draw = "#63707E"

[status]
warning = "#E7B578"
"##;

#[test]
fn import_export_inherits_base_and_needs_no_original_image() {
    let mut theme = ThemeFile::import("harbor.toml", HARBOR).unwrap();
    assert_eq!(theme.name, "Гавань");
    assert_eq!(theme.palette[Arrow], Color(0x75b8ff80));
    assert_eq!(theme.palette[Outline], builtin("carbon").unwrap()[Outline]);
    let encoded = theme.to_toml().unwrap();
    assert!(!encoded.contains("outline"));
    assert_eq!(ThemeFile::parse(&encoded).unwrap(), theme);
    theme.name = "Ладдзя \"Іскра\"".into();
    theme.palette = theme
        .palette
        .from_pixels([[33, 117, 200, 190]], &BTreeSet::new())
        .unwrap();
    assert_eq!(ThemeFile::parse(&theme.to_toml().unwrap()).unwrap(), theme);
    for &role in ALL_ROLES {
        theme.palette[role] = Color(0xabcdef00 + role as u32);
    }
    let exported = theme.to_toml().unwrap();
    assert_eq!(ThemeFile::parse(&exported).unwrap(), theme);
}

#[test]
fn errors_point_to_the_offending_utf8_line() {
    for (from, to, line, expected) in [
        ("1.0", "2.0", 4, "version"),
        ("carbon", "not-built-in", 5, "base"),
        ("Гавань", "   ", 2, "name"),
        ("#A2AFBF", "rgb(12,0,0)", 13, "color"),
        ("#75B8FF80", "#777xxxxx", 15, "color"),
        ("draw =", "misspelled =", 18, "key"),
        ("[analysis]", "[invalid]", 17, "section"),
        ("\"#E7B578\"", "[}", 21, "syntax"),
    ] {
        let src = HARBOR.replace(from, to);
        let e = ThemeFile::parse(&src.replace('\n', "\r\n")).unwrap_err();
        assert_eq!((e.line, e.reason), (line, expected), "{e}");
    }
    assert!(ThemeFile::parse(&HARBOR.replace("name =", "name='x'\nname =")).is_err());
    let mut file = ThemeFile::parse(HARBOR).unwrap();
    file.base = "other-custom".into();
    assert_eq!(file.to_toml().unwrap_err().reason, "base");
    file.base = "snow".into();
    file.name = "bad\nname".into();
    assert_eq!(file.to_toml().unwrap_err().reason, "name");
}

#[test]
fn ids_cannot_replace_builtins_or_escape_themes_directory() {
    assert!(valid_id("harbor-2_alt"));
    for id in [
        "",
        ".",
        "..",
        "../x",
        "/tmp/file",
        "a.toml",
        "graphite",
        "con",
        "lpt3",
        "CON",
        "a:b",
        "a\\b",
        "-x",
        " x",
        "x ",
        &"x".repeat(65),
    ] {
        assert!(!valid_id(id), "{id}");
        assert_eq!(
            ThemeFile::import(&format!("{id}.toml"), HARBOR)
                .unwrap_err()
                .reason,
            "filename"
        );
    }
}

#[test]
fn generated_themes_are_readable_in_both_modes() {
    for id in ["graphite", "snow"] {
        let p = builtin(id).unwrap();
        for hue in (0..=360).step_by(5) {
            for (s, v) in [(0., 0.), (0., 100.), (100., 100.), (45., 65.)] {
                let seed = Color::from_hsv(hue as f32, s, v, 255).unwrap();
                let result = p.generate(seed, &BTreeSet::new());
                assert!(
                    result.conflicts().is_empty(),
                    "{id} {seed:?}: {:?}",
                    result.conflicts()
                );
            }
        }
    }
}

#[test]
fn all_three_sources_honor_pins_and_ignore_transparent_pixels() {
    let mut p = Palette::default();
    p[Arrow] = Color(0xabcdefab);
    let pins = BTreeSet::from([Background, Arrow, Check, Capture]);
    let seed = rgb(0x1098a4);
    let from_color = p.generate(seed, &pins);
    let from_pixels = p.from_pixels([[255, 0, 0, 0], seed.rgba()], &pins).unwrap();
    assert_eq!(from_color, from_pixels);
    for candidate in [from_color, from_pixels, p.random(&pins)] {
        for &role in &pins {
            assert_eq!(candidate[role], p[role]);
        }
    }
    assert_eq!(p.from_pixels([], &pins), None);
    assert_eq!(p.from_pixels([[255, 128, 64, 0]], &pins), None);
    assert_eq!(p.random(&ALL_ROLES.iter().copied().collect()), p);
}

#[test]
fn repairs_are_suggested_and_never_change_pinned_values() {
    let mut p = Palette::default();
    p[Text] = Color(0);
    p[Secondary] = p[Panel];
    p[Light] = rgb(0xf4f3ed);
    p[Dark] = rgb(0x202632);
    p[Check] = Color(0);
    p[Arrow] = p[Outline];
    p[Focus] = Color(0);
    let issues = p.conflicts();
    for reason in [
        "text",
        "white_piece",
        "black_piece",
        "check",
        "outline",
        "focus",
    ] {
        assert!(
            issues.iter().any(|issue| issue.reason == reason),
            "{reason}"
        );
    }
    let fixed = p.repaired(&BTreeSet::new());
    assert!(fixed.conflicts().is_empty(), "{:?}", fixed.conflicts());
    let pins = BTreeSet::from([Text, Panel, Background]);
    let partial = p.repaired(&pins);
    for role in pins {
        assert_eq!(p[role], partial[role]);
    }
    assert!(!partial.conflicts().is_empty());
}
