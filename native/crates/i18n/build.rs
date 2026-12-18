//! Embed sorted, checked strings. GPUI never opens or parses locale files.
#[cfg(not(test))]
#[path = "src/catalog.rs"]
mod catalog;

#[cfg(test)]
use crate::catalog;
use catalog::{LANGUAGES, Messages};
use std::{fs, path::Path};

pub(crate) fn merge_part(
    path: &Path,
    english: Option<&Messages>,
    part: Messages,
    messages: &mut Messages,
) -> Result<(), String> {
    if let Some(english) = english {
        catalog::validate(english, &part).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    for (key, value) in part {
        if messages.contains_key(&key) {
            return Err(format!("{}: duplicate {key}", path.display()));
        }
        messages.insert(key, value);
    }
    Ok(())
}

fn read(path: &Path) -> Result<Messages, String> {
    if !cfg!(test) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|source| catalog::parse(&source))
        .map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn load(root: &Path) -> Result<[Messages; LANGUAGES.len()], String> {
    let mut all = std::array::from_fn(|_| Messages::new());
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
        let english_path = root.join(format!("{folder}en.toml"));
        let english = read(&english_path)?;
        for (code, messages) in LANGUAGES[1..].iter().zip(&mut all[1..]) {
            let path = root.join(format!("{folder}{code}.toml"));
            merge_part(&path, Some(&english), read(&path)?, messages)?;
        }
        merge_part(&english_path, None, english, &mut all[0])?;
    }
    Ok(all)
}

#[cfg(not(test))]
fn main() {
    let all = load(Path::new("../../locales")).unwrap_or_else(|e| panic!("{e}"));
    let mut output = format!(
        "pub const LANGUAGES: [&str; {}] = {LANGUAGES:?};\nstatic MESSAGES: &[(&str, [&str; LANGUAGES.len()])] = &[\n",
        LANGUAGES.len()
    );
    for key in all[0].keys() {
        let row = all.each_ref().map(|locale| &locale[key]);
        output.push_str(&format!("({key:?}, {row:?}),\n"));
    }
    output.push_str("];\n");
    let path = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("messages.rs");
    fs::write(path, output).unwrap();
}
