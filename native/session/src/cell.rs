//! Preserve the distinction between the terminal's defaults, an indexed
//! ANSI color and an explicit RGB value. The viewing device chooses a theme.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorSource {
    #[default]
    Default,
    Palette(u8),
    Direct,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellStyle {
    pub foreground: ColorSource,
    pub background: ColorSource,
    pub flags: u16,
}

impl CellStyle {
    // These bits match GhosttyStyleFlags in libghostty-vt 1.1.
    pub const BOLD: u16 = 1;
    pub const ITALIC: u16 = 1 << 1;
    pub const FAINT: u16 = 1 << 2;
    pub const INVERSE: u16 = 1 << 4;
    pub const HIDDEN: u16 = 1 << 5;
    pub const STRIKE: u16 = 1 << 6;
    pub const OVERLINE: u16 = 1 << 7;
    pub const UNDERLINE: u16 = 7 << 8;

    pub fn has(self, mask: u16) -> bool {
        self.flags & mask != 0
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
