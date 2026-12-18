//! Chess pieces are immutable. A preview owns the exact data later installed by the worker.
//! All six built-in sets are original GazChess artwork, licensed AGPL-3.0-only.
mod builtin;
mod import;
pub(crate) use import::is_link;

use gazchess_i18n::tr;
use std::{fmt, fs, path::Path, sync::Arc};

const NAMES: [&str; 12] = [
    "wp", "wn", "wb", "wr", "wq", "wk", "bp", "bn", "bb", "br", "bq", "bk",
];

pub(crate) fn valid_user_id(id: &str) -> bool {
    id.strip_prefix("user-").is_some_and(|s| {
        (1..=64).contains(&s.len())
            && s.as_bytes()[0].is_ascii_alphanumeric()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    })
}

#[derive(Clone)]
pub(crate) struct Set(Arc<Artwork>);

struct Artwork {
    name: String,
    fragments: [String; 12],
    files: Vec<(String, Vec<u8>)>,
}

impl fmt::Debug for Set {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Set").field(&self.name()).finish()
    }
}

// Each import is a fresh cache generation, even if a set of that name already exists.
impl PartialEq for Set {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Set {}

impl Set {
    pub fn builtin(id: &str) -> Option<Self> {
        builtin::get(id)
    }

    pub fn name(&self) -> &str {
        &self.0.name
    }

    /// Index order is PNBRQKpnbrqk. The fragment occupies a 60 × 60 viewport.
    pub fn svg(&self, index: usize) -> &str {
        &self.0.fragments[index]
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        import::load(path, true)
    }

    /// Keep only renderable data for sets already in the library.
    pub fn installed(path: &Path) -> Result<Self, String> {
        import::load(path, false)
    }

    pub fn install(&self, root: &Path, id: &str) -> Result<(), String> {
        let err = |_| tr("pieces.install").to_owned();
        if self.0.files.is_empty() || !valid_user_id(id) {
            return Err(tr("pieces.install").into());
        }
        fs::create_dir_all(root).map_err(err)?;
        let dest = root.join(id);
        if import::is_link(&fs::symlink_metadata(root).map_err(err)?)
            || dest.try_exists().map_err(err)?
        {
            return Err(tr("pieces.install").into());
        }
        let staged = tempfile::tempdir_in(root).map_err(err)?;
        for (name, data) in &self.0.files {
            fs::write(staged.path().join(name), data).map_err(err)?;
        }
        // Same filesystem, one rename. A failed write only discards the staging directory.
        fs::rename(staged.path(), dest).map_err(err)
    }
}

#[cfg(test)]
mod tests;
