//! A local UCI process and a one-slot mailbox in each direction.

mod benchmark;
mod options;
mod platform;
mod uci;

pub use benchmark::{Benchmark, Measurement, POSITIONS, REPEATS, Report, SUITE};
pub use options::{Capabilities, Config, Strength, UciOption};
pub use uci::{bundled_path, probe, probe_verified};

#[cfg(test)]
mod tests;

use std::{
    sync::{Arc, Condvar, Mutex},
    thread,
};

use shakmaty::{CastlingMode, Chess, fen::Fen};
use uci::Session;

/// One verified child per seat, initialized outside the chess clock.
pub struct Player(Session);
impl Player {
    pub fn start(config: &Config, cancel: &dyn Fn() -> bool) -> Result<Self, String> {
        let session = Session::start(config, cancel)?;
        session.new_game(cancel)?;
        Ok(Self(session))
    }
    pub fn minibatch(&self, size: u32, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        if size == 0 {
            return Ok(());
        }
        let (lo, hi) = self.0.caps.range("MinibatchSize").ok_or("MinibatchSize")?;
        if !(lo..=hi).contains(&size) {
            return Err("MinibatchSize".into());
        }
        self.0.ready(
            &format!("setoption name MinibatchSize value {size}\n"),
            cancel,
        )
    }
    pub fn best(&self, fen: &str, ms: u32, cancel: &dyn Fn() -> bool) -> Result<Analysis, String> {
        let pos = position(fen).ok_or("FEN")?;
        self.0.search(1, &pos, ms, cancel, |_| {}).map(|p| p.0)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub number: u32,
    pub moves: Vec<String>,
    pub score: String,
    pub depth: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Analysis {
    pub id: u64,
    pub best: String,
    pub depth: u32,
    /// Pawns or mate distance, from White's perspective.
    pub score: String,
    /// White win, draw, Black win, in thousandths.
    pub wdl: [u16; 3],
    pub has_wdl: bool,
    pub lines: Vec<Line>,
    pub nodes: Option<u64>,
    pub nps: Option<u64>,
    pub elapsed_ms: u64,
    pub done: bool,
    pub error: Option<String>,
}

enum Request {
    Search { id: u64, fen: String, ms: u32 },
    Stop,
    Quit,
}

#[derive(Default)]
struct State {
    pending: Option<Request>,
    latest: Option<Analysis>,
}

#[derive(Default)]
struct Mailbox {
    state: Mutex<State>,
    changed: Condvar,
}

impl Mailbox {
    fn submit(&self, request: Request) {
        let mut state = self.state.lock().unwrap();
        if matches!(state.pending, Some(Request::Quit)) {
            return;
        }
        state.pending = Some(request);
        state.latest = None;
        self.changed.notify_one();
    }

    fn next(&self) -> Request {
        self.changed
            .wait_while(self.state.lock().unwrap(), |s| s.pending.is_none())
            .unwrap()
            .pending
            .take()
            .unwrap()
    }

    // Only the worker removes a pending request, after retiring the old search.
    // A replacement or stop invalidates the current result even if the UI reuses an id.
    fn publish(&self, analysis: Analysis) {
        let mut state = self.state.lock().unwrap();
        if state.pending.is_none() {
            state.latest = Some(analysis);
        }
    }

    fn superseded(&self) -> bool {
        self.state.lock().unwrap().pending.is_some()
    }
}

struct Worker {
    inbox: std::sync::Weak<Mailbox>,
    thread: thread::JoinHandle<()>,
}

static WORKERS: Mutex<Vec<Worker>> = Mutex::new(Vec::new());

/// Cancel searches before GPUI tears down its windows. Join off the UI thread,
/// including sessions retired by a recent profile or tab switch.
pub fn shutdown() -> impl FnOnce() {
    let workers = std::mem::take(&mut *WORKERS.lock().unwrap());
    for worker in &workers {
        if let Some(inbox) = worker.inbox.upgrade() {
            inbox.submit(Request::Quit);
        }
    }
    move || {
        for worker in workers {
            let _ = worker.thread.join();
        }
    }
}

pub struct Engine {
    mailbox: Arc<Mailbox>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self::configured(Config::default())
    }

    pub fn configured(config: Config) -> Self {
        Self::opponent(config, Strength::Maximum)
    }

    pub fn opponent(config: Config, strength: Strength) -> Self {
        let mailbox = Arc::new(Mailbox::default());
        let inbox = mailbox.clone();
        let mut workers = WORKERS.lock().unwrap();
        workers.retain(|worker| !worker.thread.is_finished());
        workers.push(Worker {
            inbox: Arc::downgrade(&mailbox),
            thread: thread::spawn(move || run(&inbox, config, strength)),
        });
        Self { mailbox }
    }

    pub fn search(&self, id: u64, fen: String, ms: u32) {
        self.mailbox.submit(Request::Search { id, fen, ms });
    }

    pub fn stop(&self) {
        self.mailbox.submit(Request::Stop);
    }

    pub fn poll(&self) -> Option<Analysis> {
        self.mailbox.state.lock().unwrap().latest.take()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // The worker owns and reaps the process. Replacing a profile in a UI
        // callback must not wait for pipes, disk I/O, or the engine itself.
        self.mailbox.submit(Request::Quit);
    }
}

fn position(fen: &str) -> Option<Chess> {
    if fen.len() > 150 || fen.contains(['\n', '\r']) {
        return None;
    }
    fen.parse::<Fen>()
        .ok()?
        .into_position(CastlingMode::Standard)
        .ok()
}

fn run(mailbox: &Mailbox, config: Config, strength: Strength) {
    let mut engine = None;
    loop {
        let (id, fen, ms) = match mailbox.next() {
            Request::Search { id, fen, ms } => (id, fen, ms),
            Request::Stop => {
                engine = None;
                continue;
            }
            Request::Quit => break,
        };
        let fail = |message: &str| {
            mailbox.publish(Analysis {
                id,
                done: true,
                error: Some(message.into()),
                ..Analysis::default()
            })
        };
        let Some(pos) = position(&fen) else {
            fail("Некорректная позиция FEN");
            continue;
        };
        let cancelled = || mailbox.superseded();
        if engine.is_none() {
            match Session::start_with_strength(&config, strength, &cancelled) {
                Ok(child) => engine = Some(child),
                Err(error) => {
                    fail(&error);
                    continue;
                }
            }
        }
        let search =
            engine
                .as_mut()
                .unwrap()
                .search(id, &pos, ms.clamp(50, 600_000), &cancelled, |a| {
                    mailbox.publish(a)
                });
        match search {
            Ok((analysis, _)) => mailbox.publish(analysis),
            Err(error) => {
                // UCI has no request id. Discarding an interrupted session
                // prevents a late or duplicate bestmove reaching a new request.
                engine = None;
                fail(&error);
            }
        }
    }
}
