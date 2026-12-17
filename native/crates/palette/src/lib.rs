//! Theme values, exchange format and local palette generation, independent of GPUI and IO.
mod color;
mod contrast;
mod file;
mod generate;
mod presets;

pub use color::Color;
pub use contrast::Conflict;
pub use file::{ThemeError, ThemeFile, valid_id};
pub use presets::{BUILTINS, builtin};
use std::ops::{Index, IndexMut};

macro_rules! roles {
    ($($name:ident => $key:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum Role { $($name),+ }

        pub const ALL_ROLES: &[Role] = &[$(Role::$name),+];

        impl Role {
            pub const fn key(self) -> &'static str {
                match self { $(Self::$name => $key),+ }
            }

            pub fn from_key(key: &str) -> Option<Self> {
                match key { $($key => Some(Self::$name),)+ _ => None }
            }
        }
    };
}

roles! {
    Background => "ui.background",
    Panel => "ui.panel",
    Chrome => "ui.chrome",
    Divider => "ui.divider",
    Text => "ui.text",
    Secondary => "ui.secondary",
    Accent => "ui.accent",
    Selected => "ui.selected",
    Focus => "ui.focus",
    Button => "ui.button",
    Hover => "ui.hover",
    Pressed => "ui.pressed",
    Disabled => "ui.disabled",
    Light => "board.light",
    Dark => "board.dark",
    BoardSelected => "board.selected",
    Highlight => "board.highlight",
    Legal => "board.legal",
    Check => "board.check",
    Arrow => "board.arrow",
    Outline => "board.outline",
    White => "analysis.white",
    Black => "analysis.black",
    Draw => "analysis.draw",
    Evaluation => "analysis.evaluation",
    Forecast => "analysis.forecast",
    Idle => "status.idle",
    Capture => "status.capture",
    Warning => "status.warning",
    Error => "status.error",
}

impl Role {
    pub fn is_board(self) -> bool {
        self.key().starts_with("board.")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Palette([Color; ALL_ROLES.len()]);

impl Default for Palette {
    fn default() -> Self {
        builtin("graphite").unwrap()
    }
}

impl Index<Role> for Palette {
    type Output = Color;

    fn index(&self, role: Role) -> &Color {
        &self.0[role as usize]
    }
}

impl IndexMut<Role> for Palette {
    fn index_mut(&mut self, role: Role) -> &mut Color {
        &mut self.0[role as usize]
    }
}

impl Palette {
    /// Copy board roles by value, keeping both editable source palettes intact.
    pub fn with_board(mut self, other: Self) -> Self {
        for &role in ALL_ROLES {
            if role.is_board() {
                self[role] = other[role];
            }
        }
        self
    }

    /// Resolve alpha for renderers with RGB-only destinations. When the square
    /// underneath is known, use Color::over directly for board overlays.
    pub fn opaque(mut self, backdrop: Color) -> Self {
        use Role::*;
        self[Background] = self[Background].over(backdrop.over(Color::rgb(0x282c33)));
        for &role in ALL_ROLES {
            let below = match role {
                Background => continue,
                Idle | Capture | Warning | Error => Chrome,
                Button | Hover | Pressed | Disabled | Selected => Panel,
                _ => Background,
            };
            self[role] = self[role].over(self[below]);
        }
        self
    }
}

#[cfg(test)]
mod tests;
