//! Embed sorted, checked strings. GPUI never opens or parses locale files.
#[path = "src/catalog.rs"]
mod catalog;

use catalog::{LANGUAGES, Messages};
use std::{env, fs, path::PathBuf};

fn load(code: &str) -> Messages {
    let mut messages = Messages::new();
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
        let path = format!("../../locales/{folder}{code}.toml");
        println!("cargo:rerun-if-changed={path}");
        let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let part = catalog::parse(&source).unwrap_or_else(|e| panic!("{path}: {e}"));
        for (key, value) in part {
            assert!(
                messages.insert(key.clone(), value).is_none(),
                "{path}: duplicate {key}"
            );
        }
    }
    messages
}

fn main() {
    let all = LANGUAGES.map(load);
    for (code, messages) in LANGUAGES.iter().zip(&all) {
        catalog::validate(&all[0], messages).unwrap_or_else(|e| panic!("locale {code}: {e}"));
    }
    let mut output = format!(
        "pub const LANGUAGES: [&str; {}] = {LANGUAGES:?};\nstatic MESSAGES: &[(&str, [&str; LANGUAGES.len()])] = &[\n",
        LANGUAGES.len()
    );
    for key in all[0].keys() {
        let row = all.each_ref().map(|locale| &locale[key]);
        output.push_str(&format!("({key:?}, {row:?}),\n"));
    }
    output.push_str("];\n");
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("messages.rs");
    fs::write(path, output).unwrap();
}
