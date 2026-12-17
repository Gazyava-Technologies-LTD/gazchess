use super::*;
use crate::{find_board, orientation, tests::expand};
use image::{Rgba, RgbaImage, imageops::replace};

fn board(pieces: Placement, marked: &[usize], tile: u32, theme: usize, scale: f32) -> RgbaImage {
    let mut image = RgbaImage::new(8 * tile, 8 * tile);
    for (i, piece) in pieces.into_iter().enumerate() {
        let mut bg = PALETTES[theme][parity(i)];
        if marked.contains(&i) {
            let highlight = [[190, 215, 250], [246, 202, 186]][theme];
            bg = std::array::from_fn(|c| ((32 * u32::from(bg[c]) + 68 * highlight[c]) / 100) as u8);
        }
        let square = if piece == '.' {
            RgbaImage::from_pixel(tile, tile, Rgba([bg[0], bg[1], bg[2], 255]))
        } else {
            let svg = ART.iter().find(|t| t.0 == piece).unwrap().1;
            RgbaImage::from_raw(tile, tile, render(svg, tile, bg, scale).unwrap().take()).unwrap()
        };
        replace(
            &mut image,
            &square,
            (i % 8) as i64 * i64::from(tile),
            (i / 8) as i64 * i64::from(tile),
        );
    }
    image
}

#[test]
fn trainer_bxc6_dxc6() {
    let before = expand("r1bqkbnr/1ppp1ppp/p1B5/4p3/4P3/5N2/PPPP1PPP/RNBQK2R");
    let after = expand("r1bqkbnr/1pp2ppp/p1p5/4p3/4P3/5N2/PPPP1PPP/RNBQK2R");
    let model = trainer().unwrap();
    for theme in 0..=1 {
        for flipped in [false, true] {
            // Widget, then 544 logical pixels at 100%, 125% and 150% DPI.
            for (tile, scale) in [
                (39, 36.0 / 39.0),
                (39, 1.0),
                (68, 1.0),
                (85, 1.0),
                (102, 1.0),
            ] {
                for (mut pieces, mut marked) in [(before, [18, 25]), (after, [11, 18])] {
                    if flipped {
                        pieces.reverse();
                        marked = [63 - marked[1], 63 - marked[0]];
                    }
                    let board = board(pieces, &marked, tile, theme, scale);
                    let side = board.width() as usize;
                    let frame = Frame::new(&board, side, side).unwrap();
                    let bg = Background::measure(&frame);
                    assert_eq!(bg.local_theme(), Some(theme));
                    assert_eq!(bg.checked_marks().unwrap(), marked);
                    let got = model.read(&frame, &bg);
                    assert_eq!(got, Some(pieces), "{theme} {flipped} {tile} {scale}");
                    assert_eq!(orientation(&got.unwrap(), &START), flipped);
                }
            }
        }
    }
}

#[test]
fn covered_empty_squares_are_not_last_move_highlights() {
    for theme in 0..=1 {
        let original = board(START, &[], 60, theme, 1.0);
        for width in [60, 120] {
            let mut image = original.clone();
            let panel = RgbaImage::from_pixel(width, width, Rgba([40, 40, 40, 255]));
            replace(&mut image, &panel, 180, 180);
            let frame = Frame::new(&image, 480, 480).unwrap();
            let background = Background::measure(&frame);
            // The pieces alone cannot reveal an obstruction on d5..e4.
            assert_eq!(trainer().unwrap().read(&frame, &background), Some(START));
            assert_eq!(background.checked_marks(), None);
        }
        let frame = Frame::new(&original, 480, 480).unwrap();
        assert_eq!(Background::measure(&frame).checked_marks(), Some(vec![]));
    }
}

#[test]
fn allow_last_move_selection_and_check() {
    for theme in 0..=1 {
        let image = board(START, &[12, 28], 60, theme, 1.0);
        let frame = Frame::new(&image, 480, 480).unwrap();
        let mut bg = Background::measure(&frame);
        bg.cells[52] = [[145, 195, 255], [238, 179, 164]][theme];
        bg.cells[60] = [225, 129, 120];
        assert_eq!(bg.checked_marks(), Some(vec![12, 28, 52, 60]));
    }
}

#[test]
fn reject_occlusion_and_calibrate_known_positions() {
    let mut image = board(START, &[], 60, 0, 1.0);
    let frame = Frame::new(&image, 480, 480).unwrap();
    let bg = Background::measure(&frame);
    let (model, pieces) = calibrate(&frame, &bg, START).unwrap();
    assert_eq!(pieces, START);
    let opening = expand("rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR");
    image = board(opening, &[12, 28], 60, 0, 1.0);
    let frame = Frame::new(&image, 480, 480).unwrap();
    let bg = Background::measure(&frame);
    assert_eq!(model.read(&frame, &bg), Some(opening));
    assert_eq!(calibrate(&frame, &bg, START).unwrap().1, opening);
    image.as_mut()[..480 * 150 * 4].fill(40);
    let frame = Frame::new(&image, 480, 480).unwrap();
    let bg = Background::measure(&frame);
    assert_eq!(model.read(&frame, &bg), None);
    assert_eq!(trainer().unwrap().read(&frame, &bg), None);
}

#[test]
fn find_main_board_with_crowded_middle_and_marks() {
    let pieces = expand("r4rk1/1p1q1ppp/p1bppn2/2p1P3/2PP4/1PN2N2/P2Q1PPP/R4RK1");
    let main = board(pieces, &[18, 20, 27, 42], 90, 1, 1.0);
    let preview = board(START, &[], 27, 0, 1.0);
    for (x, y, side) in [
        (0, 0, 720),
        (457, 87, 656),
        (3, 2, 216),
        (301, 84, 643),
        (70, 49, 709),
    ] {
        let mut image = RgbaImage::from_pixel(1200, 850, Rgba([40, 40, 40, 255]));
        if x > 300 {
            replace(&mut image, &preview, 30, 50);
        }
        let scaled =
            image::imageops::resize(&main, side, side, image::imageops::FilterType::Triangle);
        replace(&mut image, &scaled, x, y);
        let found = find_board(&image, 1200, 850).unwrap();
        let tolerance = usize::from(side % 8 != 0);
        assert!(
            found.0.abs_diff(x as usize) <= tolerance
                && found.1.abs_diff(y as usize) <= tolerance
                && found.2.abs_diff(side as usize) <= tolerance,
            "{found:?} vs {x},{y},{side}"
        );
    }
}
