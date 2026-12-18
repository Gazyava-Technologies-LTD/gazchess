use crate::{Error, Event, Id, NodeId, Puzzle, games};
use gazchess_game::Game;
use rusqlite::{Connection, OptionalExtension, params};

const MAX_REPORT: usize = 32 * 1024 * 1024;

pub(super) fn save(conn: &Connection, id: Id, hash: &str, report: &str) -> Result<(), Error> {
    games::check(conn, id, hash)?;
    validate(conn, report)?;
    insert(conn, id, hash, report)
}

fn validate(conn: &Connection, report: &str) -> Result<(), Error> {
    if report.len() > MAX_REPORT
        || !report.trim_start().starts_with('{')
        || !conn.query_row("SELECT json_valid(?1)", [report], |r| r.get::<_, bool>(0))?
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

fn insert(conn: &Connection, id: Id, hash: &str, report: &str) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO reports(game,fingerprint,report) VALUES(?1,?2,?3)",
        params![id, hash, report],
    )?;
    Ok(())
}

pub(super) fn checkpoint(
    conn: &Connection,
    id: Id,
    hash: &str,
    run: &str,
    report: &str,
) -> Result<(), Error> {
    games::check(conn, id, hash)?;
    validate(conn, report)?;
    let matches_run = conn.query_row(
        "SELECT json_extract(?1,'$.checkpoint_run') IS ?2",
        params![report, run],
        |r| r.get::<_, bool>(0),
    )?;
    if run.is_empty() || !matches_run {
        return Err(Error::Invalid);
    }
    let changed = conn.execute(
        "UPDATE reports SET report=CASE
            WHEN json_array_length(report,'$.samples') > json_array_length(?4,'$.samples')
            THEN report ELSE ?4 END WHERE id=(
            SELECT id FROM reports WHERE game=?1 AND fingerprint=?2
            AND json_extract(report,'$.checkpoint_run')=?3 ORDER BY id DESC LIMIT 1
        )",
        params![id, hash, run, report],
    )?;
    if changed == 0 {
        insert(conn, id, hash, report)?;
    }
    Ok(())
}

pub(super) fn latest(conn: &Connection, id: Id) -> Result<Event, Error> {
    games::active(conn, id)?;
    let report=conn.query_row("SELECT r.report FROM reports r JOIN games g ON g.id=r.game AND g.fingerprint=r.fingerprint
        WHERE g.id=?1 ORDER BY r.id DESC LIMIT 1",[id],|r|r.get(0)).optional()?;
    Ok(Event::Report(id, report))
}

fn verify(mut game: Game, solution: &[String]) -> Result<(), Error> {
    if solution.is_empty() || solution.len() > 256 {
        return Err(Error::Invalid);
    }
    let start = game.plies();
    for step in solution {
        game.record_notation(step).ok_or(Error::Invalid)?;
    }
    if &game.uci_line()[start..] != solution {
        return Err(Error::Invalid);
    }
    Ok(())
}

pub(super) fn add(
    conn: &Connection,
    id: Id,
    node: NodeId,
    fen: &str,
    solution: &[String],
) -> Result<(), Error> {
    games::active(conn, id)?;
    let doc = games::document(conn, id)?;
    let game = doc.game(node)?;
    if game.fen() != fen {
        return Err(Error::Conflict);
    }
    verify(game, solution)?;
    conn.execute("INSERT INTO exercises(game,node,fingerprint,fen,solution) VALUES(?1,?2,?3,?4,?5)
        ON CONFLICT(game,fingerprint,node) DO UPDATE SET solution=excluded.solution,fen=excluded.fen",
        params![id,node,doc.fingerprint(),fen,serde_json::to_string(solution)?])?;
    Ok(())
}

pub(super) fn puzzles(conn: &Connection) -> Result<(Vec<Puzzle>, usize), Error> {
    let mut query=conn.prepare("SELECT e.game,e.node,e.fen,e.solution FROM exercises e
      JOIN games g ON g.id=e.game AND g.fingerprint=e.fingerprint WHERE g.trash=0 ORDER BY e.rowid DESC")?;
    let mut data = query.query([])?;
    let mut puzzles = Vec::new();
    let mut skipped = 0;
    while let Some(row) = data.next()? {
        match decode_puzzle(row) {
            Ok(puzzle) => puzzles.push(puzzle),
            Err(_) => skipped += 1,
        }
    }
    Ok((puzzles, skipped))
}

fn decode_puzzle(row: &rusqlite::Row<'_>) -> Result<Puzzle, Error> {
    let solution: Vec<String> = serde_json::from_str(&row.get::<_, String>(3)?)?;
    let fen: String = row.get(2)?;
    verify(Game::from_fen(&fen).map_err(|_| Error::Invalid)?, &solution)?;
    Ok(Puzzle {
        id: row.get(0)?,
        node: row.get(1)?,
        fen,
        solution,
    })
}
