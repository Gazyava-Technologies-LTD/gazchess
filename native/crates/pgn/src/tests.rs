use super::*;
use Error::*;
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
};

fn round_trip(text: &str) -> Document {
    let doc = parse(text).unwrap();
    doc.validate().unwrap();
    let raw = serde_json::to_string(&doc).unwrap();
    let store: Document = serde_json::from_str(&raw).unwrap();
    assert_eq!(doc, store);
    let pgn = store.to_pgn();
    let imported = parse(&pgn).unwrap();
    imported.validate().unwrap();
    assert_eq!(doc, imported, "{pgn}");
    assert_eq!(pgn, imported.to_pgn());
    assert_eq!(doc.fingerprint(), imported.fingerprint());
    doc
}

#[test]
fn roster_escaping_nested_variations_and_comments_survive_exchange() {
    let doc = round_trip(
        r#"[Event "♞·Studio"]
[White "Žanna \"Q\""]
[Black "Стас \\ Ліс"]
[Date "2026.??.??"]
[TimeControl "180+2"]
[ECO "C42"]
[X_Study "A"]
[Result "1-0"]

{Початок} 1. {before} e4! {Привіт 👑} {[%clk 0:02:59.1]}
(1.d4 d5 (1... {Новая линия} Nf6!? $22 {𐍈}) 2.c4)
(1.c4 e5) e5 ;answer
2.Nf3 Nc6 1-0 {после}"#,
    );
    assert_eq!(doc.tags["White"], "Žanna \"Q\"");
    assert_eq!(doc.tags["Black"], "Стас \\ Ліс");
    assert_eq!(doc.tags["X_Study"], "A");
    assert_eq!(doc.nodes[0].before, ["Початок"]);
    assert_eq!(doc.nodes[0].after, ["после"]);
    assert_eq!(doc.nodes[1].before, ["before"]);
    assert_eq!(doc.nodes[1].clock(), Some("0:02:59.1"));
    assert_eq!(doc.nodes[1].nags, [1]);
    assert_eq!(doc.nodes[0].children, [1, 2, 6]);
    assert_eq!(doc.nodes[4].before, ["Новая линия"]);
    assert_eq!(doc.nodes[4].nags, [5, 22]);
    assert_eq!(doc.nodes[4].after, ["𐍈"]);
    assert_eq!(doc.nodes[8].after, ["answer"]);
    assert_eq!(doc.mainline(), [0, 1, 8, 9, 10]);
    assert_eq!(doc.game(4).unwrap().uci_line(), ["d2d4", "g8f6"]);
    assert_eq!(doc.line(5), [0, 2, 3, 5]);
}

#[test]
fn fen_black_start_castling_en_passant_underpromotion_and_mate() {
    let castle = round_trip(
        "[FEN \"r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 17 42\"]\n\n42... 0-0 (42... O-O-O) 43. O-O-O *",
    );
    assert_eq!(castle.tags["SetUp"], "1");
    assert_eq!(castle.game(3).unwrap().uci_line(), ["e8g8", "e1c1"]);
    assert!(castle.to_pgn().contains("42... O-O"));
    let from_game = Document::from_game(&castle.game(3).unwrap(), Some("1-0"));
    assert_eq!(from_game.nodes[1].san, "O-O");
    assert_eq!(parse(&from_game.to_pgn()).unwrap(), from_game);
    let knight =
        round_trip("[SetUp \"1\"]\n[FEN \"4k3/P7/8/8/8/8/8/4K3 w - - 0 1\"]\n\n1.a8=N 1/2-1/2");
    assert_eq!(knight.nodes[1].uci, "a7a8n");
    let ep = round_trip("[FEN \"4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 11\"]\n11.exd6 *");
    assert_eq!(ep.nodes[1].uci, "e5d6");
    let mut game = Game::default();
    game.record_pgn("e4").unwrap();
    let fresh = Game::from_fen(&game.pgn_fen()).unwrap();
    let from_game = Document::from_game(&fresh, None);
    assert_eq!(from_game.root_fen, game.pgn_fen());
    round_trip(&from_game.to_pgn());
    round_trip("1.f3 e5 2.g4 Qh4# 0-1");
    round_trip("1.e4 {🛡\n{ start} e5 ;and } end\n *");
    round_trip("*");
}

#[test]
fn optional_draw_is_not_an_automatic_termination() {
    let d = round_trip("1.Nf3 Nf6 2.Ng1 Ng8 3.Nf3 Nf6 4.Ng1 Ng8 5.e4 *");
    assert_eq!(d.game(9).unwrap().plies(), 9);
    assert!(
        parse(
            "1.Nf3 Nf6 2.Ng1 Ng8 3.Nf3 Nf6 4.Ng1 Ng8 5.Nf3 Nf6 6.Ng1 Ng8 7.Nf3 Nf6 8.Ng1 Ng8 9.e4 *"
        )
        .is_err()
    );
}

#[test]
fn mandatory_draws_cannot_be_saved_as_wins() {
    let fivefold =
        "1.Nf3 Nf6 2.Ng1 Ng8 3.Nf3 Nf6 4.Ng1 Ng8 5.Nf3 Nf6 6.Ng1 Ng8 7.Nf3 Nf6 8.Ng1 Ng8";
    round_trip(&format!("{fivefold} 1/2-1/2"));
    assert!(parse(&format!("{fivefold} 1-0")).is_err());
    let draw = "[FEN \"4k3/8/8/8/8/8/8/4R1K1 b - - 150 76\"]";
    assert!(parse(&format!("{draw}\n\n0-1")).is_err());
    round_trip(&format!("{draw}\n\n1/2-1/2"));
    let even = Document::default();
    assert_eq!(parse(&even.to_pgn()).unwrap(), even);
}

#[test]
fn comments_and_results_are_not_game_boundaries_inside_a_comment() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.pgn");
    let raw = "1.e4 {Study\n\n[Event \"other\"]\n1-0}\n\n1...e5 *";
    fs::write(&path, raw).unwrap();
    let mut list = vec![];
    scan(&path, &AtomicBool::new(false), |_, d| list.push(d)).unwrap();
    assert_eq!(list, [parse(raw)]);
}

#[test]
fn scan_handles_inline_tags_and_quoted_result_markers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inline.pgn");
    let first = r#"[White "W ] \" *"] [Black "Г"] 1. e4 e5 *"#;
    let second = r#"[White "B"] 1. d4 d5 *"#;
    let third = r#"[Event "1-0"] 1. c4 *"#;
    fs::write(&path, format!("{first}\n{second} {third}")).unwrap();
    let mut rows = Vec::new();
    scan(&path, &AtomicBool::new(false), |_, d| rows.push(d)).unwrap();
    assert_eq!(rows, [first, second, third].map(parse));
    assert!(rows.iter().all(Result::is_ok));
}

#[test]
fn editing_branches_preserves_siblings_and_distinguishes_transpositions() {
    let mut doc = parse("1.Nf3 d5 2.g3 1-0").unwrap();
    let id = doc.append(0, "g2g3").unwrap();
    assert_eq!(doc.append(0, "g2g3").unwrap(), id);
    let black = doc.append(id, "d7d5").unwrap();
    let tip = doc.append(black, "g1f3").unwrap();
    assert_ne!(tip, 3);
    assert_eq!(
        doc.game(3).unwrap().pieces(),
        doc.game(tip).unwrap().pieces()
    );
    assert_eq!(doc.result, "1-0");
    let original = doc.fingerprint();
    doc.nodes[id as usize]
        .after
        .push("Only on the branch".into());
    assert_ne!(doc.fingerprint(), original);
    assert!(doc.nodes[1].after.is_empty());
    let original = doc.fingerprint();
    doc.nodes[id as usize].nags.push(6);
    assert_ne!(doc.fingerprint(), original);
    doc.promote(tip).unwrap();
    assert_eq!(doc.mainline(), [0, id, black, tip]);
    assert_eq!(doc.result, "*");
    assert_eq!(doc.line(3), [0, 1, 2, 3]);
    doc.validate().unwrap();
    assert_eq!(
        parse(&doc.to_pgn()).unwrap().fingerprint(),
        doc.fingerprint()
    );
    let before = doc.clone();
    assert!(doc.append(0, "e2e5").is_err());
    assert!(doc.promote(999).is_err());
    assert_eq!(doc, before);
}

#[test]
fn corrupted_storage_cannot_form_cycles_or_change_san() {
    let original = parse("1.e4 e5 *").unwrap();
    let mut doc = original.clone();
    doc.nodes[1].parent = Some(2);
    assert!(doc.line(1).is_empty());
    assert!(doc.validate().is_err());
    let mut doc = original.clone();
    doc.nodes[2].children.push(1);
    assert!(doc.mainline().is_empty());
    assert!(doc.validate().is_err());
    let mut doc = original.clone();
    doc.nodes[0].children.clear();
    assert!(doc.validate().is_err());
    let mut doc = original.clone();
    doc.nodes[1].san = "e3".into();
    assert!(doc.validate().is_err());
    let mut doc = original;
    doc.tags
        .insert("White".into(), "X\n[Event \"Injected\"]".into());
    assert!(doc.validate().is_err());
}

#[test]
fn malformed_moves_tags_variations_numbers_and_outcomes_are_errors() {
    for text in [
        "",
        "??? *",
        "1. e5 *",
        "1.e4 ?! XYZ *",
        "1. e4 e5 3. Nf3 *",
        "1. 1. e4 *",
        "1... e4 *",
        "1. e4 2. *",
        "1.e4 () e5 *",
        "1.e4 ) *",
        "1.e4 (1.d4 *",
        "1.e4 {open *",
        "1.e4 e5 1-0 0-1",
        "1. e4 (1. d4 e6 (1... Nf3)) *",
        "[FEN \"empty\"]\n\n*",
        "[Result \"1-0\"]\n\n1. e4 0-1",
        "1. e4 *\n\n1. d4 *",
        "1. f3 e5 2. g4 Qh4# 1-0",
        "1.e4+ *",
        "1.e4 $256 *",
        "[White \"A\"]\n[White \"B\"]\n\n*",
        "[SetUp \"1\"]\n\n*",
        "[Variant \"Crazyhouse\"]\n\n*",
    ] {
        assert!(parse(text).is_err(), "accepted {text}");
    }
    assert!(matches!(parse("1.e4 (1.d4 Nf3) *"),Err(Illegal{ply:2,san}) if san=="Nf3"));
    assert_eq!(parse(&" ".repeat(MAX_BYTES + 1)), Err(Large));
    assert_eq!(
        parse(&format!("{} *", "1.e4 (".repeat(MAX_DEPTH + 1))),
        Err(Large)
    );
}

#[test]
fn scan_recovers_after_bad_utf8_moves_and_comments_and_cancels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("batch.pgn");
    let mut input=b"\xef\xbb\xbf[White \"W\"]\r\n[Black \"B\"]\r\n\r\n1.e4 {1-0\n\n *} e5 *\n\n1.d4 e6 2.Qg7 *\n\n[White \"\xff\"]\n\n*\n\n".to_vec();
    input.extend_from_slice(b"1.c4 {oops\n\n[Event \"Good\"]\n1.Nf3 * 1.a4 *");
    fs::write(&path, input).unwrap();
    let cancel = AtomicBool::new(false);
    let mut rows = Vec::new();
    scan(&path, &cancel, |num, doc| {
        assert_eq!(num, rows.len() + 1);
        rows.push(doc);
    })
    .unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0].as_ref().unwrap().tags["White"], "W");
    assert!(matches!(&rows[1],Err(Illegal{ply:3,san}) if san=="Qg7"));
    assert_eq!(rows[2], Err(Invalid));
    assert_eq!(rows[3], Err(Invalid));
    assert_eq!(rows[4].as_ref().unwrap().tags["Event"], "Good");
    assert_eq!(rows[5].as_ref().unwrap().nodes[1].san, "a4");
    let mut count = 0;
    assert_eq!(
        scan(&path, &cancel, |_, _| {
            count += 1;
            cancel.store(true, Ordering::Release);
        }),
        Err(Cancelled)
    );
    assert_eq!(count, 1);
    assert_eq!(scan(&path, &cancel, |_, _| panic!()), Err(Cancelled));
}
#[test]
fn scan_recovers_tagless_games_after_an_unclosed_variation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken-variation.pgn");
    std::fs::write(
        &path,
        "1. e4 (1. d4\n\n1. c4 { ignore ) } c5 *\n\n1. Nf3 Nf6 *",
    )
    .unwrap();
    let mut records = Vec::new();
    scan(&path, &AtomicBool::new(false), |index, game| {
        records.push((index, game.is_ok()));
    })
    .unwrap();
    assert_eq!(records, [(1, false), (2, true), (3, true)]);
}

#[test]
fn scan_recovers_after_a_result_in_an_unclosed_variation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unclosed-result.pgn");
    for newline in ["\n", "\r\n"] {
        for result in ["*", "1-0", "0-1", "1/2-1/2"] {
            let next = "1. c4 e5 *";
            fs::write(
                &path,
                format!("1. e4 (1. d4 {result}{newline}% ) comment{newline}{next}"),
            )
            .unwrap();
            let mut games = Vec::new();
            scan(&path, &AtomicBool::new(false), |_, game| games.push(game)).unwrap();
            assert_eq!(games, [Err(Invalid), parse(next)]);
        }
    }
}

#[test]
fn scan_keeps_nested_multiline_variations_and_percent_comments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested.pgn");
    let first = "1. e4 (1. d4 (1. c4 e5) d5\n% *) comment\n\n2. c4) e5 *";
    let second = "1. Nf3 *";
    fs::write(&path, format!("{first}\n{second}")).unwrap();
    let mut games = Vec::new();
    scan(&path, &AtomicBool::new(false), |_, game| games.push(game)).unwrap();
    assert!(parse(first).is_ok());
    assert_eq!(games, [parse(first), parse(second)]);
}

#[test]
fn scan_keeps_blank_lines_inside_variations() {
    let first = "1. e4 (\n\n1. d4 d5)\n1... e5 *";
    let second = "1. c4 *";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("variations.pgn");
    std::fs::write(&path, format!("{first}\n\n{second}")).unwrap();
    let mut games = Vec::new();
    scan(&path, &AtomicBool::new(false), |index, game| {
        games.push((index, game));
    })
    .unwrap();
    assert_eq!(games, [(1, parse(first)), (2, parse(second))]);
}

#[test]
fn scan_keeps_inline_percent_comments_inside_variations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("percent.pgn");
    for comment in [
        " % * comment\n",
        "\u{2003}% *) comment\r* still a comment\n",
        "$1% * comment\n",
    ] {
        let text = format!("1. e4 (\n\n1. d4{comment}d5) e5 *");
        fs::write(&path, &text).unwrap();
        let mut games = Vec::new();
        scan(&path, &AtomicBool::new(false), |_, game| games.push(game)).unwrap();
        assert_eq!(games, [Ok(parse(&text).unwrap())]);
    }
}

#[test]
fn scan_recovers_many_unclosed_variations_without_repeated_lookahead() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unclosed.pgn");
    let broken = 9_000;
    let text = format!("{}1. c4 (\n\n1. d4 d5) e5 *", "1. e4 (\n\n".repeat(broken));
    fs::write(&path, &text).unwrap();
    scan::SCANNED_VARIATION_BYTES.set(0);
    let mut games = Vec::new();
    scan(&path, &AtomicBool::new(false), |_, game| games.push(game)).unwrap();
    assert_eq!(games.len(), broken + 1);
    assert!(games[..broken].iter().all(Result::is_err));
    assert!(games[broken].is_ok());
    assert!(scan::SCANNED_VARIATION_BYTES.get() <= 2 * text.len());
}
