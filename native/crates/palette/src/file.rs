use crate::{ALL_ROLES, BUILTINS, Color, Palette, Role, builtin};
use std::fmt;
use toml_edit::{Document, DocumentMut, Item, Table, TableLike, value};

/// An id is a single filename stem on both platforms. Keep it independent
/// of the user-visible, translatable display name.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
        && !BUILTINS.contains(&id)
        && !matches!(id, "con" | "aux" | "nul" | "prn")
        && !matches!(
            id.as_bytes(),
            [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
        )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemeError {
    pub line: usize,
    pub key: String,
    pub reason: &'static str,
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} ({})", self.line, self.key, self.reason)
    }
}

impl std::error::Error for ThemeError {}

fn error(
    source: &str,
    span: Option<std::ops::Range<usize>>,
    key: &str,
    reason: &'static str,
) -> ThemeError {
    let offset = span.map_or(0, |s| s.start.min(source.len()));
    let line = source.as_bytes()[..offset]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1;
    ThemeError {
        line,
        key: key.to_owned(),
        reason,
    }
}

fn metadata(source: &str, table: &dyn TableLike, name: &'static str) -> Result<String, ThemeError> {
    let item = table.get(name);
    if name == "author" && item.is_none() {
        return Ok(String::new());
    }
    let text = item.and_then(Item::as_str);
    let valid = match (name, text) {
        ("version", Some("1.0")) => true,
        ("version", _) => false,
        ("base", Some(id)) => BUILTINS.contains(&id),
        ("name" | "author", Some(s)) => {
            (name == "author" || !s.trim().is_empty())
                && !s.chars().any(char::is_control)
                && !s.contains(['\u{202e}', '\u{202d}', '\u{2028}', '\u{2029}'])
        }
        _ => false,
    };
    if !valid {
        return Err(error(
            source,
            item.and_then(Item::span),
            &format!("theme.{name}"),
            name,
        ));
    }
    Ok(text.unwrap().to_owned())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemeFile {
    pub name: String,
    pub author: String,
    pub base: String,
    pub palette: Palette,
}

impl ThemeFile {
    /// Parse an untrusted exchange filename and its contents, without opening it.
    pub fn import(filename: &str, source: &str) -> Result<Self, ThemeError> {
        if !filename.strip_suffix(".toml").is_some_and(valid_id) {
            return Err(error(source, None, filename, "filename"));
        }
        Self::parse(source)
    }

    /// Parse a document already associated with a validated local id. Source
    /// spans refer to the unmodified input, even with CRLF and non-ASCII names.
    pub fn parse(source: &str) -> Result<Self, ThemeError> {
        let doc = Document::parse(source).map_err(|e| error(source, e.span(), "TOML", "syntax"))?;
        let section = doc.get("theme");
        let theme = section
            .and_then(Item::as_table_like)
            .ok_or_else(|| error(source, section.and_then(Item::span), "theme", "section"))?;
        metadata(source, theme, "version")?;
        let base = metadata(source, theme, "base")?;
        let name = metadata(source, theme, "name")?;
        let author = metadata(source, theme, "author")?;
        let mut palette = builtin(&base).expect("validated built-in base");
        for (group, item) in doc.iter() {
            let Some(values) = item
                .as_table_like()
                .filter(|_| matches!(group, "theme" | "ui" | "board" | "analysis" | "status"))
            else {
                return Err(error(source, item.span(), group, "section"));
            };
            for (field, value) in values.iter() {
                if group == "theme" && matches!(field, "name" | "author" | "base" | "version") {
                    continue;
                }
                let key = format!("{group}.{field}");
                let role =
                    Role::from_key(&key).ok_or_else(|| error(source, value.span(), &key, "key"))?;
                palette[role] = value
                    .as_str()
                    .and_then(Color::from_hex)
                    .ok_or_else(|| error(source, value.span(), &key, "color"))?;
            }
        }
        Ok(Self {
            name,
            author,
            base,
            palette,
        })
    }

    /// Serialize only overrides against the built-in root. An exported copy
    /// never depends on a user's other themes or the original image.
    pub fn to_toml(&self) -> Result<String, ThemeError> {
        let Some(base) = builtin(&self.base) else {
            return Err(error("", None, "theme.base", "base"));
        };
        let mut doc = DocumentMut::new();
        let mut theme = Table::new();
        theme["name"] = value(&self.name);
        theme["author"] = value(&self.author);
        theme["version"] = value("1.0");
        theme["base"] = value(&self.base);
        doc["theme"] = Item::Table(theme);
        for &role in ALL_ROLES {
            if base[role] != self.palette[role] {
                let (group, field) = role.key().split_once('.').unwrap();
                doc[group].or_insert(toml_edit::table());
                doc[group][field] = value(self.palette[role].hex());
            }
        }
        let text = doc.to_string();
        Self::parse(&text)?;
        Ok(text)
    }
}
