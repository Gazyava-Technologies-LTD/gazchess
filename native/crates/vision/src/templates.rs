use crate::{Frame, Placement, Rgb, START, delta, has_kings};
use resvg::{tiny_skia, usvg};
use std::sync::OnceLock;
#[cfg(test)]
mod tests;

const PALETTES: [[Rgb; 2]; 2] = [
    [[162, 175, 191], [104, 120, 140]], // Graphite
    [[164, 168, 173], [101, 106, 115]], // Carbon
];
const HIGHLIGHT: [Rgb; 2] = [[190, 215, 250], [246, 202, 186]];
const SELECTED: [Rgb; 2] = [[145, 195, 255], [238, 179, 164]];
const CHECK: Rgb = [225, 129, 120];
const N: usize = 24;
const INK: f32 = 0.1;
const MAX_ERROR: f32 = 0.19;

fn parity(i: usize) -> usize {
    (i + i / 8) % 2
}

fn sample(frame: &Frame<'_>, i: usize, u: f32, v: f32) -> Rgb {
    let tile = frame.width as f32 / 8.0;
    frame.at(
        ((i % 8) as f32 * tile + u * tile) as usize,
        ((i / 8) as f32 * tile + v * tile) as usize,
    )
}

fn background(frame: &Frame<'_>, i: usize) -> Rgb {
    // The most common corner colour wins over coordinates and outlines.
    let corners: [_; 18] = std::array::from_fn(|k| {
        let u = [0.1, 0.16, 0.22, 0.78, 0.84, 0.9][k / 3];
        let v = [0.08, 0.17, 0.92][k % 3];
        sample(frame, i, u, v)
    });
    let mut best = corners[0];
    let mut count = 0;
    for candidate in corners {
        let hits = corners
            .iter()
            .filter(|&&other| delta(other, candidate) < 12)
            .count();
        if hits > count {
            best = candidate;
            count = hits;
        }
        if hits == corners.len() {
            break;
        }
    }
    best
}

pub struct Background {
    cells: [Rgb; 64],
    palette: [Rgb; 2],
}

impl Background {
    pub fn measure(frame: &Frame<'_>) -> Self {
        let cells = std::array::from_fn(|i| background(frame, i));
        let palette = std::array::from_fn(|p| {
            std::array::from_fn(|channel| {
                let mut values: [u8; 32] =
                    std::array::from_fn(|k| cells[2 * k + ((k / 4 + p) % 2)][channel]);
                *values.select_nth_unstable(16).1
            })
        });
        Self { cells, palette }
    }

    pub fn local_theme(&self) -> Option<usize> {
        PALETTES
            .iter()
            .position(|colors| (0..2).all(|p| delta(self.palette[p], colors[p]) < 5))
    }

    /// Validate the grid before *any* classifier. An opaque overlay covering
    /// empty squares can otherwise be mistaken for an unchanged position.
    pub fn checked_marks(&self) -> Option<Vec<usize>> {
        let marked: Vec<_> = (0..64)
            .filter(|&i| delta(self.cells[i], self.palette[parity(i)]) >= 16)
            .collect();
        if marked.len() > 12 {
            return None;
        }
        if let Some(theme) = self.local_theme() {
            // The trainer can mark the last move, one selection and a check.
            if marked.len() > 4 {
                return None;
            }
            for &i in &marked {
                let base = PALETTES[theme][parity(i)];
                let last = std::array::from_fn(|c| {
                    ((32 * u16::from(base[c]) + 68 * u16::from(HIGHLIGHT[theme][c])) / 100) as u8
                });
                if ![last, SELECTED[theme], CHECK]
                    .iter()
                    .any(|&color| delta(color, self.cells[i]) < 8)
                {
                    return None;
                }
            }
        }
        // On external boards the highlight colours are unknown. A solid
        // panel over a 2x2 block erases the contrast across both diagonals.
        if !marked.is_empty() && delta(self.palette[0], self.palette[1]) >= 18 {
            for i in (0..55).filter(|i| i % 8 != 7) {
                if [1, 8, 9]
                    .iter()
                    .all(|d| delta(self.cells[i], self.cells[i + d]) < 8)
                {
                    return None;
                }
            }
        }
        Some(marked)
    }
}

struct Tile {
    mask: [f32; N * N],
    ink: f32,
    brightness: f32,
}

impl Tile {
    fn new(bg: Rgb, pixel: impl Fn(f32, f32) -> Rgb) -> Self {
        let mut ink = 0.0;
        let mut light = 0.0;
        let mask = std::array::from_fn(|i| {
            let u = 0.11 + 0.78 * ((i % N) as f32 + 0.5) / N as f32;
            let v = 0.06 + 0.88 * ((i / N) as f32 + 0.5) / N as f32;
            let rgb = pixel(u, v);
            let strength = ((delta(bg, rgb) as f32 - 12.0) / 36.0).clamp(0.0, 1.0);
            let value = (rgb[0] as f32 + rgb[1] as f32 + rgb[2] as f32) / 765.0;
            ink += strength;
            light += value * strength;
            // Removing the background also removes last-move highlights.
            strength * (2.0 * value - 1.0)
        });
        Self {
            mask,
            ink: ink / (N * N) as f32,
            brightness: light / ink.max(1.0),
        }
    }

    fn distance(&self, other: &Self) -> f32 {
        self.mask
            .iter()
            .zip(&other.mask)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            / (N * N) as f32
    }
}

fn cells(frame: &Frame<'_>, bg: &Background) -> Vec<Tile> {
    (0..64)
        .map(|i| Tile::new(bg.cells[i], |u, v| sample(frame, i, u, v)))
        .collect()
}

pub struct Model {
    palette: Option<[Rgb; 2]>,
    templates: Vec<(char, Tile)>,
}

impl Model {
    fn closest(&self, cell: &Tile) -> Option<char> {
        if cell.ink < INK {
            return Some('.');
        }
        let mut best = MAX_ERROR;
        let mut piece = None;
        for (name, template) in &self.templates {
            let error = template.distance(cell);
            if error < best {
                piece = Some(*name);
                best = error;
            }
        }
        piece
    }

    pub fn read(&self, frame: &Frame<'_>, bg: &Background) -> Option<Placement> {
        let colors = self.palette.unwrap_or(bg.palette);
        let matches = (0..64)
            .filter(|&i| delta(colors[parity(i)], bg.cells[i]) < 24)
            .count();
        if matches < 52 {
            return None;
        }
        let mut pieces = ['.'; 64];
        for (i, cell) in cells(frame, bg).iter().enumerate() {
            pieces[i] = self.closest(cell)?;
        }
        has_kings(&pieces).then_some(pieces)
    }
}

// For unfamiliar sets, only calibrate if occupancy matches the known FEN
// or a simple pawn opening and white is measurably lighter than black.
pub fn calibrate(
    frame: &Frame<'_>,
    bg: &Background,
    known: Placement,
) -> Option<(Model, Placement)> {
    let tiles = cells(frame, bg);
    for mut reference in [known, START] {
        if !has_kings(&reference) {
            continue;
        }
        for flipped in [false, true] {
            if flipped {
                reference.reverse();
            }
            let mut pieces = reference;
            if reference == START || reference.iter().rev().eq(&START) {
                for src in (8..16).chain(48..56) {
                    if tiles[src].ink >= INK {
                        continue;
                    }
                    let step = if src < 16 { 8 } else { -8 };
                    let mut dst = src.checked_add_signed(step)?;
                    if tiles[dst].ink < INK {
                        dst = dst.checked_add_signed(step)?;
                    }
                    pieces[dst] = pieces[src];
                    pieces[src] = '.';
                }
            }
            let mut sums = [0.0; 2];
            let mut counts = [0.0; 2];
            let matches = tiles.iter().zip(pieces).all(|(cell, piece)| {
                if piece != '.' {
                    let side = usize::from(piece.is_ascii_lowercase());
                    sums[side] += cell.brightness;
                    counts[side] += 1.0;
                }
                (piece == '.') == (cell.ink < INK)
            });
            if !matches || sums[0] / counts[0] - sums[1] / counts[1] < 0.08 {
                continue;
            }
            let templates = pieces
                .into_iter()
                .zip(tiles)
                .filter(|(piece, _)| *piece != '.')
                .collect();
            let model = Model {
                palette: Some(bg.palette),
                templates,
            };
            if model.read(frame, bg) == Some(pieces) {
                return Some((model, pieces));
            }
            return None;
        }
    }
    None
}

macro_rules! piece {
    ($name:literal) => {
        include_bytes!(concat!("../../../assets/pieces/", $name, ".svg")) as &[u8]
    };
}

const ART: [(char, &[u8]); 12] = [
    ('K', piece!("wk")),
    ('Q', piece!("wq")),
    ('R', piece!("wr")),
    ('B', piece!("wb")),
    ('N', piece!("wn")),
    ('P', piece!("wp")),
    ('k', piece!("bk")),
    ('q', piece!("bq")),
    ('r', piece!("br")),
    ('b', piece!("bb")),
    ('n', piece!("bn")),
    ('p', piece!("bp")),
];

fn render(svg: &[u8], side: u32, bg: Rgb, fraction: f32) -> Result<tiny_skia::Pixmap, String> {
    let tree = usvg::Tree::from_data(svg, &Default::default(), &Default::default())
        .map_err(|e| e.to_string())?;
    let mut pixmap = tiny_skia::Pixmap::new(side, side).ok_or("Недостаточно памяти.")?;
    pixmap.fill(tiny_skia::Color::from_rgba8(bg[0], bg[1], bg[2], 255));
    let size = side as f32 * fraction;
    let margin = (side as f32 - size) / 2.0;
    let transform = tiny_skia::Transform::from_translate(margin, margin)
        .pre_scale(size / tree.size().width(), size / tree.size().height());
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Ok(pixmap)
}

fn build_trainer() -> Result<Model, String> {
    let mut templates = Vec::new();
    for (name, svg) in ART {
        let bg = PALETTES[0][0];
        for fraction in [1.0, 36.0 / 39.0] {
            let pixmap = render(svg, 78, bg, fraction)?;
            let tile = Tile::new(bg, |u, v| {
                let px = pixmap.pixel((u * 78.0) as u32, (v * 78.0) as u32).unwrap();
                [px.red(), px.green(), px.blue()]
            });
            templates.push((name, tile));
        }
    }
    Ok(Model {
        palette: None,
        templates,
    })
}

pub fn trainer() -> Result<&'static Model, String> {
    static TRAINER: OnceLock<Result<Model, String>> = OnceLock::new();
    TRAINER
        .get_or_init(build_trainer)
        .as_ref()
        .map_err(Clone::clone)
}
