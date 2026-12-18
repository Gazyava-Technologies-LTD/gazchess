use crate::{Document, Error, Filter, Id, PAGE_SIZE, Page, Row, Section, Source};
use rusqlite::{Connection, OptionalExtension, params};

impl Source {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Imported => "imported",
            Self::Training => "training",
            Self::Vision => "vision",
            Self::Analysis => "analysis",
        }
    }
}

pub(super) fn existing(conn: &Connection, hash: &str) -> Result<Option<(Id, bool)>, Error> {
    Ok(conn
        .query_row(
            "SELECT id,trash FROM games WHERE fingerprint=?1",
            [hash],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

pub(super) fn check(conn: &Connection, id: Id, hash: &str) -> Result<(), Error> {
    match existing(conn, hash)? {
        Some((actual, false)) if id == actual => Ok(()),
        _ => Err(Error::Conflict),
    }
}

pub(super) fn active(conn: &Connection, id: Id) -> Result<(), Error> {
    conn.query_row("SELECT 1 FROM games WHERE id=?1 AND trash=0", [id], |_| {
        Ok(())
    })?;
    Ok(())
}

pub(super) fn save(
    conn: &Connection,
    id: Option<Id>,
    source: Source,
    doc: &Document,
) -> Result<Id, Error> {
    doc.validate()?;
    let hash = doc.fingerprint();
    let text = serde_json::to_string(doc)?;
    if let Some((found, trash)) = existing(conn, &hash)? {
        // A new tab must never acquire another game's id merely because its
        // first moves match. Future autosaves would then edit that game.
        if trash || id != Some(found) {
            return Err(Error::Conflict);
        }
        let unchanged = conn.query_row(
            "SELECT document=?2 FROM games WHERE id=?1",
            params![found, text],
            |r| r.get::<_, bool>(0),
        )?;
        if unchanged {
            return Ok(found);
        }
    }
    let tag = |key: &str| doc.tags.get(key).map_or("", String::as_str);
    let (white, black, date, opening, eco) = (
        tag("White"),
        tag("Black"),
        tag("Date"),
        tag("Opening"),
        tag("ECO"),
    );
    let search = [white, black, date, opening, eco, tag("Event"), tag("Site")]
        .join("\n")
        .to_lowercase();
    let date_key = date.replace(['-', '/'], ".");
    let date_key = if date_key.len() == 10
        && date_key.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'.'
            } else {
                b.is_ascii_digit()
            }
        }) {
        date_key
    } else {
        String::new()
    };
    if let Some(id) = id {
        let changed=conn.execute("UPDATE games SET fingerprint=?1,document=?2,white=?3,black=?4,date=?5,
            result=?6,opening=?7,eco=?8,search=?9,date_key=?10,updated=unixepoch() WHERE id=?11 AND trash=0",
            params![hash,text,white,black,date,doc.result,opening,eco,search,date_key,id])?;
        if changed == 0 {
            return Err(Error::Missing);
        }
        Ok(id)
    } else {
        conn.execute("INSERT INTO games(fingerprint,document,white,black,date,result,opening,eco,search,date_key,source)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![hash,text,white,black,date,doc.result,opening,eco,search,date_key,source.key()])?;
        Ok(conn.last_insert_rowid())
    }
}

pub(super) fn document(conn: &Connection, id: Id) -> Result<Document, Error> {
    let (text, hash): (String, String) = conn.query_row(
        "SELECT document,fingerprint FROM games WHERE id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let doc: Document = serde_json::from_str(&text)?;
    doc.validate()?;
    if doc.fingerprint() != hash {
        return Err(Error::Invalid);
    }
    Ok(doc)
}

pub(super) fn details(conn: &Connection, id: Id) -> Result<Row, Error> {
    let mut row = conn.query_row(
        "SELECT source,white,black,date,result,opening,eco,favorite,
        (SELECT COUNT(*) FROM reports r WHERE r.game=g.id AND r.fingerprint=g.fingerprint)
        FROM games g WHERE g.id=?1",
        [id],
        |r| {
            let source = match r.get::<_, String>(0)?.as_str() {
                "imported" => Source::Imported,
                "training" => Source::Training,
                "vision" => Source::Vision,
                "analysis" => Source::Analysis,
                _ => return Err(rusqlite::Error::InvalidQuery),
            };
            Ok(Row {
                id,
                source,
                white: r.get(1)?,
                black: r.get(2)?,
                date: r.get(3)?,
                result: r.get(4)?,
                opening: r.get(5)?,
                eco: r.get(6)?,
                favorite: r.get(7)?,
                tags: vec![],
                collections: vec![],
                reports: r.get::<_, i64>(8)? as usize,
            })
        },
    )?;
    let names = |sql: &str| {
        conn.prepare(sql)?
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()
    };
    row.tags = names("SELECT label FROM tags WHERE game=?1 ORDER BY key")?;
    row.collections = names(
        "SELECT label FROM collections c JOIN membership m ON m.collection=c.id WHERE m.game=?1 ORDER BY key",
    )?;
    Ok(row)
}

fn date_bound(value: &str, until: bool) -> Result<String, Error> {
    let value = value.trim().replace(['-', '/'], ".");
    if value.is_empty() {
        return Ok(value);
    }
    if !matches!(value.len(), 4 | 7 | 10)
        || !value.bytes().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == b'.'
            } else {
                c.is_ascii_digit()
            }
        })
    {
        return Err(Error::Invalid);
    }
    if value.len() >= 7 && !("01"..="12").contains(&&value[5..7]) {
        return Err(Error::Invalid);
    }
    if value.len() == 10 && !("01"..="31").contains(&&value[8..]) {
        return Err(Error::Invalid);
    }
    let suffix = if until { ".12.31" } else { ".01.01" };
    Ok(format!("{}{}", value, &suffix[value.len() - 4..]))
}

pub(super) fn list(conn: &Connection, f: Filter) -> Result<Page, Error> {
    let section = match f.section {
        Section::All | Section::Trash => "1",
        Section::Recent => "opened IS NOT NULL",
        Section::Favorites => "favorite=1",
        Section::Imported => "source='imported'",
        Section::Training => "source='training'",
        Section::Collection(_) => {
            "EXISTS(SELECT 1 FROM membership WHERE game=g.id AND collection=?6)"
        }
    };
    let collection = if let Section::Collection(id) = f.section {
        id
    } else {
        0
    };
    let order = if f.section == Section::Recent {
        "opened DESC"
    } else {
        "updated DESC"
    };
    let from = date_bound(&f.from, false)?;
    let until = date_bound(&f.until, true)?;
    if !until.is_empty() && from > until {
        return Err(Error::Invalid);
    }
    let text = f.text.trim().to_lowercase();
    let tag = f.tag.trim().to_lowercase();
    let cond = format!(
        "FROM games g WHERE trash=?1 AND (?2='' OR instr(search,?2)>0)
        AND (?3='' OR EXISTS(SELECT 1 FROM tags WHERE game=g.id AND key=?3))
        AND (?4='' OR date_key>=?4) AND (?5='' OR (date_key!='' AND date_key<=?5))
        AND ?6>=0 AND {section}"
    );
    let filter = params![
        f.section == Section::Trash,
        text,
        tag,
        from,
        until,
        collection
    ];
    let total = conn.query_row(&format!("SELECT COUNT(*) {cond}"), filter, |r| {
        r.get::<_, i64>(0)
    })? as usize;
    // Only constants or unsigned numeric values are formatted into SQL.
    let mut stmt = conn.prepare(&format!(
        "SELECT id {cond} ORDER BY {order},id DESC LIMIT {PAGE_SIZE} OFFSET {}",
        f.offset
    ))?;
    let mut games = Vec::new();
    for row in stmt.query_map(filter, |r| r.get(0))? {
        games.push(details(conn, row?)?);
    }
    let collections = conn
        .prepare("SELECT id,label FROM collections ORDER BY key")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Page {
        games,
        total,
        collections,
    })
}

fn label(name: &str) -> Result<&str, Error> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    Ok(name)
}

pub(super) fn tags(conn: &Connection, id: Id, tags: &[String]) -> Result<(), Error> {
    active(conn, id)?;
    if tags.len() > 128 {
        return Err(Error::Invalid);
    }
    conn.execute("DELETE FROM tags WHERE game=?1", [id])?;
    for tag in tags {
        let tag = label(tag)?;
        conn.execute(
            "INSERT OR IGNORE INTO tags(game,key,label) VALUES (?1,?2,?3)",
            params![id, tag.to_lowercase(), tag],
        )?;
    }
    Ok(())
}

pub(super) fn collect(conn: &Connection, id: Id, name: &str, yes: bool) -> Result<(), Error> {
    active(conn, id)?;
    let name = label(name)?;
    let key = name.to_lowercase();
    if yes {
        conn.execute(
            "INSERT OR IGNORE INTO collections(key,label) VALUES(?1,?2)",
            params![key, name],
        )?;
        conn.execute("INSERT OR IGNORE INTO membership(game,collection) SELECT ?1,id FROM collections WHERE key=?2",params![id,key])?;
    } else {
        conn.execute("DELETE FROM membership WHERE game=?1 AND collection=(SELECT id FROM collections WHERE key=?2)",params![id,key])?;
    }
    Ok(())
}

pub(super) fn rename(conn: &Connection, id: Id, name: &str) -> Result<(), Error> {
    let name = label(name)?;
    if conn.execute(
        "UPDATE collections SET label=?1,key=?2 WHERE id=?3",
        params![name, name.to_lowercase(), id],
    )? == 0
    {
        return Err(Error::Missing);
    }
    Ok(())
}
