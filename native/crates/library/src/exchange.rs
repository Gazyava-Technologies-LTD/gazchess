//! The preview lives in a connection-private temporary table. Import consumes
//! the exact documents listed in the preview even if the PGN was edited later.
use crate::{Error, Event, Id, PreviewRow, Source, games, worker::Job};
use gazchess_pgn::Document;
use rusqlite::{Connection, OptionalExtension, params};
use std::{collections::BTreeSet, io::Write, path::Path, sync::atomic::Ordering};

pub(super) fn preview(conn: &Connection, path: &Path, job: &Job) -> Result<Event, Error> {
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    let mut insert = conn.prepare("INSERT INTO preview VALUES(?1,?2)")?;
    let mut failure = None;
    let mut emit =
        |index: usize, result: Result<Document, gazchess_pgn::Error>| -> Result<(), Error> {
            job.check()?;
            let mut row = PreviewRow {
                index,
                title: String::new(),
                duplicate: false,
                error: None,
            };
            match result {
                Ok(doc) => {
                    let tag = |key: &str| {
                        doc.tags
                            .get(key)
                            .map(|s| s.chars().take(80).collect::<String>())
                            .unwrap_or_else(|| "?".into())
                    };
                    row.title = format!(
                        "{} – {} · {} · {}",
                        tag("White"),
                        tag("Black"),
                        tag("Date"),
                        doc.result
                    );
                    let hash = doc.fingerprint();
                    row.duplicate = games::existing(conn, &hash)?.is_some() || !seen.insert(hash);
                    insert.execute(params![index as i64, serde_json::to_string(&doc)?])?;
                }
                Err(error) => row.error = Some(error),
            }
            rows.push(row);
            if index.is_multiple_of(25) {
                job.progress(index);
            }
            Ok(())
        };
    let scan = gazchess_pgn::scan(path, &job.stop, |index, result| {
        if failure.is_none()
            && let Err(e) = emit(index, result)
        {
            failure = Some(e);
            job.stop.store(true, Ordering::Release);
        }
    });
    if let Some(error) = failure {
        return Err(error);
    }
    scan?;
    if rows.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(Event::Preview(rows))
}

pub(super) fn import(conn: &Connection, indices: &[usize], job: &Job) -> Result<Event, Error> {
    if indices.is_empty() || indices.len() > gazchess_pgn::MAX_GAMES {
        return Err(Error::Invalid);
    }
    let mut stmt = conn.prepare("SELECT doc FROM preview WHERE idx=?1")?;
    let mut count = 0;
    for (n, index) in indices.iter().enumerate() {
        job.check()?;
        let raw: String = stmt
            .query_row([*index as i64], |r| r.get(0))
            .optional()?
            .ok_or(Error::Invalid)?;
        let doc: Document = serde_json::from_str(&raw)?;
        if games::existing(conn, &doc.fingerprint())?.is_none() {
            games::save(conn, None, Source::Imported, &doc)?;
            count += 1;
        }
        if (n + 1).is_multiple_of(25) {
            job.progress(n + 1);
        }
    }
    conn.execute("DELETE FROM preview", [])?;
    Ok(Event::Imported(count))
}

pub(super) fn export(conn: &Connection, id: Id, path: &Path, job: &Job) -> Result<Event, Error> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pgn"))
    {
        return Err(Error::Invalid);
    }
    let doc = games::document(conn, id)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(doc.to_pgn().as_bytes())?;
    file.as_file().sync_all()?;
    job.check()?;
    file.persist(path).map_err(|_| Error::Io)?;
    Ok(Event::Exported)
}
