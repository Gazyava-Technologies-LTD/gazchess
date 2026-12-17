/// Straight-alpha sRGB, stored in the same RRGGBBAA order as the theme file.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Color(pub u32);

impl Color {
    pub const fn rgb(rgb: u32) -> Self {
        Self((rgb << 8) | 255)
    }

    pub const fn rgb24(self) -> u32 {
        self.0 >> 8
    }

    pub const fn rgba(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }

    pub const fn alpha(self) -> u8 {
        self.0 as u8
    }

    pub const fn with_alpha(self, alpha: u8) -> Self {
        Self((self.0 & 0xffffff00) | alpha as u32)
    }

    pub fn hex(self) -> String {
        if self.alpha() == 255 {
            format!("#{:06X}", self.rgb24())
        } else {
            format!("#{:08X}", self.0)
        }
    }

    pub(crate) fn from_hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        Some(if digits.len() == 6 {
            Self::rgb(value)
        } else {
            Self(value)
        })
    }

    /// Editor input supports RGB bytes and HSV degrees/percent, with optional byte alpha.
    /// The file format deliberately accepts hexadecimal only.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.starts_with('#') {
            return Self::from_hex(text);
        }
        let (kind, components) = text.strip_suffix(')')?.split_once('(')?;
        let kind = kind.trim().to_ascii_lowercase();
        let mut parts = components.split(',').map(str::trim);
        let (a, b, c) = (parts.next()?, parts.next()?, parts.next()?);
        let alpha = if kind.ends_with('a') {
            parts.next()?.parse().ok()?
        } else {
            255
        };
        if parts.next().is_some() {
            return None;
        }
        match kind.as_str() {
            "rgb" | "rgba" => Some(Self(u32::from_be_bytes([
                a.parse().ok()?,
                b.parse().ok()?,
                c.parse().ok()?,
                alpha,
            ]))),
            "hsv" | "hsva" => Self::from_hsv(
                a.parse().ok()?,
                b.strip_suffix('%').unwrap_or(b).parse().ok()?,
                c.strip_suffix('%').unwrap_or(c).parse().ok()?,
                alpha,
            ),
            _ => None,
        }
    }

    /// Hue in degrees, saturation and value in percent. Keep fractional values
    /// when displaying a different representation of the same selected color.
    pub fn hsv(self) -> (f32, f32, f32) {
        let [r, g, b, _] = self.rgba().map(f32::from);
        let hi = r.max(g).max(b);
        let range = hi - r.min(g).min(b);
        let h = if range == 0. {
            0.
        } else if hi == r {
            ((g - b) / range).rem_euclid(6.)
        } else if hi == g {
            (b - r) / range + 2.
        } else {
            (r - g) / range + 4.
        };
        (
            60. * h,
            if hi == 0. { 0. } else { 100. * range / hi },
            hi * 100. / 255.,
        )
    }

    pub fn from_hsv(h: f32, s: f32, v: f32, alpha: u8) -> Option<Self> {
        if !(0. ..=360.).contains(&h) || !(0. ..=100.).contains(&s) || !(0. ..=100.).contains(&v) {
            return None;
        }
        let h = (h % 360.) / 60.;
        let v = v / 100.;
        let c = v * s / 100.;
        let x = c * (1. - (h % 2. - 1.).abs());
        let rgb = match h as u8 {
            0 => [c, x, 0.],
            1 => [x, c, 0.],
            2 => [0., c, x],
            3 => [0., x, c],
            4 => [x, 0., c],
            _ => [c, 0., x],
        };
        let [r, g, b] = rgb.map(|channel| ((channel + v - c) * 255.).round() as u8);
        Some(Self(u32::from_be_bytes([r, g, b, alpha])))
    }

    /// Source-over, without dropping the destination's alpha or rounding twice.
    pub fn over(self, background: Self) -> Self {
        let fg = self.rgba();
        let bg = background.rgba();
        let a = u32::from(fg[3]);
        let front = a * 255;
        let back = u32::from(bg[3]) * (255 - a);
        let sum = front + back;
        if sum == 0 {
            return background;
        }
        let [r, g, b] = [0, 1, 2]
            .map(|i| ((u32::from(fg[i]) * front + u32::from(bg[i]) * back + sum / 2) / sum) as u8);
        Self(u32::from_be_bytes([r, g, b, ((sum + 127) / 255) as u8]))
    }

    pub(crate) fn mix(self, other: Self, percent: u8) -> Self {
        other
            .with_alpha(((u16::from(percent) * 255 + 50) / 100) as u8)
            .over(self.with_alpha(255))
    }

    pub(crate) fn luminance(self) -> f32 {
        let [r, g, b, _] = self.rgba().map(|byte| {
            let v = f32::from(byte) / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}
