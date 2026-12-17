//! Exercise Vision against the real board renderer, with no screen capture.
use super::{Board, Game, Set, Theme};
use gazchess_palette::{BUILTINS, Color, Role, builtin};
use gazchess_vision::{Reading, find_board};

const SETS: [&str; 6] = ["classic", "staunton", "minimal", "pixel", "outline", "mono"];

fn pixels(board: &Board) -> Vec<u8> {
    let mut rgba = board.render().as_bytes(0).unwrap().to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    rgba
}

#[test]
fn trainer_matrix() {
    let start = Game::default();
    let mut opening = start.clone();
    assert!(opening.play(52, 36));
    assert!(opening.play(12, 28));
    assert!(opening.play(62, 45));
    let mut misses = Vec::new();
    for name in BUILTINS {
        let theme = Theme::from_palette(builtin(name).unwrap(), name == "carbon");
        for id in SETS {
            let mut cases = String::new();
            for (game, size, flipped) in [
                (&start, 544, false),
                (&opening, 544, false),
                (&opening, 680, true),
                (&opening, 816, false),
            ] {
                let mut board = Board::new(game, None, "", theme, flipped, size);
                board.set = Set::builtin(id).unwrap();
                let rgba = pixels(&board);
                let edge = size as usize;
                let mut expected = game.pieces();
                if flipped {
                    expected.reverse();
                }
                let expected_marks = match (game.last_move(), flipped) {
                    (Some(_), true) => vec![1, 18],
                    (Some(_), false) => vec![45, 62],
                    _ => vec![],
                };
                let outcome = match Reading::from_trainer(&rgba, edge, &start.pieces()) {
                    Some(r) if r.pieces != expected || r.flipped != flipped => 'X',
                    Some(r) if r.marked != expected_marks => 'M',
                    None => '-',
                    _ if find_board(&rgba, edge, edge) != Some((0, 0, edge)) => 'D',
                    _ => '+',
                };
                cases.push(outcome);
                if outcome != '+' {
                    misses.push((name, id, size, flipped, outcome));
                }
            }
            println!("MATRIX {name} {id} {cases}");
        }
    }
    assert!(misses.is_empty(), "{} failed: {misses:?}", misses.len());
}

#[test]
fn custom_colors_and_piece_sizes() {
    let mut palette = builtin("graphite").unwrap();
    palette[Role::Light] = Color::rgb(0xdac997);
    palette[Role::Dark] = Color::rgb(0x807646);
    let custom = Theme::from_palette(palette, false);
    let game = Game::default();
    let mut misses = Vec::new();
    for (name, theme) in [("graphite", Theme::new(false)), ("custom", custom)] {
        for id in SETS {
            let mut board = Board::new(&game, None, "", theme, false, 544);
            board.set = Set::builtin(id).unwrap();
            // End points and sizes between two template scales.
            for percent in [50, 53, 78, 92, 100] {
                for side in [544, 680, 816] {
                    board.size = side;
                    board.style.piece_size = percent;
                    let result =
                        Reading::from_trainer(&pixels(&board), side as usize, &game.pieces());
                    if result.as_ref().is_none_or(|r| r.pieces != game.pieces()) {
                        misses.push((name, id, percent, side, result.is_some()));
                    }
                }
            }
        }
    }
    assert!(misses.is_empty(), "{} failed: {misses:?}", misses.len());
}

#[test]
fn selection_check_and_covered_empty_square() {
    let game = Game::default();
    for name in BUILTINS {
        let theme = Theme::from_palette(builtin(name).unwrap(), name == "carbon");
        let mut board = Board::new(&game, Some(56), "", theme, false, 544);
        board.check = Some(60);
        let mut rgba = pixels(&board);
        let read = Reading::from_trainer(&rgba, 544, &game.pieces()).unwrap();
        assert_eq!(read.pieces, game.pieces(), "{name}");
        assert_eq!(read.marked, [56, 60], "{name}");
        // An opaque window over d5 cannot be mistaken for a move highlight.
        for y in 204..272 {
            for x in 204..272 {
                let i = (y * 544 + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[40, 40, 40, 255]);
            }
        }
        assert!(
            Reading::from_trainer(&rgba, 544, &game.pieces()).is_none(),
            "{name}"
        );
    }
}
