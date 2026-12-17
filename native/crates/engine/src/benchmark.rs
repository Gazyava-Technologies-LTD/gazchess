use crate::{Config, position, uci::Session};
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

pub const SUITE: &str = "gazchess-uci-v1";
pub const REPEATS: u32 = 3;
/// Stable order: opening, middlegame with castling rights, rook ending.
pub const POSITIONS: &[&str] = &[
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Measurement {
    pub fen: String,
    pub best: String,
    pub nps: Option<u64>,
    pub latency_ms: f64,
    pub depth: Option<u32>,
    pub elapsed_ms: f64,
    pub nodes: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub name: String,
    pub config: Config,
    pub ms: u32,
    pub nps: Option<u64>,
    pub latency_ms: f64,
    pub depth: Option<u32>,
    pub peak_bytes: Option<u64>,
    pub cpu_ms: Option<u64>,
    pub runs: Vec<Measurement>,
}

#[derive(Default)]
struct State {
    cancelled: AtomicBool,
    completed: AtomicUsize,
    result: Mutex<Option<Result<Report, String>>>,
}

pub struct Benchmark(Arc<State>);

impl Benchmark {
    /// Warm up once, then use the same time budget for every measured run.
    pub fn start(mut config: Config, ms: u32) -> Self {
        config.depth = None;
        let state = Arc::new(State::default());
        let worker = state.clone();
        std::thread::spawn(move || {
            let result = run(&worker, &config, ms.clamp(50, 600_000));
            *worker.result.lock().unwrap() = Some(result);
        });
        Self(state)
    }

    pub fn progress(&self) -> (usize, usize) {
        (
            self.0.completed.load(Ordering::Relaxed),
            POSITIONS.len() * REPEATS as usize,
        )
    }

    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
    }

    /// The result is made available once, after the child has been reaped.
    pub fn poll(&self) -> Option<Result<Report, String>> {
        self.0.result.lock().unwrap().take()
    }
}

impl Drop for Benchmark {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn run(state: &State, config: &Config, ms: u32) -> Result<Report, String> {
    let cancelled = || state.cancelled.load(Ordering::Relaxed);
    let mut engine = Session::start(config, &cancelled)?;
    let search = |engine: &mut Session, fen: &str| {
        engine.new_game(&cancelled)?;
        let pos = position(fen).ok_or("Invalid benchmark FEN")?;
        let (_, mut sample) = engine.search(0, &pos, ms, &cancelled, |_| {})?;
        sample.fen = fen.to_owned();
        Ok::<_, String>(sample)
    };
    search(&mut engine, POSITIONS[0])?;
    let (_, start_cpu) = engine.resources();
    let mut runs = Vec::new();
    for _ in 0..REPEATS {
        for fen in POSITIONS {
            runs.push(search(&mut engine, fen)?);
            state.completed.store(runs.len(), Ordering::Relaxed);
        }
    }
    let (peak_bytes, end_cpu) = engine.resources();
    let cpu_ms = start_cpu
        .zip(end_cpu)
        .and_then(|(start, end)| end.checked_sub(start))
        .filter(|&v| v > 0);
    let mut latencies: Vec<_> = runs.iter().map(|r| r.latency_ms).collect();
    latencies.sort_by(f64::total_cmp);
    Ok(Report {
        name: engine.caps.name.clone(),
        config: engine.config.clone(),
        ms,
        nps: median(runs.iter().filter_map(|r| r.nps).collect()),
        latency_ms: latencies[latencies.len() / 2],
        depth: median(runs.iter().filter_map(|r| r.depth).collect()),
        peak_bytes,
        cpu_ms,
        runs,
    })
}

fn median<T: Ord + Copy>(mut samples: Vec<T>) -> Option<T> {
    samples.sort_unstable();
    samples.get(samples.len() / 2).copied()
}
