use super::model::*;
use crate::{Game, power::Entry};
use gazchess_engine::{Config, Player};
use rusqlite::{Connection, params};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Live {
    pub idx: usize,
    pub fen: String,
    pub clocks: [u64; 2],
    pub score: String,
    pub last: Instant,
    pub white: bool,
    pub excitement: f32,
    pub ply: usize,
}
pub enum Event {
    Loaded(Vec<Played>, Option<(i64, Tour)>),
    Start(i64, Tour),
    Move(Live),
    Saved(Box<Played>),
    Blocked(usize),
    Done,
    Paused,
    Failed(String),
}
pub enum Request {
    Load,
    Start(Tour),
    Resume(i64),
    Finish(i64),
}
pub struct Run {
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    pub stop: Arc<AtomicBool>,
    pub tx: Sender<Event>,
}
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn db(path: &Path) -> Result<Connection> {
    std::fs::create_dir_all(path)?;
    let c = Connection::open(path.join("arena.sqlite3"))?;
    c.busy_timeout(Duration::from_secs(2))?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS tours(id INTEGER PRIMARY KEY, setup TEXT NOT NULL, done INTEGER DEFAULT 0);
    CREATE TABLE IF NOT EXISTS games(tour INTEGER,idx INTEGER, summary TEXT NOT NULL, doc TEXT NOT NULL, PRIMARY KEY(tour,idx));")?;
    Ok(c)
}
pub fn document(
    path: &Path,
    tour: i64,
    idx: usize,
) -> std::result::Result<gazchess_pgn::Document, String> {
    let read = || -> Result<_> {
        let c = Connection::open_with_flags(
            path.join("arena.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        c.busy_timeout(Duration::from_secs(2))?;
        let s: String = c.query_row(
            "SELECT doc FROM games WHERE tour=? AND idx=?",
            params![tour, idx as i64],
            |r| r.get(0),
        )?;
        Ok(serde_json::from_str(&s)?)
    };
    read().map_err(|e| e.to_string())
}
fn save(c: &mut Connection, played: &Played, g: &Game) -> Result<()> {
    let mut doc = gazchess_pgn::Document::from_game(g, Some(&played.result));
    for (key, value) in [
        ("Event", format!("Engine Arena #{}", played.tour)),
        ("White", played.white.label()),
        ("Black", played.black.label()),
        ("Opening", played.opening.clone()),
        (
            "TimeControl",
            format!("{}+{}", played.clock[0], played.clock[1]),
        ),
    ] {
        doc.tags.insert(key.into(), value);
    }
    let tx = c.transaction()?;
    tx.execute(
        "INSERT INTO games VALUES(?,?,?,?)",
        params![
            played.tour,
            played.idx as i64,
            serde_json::to_string(played)?,
            serde_json::to_string(&doc)?
        ],
    )?;
    tx.commit()?;
    Ok(())
}
impl Run {
    pub fn spawn(self, req: Request) -> thread::JoinHandle<()> {
        thread::spawn(move || {
            let event = self
                .run(req)
                .unwrap_or_else(|e| Event::Failed(e.to_string()));
            let _ = self.tx.send(event);
        })
    }
    fn run(&self, req: Request) -> Result<Event> {
        use rusqlite::OptionalExtension;
        let mut c = db(&self.path)?;
        let pending: Option<(i64, String)> = c
            .query_row(
                "SELECT id,setup FROM tours WHERE done=0 ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (id, t) = match req {
            Request::Load => {
                let mut stmt = c.prepare("SELECT summary FROM games ORDER BY tour,idx")?;
                let mut history = vec![];
                for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
                    history.push(serde_json::from_str(&row?)?)
                }
                let pending = match pending {
                    Some((id, s)) => Some((id, serde_json::from_str(&s)?)),
                    None => None,
                };
                return Ok(Event::Loaded(history, pending));
            }
            Request::Finish(id) => {
                c.execute("UPDATE tours SET done=1 WHERE id=?", [id])?;
                return Ok(Event::Done);
            }
            Request::Start(t) => {
                if pending.is_some() {
                    return Err("Arena · resume".into());
                }
                c.execute(
                    "INSERT INTO tours(setup) VALUES(?)",
                    [serde_json::to_string(&t)?],
                )?;
                (c.last_insert_rowid(), t)
            }
            Request::Resume(id) => {
                let (saved, s) = pending.ok_or("Arena · SQLite")?;
                if id != saved {
                    return Err("Arena · ID".into());
                }
                (id, serde_json::from_str(&s)?)
            }
        };
        if t.seats.len() < 2
            || t.openings.is_empty()
            || t.games < 2
            || !t.games.is_multiple_of(2)
            || t.clock[0] == 0
        {
            return Err("Arena · setup".into());
        }
        self.tx.send(Event::Start(id, t.clone()))?;
        let mut done = c
            .prepare("SELECT idx FROM games WHERE tour=?")?
            .query_map([id], |r| r.get::<_, i64>(0).map(|i| i as usize))?
            .collect::<rusqlite::Result<BTreeSet<_>>>()?;
        thread::scope(|scope| {
            let result = self.matches(scope, &mut c, id, &t, &mut done);
            if result.is_err() {
                self.stop.store(true, Ordering::Release);
            }
            result
        })
    }

    fn matches<'scope>(
        &self,
        scope: &'scope thread::Scope<'scope, '_>,
        c: &mut Connection,
        id: i64,
        t: &Tour,
        done: &mut BTreeSet<usize>,
    ) -> Result<Event> {
        let mut blocked = BTreeSet::new();
        let mut active = BTreeSet::new();
        let (send, recv) = mpsc::channel();
        let mut next = 0;
        while done.len() < t.total() {
            while !self.stop.load(Ordering::Acquire)
                && active.len() < t.lanes.clamp(1, 32)
                && next < t.total()
            {
                let idx = next;
                next += 1;
                if done.contains(&idx) {
                    continue;
                }
                let (a, b, o) = t.pair(idx);
                if blocked.contains(&a) || blocked.contains(&b) {
                    continue;
                }
                let seats = [t.seats[a].clone(), t.seats[b].clone()];
                let configs = seats.each_ref().map(|s| s.config(&self.entries));
                let [Some(white), Some(black)] = configs else {
                    for i in [a, b] {
                        if t.seats[i].config(&self.entries).is_none() && blocked.insert(i) {
                            self.tx.send(Event::Blocked(i))?;
                        }
                    }
                    continue;
                };
                let send = send.clone();
                let tx = self.tx.clone();
                let stop = self.stop.clone();
                let opening = t.openings[o].clone();
                let clock = t.clock;
                active.insert(idx);
                thread::Builder::new().spawn_scoped(scope, move || {
                    let cancelled = || stop.load(Ordering::Acquire);
                    let play = || {
                        play_game(
                            idx,
                            [&white, &black],
                            [seats[0].batch, seats[1].batch],
                            &opening,
                            clock,
                            &tx,
                            &cancelled,
                        )
                    };
                    let res =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match play() {
                            Err((side, _)) if !cancelled() && !seats[side].gpu => play(),
                            result => result,
                        }))
                        .unwrap_or_else(|_| Err((0, "Arena · Player".into())));
                    let _ = send.send((idx, res));
                })?;
            }
            if active.is_empty() {
                break;
            }
            let (idx, res) = recv.recv()?;
            active.remove(&idx);
            let (a, b, o) = t.pair(idx);
            let (g, result, error) = match res {
                Ok((g, r)) => (g, r, None),
                Err(_) if self.stop.load(Ordering::Acquire) => continue,
                Err((side, err)) => {
                    let failed = [a, b][side];
                    if t.seats[failed].gpu {
                        blocked.insert(failed);
                        self.tx.send(Event::Blocked(failed))?;
                        continue;
                    }
                    (Game::from_fen(&t.openings[o].fen)?, "*", Some(err))
                }
            };
            let played = Played {
                tour: id,
                idx,
                white: t.seats[a].clone(),
                black: t.seats[b].clone(),
                result: result.into(),
                clock: t.clock,
                scientific: t.scientific,
                opening: t.openings[o].name.clone(),
                error,
            };
            save(c, &played, &g)?;
            done.insert(idx);
            self.tx.send(Event::Saved(Box::new(played)))?;
        }
        if done.len() == t.total() {
            c.execute("UPDATE tours SET done=1 WHERE id=?", [id])?;
            Ok(Event::Done)
        } else {
            Ok(Event::Paused)
        }
    }
}
fn play_game(
    idx: usize,
    configs: [&Config; 2],
    batch: [u32; 2],
    opening: &Opening,
    clock: [u32; 2],
    tx: &Sender<Event>,
    cancel: &dyn Fn() -> bool,
) -> std::result::Result<(Game, &'static str), (usize, String)> {
    let mut g = Game::from_fen(&opening.fen).map_err(|e| (0, e))?;
    let players = [
        Player::start(configs[0], cancel).map_err(|e| (0, e))?,
        Player::start(configs[1], cancel).map_err(|e| (1, e))?,
    ];
    for (i, p) in players.iter().enumerate() {
        p.minibatch(batch[i], cancel).map_err(|e| (i, e))?;
    }
    let mut clocks = [clock[0] as u64 * 1000; 2];
    let mut score = String::new();
    let mut excitement = 0.;
    let mut previous = 0f32;
    loop {
        let side = usize::from(!g.white_turn());
        let lost = if side == 0 { "0-1" } else { "1-0" };
        if g.outcome().is_some() {
            let result = if g.is_checkmate() { lost } else { "1/2-1/2" };
            return Ok((g, result));
        }
        if cancel() {
            return Err((side, "stop".into()));
        }
        let fen = g.fen();
        let _ = tx.send(Event::Move(Live {
            idx,
            fen: fen.clone(),
            clocks,
            score,
            excitement,
            last: Instant::now(),
            white: g.white_turn(),
            ply: g.plies(),
        }));
        let budget = (clocks[side] / 30 + clock[1] as u64 * 800)
            .max(40)
            .min(clocks[side].saturating_sub(15).max(1));
        let start = Instant::now();
        let result = players[side]
            .best(&fen, budget as u32, cancel)
            .map_err(|e| (side, e))?;
        let elapsed = start.elapsed().as_millis() as u64;
        if elapsed >= clocks[side] {
            let outcome = if g.insufficient_material(side == 1) {
                "1/2-1/2"
            } else {
                lost
            };
            return Ok((g, outcome));
        }
        clocks[side] += clock[1] as u64 * 1000;
        clocks[side] -= elapsed;
        g.record_notation(&result.best).ok_or((side, result.best))?;
        score = result.score;
        let value = score.replace(',', ".").parse::<f32>().unwrap_or(100.);
        excitement = (value - previous).abs()
            + if g.is_check() {
                2.
            } else if g.last_was_capture() {
                0.5
            } else {
                0.
            };
        previous = value;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn shutdown_reaps_a_searching_player_and_resume_keeps_one_row_per_game() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("player.rs");
        let executable = source.with_extension(std::env::consts::EXE_EXTENSION);
        fs::write(&source, r#"
use std::{io::{self, BufRead}, process::Command, time::Duration};
fn main() {
    if std::env::args().nth(1).is_some() {
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        if line == "uci" { println!("uciok"); }
        if line == "isready" { println!("readyok"); }
        if line.starts_with("go ") {
            if std::path::Path::new("stall").exists() && std::path::Path::new("first").exists() {
                let helper = Command::new(std::env::current_exe().unwrap()).arg("helper").spawn().unwrap();
                std::fs::write("processes", format!("{} {}", std::process::id(), helper.id())).unwrap();
                std::thread::sleep(Duration::from_secs(30));
            }
            std::fs::write("first", []).unwrap();
            println!("bestmove d8h4");
        }
    }
}
"#).unwrap();
        assert!(
            Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
                .arg(&source)
                .arg("-o")
                .arg(&executable)
                .status()
                .unwrap()
                .success()
        );
        fs::write(root.path().join("stall"), []).unwrap();
        let entry = Entry {
            id: "fixture".into(),
            name: "UCI".into(),
            version: "1".into(),
            hardware: "CPU".into(),
            path: Some(executable),
            sha: None,
            weights: None,
            size: 0,
            ready: true,
        };
        let tour = Tour {
            seats: vec![Seat::from(&entry, 1, 16), Seat::from(&entry, 1, 32)],
            clock: [10, 0],
            scientific: false,
            games: 2,
            lanes: 1,
            openings: vec![Opening::line("mate", "f3 e5 g4").unwrap()],
        };
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let run = || Run {
            path: root.path().into(),
            entries: vec![entry.clone()],
            stop: stop.clone(),
            tx: tx.clone(),
        };
        let worker = run().spawn(Request::Start(tour));
        let deadline = Instant::now() + Duration::from_secs(10);
        let processes: Vec<u32> = loop {
            if let Ok(pids) = fs::read_to_string(root.path().join("processes")) {
                let pids: Vec<_> = pids
                    .split_whitespace()
                    .map(|pid| pid.parse().unwrap())
                    .collect();
                if pids.len() == 2 {
                    break pids;
                }
            }
            assert!(Instant::now() < deadline, "second UCI search did not start");
            thread::sleep(Duration::from_millis(5));
        };
        stop.store(true, Ordering::Release);
        loop {
            match rx.recv_timeout(Duration::from_secs(3)).unwrap() {
                Event::Paused => break,
                Event::Failed(error) => panic!("{error}"),
                _ => continue,
            }
        }
        worker.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while processes.iter().copied().any(process_alive) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(processes.into_iter().all(|pid| !process_alive(pid)));

        assert!(
            matches!(run().run(Request::Load).unwrap(), Event::Loaded(rows, Some((1, _))) if rows.len() == 1)
        );
        fs::remove_file(root.path().join("stall")).unwrap();
        stop.store(false, Ordering::Release);
        assert!(matches!(
            run().run(Request::Resume(1)).unwrap(),
            Event::Done
        ));
        assert!(
            matches!(run().run(Request::Load).unwrap(), Event::Loaded(rows, None)
            if rows.iter().map(|row| row.idx).eq([0, 1]) && rows.iter().all(|row| row.result == "0-1"))
        );
        let integrity: String = db(root.path())
            .unwrap()
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
    }

    fn process_alive(pid: u32) -> bool {
        #[cfg(target_os = "linux")]
        {
            fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
                stat.rsplit_once(") ")
                    .is_some_and(|(_, rest)| !rest.starts_with('Z'))
            })
        }
        #[cfg(windows)]
        {
            use windows::Win32::{
                Foundation::{CloseHandle, STILL_ACTIVE},
                System::Threading::{
                    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                },
            };
            // SAFETY: the handle is queried and closed in the same scope.
            unsafe {
                let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                    return false;
                };
                let mut code = 0;
                let result = GetExitCodeProcess(handle, &mut code);
                CloseHandle(handle).unwrap();
                result.unwrap();
                code == STILL_ACTIVE.0 as u32
            }
        }
    }

    fn stockfish() -> Entry {
        Entry {
            id: "stockfish".into(),
            name: "SF".into(),
            version: "19".into(),
            hardware: "CPU".into(),
            ready: true,
            path: Some(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("crates/engine/runtime")
                    .join(if cfg!(windows) {
                        "stockfish.exe"
                    } else {
                        "stockfish"
                    }),
            ),
            sha: None,
            weights: None,
            size: 0,
        }
    }

    #[cfg(windows)]
    #[test]
    fn local_cudnn_pair() {
        use gazchess_components::{Source, install, package};
        let Some(file) = std::env::var_os("GAZCHESS_TEST_CUDNN") else {
            return;
        };
        let root = tempfile::tempdir().unwrap();
        let pkg = package("lc0-cudnn").unwrap();
        let item = install(
            root.path(),
            pkg.id,
            Source::Archive(std::path::Path::new(&file)),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        let cpu = stockfish();
        let gpu = Entry {
            id: item.id,
            name: pkg.name.into(),
            version: item.version,
            hardware: pkg.hardware.into(),
            ready: true,
            weights: Some(item.path.with_file_name(pkg.weights.unwrap().name)),
            path: Some(item.path),
            sha: Some(item.sha256),
            size: item.bytes,
        };
        let tour = Tour {
            seats: vec![Seat::from(&cpu, 1, 16), Seat::from(&gpu, 1, 16)],
            clock: [30, 0],
            scientific: true,
            games: 2,
            lanes: 1,
            openings: vec![Opening::line("mate", "f3 e5 g4").unwrap()],
        };
        let (tx, _rx) = mpsc::channel();
        let run = Run {
            path: root.path().join("arena"),
            entries: vec![cpu, gpu],
            stop: Default::default(),
            tx,
        };
        run.run(Request::Start(tour)).unwrap();
        let Event::Loaded(rows, None) = run.run(Request::Load).unwrap() else {
            panic!("GPU pair incomplete")
        };
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0].white.gpu, rows[1].white.gpu);
        assert!(
            rows.iter().all(|g| g.result == "0-1" && g.error.is_none()),
            "{rows:?}"
        );
    }

    #[test]
    fn real_cpu_pair_and_resume() {
        let root = tempfile::tempdir().unwrap();
        let entry = stockfish();
        let mut gpu = entry.clone();
        gpu.id = "test-gpu".into();
        gpu.hardware = "GPU".into();
        gpu.name = "GPU probe".into();
        let tour = Tour {
            seats: vec![
                Seat::from(&entry, 1, 16),
                Seat::from(&entry, 1, 32),
                Seat::from(&entry, 1, 48),
                Seat::from(&gpu, 1, 16),
            ],
            clock: [10, 0],
            scientific: true,
            games: 2,
            lanes: 1,
            openings: vec![Opening::line("mate", "f3 e5 g4").unwrap()],
        };
        let (tx, rx) = mpsc::channel();
        let mut failed = gpu.clone();
        failed.path = Some(root.path().join("unavailable"));
        let mut run = Run {
            path: root.path().into(),
            entries: vec![entry, failed],
            stop: Arc::new(AtomicBool::new(true)),
            tx,
        };
        run.run(Request::Start(tour)).unwrap();
        run.stop.store(false, Ordering::Release);
        run.run(Request::Resume(1)).unwrap();
        let Event::Loaded(rows, Some((1, _))) = run.run(Request::Load).unwrap() else {
            panic!()
        };
        assert_eq!(rows.len(), 6);
        run.entries[1] = gpu;
        run.run(Request::Resume(1)).unwrap();
        let Event::Loaded(rows, None) = run.run(Request::Load).unwrap() else {
            panic!()
        };
        assert_eq!(rows.len(), 12);
        assert!(rows.iter().all(|r| r.result == "0-1"), "{rows:?}");
        assert_eq!(document(root.path(), 1, 0).unwrap().result, "0-1");
        run.entries[0].path = Some(root.path().join("broken"));
        run.run(Request::Start(Tour {
            seats: vec![rows[0].white.clone(), rows[0].black.clone()],
            clock: [10, 0],
            scientific: false,
            games: 2,
            lanes: 1,
            openings: book(),
        }))
        .unwrap();
        let Event::Loaded(rows, None) = run.run(Request::Load).unwrap() else {
            panic!()
        };
        assert_eq!(rows.len(), 14);
        assert!(
            rows.iter()
                .filter(|g| g.tour == 2)
                .all(|g| g.error.is_some() && g.points().is_none())
        );
        assert!(standings(rows.iter().filter(|g| !g.scientific)).is_empty());
        assert!(rx.try_iter().any(|e| matches!(e, Event::Saved(_))));
    }
}
