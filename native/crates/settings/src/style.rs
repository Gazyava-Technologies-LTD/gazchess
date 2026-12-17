//! Preferences for the presentation of a game. No image, theme or font I/O lives here.
use crate::model::Invalid;

pub(crate) const FONT_SECTIONS: [&str; 3] = ["font_ui", "font_notation", "font_numbers"];
pub(crate) const ARROW_SECTIONS: [&str; 3] = ["arrow_1", "arrow_2", "arrow_3"];
const THEMES: &[&str] = &[
    "graphite", "carbon", "midnight", "sakura", "matcha", "paper", "snow", "oled", "gruvbox",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontStyle {
    pub family: String,
    pub size: u8,
    pub weight: u16,
}

impl Default for FontStyle {
    fn default() -> Self {
        Self {
            family: String::new(),
            size: 12,
            weight: 400,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appearance {
    pub sommelier: bool,
    pub allow_resize: bool,
    pub scale: u16,
    pub ui: FontStyle,
    pub notation: FontStyle,
    pub numbers: FontStyle,
    pub blur: String,
    pub opacity: u8,
    pub background_opacity: u8,
    pub glass_titlebar: bool,
    pub glass_menus: bool,
    pub background_image: String,
    pub image_opacity: u8,
    pub radius: u8,
    pub shadows: bool,
    pub animations: bool,
    pub spacing: u8,
    pub border: u8,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            sommelier: false,
            allow_resize: false,
            scale: 100,
            ui: FontStyle::default(),
            notation: FontStyle::default(),
            numbers: FontStyle::default(),
            blur: "off".into(),
            opacity: 100,
            background_opacity: 100,
            glass_titlebar: false,
            glass_menus: false,
            background_image: String::new(),
            image_opacity: 100,
            radius: 4,
            shadows: true,
            animations: true,
            spacing: 8,
            border: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrowStyle {
    pub kind: String,
    pub thickness: u8,
    pub opacity: u8,
    pub head: u8,
    pub outline: bool,
    pub color: String,
}

impl Default for ArrowStyle {
    fn default() -> Self {
        Self {
            kind: "classic".into(),
            thickness: 6,
            opacity: 100,
            head: 14,
            outline: true,
            color: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardStyle {
    pub linked: bool,
    pub theme: String,
    pub pieces: String,
    pub coordinates: String,
    pub orientation: String,
    pub piece_size: u8,
    pub padding: u8,
    pub radius: u8,
    pub border: bool,
    pub surface: String,
    pub image: String,
    pub last_move: bool,
    pub legal: bool,
    pub check: bool,
    pub animation_ms: u16,
    pub annotation: String,
    pub arrows: [ArrowStyle; 3],
}

impl Default for BoardStyle {
    fn default() -> Self {
        Self {
            linked: true,
            theme: "graphite".into(),
            pieces: "classic".into(),
            coordinates: "outside".into(),
            orientation: "auto".into(),
            piece_size: 100,
            padding: 0,
            radius: 0,
            border: false,
            surface: "solid".into(),
            image: String::new(),
            last_move: true,
            legal: true,
            check: true,
            animation_ms: 120,
            annotation: "circle".into(),
            arrows: Default::default(),
        }
    }
}

fn range(
    section: &'static str,
    field: &'static str,
    value: impl Into<u16>,
    min: u16,
    max: u16,
) -> Result<(), Invalid> {
    let value = value.into();
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(Invalid::new(
            section,
            field,
            format!("expected {min}..={max}, got {value}"),
        ))
    }
}

fn choice(
    section: &'static str,
    field: &'static str,
    value: &str,
    options: &[&str],
) -> Result<(), Invalid> {
    if options.contains(&value) {
        Ok(())
    } else {
        Err(Invalid::new(
            section,
            field,
            format!("expected {}, got {value:?}", options.join(", ")),
        ))
    }
}

pub(crate) fn custom_id(value: &str) -> Option<&str> {
    value.strip_prefix("user-").filter(|&id| {
        (1..=64).contains(&id.len())
            && id.as_bytes()[0].is_ascii_alphanumeric()
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
            && !matches!(id, "con" | "aux" | "nul" | "prn")
            && !matches!(
                id.as_bytes(),
                [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
            )
    })
}

fn theme(section: &'static str, id: &str) -> Result<(), Invalid> {
    // Keep the filename stem in sync with gazchess_palette::valid_id.
    if custom_id(id).is_some_and(|stem| !THEMES.contains(&stem)) {
        return Ok(());
    }
    choice(section, "theme", id, THEMES)
}

impl Appearance {
    pub(crate) fn validate(&self, id: &str) -> Result<(), Invalid> {
        theme("appearance", id)?;
        range("appearance", "scale", self.scale, 75, 150)?;
        choice(
            "appearance",
            "blur",
            &self.blur,
            &["off", "blur", "acrylic", "mica"],
        )?;
        range("appearance", "opacity", self.opacity, 40, 100)?;
        range(
            "appearance",
            "background_opacity",
            self.background_opacity,
            0,
            100,
        )?;
        range("appearance", "image_opacity", self.image_opacity, 0, 100)?;
        range("appearance", "radius", self.radius, 0, 24)?;
        range("appearance", "spacing", self.spacing, 0, 16)?;
        range("appearance", "border", self.border, 0, 4)?;
        for (section, font) in
            FONT_SECTIONS
                .into_iter()
                .zip([&self.ui, &self.notation, &self.numbers])
        {
            range(section, "size", font.size, 9, 24)?;
            range(section, "weight", font.weight, 100, 900)?;
        }
        Ok(())
    }
}

impl BoardStyle {
    pub(crate) fn validate(&self) -> Result<(), Invalid> {
        theme("board", &self.theme)?;
        if custom_id(&self.pieces).is_none() {
            choice(
                "board",
                "pieces",
                &self.pieces,
                &["classic", "staunton", "minimal", "pixel", "outline", "mono"],
            )?;
        }
        choice(
            "board",
            "coordinates",
            &self.coordinates,
            &["outside", "inside", "off"],
        )?;
        choice(
            "board",
            "orientation",
            &self.orientation,
            &["auto", "white", "black"],
        )?;
        choice(
            "board",
            "surface",
            &self.surface,
            &["solid", "wood", "custom"],
        )?;
        choice(
            "board",
            "annotation",
            &self.annotation,
            &["circle", "square"],
        )?;
        range("board", "piece_size", self.piece_size, 50, 100)?;
        range("board", "padding", self.padding, 0, 24)?;
        range("board", "radius", self.radius, 0, 16)?;
        range("board", "animation_ms", self.animation_ms, 0, 500)?;
        for (section, arrow) in ARROW_SECTIONS.into_iter().zip(&self.arrows) {
            choice(
                section,
                "kind",
                &arrow.kind,
                &[
                    "classic",
                    "minimal",
                    "rounded",
                    "neon",
                    "dashed",
                    "highlight",
                    "off",
                ],
            )?;
            range(section, "thickness", arrow.thickness, 1, 18)?;
            range(section, "opacity", arrow.opacity, 0, 100)?;
            range(section, "head", arrow.head, 4, 28)?;
            if !arrow.color.is_empty()
                && !arrow.color.strip_prefix('#').is_some_and(|hex| {
                    matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
                })
            {
                return Err(Invalid::new(
                    section,
                    "color",
                    "expected empty string, #RRGGBB or #RRGGBBAA",
                ));
            }
        }
        Ok(())
    }
}
