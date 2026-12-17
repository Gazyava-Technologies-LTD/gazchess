//! A single off-UI-thread Stockfish instance and a one-slot mailbox in each direction.

mod uci;

#[cfg(test)]
mod tests;

use std::{
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

use shakmaty::{CastlingMode, Chess, fen::Fen};
use uci::Stockfish;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Analysis {
    pub id: u64,
    pub best: String,
    pub depth: u32,
    /// Pawns or mate distance, from White's perspective.
    pub score: String,
    /// White win, draw, Black win, in thousandths.
    pub wdl: [u16; 3],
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

    // Only the worker removes a pending request, after draining the old bestmove.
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

    fn quitting(&self) -> bool {
        matches!(self.state.lock().unwrap().pending, Some(Request::Quit))
    }
}

pub struct Engine {
    mailbox: Arc<Mailbox>,
    worker: Option<JoinHandle<()>>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mailbox = Arc::new(Mailbox::default());
        let inbox = mailbox.clone();
        let worker = thread::spawn(move || run(&inbox));
        Self {
            mailbox,
            worker: Some(worker),
        }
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
        self.mailbox.submit(Request::Quit);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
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

fn run(mailbox: &Mailbox) {
    let mut engine = None;
    loop {
        let (id, fen, ms) = match mailbox.next() {
            Request::Search { id, fen, ms } => (id, fen, ms),
            Request::Stop => continue,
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
        let ms = match ms {
            300 | 900 | 2500 => ms,
            _ => 900,
        };
        if engine.is_none() {
            match Stockfish::start(mailbox) {
                Ok(child) => engine = Some(child),
                Err(error) => {
                    fail(&format!("Не удалось запустить Stockfish · {error}"));
                    continue;
                }
            }
        }
        if !mailbox.superseded()
            && let Err(error) = engine.as_mut().unwrap().search(mailbox, id, &pos, ms)
        {
            engine = None;
            fail(&format!("Stockfish остановился · {error}"));
        }
    }
}
