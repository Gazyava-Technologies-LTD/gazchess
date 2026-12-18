use crate::theme::Theme;
use gazchess_game::Game;
use gpui::{RenderImage, Window};
use image::{Frame, RgbaImage};
use resvg::{tiny_skia, usvg};
use std::{fmt::Write, sync::Arc};

use crate::pieces::Set;
use gazchess_palette::{Color, Role};
use gazchess_settings::{ArrowStyle, BoardStyle};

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mark {
    pub from: usize,
    pub to: usize,
    pub color: u32,
    pub square: bool,
}

fn center(cell: usize) -> (f32, f32) {
    ((cell % 8) as f32 * 60. + 30., (cell / 8) as f32 * 60. + 30.)
}
fn draw_arrow(
    svg: &mut String,
    theme: Theme,
    from: usize,
    to: usize,
    style: &ArrowStyle,
    progress: f32,
) {
    if style.kind == "off" || from == to {
        return;
    }
    let c = Color::parse(&style.color).unwrap_or(Color::rgb(theme.arrow));
    let color = c.rgb24();
    let alpha = c.alpha() as f32 / 255. * style.opacity as f32 / 100. * progress;
    let (x, y) = center(from);
    let (a, b) = center(to);
    if style.kind == "highlight" {
        for (x, y) in [(x, y), (a, b)] {
            write!(svg,r##"<rect x="{}" y="{}" width="54" height="54" fill="none" stroke="#{color:06x}" stroke-width="5" opacity="{alpha}"/>"##,x-27.,y-27.).unwrap();
        }
        return;
    }
    let (dx, dy) = (a - x, b - y);
    let angle = dy.atan2(dx).to_degrees();
    let end = dx.hypot(dy);
    let neck = end - (style.head as f32 * 1.5).min(end * 0.68);
    let r = style.thickness as f32 * 5. / 6.;
    let head = (style.head as f32 * 11. / 14.).max(r + 2.);
    let stroke = if style.outline {
        format!("#{:06x}", theme.outline)
    } else {
        "none".into()
    };
    write!(svg,r#"<g transform="translate({x} {y}) rotate({angle})" opacity="{alpha}" stroke-linejoin="round">"#).unwrap();
    if style.kind == "classic" {
        write!(svg,r##"<path d="M0 -{r} H{neck} V-{head} L{end} 0 L{neck} {head} V{r} H0Z" fill="#{color:06x}" stroke="{stroke}" stroke-width="1.7"/>"##).unwrap();
    } else {
        let dash = if style.kind == "dashed" {
            r#"stroke-dasharray="11 7""#
        } else {
            ""
        };
        let cap = if style.kind == "rounded" {
            "round"
        } else {
            "butt"
        };
        let line = if style.kind == "minimal" {
            r * 0.85
        } else {
            r * 2.
        };
        let path = format!("M0 0 H{neck}");
        if style.kind == "neon" {
            for halo in [14., 8.] {
                write!(svg,r##"<path d="M0 0H{end}" stroke="#{color:06x}" stroke-width="{}" stroke-linecap="round" opacity=".22"/>"##,line+halo).unwrap();
            }
        }
        if style.outline {
            write!(svg,r#"<path d="{path}" stroke="{stroke}" stroke-width="{}" stroke-linecap="{cap}" {dash}/>"#,line+3.).unwrap();
        }
        write!(svg,r##"<path d="{path}" stroke="#{color:06x}" stroke-width="{line}" stroke-linecap="{cap}" {dash}/><path d="M{neck} -{head}L{end} 0L{neck} {head}Z" fill="#{color:06x}" stroke="{stroke}" stroke-width="1.6"/>"##).unwrap();
    }
    svg.push_str("</g>");
}

fn piece(svg: &mut String, set: &Set, ch: char, x: f32, y: f32, scale: f32, alpha: f32) {
    if let Some(k) = "PNBRQKpnbrqk".find(ch) {
        write!(svg,r#"<g transform="translate({x} {y}) scale({scale}) translate(-30 -30)" opacity="{alpha}">{}</g>"#,set.svg(k)).unwrap();
    }
}

#[derive(PartialEq, Clone)]
pub struct Board {
    pub pieces: [char; 64],
    pub last: Option<(usize, usize)>,
    pub check: Option<usize>,
    pub selected: Option<usize>,
    pub targets: Vec<usize>,
    pub arrows: [Option<(usize, usize)>; 3],
    pub theme: Theme,
    pub flipped: bool,
    pub size: u32,
    pub style: BoardStyle,
    pub set: Set,
    pub marks: Vec<Mark>,
    pub texture: Option<Arc<String>>,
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
            arrows: [arrow(uci).filter(|_| selected.is_none()), None, None],
            theme,
            flipped,
            size,
            style: Default::default(),
            set: Set::builtin("classic").unwrap(),
            marks: vec![],
            texture: None,
        }
    }

    /// A piece-only hint must not reveal legal targets. A full suggestion
    /// leaves selection empty so the regular move arrow can be rendered.
    pub fn coach_hint(&mut self, from: usize, to: Option<usize>) {
        if self.selected.is_none() {
            self.targets.clear();
            self.selected = to.is_none().then_some(from);
            self.arrows = [to.map(|target| (from, target)), None, None];
        }
    }

    pub fn render(&self) -> Arc<RenderImage> {
        self.frame(None, 1.)
    }

    fn frame(&self, previous: Option<&Self>, phase: f32) -> Arc<RenderImage> {
        let t = self.theme;
        let s = &self.style;
        let mut svg = String::from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="480" height="480" viewBox="0 0 480 480">"#,
        );
        if s.radius > 0 {
            write!(
                svg,
                r##"<rect width="480" height="480" fill="#{:06x}"/>"##,
                t.editor
            )
            .unwrap();
        }
        let piece_scale = s.piece_size as f32 / 100.;
        let mut pieces = String::new();
        let mut moving = String::new();
        let slide = previous.and_then(|old| {
            self.last.filter(|&(from, to)| {
                old.pieces != self.pieces && old.pieces[from] != '.' && self.pieces[to] != '.'
            })
        });
        let rotate = previous.is_some_and(|p| p.flipped != self.flipped);
        for cell in 0..64 {
            let i = index(cell, self.flipped);
            let (cx, cy) = center(cell);
            let (x, y) = (cx - 30., cy - 30.);
            let mut bg = if (cell % 8 + cell / 8) % 2 == 0 {
                t.light
            } else {
                t.dark
            };
            if s.last_move && self.last.is_some_and(|(a, b)| a == i || b == i) {
                bg = blend(bg, t.highlight);
            }
            if self.selected == Some(i) {
                bg = t.color(Role::BoardSelected);
            }
            if s.check && self.check == Some(i) {
                let check = t.color(Role::Check);
                bg = if previous.is_some_and(|p| p.check != self.check) && phase < 0.7 {
                    blend(bg, check)
                } else {
                    check
                };
            }
            write!(svg,r##"<rect x="{x}" y="{y}" width="60" height="60" rx="{}" fill="#{bg:06x}" shape-rendering="crispEdges"/>"##,s.radius).unwrap();
            let ch = self.pieces[i];
            if let Some((from, to)) = slide
                && to == i
            {
                let (a, b) = center(index(from, self.flipped));
                if let Some(old) = previous {
                    piece(
                        &mut pieces,
                        &self.set,
                        old.pieces[to],
                        cx,
                        cy,
                        piece_scale,
                        1. - phase,
                    );
                }
                piece(
                    &mut moving,
                    &self.set,
                    ch,
                    a + (cx - a) * phase,
                    b + (cy - b) * phase,
                    piece_scale,
                    1.,
                );
            } else if rotate {
                let (sin, cos) = (std::f32::consts::PI * (1. - phase)).sin_cos();
                let shrink = 1. / (cos.abs() + sin.abs());
                let (u, v) = ((cx - 240.) * shrink, (cy - 240.) * shrink);
                piece(
                    &mut pieces,
                    &self.set,
                    ch,
                    240. + u * cos - v * sin,
                    240. + u * sin + v * cos,
                    piece_scale * shrink,
                    1.,
                );
            } else {
                piece(&mut pieces, &self.set, ch, cx, cy, piece_scale, 1.);
            }
            if s.legal && self.targets.contains(&i) {
                let radius = if ch == '.' { 6 } else { 25 };
                let legal = format!("#{:06x}", t.color(Role::Legal));
                let fill = if ch == '.' { &legal } else { "none" };
                write!(pieces,r#"<circle cx="{cx}" cy="{cy}" r="{radius}" fill="{fill}" stroke="{legal}" stroke-width="4" opacity=".65"/>"#).unwrap();
            }
        }
        if s.surface == "wood" {
            svg.push_str(r##"<rect width="480" height="480" fill="#B56B2A" opacity=".24"/>"##);
            for row in 0..100 {
                let y = row * 5;
                let drift = 5 + row * 7 % 17;
                write!(svg,r##"<path d="M0 {y} q80 {drift} 160 0t160 0t160 0" fill="none" stroke="#613003" stroke-width="{}" opacity=".15"/>"##,1+row%3).unwrap();
            }
        } else if s.surface == "custom"
            && let Some(texture) = &self.texture
        {
            write!(svg,r#"<image width="480" height="480" preserveAspectRatio="xMidYMid slice" opacity=".32" xlink:href="data:image/png;base64,{texture}"/>"#).unwrap();
        }
        svg.push_str(&pieces);
        svg.push_str(&moving);
        // Paint principal variation 1 last so it stays legible at crossings.
        for (i, &line) in self.arrows.iter().enumerate().rev() {
            let Some((from, to)) = line.filter(|_| self.selected.is_none()) else {
                continue;
            };
            let progress = if previous.is_some_and(|p| p.arrows[i] != line) {
                phase
            } else {
                1.
            };
            draw_arrow(
                &mut svg,
                t,
                index(from, self.flipped),
                index(to, self.flipped),
                &s.arrows[i],
                progress,
            );
        }
        for mark in &self.marks {
            let from = index(mark.from, self.flipped);
            let to = index(mark.to, self.flipped);
            let color = mark.color;
            if from == to {
                let (x, y) = center(from);
                if mark.square {
                    write!(svg,r##"<rect x="{}" y="{}" width="54" height="54" fill="none" stroke="#{color:06x}" stroke-width="5"/>"##,x-27.,y-27.).unwrap();
                } else {
                    write!(svg,r##"<circle cx="{x}" cy="{y}" r="26" fill="none" stroke="#{color:06x}" stroke-width="5"/>"##).unwrap();
                }
            } else {
                draw_arrow(
                    &mut svg,
                    t,
                    from,
                    to,
                    &ArrowStyle {
                        kind: "rounded".into(),
                        color: format!("#{color:06x}"),
                        opacity: 80,
                        outline: false,
                        ..Default::default()
                    },
                    1.,
                );
            }
        }
        if s.border {
            write!(svg,r##"<rect x="1" y="1" width="478" height="478" fill="none" stroke="#{:06x}" stroke-width="2"/>"##,t.rule).unwrap();
        }
        svg.push_str("</svg>");
        let tree =
            usvg::Tree::from_str(&svg, &usvg::Options::default(), &Default::default()).unwrap();
        let size = self.size.max(1);
        let mut pixmap = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / 480.;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        to_image(pixmap.take(), size, size)
    }
}

fn blend(a: u32, b: u32) -> u32 {
    [0u32, 8, 16]
        .iter()
        .map(|s| ((((a >> s) & 255) * 32 + ((b >> s) & 255) * 68) / 100) << s)
        .sum()
}

#[derive(Default)]
pub struct Cache {
    last: Option<(Board, Arc<RenderImage>)>,
    transition: Option<(Board, std::time::Instant)>,
}
impl Cache {
    pub fn image(&mut self, board: Board, window: &mut Window) -> Arc<RenderImage> {
        let duration = board.style.animation_ms;
        if let Some((old, img)) = &self.last {
            if old == &board && self.transition.is_none() {
                return img.clone();
            }
            if duration > 0
                && old.size == board.size
                && old.theme == board.theme
                && old.style == board.style
                && (old.pieces != board.pieces
                    || old.flipped != board.flipped
                    || (old.arrows != board.arrows && self.transition.is_none()))
            {
                self.transition = Some((old.clone(), std::time::Instant::now()));
            } else if duration == 0
                || old.size != board.size
                || old.theme != board.theme
                || old.style != board.style
            {
                self.transition = None;
            }
        }
        let progress = self.transition.as_ref().map_or(1., |(_, at)| {
            at.elapsed().as_secs_f32() * 1000. / duration.max(1) as f32
        });
        if progress >= 1. {
            self.transition = None;
        }
        let image = match &self.transition {
            Some((old, _)) => {
                window.request_animation_frame();
                board.frame(Some(old), 1. - (1. - progress).powi(3))
            }
            None => board.render(),
        };
        if let Some((_, old)) = self.last.replace((board, image.clone())) {
            let _ = window.drop_image(old);
        }
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_size_frame_renders_one_pixel() {
        let board = Board::new(&Game::default(), None, "", Theme::new(false), false, 0);
        let frame = board.render();
        assert_eq!(frame.as_bytes(0).unwrap().len(), 4);
    }

    #[test]
    fn moves_and_rotation() {
        assert_eq!(arrow("g1f3"), Some((62, 45)));
        assert_eq!(arrow("a7a8q"), Some((8, 0)));
        assert_eq!(arrow("0000"), None);
        for i in 0..64 {
            assert_eq!(index(index(i, true), true), i);
        }
    }
    fn pixels(b: &Board) -> Vec<u8> {
        b.render().as_bytes(0).unwrap().to_vec()
    }

    #[test]
    fn coach_hint_and_suggestion_show_different_evidence() {
        let board = Board::new(&Game::default(), None, "", Theme::new(false), false, 256);
        let mut hint = board.clone();
        hint.coach_hint(52, None);
        assert!(hint.targets.is_empty() && hint.arrows == [None; 3]);
        assert_ne!(pixels(&board), pixels(&hint));
        let mut suggest = board.clone();
        suggest.coach_hint(52, Some(36));
        let expected = Board::new(
            &Game::default(),
            None,
            "e2e4",
            Theme::new(false),
            false,
            256,
        );
        assert_eq!(pixels(&suggest), pixels(&expected));
        assert_ne!(pixels(&hint), pixels(&suggest));
        let mut manual = Board::new(
            &Game::default(),
            Some(51),
            "",
            Theme::new(false),
            false,
            256,
        );
        let before = pixels(&manual);
        manual.coach_hint(52, Some(36));
        assert_eq!(before, pixels(&manual));
    }

    #[test]
    fn variations_have_independent_styles_and_hide_during_selection() {
        let mut b = Board::new(&Game::default(), None, "", Theme::new(false), false, 256);
        let empty = pixels(&b);
        for (i, m) in ["e2e4", "d2d4", "g1f3"].iter().enumerate() {
            let before = pixels(&b);
            b.arrows[i] = arrow(m);
            b.style.arrows[i].kind = ["classic", "dashed", "rounded"][i].into();
            let after = pixels(&b);
            assert_ne!(before, after);
            b.style.arrows[i].opacity = 0;
            assert_eq!(pixels(&b), before);
            b.style.arrows[i].opacity = 100;
        }
        let all = b.arrows;
        b.selected = Some(52);
        let selected = pixels(&b);
        b.arrows = [None; 3];
        assert_eq!(pixels(&b), selected);
        b.selected = None;
        b.arrows = all;
        for style in &mut b.style.arrows {
            style.kind = "off".into();
        }
        assert_eq!(empty, pixels(&b));
    }

    #[test]
    fn annotations_do_not_depend_on_the_hint() {
        let mut b = Board::new(&Game::default(), None, "", Theme::new(true), true, 280);
        let clear = pixels(&b);
        for (from, to, square) in [(0, 0, false), (56, 56, true), (57, 42, false)] {
            b.marks.push(Mark {
                from,
                to,
                square,
                color: 0xd47355,
            });
            assert_ne!(clear, pixels(&b));
            b.marks.clear();
            assert_eq!(clear, pixels(&b));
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
#[cfg(test)]
mod vision_test;
