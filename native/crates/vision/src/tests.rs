use super::*;
use std::path::Path;

pub fn expand(fen: &str) -> Placement {
    let mut result = ['.'; 64];
    let mut i = 0;
    for ch in fen.chars() {
        match ch {
            '/' => (),
            '1'..='8' => i += (ch as u8 - b'0') as usize,
            piece => {
                result[i] = piece;
                i += 1;
            }
        }
    }
    assert_eq!(i, 64);
    result
}

#[test]
fn malformed_frames_and_motion() {
    assert_eq!(find_board(&[], 0, 0), None);
    assert_eq!(find_board(&[0; 1024], usize::MAX, 500), None);
    assert_eq!(find_board(&[0; 1024], 1920, 1080), None);
    assert!(!stable(&[], &[], 0));
    let blank = vec![40; 192 * 192 * 4];
    assert_eq!(find_board(&blank, 192, 192), None);
    assert!(!stable(&blank, &blank[4..], 192));
    let mut current = vec![51; blank.len()];
    assert!(stable(&blank, &current, 192));
    current[..28].fill(200);
    assert!(stable(&blank, &current, 192));
    current[..32].fill(200);
    assert!(!stable(&blank, &current, 192));
}

#[test]
fn pawnless_orientation_uses_known_placement() {
    let known = expand("6k1/2Q5/8/8/8/2q5/8/6K1");
    let mut flipped = known;
    flipped.reverse();
    assert!(!orientation(&flipped, &START));
    assert!(orientation(&flipped, &known));
    assert!(!orientation(&known, &known));
}

#[test]
#[ignore = "requires fetch-runtime.ps1 and local .smoke test corpus"]
fn fenshot_corpus() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.smoke");
    let manifest = std::fs::read(root.join("testset-manifest.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    let mut reader = Recognizer::new().unwrap();
    // Measured with detect.mjs from the Electron reference implementation.
    for (name, bounds) in [
        ("chesscom-italian-white.png", (222, 66, 768)),
        ("lichess-italian-black.png", (378, 65, 696)),
        ("lichess-italian-horsey.png", (378, 65, 696)),
        ("lichess-queens-only-board-marble.png", (378, 65, 696)),
        ("pale-blue-tds-board.png", (317, 136, 565)),
        ("whole-screen-two-boards.png", (17, 127, 341)),
    ] {
        let expected = &manifest[name];
        let frame = image::open(root.join(name)).unwrap().to_rgba8();
        let (x, y, side) = find_board(&frame, frame.width() as usize, frame.height() as usize)
            .unwrap_or_else(|| panic!("board not found: {name}"));
        assert_eq!((x, y, side), bounds, "{name}");
        let board = image::imageops::crop_imm(&frame, x as u32, y as u32, side as u32, side as u32)
            .to_image();
        reader.set_reference(START);
        let reading = reader
            .read(&board, side)
            .unwrap_or_else(|e| panic!("{name} {e}"));
        println!(
            "{name}: {side}px at {x},{y}, marked {:?}, uncertain={}",
            reading.marked, reading.uncertain
        );
        let mut pieces = expand(expected["fen"].as_str().unwrap());
        let flipped = expected["orientation"] == "black";
        if flipped {
            pieces.reverse();
        }
        assert_eq!(reading.pieces, pieces, "{name}");
        assert_eq!(reading.flipped, flipped, "{name}");
        assert_eq!(
            reading.uncertain,
            name == "lichess-italian-horsey.png",
            "{name}"
        );
        if name == "whole-screen-two-boards.png" {
            assert_eq!(reading.marked, [14, 22]);
        } else {
            assert!(reading.marked.is_empty(), "{name}");
        }
        // An external theme has no known selection palette. Cover the empty
        // d5..e4 block of the endgame, then restore the original view.
        if name == "lichess-queens-only-board-marble.png" {
            let mut covered = board.clone();
            let panel = image::RgbaImage::from_pixel(174, 174, image::Rgba([40, 40, 40, 255]));
            image::imageops::replace(&mut covered, &panel, 261, 261);
            assert!(reader.read(&covered, side).is_err());
            assert_eq!(reader.read(&board, side).unwrap().pieces, pieces);
        }
    }

    // Stopping and restarting capture in the same process must still permit
    // a new model session. Bad crops and blank frames must not yield a game.
    drop(reader);
    let mut reader = Recognizer::new().unwrap();
    assert!(reader.read(&[0; 4], usize::MAX).is_err());
    assert!(reader.read(&vec![128; 256 * 256 * 4], 256).is_err());
}
