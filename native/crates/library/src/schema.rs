//! The document preserves every PGN tag and the ordered, append-only NodeIds.
//! Searchable fields are materialized in the same transaction. Analysis and
//! exercises refer to one exact revision so a changed tree cannot reuse them.
use crate::Error;
use rusqlite::{Connection, MAIN_DB, OpenFlags, TransactionBehavior, backup::NO_PROGRESS};
use std::{fs, path::Path, time::Duration};

pub(super) const FILE: &str = "library.sqlite3";
const APP: i64 = 0x47415A43;
const VERSION: i64 = 2;

pub(super) const GAMES: &str = r#"
CREATE TABLE games(
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 source TEXT NOT NULL CHECK(source IN ('imported','training','vision','analysis')),
 fingerprint TEXT NOT NULL UNIQUE,
 document TEXT NOT NULL CHECK(json_valid(document)),
 white TEXT NOT NULL, black TEXT NOT NULL, date TEXT NOT NULL, result TEXT NOT NULL,
 opening TEXT NOT NULL, eco TEXT NOT NULL, search TEXT NOT NULL,
 date_key TEXT NOT NULL,
 favorite INTEGER NOT NULL DEFAULT 0, trash INTEGER NOT NULL DEFAULT 0,
 opened INTEGER, updated INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE INDEX game_order ON games(trash,updated DESC,id DESC);
CREATE INDEX opened ON games(trash,opened DESC);
CREATE INDEX dates ON games(date_key);
CREATE TABLE tags(
 game INTEGER REFERENCES games(id) ON DELETE CASCADE,
 key TEXT NOT NULL, label TEXT NOT NULL,
 PRIMARY KEY(game,key)
) STRICT;
CREATE INDEX by_tag ON tags(key,game);
CREATE TABLE collections(
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 key TEXT NOT NULL UNIQUE, label TEXT NOT NULL
) STRICT;
CREATE TABLE membership(
 game INTEGER REFERENCES games(id) ON DELETE CASCADE,
 collection INTEGER REFERENCES collections(id) ON DELETE CASCADE,
 PRIMARY KEY(game,collection)
) STRICT;
CREATE INDEX by_collection ON membership(collection,game);
"#;

const ANALYSIS: &str = r#"
CREATE TABLE reports(
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 game INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
 fingerprint TEXT NOT NULL,
 report TEXT NOT NULL CHECK(json_valid(report)),
 created INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE INDEX by_game ON reports(game,fingerprint,id DESC);
CREATE TABLE exercises(
 game INTEGER REFERENCES games(id) ON DELETE CASCADE,
 node INTEGER NOT NULL, fingerprint TEXT NOT NULL,
 fen TEXT NOT NULL, solution TEXT NOT NULL CHECK(json_valid(solution)),
 PRIMARY KEY(game,fingerprint,node)
) STRICT;
"#;

fn snapshot(dir: &Path, path: &Path, version: i64) -> Result<(), Error> {
    // A read-only second connection includes committed WAL pages. The migration
    // already holds the writer lock so the backup and upgrade see identical data.
    let src = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let tmp = tempfile::Builder::new()
        .prefix("backup-")
        .tempfile_in(dir)?
        .into_temp_path();
    src.backup(MAIN_DB, &tmp, NO_PROGRESS)?;
    let copy = Connection::open_with_flags(&tmp, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let check: String = copy.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if check != "ok" {
        return Err(Error::Database);
    }
    drop(copy);
    let name = tmp.file_name().ok_or(Error::Io)?.to_string_lossy();
    let dst = dir.join(format!("library-v{version}-{name}.sqlite3"));
    tmp.persist_noclobber(dst).map_err(|_| Error::Io)?;
    Ok(())
}

pub(super) fn open(dir: &Path) -> Result<Connection, Error> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE);
    if path.try_exists()? && !fs::symlink_metadata(&path)?.is_file() {
        return Err(Error::Open);
    }
    let mut conn = Connection::open(&path).map_err(|_| Error::Open)?;
    conn.busy_timeout(Duration::from_secs(2))?;
    conn.execute_batch("PRAGMA foreign_keys=ON;PRAGMA trusted_schema=OFF;")?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let app: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    if !(0..=VERSION).contains(&version) || (version > 0 && app != APP) {
        return Err(Error::Open);
    }
    if version == 0 {
        let empty: bool =
            tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                r.get(0)
            })?;
        if app != 0 || !empty {
            return Err(Error::Open);
        }
        tx.pragma_update(None, "application_id", APP)?;
        tx.execute_batch(GAMES)?;
    } else if version < VERSION {
        snapshot(dir, &path, version)?;
    }
    if version < 2 {
        tx.execute_batch(ANALYSIS)?;
        tx.pragma_update(None, "user_version", VERSION)?;
    }
    tx.commit()?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.execute_batch(
        "CREATE TEMP TABLE preview(idx INTEGER PRIMARY KEY,doc TEXT NOT NULL) STRICT;",
    )?;
    Ok(conn)
}
