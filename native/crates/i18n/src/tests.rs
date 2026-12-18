use super::*;
use catalog::{parse, validate};

#[test]
fn malformed_catalogs_are_rejected() {
    let english = parse("button = 'Hello {name} {count}'").unwrap();
    assert!(validate(&english, &parse("button = '{count}: {name}'").unwrap()).is_ok());
    for source in [
        "broken",
        "button = 4",
        "button = ['Hello']",
        "button = '   '",
        "button = 'Hello {'",
        "button = 'Hello }'",
        "button = 'Hello {}'",
        "button = 'Hello {a {b}'",
        "other = 'Hello {name} {count}'",
        "button = 'Hello {name} {count}'\nextra = 'Other'",
        "button = '{name}'",
        "button = '{name} {number}'",
        "button = '{name} {count} {count}'",
        "button = '{name} {count}'\nbutton = 'duplicate'",
    ] {
        assert!(
            parse(source)
                .and_then(|mutated| validate(&english, &mutated))
                .is_err(),
            "{source}"
        );
    }
}

#[test]
fn all_catalogs_match_english() {
    assert_eq!(LANGUAGES, catalog::LANGUAGES);
    for folder in [
        "",
        "settings/",
        "about/",
        "pieces/",
        "theme_store/",
        "display/",
        "color/",
        "power/",
        "compare/",
        "arena/",
        "sources/",
        "workbench/",
        "academy/",
        "library/",
        "review/",
        "tray/",
        "experience/",
        "config_editor/",
        "updates/",
        "guide/",
        "coach/",
        "study/",
        "academy_tools/",
        "layout_editor/",
        "sizing/",
        "commands/",
        "vision/",
        "recording/",
        "vision_benchmark/",
        "vision_package/",
    ] {
        let load = |code: &str| {
            let path = format!(
                "{}/../../locales/{folder}{code}.toml",
                env!("CARGO_MANIFEST_DIR")
            );
            parse(&std::fs::read_to_string(path).unwrap()).unwrap()
        };
        let english = load("en");
        for code in LANGUAGES {
            validate(&english, &load(code)).unwrap_or_else(|e| panic!("{folder}{code}: {e}"));
        }
    }
}

#[test]
fn system_locales_use_language_part_only() {
    for (system, expected) in [
        ("uk-UA", "uk"),
        ("LV_lv.UTF-8", "lv"),
        ("be@latin", "be"),
        ("ru_RU", "ru"),
        ("en-femboy", "en"),
        ("zh-CN", "en"),
        ("", "en"),
    ] {
        assert_eq!(LANGUAGES[resolve("auto", system)], expected);
    }
}

#[test]
fn switch_explicitly_without_touching_data() {
    let raw = "r1bqk2r/pp1p1ppp/2p2n2/2b1p3/2B1P3/2NP1N2/PPP2PPP/R1BQ1RK1 w kq - 0 7";
    for code in LANGUAGES {
        set_language(code);
        assert_eq!(language(), code);
        assert_eq!(tr_en("widget.board"), "Board");
        assert_eq!(
            tr("widget.board"),
            lookup("widget.board", resolve(code, "lv"))
        );
        assert!(tr_format("engine.depth", &[("depth", "37")]).contains("37"));
        let data = tr_format("widget.shortcut", &[("action", "{key}"), ("key", raw)]);
        assert_eq!(data, format!("{{key}} · {raw}"));
        let detail = r"C:\Пример {key}\stockfish.exe (os error 2)";
        let error = messages::notice(&format!("Не удалось запустить Stockfish · {detail}"), false);
        assert_eq!(error.text, tr("notice.stockfish"));
        assert!(error.hint.ends_with(detail));
        assert_eq!(
            messages::outcome("Мат. Победили белые"),
            tr("game.white_wins")
        );
        assert_eq!(
            messages::notice(
                "Захват прерван. Изменились параметры экрана. Повтори поиск.",
                true
            )
            .text,
            tr("notice.changed")
        );
        assert!(
            messages::notice(
                "Не найден test-{name}.dll. Проверь комплект GazChess.",
                true
            )
            .text
            .contains("test-{name}.dll")
        );
        assert_eq!(
            analysis_time(900),
            if code.starts_with("en") {
                "0.9 s"
            } else if code == "lv" {
                "0,9 s"
            } else {
                "0,9 с"
            }
        );
    }
    set_language("en");
}
