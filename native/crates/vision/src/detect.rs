use crate::{Frame, delta};
use std::collections::HashSet;

const RADIUS: usize = 3;
const MIN_TILE: usize = 22;
type Bounds = (usize, usize, usize);

/// Return (left, top, side) in physical pixels. Prefer a large, complete
/// board over a small preview. Alpha is ignored, stride must be width * 4.
pub fn find_board(rgba: &[u8], width: usize, height: usize) -> Option<Bounds> {
    if width.min(height) < 8 * MIN_TILE {
        return None;
    }
    let frame = Frame::new(rgba, width, height)?;
    let mut best = None;
    let mut score = 0;
    let mut seen = HashSet::new();
    for (row, mut xs) in intersections(&frame).into_iter().enumerate() {
        if xs.len() < 4 || xs.len() > width * 2 / MIN_TILE {
            continue;
        }
        xs.sort_unstable();
        xs.dedup();
        candidates(&xs, row, width, height, |bounds| {
            if bounds.2 * 64 <= score || !seen.insert(bounds) {
                return;
            }
            let quality = grid_quality(&frame, bounds) * bounds.2;
            if quality > score {
                score = quality;
                best = Some(bounds);
            }
        });
    }
    best.map(|bounds| refine(&frame, bounds))
}

// At an intersection diagonally opposite pixels should have the same colour.
#[inline]
fn crossing(frame: &Frame<'_>, x: usize, y: usize) -> bool {
    let a = frame.at(x - RADIUS, y - RADIUS);
    let b = frame.at(x + RADIUS, y - RADIUS);
    delta(a, b) >= 18
        && delta(a, frame.at(x + RADIUS, y + RADIUS)) < 14
        && delta(b, frame.at(x - RADIUS, y + RADIUS)) < 14
}

fn intersections(frame: &Frame<'_>) -> Vec<Vec<usize>> {
    let mut rows = vec![Vec::new(); frame.height];
    for y in (RADIUS..frame.height - RADIUS).step_by(RADIUS) {
        let mut start = None;
        for x in RADIUS..=frame.width - RADIUS {
            if x < frame.width - RADIUS && crossing(frame, x, y) {
                start.get_or_insert(x);
                continue;
            }
            let Some(left) = start.take() else { continue };
            if !(2..=2 * RADIUS + 1).contains(&(x - left)) {
                continue;
            }
            let mid = (left + x) / 2;
            let mut top = y;
            while top > RADIUS && y - top < RADIUS && crossing(frame, mid, top - 1) {
                top -= 1;
            }
            // A previous scanline already covered this intersection.
            if y - top == RADIUS {
                continue;
            }
            let mut bottom = y;
            while bottom + 1 < frame.height - RADIUS
                && bottom - y < 2 * RADIUS
                && crossing(frame, mid, bottom + 1)
            {
                bottom += 1;
            }
            rows[(top + bottom).div_ceil(2)].push(mid);
        }
    }
    rows
}

// At least four of the seven internal lines must agree. Coordinates,
// last-move highlights and pieces can obscure the remaining intersections.
fn candidates(xs: &[usize], y: usize, width: usize, height: usize, mut check: impl FnMut(Bounds)) {
    let max_tile = (width.min(height) + 3) as f64 / 8.0;
    for (l, &left) in xs.iter().enumerate() {
        for r in l + 3..xs.len() {
            let span = (xs[r] - left) as f64;
            if span > 6.0 * max_tile + 2.0 {
                break;
            }
            for steps in (3..=6).rev() {
                let tile = span / steps as f64;
                if tile < MIN_TILE as f64 || tile > max_tile {
                    continue;
                }
                let mut hits = 2;
                let mut j = l + 1;
                for k in 1..steps {
                    let x = left as f64 + tile * k as f64;
                    while j < r && (xs[j] as f64) < x - 2.0 {
                        j += 1;
                    }
                    if j < r && xs[j] as f64 <= x + 2.0 {
                        hits += 1;
                    }
                }
                if hits < 4.max(steps - 1) {
                    continue;
                }
                let side = (8.0 * tile).round() as usize;
                let origin = |line: usize, i: usize, limit: usize| {
                    let pos = (line as f64 - tile * i as f64).round();
                    (pos >= -3.0 && pos as usize + side <= limit + 3).then_some(pos as usize)
                };
                for file in 1..=7 - steps {
                    if let Some(x0) = origin(left, file, width) {
                        for row in 1..=7 {
                            if let Some(y0) = origin(y, row, height) {
                                check((x0, y0, side));
                            }
                        }
                    }
                }
            }
        }
    }
}

fn grid_quality(frame: &Frame<'_>, (x, y, side): Bounds) -> usize {
    let mut colors = [[0; 3]; 2];
    let mut votes = [0; 2];
    let mut samples = [[0; 3]; 64];
    // Sample inward-facing corners. Estimate both colours by majority vote,
    // without assuming that any particular tile is unoccupied.
    let offset = |k| {
        if k == 0 {
            9 * side / 80
        } else {
            (k * 10 + 1) * side / 80
        }
    };
    for (index, sample) in samples.iter_mut().enumerate() {
        let (row, col) = (index / 8, index % 8);
        let p = (row + col) % 2;
        *sample = frame.at(x + offset(col), y + offset(row));
        if votes[p] == 0 {
            colors[p] = *sample;
        }
        votes[p] += if delta(colors[p], *sample) < 16 {
            1
        } else {
            -1
        };
    }
    if delta(colors[0], colors[1]) < 18 {
        return 0;
    }
    let mut score = 0;
    let mut hits = [0; 16];
    for (i, sample) in samples.iter().enumerate() {
        let (row, col) = (i / 8, i % 8);
        if delta(*sample, colors[(row + col) % 2]) < 16 {
            hits[row] += 1;
            hits[8 + col] += 1;
            score += 1;
        }
    }
    if score < 48 || hits.iter().any(|&count| count < 3) {
        0
    } else {
        score
    }
}

// Snap to the closest strong outer edge after fitting a fractional tile size.
fn refine(frame: &Frame<'_>, (x, y, side): Bounds) -> Bounds {
    let edge = |estimate: usize, origin: usize, limit: usize, vertical: bool| {
        let mut best = if estimate < 4 {
            0
        } else if estimate > limit - 4 {
            limit
        } else {
            estimate
        };
        let mut high = if best == 0 || best == limit { 750 } else { 450 };
        for p in estimate.saturating_sub(4).max(1)..=(estimate + 4).min(limit - 1) {
            let mut strength = 0;
            for k in 0..32 {
                let end = if vertical { frame.height } else { frame.width };
                let q = (origin + (2 * k + 1) * side / 64).min(end - 1);
                let pixel = |v| {
                    if vertical {
                        frame.at(v, q)
                    } else {
                        frame.at(q, v)
                    }
                };
                strength += delta(pixel(p), pixel(p - 1)).min(42) as usize;
            }
            let score = strength.saturating_sub(p.abs_diff(estimate) * 30);
            if score > high {
                high = score;
                best = p;
            }
        }
        best
    };
    let left = edge(x, y, frame.width, true);
    let right = edge(x + side, y, frame.width, true);
    let top = edge(y, x, frame.height, false);
    let bottom = edge(y + side, x, frame.height, false);
    let fitted = (right - left + bottom - top).div_ceil(2);
    (
        left,
        top,
        fitted.min(frame.width - left).min(frame.height - top),
    )
}
