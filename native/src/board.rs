use crate::theme::Theme;
use gazchess_game::Game;
use gpui::{RenderImage, Window};
use image::{Frame, RgbaImage};
use resvg::{tiny_skia, usvg};
use std::{fmt::Write, sync::Arc};

macro_rules! piece_set {
    ($($p:literal),*) => {[$(include_str!(concat!("../assets/pieces/",$p,".svg"))),*]};
}
const PIECES: [&str; 12] = piece_set!(
    "wp", "wn", "wb", "wr", "wq", "wk", "bp", "bn", "bb", "br", "bq", "bk"
);

pub fn index(cell: usize, flipped: bool) -> usize {
    if flipped { 63 - cell } else { cell }
}

fn decode(square: &[u8]) -> Option<usize> {
    if let [file @ b'a'..=b'h', rank @ b'1'..=b'8'] = *square {
        Some(((b'8' - rank) * 8 + file - b'a') as usize)
    } else {
        None
    }
}

pub fn arrow(uci: &str) -> Option<(usize, usize)> {
    let b = uci.as_bytes();
    if !(4..=5).contains(&b.len()) {
        return None;
    }
    Some((decode(&b[..2])?, decode(&b[2..4])?))
}

pub fn to_image(mut rgba: Vec<u8>, width: u32, height: u32) -> Arc<RenderImage> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let frame = Frame::new(RgbaImage::from_raw(width, height, rgba).unwrap());
    Arc::new(RenderImage::new([frame]))
}

fn draw_arrow(svg: &mut String, palette: Theme, from: usize, to: usize) {
    let (x, y) = ((from % 8) as f32 * 60. + 30., (from / 8) as f32 * 60. + 30.);
    let (dx, dy) = (
        (to % 8) as f32 * 60. + 30. - x,
        (to / 8) as f32 * 60. + 30. - y,
    );
    let angle = dy.atan2(dx).to_degrees();
    let end = dx.hypot(dy);
    let neck = end - 21.;
    write!(svg,r##"<path transform="translate({x} {y}) rotate({angle})" d="M 0 -5 H {neck} V -11 L {end} 0 L {neck} 11 V 5 H 0 Z" fill="#{:06x}" stroke="#{:06x}" stroke-width="1.7" stroke-linejoin="round"/>"##,palette.arrow,palette.outline).unwrap();
}

#[derive(PartialEq)]
pub struct Board {
    pub pieces: [char; 64],
    pub last: Option<(usize, usize)>,
    pub check: Option<usize>,
    pub selected: Option<usize>,
    pub targets: Vec<usize>,
    pub arrow: Option<(usize, usize)>,
    pub carbon: bool,
    pub flipped: bool,
    pub size: u32,
}

impl Board {
    pub fn new(
        game: &Game,
        selected: Option<usize>,
        uci: &str,
        theme: Theme,
        flipped: bool,
        size: u32,
    ) -> Self {
        let pieces = game.pieces();
        let check = if game.is_check() {
            pieces
                .iter()
                .position(|&p| p == if game.white_turn() { 'K' } else { 'k' })
        } else {
            None
        };
        Self {
            pieces,
            last: game.last_move(),
            check,
            selected,
            targets: selected.map(|i| game.targets(i)).unwrap_or_default(),
            arrow: arrow(uci).filter(|_| selected.is_none()),
            carbon: theme.carbon,
            flipped,
            size,
        }
    }

    pub fn render(&self) -> Arc<RenderImage> {
        let t = Theme::new(self.carbon);
        let mut svg = String::from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="480" height="480" viewBox="0 0 480 480">"#,
        );
        for cell in 0..64 {
            let i = index(cell, self.flipped);
            let (x, y) = ((cell % 8) * 60, (cell / 8) * 60);
            let mut bg = if (cell % 8 + cell / 8) % 2 == 0 {
                t.light
            } else {
                t.dark
            };
            if self.last.is_some_and(|(a, b)| a == i || b == i) {
                bg = blend(bg, t.highlight);
            }
            if self.selected == Some(i) {
                bg = t.accent;
            }
            if self.check == Some(i) {
                bg = 0xe18178;
            }
            write!(svg,r##"<rect x="{x}" y="{y}" width="60" height="60" fill="#{bg:06x}" shape-rendering="crispEdges"/>"##).unwrap();
            let piece = self.pieces[i];
            if let Some(k) = "PNBRQKpnbrqk".find(piece) {
                let raw = PIECES[k]
                    .split_once('>')
                    .unwrap()
                    .1
                    .split_once("</svg>")
                    .unwrap()
                    .0;
                write!(svg, r#"<g transform="translate({x} {y})">{raw}</g>"#).unwrap();
            }
            if self.targets.contains(&i) {
                let radius = if piece == '.' { 6 } else { 25 };
                let fill = if piece == '.' { "#233548" } else { "none" };
                write!(svg,r##"<circle cx="{}" cy="{}" r="{radius}" fill="{fill}" stroke="#233548" stroke-width="4" opacity=".65"/>"##,x+30,y+30).unwrap();
            }
        }
        if let Some((from, to)) = self.arrow {
            draw_arrow(
                &mut svg,
                t,
                index(from, self.flipped),
                index(to, self.flipped),
            );
        }
        svg.push_str("</svg>");
        let tree =
            usvg::Tree::from_str(&svg, &usvg::Options::default(), &Default::default()).unwrap();
        let mut pixmap = tiny_skia::Pixmap::new(self.size, self.size).unwrap();
        let scale = self.size as f32 / 480.;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        to_image(pixmap.take(), self.size, self.size)
    }
}

fn blend(a: u32, b: u32) -> u32 {
    [0u32, 8, 16]
        .iter()
        .map(|s| ((((a >> s) & 255) * 32 + ((b >> s) & 255) * 68) / 100) << s)
        .sum()
}

#[derive(Default)]
pub struct Cache(Option<(Board, Arc<RenderImage>)>);

impl Cache {
    pub fn image(&mut self, board: Board, window: &mut Window) -> Arc<RenderImage> {
        if let Some((last, image)) = &self.0
            && *last == board
        {
            return image.clone();
        }
        if let Some((_, old)) = self.0.take() {
            let _ = window.drop_image(old);
        }
        let image = board.render();
        self.0 = Some((board, image.clone()));
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moves_and_rotation() {
        assert_eq!(arrow("g1f3"), Some((62, 45)));
        assert_eq!(arrow("a7a8q"), Some((8, 0)));
        assert_eq!(arrow("0000"), None);
        for i in 0..64 {
            assert_eq!(index(index(i, true), true), i);
        }
    }
    #[test]
    fn opaque_board_at_fractional_scales() {
        for n in [312, 390, 468, 544, 680, 816] {
            for carbon in [true, false] {
                let b = Board::new(
                    &Game::default(),
                    None,
                    "g1f3",
                    Theme::new(carbon),
                    carbon,
                    n,
                );
                let image = b.render();
                assert!(
                    image
                        .as_bytes(0)
                        .unwrap()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| p[3] == 255)
                );
            }
        }
    }
}
