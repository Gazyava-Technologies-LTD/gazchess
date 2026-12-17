use crate::{Frame, Placement, Rgb, START, delta, has_kings};
use gazchess_palette::{BUILTINS, Role, builtin};
use resvg::{tiny_skia, usvg};
use std::sync::{LazyLock, OnceLock};
#[path = "../../../assets/pieces/glyphs.rs"]
mod glyphs;
#[cfg(test)]
mod tests;

static PALETTES: LazyLock<[[Rgb; 2]; BUILTINS.len()]> =
    LazyLock::new(|| BUILTINS.map(|name| colors(name, [Role::Light, Role::Dark])));

fn colors<const K: usize>(name: &str, roles: [Role; K]) -> [Rgb; K] {
    let palette = builtin(name).unwrap();
    roles.map(|role| {
        let [r, g, b, _] = palette[role].rgba();
        [r, g, b]
    })
}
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
    pub(super) fn measure(frame: &Frame<'_>) -> Self {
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
        // Graphite and Paper fall within the same tolerance. Prefer exact matches.
        PALETTES
            .iter()
            .enumerate()
            .filter_map(|(i, colors)| {
                let error =
                    delta(self.palette[0], colors[0]).max(delta(self.palette[1], colors[1]));
                (error < 5).then_some((error, i))
            })
            .min()
            .map(|(_, i)| i)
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
            let [highlight, selected, check] = colors(
                BUILTINS[theme],
                [Role::Highlight, Role::BoardSelected, Role::Check],
            );
            for &i in &marked {
                let base = PALETTES[theme][parity(i)];
                let last = std::array::from_fn(|c| {
                    ((32 * u16::from(base[c]) + 68 * u16::from(highlight[c])) / 100) as u8
                });
                if ![last, selected, check]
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

#[derive(Clone)]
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
            // Average over the sample area. A single point can miss a whole
            // stroke on a small Outline glyph at a fractional monitor scale.
            let mut weight = 0.0;
            for dx in [-1.0 / 3.0, 0.0, 1.0 / 3.0] {
                for dy in [-1.0 / 3.0, 0.0, 1.0 / 3.0] {
                    let rgb = pixel(u + dx * 0.78 / N as f32, v + dy * 0.88 / N as f32);
                    let strength = ((delta(bg, rgb) as f32 - 12.0) / 36.0).clamp(0.0, 1.0) / 9.0;
                    let value = (rgb[0] as f32 + rgb[1] as f32 + rgb[2] as f32) / 765.0;
                    ink += strength;
                    light += value * strength;
                    // Removing the background also removes last-move highlights.
                    weight += strength * (2.0 * value - 1.0);
                }
            }
            weight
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

#[derive(Clone)]
pub struct Model {
    palette: [Rgb; 2],
    templates: Templates,
}

#[derive(Clone)]
struct Templates {
    area: f32,
    pieces: Vec<(char, Tile)>,
}

impl Templates {
    fn fit(&self, tiles: &[Tile]) -> Option<(Placement, f32)> {
        let mut pieces = ['.'; 64];
        let mut sum = 0.0;
        let mut occupied = 0;
        for (cell, piece) in tiles.iter().zip(&mut pieces) {
            if cell.ink < INK * self.area {
                continue;
            }
            let mut best = MAX_ERROR * self.area;
            for (name, template) in &self.pieces {
                let error = template.distance(cell);
                if error < best {
                    *piece = *name;
                    best = error;
                }
            }
            if *piece == '.' {
                return None;
            }
            sum += best;
            occupied += 1;
        }
        has_kings(&pieces).then(|| (pieces, sum / (occupied as f32 * self.area)))
    }
}

impl Model {
    /// Build a template set only from the placement the user confirmed.
    pub fn learn(
        rgba: &[u8],
        size: usize,
        mut known: Placement,
        flipped: bool,
    ) -> Result<Self, String> {
        let (frame, bg, _) = crate::board(rgba, size)?;
        if flipped {
            known.reverse();
        }
        let tiles = cells(&frame, &bg);
        if !has_kings(&known)
            || known
                .iter()
                .zip(&tiles)
                .any(|(&ch, t)| !".pnbrqkPNBRQK".contains(ch) || (ch == '.') != (t.ink < INK))
        {
            return Err("vision.mismatch".into());
        }
        let pieces = known
            .into_iter()
            .zip(tiles)
            .filter(|(ch, _)| *ch != '.')
            .collect();
        let model = Self {
            palette: bg.palette,
            templates: Templates { area: 1., pieces },
        };
        if model.read(&frame, &bg) != Some(known) {
            return Err("vision.mismatch".into());
        }
        Ok(model)
    }
    pub fn check(&self, rgba: &[u8], size: usize) -> Result<Placement, String> {
        let (frame, bg, _) = crate::board(rgba, size)?;
        self.read(&frame, &bg)
            .ok_or_else(|| "vision.mismatch".into())
    }
    /// Store the two board colors and signed 24×24 foreground masks.
    /// No source pixels, coordinates, filenames or screen dimensions.
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = b"GCP1".to_vec();
        bytes.extend(self.palette.into_iter().flatten());
        for (ch, tile) in &self.templates.pieces {
            bytes.push(*ch as u8);
            for v in tile.mask {
                bytes.push((v.clamp(-1., 1.) * 127.).round() as i8 as u8);
            }
        }
        bytes
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.get(..4)? != b"GCP1" {
            return None;
        }
        let palette = [
            bytes.get(4..7)?.try_into().ok()?,
            bytes.get(7..10)?.try_into().ok()?,
        ];
        let (records, remainder) = bytes[10..].as_chunks::<{ N * N + 1 }>();
        if !remainder.is_empty() || !(2..=32).contains(&records.len()) {
            return None;
        }
        let mut pieces = Vec::new();
        for row in records {
            let ch = row[0] as char;
            if !"pnbrqkPNBRQK".contains(ch) {
                return None;
            }
            let mask = std::array::from_fn(|i| row[1 + i] as i8 as f32 / 127.);
            pieces.push((
                ch,
                Tile {
                    mask,
                    ink: 0.,
                    brightness: 0.,
                },
            ));
        }
        if ['K', 'k']
            .iter()
            .any(|k| pieces.iter().filter(|(c, _)| c == k).count() != 1)
        {
            return None;
        }
        Some(Self {
            palette,
            templates: Templates { area: 1., pieces },
        })
    }
    pub(super) fn read(&self, frame: &Frame<'_>, bg: &Background) -> Option<Placement> {
        let matches = (0..64)
            .filter(|&i| delta(self.palette[parity(i)], bg.cells[i]) < 24)
            .count();
        if matches < 52 {
            return None;
        }
        self.templates
            .fit(&cells(frame, bg))
            .map(|(pieces, _)| pieces)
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
                palette: bg.palette,
                templates: Templates {
                    area: 1.0,
                    pieces: templates,
                },
            };
            if model.read(frame, bg) == Some(pieces) {
                return Some((model, pieces));
            }
            return None;
        }
    }
    None
}

#[cfg(test)]
macro_rules! piece {
    ($name:literal) => {
        include_bytes!(concat!("../../../assets/pieces/", $name, ".svg")) as &[u8]
    };
}

#[cfg(test)]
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

pub struct Trainer(Vec<Templates>);

impl Trainer {
    pub fn read(&self, frame: &Frame<'_>, bg: &Background) -> Option<Placement> {
        let tiles = cells(frame, bg);
        // Compare whole positions. Mixing individual glyphs from different
        // sets can turn, for instance, a Pixel bishop into another set's pawn.
        let (pieces, error, area) = self
            .0
            .iter()
            .filter_map(|style| {
                let (pieces, score) = style.fit(&tiles)?;
                Some((pieces, score, style.area))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        // Keep the neural classifier for unfamiliar boards unless the
        // artwork matches a built-in set very closely.
        (error < 0.10 && (bg.local_theme().is_some() || error * area < 0.05)).then_some(pieces)
    }
}

fn build_style(style: &str, fraction: f32) -> Result<Templates, String> {
    let mut pieces = Vec::with_capacity(12);
    for (index, name) in "PNBRQKpnbrqk".chars().enumerate() {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="60">{}</svg>"#,
            glyphs::draw(style, index)
        );
        let bg = PALETTES[0][0];
        let pixmap = render(svg.as_bytes(), 68, bg, fraction)?;
        let tile = Tile::new(bg, |u, v| {
            let px = pixmap.pixel((u * 68.0) as u32, (v * 68.0) as u32).unwrap();
            [px.red(), px.green(), px.blue()]
        });
        pieces.push((name, tile));
    }
    Ok(Templates {
        area: fraction * fraction,
        pieces,
    })
}

pub fn trainer() -> Result<&'static Trainer, String> {
    static TRAINER: OnceLock<Result<Trainer, String>> = OnceLock::new();
    TRAINER
        .get_or_init(|| {
            let mut models = Vec::new();
            for (style, _) in glyphs::SETS {
                for percent in (50..=100).step_by(5) {
                    models.push(build_style(style, percent as f32 / 100.0)?);
                }
            }
            Ok(Trainer(models))
        })
        .as_ref()
        .map_err(Clone::clone)
}
