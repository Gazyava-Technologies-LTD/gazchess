//! Offline board detection and recognition for GazChess.
mod detect;
mod network;
mod templates;
#[cfg(test)]
mod tests;

pub use detect::find_board;
pub use network::{
    Runtime, VISION_MODEL, bundled_runtime, select_runtime, self_test, verify_runtime,
};
pub use templates::Model as Calibration;

pub type Bounds = (usize, usize, usize);

/// Detect a second, separate board so the caller can ask for a region.
pub fn locate(rgba: &[u8], w: usize, h: usize) -> Result<Bounds, String> {
    let (x, y, n) =
        find_board(rgba, w, h).ok_or("Покажи все 64 клетки или выдели доску рамкой.")?;
    if w >= n + 176 || h >= n + 176 {
        let mut rest = rgba.to_vec();
        for row in y..y + n {
            rest[(row * w + x) * 4..(row * w + x + n) * 4].fill(0);
        }
        if find_board(&rest, w, h).is_some() {
            return Err("vision.multiple".into());
        }
    }
    Ok((x, y, n))
}

pub fn crop(rgba: &[u8], w: usize, h: usize, (x, y, n): Bounds) -> Option<Vec<u8>> {
    if x.checked_add(n)? > w
        || y.checked_add(n)? > h
        || n < 64
        || w.checked_mul(h)?.checked_mul(4)? != rgba.len()
    {
        return None;
    }
    let mut out = Vec::with_capacity(n * n * 4);
    for row in y..y + n {
        out.extend_from_slice(&rgba[(row * w + x) * 4..(row * w + x + n) * 4]);
    }
    Some(out)
}

pub fn read_image(
    reader: &mut Recognizer,
    rgba: &[u8],
    width: usize,
    height: usize,
) -> Result<Reading, String> {
    let bounds = locate(rgba, width, height)?;
    let pixels = crop(rgba, width, height, bounds).ok_or("Некорректный кадр доски.")?;
    reader.read(&pixels, bounds.2)
}

use templates::Background;

type Placement = [char; 64];
type Rgb = [u8; 3];
const START: Placement = {
    let mut pieces = ['.'; 64];
    let rows = b"rnbqkbnrpppppppp................................PPPPPPPPRNBQKBNR";
    let mut i = 0;
    while i < 64 {
        pieces[i] = rows[i] as char;
        i += 1;
    }
    pieces
};

struct Frame<'a> {
    data: &'a [[u8; 4]],
    width: usize,
    height: usize,
}

impl<'a> Frame<'a> {
    fn new(rgba: &'a [u8], width: usize, height: usize) -> Option<Self> {
        let (data, tail) = rgba.as_chunks();
        if width == 0
            || height == 0
            || !tail.is_empty()
            || data.len() != width.checked_mul(height)?
        {
            return None;
        }
        Some(Self {
            data,
            width,
            height,
        })
    }

    #[inline]
    fn at(&self, x: usize, y: usize) -> Rgb {
        let [r, g, b, _] = self.data[y * self.width + x];
        [r, g, b]
    }
}

#[inline]
fn delta(a: Rgb, b: Rgb) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

/// Ignore alpha and small compression noise. Call on the cropped board
/// before running recognition, and again to skip unchanged observations.
pub fn stable(before: &[u8], after: &[u8], size: usize) -> bool {
    let Some(a) = Frame::new(before, size, size) else {
        return false;
    };
    let Some(b) = Frame::new(after, size, size) else {
        return false;
    };
    let step = (size / 160).max(1);
    let mut changes = 0;
    for y in (0..size).step_by(step) {
        for x in (0..size).step_by(step) {
            let l = a.at(x, y);
            let r = b.at(x, y);
            let diff = u16::from(l[0].abs_diff(r[0]))
                + u16::from(l[1].abs_diff(r[1]))
                + u16::from(l[2].abs_diff(r[2]));
            if diff > 50 {
                changes += 1;
                if changes == 8 {
                    return false;
                }
            }
        }
    }
    true
}

#[derive(Clone, Debug)]
pub struct Reading {
    /// Top left to bottom right in the capture. Uppercase white, '.' empty.
    pub pieces: [char; 64],
    /// Initial orientation estimate only. A session must preserve its own flip.
    pub flipped: bool,
    /// Indices of squares with a non-standard background, also in screen order.
    pub marked: Vec<usize>,
    /// Accepted only after agreement with an independent, inset crop.
    pub uncertain: bool,
    /// Fenshot class probabilities in screen order. Template matching supplies no probability.
    pub confidence: Option<[f32; 64]>,
    pub backend: &'static str,
}

fn board(rgba: &[u8], size: usize) -> Result<(Frame<'_>, Background, Vec<usize>), String> {
    let frame = Frame::new(rgba, size, size)
        .filter(|_| size >= 8 * 8)
        .ok_or("Некорректный кадр доски.")?;
    let background = Background::measure(&frame);
    let marked = background
        .checked_marks()
        .ok_or("Доска перекрыта или сместилась. Проверь рамку.")?;
    Ok((frame, background, marked))
}

impl Reading {
    /// Read built-in trainer artwork alone, without loading the ONNX Runtime.
    /// Returns None for unknown artwork, invalid frames or obstructed boards.
    pub fn from_trainer(rgba: &[u8], size: usize, known: &[char; 64]) -> Option<Self> {
        let (frame, background, marked) = board(rgba, size).ok()?;
        let pieces = templates::trainer().ok()?.read(&frame, &background)?;
        Some(Self {
            flipped: orientation(&pieces, known),
            pieces,
            marked,
            uncertain: false,
            confidence: None,
            backend: "GazChess",
        })
    }
}

fn orientation(pieces: &Placement, known: &Placement) -> bool {
    if pieces == known {
        return false;
    }
    if pieces.iter().rev().eq(known) {
        return true;
    }
    let pawn_rows = |pawn| {
        let mut sum = 0;
        let mut count = 0;
        for (i, &piece) in pieces.iter().enumerate() {
            if piece == pawn {
                sum += i / 8;
                count += 1;
            }
        }
        (sum, count)
    };
    let (white, nw) = pawn_rows('P');
    let (black, nb) = pawn_rows('p');
    // Ties and a missing colour both yield the white-at-bottom default.
    white * nb < black * nw
}

fn has_kings(pieces: &Placement) -> bool {
    ['K', 'k']
        .iter()
        .all(|k| pieces.iter().filter(|&p| p == k).count() == 1)
}

pub struct Recognizer {
    session: ort::session::Session,
    reference: Placement,
    calibrated: Option<templates::Model>,
    threshold: f32,
}

impl Recognizer {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            session: network::session()?,
            reference: START,
            calibrated: None,
            threshold: 0.70,
        })
    }

    /// Supply the current FEN placement in a8..h1 order when starting a session.
    pub fn set_reference(&mut self, known: [char; 64]) {
        self.reference = known;
        self.calibrated = None;
    }

    pub fn configure(&mut self, threshold: u8, calibration: Option<Calibration>) {
        self.threshold = threshold.clamp(40, 99) as f32 / 100.;
        self.calibrated = calibration;
    }

    pub fn read(&mut self, rgba: &[u8], size: usize) -> Result<Reading, String> {
        let (frame, background, marked) = board(rgba, size)?;
        let reading = |pieces: Placement, uncertain, backend, confidence| Reading {
            backend,
            confidence,
            flipped: orientation(&pieces, &self.reference),
            pieces,
            marked,
            uncertain,
        };
        if let Some(model) = &self.calibrated
            && let Some(pieces) = model.read(&frame, &background)
        {
            return Ok(reading(pieces, false, "Calibration", None));
        }
        if let Some(pieces) = templates::trainer()?.read(&frame, &background) {
            return Ok(reading(pieces, false, "GazChess", None));
        }

        let prediction = network::classify(&mut self.session, &frame, 0.0)?;
        let valid = has_kings(&prediction.pieces);
        if valid && prediction.min >= self.threshold {
            return Ok(reading(
                prediction.pieces,
                false,
                "Fenshot",
                Some(prediction.confidence),
            ));
        }
        if let Some((model, pieces)) = templates::calibrate(&frame, &background, self.reference) {
            self.calibrated = Some(model);
            return Ok(reading(pieces, false, "Calibration", None));
        }
        if valid && prediction.min >= 0.40 && prediction.mean > 0.90 {
            let retry = network::classify(&mut self.session, &frame, size as f32 / 400.0)?;
            if retry.pieces == prediction.pieces && retry.mean > 0.90 {
                return Ok(reading(
                    prediction.pieces,
                    true,
                    "Fenshot",
                    Some(prediction.confidence),
                ));
            }
        }
        Err("Фигуры неясны. Выдели доску без рамки.".into())
    }
}
