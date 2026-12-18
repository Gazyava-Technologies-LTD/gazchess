//! Engine assignments are preferences. The path and digest are untrusted
//! metadata, including when they come from a previously saved profile.
//! Permission to run an executable must be established separately.
use crate::{model::Invalid, style::custom_id};
use std::{collections::BTreeSet, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum Task {
    Manual,
    Session,
    Opponent,
    Review,
}

pub const TASKS: [Task; 4] = [Task::Manual, Task::Session, Task::Opponent, Task::Review];

impl Task {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Session => "session",
            Self::Opponent => "opponent",
            Self::Review => "review",
        }
    }

    pub(crate) const fn section(self) -> &'static str {
        match self {
            Self::Manual => "engine.manual",
            Self::Session => "engine.session",
            Self::Opponent => "engine.opponent",
            Self::Review => "engine.review",
        }
    }
}

/// Numeric values belong to the custom profile. Switching presets does not
/// discard them or change the global quick analysis duration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngineChoice {
    pub engine: String,
    pub profile: String,
    pub threads: u32,
    pub hash_mb: u32,
    pub multipv: u32,
    pub depth: u32,
    pub ms: u32,
}

impl Default for EngineChoice {
    fn default() -> Self {
        Self {
            engine: "stockfish".into(),
            profile: "balanced".into(),
            threads: 1,
            hash_mb: 64,
            multipv: 1,
            depth: 0,
            ms: 900,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalEngine {
    pub id: String,
    pub name: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngineSettings {
    /// Defaults from [engine] for task fields omitted in the TOML document.
    pub name: String,
    pub profile: String,
    pub manual: EngineChoice,
    pub session: EngineChoice,
    pub opponent: EngineChoice,
    pub review: EngineChoice,
    pub external: Vec<ExternalEngine>,
}

impl Default for EngineSettings {
    fn default() -> Self {
        let defaults = EngineChoice::default();
        Self {
            name: defaults.engine,
            profile: defaults.profile,
            manual: EngineChoice::default(),
            session: EngineChoice::default(),
            opponent: EngineChoice::default(),
            review: EngineChoice::default(),
            external: Vec::new(),
        }
    }
}

impl EngineSettings {
    pub fn choice(&self, task: Task) -> &EngineChoice {
        match task {
            Task::Manual => &self.manual,
            Task::Session => &self.session,
            Task::Opponent => &self.opponent,
            Task::Review => &self.review,
        }
    }

    pub fn choice_mut(&mut self, task: Task) -> &mut EngineChoice {
        match task {
            Task::Manual => &mut self.manual,
            Task::Session => &mut self.session,
            Task::Opponent => &mut self.opponent,
            Task::Review => &mut self.review,
        }
    }

    pub(crate) fn validate(&mut self) -> Result<(), Invalid> {
        let mut ids = BTreeSet::new();
        for (index, external) in self.external.iter_mut().enumerate() {
            let error = |field, reason| Invalid::external(index, field, reason);
            if custom_id(&external.id).is_none() {
                return Err(error("id", "expected user-<id>"));
            }
            if !ids.insert(external.id.clone()) {
                return Err(error("id", "duplicate engine id"));
            }
            if external.name.trim().is_empty() || unsafe_text(&external.name) {
                return Err(error("name", "expected a non-empty display name"));
            }
            let path = Path::new(&external.path);
            if !local_path(path) || path.file_name().is_none() || unsafe_text(&external.path) {
                return Err(error("path", "expected an absolute executable path"));
            }
            if external.sha256.len() != 64
                || !external.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(error("sha256", "expected 64 hexadecimal digits"));
            }
            external.sha256.make_ascii_lowercase();
        }
        let validate = |section, field, engine: &str, profile: &str| {
            if !matches!(
                engine,
                "stockfish"
                    | "lc0"
                    | "lc0-cudnn"
                    | "lc0-cuda12"
                    | "lc0-dml"
                    | "berserk"
                    | "reckless"
            ) && !ids.contains(engine)
            {
                return Err(Invalid::new(
                    section,
                    field,
                    format!("unknown engine {engine:?}"),
                ));
            }
            if !matches!(
                profile,
                "eco" | "balanced" | "performance" | "deep" | "custom"
            ) {
                return Err(Invalid::new(
                    section,
                    "profile",
                    format!("unknown profile {profile:?}"),
                ));
            }
            Ok(())
        };
        validate("engine", "name", &self.name, &self.profile)?;
        for task in TASKS {
            let choice = self.choice(task);
            validate(task.section(), "engine", &choice.engine, &choice.profile)?;
            for (field, value, min, max) in [
                ("threads", choice.threads, 1, 128),
                ("hash_mb", choice.hash_mb, 1, 16384),
                ("multipv", choice.multipv, 1, 32),
                ("depth", choice.depth, 0, 128),
                ("ms", choice.ms, 50, 600000),
            ] {
                if !(min..=max).contains(&value) {
                    return Err(Invalid::new(
                        task.section(),
                        field,
                        format!("expected {min}..={max}, got {value}"),
                    ));
                }
            }
        }
        Ok(())
    }
}

fn unsafe_text(value: &str) -> bool {
    value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

fn local_path(path: &Path) -> bool {
    // A settings import must not direct startup checks to a UNC share or a
    // device path. No canonicalization or filesystem access on this thread.
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(
            path.components().next(),
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        ) {
            return false;
        }
    }
    path.is_absolute()
}
