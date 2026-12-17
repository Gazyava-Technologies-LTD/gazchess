//! Layout files contain geometry alone. Paths never depend on template names.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

const VERSION: u8 = 1;
const BYTES: u64 = 128 * 1024;
pub(super) const LIMIT: usize = 32;
pub(super) const NAME_LEN: usize = 36;
pub(super) type Result<T> = std::result::Result<T, &'static str>;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Block {
    Tools,
    Summary,
    Board,
    Evaluation,
    Forecast,
    History,
    Graph,
    Engine,
    Time,
    Actions,
}

impl Block {
    const ORDER: [Self; 10] = [
        Self::Tools,
        Self::Summary,
        Self::Board,
        Self::Forecast,
        Self::Time,
        Self::Actions,
        Self::Evaluation,
        Self::History,
        Self::Graph,
        Self::Engine,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Tools => "tools",
            Self::Summary => "summary",
            Self::Board => "board",
            Self::Evaluation => "evaluation",
            Self::Forecast => "forecast",
            Self::History => "history",
            Self::Graph => "graph",
            Self::Engine => "engine",
            Self::Time => "time",
            Self::Actions => "actions",
        }
    }

    fn initial(self) -> u32 {
        match self {
            Self::Tools => 30,
            Self::Summary => 78,
            Self::Board => 334,
            Self::Evaluation => 28,
            Self::Forecast => 46,
            Self::History => 120,
            Self::Graph => 100,
            Self::Engine => 84,
            Self::Time => 56,
            Self::Actions => 66,
        }
    }

    pub(super) fn limits(self) -> (u32, u32) {
        match self {
            Self::Tools => (30, 30),
            Self::Board => (180, 852),
            _ => (self.initial(), self.initial() + 160),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Row {
    pub block: Block,
    pub height: u32,
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Layout(pub Vec<Row>);

impl Default for Layout {
    fn default() -> Self {
        Self(
            Block::ORDER
                .into_iter()
                .map(|block| Row {
                    height: block.initial(),
                    visible: !matches!(
                        block,
                        Block::Evaluation | Block::History | Block::Graph | Block::Engine
                    ),
                    block,
                })
                .collect(),
        )
    }
}

impl Layout {
    fn valid(&self) -> bool {
        self.0.len() == Block::ORDER.len()
            && self.visible().next().is_some()
            && self.0.iter().enumerate().all(|(i, r)| {
                let (min, max) = r.block.limits();
                (min..=max).contains(&r.height)
                    && self.0[..i].iter().all(|other| other.block != r.block)
            })
    }

    pub(super) fn visible(&self) -> impl Iterator<Item = (Block, u32)> + '_ {
        self.0
            .iter()
            .filter(|r| r.visible)
            .map(|r| (r.block, r.height))
    }

    pub(super) fn move_to(&mut self, from: usize, to: usize) {
        if from < self.0.len() && to < self.0.len() && from != to {
            let item = self.0.remove(from);
            self.0.insert(to, item);
        }
    }

    pub(super) fn toggle(&mut self, index: usize) {
        let single = self.visible().count() == 1;
        if let Some(row) = self.0.get_mut(index)
            && !(row.visible && single)
        {
            row.visible = !row.visible;
        }
    }

    pub(super) fn resize(&mut self, index: usize, delta: i32) {
        if let Some(row) = self.0.get_mut(index) {
            let (min, max) = row.block.limits();
            row.height = row.height.saturating_add_signed(delta).clamp(min, max);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Template {
    pub name: String,
    pub blocks: Layout,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Library {
    version: u8,
    pub active: Layout,
    #[serde(default)]
    pub templates: Vec<Template>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: VERSION,
            active: Layout::default(),
            templates: vec![],
        }
    }
}

fn name_ok(name: &str, previous: &[Template]) -> bool {
    !name.is_empty()
        && name == name.trim()
        && name.chars().count() <= NAME_LEN
        && !name.chars().any(char::is_control)
        && previous
            .iter()
            .all(|other| other.name.to_lowercase() != name.to_lowercase())
}

impl Library {
    fn validate(&self) -> Result<()> {
        if self.version != VERSION
            || !self.active.valid()
            || self.templates.len() > LIMIT
            || !self
                .templates
                .iter()
                .enumerate()
                .all(|(i, t)| name_ok(&t.name, &self.templates[..i]) && t.blocks.valid())
        {
            return Err("invalid");
        }
        Ok(())
    }

    pub(super) fn append(&mut self, name: &str, blocks: Layout) -> Result<()> {
        let name = name.trim();
        if self.templates.len() >= LIMIT {
            return Err("limit");
        }
        if !name_ok(name, &self.templates) {
            return Err("invalid_name");
        }
        self.templates.push(Template {
            name: name.into(),
            blocks,
        });
        Ok(())
    }
}

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject junctions and all other reparse points as well as symlinks.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn exists(path: &Path, dir: bool) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Ok(m) if !linked(&m) && if dir { m.is_dir() } else { m.is_file() } => Ok(true),
        _ => Err("io"),
    }
}

pub(super) fn read(dir: &Path) -> Result<Library> {
    let path = dir.join("custom.toml");
    if !exists(dir, true)? || !exists(&path, false)? {
        return Ok(Library::default());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|_| "io")?
        .take(BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "io")?;
    if bytes.len() as u64 > BYTES {
        return Err("invalid");
    }
    let data: Library = toml::from_str(std::str::from_utf8(&bytes).map_err(|_| "invalid")?)
        .map_err(|_| "invalid")?;
    data.validate()?;
    Ok(data)
}

pub(super) fn write(dir: &Path, previous: &Library, next: Library) -> Result<Library> {
    next.validate()?;
    let text = toml::to_string_pretty(&next).map_err(|_| "invalid")?;
    if text.len() as u64 > BYTES {
        return Err("invalid");
    }
    fs::create_dir_all(dir).map_err(|_| "io")?;
    let path = dir.join("custom.toml");
    if !exists(dir, true)? {
        return Err("io");
    }
    let replace = exists(&path, false)?;
    let mut temporary = NamedTempFile::new_in(dir).map_err(|_| "io")?;
    temporary.write_all(text.as_bytes()).map_err(|_| "io")?;
    temporary.as_file().sync_all().map_err(|_| "io")?;
    if &read(dir)? != previous {
        return Err("changed");
    }
    if replace {
        temporary.persist(&path).map_err(|_| "io")?;
    } else {
        temporary.persist_noclobber(&path).map_err(|_| "io")?;
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    #[test]
    fn reorder_hide_restore_and_resize_without_losing_identity() {
        let mut layout = Layout::default();
        assert_eq!(layout.visible().count(), 6);
        for block in Block::ORDER {
            assert!(!block.key().is_empty());
        }
        let board = layout.0[2];
        layout.move_to(2, 0);
        layout.resize(0, i32::MAX);
        assert_eq!(layout.0[0].height, 852);
        layout.toggle(0);
        assert_eq!(layout.visible().next(), Some((Block::Tools, 30)));
        layout.resize(1, i32::MAX);
        assert_eq!(layout.0[1].height, 30);
        layout.toggle(0);
        assert_eq!(layout.visible().next(), Some((Block::Board, 852)));
        layout.resize(0, i32::MIN);
        assert_eq!(layout.0[0].height, 180);
        layout.resize(0, 154);
        layout.move_to(0, 2);
        assert_eq!(layout.0[2], board);
        assert_eq!(layout, Layout::default());
        for i in 0..layout.0.len() {
            if layout.0[i].visible {
                layout.toggle(i);
            }
        }
        assert_eq!(layout.visible().count(), 1);
        assert!(layout.valid());
    }

    #[test]
    fn named_presets_and_active_layout_are_independent() {
        let root = tempdir().unwrap();
        let dir = root.path().join("layouts");
        let initial = read(&dir).unwrap();
        assert!(!dir.exists());
        let mut next = initial.clone();
        let mut draft = next.active.clone();
        draft.move_to(2, 0);
        draft.toggle(6);
        draft.resize(6, 16);
        next.append("  Турнір ♟  ", draft.clone()).unwrap();
        assert_eq!(next.templates[0].name, "Турнір ♟");
        assert_eq!(next.append("ТУРНІР ♟", draft.clone()), Err("invalid_name"));
        let saved = write(&dir, &initial, next).unwrap();
        assert_eq!(saved.active, initial.active);
        let mut applied = read(&dir).unwrap();
        applied.active = applied.templates[0].blocks.clone();
        applied.templates.clear();
        write(&dir, &saved, applied).unwrap();
        let restored = read(&dir).unwrap();
        assert_eq!(restored.active, draft);
        assert!(restored.templates.is_empty());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    }

    #[test]
    fn malformed_or_concurrently_modified_data_survives() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("custom.toml");
        let initial = Library::default();
        let mut changed = initial.clone();
        changed.active.toggle(1);
        write(dir.path(), &initial, changed.clone()).unwrap();
        assert_eq!(write(dir.path(), &initial, initial.clone()), Err("changed"));
        assert_eq!(read(dir.path()).unwrap(), changed);
        for data in ["version=2".into(), "!".repeat(BYTES as usize + 1)] {
            fs::write(&path, &data).unwrap();
            assert_eq!(write(dir.path(), &changed, initial.clone()), Err("invalid"));
            assert_eq!(fs::read_to_string(&path).unwrap(), data);
        }
    }

    #[test]
    fn reject_unknown_schema_duplicate_rows_and_invalid_heights() {
        let mut bad = Library {
            version: 2,
            ..Default::default()
        };
        assert_eq!(bad.validate(), Err("invalid"));
        bad.version = 1;
        bad.active.0[0].height = 31;
        assert_eq!(bad.validate(), Err("invalid"));
        bad.active.0[0] = bad.active.0[1];
        assert_eq!(bad.validate(), Err("invalid"));
        bad.active.0.pop();
        assert_eq!(bad.validate(), Err("invalid"));
        let raw = toml::to_string(&Library::default()).unwrap();
        let with_game = format!("fen='8/8/8/8/8/8/8/8 w - - 0 1'\n{raw}");
        assert!(toml::from_str::<Library>(&with_game).is_err());
    }

    #[test]
    fn bounded_names_are_values_not_output_paths() {
        let root = tempdir().unwrap();
        let dir = root.path().join("layouts");
        let mut data = Library::default();
        for name in ["", "  ", "a\nb", &"а".repeat(NAME_LEN + 1)] {
            assert_eq!(data.append(name, Layout::default()), Err("invalid_name"));
        }
        data.append("../child.toml", Layout::default()).unwrap();
        for i in 1..LIMIT {
            data.append(&format!("Layout {i}"), Layout::default())
                .unwrap();
        }
        assert_eq!(data.append("Extra", Layout::default()), Err("limit"));
        write(&dir, &Library::default(), data.clone()).unwrap();
        assert_eq!(read(&dir).unwrap(), data);
        assert!(!root.path().join("child.toml").exists());
    }
}
