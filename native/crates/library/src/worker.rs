use crate::{Error, Event, Id, NodeId, Request, exchange, games, review, schema};
use rusqlite::{Connection, TransactionBehavior, params};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

type Reply = (u64, Result<Event, Error>);
type WorkerReply = (u64, Result<Event, Error>, usize);
type Stop = Arc<AtomicBool>;
type WriteOperation = Box<dyn FnOnce(&mut Connection, &Job) -> Result<Event, Error> + Send>;

enum Work {
    Request(Request),
    Write(WriteOperation),
}

pub(super) struct Job {
    id: u64,
    pub stop: Stop,
    reply: mpsc::Sender<WorkerReply>,
    skipped_puzzles: Cell<usize>,
}
impl Job {
    pub fn check(&self) -> Result<(), Error> {
        if self.stop.load(Ordering::Acquire) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
    pub fn progress(&self, n: usize) {
        let _ = self.reply.send((self.id, Ok(Event::Progress(n)), 0));
    }
}

pub struct Library {
    sequence: Cell<u64>,
    tx: Option<mpsc::Sender<(Job, Work)>>,
    reply: mpsc::Sender<WorkerReply>,
    rx: mpsc::Receiver<WorkerReply>,
    skipped_puzzles: Cell<usize>,
    pending: RefCell<BTreeMap<u64, (Stop, bool)>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Library {
    /// `dir` is the profile's games directory. The startup result has id zero.
    pub fn open(dir: PathBuf) -> Self {
        let (tx, work) = mpsc::channel::<(Job, Work)>();
        let (reply, rx) = mpsc::channel();
        let startup = reply.clone();
        let handle = thread::Builder::new()
            .name("gazchess-library".into())
            .spawn(move || {
                let mut db = match schema::open(&dir) {
                    Ok(conn) => conn,
                    Err(e) => {
                        let _ = startup.send((0, Err(e), 0));
                        return;
                    }
                };
                let _ = startup.send((0, Ok(Event::Ready), 0));
                for (job, work) in work {
                    let result = match work {
                        Work::Request(request) => run(&mut db, &job, request),
                        Work::Write(write) => job.check().and_then(|()| write(&mut db, &job)),
                    };
                    let _ = job.reply.send((job.id, result, job.skipped_puzzles.get()));
                }
            })
            .ok();
        if handle.is_none() {
            let _ = reply.send((0, Err(Error::Open), 0));
        }
        Self {
            sequence: Cell::new(0),
            tx: Some(tx),
            reply,
            rx,
            skipped_puzzles: Cell::new(0),
            pending: RefCell::default(),
            handle,
        }
    }
    /// Each request has exactly one final event and may deliver progress first.
    pub fn send(&self, request: Request) -> u64 {
        let transient = matches!(
            request,
            Request::List(_)
                | Request::Preview(_)
                | Request::Import(_)
                | Request::Puzzles
                | Request::Load(_)
                | Request::LoadFull(_)
        );
        self.enqueue(Work::Request(request), transient)
    }

    pub fn save_checkpoint(
        &self,
        id: Id,
        fingerprint: String,
        run: String,
        encode: impl FnOnce() -> Result<String, serde_json::Error> + Send + 'static,
    ) -> u64 {
        self.enqueue(
            Work::Write(Box::new(move |db, job| {
                let report = encode()?;
                write(db, job, |tx| {
                    review::checkpoint(tx, id, &fingerprint, &run, &report)
                })
            })),
            false,
        )
    }

    pub fn create_puzzle(
        &self,
        id: Id,
        fingerprint: String,
        node: NodeId,
        fen: String,
        solution: Vec<String>,
    ) -> u64 {
        self.enqueue(
            Work::Write(Box::new(move |db, job| {
                write(db, job, |tx| {
                    games::check(tx, id, &fingerprint)?;
                    review::add(tx, id, node, &fen, &solution)
                })
            })),
            false,
        )
    }

    fn enqueue(&self, work: Work, transient: bool) -> u64 {
        let id = self.sequence.get() + 1;
        self.sequence.set(id);
        let stop = Arc::new(AtomicBool::new(false));
        self.pending
            .borrow_mut()
            .insert(id, (stop.clone(), transient));
        let job = Job {
            id,
            stop,
            reply: self.reply.clone(),
            skipped_puzzles: Cell::new(0),
        };
        if self
            .tx
            .as_ref()
            .is_none_or(|tx| tx.send((job, work)).is_err())
        {
            let _ = self.reply.send((id, Err(Error::Open), 0));
        }
        id
    }
    pub fn cancel(&self, id: u64) {
        if let Some((stop, _)) = self.pending.borrow().get(&id) {
            stop.store(true, Ordering::Release);
        }
    }
    pub fn poll(&self) -> Option<Reply> {
        let (id, r, skipped_puzzles) = match self.rx.try_recv() {
            Ok(reply) => reply,
            Err(_)
                if self
                    .handle
                    .as_ref()
                    .is_some_and(thread::JoinHandle::is_finished) =>
            {
                // A failed startup or worker exit must not leave the UI busy.
                let id = *self.pending.borrow().keys().next()?;
                (id, Err(Error::Open), 0)
            }
            Err(_) => return None,
        };
        if matches!(r, Ok(Event::Puzzles(_))) {
            self.skipped_puzzles.set(skipped_puzzles);
        }
        if !matches!(r, Ok(Event::Progress(_))) {
            self.pending.borrow_mut().remove(&id);
        }
        Some((id, r))
    }

    pub fn take_skipped_puzzles(&self) -> usize {
        self.skipped_puzzles.take()
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        for (stop, transient) in self.pending.get_mut().values() {
            if *transient {
                stop.store(true, Ordering::Release);
            }
        }
        // The app drops this handle on its shutdown executor. Finish all
        // queued saves before releasing the profile and SQLite connection.
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn write(
    db: &mut Connection,
    job: &Job,
    work: impl FnOnce(&Connection) -> Result<(), Error>,
) -> Result<Event, Error> {
    job.check()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    work(&tx)?;
    job.check()?;
    tx.commit()?;
    Ok(Event::Changed)
}

fn run(db: &mut Connection, job: &Job, request: Request) -> Result<Event, Error> {
    // A failed or cancelled new preview never re-enables an older selection.
    if matches!(request, Request::Preview(_)) {
        db.execute("DELETE FROM preview", [])?;
    }
    job.check()?;
    let stop = job.stop.clone();
    db.progress_handler(2000, Some(move || stop.load(Ordering::Acquire)))?;
    let result = execute(db, job, request);
    db.progress_handler(0, None::<fn() -> bool>)?;
    result
}

fn execute(db: &mut Connection, job: &Job, request: Request) -> Result<Event, Error> {
    use Request::*;
    // Preview only writes the TEMP schema, so other processes may still save.
    let mode = match request {
        List(_) | Preview(_) | Report(_) | Puzzles => TransactionBehavior::Deferred,
        Export(id, path) => return exchange::export(db, id, &path, job),
        _ => TransactionBehavior::Immediate,
    };
    let tx = db.transaction_with_behavior(mode)?;
    let mut event = Event::Changed;
    match request {
        List(filter) => event = Event::Listed(games::list(&tx, filter)?),
        Load(id) | LoadFull(id) => {
            let doc = games::document(&tx, id)?;
            tx.execute(
                "UPDATE games SET opened=MAX(CAST(unixepoch('subsec')*1000 AS INTEGER),
                COALESCE((SELECT MAX(opened)+1 FROM games),0)) WHERE id=?1",
                [id],
            )?;
            event = if matches!(request, LoadFull(_)) {
                Event::Full(games::details(&tx, id)?, doc)
            } else {
                Event::Loaded(id, doc)
            };
        }
        Save { id, source, doc } => event = Event::Saved(games::save(&tx, id, source, &doc)?),
        Replace { id, expected, doc } => {
            games::check(&tx, id, &expected)?;
            let source = games::details(&tx, id)?.source;
            event = Event::Saved(games::save(&tx, Some(id), source, &doc)?);
        }
        Favorite(id, yes) => {
            affected(tx.execute(
                "UPDATE games SET favorite=?1 WHERE id=?2 AND trash=0",
                params![yes, id],
            )?)?;
        }
        Trash(id, yes) => {
            affected(tx.execute("UPDATE games SET trash=?1 WHERE id=?2", params![yes, id])?)?;
        }
        TrashAll => {
            tx.execute("UPDATE games SET trash=1 WHERE trash=0", [])?;
        }
        Purge(id) => {
            affected(tx.execute("DELETE FROM games WHERE id=?1 AND trash=1", [id])?)?;
        }
        Tags(id, tags) => games::tags(&tx, id, &tags)?,
        Collect(id, name, yes) => games::collect(&tx, id, &name, yes)?,
        RenameCollection(id, name) => games::rename(&tx, id, &name)?,
        DeleteCollection(id) => {
            affected(tx.execute("DELETE FROM collections WHERE id=?1", [id])?)?;
        }
        Preview(path) => event = exchange::preview(&tx, &path, job)?,
        Import(indices) => event = exchange::import(&tx, &indices, job)?,
        Discard => {
            tx.execute("DELETE FROM preview", [])?;
        }
        Export(..) => unreachable!(),
        SaveReport {
            id,
            fingerprint,
            report,
        } => review::save(&tx, id, &fingerprint, &report)?,
        Report(id) => event = review::latest(&tx, id)?,
        Puzzle {
            id,
            node,
            fen,
            solution,
        } => review::add(&tx, id, node, &fen, &solution)?,
        Puzzles => {
            let (puzzles, skipped) = review::puzzles(&tx)?;
            job.skipped_puzzles.set(skipped);
            event = Event::Puzzles(puzzles);
        }
    }
    job.check()?;
    tx.commit()?;
    Ok(event)
}

fn affected(n: usize) -> Result<(), Error> {
    if n == 0 { Err(Error::Missing) } else { Ok(()) }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;
    #[test]
    fn cancellation_during_insert_rolls_back_the_whole_batch() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = schema::open(dir.path()).unwrap();
        for index in 1..=64 {
            let mut doc = Document::default();
            doc.tags.insert("Event".into(), format!("Game {index}"));
            db.execute(
                "INSERT INTO preview VALUES(?1,?2)",
                params![index, serde_json::to_string(&doc).unwrap()],
            )
            .unwrap();
        }
        let (reply, _) = mpsc::channel();
        let job = Job {
            id: 1,
            stop: Arc::new(AtomicBool::new(false)),
            reply,
            skipped_puzzles: Cell::new(0),
        };
        let signal = job.stop.clone();
        let before = db.total_changes();
        db.update_hook(Some(move |_, _: &str, table: &str, id| {
            if table == "games" && id == 17 {
                signal.store(true, Ordering::Release);
            }
        }))
        .unwrap();
        let result = execute(&mut db, &job, Request::Import((1..=64).collect()));
        assert_eq!(result.unwrap_err(), Error::Cancelled);
        // total_changes includes successful INSERT statements even if rolled back.
        assert!(db.total_changes() > before);
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM games", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM preview", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            64
        );
    }
}
