use super::*;
use gazchess_engine::{Analysis, Capabilities, Config, Line, Strength, UciOption};

fn s(n: u64) -> Duration {
    Duration::from_secs(n)
}
fn position(game: &Game, m: &str) -> Game {
    let mut after = game.clone();
    after.record_notation(m).unwrap();
    after
}
fn play(time: &mut Play, game: &mut Game, m: &str, at: Instant) -> bool {
    let after = position(game, m);
    time.commit(game, after, at)
}
fn custom() -> Play {
    let mut p = Play::default();
    p.setup.control = Control::Custom;
    p.setup.custom_clock = (10, 2);
    p
}

#[test]
fn monotonic_clock_only_charges_active_side_and_legal_moves_get_one_increment() {
    let now = Instant::now();
    let mut g = Game::default();
    let mut p = custom();
    p.begin(&g, None, None, now);
    assert!(p.turn(&g));
    assert_eq!(p.clock.left(true, now + s(3)), s(7));
    assert_eq!(p.clock.left(false, now + s(3)), s(10));
    let unchanged = g.clone();
    assert!(!p.commit(&mut g, unchanged, now + s(3)));
    let skipped = position(&position(&g, "d4"), "d5");
    assert!(!p.commit(&mut g, skipped, now + s(3)));
    assert!(play(&mut p, &mut g, "e4", now + s(4)));
    assert_eq!(p.clock.left(true, now + s(5)), s(8));
    assert_eq!(p.clock.left(false, now + s(5)), s(9));
    assert!(p.tick(&mut g, now + s(6)));
    assert!(play(&mut p, &mut g, "e5", now + s(7)));
    assert_eq!(p.clock.left(false, now + s(8)), s(9));
    assert!(p.undo(&mut g, now + s(9)));
    assert_eq!(g.plies(), 1);
    assert_eq!(p.clock.left(false, now + s(9)), s(10));
    assert_eq!(p.clock.left(true, now + s(9)), s(8));
    assert_eq!(clock::display(Duration::from_millis(59_999)), "01:00");
    assert_eq!(clock::display(Duration::from_millis(151)), "00:00.2");
    assert_eq!(clock::display(Duration::ZERO), "00:00.0");
}

#[test]
fn flags_at_the_deadline_reject_moves_and_stop_clocks_including_draw_on_time() {
    let now = Instant::now();
    let mut g = Game::default();
    let mut p = custom();
    p.begin(&g, None, None, now);
    assert!(!play(&mut p, &mut g, "d4", now + s(10)));
    assert_eq!(g.plies(), 0);
    assert_eq!(p.result(), Some("0-1"));
    assert!(!p.turn(&g));
    assert!(!p.can_undo());
    assert_eq!(p.clock.left(true, now + s(100)), Duration::ZERO);
    assert_eq!(p.clock.left(false, now + s(100)), s(10));
    assert!(!p.tick(&mut g, now + s(105)));
    let mut g = Game::from_fen("7k/8/8/8/8/8/8/KR6 w - - 0 1").unwrap();
    p.cancel();
    p.begin(&g, Some(true), None, now);
    assert!(p.tick(&mut g, now + s(11)));
    assert_eq!(p.reason, Some("draw_flag"));
    assert_eq!(p.result(), Some("1/2-1/2"));
}

#[test]
fn reply_is_cancelled_on_takeback_and_both_plies_restore_the_human_turn() {
    let now = Instant::now();
    let mut g = Game::default();
    let mut p = custom();
    p.begin(&g, Some(true), None, now);
    assert!(play(&mut p, &mut g, "Nf3", now + s(3)));
    let old = p.pending.as_ref().unwrap().id;
    assert!(!p.turn(&g));
    assert!(p.undo(&mut g, now + s(3)));
    assert!(!p.reply(&mut g, old, Some("d7d5"), now + s(4)));
    assert!(play(&mut p, &mut g, "Nf3", now + s(6)));
    let id = p.pending.as_ref().unwrap().id;
    assert_ne!(id, old);
    assert!(!p.reply(&mut g, old, Some("d7d5"), now + s(7)));
    assert!(!p.reply(&mut g, id, Some("a8a1"), now + s(7)));
    assert!(p.reply(&mut g, id, Some("d7d5"), now + s(7)));
    assert_eq!(g.plies(), 2);
    assert!(p.turn(&g));
    assert!(p.undo(&mut g, now + s(8)));
    assert_eq!(g.plies(), 0);
    assert_eq!(p.clock.left(true, now + s(8)), s(10));
    assert_eq!(p.clock.left(false, now + s(8)), s(10));
    assert!(!p.can_undo());
}

#[test]
fn black_starts_after_explicit_start_and_stale_answers_cannot_touch_a_new_game() {
    let now = Instant::now();
    let mut g = Game::default();
    let mut p = Play::default();
    assert_eq!(p.setup.help, Help::Off);
    assert!(!p.tick(&mut g, now + s(50)));
    p.begin(&g, Some(false), None, now);
    assert!(!p.clock.limited());
    assert!(!p.can_undo());
    let id = p.pending.as_ref().unwrap().id;
    p.cancel();
    p.begin(&g, Some(false), None, now + s(1));
    assert!(!p.reply(&mut g, id, Some("e2e4"), now + s(1)));
    assert!(!p.tick(&mut g, now + s(1)));
    assert!(p.tick(&mut g, now + s(2)));
    assert!(p.turn(&g));
    assert_eq!(g.plies(), 1);
    assert!(!p.can_undo());
    p.resign(&g, now + s(3));
    assert_eq!(p.result(), Some("1-0"));
    assert!(!p.tick(&mut g, now + s(25)));
    assert_eq!(g.plies(), 1);
}

#[test]
fn mate_and_resignation_terminate_pending_jobs_and_prevent_undo() {
    let now = Instant::now();
    let mut p = custom();
    let mut g = Game::default();
    p.begin(&g, None, None, now);
    for m in ["f3", "e5", "g4", "Qh4"] {
        assert!(play(&mut p, &mut g, m, now + s(1)));
    }
    assert_eq!(p.result(), Some("0-1"));
    assert!(!p.undo(&mut g, now + s(2)));
    assert_eq!(p.clock.left(true, now + s(99)), s(13));
    p.cancel();
    let mut g = Game::default();
    p.begin(&g, Some(true), None, now);
    assert!(play(&mut p, &mut g, "e4", now));
    let id = p.pending.as_ref().unwrap().id;
    p.resign(&g, now);
    assert_eq!(p.result(), Some("0-1"));
    assert!(!p.reply(&mut g, id, Some("e7e5"), now + s(1)));
    assert!(!p.can_undo());
    p.cancel();
    p.setup.allow_undo = false;
    p.begin(&g, None, None, now);
    assert!(play(&mut p, &mut g, "e5", now + s(1)));
    assert!(!p.undo(&mut g, now + s(1)));
}

fn analysis(best: &str, pv: &str) -> Analysis {
    Analysis {
        best: best.into(),
        done: true,
        lines: vec![Line {
            moves: pv.split_ascii_whitespace().map(str::to_owned).collect(),
            score: "+0,36".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn coach_levels_hide_destinations_and_validate_evidence_without_playing() {
    let g = Game::default();
    let mut c = Coach::default();
    c.advice = coach::Advice::read(&g.fen(), &analysis("e2e4", "e2e4 e7e5 g1f3 a1a8"));
    assert_eq!(c.hint(Help::Off), None);
    assert_eq!(c.hint(Help::Hint), Some((52, None)));
    assert_eq!(c.hint(Help::Suggest), Some((52, Some(36))));
    assert_eq!(c.hint(Help::Explain), Some((52, Some(36))));
    assert_eq!(c.hint(Help::Review), None);
    assert!(!Help::Review.enabled(false, true));
    assert!(Help::Review.enabled(true, false));
    assert!(!Help::Off.enabled(false, true));
    let a = c.advice.unwrap();
    assert_eq!(a.line, ["e4", "e5", "Nf3"]);
    assert_eq!(a.reason, None);
    assert_eq!(a.score, "+0,36");
    let other = coach::Advice::read(&g.fen(), &analysis("d2d4", "e2e4 e7e5")).unwrap();
    assert!(other.score.is_empty());
    assert_eq!(other.line, ["d4"]);
    assert!(coach::Advice::read(&g.fen(), &analysis("a1h8", "")).is_none());
    let mate = coach::Advice::read(&g.fen(), &analysis("f2f3", "f2f3 e7e5 g2g4 d8h4")).unwrap();
    assert_eq!(mate.reason, Some("mate_line"));
    let fork = coach::Advice::read(
        "r3k3/8/8/1N6/8/8/8/4K3 w - - 0 1",
        &analysis("b5c7", "b5c7"),
    )
    .unwrap();
    assert_eq!(fork.reason, Some("fork"));
    assert_eq!(g.plies(), 0);
}

#[test]
#[ignore = "requires provisioned local Stockfish"]
fn verified_stockfish_plays_a_rated_opponent_and_independent_coach() {
    use sha2::{Digest, Sha256};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/engine/runtime")
        .join(format!("stockfish{}", std::env::consts::EXE_SUFFIX));
    let digest = hex::encode(Sha256::digest(std::fs::read(&path).unwrap()));
    let caps = gazchess_engine::probe_verified(&path, &digest).unwrap();
    let config = Config {
        path: Some(path),
        expected_sha256: Some(digest),
        ..Default::default()
    };
    let (lo, _) = caps.elo_range().unwrap();
    let bot = Opponent {
        engine: Engine::opponent(config.clone(), Strength::Elo(lo)),
        ms: 100,
        name: caps.name,
    };
    let mut game = Game::default();
    let mut p = Play::default();
    let start = Instant::now();
    p.begin(&game, Some(true), Some(bot), start);
    assert!(play(&mut p, &mut game, "e4", start));
    while game.plies() == 1 {
        p.tick(&mut game, Instant::now());
        assert!(p.error.is_none());
        assert!(start.elapsed() < s(15));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(p.turn(&game));
    let fen = game.fen();
    p.setup.help = Help::Explain;
    p.coach.analyze(fen.clone(), config, 150);
    while p.coach.pending() {
        p.tick(&mut game, Instant::now());
        assert!(start.elapsed() < s(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(p.hint().is_some_and(|(_, to)| to.is_some()));
    assert_eq!(game.fen(), fen);
    assert!(p.undo(&mut game, Instant::now()));
    assert!(p.hint().is_none());
    assert!(play(&mut p, &mut game, "e4", Instant::now()));
    let stale = p.pending.as_ref().unwrap().id;
    p.cancel();
    assert!(p.opponent.is_none() && !p.coach.pending());
    assert!(!p.reply(&mut game, stale, Some("e7e5"), Instant::now()));
    assert_eq!(game.plies(), 1);
}

#[test]
fn failed_opponent_never_silently_switches_after_takeback() {
    // The fingerprint is invalid by construction, so nothing can be launched.
    let config = Config {
        path: Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")),
        expected_sha256: Some(String::new()),
        ..Default::default()
    };
    let bot = Opponent {
        engine: Engine::opponent(config, Strength::Maximum),
        ms: 100,
        name: "test".into(),
    };
    let mut game = Game::default();
    let mut p = Play::default();
    let start = Instant::now();
    p.begin(&game, Some(true), Some(bot), start);
    for i in 0..2 {
        assert!(play(&mut p, &mut game, "e4", Instant::now()));
        while p.pending.is_some() {
            p.tick(&mut game, Instant::now());
            assert!(start.elapsed() < s(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(p.error, Some("failed"));
        assert!(p.opponent.is_some());
        assert_eq!(game.plies(), 1);
        if i == 0 {
            assert!(p.undo(&mut game, Instant::now()));
        }
    }
    let now = Instant::now();
    p.fallback(&game, now);
    assert!(p.opponent.is_none());
    assert!(p.tick(&mut game, now + s(1)));
    assert_eq!(game.plies(), 2);
}

#[test]
fn engine_levels_apply_real_ranges_or_depth_without_inventing_elo() {
    let mut config = Config::default();
    let mut caps = Capabilities::default();
    let range = Range::for_engine(Some(&caps));
    assert_eq!(range, Range::Depth);
    assert_eq!(
        range.configure(Level::Casual, None, &mut config),
        Strength::Maximum
    );
    assert_eq!(config.depth, Some(3));
    caps.options.push(UciOption {
        name: "Skill Level".into(),
        kind: "spin".into(),
        min: Some(0),
        max: Some(20),
        ..Default::default()
    });
    assert_eq!(
        Range::for_engine(Some(&caps)).configure(Level::Custom, Some(21), &mut config),
        Strength::Skill(20)
    );
    caps.options.extend([
        UciOption {
            name: "UCI_LimitStrength".into(),
            kind: "check".into(),
            ..Default::default()
        },
        UciOption {
            name: "UCI_Elo".into(),
            kind: "spin".into(),
            min: Some(1300),
            max: Some(2800),
            ..Default::default()
        },
    ]);
    let range = Range::for_engine(Some(&caps));
    assert_eq!(range.bounds(), (1300, 2800));
    assert_eq!(
        range.configure(Level::Beginner, None, &mut config),
        Strength::Elo(1300)
    );
    assert_eq!(
        range.configure(Level::Expert, None, &mut config),
        Strength::Elo(2800)
    );
    assert_eq!(
        range.configure(Level::Maximum, None, &mut config),
        Strength::Maximum
    );
}
