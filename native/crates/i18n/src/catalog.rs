use std::collections::BTreeMap;

#[cfg_attr(not(test), allow(dead_code))]
pub const LANGUAGES: [&str; 6] = ["en", "ru", "uk", "lv", "be", "en-femboy"];
pub type Messages = BTreeMap<String, String>;

fn flatten(table: toml::Table, prefix: &str, messages: &mut Messages) -> Result<(), String> {
    if table.is_empty() {
        return Err(format!("empty table {prefix}"));
    }
    for (name, value) in table {
        let key = format!("{prefix}{name}");
        if name.is_empty() || name.contains('.') {
            return Err(format!("invalid key {key}"));
        }
        match value {
            toml::Value::Table(nested) => flatten(nested, &format!("{key}."), messages)?,
            toml::Value::String(text) if !text.trim().is_empty() => {
                parameters(&text).map_err(|why| format!("{key}: {why}"))?;
                if messages.insert(key.clone(), text).is_some() {
                    return Err(format!("duplicate message {key}"));
                }
            }
            _ => return Err(format!("{key} must be a non-empty string")),
        }
    }
    Ok(())
}

pub fn parse(source: &str) -> Result<Messages, String> {
    let table = source.parse::<toml::Table>().map_err(|e| e.to_string())?;
    let mut messages = Messages::new();
    flatten(table, "", &mut messages)?;
    Ok(messages)
}

fn parameters(mut text: &str) -> Result<Vec<&str>, String> {
    let mut names = Vec::new();
    while let Some((head, tail)) = text.split_once(['{', '}']) {
        if text.as_bytes()[head.len()] != b'{' {
            return Err("unmatched }".into());
        }
        let (name, rest) = tail.split_once('}').ok_or("unmatched {")?;
        if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            return Err(format!("invalid parameter {name:?}"));
        }
        names.push(name);
        text = rest;
    }
    names.sort_unstable();
    Ok(names)
}

pub fn validate(reference: &Messages, messages: &Messages) -> Result<(), String> {
    for (key, source) in reference {
        let Some(text) = messages.get(key) else {
            return Err(format!("missing message {key}"));
        };
        if parameters(source)? != parameters(text)? {
            return Err(format!(
                "wrong parameters in {key}, expected {:?}",
                parameters(source)?
            ));
        }
    }
    if let Some(key) = messages.keys().find(|k| !reference.contains_key(*k)) {
        return Err(format!("unexpected message {key}"));
    }
    Ok(())
}
