use super::*;
use gazchess_engine::{Analysis, Line};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn profile() -> Profile {
    Profile {
        id: "stockfish".into(),
        name: "Stockfish 19".into(),
        version: "19".into(),
        digest: None,
        weights: None,
        profile: "balanced".into(),
        ms: 100,
        depth: None,
        threads: 1,
        hash_mb: 64,
        multipv: 1,
    }
}

fn game(moves: &str) -> Game {
    let mut game = Game::default();
    for token in moves.split_ascii_whitespace() {
        game.record_notation(token).unwrap();
    }
    game
}

fn sample(r: &Report, score: &str, pv: &str) -> Sample {
    Sample::read(&r.cursor, &reply(score, pv), r.data.limit()).unwrap()
}

fn reply(score: &str, pv: &str) -> Analysis {
    let moves: Vec<_> = pv.split_ascii_whitespace().map(str::to_owned).collect();
    Analysis {
        id: 1,
        done: true,
        best: moves[0].clone(),
        score: score.into(),
        lines: vec![Line {
            number: 1,
            depth: 14,
            score: score.into(),
            moves,
        }],
        depth: 14,
        wdl: [300, 500, 200],
        has_wdl: true,
        ..Default::default()
    }
}
fn push(r: &mut Report, score: &str, pv: &str) {
    let point = sample(r, score, pv);
    r.append(point).unwrap();
}

#[test]
fn report_uses_white_graph_and_mover_loss_and_only_verified_puzzles() {
    let g = game("f3 e5 g4 Qh4#");
    let nodes = vec![0, 5, 7, 9, 10];
    let mut r = Report::new(&g, nodes.clone(), profile()).unwrap();
    push(&mut r, "0,00", "e2e4 e7e5 g1f3 b8c6 f1c4 g8f6");
    push(&mut r, "−0,80", "d7d5 d2d4");
    push(&mut r, "+0,40", "g1h3 d7d5");
    push(&mut r, "−M1", "d8h4");
    r.append(Sample::terminal(&g, true).unwrap()).unwrap();
    assert!(r.data.complete());
    assert_eq!(r.rows[0].grade.unwrap().kind, Category::Mistake);
    assert_eq!(r.rows[1].grade.unwrap().kind, Category::Mistake);
    assert_eq!(r.rows[2].grade.unwrap().kind, Category::Blunder);
    assert_eq!(r.rows[3].grade.unwrap().kind, Category::Best);
    assert_eq!(r.stats[0].evaluated, 2);
    assert_eq!(r.stats[1].evaluated, 2);
    for side in &r.stats {
        assert_eq!(side.counts.iter().sum::<usize>(), side.evaluated);
    }
    let (id, fen, solution) = r.puzzle(0).unwrap();
    assert_eq!(id, 0);
    assert_eq!(fen, Game::default().fen());
    assert_eq!(solution, ["e2e4", "e7e5", "g1f3", "b8c6", "f1c4"]);
    assert_eq!(r.puzzle(1).unwrap().2, ["d7d5"]);
    assert!(r.puzzle(3).is_none());
    let mut legacy = serde_json::to_value(&r.data).unwrap();
    legacy.as_object_mut().unwrap().remove("checkpoint_run");
    let json = legacy.to_string();
    assert_eq!(saved_nodes(&json), Some(nodes.clone()));
    let mut review = Review::default();
    assert!(review.restore(&g, &nodes, &json));
    assert!(review.available());
    assert!(!review.busy());
    assert!(!review.resumable(&g, &nodes, &profile()));
    assert_eq!(review.point(0).unwrap().category, None);
    let point = review.point(2).unwrap();
    assert_eq!(point.score, "+0,40");
    assert_eq!(point.category, Some("review.mistake"));
    assert!(point.mistake && !point.mate);
    assert!(review.point(3).unwrap().mate);
    assert_eq!(review.point(4).unwrap().score, "−M0");
    assert!(review.point(5).is_none());
    assert!(review.matches(&nodes));
    review.select(9);
    assert_eq!(review.selected, 2);
}

#[test]
fn corrupted_or_reassigned_reports_cannot_replace_the_last_valid_one() {
    let g = game("e4 e5");
    let nodes = vec![0, 2, 3];
    let mut r = Report::new(&g, nodes.clone(), profile()).unwrap();
    push(&mut r, "+0,30", "e2e4 e7e5");
    push(&mut r, "+0,24", "e7e5 g1f3");
    let mut review = Review::default();
    let valid = serde_json::to_string(&r.data).unwrap();
    assert!(review.restore(&g, &nodes, &valid));
    assert!(review.resumable(&g, &nodes, &profile()));
    assert!(!review.resumable(
        &g,
        &nodes,
        &Profile {
            ms: 101,
            ..profile()
        }
    ));
    assert!(!review.resumable(
        &g,
        &nodes,
        &Profile {
            version: "20".into(),
            ..profile()
        }
    ));
    assert!(!review.restore(&g, &[0, 4, 5], &valid));
    assert!(!review.restore(&game("e4 c5"), &nodes, &valid));
    assert!(!review.restore(&g, &nodes, "{"));
    for (pointer, value) in [
        ("/method", json!(0)),
        ("/samples/0/best", json!("a1h8")),
        ("/samples/1/lines/0/moves/1", json!("f1b1")),
        ("/samples/1/score", Value::Null),
        ("/samples/1/lines/0/number", json!(0)),
        ("/samples/0/wdl", json!([999, 4, 0])),
        ("/profile/multipv", json!(0)),
        ("/nodes/1", json!(0)),
        ("/played/1", json!("b7b6")),
    ] {
        let mut bad = serde_json::to_value(&r.data).unwrap();
        *bad.pointer_mut(pointer).unwrap() = value;
        assert!(!review.restore(&g, &nodes, &bad.to_string()), "{pointer}");
        assert_eq!(review.point(1).unwrap().score, "+0,24");
    }
    assert!(saved_nodes(r#"{"method":1,"nodes":[0,1,1]}"#).is_none());
    assert!(Report::new(&g, vec![0, 1], profile()).is_none());
}

#[test]
fn missing_scores_stay_gaps_and_unrelated_pvs_are_never_used() {
    let mut r = Report::new(&game("d4"), vec![0, 1], profile()).unwrap();
    let answer = Analysis {
        done: true,
        best: "e2e4".into(),
        lines: vec![Line {
            number: 1,
            depth: 2,
            score: "+0,50".into(),
            moves: vec!["c2c4".into()],
        }],
        wdl: [700, 250, 50],
        has_wdl: true,
        ..Default::default()
    };
    let s = Sample::read(&r.cursor, &answer, 8).unwrap();
    assert!(s.score.is_none() && s.wdl.is_none());
    r.append(s).unwrap();
    push(&mut r, "−0,40", "d7d5");
    assert_eq!(r.stats[0].accuracy(), None);
    assert!(r.rows[0].grade.is_none());
    assert!(r.puzzle(0).is_none());
    let mut review = Review::default();
    review.replace(r);
    assert!(review.point(0).is_none());
    assert!(review.point(1).unwrap().category.is_none());
}

#[test]
fn multipv_and_castling_survive_partial_roundtrip_with_separate_scores() {
    let mut g = Game::from_fen("r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 17").unwrap();
    g.record_notation("O-O").unwrap();
    g.record_notation("O-O-O").unwrap();
    let mut report = Report::new(
        &g,
        vec![0, 12, 41],
        Profile {
            multipv: 2,
            ..profile()
        },
    )
    .unwrap();
    let answer = Analysis {
        done: true,
        best: "e8h8".into(),
        depth: 8,
        lines: vec![
            Line {
                number: 1,
                depth: 8,
                score: "−0,01".into(),
                moves: vec!["e8h8".into(), "e1a1".into()],
            },
            Line {
                number: 2,
                depth: 7,
                score: "+0,02".into(),
                moves: vec!["e8a8".into(), "e1h1".into()],
            },
        ],
        ..Default::default()
    };
    let first = Sample::read(&report.cursor, &answer, 32).unwrap();
    assert_eq!(first.best, "e8g8");
    assert_eq!(first.lines[0].moves, ["e8g8", "e1c1"]);
    assert_eq!(first.lines[1].moves, ["e8c8", "e1g1"]);
    assert_eq!(first.lines[1].score, Some(Score::Cp(2)));
    assert_eq!(first.score, Some(Score::Cp(-1)));
    assert_eq!(first.wdl, None);
    report.append(first.clone()).unwrap();
    let json = serde_json::to_string(&report.data).unwrap();
    let mut reopened = Report::decode(&g, &[0, 12, 41], &json).unwrap();
    assert_eq!(reopened.data.samples, vec![first]);
    push(&mut reopened, "−0,02", "e1c1");
    assert_eq!(reopened.rows[0].san, "O-O");
    assert_eq!(reopened.rows[0].grade.unwrap().kind, Category::Best);
    assert_eq!(reopened.cursor.fen(), g.fen());
}

#[test]
fn forced_black_move_from_fen_and_terminal_draw() {
    let mut g = Game::from_fen("7k/8/5K2/8/8/8/8/7R b - - 0 31").unwrap();
    g.record_notation("Kg8").unwrap();
    let mut r = Report::new(&g, vec![0, 2], profile()).unwrap();
    push(&mut r, "+M3", "h8g8");
    push(&mut r, "+M2", "h1h2");
    assert!(r.rows[0].forced && !r.rows[0].white);
    assert_eq!(r.stats[1].accuracy(), Some(10000));
    let g = Game::from_fen("7k/8/8/8/8/8/8/K7 b - - 0 31").unwrap();
    assert_eq!(
        Sample::terminal(&g, true).unwrap().score,
        Some(Score::Cp(0))
    );
}

#[test]
#[ignore = "requires provisioned local Stockfish"]
fn interrupted_stockfish_review_can_resume_offline_after_reopening_and_resets_on_new_budget() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/engine/runtime")
        .join(format!("stockfish{}", std::env::consts::EXE_SUFFIX));
    let config = Config {
        path: Some(path),
        ..Default::default()
    };
    let g = game("e4 e5 Nf3 Nc6");
    let nodes = vec![0, 1, 5, 6, 9];
    let mut review = Review::default();
    assert!(review.begin(&g, nodes.clone(), profile(), config.clone()));
    let start = Instant::now();
    while review.report.as_ref().unwrap().rows.is_empty() {
        review.poll();
        assert!(review.busy() && start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    review.cancel();
    assert!(!review.busy());
    let (saved, final_checkpoint) = review.take_saved(Instant::now()).unwrap();
    assert!(final_checkpoint);
    let json = serde_json::to_string(&saved).unwrap();
    assert!(review.take_saved(Instant::now()).is_none());
    assert!(!json.contains("runtime"));
    let first = review.report.unwrap().data.samples;
    assert_eq!(first.len(), 2);
    let mut reopened = Review::default();
    assert!(reopened.restore(&g, &nodes, &json));
    assert!(reopened.begin(&g, nodes.clone(), profile(), config.clone()));
    assert_eq!(reopened.report.as_ref().unwrap().data.samples, first);
    while reopened.busy() {
        reopened.poll();
        assert!(start.elapsed() < Duration::from_secs(45));
        std::thread::sleep(Duration::from_millis(5));
    }
    let report = reopened.report.as_ref().unwrap();
    assert!(report.data.complete());
    assert_eq!(report.rows.len(), 4);
    assert_eq!(report.data.samples[..2], first);
    assert!(reopened.take_saved(Instant::now()).is_some());
    assert!(reopened.restore(&g, &nodes, &json));
    assert!(reopened.begin(
        &g,
        nodes,
        Profile {
            ms: 200,
            ..profile()
        },
        config
    ));
    assert!(reopened.report.as_ref().unwrap().data.samples.is_empty());
    reopened.cancel();
}
#[test]
fn review_continues_through_unclaimed_draws() {
    for pgn in [
        "1.Nf3 Nf6 2.Ng1 Ng8 3.Nf3 Nf6 4.Ng1 Ng8 5.e4 *",
        "[SetUp \"1\"]\n[FEN \"r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 99 51\"]\n\n51.Rh2 Rh7 52.Rh3 *",
    ] {
        let doc = gazchess_pgn::parse(pgn).unwrap();
        let nodes = doc.mainline();
        let game = doc.game(*nodes.last().unwrap()).unwrap();
        let mut review = Review::default();
        review.replace(Report::new(&game, nodes, profile()).unwrap());
        for token in game.uci_line() {
            assert!(review.report.as_ref().unwrap().terminal().is_none());
            assert!(review.accept(&reply("+0,20", &token)));
        }
        let report = review.report.as_mut().unwrap();
        let end = if let Some(draw) = report.terminal() {
            draw
        } else {
            let position = sample::chess(&game).unwrap();
            let token = shakmaty::uci::UciMove::from_move(
                shakmaty::Position::legal_moves(&position)[0],
                shakmaty::CastlingMode::Standard,
            );
            sample(report, "+0,20", &token.to_string())
        };
        report.append(end).unwrap();
        assert!(report.data.complete());
        assert_eq!(report.rows.len(), game.plies());
        assert_eq!(report.cursor.fen(), game.fen());
    }
}

#[test]
fn review_checkpoints_one_row_and_resumes_after_cancel() {
    use crate::library::wait_for_event;
    use gazchess_library::{Event, Filter, Library, Request, Source};
    use shakmaty::{CastlingMode, Position, uci::UciMove};

    let game = (0..100)
        .find_map(|seed| {
            let mut rng = fastrand::Rng::with_seed(seed);
            let mut game = Game::default();
            for _ in 0..320 {
                let position = sample::chess(&game)?;
                let moves = position.legal_moves();
                if moves.is_empty() {
                    return None;
                }
                let token =
                    UciMove::from_move(moves[rng.usize(..moves.len())], CastlingMode::Standard);
                game.record_pgn(&token.to_string())?;
            }
            Some(game)
        })
        .unwrap();
    let doc = gazchess_pgn::Document::from_game(&game, None);
    let nodes = doc.mainline();
    let hash = doc.fingerprint();
    let dir = tempfile::tempdir().unwrap();
    let db = Library::open(dir.path().into());
    wait_for_event(&db, 0).unwrap();
    let Event::Saved(id) = wait_for_event(
        &db,
        db.send(Request::Save {
            id: None,
            source: Source::Analysis,
            doc,
        }),
    )
    .unwrap() else {
        panic!()
    };
    wait_for_event(
        &db,
        db.send(Request::SaveReport {
            id,
            fingerprint: hash.clone(),
            report: r#"{"legacy":true}"#.into(),
        }),
    )
    .unwrap();

    let mut review = Review::default();
    review.replace(Report::new(&game, nodes.clone(), profile()).unwrap());
    review.engine = Some(Engine::new());
    let started = Instant::now();
    let mut writes = 0;
    let submit = |db: &Library, saved: Saved| {
        let job = db.save_checkpoint(id, hash.clone(), saved.checkpoint_run.clone(), move || {
            serde_json::to_string(&saved)
        });
        assert!(matches!(wait_for_event(db, job).unwrap(), Event::Changed));
    };
    for (i, token) in game.uci_line().iter().take(300).enumerate() {
        assert!(review.accept(&reply("+0,20", token)));
        if let Some((saved, false)) =
            review.take_saved(started + Duration::from_millis(i as u64 * 700))
        {
            submit(&db, saved);
            writes += 1;
        }
    }
    assert!((2..15).contains(&writes), "checkpoint writes: {writes}");
    review.cancel();
    let (saved, final_checkpoint) = review.take_saved(Instant::now()).unwrap();
    assert!(final_checkpoint);
    submit(&db, saved);
    drop(db);

    let db = Library::open(dir.path().into());
    wait_for_event(&db, 0).unwrap();
    let Event::Listed(page) =
        wait_for_event(&db, db.send(Request::List(Filter::default()))).unwrap()
    else {
        panic!()
    };
    assert_eq!(page.games[0].reports, 2);
    let Event::Report(_, Some(saved)) = wait_for_event(&db, db.send(Request::Report(id))).unwrap()
    else {
        panic!()
    };
    let mut reopened = Review::default();
    assert!(reopened.restore(&game, &nodes, &saved));
    assert!(reopened.resumable(&game, &nodes, &profile()));
    assert_eq!(reopened.report.as_ref().unwrap().data.samples.len(), 300);
    assert_eq!(
        reopened.report.as_ref().unwrap().cursor.fen(),
        game.at_ply(300).unwrap().fen()
    );
    assert!(reopened.accept(&reply("+0,20", &game.uci_line()[300])));
    reopened.engine = Some(Engine::new());
    reopened.cancel();
    submit(&db, reopened.take_saved(Instant::now()).unwrap().0);
    let Event::Listed(page) =
        wait_for_event(&db, db.send(Request::List(Filter::default()))).unwrap()
    else {
        panic!()
    };
    assert_eq!(page.games[0].reports, 2);
}
