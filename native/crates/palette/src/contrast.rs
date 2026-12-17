use crate::{
    ALL_ROLES, Color, Palette,
    Role::{self, *},
    builtin,
};
use std::collections::BTreeSet;

const DARK: Color = Color::rgb(0x0d1117);
const LIGHT: Color = Color::rgb(0xffffff);
const WHITE_PIECE: Color = Color::rgb(0xf4f3ed);
const BLACK_PIECE: Color = Color::rgb(0x202632);
const DEFAULT_BACKDROP: Color = Color::rgb(0x282c33);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conflict {
    /// Editable role and contextual color. White and Black identify the two
    /// fixed Classic piece colors in piece checks, not their analysis swatches.
    pub role: Role,
    pub other: Role,
    pub reason: &'static str,
    pub ratio: f32,
    pub minimum: f32,
    pub suggestion: Color,
}

fn contrast_ink(bg: Color) -> Color {
    if bg.contrast(DARK) > bg.contrast(LIGHT) {
        DARK
    } else {
        LIGHT
    }
}

impl Palette {
    pub fn conflicts(self) -> Vec<Conflict> {
        self.conflicts_on(DEFAULT_BACKDROP)
    }

    /// Check the final, composited pixel. Text uses a 4.5:1 threshold and
    /// focus uses 3:1. The illustrated pieces have separate contrasting strokes.
    /// Board thresholds below are design heuristics for the Classic artwork.
    pub fn conflicts_on(self, backdrop: Color) -> Vec<Conflict> {
        let p = self.opaque(backdrop);
        let mut issues = Vec::new();
        let mut check = |role, other, reason, ratio: f32, minimum, suggestion| {
            if ratio < minimum {
                issues.push(Conflict {
                    role,
                    other,
                    reason,
                    ratio,
                    minimum,
                    suggestion,
                });
            }
        };
        for surface in [Background, Panel, Chrome, Selected, Button, Hover, Pressed] {
            let bg = p[surface];
            for role in [Text, Secondary, Focus] {
                let (reason, minimum) = if role == Focus {
                    ("focus", 3.)
                } else {
                    ("text", 4.5)
                };
                check(
                    role,
                    surface,
                    reason,
                    self[role].over(bg).contrast(bg),
                    minimum,
                    contrast_ink(bg),
                );
            }
        }
        check(
            Light,
            Dark,
            "squares",
            p[Light].contrast(p[Dark]),
            1.65,
            Color::rgb(0xa2afbf),
        );
        for square in [Light, Dark] {
            let tile = p[square];
            let safe_tile = Color::rgb(if square == Light { 0xa2afbf } else { 0x68788c });
            check(
                square,
                White,
                "white_piece",
                tile.contrast(WHITE_PIECE),
                1.8,
                safe_tile,
            );
            check(
                square,
                Black,
                "black_piece",
                tile.contrast(BLACK_PIECE),
                2.4,
                safe_tile,
            );

            // The stroke is part of the arrow. A similar fill is acceptable on
            // one square if the outline separates it clearly from that square.
            let arrow = self[Arrow].over(tile);
            let edge = self[Outline].over(tile);
            check(
                Arrow,
                square,
                "arrow",
                arrow.contrast(tile).max(edge.contrast(tile)),
                1.8,
                contrast_ink(tile),
            );
            check(
                Outline,
                Arrow,
                "outline",
                edge.contrast(arrow),
                2.5,
                contrast_ink(arrow),
            );
            // A red check can be distinct despite equal luminance. Compare
            // channel separation too, including the tile under a faded mark.
            let mark = self[Check].over(tile);
            let difference = mark
                .rgba()
                .into_iter()
                .zip(tile.rgba())
                .map(|(a, b)| a.abs_diff(b))
                .max()
                .unwrap();
            let visibility = mark.contrast(tile).max(1. + f32::from(difference) / 255.);
            check(
                Check,
                square,
                "check",
                visibility,
                1.2,
                Color::rgb(0xf05249),
            );
        }
        issues
    }

    pub fn repaired(self, pins: &BTreeSet<Role>) -> Self {
        self.repaired_on(DEFAULT_BACKDROP, pins)
    }

    /// Address only conflicting roles. Prefer the suggested role, then the
    /// other editable surface. If a pair is locked, its conflict remains visible.
    pub fn repaired_on(mut self, backdrop: Color, pins: &BTreeSet<Role>) -> Self {
        let dark = builtin("graphite").unwrap();
        let light = builtin("paper").unwrap();
        let mut issues = self.conflicts_on(backdrop);
        // Every accepted edit strictly reduces the number of failed checks.
        'repair: for _ in 0..=issues.len() {
            if issues.is_empty() || pins.len() == ALL_ROLES.len() {
                break;
            }
            for issue in &issues {
                for role in [issue.role, issue.other] {
                    if pins.contains(&role) || matches!(role, White | Black) {
                        continue;
                    }
                    let preferred = if role == issue.role {
                        issue.suggestion
                    } else {
                        contrast_ink(self[issue.role])
                    };
                    for candidate in [preferred, dark[role], light[role], LIGHT, DARK] {
                        if self[role] == candidate {
                            continue;
                        }
                        let mut trial = self;
                        trial[role] = candidate;
                        let next = trial.conflicts_on(backdrop);
                        if next.len() < issues.len() {
                            self = trial;
                            issues = next;
                            continue 'repair;
                        }
                    }
                }
            }
            break;
        }
        self
    }
}
