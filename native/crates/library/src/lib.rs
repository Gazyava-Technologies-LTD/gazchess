//! Profile-local game storage. All database work is serialized on one worker.
mod exchange;
mod games;
mod review;
mod schema;
#[cfg(test)]
mod tests;
mod worker;
use gazchess_pgn::{Document, NodeId};
use std::path::PathBuf;
pub use worker::Library;

pub type Id = i64;
pub const PAGE_SIZE: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Imported,
    Training,
    Vision,
    Analysis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    All,
    Favorites,
    Recent,
    Training,
    Imported,
    Collection(Id),
    Trash,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub section: Section,
    pub text: String,
    pub tag: String,
    pub from: String,
    pub until: String,
    pub offset: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: Id,
    pub source: Source,
    pub white: String,
    pub black: String,
    pub date: String,
    pub result: String,
    pub opening: String,
    pub eco: String,
    pub favorite: bool,
    pub tags: Vec<String>,
    pub collections: Vec<String>,
    pub reports: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub games: Vec<Row>,
    pub total: usize,
    pub collections: Vec<(Id, String)>,
}

#[derive(Clone, Debug)]
pub struct PreviewRow {
    pub index: usize,
    pub title: String,
    pub duplicate: bool,
    pub error: Option<gazchess_pgn::Error>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Puzzle {
    pub id: Id,
    pub node: NodeId,
    pub fen: String,
    pub solution: Vec<String>,
}

#[derive(Debug)]
pub enum Request {
    List(Filter),
    Load(Id),
    LoadFull(Id),
    Save {
        id: Option<Id>,
        source: Source,
        doc: Document,
    },
    /// Compare against the revision observed when the editor opened.
    Replace {
        id: Id,
        expected: String,
        doc: Document,
    },
    Favorite(Id, bool),
    Trash(Id, bool),
    TrashAll,
    Purge(Id),
    Tags(Id, Vec<String>),
    Collect(Id, String, bool),
    RenameCollection(Id, String),
    DeleteCollection(Id),
    Preview(PathBuf),
    Import(Vec<usize>),
    Discard,
    Export(Id, PathBuf),
    SaveReport {
        id: Id,
        fingerprint: String,
        report: String,
    },
    Report(Id),
    Puzzle {
        id: Id,
        node: NodeId,
        fen: String,
        solution: Vec<String>,
    },
    Puzzles,
}

#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "Full owns both values for the editor. Progress is throttled and all variable-length data is already heap allocated."
)]
pub enum Event {
    Ready,
    Listed(Page),
    Loaded(Id, Document),
    Full(Row, Document),
    Saved(Id),
    Changed,
    Preview(Vec<PreviewRow>),
    Imported(usize),
    Exported,
    Report(Id, Option<String>),
    Puzzles(Vec<Puzzle>),
    Progress(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Open,
    Io,
    Invalid,
    Conflict,
    Cancelled,
    Missing,
    Database,
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::*;
        if matches!(e, rusqlite::Error::QueryReturnedNoRows) {
            return Self::Missing;
        }
        match e.sqlite_error_code() {
            Some(OperationInterrupted) => Self::Cancelled,
            Some(ConstraintViolation | DatabaseBusy | DatabaseLocked) => Self::Conflict,
            Some(CannotOpen) => Self::Open,
            Some(ReadOnly | DiskFull | SystemIoFailure) => Self::Io,
            _ => Self::Database,
        }
    }
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}
impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::Invalid
    }
}
impl From<gazchess_pgn::Error> for Error {
    fn from(e: gazchess_pgn::Error) -> Self {
        match e {
            gazchess_pgn::Error::Io => Self::Io,
            gazchess_pgn::Error::Cancelled => Self::Cancelled,
            _ => Self::Invalid,
        }
    }
}
