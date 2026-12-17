use crate::{
    ALL_ROLES, Color, Palette,
    Role::{self, *},
    builtin,
};
use std::collections::BTreeSet;

impl Palette {
    /// Retain the current light/dark mode and the exact RGBA values of every pin.
    pub fn generate(self, seed: Color, pins: &BTreeSet<Role>) -> Self {
        let light = self[Background].luminance() > 0.5;
        let mut p = builtin(if light { "paper" } else { "graphite" }).unwrap();
        let seed = seed.over(self[Background].with_alpha(255));
        let (h, s, v) = seed.hsv();
        let tone = |hue: f32, saturation, brightness| {
            Color::from_hsv(hue.rem_euclid(360.), saturation, brightness, 255).unwrap()
        };
        let tint = tone(h, s.min(80.), 80.);
        let accent = if light {
            tone(h, s.max(50.), v.clamp(38., 64.))
        } else {
            tone(h, s.min(52.), v.clamp(84., 100.))
        };
        p[Accent] = accent;
        p[Background] = tone(h, s * 0.18, if light { 98. } else { 14. });
        p[Panel] = p[Background].mix(accent, 6);
        p[Chrome] = p[Background].mix(accent, 12);
        p[Selected] = p[Background].mix(accent, 20);
        p[Divider] = p[Background].mix(accent, 24);
        p[Text] = p[Text].mix(tint, 6);
        p[Secondary] = p[Secondary].mix(tint, 10);
        p[Focus] = accent;
        p[Button] = p[Panel];
        p[Hover] = p[Selected];
        p[Pressed] = p[Background].mix(accent, 3);
        p[Disabled] = p[Secondary].mix(p[Panel], 35);

        // A controlled middle range keeps both colors of pieces readable,
        // including when the seed comes from pure white or pure black.
        p[Light] = Color::rgb(0xababab).mix(tint, 15);
        p[Dark] = Color::rgb(0x707070).mix(tint, 19);
        p[BoardSelected] = tone(h, 35., 96.);
        p[Highlight] = tone(h + 24., 21., 98.);
        p[Legal] = tone(h, 48., 22.);
        p[Check] = tone(4., 70., 94.);
        p[Arrow] = tone(h + 32., 24., 100.);
        p[Outline] = tone(h + 32., 66., 21.);
        p[White] = p[White].mix(tint, 6);
        p[Black] = p[Black].mix(tint, 6);
        p[Draw] = p[Draw].mix(tint, 20);
        p[Evaluation] = accent;
        p[Forecast] = p[Secondary];
        p[Idle] = p[Secondary];
        for role in [Capture, Warning, Error] {
            p[role] = p[role].mix(tint, 8);
        }
        for &role in ALL_ROLES {
            if pins.contains(&role) {
                p[role] = self[role];
            }
        }
        p.repaired(pins)
    }

    pub fn random(self, pins: &BTreeSet<Role>) -> Self {
        let color = Color::from_hsv(
            fastrand::f32() * 360.,
            24. + fastrand::f32() * 68.,
            55. + fastrand::f32() * 45.,
            255,
        )
        .unwrap();
        self.generate(color, pins)
    }

    /// Find a dominant hue in one pass, weighting by alpha and saturation.
    /// No source pixels, image paths or other resources are retained.
    pub fn from_pixels(
        self,
        pixels: impl IntoIterator<Item = [u8; 4]>,
        pins: &BTreeSet<Role>,
    ) -> Option<Self> {
        // 24 hue buckets plus a shared bucket for neutrals.
        let mut bins = [[0u64; 4]; 25];
        for [r, g, b, a] in pixels {
            if a == 0 {
                continue;
            }
            let color = Color(u32::from_be_bytes([r, g, b, a]));
            let (h, s, _) = color.hsv();
            let index = if s < 10. {
                24
            } else {
                ((h + 7.5) / 15.) as usize % 24
            };
            let weight = u64::from(a) * (16 + u64::from(r.max(g).max(b) - r.min(g).min(b)));
            let bin = &mut bins[index];
            for (sum, byte) in bin.iter_mut().zip([r, g, b, 1]) {
                *sum += weight * u64::from(byte);
            }
        }
        let best = bins.into_iter().max_by_key(|bin| bin[3])?;
        if best[3] == 0 {
            return None;
        }
        let [r, g, b] = [0, 1, 2].map(|i| (best[i] / best[3]) as u8);
        Some(self.generate(Color(u32::from_be_bytes([r, g, b, 255])), pins))
    }
}
