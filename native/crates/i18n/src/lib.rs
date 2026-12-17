//! Offline messages for GazChess. Each lookup uses the current language.
use std::sync::atomic::{AtomicUsize, Ordering};

pub mod messages;

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

fn resolve(code: &str, system: &str) -> usize {
    let locale = if code == "auto" {
        system.split(['-', '_', '.', '@']).next().unwrap_or("")
    } else {
        code
    };
    LANGUAGES
        .iter()
        .position(|language| locale.eq_ignore_ascii_case(language))
        .unwrap_or(0)
}

/// Keep the saved code intact. The optional English variant is manual only.
pub fn set_language(code: &str) {
    let system = if code == "auto" {
        sys_locale::get_locale().unwrap_or_default()
    } else {
        String::new()
    };
    ACTIVE.store(resolve(code, &system), Ordering::Relaxed);
}

pub fn language() -> &'static str {
    LANGUAGES[ACTIVE.load(Ordering::Relaxed)]
}

/// Format a duration without changing the saved millisecond count.
pub fn analysis_time(ms: u32) -> String {
    let mut value = (f64::from(ms) / 1000.).to_string();
    if !language().starts_with("en") {
        value = value.replace('.', ",");
    }
    tr_format("engine.seconds", &[("value", &value)])
}

fn lookup(key: &str, index: usize) -> &'static str {
    let Ok(i) = MESSAGES.binary_search_by_key(&key, |(name, _)| *name) else {
        eprintln!("missing English message: {key}");
        return "…";
    };
    let values = &MESSAGES[i].1;
    if values[index].is_empty() {
        eprintln!("missing {} translation: {key}", LANGUAGES[index]);
        return values[0];
    }
    values[index]
}

pub fn tr(key: &str) -> &'static str {
    let index = ACTIVE.load(Ordering::Relaxed);
    preview::message(key, index).unwrap_or_else(|| lookup(key, index))
}

pub fn tr_en(key: &str) -> &'static str {
    lookup(key, 0)
}

/// All compiled translations for searching a label without changing the
/// active locale. Every catalog is verified against English at build time.
pub fn translations(key: &str) -> &'static [&'static str] {
    MESSAGES
        .binary_search_by_key(&key, |(name, _)| *name)
        .map_or(&[], |i| MESSAGES[i].1.as_slice())
}

/// Substitute once. Braces in user paths, diagnostics or chess notation are data.
pub fn tr_format(key: &str, values: &[(&str, &str)]) -> String {
    let mut template = tr(key);
    let mut output = String::with_capacity(template.len());
    while let Some((before, tail)) = template.split_once('{') {
        let (name, rest) = tail.split_once('}').expect("checked message");
        output.push_str(before);
        if let Some((_, value)) = values.iter().find(|(k, _)| *k == name) {
            output.push_str(value);
        } else {
            eprintln!("missing parameter {name} in {key}");
            output.push('…');
        }
        template = rest;
    }
    output.push_str(template);
    output
}

mod catalog;
pub mod preview;

#[cfg(test)]
mod tests;
