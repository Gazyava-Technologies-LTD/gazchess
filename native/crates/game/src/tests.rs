use crate::Game;
use shakmaty::{Board, Square};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const CASTLES: &str = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 27 35";
const LOPEZ: &str = "e2e4 e7e5 g1f3 b8c6 f1b5";

fn game(fen: &str) -> Game {
    Game::from_fen(fen).unwrap()
}

fn cells(ranks: &str) -> [char; 64] {
    let mut pieces = ['.'; 64];
    for (sq, piece) in Board::from_ascii_board_fen(ranks.as_bytes()).unwrap() {
        pieces[crate::index(sq)] = piece.char();
    }
    pieces
}

fn play(game: &mut Game, moves: &str) {
    for m in moves.split_whitespace() {
        let sq = |text: &str| crate::index(text.parse::<Square>().unwrap());
        assert!(
            game.play(sq(&m[..2]), sq(&m[2..])),
            "{m} from {}",
            game.fen()
        );
    }
}

#[test]
fn standard_coordinates_manual_moves_and_undo() {
    let mut g = Game::default();
    assert_eq!(g.fen(), START);
    assert_eq!(g.pieces()[0], 'r');
    assert_eq!(g.pieces()[60], 'K');
    assert_eq!(g.targets(52).len(), 2);
    assert!(g.targets(52).contains(&36));
    assert!(!g.play(52, 28));
    assert!(!g.play(12, 28));
    assert!(!g.play(usize::MAX, 0));
    assert!(g.set_turn(false).is_err());
    assert!(!g.undo());
    assert!(g.play(52, 36));
    assert_eq!(g.last_move(), Some((52, 36)));
    assert!(g.undo());
    assert_eq!(g.fen(), START);
    assert!(g.last_move().is_none());
}

#[test]
fn fen_preserves_rights_and_clocks_and_rejects_illegal_input() {
    for fen in [
        START,
        CASTLES,
        "7k/8/8/3pP3/8/8/8/K7 w - d6 0 43",
        "7k/8/8/8/3Pp3/8/8/K7 b - d3 0 18",
    ] {
        assert_eq!(game(fen).fen(), fen);
    }
    for fen in [
        "",
        "8/8/8/8/8/8/8/8 w - - 0 1",
        "8/8/8/8/8/8/4k3/4K3 w - - 0 1",
        "7k/8/8/8/8/8/8/K6R w - - 0 1",
        "7k/8/8/8/8/8/8/K7 w K - 0 1",
        "7k/8/8/8/8/8/8/K7 w - d6 0 1",
        "7k/8/8/8/8/8/8/K7 w - - 0 0",
        "7k/8/8/8/8/8/8/K7 w - - 0 1\nquit",
        "7k/8/8/8/8/8/8/K7 w - -",
        "7k/8/8/8/8/8/8/K7 w - - 3+3 0 1",
    ] {
        assert!(Game::from_fen(fen).is_err(), "{fen}");
    }
}

#[test]
fn impossible_material_and_damaged_frames_do_not_replace_current_game() {
    let mut g = Game::default();
    play(&mut g, LOPEZ);
    let saved = g.fen();
    for bad in [
        "8/8/8/8/8/8/8/8",
        "7k/8/8/8/8/8/8/KK6",
        "8/8/8/8/8/8/1k6/K7",
        "P6k/8/8/8/8/8/8/K7",
        "r6k/8/8/8/8/8/8/K6R",
        "7k/8/8/8/8/1P6/PPPPPPPP/K7",
        "7k/8/8/8/8/8/PPPPPPPP/KQQ5",
        "7k/8/8/8/8/8/PPPPPPPP/KB1B4",
    ] {
        assert!(g.load_screen(cells(bad), &[]).is_err(), "{bad}");
        assert_eq!(g.fen(), saved);
    }
    assert!(g.load_screen(['?'; 64], &[]).is_err());
    assert!(g.undo());
    assert!(
        g.load_screen(cells("7k/8/8/8/8/8/PPPPPPP1/KQQ5"), &[])
            .is_ok()
    );
}

#[test]
fn tracking_single_and_double_moves_then_takeback_and_reset() {
    let (mut source, mut g) = (Game::default(), Game::default());
    for moves in [
        "e2e4 c7c5",
        "g1f3",
        "d7d6 f1b5",
        "c8d7",
        "b5d7 d8d7",
        "e1g1",
    ] {
        play(&mut source, moves);
        assert!(g.sync(source.pieces()));
        assert_eq!(g.fen(), source.fen());
        assert_eq!(g.last_move(), source.last_move());
    }
    assert!(source.undo());
    assert!(g.sync(source.pieces()));
    assert_eq!(g.fen(), source.fen());
    assert!(g.sync(Game::default().pieces()));
    assert_eq!(g.fen(), START);
    assert!(!g.undo());
}

#[test]
fn opening_scan_can_recover_exact_history_and_preserve_known_positions() {
    let mut source = Game::default();
    for moves in ["", "e2e4", "c7c5"] {
        play(&mut source, moves);
        let mut g = game(CASTLES);
        assert!(!g.load_screen(source.pieces(), &[]).unwrap());
        assert_eq!(g.fen(), source.fen());
        assert_eq!(g.last_move(), source.last_move());
    }
    play(&mut source, "g1f3");
    let saved = source.fen();
    assert!(!source.load_screen(source.pieces(), &[0, 2]).unwrap());
    assert_eq!(source.fen(), saved);
    assert!(source.undo());
}

#[test]
fn highlighted_bishop_and_followup_recapture_match_acceptance_scenario() {
    let (mut source, mut g) = (Game::default(), Game::default());
    play(&mut source, LOPEZ);
    play(&mut source, "a7a6 b5c6");
    assert!(g.load_screen(source.pieces(), &[25, 18]).unwrap());
    assert!(!g.white_turn());
    assert_eq!(g.pieces()[18], 'B');
    assert!(g.fen().ends_with(" b - - 0 1"));
    play(&mut source, "d7c6");
    assert!(g.sync(source.pieces()));
    assert_eq!(
        g.fen(),
        "r1bqkbnr/1pp2ppp/p1p5/4p3/4P3/5N2/PPPP1PPP/RNBQK2R w - - 0 2"
    );
}

#[test]
fn first_legal_transition_corrects_uncertain_turn_but_respects_manual_override() {
    let (mut source, mut g) = (Game::default(), Game::default());
    play(&mut source, LOPEZ);
    assert!(g.load_screen(source.pieces(), &[]).unwrap());
    assert!(g.white_turn());
    let mut manual = g.clone();
    manual.set_turn(true).unwrap();
    play(&mut source, "a7a6");
    assert!(!manual.sync(source.pieces()));
    manual.set_turn(false).unwrap();
    assert!(manual.sync(source.pieces()));
    assert!(g.sync(source.pieces()));
    assert_eq!(g.fen(), manual.fen());
    assert_eq!(g.last_move(), Some((8, 16)));
    assert!(g.undo());
    assert!(!g.white_turn());
    assert!(!g.load_screen(g.pieces(), &[]).unwrap());
}

#[test]
fn check_overrides_turn_guess_and_manual_turn_change() {
    let mut g = Game::default();
    assert!(!g.load_screen(cells("7k/8/8/8/8/8/8/K6R"), &[6, 7]).unwrap());
    assert!(g.is_check());
    assert!(!g.white_turn());
    assert!(g.set_turn(true).is_err());
    assert!(!g.load_screen(cells("8/8/8/8/8/2k5/1q6/K7"), &[]).unwrap());
    assert!(g.white_turn());
    assert!(g.outcome().unwrap().contains("Мат"));
}

#[test]
fn double_push_requires_two_marks_and_a_legal_en_passant_capture() {
    for (ranks, marks, ep) in [
        ("7k/8/8/3pP3/8/8/8/K7", [11, 27], "d6"),
        ("7k/8/8/8/3Pp3/8/8/K7", [35, 51], "d3"),
    ] {
        let mut g = Game::default();
        assert!(!g.load_screen(cells(ranks), &marks).unwrap());
        assert_eq!(g.fen().split_whitespace().nth(3), Some(ep));
    }
    for (ranks, marks) in [
        ("7k/8/8/3pP3/8/8/8/K7", &[27][..]),
        ("7k/8/8/3pP3/8/8/8/K7", &[27, 28]),
        ("7k/8/8/3pP3/8/8/8/K7", &[11, 64]),
        ("7k/8/8/3p4/8/8/8/K7", &[11, 27]),
        ("4r2k/8/8/3pP3/8/8/8/4K3", &[11, 27]),
    ] {
        let mut g = Game::default();
        assert!(g.load_screen(cells(ranks), marks).unwrap());
        assert!(g.fen().ends_with(" - - 0 1"));
    }
}

#[test]
fn castling_is_observed_but_never_granted_on_appearance_alone() {
    let mut source = game(CASTLES);
    let mut g = Game::default();
    g.load_screen(source.pieces(), &[]).unwrap();
    assert!(!g.targets(60).contains(&62));
    assert!(!g.play(60, 62));
    assert!(source.targets(60).contains(&62));
    assert!(!source.targets(60).contains(&63));
    play(&mut source, "e1g1 e8c8");
    let mut known = game(CASTLES);
    assert!(known.sync(source.pieces()));
    assert_eq!(known.fen(), source.fen());
    assert_eq!(known.last_move(), Some((4, 2)));
    let mut denied = game(&CASTLES.replace("KQkq", "-"));
    assert!(!denied.sync(source.pieces()));
    assert!(g.sync(source.pieces()));
    assert!(g.undo());
    assert_eq!(g.last_move(), Some((60, 62)));
    assert!(g.fen().ends_with(" b - - 1 1"));
}

#[test]
fn a_rook_that_moved_and_came_back_can_no_longer_castle() {
    let mut g = Game::default();
    let mut source = game(CASTLES);
    g.load_screen(source.pieces(), &[]).unwrap();
    for m in ["h1h2", "h8h7", "h2h1", "h7h8"] {
        play(&mut source, m);
        assert!(g.sync(source.pieces()));
    }
    let mut forged = game(CASTLES);
    play(&mut forged, "e1g1");
    assert!(!g.sync(forged.pieces()));
}

#[test]
fn skipped_frame_between_capture_and_recapture_or_en_passant() {
    for (fen, moves) in [
        ("8/3p4/4k3/4P3/8/1B6/8/K7 b - - 0 42", "d7d5 e5d6"),
        ("7k/8/2p5/3p4/4P3/8/8/K7 w - - 0 21", "e4d5 c6d5"),
    ] {
        let mut source = game(fen);
        let mut g = source.clone();
        play(&mut source, moves);
        assert!(g.sync(source.pieces()));
        assert_eq!(g.fen(), source.fen());
        assert!(g.undo() && g.undo());
        assert_eq!(g.fen(), fen);
    }
}

#[test]
fn manual_auto_queen_and_observed_underpromotions() {
    let mut source = game("1r5k/P7/6p1/8/8/8/8/7K w - - 13 54");
    let start = source.clone();
    assert_eq!(source.targets(8).len(), 2);
    play(&mut source, "a7b8 h8h7");
    assert_eq!(source.pieces()[1], 'Q');
    for role in ['N', 'B', 'R', 'Q'] {
        let mut g = start.clone();
        let mut frame = source.pieces();
        frame[1] = role;
        assert!(g.sync(frame));
        assert_eq!(g.pieces(), frame);
        assert!(g.undo());
        assert_eq!(g.pieces()[1], role);
    }
}

#[test]
fn noisy_frames_preserve_en_passant_and_history() {
    let fen = "7k/3p4/8/4P3/8/8/8/K7 b - - 0 42";
    let mut g = game(fen);
    play(&mut g, "d7d5");
    let saved = g.fen();
    for ch in ['?', '.', 'Q'] {
        let mut bad = g.pieces();
        bad[28] = ch;
        assert!(!g.sync(bad));
        assert_eq!(g.fen(), saved);
    }
    assert!(g.sync(game(fen).pieces()));
    assert_eq!(g.fen(), fen);
}

#[test]
fn legal_returns_to_initial_layout_preserve_threefold_repetition() {
    let (mut g, mut source) = (Game::default(), Game::default());
    for _ in 0..2 {
        for m in ["g1f3", "g8f6", "f3g1", "f6g8"] {
            play(&mut source, m);
            assert!(g.sync(source.pieces()));
            assert_eq!(g.fen(), source.fen());
        }
    }
    assert!(g.outcome().unwrap().contains("повторение"));
    assert!(g.undo());
    assert!(g.outcome().is_none());
}

#[test]
fn trainer_delivers_mate_and_does_not_play_past_draws() {
    let mut g = Game::default();
    play(&mut g, "f2f3 e7e5 g2g4");
    assert!(g.bot_move());
    assert_eq!(g.last_move(), Some((3, 39)));
    assert!(g.outcome().unwrap().contains("чёрные"));
    assert!(!g.bot_move());
    for (fen, kind) in [
        ("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", "Пат"),
        ("7k/8/8/8/8/8/8/K7 w - - 0 1", "Недостаточно"),
        ("7k/8/8/8/8/8/8/KR6 w - - 100 63", "50"),
    ] {
        let mut finished = game(fen);
        assert!(finished.outcome().unwrap().contains(kind));
        assert!(!finished.bot_move());
    }
}
#[test]
fn observed_snapshots_do_not_infer_missing_moves() {
    let mut game = Game::default();
    let mut later = game.clone();
    later.record_notation("e4").unwrap();
    let single = later.pieces();
    later.record_notation("e5").unwrap();
    assert_eq!(game.observe(later.pieces(), &[], false), None);
    assert_eq!(game.fen(), Game::default().fen());
    assert!(game.observe(later.pieces(), &[], true).is_some());
    assert!(!game.undo());
    let mut game = Game::default();
    assert_eq!(game.observe(single, &[], false), Some(false));
    assert!(game.undo());
}

#[test]
fn promotion_is_deferred_and_supports_all_four_choices_for_either_side() {
    for (fen, from, to, upper) in [
        ("7k/P7/8/8/8/8/8/7K w - - 0 1", 8, 0, true),
        ("7k/8/8/8/8/8/p7/7K b - - 0 1", 48, 56, false),
    ] {
        let mut game = Game::from_fen(fen).unwrap();
        assert!(game.needs_promotion(from, to));
        assert!(!game.needs_promotion(from, to + 1));
        assert!(!game.promote(from, to, 'k'));
        assert!(!game.promote(from, to + 1, 'n'));
        assert_eq!(game.fen(), fen);
        for p in ['q', 'r', 'b', 'n'] {
            assert!(game.promote(from, to, p));
            assert_eq!(
                game.pieces()[to],
                if upper { p.to_ascii_uppercase() } else { p }
            );
            assert!(game.uci_line()[0].ends_with(p));
            assert!(game.undo());
            assert_eq!(game.fen(), fen);
        }
    }
}

#[test]
fn clock_material_and_standard_castling_notation() {
    let mut game = Game::from_fen("4k3/8/8/8/8/8/8/R3K2R w KQ - 0 1").unwrap();
    assert!(game.insufficient_material(false));
    assert!(!game.insufficient_material(true));
    assert!(game.play(60, 62));
    assert_eq!(game.uci_line(), ["e1g1"]);
}

#[test]
fn stalemate_fifty_moves_and_mate_take_their_correct_results() {
    let stale = Game::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
    assert!(stale.outcome().is_some() && !stale.is_check());
    assert!(stale.to_pgn().trim_end().ends_with("1/2-1/2"));
    let mut draw = Game::from_fen("7k/8/6K1/8/8/8/8/1Q6 w - - 99 70").unwrap();
    let mut mate = draw.clone();
    draw.record_notation("b1b2").unwrap();
    assert!(draw.is_check() && !draw.is_checkmate());
    assert!(draw.to_pgn().trim_end().ends_with("1/2-1/2"));
    assert!(draw.record_notation("h8g8").is_none());
    mate.record_notation("b1b8").unwrap();
    assert!(mate.is_checkmate());
    assert!(mate.to_pgn().trim_end().ends_with("1-0"));
    assert!(mate.undo());
    assert!(mate.outcome().is_none());
}

#[test]
fn archived_games_can_pass_a_claim_but_stop_on_automatic_draw() {
    let mut game = Game::default();
    for _ in 0..4 {
        for san in ["Nf3", "Nf6", "Ng1", "Ng8"] {
            game.record_pgn(san).unwrap();
        }
    }
    assert!(game.record_pgn("e4").is_none());
    let mut game = Game::from_fen("7k/8/6K1/8/8/8/8/1Q6 w - - 100 70").unwrap();
    assert!(game.record_notation("Qb2").is_none());
    assert!(game.record_pgn("Qb2").is_some());
}

#[test]
fn archive_preserves_the_original_double_push_square() {
    let mut game = Game::default();
    game.record_pgn("e4").unwrap();
    assert!(game.pgn_fen().contains(" e3 "));
    assert!(!game.fen().contains(" e3 "));
}
#[test]
fn live_observation_continues_past_fifty_moves_until_seventy_five() {
    let mut live = game("7k/8/8/8/8/8/8/KR6 w - - 100 51");
    let mut archive = live.clone();
    assert!(live.outcome().is_some());
    archive.record_pgn("b1b2").unwrap();
    assert_eq!(live.observe(archive.pieces(), &[], false), Some(false));
    assert_eq!(live.fen(), archive.fen());

    let mut live = game("7k/8/8/8/8/8/8/KR6 w - - 149 75");
    let mut archive = live.clone();
    archive.record_pgn("b1b2").unwrap();
    assert!(live.sync(archive.pieces()));
    assert!(live.automatic_draw());
    let mut next = Game::from_fen(&archive.fen().replace(" 150 ", " 0 ")).unwrap();
    next.record_pgn("h8g8").unwrap();
    assert_eq!(live.observe(next.pieces(), &[], false), None);
    assert!(!live.sync(next.pieces()));
    assert_eq!(live.fen(), archive.fen());
}

#[test]
fn live_observation_continues_past_threefold_and_stops_at_fivefold() {
    let mut live = Game::default();
    let mut archive = live.clone();
    for cycle in 0..4 {
        for uci in ["g1f3", "g8f6", "f3g1", "f6g8"] {
            archive.record_pgn(uci).unwrap();
            assert_eq!(live.observe(archive.pieces(), &[], false), Some(false));
            assert_eq!(live.fen(), archive.fen());
        }
        assert_eq!(live.automatic_draw(), cycle == 3);
    }

    let mut next = Game::default();
    next.record_pgn("e2e4").unwrap();
    assert_eq!(live.observe(next.pieces(), &[], false), None);
    assert!(!live.sync(next.pieces()));
    assert_eq!(live.plies(), 16);
}

#[test]
fn skipped_frame_does_not_guess_a_captured_promotion() {
    let fen = "1r5k/P7/8/8/8/8/8/K7 w - - 0 1";
    let mut live = game(fen);
    let mut target = live.clone();
    target.record_pgn("a7a8q").unwrap();
    target.record_pgn("b8a8").unwrap();
    assert!(!live.sync(target.pieces()));
    assert_eq!(live.fen(), fen);
    assert_eq!(live.plies(), 0);
}

#[test]
fn screen_castle_exports_a_replayable_pgn_with_only_the_proven_right() {
    let root = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1";
    let mut source = game(root);
    let mut live = Game::default();
    live.load_screen(source.pieces(), &[]).unwrap();
    assert_eq!(live.fen(), root.replace("KQkq", "-"));
    play(&mut source, "e1g1");
    assert!(live.sync(source.pieces()));

    let pgn = live.to_pgn();
    let (headers, moves) = pgn.split_once("\n\n").unwrap();
    let fen = headers
        .lines()
        .find_map(|line| line.strip_prefix("[FEN \""))
        .unwrap()
        .strip_suffix("\"]")
        .unwrap();
    assert_eq!(fen, root.replace("KQkq", "K"));
    let mut imported = game(fen);
    let mut tokens = moves.split_whitespace();
    assert_eq!(tokens.next(), Some("1."));
    let san = tokens.next().unwrap();
    assert_eq!(san, "O-O");
    imported.record_pgn(san).unwrap();
    assert_eq!(tokens.next(), Some("*"));
    assert_eq!(imported.pgn_fen(), live.pgn_fen());
}

#[test]
fn line_identity_includes_both_root_counters() {
    let root = Game::default();
    for counters in ["99 1", "0 70", "99 70"] {
        let other = game(&root.fen().replace("0 1", counters));
        assert!(!root.same_line_through(&other, 0), "{counters}");
    }
}
