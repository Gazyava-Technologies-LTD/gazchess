use super::*;
use catalog::{parse, validate};
use std::path::Path;

#[path = "../build.rs"]
mod build;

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
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
    let all = build::load(&root).unwrap();
    for messages in &all {
        validate(&all[0], messages).unwrap();
    }
}

#[test]
fn moved_key_fails_before_catalogs_are_merged() {
    let about = parse("[about]\ntitle = 'About'\nlicense = 'License'").unwrap();
    let root = parse("[widget]\nboard = 'Board'").unwrap();
    let moved_from = parse("[about]\ntitle = 'Par'").unwrap();
    let moved_to = parse("[widget]\nboard = 'Galds'\n[about]\nlicense = 'Licence'").unwrap();
    let merged = moved_from.clone().into_iter().chain(moved_to).collect();
    let english = about.clone().into_iter().chain(root).collect();
    assert!(validate(&english, &merged).is_ok());

    let error = build::merge_part(
        Path::new("about/lv.toml"),
        Some(&about),
        moved_from,
        &mut catalog::Messages::new(),
    )
    .unwrap_err();
    assert_eq!(error, "about/lv.toml: missing message about.license");
}

#[test]
fn duplicate_keys_across_locale_files_are_rejected() {
    let mut english = parse("[about]\ntitle = 'About'").unwrap();
    let error = build::merge_part(
        Path::new("about/en.toml"),
        None,
        english.clone(),
        &mut english,
    )
    .unwrap_err();
    assert_eq!(error, "about/en.toml: duplicate about.title");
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
fn retired_catalog_keys_are_absent() {
    for key in [
        "widget.wide",
        "engine.stockfish_time",
        "workbench.go",
        "workbench.selected",
        "library.players",
        "library.result",
        "settings.theme_file",
        "settings.set_error",
    ] {
        assert!(translations(key).is_empty(), "{key}");
    }
}

#[test]
fn update_labels_and_vision_template_exist_in_every_locale() {
    for key in [
        "updates.channel_stable",
        "updates.channel_nightly",
        "updates.mode_portable",
    ] {
        assert_eq!(translations(key).len(), LANGUAGES.len(), "{key}");
    }
    let templates = translations("vision_package.info");
    assert_eq!(templates.len(), LANGUAGES.len());
    for template in templates {
        for parameter in ["{model}", "{runtime}", "{device}"] {
            assert_eq!(template.matches(parameter).count(), 1, "{template}");
        }
    }
}

#[test]
fn vision_package_busy_notice_uses_localized_text() {
    let key = "vision_package.busy";
    let notice = messages::notice(key, true);
    assert!(translations(key).contains(&notice.text.as_str()));
    assert_eq!(notice.hint, notice.text);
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
        for key in ["review.graph_saved", "review.graph_error"] {
            let notice = messages::notice(key, false);
            assert_eq!(notice.text, tr(key), "{code}");
            assert_eq!(notice.hint, notice.text);
        }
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
