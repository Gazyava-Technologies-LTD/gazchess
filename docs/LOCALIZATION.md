# GazChess localization

Version 0.2.1 hard-coded UI and error strings in Rust. Since **0.3.0 Foundation**, the application and [Settings](SETTINGS.md) have shared a translation system. The 1.0.0 candidate checked 1,161 keys and their parameters per language.

## Required languages

Foundation places existing messages in the [root catalogs](../native/locales), preferences in [settings](../native/locales/settings) and application information in [about](../native/locales/about). Each directory has six UTF-8 TOML files checked together at build time and in CI. Display paths, original TOML diagnostics and OS codes as technical details after a localized message.

| Code | Menu label | Automatic selection |
| --- | --- | --- |
| `en` | English | English and unsupported system languages |
| `ru` | Русский | Russian |
| `uk` | Українська | Ukrainian |
| `lv` | Latviešu | Latvian |
| `be` | Беларуская | Belarusian |
| `en-femboy` | English (Femboy) | Manual selection only |

[settings.toml](SETTINGS.md) defaults to `general.language = "auto"`. For automatic selection, lowercase the language code and strip region and encoding suffixes. For example, `uk-UA` selects `uk` and `lv_LV.UTF-8` selects `lv`. Preserve explicit choices across system language changes. Always show native language names.

## Message contract

Each directory under `native/locales/`, including the root, has one `<code>.toml` per language. The [build script](../native/crates/i18n/build.rs) combines these into six offline catalogs. Test draft translations in [Developer mode](DEVELOPMENT.md#developer-mode). Match the key structure of `en.toml` in every language.

```toml
[settings]
title = "Settings"
search = "Search settings"
language = "Language"

[capture]
start = "Generate Session"
stop = "Stop"
board_lost = "Board lost. Search again?"

[engine]
depth = "Depth {depth}"
unavailable = "Could not start {engine}"
```

- GPUI components use semantic keys and named arguments. Translate entire phrases so languages can reorder words. Use local grammar for numbers and units.
- Pass event codes and data between modules, including engine, capture, recognition and file errors. Explain the problem and remedy in the selected language. Preserve raw diagnostics in details.
- Cover menus, titles, tooltips, accessible names, notifications, statuses, wizards, help, commands and editor messages. Palette search accepts localized and English names and shows bindings.
- Preserve proper names, paths, user content and identifiers. Keep FEN, PGN, coordinates, mate notation, UCI output and values exact. The UI can localize decimal separators. TOML uses a period.
- Refresh every open window and current status on language changes, including the trainer. Preserve focus, input, position and activity. Use short labels and full tooltips in narrow panels.

### English (Femboy)

Maintain a separate playful English catalog. Everyday actions can use `Settings :3`, `Let's play~` and `Brain go brrr…`. Keep deletion, capture consent, analysis results and errors precise. Confirmation buttons must name the action. Global letter substitutions would corrupt notation and filenames.

## Acceptance and CI

1. Parse all six files and compare keys, types, nonempty values and named placeholders against English. Check every grammatical form. Missing files, missing or extra keys, missing arguments and TOML errors fail the check.
2. Test automatic selection, explicit switches, persistence and offline use. Never select `en-femboy` automatically. If a runtime key is missing, display English and log the key.
3. Check Widget, Compact, Wide, the FEN editor and Settings in every language. Labels, numbers and shortcuts must fit. Verify glyphs for `і ї є ґ ў ā ģ ķ ļ ņ š ž`. Expand coverage with the [roadmap](ROADMAP.md).
4. Compare copied FEN and analysis of the same position before and after switching languages. Test Latin and Cyrillic text input and shortcuts.
