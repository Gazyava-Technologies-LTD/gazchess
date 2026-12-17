use super::{Region, decode, save_pgn, timeline::Scan};
use crate::{board::Board, theme::Theme};
use gazchess_game::Game;
use gazchess_vision::Reading;
use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
use std::{fs, sync::atomic::Ordering::Relaxed};

fn reading(game: &Game, flipped: bool) -> Reading {
    let mut pieces = game.pieces();
    if flipped {
        pieces.reverse();
    }
    Reading {
        pieces,
        flipped,
        marked: vec![],
        uncertain: false,
        confidence: None,
        backend: "test",
    }
}

fn add(scan: &mut Scan, ms: u64, game: &Game, flipped: bool) {
    for offset in [0, 200] {
        scan.push(ms + offset, Some(reading(game, flipped)), 70, false)
            .unwrap();
    }
}

#[test]
fn missing_move_needs_a_timed_explicit_correction_in_both_orientations() {
    for flipped in [true, false] {
        let mut scan = Scan::default();
        let mut game = Game::default();
        add(&mut scan, 0, &game, flipped);
        game.record_notation("e4").unwrap();
        game.record_notation("e5").unwrap();
        add(&mut scan, 3700, &game, flipped);
        game.record_notation("Nf3").unwrap();
        add(&mut scan, 5100, &game, flipped);
        let mut r = scan.finish(false).unwrap();
        r.accept(false).unwrap();
        assert_eq!(r.pending.as_ref().unwrap().at, 3700);
        assert_eq!(r.pending.as_ref().unwrap().reason, "gap");
        assert!(r.accept(false).is_err());
        assert!(r.insert("e2e8").is_err());
        assert!(r.lines[0].moves.is_empty());
        r.insert("e2e4").unwrap();
        r.undo();
        r.insert("e4").unwrap();
        r.accept(false).unwrap();
        assert!(r.done());
        assert_eq!(r.lines[0].game.fen(), game.fen());
        assert!(r.lines[0].game.to_pgn().ends_with("1. e4 e5 2. Nf3 *\n"));
        assert!(!r.lines[0].confirmed);
    }
}

#[test]
fn lost_board_and_fragment_keep_previous_history_separate() {
    let mut scan = Scan::default();
    let mut game = Game::default();
    add(&mut scan, 0, &game, false);
    game.record_notation("d4").unwrap();
    add(&mut scan, 1000, &game, false);
    scan.push(2000, None, 70, false).unwrap();
    scan.push(2200, None, 70, false).unwrap();
    let fen = "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 17";
    let mut later = Game::from_fen(fen).unwrap();
    add(&mut scan, 4300, &later, false);
    later.record_notation("O-O").unwrap();
    add(&mut scan, 6200, &later, false);
    let mut r = scan.finish(false).unwrap();
    r.accept(false).unwrap();
    let issue = r.pending.as_ref().unwrap();
    assert_eq!((issue.at, issue.end, issue.reason), (2000, 2200, "lost"));
    r.skip();
    let c = r.pending.as_mut().unwrap();
    assert!(c.fen("bad").is_err());
    c.fen(fen).unwrap();
    r.accept(true).unwrap();
    assert_eq!(r.lines.len(), 2);
    assert_eq!(r.lines[0].game.to_pgn(), game.to_pgn());
    assert_eq!(r.lines[1].game.to_pgn(), later.to_pgn());
}

#[test]
fn supplied_fen_cannot_silently_change_castling_rights_or_clocks() {
    let mut scan = Scan::default();
    let mut game = Game::default();
    add(&mut scan, 0, &game, false);
    game.record_notation("Nf3").unwrap();
    add(&mut scan, 400, &game, false);
    let mut review = scan.finish(true).unwrap();
    review.accept(false).unwrap();
    let fen = "rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R b - - 13 27";
    review.pending.as_mut().unwrap().fen(fen).unwrap();
    assert_eq!(review.accept(false), Err("gap"));
    assert!(review.lines[0].moves.is_empty());
    review.accept(true).unwrap();
    assert_eq!(review.lines[1].game.fen(), fen);
}

#[test]
fn recognition_uses_only_the_selected_half_of_a_video() {
    let frame = image::RgbaImage::from_fn(11, 7, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
    assert!(Region::Full.crop(&frame).is_none());
    for (region, dimensions, origin) in [
        (Region::Left, (6, 7), (0, 0)),
        (Region::Right, (6, 7), (5, 0)),
        (Region::Top, (11, 4), (0, 0)),
        (Region::Bottom, (11, 4), (0, 3)),
    ] {
        let half = region.crop(&frame).unwrap();
        assert_eq!(half.dimensions(), dimensions);
        assert_eq!(half.get_pixel(0, 0), frame.get_pixel(origin.0, origin.1));
    }
}

#[test]
fn uncertain_cells_can_be_repaired_and_manual_requires_each_transition() {
    let mut game = Game::default();
    let mut scan = Scan::default();
    add(&mut scan, 0, &game, false);
    game.record_notation("e4").unwrap();
    let mut bad = reading(&game, false);
    bad.pieces[36] = 'N';
    bad.confidence = Some([1.; 64]);
    bad.confidence.as_mut().unwrap()[36] = 0.22;
    for ms in [1000, 1200] {
        scan.push(ms, Some(bad.clone()), 70, false).unwrap();
    }
    let mut r = scan.finish(false).unwrap();
    r.accept(false).unwrap();
    let c = r.pending.as_mut().unwrap();
    assert_eq!(c.reason, "uncertain");
    assert_eq!(c.weak, 1 << 36);
    c.rotate();
    assert_eq!(c.weak, 1 << 27);
    c.rotate();
    c.set_piece(36, 'P');
    r.accept(false).unwrap();
    assert!(r.done());
    assert_eq!(r.lines[0].game.to_pgn(), game.to_pgn());
    let mut scan = Scan::default();
    add(&mut scan, 0, &Game::default(), false);
    add(&mut scan, 500, &game, false);
    let mut r = scan.finish(true).unwrap();
    r.accept(false).unwrap();
    assert_eq!(r.pending.as_ref().unwrap().reason, "manual");
    assert!(r.lines[0].moves.is_empty());
}

fn chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = tag.to_vec();
    chunk.extend((data.len() as u32).to_le_bytes());
    chunk.extend(data);
    if data.len() % 2 == 1 {
        chunk.push(0);
    }
    chunk
}

fn movie() -> Vec<u8> {
    let mut header = vec![0u8; 56];
    header[..8].copy_from_slice(b"vidsMJPG");
    for (offset, n) in [(20, 1u32), (24, 5), (32, 10)] {
        header[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
    }
    let mut stream = b"strl".to_vec();
    stream.extend(chunk(b"strh", &header));
    let mut bitmap = [0u8; 40];
    bitmap[12..14].copy_from_slice(&1u16.to_le_bytes());
    bitmap[14..16].copy_from_slice(&24u16.to_le_bytes());
    bitmap[16..20].copy_from_slice(b"MJPG");
    for (offset, n) in [(0, 40u32), (4, 480), (8, 480), (20, 480 * 480 * 3)] {
        bitmap[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
    }
    stream.extend(chunk(b"strf", &bitmap));
    let mut hdrl = b"hdrl".to_vec();
    let mut main = [0u8; 56];
    for (offset, n) in [(0, 200000u32), (16, 10), (24, 1), (32, 480), (36, 480)] {
        main[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
    }
    hdrl.extend(chunk(b"avih", &main));
    hdrl.extend(chunk(b"LIST", &stream));
    let mut movi = b"movi".to_vec();
    let mut game = Game::default();
    for token in ["", "f3", "e5", "g4", "Qh4"] {
        if !token.is_empty() {
            game.record_notation(token).unwrap();
        }
        let image = Board::new(&game, None, "", Theme::new(false), false, 480).render();
        let bytes: Vec<_> = image
            .as_bytes(0)
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[b, g, r, _]| [r, g, b])
            .collect();
        let mut jpeg = vec![];
        JpegEncoder::new_with_quality(&mut jpeg, 98)
            .encode(&bytes, 480, 480, ExtendedColorType::Rgb8)
            .unwrap();
        for _ in 0..2 {
            movi.extend(chunk(b"00dc", &jpeg));
        }
    }
    let mut avi = b"AVI ".to_vec();
    avi.extend(chunk(b"LIST", &hdrl));
    avi.extend(chunk(b"JUNK", b"123"));
    avi.extend(chunk(b"LIST", &movi));
    chunk(b"RIFF", &avi)
}

#[test]
fn local_avi_reconstructs_known_game_and_writes_only_explicit_pgn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Учебная запись.avi");
    fs::write(&path, movie()).unwrap();
    let p = decode::Progress::default();
    let mut scan = Scan::default();
    decode::decode(&path, None, &p, |ms, image| {
        let area = gazchess_vision::locate(image, 480, 480).expect("detected grid");
        let cropped = gazchess_vision::crop(image, 480, 480, area).unwrap();
        let reading = Reading::from_trainer(&cropped, area.2, &Game::default().pieces())
            .expect("training board");
        scan.push(ms, Some(reading), 70, false)
    })
    .unwrap();
    assert_eq!(p.duration.load(Relaxed), 2000);
    assert_eq!(p.elapsed.load(Relaxed), 1800);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    let mut r = scan.finish(false).unwrap();
    r.accept(false).unwrap();
    assert!(r.done());
    let game = &r.lines[0].game;
    let target = save_pgn(dir.path().join("Эталон"), game).unwrap();
    let pgn = fs::read_to_string(&target).unwrap();
    assert!(pgn.ends_with("1. f3 e5 2. g4 Qh4# 0-1\n"), "{pgn}");
    assert!(save_pgn(target.clone(), &Game::default()).is_err());
    assert_eq!(fs::read_to_string(target).unwrap(), pgn);
    assert!(save_pgn(path.clone(), game).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn cancelling_avi_releases_input_and_truncated_files_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("case.avi");
    let mut bytes = movie();
    fs::write(&path, &bytes).unwrap();
    let p = decode::Progress::default();
    let mut frames = 0;
    assert_eq!(
        decode::decode(&path, None, &p, |_, _| {
            frames += 1;
            p.cancelled.store(true, Relaxed);
            Ok(())
        }),
        Err("cancelled")
    );
    assert_eq!(frames, 1);
    fs::remove_file(&path).unwrap();
    bytes.truncate(bytes.len() - 100);
    fs::write(&path, &bytes).unwrap();
    assert!(decode::decode(&path, None, &Default::default(), |_, _| panic!()).is_err());
    assert!(!decode::local(std::path::Path::new(
        "https://example.invalid/video.mp4"
    )));
}
#[test]
fn archive_requires_a_confirmed_complete_fragment_and_keeps_its_own_fen() {
    let mut scan = Scan::default();
    let mut first = Game::default();
    add(&mut scan, 0, &first, false);
    first.record_notation("e4").unwrap();
    add(&mut scan, 300, &first, false);
    let fen = "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 17";
    let mut next = Game::from_fen(fen).unwrap();
    add(&mut scan, 1600, &next, false);
    next.record_notation("O-O").unwrap();
    add(&mut scan, 2100, &next, false);
    let mut r = scan.finish(false).unwrap();
    r.accept(false).unwrap();
    assert_eq!(r.pending.as_ref().unwrap().reason, "gap");
    r.lines[0].confirmed = true;
    assert!(
        r.confirmed_game().is_none(),
        "pending position must be resolved"
    );
    r.pending.as_mut().unwrap().fen(fen).unwrap();
    r.accept(true).unwrap();
    assert!(r.complete_line());
    let mut state = super::Recording {
        review: Some(r),
        ..super::Recording::default()
    };
    assert!(state.begin_export().is_none());
    state.review.as_mut().unwrap().lines[1].confirmed = true;
    let (_, game) = state.begin_export().unwrap();
    assert!(state.begin_export().is_none(), "avoid duplicate writes");
    let doc = gazchess_pgn::Document::from_game(&game, None);
    doc.validate().unwrap();
    assert_eq!(doc.root_fen, fen);
    assert_eq!(doc.result, "*");
    assert_eq!(doc.game(1).unwrap().uci_line(), ["e8g8"]);
    assert_eq!(doc.nodes.len(), 2);
    assert_eq!(doc.game(1).unwrap().fen(), next.fen());
}
