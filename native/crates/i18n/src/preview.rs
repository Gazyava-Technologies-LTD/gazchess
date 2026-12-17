//! Opt-in translation preview for the Developer window only. Entries can
//! be retained by rendered GPUI views. Intern distinct values in a fixed
//! byte / entry budget rather than invalidating a static label on refresh.
use crate::{
    LANGUAGES,
    catalog::{self, Messages},
    translations,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    LazyLock, RwLock,
    atomic::{AtomicBool, Ordering},
};

const MAX_BYTES: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 8192;

#[derive(Default)]
struct Preview {
    strings: BTreeSet<&'static str>,
    bytes: usize,
    active: BTreeMap<String, &'static str>,
    language: usize,
}
static ENABLED: AtomicBool = AtomicBool::new(false);
static DATA: LazyLock<RwLock<Preview>> = LazyLock::new(Default::default);

pub(super) fn message(key: &str, lang: usize) -> Option<&'static str> {
    if !ENABLED.load(Ordering::Acquire) {
        return None;
    }
    let data = DATA.read().ok()?;
    if data.language != lang {
        return None;
    }
    data.active.get(key).copied()
}

pub struct Draft(usize, Messages);

/// Called on a worker. Keys and all named parameters must be present in English.
pub fn parse(lang: &str, source: &str) -> Result<Draft, String> {
    let language = LANGUAGES.iter().position(|v| *v == lang).ok_or("locale")?;
    if source.len() > MAX_BYTES {
        return Err("size".into());
    }
    let messages = catalog::parse(source)?;
    let mut reference = Messages::new();
    for key in messages.keys() {
        let text = translations(key).first().ok_or_else(|| key.to_string())?;
        reference.insert(key.clone(), text.to_string());
    }
    catalog::validate(&reference, &messages)?;
    Ok(Draft(language, messages))
}

impl Draft {
    /// Apply only a completely validated snapshot. The last good one remains
    /// active if the pool is exhausted. No program state is written to disk.
    pub fn apply(self) -> bool {
        let Ok(mut state) = DATA.write() else {
            return false;
        };
        let additions: BTreeSet<_> = self
            .1
            .values()
            .map(String::as_str)
            .filter(|s| !state.strings.contains(*s))
            .collect();
        let size = additions.iter().map(|s| s.len()).sum::<usize>();
        if state.bytes + size > MAX_BYTES || state.strings.len() + additions.len() > MAX_ENTRIES {
            return false;
        }
        state.bytes += size;
        for value in additions {
            state
                .strings
                .insert(Box::leak(value.to_owned().into_boxed_str()));
        }
        state.active = self
            .1
            .into_iter()
            .map(|(key, value)| (key, *state.strings.get(value.as_str()).unwrap()))
            .collect();
        state.language = self.0;
        ENABLED.store(true, Ordering::Release);
        true
    }
}
pub fn clear() {
    ENABLED.store(false, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_is_locale_scoped_and_checks_parameters() {
        let lang = LANGUAGES.iter().position(|s| *s == "lv").unwrap();
        let valid = parse("lv", "[guide]\nsommelier = 'pārbaude'").unwrap();
        assert!(parse("lv", "[engine]\nseconds = 'no parameter'").is_err());
        assert!(parse("lv", "[engine]\nunknown = 'a'").is_err());
        assert!(valid.apply());
        let label = message("guide.sommelier", lang);
        assert_eq!(label, Some("pārbaude"));
        assert_eq!(message("guide.sommelier", 0), None);
        clear();
        assert_eq!(message("guide.sommelier", lang), None);
        assert_eq!(label, Some("pārbaude"));
    }
}
