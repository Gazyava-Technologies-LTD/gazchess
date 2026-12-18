//! Source editing shares the same FIFO worker, validator and checked write
//! mechanism as the ordinary controls. No path supplied by a draft is executed.
use crate::{
    Event, Preferences, Store,
    disk::{self, Disk, WriteError},
    format::{self, Kind, Source},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
};

pub const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum File {
    #[default]
    Settings,
    Keybinds,
}
impl File {
    pub fn name(self) -> &'static str {
        match self {
            Self::Settings => "settings.toml",
            Self::Keybinds => "keybinds.toml",
        }
    }
    fn kind(self) -> Kind {
        match self {
            Self::Settings => Kind::Settings,
            Self::Keybinds => Kind::Keybinds,
        }
    }
    pub fn template(self) -> String {
        format::render(
            toml_edit::DocumentMut::new(),
            self.kind(),
            &Preferences::default(),
        )
    }
    pub fn validate(self, text: &str) -> Result<Preferences, Error> {
        if text.len() > LIMIT {
            return Err(Error::TooLarge);
        }
        let mut candidate = Preferences::default();
        Source::parse(Path::new(self.name()), text)
            .and_then(|s| s.load(self.kind(), &mut candidate))
            .map_err(|detail| {
                let message = detail
                    .strip_prefix(self.name())
                    .unwrap_or(&detail)
                    .trim_start_matches(':');
                let (line, reason) = message.split_once(": ").unwrap_or(("1", message));
                Error::Invalid {
                    line: line.parse().unwrap_or(1),
                    reason: reason.into(),
                }
            })?;
        Ok(candidate)
    }
}

#[derive(Clone, Debug)]
pub struct Document {
    file: File,
    path: PathBuf,
    raw: Option<Arc<str>>,
    ui_draft: Option<PathBuf>,
}
impl Document {
    pub fn file(&self) -> File {
        self.file
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn source(&self) -> &str {
        self.raw.as_deref().unwrap_or("")
    }
    pub fn same(&self, other: &Self) -> bool {
        self.path == other.path && self.raw == other.raw
    }
    pub fn ui_draft(&self) -> Option<&Path> {
        self.ui_draft.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid { line: usize, reason: String },
    TooLarge,
    Conflict,
    Io(String),
}

#[derive(Debug)]
pub enum Response {
    Opened(Document),
    Saved(Document),
    Exported(PathBuf),
}

pub type Reply = Receiver<Result<Response, Error>>;
type Notify = Sender<Result<Response, Error>>;

pub(super) enum Request {
    Open(File, Notify),
    Save(Document, String, Notify),
    Export(PathBuf, String, Notify),
}
impl Store {
    pub fn editor_revision(&self) -> (u64, u64) {
        (self.edit, self.revision)
    }

    fn editor_request(&self, make: impl FnOnce(Notify) -> Request) -> Reply {
        let (send, recv) = mpsc::channel();
        // A dropped request also disconnects its private response channel.
        let _ = self.requests.send(crate::Request::Editor(make(send)));
        recv
    }
    pub fn open_document(&self, file: File) -> Reply {
        self.editor_request(|tx| Request::Open(file, tx))
    }
    pub fn save_document(&self, doc: &Document, text: String) -> Reply {
        self.editor_request(|tx| Request::Save(doc.clone(), text, tx))
    }
    pub fn export_document(&self, path: PathBuf, text: String) -> Reply {
        self.editor_request(|tx| Request::Export(path, text, tx))
    }
}

impl Request {
    pub(super) fn run(
        self,
        disk: &mut Disk,
        events: &Sender<Event>,
        edit: u64,
        revision: &mut u64,
        unsaved: &mut Option<Preferences>,
    ) {
        match self {
            Self::Open(file, reply) => {
                let path = disk.paths.config.join(file.name());
                let response = disk.read_document(&path).map_err(Error::Io).map(|text| {
                    Response::Opened(Document {
                        file,
                        path,
                        raw: text.map(Arc::from),
                        ui_draft: None,
                    })
                });
                let _ = reply.send(response);
            }
            Self::Save(doc, text, reply) => {
                let response = save(disk, doc, text, unsaved.as_ref());
                if response.is_ok() {
                    *unsaved = None;
                    *revision += 1;
                    // Rebuild both halves together, even after a comment-only
                    // edit. A broken companion file can be repaired separately.
                    let result = disk.load(disk.read());
                    let checkpoint = result.as_ref().ok().and_then(|p| disk.checkpoint(p).err());
                    let _ = events.send(Event::Update(edit, *revision, result));
                    if let Some(reason) = checkpoint {
                        let _ = events.send(Event::Saved(edit, Err(reason)));
                    }
                }
                let _ = reply.send(response);
            }
            Self::Export(path, text, reply) => {
                let _ = reply.send(export(disk, path, &text));
            }
        }
    }
}

fn save(
    disk: &Disk,
    mut doc: Document,
    text: String,
    unsaved: Option<&Preferences>,
) -> Result<Response, Error> {
    doc.file.validate(&text)?;
    if doc.path != disk.paths.config.join(doc.file.name()) {
        return Err(Error::Conflict);
    }
    let _lock = disk.lock().map_err(Error::Io)?;
    let verify = || {
        if disk::read(&doc.path).map_err(Error::Io)?.as_deref() != doc.raw.as_deref() {
            return Err(Error::Conflict);
        }
        Ok(())
    };
    verify()?;
    let broken = doc
        .raw
        .as_deref()
        .is_some_and(|old| doc.file.validate(old).is_err());
    if unsaved.is_some() && !broken {
        return Err(Error::Conflict);
    }
    let staged = disk::stage(&doc.path, &text).map_err(Error::Io)?;
    // Explicit repair is permitted. Preserve a damaged or legacy original
    // for recovery, including files with an unknown newer schema.
    if let Some(old) = doc.raw.as_deref()
        && (Source::parse(&doc.path, old).is_ok_and(|s| s.legacy()) || broken)
    {
        disk::backup(&doc.path, old).map_err(Error::Io)?;
    }
    doc.ui_draft = unsaved
        .map(|prefs| {
            disk::backup(
                &disk.paths.config.join("settings-ui-draft.toml"),
                &format::exchange(prefs),
            )
        })
        .transpose()
        .map_err(Error::Io)?;
    verify()?;
    #[cfg(test)]
    disk::before_write(&doc.path, false);
    disk::write_checked(&doc.path, doc.raw.as_deref(), Some(staged)).map_err(
        |error| match error {
            WriteError::Conflict(_) => Error::Conflict,
            WriteError::Io(reason) => Error::Io(reason),
        },
    )?;
    doc.raw = Some(text.into());
    Ok(Response::Saved(doc))
}

fn export(disk: &Disk, mut path: PathBuf, text: &str) -> Result<Response, Error> {
    if text.len() > LIMIT {
        return Err(Error::TooLarge);
    }
    if path.extension().is_none() {
        path.set_extension("toml");
    }
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("toml"))
    {
        return Err(Error::Io(path.display().to_string()));
    }
    // Even an invalid local draft can be recovered after an external edit.
    // Never use export to bypass source checking or replace an existing file.
    if [File::Settings, File::Keybinds]
        .iter()
        .any(|f| disk.paths.config.join(f.name()) == path)
    {
        return Err(Error::Conflict);
    }
    let tmp = disk::stage(&path, text).map_err(Error::Io)?;
    tmp.persist_noclobber(&path)
        .map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
    Ok(Response::Exported(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};
    fn wait(reply: Reply) -> Result<Response, Error> {
        reply.recv_timeout(Duration::from_secs(8)).unwrap()
    }
    fn open(store: &Store, file: File) -> Document {
        let Response::Opened(doc) = wait(store.open_document(file)).unwrap() else {
            panic!()
        };
        doc
    }

    #[test]
    fn exact_text_and_unknown_fields_survive_and_do_not_mutate_the_other_file() {
        let mut store = Store::isolated();
        let other = open(&store, File::Keybinds);
        let doc = open(&store, File::Settings);
        let text = "# Комментарий\r\nschema_version = 1\r\n[general]\r\nlanguage = 'lv' # glabāt\r\nextra = 44\r\n";
        let Response::Saved(first) = wait(store.save_document(&doc, text.into())).unwrap() else {
            panic!()
        };
        assert!(store.poll());
        assert_eq!(store.prefs().language, "lv");
        assert_eq!(fs::read_to_string(doc.path()).unwrap(), text);
        assert!(open(&store, File::Keybinds).same(&other));
        let next = text.replace("44", "45");
        wait(store.save_document(&first, next.clone())).unwrap();
        assert!(store.poll());
        assert_eq!(open(&store, File::Settings).source(), next);
        assert!(matches!(
            wait(store.save_document(&first, text.into())),
            Err(Error::Conflict)
        ));
    }

    #[test]
    fn queue_rejects_stale_ui_and_same_size_external_edits_and_exports_the_draft() {
        let store = Store::isolated();
        let doc = open(&store, File::Settings);
        let changed = doc
            .source()
            .replace("analysis_ms = 900", "analysis_ms = 300");
        assert_eq!(changed.len(), doc.source().len());
        fs::write(doc.path(), &changed).unwrap();
        assert!(matches!(
            wait(store.save_document(&doc, doc.source().into())),
            Err(Error::Conflict)
        ));
        assert_eq!(fs::read_to_string(doc.path()).unwrap(), changed);
        let copy = store.config_dir().join("черновик.toml");
        wait(store.export_document(copy.clone(), "[broken".into())).unwrap();
        assert_eq!(fs::read_to_string(copy).unwrap(), "[broken");
        assert!(wait(store.export_document(doc.path().to_owned(), "x".into())).is_err());
        let mut store = Store::isolated();
        let doc = open(&store, File::Settings);
        store.change(Preferences {
            language: "be".into(),
            ..Default::default()
        });
        assert!(matches!(
            wait(store.save_document(&doc, "".into())),
            Err(Error::Conflict)
        ));
        assert!(
            open(&store, File::Settings)
                .source()
                .contains("language = \"be\"")
        );
    }

    #[test]
    fn repair_keeps_backup_and_semantic_diagnostics_name_the_line() {
        let mut store = Store::isolated();
        let path = store.config_dir().join("settings.toml");
        fs::write(&path, "[broken").unwrap();
        let doc = open(&store, File::Settings);
        assert!(matches!(
            wait(store.save_document(&doc, "[engine]\nanalysis_ms = 5".into())),
            Err(Error::Invalid { line: 2, .. })
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "[broken");
        wait(store.save_document(&doc, File::Settings.template())).unwrap();
        assert_eq!(
            fs::read_to_string(path.with_extension("toml.bak")).unwrap(),
            "[broken"
        );
        assert!(store.poll());
        let keys = open(&store, File::Keybinds);
        assert!(matches!(
            File::Keybinds.validate("[bindings]\nnew_tab='Ctrl+S'"),
            Err(Error::Invalid { line: 2, .. })
        ));
        wait(store.save_document(
            &keys,
            "schema_version=1\n[bindings]\nnew_tab='Ctrl+Shift+F8'".into(),
        ))
        .unwrap();
        store.poll();
        assert_eq!(store.prefs().bindings["new_tab"], "Ctrl+Shift+F8");
        assert!(matches!(
            File::Settings.validate("schema_version=999"),
            Err(Error::Invalid { line: 1, .. })
        ));
    }

    #[test]
    fn editor_detects_external_edit_at_replacement_and_keeps_the_draft() {
        let store = Store::isolated();
        let doc = open(&store, File::Settings);
        let draft = "[general]\nlanguage = 'lv'\n";
        let external = b"[general]\nlanguage = 'uk'\n";
        disk::BEFORE_WRITE.with_borrow_mut(|hook| {
            *hook = Some(Box::new(move |path, rollback| {
                assert!(!rollback);
                fs::write(path, external).unwrap();
            }));
        });
        let result = save(
            &Disk::new(store.paths().clone()),
            doc.clone(),
            draft.into(),
            None,
        );
        disk::BEFORE_WRITE.with_borrow_mut(|hook| *hook = None);
        assert!(matches!(result, Err(Error::Conflict)));
        assert_eq!(fs::read(doc.path()).unwrap(), external);
        let path = doc.path().with_file_name("editor-draft.toml");
        wait(store.export_document(path.clone(), draft.into())).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), draft);
    }

    #[test]
    fn broken_settings_can_be_repaired_after_a_ui_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(File::Settings.name());
        fs::write(&path, "[broken").unwrap();
        let paths = crate::Paths::unified(dir.path().into(), true);
        let mut store = Store::start(Ok(paths), None);
        let doc = open(&store, File::Settings);
        store.change(Preferences {
            language: "uk".into(),
            bindings: [("undo".into(), "F5".into())].into_iter().collect(),
            ..Default::default()
        });
        let expected = store.prefs().clone();
        let repaired = "[general]\nlanguage = 'lv'\n";
        let Response::Saved(saved) = wait(store.save_document(&doc, repaired.into())).unwrap()
        else {
            panic!()
        };
        assert!(store.poll());
        assert_eq!(store.prefs().language, "lv");
        assert_eq!(fs::read_to_string(&path).unwrap(), repaired);
        assert_eq!(
            fs::read_to_string(path.with_extension("toml.bak")).unwrap(),
            "[broken"
        );
        let draft = Disk::import(saved.ui_draft().unwrap(), &Preferences::default()).unwrap();
        assert_eq!(draft, expected);
    }
}
