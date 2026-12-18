use crate::{
    Analysis, Benchmark, Config, Engine, Mailbox, POSITIONS, REPEATS, Report, Request,
    bundled_path, position, probe, uci::parse_info,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const FOOLS_MATE: &str = "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2";
const INFO: &str =
    "info depth 17 seldepth 18 multipv 1 score cp 29 wdl 308 691 1 nodes 900 pv e2e4 c7c5";

#[test]
fn white_perspective_includes_mate_and_wdl() {
    let white = position(START).unwrap();
    let result = parse_info(30, &white, INFO).unwrap();
    assert_eq!(result.id, 30);
    assert_eq!(result.depth, 17);
    assert_eq!(result.best, "e2e4");
    assert_eq!(result.score, "+0,29");
    assert_eq!(result.wdl, [308, 691, 1]);
    let black = position(FOOLS_MATE).unwrap();
    let line = INFO.replace("e2e4", "d8h4");
    let result = parse_info(31, &black, &line).unwrap();
    assert_eq!(result.score, "−0,29");
    assert_eq!(result.wdl, [1, 691, 308]);
    let mate = line.replace("cp 29", "mate 2");
    assert_eq!(parse_info(31, &black, &mate).unwrap().score, "−M2");
}

#[test]
fn invalid_or_partial_output_is_ignored() {
    let pos = position(START).unwrap();
    for line in [
        INFO.replace("e2e4", "e2e5"),
        INFO.replace("308", "500"),
        INFO.replace("wdl 308", "wdl ?"),
        INFO.replace("29", "?"),
        "info depth 0 score cp 0".into(),
        "info string NNUE evaluation".into(),
    ] {
        assert!(parse_info(0, &pos, &line).is_none());
    }
}

#[test]
fn invalid_fens_fail_before_startup() {
    for fen in [
        "8/8/8/8/8/8/8/8 w - - 0 1",
        "8/8/8/8/8/8/4k3/4K3 w - - 0 1",
        &format!("{START}\nquit"),
    ] {
        assert!(position(fen).is_none());
    }
    let engine = Engine::new();
    engine.search(7, "malformed".into(), 300);
    let result = poll_until(&engine, |_| true);
    assert!(result.done && result.error.as_deref().unwrap().contains("FEN"));
}

#[test]
fn stop_discards_both_queued_and_late_results() {
    let mailbox = Mailbox::default();
    mailbox.publish(Analysis::default());
    mailbox.submit(Request::Stop);
    mailbox.publish(Analysis::default());
    assert!(mailbox.state.lock().unwrap().latest.is_none());
}

fn poll_until(engine: &Engine, ready: impl Fn(&Analysis) -> bool) -> Analysis {
    let start = Instant::now();
    loop {
        if let Some(result) = engine.poll()
            && (result.error.is_some() || ready(&result))
        {
            return result;
        }
        assert!(start.elapsed() < Duration::from_secs(15), "engine timeout");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[ignore = "run provision.ps1 to install the offline engine"]
fn stockfish_returns_only_the_latest_search_and_stops_cleanly() {
    let engine = Engine::new();
    engine.search(1, START.into(), 2500);
    let first = poll_until(&engine, |_| true);
    assert_eq!(first.error, None);
    assert!(!first.done && first.depth >= 7);
    engine.search(2, START.into(), 300);
    engine.search(3, FOOLS_MATE.into(), 300);
    let last = poll_until(&engine, |info| {
        assert_eq!(info.id, 3);
        info.done
    });
    assert_eq!(last.error, None);
    assert_eq!(last.best, "d8h4");
    assert_eq!(last.wdl, [0, 0, 1000]);
    assert_eq!(last.score, "−M1");
    engine.search(4, START.into(), 2500);
    assert_eq!(poll_until(&engine, |_| true).id, 4);
    engine.stop();
    thread::sleep(Duration::from_millis(100));
    assert!(engine.poll().is_none());
}

fn fake(mode: &str) -> (tempfile::TempDir, PathBuf) {
    static BINARY: OnceLock<Vec<u8>> = OnceLock::new();
    let target = std::env::current_exe().unwrap();
    let dir = tempfile::tempdir_in(target.parent().unwrap()).unwrap();
    let bytes = BINARY.get_or_init(|| {
        let bin = dir
            .path()
            .join(format!("test-uci{}", std::env::consts::EXE_SUFFIX));
        let status = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args([
                "--edition=2024",
                "-C",
                "debuginfo=0",
                "src/tests/fake.rs",
                "-o",
            ])
            .arg(&bin)
            .status()
            .unwrap();
        assert!(status.success());
        fs::read(bin).unwrap()
    });
    let exe = dir
        .path()
        .join(format!("{mode}{}", std::env::consts::EXE_SUFFIX));
    fs::write(&exe, bytes).unwrap();
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    }
    (dir, exe)
}

fn digest(path: &Path) -> String {
    use std::fmt::Write as _;
    let mut hex = String::new();
    for byte in Sha256::digest(fs::read(path).unwrap()) {
        write!(hex, "{byte:02X}").unwrap();
    }
    hex
}

#[test]
fn opponent_limits_require_typed_options_and_are_clamped_to_the_verified_engine() {
    use crate::{Capabilities, Strength, UciOption};
    let mut caps = Capabilities::default();
    caps.options.push(
        UciOption::parse("option name UCI_Elo type spin default 1800 min 1400 max 2300").unwrap(),
    );
    assert_eq!(caps.elo_range(), None);
    assert!(caps.set_strength(Strength::Elo(1800)).is_err());
    caps.options.push(
        UciOption::parse("option name Skill Level type spin default 20 min 0 max 20").unwrap(),
    );
    assert_eq!(
        caps.set_strength(Strength::Skill(42)).unwrap(),
        "setoption name Skill Level value 20\n"
    );
    assert_eq!(caps.set_strength(Strength::Maximum).unwrap(), "");
    let (_root, path) = fake("rating");
    assert_eq!(probe(&path).unwrap().elo_range(), Some((1200, 2300)));
    let engine = Engine::opponent(
        Config {
            expected_sha256: Some(digest(&path)),
            path: Some(path),
            ..Default::default()
        },
        Strength::Elo(1),
    );
    engine.search(42, START.into(), 75);
    let reply = poll_until(&engine, |reply| reply.done);
    assert_eq!(reply.error, None);
    assert_eq!(reply.best, "e2e4");
}

fn alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, STILL_ACTIVE},
            System::Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        };
        // SAFETY: query only the test child's exit code and close the obtained handle.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return false;
            }
            let mut code = 0;
            let active = GetExitCodeProcess(process, &mut code) != 0 && code == STILL_ACTIVE as u32;
            CloseHandle(process);
            active
        }
    }
    #[cfg(target_os = "linux")]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
}

fn wait_for_exit(dir: &Path) {
    let pid = fs::read_to_string(dir.join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    let start = Instant::now();
    while alive(pid) {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "unreaped UCI process {pid}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn discovery_profiles_and_optional_wdl() {
    let (dir, path) = fake("configured");
    let caps = probe(&path).unwrap();
    assert_eq!(caps.name, "Local Test 1.0");
    assert_eq!(caps.range("threads"), Some((2, 4)));
    assert_eq!(caps.range("HUGE"), Some((1, u32::MAX)));
    assert_eq!(
        caps.option("Style").unwrap().choices,
        ["Normal", "Very Aggressive"]
    );
    assert!(!caps.supports("Hash"));
    assert!(!caps.supports("UCI_ShowWDL"));
    let weights = dir.path().join("local weights.pb.gz");
    fs::write(&weights, b"example").unwrap();
    let engine = Engine::configured(Config {
        expected_sha256: Some(digest(&path)),
        path: Some(path),
        threads: 32,
        hash_mb: 512,
        multipv: 7,
        depth: Some(8),
        weights: Some(weights),
    });
    engine.search(9, START.into(), 75);
    let result = poll_until(&engine, |a| a.done);
    assert_eq!(result.error, None);
    assert!(!result.has_wdl);
    assert_eq!(result.best, "e2e4");
    assert_eq!(result.score, "+0,36");
    assert_eq!(result.lines.len(), 2);
    assert_eq!(result.lines[0].number, 1);
    assert_eq!(result.lines[0].moves, ["e2e4", "c7c5"]);
    assert_eq!(result.lines[1].number, 2);
    assert_eq!(result.lines[1].moves, ["d2d4", "d7d5"]);
    assert_eq!(result.lines[1].score, "−0,31");
    drop(engine);
    wait_for_exit(dir.path());
}

#[test]
fn digest_mismatch_never_launches_the_process() {
    let (dir, path) = fake("bare");
    assert!(crate::probe_verified(&path, &"00".repeat(32)).is_err());
    let engine = Engine::configured(Config {
        path: Some(path),
        expected_sha256: Some("00".repeat(32)),
        ..Config::default()
    });
    engine.search(7, START.into(), 75);
    let result = poll_until(&engine, |a| a.done);
    assert!(result.error.unwrap().contains("SHA-256 mismatch"));
    assert!(!dir.path().join("pid").exists());
}

#[test]
fn verified_probe_cancels_and_reaps_during_either_handshake() {
    let target = std::env::current_exe().unwrap();
    let dir = tempfile::tempdir_in(target.parent().unwrap()).unwrap();
    let source = dir.path().join("stall.rs");
    let path = source.with_extension(std::env::consts::EXE_EXTENSION);
    fs::write(
        &source,
        r#"
use std::{io::{self, BufRead}, time::Duration};
fn main() {
    let stall = std::fs::read_to_string("stall-at").unwrap();
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        if line == stall {
            std::fs::write("pid", std::process::id().to_string()).unwrap();
            std::fs::write("stalled", []).unwrap();
            std::thread::sleep(Duration::from_secs(30));
        }
        if line == "uci" { println!("uciok"); }
    }
}
"#,
    )
    .unwrap();
    assert!(
        Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args(["--edition=2024", "-C", "debuginfo=0"])
            .arg(&source)
            .arg("-o")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let sha = digest(&path);
    for command in ["uci", "isready"] {
        fs::write(dir.path().join("stall-at"), command).unwrap();
        let stalled = dir.path().join("stalled");
        let stop = AtomicBool::new(false);
        let (tx, rx) = mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(|| {
                tx.send(crate::probe_cancellable(&path, Some(&sha), &|| {
                    stop.load(Ordering::Acquire)
                }))
                .unwrap();
            });
            let deadline = Instant::now() + Duration::from_secs(15);
            while !stalled.is_file() {
                if let Ok(result) = rx.try_recv() {
                    panic!("probe ended before {command}: {result:?}");
                }
                assert!(Instant::now() < deadline, "probe never reached {command}");
                thread::sleep(Duration::from_millis(10));
            }
            stop.store(true, Ordering::Release);
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(3))
                    .unwrap()
                    .unwrap_err(),
                "UCI cancelled"
            );
        });
        wait_for_exit(dir.path());
        fs::remove_file(stalled).unwrap();
    }
}

#[test]
fn no_statistics_does_not_invent_scores() {
    let (dir, path) = fake("bare");
    let engine = Engine::configured(Config {
        path: Some(path),
        ..Config::default()
    });
    engine.search(1, START.into(), 75);
    let result = poll_until(&engine, |a| a.done);
    assert_eq!(result.error, None);
    assert_eq!(result.best, "e2e4");
    assert!(!result.has_wdl);
    assert!(result.score.is_empty());
    assert_eq!(result.depth, 0);
    drop(engine);
    wait_for_exit(dir.path());
}

#[test]
fn crash_timeout_and_illegal_move_are_terminal_and_reaped() {
    let (_dir, path) = fake("ready-crash");
    assert!(probe(&path).is_err());
    for (mode, error) in [
        ("crash", "engine disconnected"),
        ("illegal", "UCI illegal move"),
        ("hang", "UCI timeout"),
    ] {
        let (dir, path) = fake(mode);
        let engine = Engine::configured(Config {
            path: Some(path),
            ..Config::default()
        });
        engine.search(3, START.into(), 75);
        let result = poll_until(&engine, |a| a.done);
        assert!(result.done && result.best.is_empty());
        assert!(result.error.unwrap().contains(error));
        wait_for_exit(dir.path());
    }
}

#[test]
fn replacing_a_search_rejects_delayed_output_even_with_reused_id() {
    let (dir, path) = fake("late");
    let engine = Engine::configured(Config {
        path: Some(path),
        ..Config::default()
    });
    engine.search(5, START.into(), 75);
    let partial = poll_until(&engine, |_| true);
    assert!(!partial.done);
    assert_eq!(partial.best, "e2e4");
    engine.search(5, FOOLS_MATE.into(), 75);
    let done = poll_until(&engine, |a| a.done);
    assert_eq!(done.error, None);
    assert_eq!(done.best, "d8h4");
    engine.stop();
    wait_for_exit(dir.path());
    assert!(engine.poll().is_none());
}

#[test]
fn superseding_an_unread_bestmove_drains_duplicate_before_the_next_go() {
    check_replacement("late-duplicate", false);
}

#[test]
fn superseding_an_unread_bestmove_restarts_if_the_ready_barrier_fails() {
    check_replacement("late-duplicate-restart", true);
}

fn check_replacement(mode: &str, restarted: bool) {
    let (dir, path) = fake(mode);
    let engine = Engine::configured(Config {
        path: Some(path),
        ..Config::default()
    });
    engine.search(5, START.into(), 75);
    let start = Instant::now();
    loop {
        let state = engine.mailbox.state.lock().unwrap();
        if let Some(result) = &state.latest
            && result.done
        {
            assert_eq!(result.error, None);
            assert_eq!(result.best, "e2e4");
            break;
        }
        drop(state);
        assert!(start.elapsed() < Duration::from_secs(15));
        thread::sleep(Duration::from_millis(5));
    }
    let pid = fs::read_to_string(dir.path().join("pid")).unwrap();
    engine.search(5, START.replace("0 1", "1 2"), 75);
    let done = poll_until(&engine, |a| a.done);
    assert_eq!(done.error, None);
    assert_eq!(done.best, "d2d4");
    assert_eq!(done.lines[0].moves, ["d2d4", "d7d5"]);
    assert_eq!(
        fs::read_to_string(dir.path().join("pid")).unwrap() != pid,
        restarted
    );
    engine.stop();
    wait_for_exit(dir.path());
}

#[test]
fn idle_engine_exit_is_reaped_and_the_next_search_restarts() {
    let (dir, path) = fake("idle-exit");
    let engine = Engine::configured(Config {
        path: Some(path),
        ..Config::default()
    });
    engine.search(1, START.into(), 75);
    assert_eq!(poll_until(&engine, |a| a.done).best, "e2e4");
    let first = fs::read_to_string(dir.path().join("pid")).unwrap();
    wait_for_exit(dir.path());
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        };
        let start = Instant::now();
        loop {
            // SAFETY: query only the test process and release each test-owned handle.
            unsafe {
                let process =
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, first.parse().unwrap());
                if process.is_null() {
                    break;
                }
                CloseHandle(process);
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "process handle retained"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    engine.search(2, START.into(), 75);
    let done = poll_until(&engine, |a| a.done);
    assert_eq!(done.error, None);
    assert_eq!(done.best, "e2e4");
    assert_ne!(fs::read_to_string(dir.path().join("pid")).unwrap(), first);
    wait_for_exit(dir.path());
}

#[cfg(windows)]
#[test]
fn windows_job_contains_helper_launched_before_uci_handshake() {
    use std::{
        os::windows::{io::AsRawHandle, process::ChildExt},
        process::Stdio,
    };
    use windows_sys::Win32::System::Threading::{ResumeThread, SuspendThread};

    let (dir, path) = fake("early-helper");
    let mut command = Command::new(path);
    crate::platform::prepare(&mut command);
    let mut child = command
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    // SAFETY: this is a borrowed handle to the test process's primary thread.
    let previous = unsafe {
        let thread = child.main_thread_handle().as_raw_handle();
        let previous = SuspendThread(thread);
        assert_ne!(previous, u32::MAX);
        assert_ne!(ResumeThread(thread), u32::MAX);
        previous
    };
    let group = crate::platform::Group::attach(&child).unwrap();
    let helper_file = dir.path().join("helper-pid");
    let start = Instant::now();
    let helper = loop {
        if let Ok(pid) = fs::read_to_string(&helper_file)
            && let Ok(pid) = pid.parse::<u32>()
        {
            break pid;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(5));
    };
    assert!(alive(child.id()));
    assert!(alive(helper));
    assert!(group.contains(child.id()).unwrap());
    assert!(group.contains(helper).unwrap());
    drop(group);
    let start = Instant::now();
    while alive(child.id()) || alive(helper) {
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(5));
    }
    child.wait().unwrap();
    assert_eq!(previous, 1, "the engine ran before job assignment");
}

fn wait_report(benchmark: &Benchmark) -> Result<Report, String> {
    let start = Instant::now();
    loop {
        if let Some(result) = benchmark.poll() {
            return result;
        }
        assert!(start.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn benchmark_cancels_and_reaps_even_without_a_reply() {
    let (dir, path) = fake("hang");
    let benchmark = Benchmark::start(
        Config {
            path: Some(path),
            ..Config::default()
        },
        5000,
    );
    let start = Instant::now();
    while !dir.path().join("pid").exists() || !dir.path().join("search-started").exists() {
        if let Some(result) = benchmark.poll() {
            panic!("benchmark ended before reaching the search: {result:?}");
        }
        assert!(start.elapsed() < Duration::from_secs(15));
        thread::sleep(Duration::from_millis(10));
    }
    benchmark.cancel();
    assert_eq!(wait_report(&benchmark).unwrap_err(), "UCI cancelled");
    assert_eq!(benchmark.progress().0, 0);
    wait_for_exit(dir.path());
}

#[test]
#[ignore = "requires provisioned Stockfish"]
fn stockfish_advertises_and_delivers_independent_variations() {
    let caps = probe(&bundled_path()).unwrap();
    assert!(caps.name.contains("Stockfish"));
    assert!(
        caps.range("MultiPV")
            .is_some_and(|(lo, hi)| lo == 1 && hi >= 3)
    );
    let engine = Engine::configured(Config {
        multipv: 3,
        depth: Some(8),
        ..Config::default()
    });
    engine.search(12, START.into(), 75);
    let result = poll_until(&engine, |a| a.done);
    assert_eq!(result.error, None);
    assert_eq!(result.lines.len(), 3);
    assert_eq!(result.lines[0].moves[0], result.best);
    assert!(result.nodes.is_some_and(|n| n > 0));
    assert!(result.nps.is_some_and(|n| n > 0));
    assert!(result.elapsed_ms > 0);
    assert!(result.has_wdl);
    let mut first_moves = std::collections::BTreeSet::new();
    for (i, line) in result.lines.iter().enumerate() {
        assert_eq!(line.number, i as u32 + 1);
        assert_eq!(line.depth, 8);
        assert!(!line.score.is_empty());
        assert!(first_moves.insert(&line.moves[0]));
    }
}

#[test]
#[ignore = "requires provisioned Stockfish"]
fn stockfish_benchmark_records_only_timed_repetitions() {
    let benchmark = Benchmark::start(
        Config {
            depth: Some(1),
            ..Config::default()
        },
        100,
    );
    let report = wait_report(&benchmark).unwrap();
    assert_eq!(report.config.depth, None);
    let total = POSITIONS.len() * REPEATS as usize;
    assert_eq!(report.runs.len(), total);
    assert_eq!(benchmark.progress(), (total, total));
    assert!(report.peak_bytes.is_some_and(|n| n > 0));
    assert!(report.cpu_ms.is_some_and(|n| n > 0));
    assert!(report.depth.is_some_and(|n| n > 1));
    assert!(report.nps.is_some_and(|n| n > 0));
    for (i, run) in report.runs.iter().enumerate() {
        assert_eq!(run.fen, POSITIONS[i % POSITIONS.len()]);
        assert!(!run.best.is_empty() && run.nodes.is_some_and(|n| n > 0));
        assert!(run.latency_ms > 0. && run.elapsed_ms >= run.latency_ms);
    }
}

#[test]
fn closing_a_worker_takes_precedence_over_late_commands() {
    let mailbox = Mailbox::default();
    mailbox.submit(Request::Quit);
    mailbox.submit(Request::Stop);
    mailbox.submit(Request::Search {
        id: 8,
        fen: START.into(),
        ms: 250,
    });
    assert!(matches!(mailbox.next(false), Some((Request::Quit, _))));
}
