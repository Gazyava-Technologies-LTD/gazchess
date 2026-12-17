use crate::{Analysis, Engine, Mailbox, Request, position, uci::parse_info};
use std::{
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
        INFO.replace("wdl", "nodes"),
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
