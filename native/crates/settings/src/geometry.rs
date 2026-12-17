//! Machine-local state. Coordinates and dimensions are never part of exports.
use std::fmt::Write;
use toml_edit::Document;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindowLayout {
    Widget,
    Compact,
    Wide,
    BoardOnly,
    Analysis,
    Studio,
    Custom,
}

const LAYOUTS: [&str; 7] = [
    "widget",
    "compact",
    "wide",
    "board_only",
    "analysis",
    "studio",
    "custom",
];

#[derive(Clone, Copy, Default)]
pub(crate) struct Geometry {
    pub position: Option<(i32, i32)>,
    pub sizes: [Option<(u16, u16)>; LAYOUTS.len()],
}

impl Geometry {
    pub fn valid((w, h): (u16, u16)) -> bool {
        (64..=16384).contains(&w) && (64..=16384).contains(&h)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let doc = Document::parse(text).ok()?;
        let coordinate = |name| i32::try_from(doc.get(name)?.as_integer()?).ok();
        let position = coordinate("x").zip(coordinate("y"));
        let sizes = LAYOUTS.map(|key| {
            let size = doc.get("sizes")?.get(key)?.as_array()?;
            if size.len() != 2 {
                return None;
            }
            let dimension = |i| u16::try_from(size.get(i)?.as_integer()?).ok();
            let pair = (dimension(0)?, dimension(1)?);
            Self::valid(pair).then_some(pair)
        });
        Some(Self { position, sizes })
    }

    pub fn render(self) -> String {
        let mut text = String::new();
        if let Some((x, y)) = self.position {
            let _ = writeln!(text, "x = {x}\ny = {y}");
        }
        if self.sizes.iter().any(Option::is_some) {
            text.push_str("[sizes]\n");
            for (key, size) in LAYOUTS.into_iter().zip(self.sizes) {
                if let Some((w, h)) = size {
                    let _ = writeln!(text, "{key} = [{w}, {h}]");
                }
            }
        }
        text
    }
}
