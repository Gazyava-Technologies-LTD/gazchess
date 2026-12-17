use super::buffer::Buffer;
use gazchess_settings::{TASKS, editor::File};
use std::{collections::BTreeMap, ops::Range};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Token {
    Key,
    Section,
    Number,
    String,
    Bool,
    Comment,
}

/// Never recognize '#' or '=' inside either variety of TOML string.
/// The final byte is carried to the next line for triple-quoted strings.
fn scan(line: &str, mut long: Option<u8>, mut add: impl FnMut(Range<usize>, Token)) -> Option<u8> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut key = long.is_none();
    while i < bytes.len() {
        let start = i;
        let c = bytes[i];
        if long.is_some() || matches!(c, b'\'' | b'"') {
            let delimiter = long.unwrap_or(c);
            let triple = long.is_some() || bytes[i..].starts_with(&[delimiter; 3]);
            let size = if triple { 3 } else { 1 };
            if long.is_none() {
                i += size;
            }
            long = triple.then_some(delimiter);
            while i < bytes.len() {
                if bytes[i] == b'\\' && delimiter == b'"' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i..].starts_with(&[delimiter; 3][..size]) {
                    i += size;
                    long = None;
                    break;
                }
                i += 1;
            }
            add(start..i, if key { Token::Key } else { Token::String });
        } else if c == b'#' {
            add(i..line.len(), Token::Comment);
            break;
        } else if c == b'[' && key {
            i = bytes[i..]
                .iter()
                .position(|&b| b == b']')
                .map_or(line.len(), |x| i + x + 1);
            if bytes.get(i) == Some(&b']') {
                i += 1;
            }
            add(start..i, Token::Section);
        } else if c == b'=' {
            key = false;
            i += 1;
        } else if c.is_ascii_whitespace() || b"[]{},.".contains(&c) {
            i += 1;
        } else {
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !b"[]{}=,'\"#".contains(&bytes[i])
            {
                i += 1;
            }
            let word = &line[start..i];
            let class = if key {
                Token::Key
            } else if matches!(word, "true" | "false") {
                Token::Bool
            } else {
                Token::Number
            };
            add(start..i, class);
        }
    }
    long
}

pub(super) fn tokens(
    line: &str,
    long: &mut Option<u8>,
    visible: Range<usize>,
) -> Vec<(Range<usize>, Token)> {
    let mut spans = vec![];
    *long = scan(line, *long, |r, kind| {
        if r.end > visible.start && r.start < visible.end {
            spans.push((r, kind));
        }
    });
    spans
}
pub(super) fn carry(text: &str) -> Option<u8> {
    text.lines()
        .fold(None, |long, line| scan(line, long, |_, _| {}))
}

pub(super) struct Suggestions {
    pub range: Range<usize>,
    pub items: Vec<String>,
    pub selected: usize,
}
impl Suggestions {
    pub fn step(&mut self, back: bool) {
        let n = self.items.len();
        self.selected = (self.selected + if back { n - 1 } else { 1 }) % n;
    }
}

#[derive(Default)]
pub(super) struct Schema {
    sections: BTreeMap<String, BTreeMap<String, String>>,
}

impl Schema {
    pub fn new(file: File) -> Self {
        let mut sections = BTreeMap::<String, BTreeMap<String, String>>::new();
        let mut section = String::new();
        // Keep completion in sync with all fields produced by the serializer.
        for line in file.template().lines() {
            if line.starts_with('[') {
                section = line.trim_matches(['[', ']']).to_owned();
            } else if let Some((key, value)) = line.split_once('=') {
                sections
                    .entry(section.clone())
                    .or_default()
                    .insert(key.trim().into(), value.trim().into());
            }
        }
        if file == File::Settings {
            for task in TASKS {
                let table = sections
                    .entry(format!("engine.{}", task.key()))
                    .or_default();
                table.insert("engine".into(), "\"stockfish\"".into());
                table.insert("profile".into(), "\"balanced\"".into());
            }
            for field in ["id", "name", "path", "sha256"] {
                sections
                    .entry("engine.external".into())
                    .or_default()
                    .insert(field.into(), "\"\"".into());
            }
        }
        Self { sections }
    }

    pub fn suggest(&self, b: &Buffer, extras: &[String]) -> Option<Suggestions> {
        let row = b.row();
        let start = b.range(row).start;
        let line = b.line(row);
        let before = &b.text[..start];
        let mut section = "";
        let mut state = None;
        for previous in before.lines() {
            state = scan(previous, state, |r, kind| {
                if kind == Token::Section {
                    section = previous[r].trim_matches(['[', ']']).trim();
                }
            });
        }
        if state.is_some() {
            return None;
        }
        let mut end = line.len();
        scan(line, None, |r, kind| {
            if kind == Token::Comment {
                end = r.start;
            }
        });
        let column = b.caret - start;
        if column > end {
            return None;
        }
        let text = &line[..end];
        let prefix = line[..column].trim_start();
        let offset = column - prefix.len();
        let mut options = vec![];
        let range = if prefix.starts_with('[') {
            for name in self.sections.keys().filter(|name| !name.is_empty()) {
                let item = if name == "engine.external" {
                    format!("[[{name}]]")
                } else {
                    format!("[{name}]")
                };
                if item.starts_with(prefix) || name.starts_with(prefix.trim_start_matches('[')) {
                    options.push(item);
                }
            }
            start + offset..start + text.trim_end().len().max(column)
        } else if let Some((key, typed)) = prefix.split_once('=') {
            let key = key.trim();
            let default = self.sections.get(section)?.get(key)?;
            let raw = typed.trim_start();
            let stem = raw.trim_matches(['\'', '"']);
            options = values(section, key, default, extras);
            options.retain(|v| {
                v.trim_matches('"')
                    .to_lowercase()
                    .starts_with(&stem.to_lowercase())
            });
            start + column - raw.len()..start + text.trim_end().len().max(column)
        } else {
            for (name, value) in self.sections.get(section)? {
                if name.starts_with(prefix.trim_end()) {
                    options.push(if text.contains('=') {
                        name.clone()
                    } else {
                        format!("{name} = {value}")
                    });
                }
            }
            if prefix.is_empty() && text.trim().is_empty() {
                for name in self
                    .sections
                    .keys()
                    .filter(|name| !name.is_empty() && name.as_str() != "engine.external")
                {
                    options.push(format!("[{name}]"));
                }
            }
            let key = text.split('=').next().unwrap_or("").trim_end();
            start + offset..start + key.len().max(column)
        };
        if options.is_empty() {
            return None;
        }
        Some(Suggestions {
            range,
            items: options,
            selected: 0,
        })
    }
}

fn values(section: &str, key: &str, default: &str, extras: &[String]) -> Vec<String> {
    let mut options = vec![default.to_owned()];
    let choices: &[&str] = match (section, key) {
        ("bindings", _) => &[""],
        ("general", "language") => &["auto", "en", "ru", "uk", "lv", "be", "en-femboy"],
        ("appearance" | "board", "theme") => &gazchess_palette::BUILTINS,
        ("appearance", "blur") => &["off", "blur", "acrylic", "mica"],
        ("board", "pieces") => &crate::art::SETS,
        ("board", "coordinates") => &["outside", "inside", "off"],
        ("board", "orientation") => &["auto", "white", "black"],
        ("board", "surface") => &["solid", "wood", "custom"],
        ("board", "annotation") => &["circle", "square"],
        ("capture", "source") => &["monitor", "area", "window", "image", "recording"],
        ("capture", "trust") => &["balanced", "strict", "manual"],
        ("engine", "name") | (_, "engine") => &["stockfish", "lc0", "berserk", "reckless"],
        (_, "profile") => &crate::power::PROFILES,
        (_, "kind") if section.starts_with("arrow_") => &[
            "classic",
            "minimal",
            "rounded",
            "neon",
            "dashed",
            "highlight",
            "off",
        ],
        ("updates", "channel") => &["stable", "nightly"],
        ("general", "notifications") => &["in_app", "desktop"],
        ("audio", "sound_pack") => &["classic", "minimal"],
        _ => &[],
    };
    options.extend(choices.iter().map(|name| format!("\"{name}\"")));
    if matches!(key, "theme" | "pieces" | "engine" | "name") {
        options.extend(extras.iter().map(|name| format!("\"{name}\"")));
    }
    if matches!(default, "true" | "false") {
        options.push((default == "false").to_string());
    }
    if (section, key) == ("engine", "analysis_ms") {
        options.extend(["300", "900", "2500"].map(str::to_owned));
    }
    let mut seen = std::collections::BTreeSet::new();
    options.retain(|s| seen.insert(s.clone()));
    options
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaped_quotes_and_multiline_string_hide_comment_markers() {
        let mut long = None;
        let src = r##"key = "a\"#b" # notes"##;
        let ranges = tokens(src, &mut long, 0..src.len());
        assert_eq!(ranges.last().unwrap().1, Token::Comment);
        assert_eq!(&src[ranges.last().unwrap().0.clone()], "# notes");
        let text = "key = '''\n# inside\n";
        let mut state = carry(text);
        assert_eq!(state, Some(b'\''));
        let end = tokens("''' # outside", &mut state, 0..13);
        assert_eq!(state, None);
        assert_eq!(end[0].1, Token::String);
        assert_eq!(end[1].1, Token::Comment);
    }
    #[test]
    fn templates_complete_settings_bindings_booleans_and_custom_values() {
        let settings = Schema::new(File::Settings);
        for (src, want) in [
            ("[gener", "[general]"),
            ("[general]\nlangu", "language = \"auto\""),
            ("[general]\nlanguage = \"r", "\"ru\""),
            (
                "[general]\nnotes='''\n[engine]\n'''\nnotifications = \"d",
                "\"desktop\"",
            ),
            ("[audio]\nsound_pack = \"m", "\"minimal\""),
            ("[engine.review]\nprofile = \"d", "\"deep\""),
            ("[engine]\nanalysis_ms = 25", "2500"),
            ("[window]\nalways_on_top = f", "false"),
            ("[appearance]\ntheme = \"user-h", "\"user-harbor\""),
        ] {
            let mut b = Buffer::new(src);
            b.go(src.len(), false);
            let menu = settings.suggest(&b, &["user-harbor".into()]).unwrap();
            assert!(menu.items.iter().any(|s| s == want), "{src}");
        }
        let mut b = Buffer::new("[bindings]\nnew_t = 'Ctrl+T' # сохранить");
        b.go(b.index_at(1, 5), false);
        let menu = Schema::new(File::Keybinds).suggest(&b, &[]).unwrap();
        b.change(menu.range, &menu.items[0]);
        assert_eq!(b.line(1), "new_tab = 'Ctrl+T' # сохранить");
        b.go(b.text.len(), false);
        assert!(Schema::new(File::Keybinds).suggest(&b, &[]).is_none());
    }
}
